//! 资源管理器“网络位置”入口：在 %APPDATA%\Microsoft\Windows\Network Shortcuts 中创建/移除快捷方式。
//!
//! 仅当 WindowsBackend 的 WebClient 盘符映射成功建立后才发布入口；快捷方式目标为映射后的盘符根
//! （例如 W:\），因此点击后走同一 WebClient 会话，不在快捷方式/描述/文件名中保存任何凭据。
//! 入口文件由 COM IShellLinkW + IPersistFile 生成，不调用 PowerShell、WScript 或外部进程。

use std::ffi::c_void;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr;

use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::UI::Shell::ShellLink;

use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::windows::path_wide_null;
use crate::DriveLetter;

const COINIT_DISABLE_OLE1DDE: u32 = 0x0000_0004;
const RPC_E_CHANGED_MODE: HRESULT = 0x8001_0106u32 as i32;

/// IID_IShellLinkW {000214F9-0000-0000-C000-000000000046}
const IID_ISHELLLINKW: GUID = GUID::from_u128(0x0002_14f9_0000_0000_c000_0000_0000_0046);
/// IID_IPersistFile {0000010B-0000-0000-C000-000000000046}
const IID_IPERSISTFILE: GUID = GUID::from_u128(0x0000_010b_0000_0000_c000_0000_0000_0046);

/// IShellLinkW 的原始 vtable 前缀（IUnknown + IShellLinkW，直到 SetPath）。
/// 未调用的槽位仅需保持指针大小与顺序；本模块不通过 windows-sys 的接口包装器，直接按 COM ABI 调用。
#[repr(C)]
struct IShellLinkWVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: *const c_void,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_path: *const c_void,
    get_id_list: *const c_void,
    set_id_list: *const c_void,
    get_description: *const c_void,
    set_description: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    get_working_directory: *const c_void,
    set_working_directory: *const c_void,
    get_arguments: *const c_void,
    set_arguments: *const c_void,
    get_hotkey: *const c_void,
    set_hotkey: *const c_void,
    get_show_cmd: *const c_void,
    set_show_cmd: *const c_void,
    get_icon_location: *const c_void,
    set_icon_location: *const c_void,
    set_relative_path: *const c_void,
    resolve: *const c_void,
    set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
}

/// IPersistFile 的原始 vtable（IUnknown + IPersist::GetClassID + IPersistFile 到 Save）。
#[repr(C)]
struct IPersistFileVtbl {
    query_interface: *const c_void,
    add_ref: *const c_void,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_class_id: *const c_void,
    is_dirty: *const c_void,
    load: *const c_void,
    save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
    save_completed: *const c_void,
    get_cur_file: *const c_void,
}

struct ComScope {
    should_uninitialize: bool,
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.should_uninitialize {
            // SAFETY: 与成功的 CoInitializeEx 成对调用；每个工作线程各自初始化/反初始化。
            unsafe { CoUninitialize() };
        }
    }
}

fn enter_com() -> CoreResult<ComScope> {
    // SAFETY: 标准 COM 线程初始化；失败返回 HRESULT，不访问调用方内存。
    let hr = unsafe {
        CoInitializeEx(
            ptr::null(),
            (COINIT_APARTMENTTHREADED as u32) | COINIT_DISABLE_OLE1DDE,
        )
    };
    // S_OK=0、S_FALSE=1 需要配对 CoUninitialize；RPC_E_CHANGED_MODE 表示线程已用其它模型初始化，
    // 此时不反初始化但仍可尝试在当前套间创建进程内 Shell Link 对象。
    if hr == 0 || hr == 1 {
        Ok(ComScope {
            should_uninitialize: true,
        })
    } else if hr == RPC_E_CHANGED_MODE {
        Ok(ComScope {
            should_uninitialize: false,
        })
    } else {
        Err(com_error(
            ErrorCode::MountFailed,
            "无法初始化资源管理器快捷方式所需的 COM 环境",
            hr,
        ))
    }
}

fn com_error(code: ErrorCode, action: &str, hr: HRESULT) -> CoreError {
    let raw = hr as u32;
    let message = format!(
        "无法在资源管理器“网络位置”创建或更新入口：{action}失败（COM 错误 0x{raw:08X}）。请确认当前用户的“网络位置”目录可写后重试。"
    );
    if hr < 0 {
        CoreError::with_win32(code, message, raw)
    } else {
        CoreError::new(code, message)
    }
}

fn io_error(code: ErrorCode, action: &str, error: &io::Error) -> CoreError {
    let message = format!(
        "无法在资源管理器“网络位置”创建或更新入口：{action}失败。请确认当前用户的“网络位置”目录可写后重试。"
    );
    match error.raw_os_error() {
        Some(raw) if raw > 0 => CoreError::with_win32(code, message, raw as u32),
        _ => CoreError::new(code, message),
    }
}

