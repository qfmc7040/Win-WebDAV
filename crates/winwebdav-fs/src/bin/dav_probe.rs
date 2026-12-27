//! 真实 WebDAV 只读冒烟：不打印任何文件名/凭据，只输出条目数与配额可用性。
use winwebdav_fs::dav::DavClient;
fn main() {
    let url = std::env::var("WINWEBDAV_DAV_URL")
        .unwrap_or_else(|_| "https://webdav.123pan.cn/webdav".into());
    let user = std::env::var("WINWEBDAV_DAV_USER").unwrap_or_default();
    let pass = std::env::var("WINWEBDAV_DAV_PASSWORD").unwrap_or_default();
    let c = match DavClient::new(&url, &user, &pass) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("DAV_CLIENT_ERR {e}");
            std::process::exit(2)
        }
    };
    match c.list_root() {
        Ok(l) => println!(
            "DAV_REAL_OK entries={} quota={}",
            l.entries.len(),
            if l.quota.is_some() { "real" } else { "unknown" }
        ),
        Err(e) => {
            eprintln!("DAV_REAL_FAIL {e}");
            std::process::exit(1)
        }
    }
}
