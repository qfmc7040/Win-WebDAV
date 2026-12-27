use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=src/bindings.rs");
    println!("cargo:rerun-if-changed=winfsp/lib");
    // Use the bindings checked in by winfsp-sys (normally only used for docs.rs);
    // this avoids requiring libclang/bindgen on the GNU toolchain.
    fs::copy(manifest.join("src").join("bindings.rs"), out.join("bindings.rs"))
        .expect("copy pregenerated winfsp bindings");
    println!("cargo:rustc-link-search={}", manifest.join("winfsp").join("lib").display());
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let lib = match arch.as_str() {
        "x86_64" => "winfsp-x64",
        "x86" => "winfsp-x86",
        "aarch64" => "winfsp-a64",
        _ => panic!("unsupported architecture for WinFsp: {arch}"),
    };
    println!("cargo:rustc-link-lib=dylib={lib}");
    if let Ok(dll_out) = env::var("WINFSP_DLL_OUTPUT_PATH") {
        let dir = PathBuf::from(dll_out);
        let _ = fs::create_dir_all(&dir);
        let _ = fs::copy(manifest.join("winfsp").join("bin").join(format!("{lib}.dll")), dir.join(format!("{lib}.dll")));
    }
}