fn shortcuts_root(code: ErrorCode) -> CoreResult<PathBuf> {
    let appdata = std::env::var_os("APPDATA")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            CoreError::new(
                code,
                "无法定位资源管理器“网络位置”目录：环境变量 APPDATA 缺失或为空。",
            )
        })?;
    Ok(PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Network Shortcuts"))
}

fn base_stem(drive: DriveLetter) -> String {
    format!("WinWebDAV ({})", drive.as_char())
}

/// 仅匹配本应用生成的 “WinWebDAV (W)” 或 “WinWebDAV (W) (n)” 文件名，避免误删用户自己的快捷方式。
fn is_managed_stem(stem: &str, drive: DriveLetter) -> bool {
    let base = base_stem(drive);
    if stem == base {
        return true;
    }
    let Some(rest) = stem.strip_prefix(&base) else {
        return false;
    };
    let Some(inner) = rest
        .strip_prefix(" (")
        .and_then(|value| value.strip_suffix(')'))
    else {
        return false;
    };
    !inner.is_empty() && inner.bytes().all(|byte| byte.is_ascii_digit())
}

fn next_available_path(dir: &Path, drive: DriveLetter) -> CoreResult<PathBuf> {
    let base = base_stem(drive);
    for index in 1..=1000u32 {
        let name = if index == 1 {
            format!("{base}.lnk")
        } else {
            format!("{base} ({index}).lnk")
        };
        let candidate = dir.join(name);
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(CoreError::new(
        ErrorCode::MountFailed,
        "无法在资源管理器“网络位置”创建入口：同名快捷方式数量异常，请清理旧入口后重试。",
    ))
}

/// 在指定目录创建本应用托管的网络位置快捷方式（供生产使用与隔离目录测试）。
pub(crate) fn publish_in(drive: DriveLetter, dir: &Path) -> CoreResult<PathBuf> {
    fs::create_dir_all(dir)
        .map_err(|error| io_error(ErrorCode::MountFailed, "创建网络位置目录", &error))?;
    let path = next_available_path(dir, drive)?;
    save_shell_link(drive, &path)?;
    Ok(path)
}

/// 默认用户配置中的网络位置目录发布入口。
pub(crate) fn publish(drive: DriveLetter) -> CoreResult<PathBuf> {
    let dir = shortcuts_root(ErrorCode::MountFailed)?;
    publish_in(drive, &dir)
}

/// 移除指定目录中本应用为该盘符创建的全部网络位置快捷方式；目录或文件不存在视为成功。
pub(crate) fn remove_in(drive: DriveLetter, dir: &Path) -> CoreResult<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(io_error(
                ErrorCode::UnmountFailed,
                "读取网络位置目录",
                &error,
            ))
        }
    };
    for entry in entries {
        let entry = entry
            .map_err(|error| io_error(ErrorCode::UnmountFailed, "枚举网络位置目录", &error))?;
        let path = entry.path();
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_none_or(|extension| !extension.eq_ignore_ascii_case("lnk"))
        {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if !is_managed_stem(stem, drive) {
            continue;
        }
        remove_file_with_retry(&path)
            .map_err(|error| io_error(ErrorCode::UnmountFailed, "删除网络位置快捷方式", &error))?;
    }
    Ok(())
}

/// 删除快捷方式；Shell/索引器可能短暂读取新生成的 .lnk 导致共享冲突，对 ERROR_SHARING_VIOLATION 做有界重试。
fn remove_file_with_retry(path: &Path) -> io::Result<()> {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ATTEMPTS: u32 = 40;
    for attempt in 1..=ATTEMPTS {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error)
                if attempt < ATTEMPTS && error.raw_os_error() == Some(ERROR_SHARING_VIOLATION) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("快捷方式文件持续被占用"))
}

/// 从默认用户配置的网络位置目录移除入口。
pub(crate) fn remove(drive: DriveLetter) -> CoreResult<()> {
    let dir = shortcuts_root(ErrorCode::UnmountFailed)?;
    remove_in(drive, &dir)
}

fn save_shell_link(drive: DriveLetter, path: &Path) -> CoreResult<()> {
    let _com = enter_com()?;
    // SAFETY: ShellLink 是系统注册的进程内 COM 类；输出指针由 CoCreateInstance 写入，失败时保持为空。
    let mut link: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &ShellLink,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELLLINKW,
            &mut link,
        )
    };
    if hr < 0 || link.is_null() {
        return Err(com_error(
            ErrorCode::MountFailed,
            "创建 Shell Link 对象",
            if hr < 0 { hr } else { -1 },
        ));
    }
    // SAFETY: link 是有效的 IShellLinkW 接口指针；填充与保存期间保持存活。
    let result = unsafe { fill_and_save(link, drive, path) };
    // SAFETY: 释放本函数取得的 COM 引用；Release 后不再使用 link。
    unsafe {
        let table = *(link as *const *const IShellLinkWVtbl);
        ((*table).release)(link);
    }
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

