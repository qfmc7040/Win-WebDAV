//! 构建脚本：把应用清单（Common Controls v6）与应用图标编译为资源并链接进 WinWebDAV.exe。
//!
//! 仅对 Windows MSVC 目标生效；使用 Windows SDK 自带的 rc.exe，不下载任何工具或依赖。
//! 清单声明 Microsoft.Windows.Common-Controls 6.0.0.0，用于原生 TaskDialogIndirect 与视觉样式；
//! 图标资源来自 resources/winwebdav.ico，同时作为 exe 的默认 shell 图标与运行时窗口/托盘图标。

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

/// 自动发现 `resources/locales/*.json` 并生成内嵌资源索引。
///
/// 新增语言只需按 BCP 47 命名放入一份翻译 JSON，不需要修改 Rust 源码；
/// 每份文件和目录本身都声明 rerun-if-changed，增删或编辑翻译后增量构建会重新生成索引。
fn emit_locale_index(manifest_dir: &Path, out_dir: &Path) {
    let locales_dir = manifest_dir.join("resources").join("locales");
    println!("cargo:rerun-if-changed={}", locales_dir.display());
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&locales_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if path.is_file() {
                files.push((stem.to_owned(), path));
            }
        }
    }
    // 默认语言 zh-CN 固定排在首位，其余按语言标签排序，保证菜单顺序稳定。
    files.sort_by(|a, b| (a.0 != "zh-CN", &a.0).cmp(&(b.0 != "zh-CN", &b.0)));
    let mut generated =
        String::from("// 由 build.rs 自动生成：resources/locales/*.json 的内嵌索引。\n");
    generated.push_str("pub const EMBEDDED_LOCALES: &[(&str, &str)] = &[\n");
    for (code, path) in &files {
        println!("cargo:rerun-if-changed={}", path.display());
        let literal = format!("{:?}", path.to_string_lossy());
        generated.push_str(&format!("    ({code:?}, include_str!({literal})),\n"));
    }
    generated.push_str("];\n");
    let target = out_dir.join("embedded_locales.rs");
    // 内容不变时不重写，避免无意义地触碰 OUT_DIR 中的生成文件。
    if std::fs::read_to_string(&target).ok().as_deref() != Some(generated.as_str()) {
        std::fs::write(&target, generated)
            .unwrap_or_else(|error| panic!("无法写入语言索引 {}: {error}", target.display()));
    }
}

fn main() {
    println!("cargo:rerun-if-changed=resources/app.rc");
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    emit_locale_index(&manifest_dir, &out_dir);

    println!("cargo:rerun-if-changed=resources/winwebdav.manifest");
    println!("cargo:rerun-if-changed=resources/winwebdav.ico");
    println!("cargo:rerun-if-env-changed=RC");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let rc_file = manifest_dir.join("resources").join("app.rc");
    let res_file = out_dir.join("winwebdav-app-manifest.res");
    let rc_exe = find_rc().unwrap_or_else(|| {
        panic!("在 Windows SDK 中找不到 rc.exe（可通过 RC 环境变量显式指定），无法嵌入应用清单与图标资源");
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
        panic!("rc.exe 编译应用清单与图标资源失败（退出状态 {status}）");
    }
    println!("cargo:rustc-link-arg-bins={}", res_file.display());
}
