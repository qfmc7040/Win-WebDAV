//! 当前用户范围的 DPAPI 加密/解密封装（CryptProtectData / CryptUnprotectData）。
//!
//! 仅作为 winwebdav-core 内部实现；明文不离开调用栈与 SecretString，密文为 DPAPI 原始输出字节。
//! 使用 CRYPTPROTECT_UI_FORBIDDEN，不设置 CRYPTPROTECT_LOCAL_MACHINE，不附加额外熵。

use std::ptr;

use windows_sys::Win32::Foundation::{GetLastError, LocalFree, HLOCAL};
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::secret::SecretString;

fn zeroize_bytes(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: byte 指向本函数独占的缓冲区；volatile 写降低清零被优化删除的可能。
        unsafe { ptr::write_volatile(byte, 0) };
    }
}

fn dpapi_error(action: &str, raw: u32) -> CoreError {
    let message = if raw == 0 {
        format!(
            "凭证保护失败：{action}失败，Windows 数据保护接口未返回更多信息，请稍后重试或重新输入密码。"
        )
    } else {
        format!("凭证保护失败：{action}失败（Windows DPAPI 错误码 {raw}），请重新输入密码后重试。")
    };
    if raw == 0 {
        CoreError::new(ErrorCode::CredentialProtectionFailed, message)
    } else {
        CoreError::with_win32(ErrorCode::CredentialProtectionFailed, message, raw)
    }
}

/// 用当前用户 DPAPI 加密 UTF-8 明文，返回原始二进制密文（不落盘、不打印）。
pub(crate) fn protect(plaintext: &str) -> CoreResult<Vec<u8>> {
    let bytes = plaintext.as_bytes();
    let length = u32::try_from(bytes.len()).map_err(|_| {
        CoreError::new(
            ErrorCode::CredentialProtectionFailed,
            "凭证保护失败：密码长度超出 DPAPI 可处理范围，请缩短密码后重试。",
        )
    })?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: length,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        let raw = unsafe { GetLastError() };
        return Err(dpapi_error("加密", raw));
    }

    let result = if output.pbData.is_null() || output.cbData == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() }
    };
    if !output.pbData.is_null() {
        unsafe {
            LocalFree(output.pbData as HLOCAL);
        };
    }
    if result.is_empty() {
        return Err(CoreError::new(
            ErrorCode::CredentialProtectionFailed,
            "凭证保护失败：DPAPI 未返回有效密文，请稍后重试。",
        ));
    }
    Ok(result)
}

/// 用当前用户 DPAPI 解密原始密文为 UTF-8 SecretString；输出缓冲区使用后立即清零释放。
pub(crate) fn unprotect(blob: &[u8]) -> CoreResult<SecretString> {
    if blob.is_empty() {
        return Err(CoreError::new(
            ErrorCode::CredentialProtectionFailed,
            "凭证保护失败：已保存的密文为空或已损坏，请重新输入密码并再次记住密码。",
        ));
    }
    let length = u32::try_from(blob.len()).map_err(|_| {
        CoreError::new(
            ErrorCode::CredentialProtectionFailed,
            "凭证保护失败：已保存的密文格式无效，请重新输入密码并再次记住密码。",
        )
    })?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: length,
        pbData: blob.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            ptr::null_mut(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        let raw = unsafe { GetLastError() };
        return Err(dpapi_error("解密", raw));
    }

    let mut plain = Vec::new();
    if !output.pbData.is_null() {
        let plain_length = output.cbData as usize;
        unsafe {
            let slice = std::slice::from_raw_parts_mut(output.pbData, plain_length);
            plain.extend_from_slice(slice);
            zeroize_bytes(slice);
            LocalFree(output.pbData as HLOCAL);
        };
    } else if output.cbData != 0 {
        return Err(CoreError::new(
            ErrorCode::CredentialProtectionFailed,
            "凭证保护失败：解密结果格式无效，请重新输入密码。",
        ));
    }

    match String::from_utf8(plain) {
        Ok(text) => Ok(SecretString::new(text)),
        Err(error) => {
            let mut bytes = error.into_bytes();
            zeroize_bytes(&mut bytes);
            Err(CoreError::new(
                ErrorCode::CredentialProtectionFailed,
                "凭证保护失败：无法解密已保存的密码（密文可能已损坏或属于其他 Windows 用户），请重新输入密码并再次记住密码。",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENTINEL: &str = "core-test-DPAPI-sentinel-密码-9f3a-!@#";

    #[test]
    fn dpapi_encrypt_decrypt_roundtrip_current_user() {
        let blob = protect(SENTINEL).expect("DPAPI protect must succeed in current user session");
        assert!(!blob.is_empty());
        assert!(
            !blob
                .windows(SENTINEL.len())
                .any(|window| window == SENTINEL.as_bytes()),
            "raw DPAPI blob must not contain plaintext"
        );
        let recovered = unprotect(&blob).expect("DPAPI unprotect must succeed");
        assert_eq!(recovered.expose_secret(), SENTINEL);
        assert_eq!(format!("{recovered:?}"), "SecretString(\"<redacted>\")");
    }

    #[test]
    fn dpapi_roundtrips_empty_and_unicode_passwords() {
        for sample in ["", " ", "pässwörd-中文-🔐", "line1\nline2\ttab"] {
            let blob = protect(sample).expect("protect sample");
            let recovered = unprotect(&blob).expect("unprotect sample");
            assert_eq!(recovered.expose_secret(), sample, "sample {sample:?}");
        }
    }

    #[test]
    fn dpapi_ciphertext_is_nondeterministic_and_bound_to_blob() {
        let first = protect("same-secret").expect("first protect");
        let second = protect("same-secret").expect("second protect");
        assert_ne!(first, second, "DPAPI output should be randomized");
        assert_eq!(
            unprotect(&first).expect("unprotect first").expose_secret(),
            "same-secret"
        );
        assert_eq!(
            unprotect(&second)
                .expect("unprotect second")
                .expose_secret(),
            "same-secret"
        );
    }

    #[test]
    fn dpapi_rejects_empty_and_corrupted_blobs() {
        let empty = unprotect(&[]).expect_err("empty blob must fail");
        assert_eq!(empty.code, ErrorCode::CredentialProtectionFailed);
        let garbage =
            unprotect(b"this is not a valid dpapi ciphertext").expect_err("garbage fails");
        assert_eq!(garbage.code, ErrorCode::CredentialProtectionFailed);
        assert!(!garbage.message.contains(SENTINEL));
        let mut blob = protect(SENTINEL).expect("protect");
        let last = blob.len() - 5;
        for byte in &mut blob[last..] {
            *byte ^= 0xff;
        }
        let tampered = unprotect(&blob).expect_err("tampered blob must fail");
        assert_eq!(tampered.code, ErrorCode::CredentialProtectionFailed);
        assert!(!tampered.message.contains(SENTINEL));
    }
}
