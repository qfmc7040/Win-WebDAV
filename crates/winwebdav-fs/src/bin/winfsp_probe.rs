//! WinFsp 运行时加载探针（开发验证，不挂载盘符）。
fn main() {
    match winfsp::winfsp_init() {
        Ok(_) => {
            let mut version: u32 = 0;
            let status = unsafe { winfsp_sys::FspVersion(&mut version) };
            println!(
                "WINFS_RE_INIT=OK binding={} fsp_status=0x{:08X} fsp_version=0x{:08X}",
                winwebdav_fs::binding_version(),
                status as u32,
                version
            );
        }
        Err(error) => {
            eprintln!("WINFS_RE_INIT=FAIL {error:?}");
            std::process::exit(1);
        }
    }
}
