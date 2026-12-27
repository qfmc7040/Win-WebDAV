//! MSVC 下调用 winfsp 官方构建辅助函数，启用 /DELAYLOAD:winfsp-x64.dll + delayimp。
//! 运行时不随包分发 WinFsp DLL；缺少官方运行时由 winfsp_init() 返回错误而非入口加载失败。
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    winfsp::build::winfsp_link_delayload();
}
