//! 同目录临时文件 + 刷新落盘 + 原子替换（MoveFileExW）的内部实现。
//! 不用于读取；失败时尽力删除临时文件，已有目标文件保持不变。

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

use super::path_wide_null;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn write_and_sync(file: &mut File, data: &[u8]) -> io::Result<()> {
    file.write_all(data)?;
    file.flush()?;
    file.sync_all()?;
    Ok(())
}

/// 将 data 完整写入与目标同目录的唯一临时文件，刷新到磁盘后原子替换目标。
///
/// 任一步失败都会返回 io::Error 并尽力删除临时文件；目标旧文件不会出现半写状态。
/// 成功返回时临时文件已被改名替换为目标，不会残留。
pub(crate) fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "目标文件路径缺少父目录"))?;
    fs::create_dir_all(parent)?;
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "目标文件路径缺少文件名"))?;

    for _ in 0..64 {
        let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut temp_name = OsString::from(".");
        temp_name.push(file_name);
        temp_name.push(format!(".{}.{}.tmp", std::process::id(), sequence));
        let temp_path = parent.join(temp_name);

        let mut file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };

        let write_result = write_and_sync(&mut file, data);
        drop(file);
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(error);
        }

        let source_wide = path_wide_null(&temp_path);
        let destination_wide = path_wide_null(path);
        let replaced = unsafe {
            MoveFileExW(
                source_wide.as_ptr(),
                destination_wide.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if replaced == 0 {
            let raw = unsafe { GetLastError() };
            let _ = fs::remove_file(&temp_path);
            let code = if raw == 0 { 5 } else { raw as i32 };
            return Err(io::Error::from_raw_os_error(code));
        }
        return Ok(());
    }

    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "无法创建独占的同目录临时文件",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "winwebdav-fsutil-{tag}-{}-{nanos}",
            std::process::id()
        ))
    }

    fn leftover_temp_files(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok())
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .filter(|name| name.ends_with(".tmp"))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn writes_new_file_creates_parents_and_leaves_no_temp_file() {
        let dir = unique_temp_dir("new").join("nested");
        let target = dir.join("config.json");
        atomic_write(&target, b"first").expect("atomic write must succeed");
        assert_eq!(fs::read(&target).expect("read back"), b"first");
        assert!(leftover_temp_files(&dir).is_empty());
        let _ = fs::remove_dir_all(dir.parent().expect("has parent"));
    }

    #[test]
    fn replaces_existing_file_with_new_bytes_and_cleans_temp() {
        let dir = unique_temp_dir("replace");
        fs::create_dir_all(&dir).expect("create temp dir");
        let target = dir.join("mounts.json");
        fs::write(&target, b"old-content").expect("seed old file");
        atomic_write(&target, b"new-content-is-longer").expect("replace must succeed");
        assert_eq!(
            fs::read(&target).expect("read back"),
            b"new-content-is-longer"
        );
        assert!(leftover_temp_files(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_replace_keeps_old_file_and_removes_temp_file() {
        let dir = unique_temp_dir("fail");
        fs::create_dir_all(&dir).expect("create temp dir");
        let target = dir.join("config.json");
        fs::write(&target, b"old-good").expect("seed old file");
        // 以同名目录阻止 MoveFileEx 原子替换目标。
        let _ = fs::remove_file(&target);
        fs::create_dir(&target).expect("create blocker directory");
        let result = atomic_write(&target, b"must-not-land");
        assert!(result.is_err(), "replacing a directory target must fail");
        assert!(target.is_dir());
        assert!(
            leftover_temp_files(&dir).is_empty(),
            "temp file must be cleaned on failure"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
