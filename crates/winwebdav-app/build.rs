//! 构建脚本：把应用清单（Common Controls v6）编译为资源并链接进 WinWebDAV.exe。
//!
//! 仅对 Windows MSVC 目标生效；使用 Windows SDK 自带的 rc.exe，不下载任何工具或依赖。
//! 清单只声明 Microsoft.Windows.Common-Controls 6.0.0.0，用于原生 TaskDialogIndirect 与视觉样式。

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Some(explicit) = env::var_os("RC") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };
    let kits_base = Path::new(&env::var_os("ProgramFiles(x86)")?)
        .join("Windows Kits")
        .join("10")
        .join("bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&kits_base)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    // 版本目录名形如 10.0.26100.0；按字典序降序取最新 SDK。
    versions.sort();
    versions.reverse();
    for version in versions {
        let candidate = version.join(arch).join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=resources/app.rc");
    println!("cargo:rerun-if-changed=resources/winwebdav.manifest");
    println!("cargo:rerun-if-env-changed=RC");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rc_file = manifest_dir.join("resources").join("app.rc");
    let res_file = out_dir.join("winwebdav-app-manifest.res");
    let rc_exe = find_rc().unwrap_or_else(|| {
        panic!("在 Windows SDK 中找不到 rc.exe（可通过 RC 环境变量显式指定），无法嵌入 Common Controls v6 清单");
    });
    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .current_dir(manifest_dir.join("resources"))
        .status()
        .unwrap_or_else(|error| panic!("无法启动资源编译器 {}: {error}", rc_exe.display()));
    if !status.success() {
        panic!("rc.exe 编译应用清单失败（退出状态 {status}）");
    }
    println!("cargo:rustc-link-arg-bins={}", res_file.display());
}
