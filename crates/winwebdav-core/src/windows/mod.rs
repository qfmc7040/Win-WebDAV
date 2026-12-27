//! Windows 专用内部实现：宽字符串、安全随机数、DPAPI、原子文件替换与 WNet 后端。
//! 这些模块均为私有（pub(crate)），不进入 winwebdav-core 的冻结公共 API。

pub(crate) mod dpapi;
pub(crate) mod fsutil;
pub(crate) mod netloc;
pub(crate) mod wnet;

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};

use crate::error::{CoreError, CoreResult, ErrorCode};

/// 将普通字符串编码为以 NUL 结尾的 UTF-16 缓冲区，供 Win32 W 系列 API 使用。
pub(crate) fn wide_null(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 将 Path 编码为以 NUL 结尾的 UTF-16 缓冲区（保留非 Unicode 路径的原始编码）。
pub(crate) fn path_wide_null(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// 从以 NUL 结尾（或填满）的 UTF-16 缓冲区解码为字符串；遇到首个 NUL 停止，非法代理项使用有损替换。
pub(crate) fn from_wide_nul(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// 仅用于调用栈内的密码 UTF-16 副本；Drop 时用 volatile 写尽力清零。
pub(crate) struct SecretWide {
    units: Vec<u16>,
}

impl SecretWide {
    pub(crate) fn new(secret: &str) -> Self {
        Self {
            units: wide_null(secret),
        }
    }

    pub(crate) fn as_ptr(&self) -> *const u16 {
        self.units.as_ptr()
    }
}

impl Drop for SecretWide {
    fn drop(&mut self) {
        for unit in self.units.iter_mut() {
            // SAFETY: unit 指向本对象独占的 u16；volatile 写降低清零被优化删除的可能。
            unsafe { ptr::write_volatile(unit, 0) };
        }
    }
}

/// 使用系统首选密码学随机源（BCryptGenRandom）填充指定长度的缓冲区。
pub(crate) fn random_bytes(length: usize) -> CoreResult<Vec<u8>> {
    let length_u32 = u32::try_from(length).map_err(|_| {
        CoreError::new(
            ErrorCode::Internal,
            "无法生成安全随机数：请求的长度超出系统限制。",
        )
    })?;
    let mut buffer = vec![0u8; length];
    let status = unsafe {
        BCryptGenRandom(
            ptr::null_mut(),
            buffer.as_mut_ptr(),
            length_u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(CoreError::new(
            ErrorCode::Internal,
            "无法生成安全随机数，请稍后重试。",
        ));
    }
    Ok(buffer)
}