unsafe fn fill_and_save(link: *mut c_void, drive: DriveLetter, path: &Path) -> CoreResult<()> {
    let table = *(link as *const *const IShellLinkWVtbl);
    let target = crate::windows::wide_null(&format!("{}\\", drive));
    let hr = ((*table).set_path)(link, target.as_ptr());
    if hr < 0 {
        return Err(com_error(
            ErrorCode::MountFailed,
            "设置快捷方式目标盘符",
            hr,
        ));
    }
    let description = crate::windows::wide_null(&format!(
        "WinWebDAV 托管的 WebDAV 网络位置（盘符 {}）",
        drive
    ));
    let hr = ((*table).set_description)(link, description.as_ptr());
    if hr < 0 {
        return Err(com_error(ErrorCode::MountFailed, "设置快捷方式说明", hr));
    }

    let mut persist: *mut c_void = ptr::null_mut();
    let hr = ((*table).query_interface)(link, &IID_IPERSISTFILE, &mut persist);
    if hr < 0 || persist.is_null() {
        return Err(com_error(
            ErrorCode::MountFailed,
            "获取 IPersistFile 接口",
            if hr < 0 { hr } else { -1 },
        ));
    }
    let persist_table = *(persist as *const *const IPersistFileVtbl);
    let path_wide = path_wide_null(path);
    let save_hr = ((*persist_table).save)(persist, path_wide.as_ptr(), 1);
    // SAFETY: 释放 QueryInterface 返回的 IPersistFile 引用。
    let _ = ((*persist_table).release)(persist);
    if save_hr < 0 {
        return Err(com_error(
            ErrorCode::MountFailed,
            "写入快捷方式文件",
            save_hr,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn drive(text: &str) -> DriveLetter {
        DriveLetter::parse(text).expect("valid test drive letter")
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0);
            let seq = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "winwebdav-netloc-{tag}-{}-{nanos}-{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn publish_creates_real_shell_link_and_remove_cleans_it() {
        let temp = TempDir::new("publish");
        let path = publish_in(drive("W:"), &temp.0).expect("publish shortcut");
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("WinWebDAV (W).lnk")
        );
        let bytes = fs::read(&path).expect("read shortcut");
        // Shell Link 二进制头：HeaderSize = 0x0000004C（小端）。
        assert!(bytes.len() > 0x4c, "shortcut too small: {}", bytes.len());
        assert_eq!(&bytes[..4], &[0x4c, 0x00, 0x00, 0x00]);
        remove_in(drive("W:"), &temp.0).expect("remove shortcut");
        assert!(!path.exists());
        // 幂等：再次移除不报错。
        remove_in(drive("W:"), &temp.0).expect("remove again");
    }

    #[test]
    fn removal_only_targets_managed_shortcuts_of_requested_drive() {
        let temp = TempDir::new("selective");
        let w1 = publish_in(drive("W:"), &temp.0).expect("publish W first");
        let w2 = publish_in(drive("W:"), &temp.0).expect("publish W second");
        let x = publish_in(drive("X:"), &temp.0).expect("publish X");
        let user_link = temp.0.join("My Company Share.lnk");
        let lookalike = temp.0.join("WinWebDAV (W) copy.lnk");
        fs::write(&user_link, b"user file").expect("seed unrelated shortcut");
        fs::write(&lookalike, b"user file").expect("seed lookalike shortcut");
        assert_ne!(w1, w2);
        assert_eq!(
            w2.file_name().and_then(|name| name.to_str()),
            Some("WinWebDAV (W) (2).lnk")
        );
        remove_in(drive("W:"), &temp.0).expect("remove W shortcuts");
        assert!(!w1.exists() && !w2.exists());
        assert!(x.exists(), "X drive shortcut must remain");
        assert!(
            user_link.exists() && lookalike.exists(),
            "unrelated files must remain"
        );
        remove_in(drive("X:"), &temp.0).expect("remove X shortcut");
        assert!(!x.exists());
    }

    #[test]
    fn remove_is_noop_when_directory_is_missing() {
        let base = TempDir::new("missing");
        let absent = base.0.join("not-created");
        remove_in(drive("W:"), &absent).expect("missing dir is success");
        assert!(!absent.exists());
    }
}
