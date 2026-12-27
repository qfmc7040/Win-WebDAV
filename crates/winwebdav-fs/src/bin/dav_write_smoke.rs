//! 真实 WebDAV 写入基础冒烟：仅在唯一临时目录内操作并清理，不打印文件名/凭据。
use winwebdav_fs::dav::DavClient;
fn main() {
    let base = std::env::var("WINWEBDAV_DAV_URL")
        .unwrap_or_else(|_| "https://webdav.123pan.cn/webdav/".into());
    let user = std::env::var("WINWEBDAV_DAV_USER").unwrap_or_default();
    let pass = std::env::var("WINWEBDAV_DAV_PASSWORD").unwrap_or_default();
    let c = match DavClient::new(&base, &user, &pass) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ERR {e}");
            std::process::exit(2)
        }
    };
    let tag = format!(
        "WinWebDAV-EngineSmoke-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    let dir = c.resolve(&format!("{tag}/")).unwrap();
    let _ = c.delete(&dir);
    let file = c.resolve(&format!("{tag}/a.txt")).unwrap();
    let moved = c.resolve(&format!("{tag}/b.txt")).unwrap();
    let mut created = false;
    let mut file_ok = false;
    let result = (|| -> Result<(usize, Vec<u8>), winwebdav_fs::dav::DavError> {
        c.mkcol(&dir)?;
        created = true;
        c.put(&file, b"hello-webdav-engine")?;
        file_ok = true;
        let all = c.get(&file)?;
        if all != b"hello-webdav-engine" {
            return Err(winwebdav_fs::dav::DavError::Io("GET mismatch".into()));
        }
        let part = c.get_range(&file, 6, 6)?;
        if part != b"webdav" {
            return Err(winwebdav_fs::dav::DavError::Io("Range mismatch".into()));
        }
        c.move_to(&file, &moved)?;
        let moved_bytes = c.get(&moved)?;
        if moved_bytes != b"hello-webdav-engine" {
            return Err(winwebdav_fs::dav::DavError::Io(
                "MOVE target mismatch".into(),
            ));
        }
        Ok((all.len(), part))
    })();
    if file_ok {
        let _ = c.delete(&file);
    }
    let _ = c.delete(&moved);
    if created {
        let _ = c.delete(&dir);
    }
    match result {
        Ok((len, part)) => println!(
            "DAV_WRITE_OK put_get_bytes={} range_bytes={} cleanup={}",
            len,
            part.len(),
            if created { "performed" } else { "none" }
        ),
        Err(e) => {
            eprintln!("DAV_WRITE_FAIL {e}");
            std::process::exit(1)
        }
    }
}
