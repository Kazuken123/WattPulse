//! Platform OS-backed credential/secret protection.
//!
//! - Windows: Current-user DPAPI (`CryptProtectData` / `CryptUnprotectData` with
//!   `CRYPTPROTECT_UI_FORBIDDEN` and account-bound application entropy).
//! - macOS / Linux: Fail closed in this build (no CLI process-argument secret
//!   passing or unverified external tool markers) until native OS keyring
//!   bindings are integrated and verified on target OSes.
//!
//! Fail-closed invariant: if the OS credential store is unavailable or fails,
//! `seal` / `unseal` / `delete` return `Err(...)` and NEVER fall back to
//! plaintext or fake obfuscation.

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};

pub const DPAPI_PREFIX: &str = "dpapi:v1:";

pub fn is_sealed_blob(value: &str) -> bool {
    value.trim().starts_with(DPAPI_PREFIX)
}

pub trait SecretBackend {
    fn seal(&self, account: &str, plaintext: &str) -> Result<String, String>;
    fn unseal(&self, account: &str, stored: &str) -> Result<String, String>;
    fn delete(&self, account: &str) -> Result<(), String>;
}

pub struct OsSecretBackend;

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    fn account_entropy(account: &str) -> Vec<u8> {
        format!("wattpulse-os-secret-v1:{}", account.trim()).into_bytes()
    }

    pub fn seal(account: &str, plaintext: &str) -> Result<String, String> {
        let mut data_in = plaintext.as_bytes().to_vec();
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(data_in.len()).map_err(|_| "Secret too large".to_string())?,
            pbData: data_in.as_mut_ptr(),
        };
        let mut entropy_bytes = account_entropy(account);
        let entropy_blob = CRYPT_INTEGER_BLOB {
            cbData: entropy_bytes.len() as u32,
            pbData: entropy_bytes.as_mut_ptr(),
        };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                PCWSTR::null(),
                Some(&entropy_blob),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if let Err(e) = ok {
            return Err(format!("Windows DPAPI CryptProtectData thất bại: {e}"));
        }
        let protected = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let encoded = format!("{DPAPI_PREFIX}{}", B64.encode(slice));
            let _ = LocalFree(HLOCAL(out_blob.pbData.cast()));
            encoded
        };
        Ok(protected)
    }

    pub fn unseal(account: &str, stored: &str) -> Result<String, String> {
        let trimmed = stored.trim();
        let b64_part = trimmed
            .strip_prefix(DPAPI_PREFIX)
            .ok_or_else(|| "Định dạng bí mật không phải DPAPI hợp lệ (từ chối plaintext).".to_string())?;
        let mut cipher = B64
            .decode(b64_part)
            .map_err(|e| format!("Giải mã base64 DPAPI thất bại: {e}"))?;
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(cipher.len()).map_err(|_| "Ciphertext too large".to_string())?,
            pbData: cipher.as_mut_ptr(),
        };
        let mut entropy_bytes = account_entropy(account);
        let entropy_blob = CRYPT_INTEGER_BLOB {
            cbData: entropy_bytes.len() as u32,
            pbData: entropy_bytes.as_mut_ptr(),
        };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                None,
                Some(&entropy_blob),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if let Err(e) = ok {
            return Err(format!("Windows DPAPI CryptUnprotectData thất bại: {e}"));
        }
        let plain = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let s = String::from_utf8(slice.to_vec())
                .map_err(|e| format!("Dữ liệu DPAPI không phải UTF-8 hợp lệ: {e}"));
            let _ = LocalFree(HLOCAL(out_blob.pbData.cast()));
            s
        }?;
        Ok(plain)
    }

    pub fn delete(_account: &str) -> Result<(), String> {
        // DPAPI blobs live inside SQLite meta and are removed transactionally on delete.
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    pub fn seal(_account: &str, _plaintext: &str) -> Result<String, String> {
        Err("Kho lưu trữ bí mật OS trên nền tảng này chưa được bật an toàn trong bản build hiện tại (từ chối lưu plaintext).".into())
    }
    pub fn unseal(_account: &str, _stored: &str) -> Result<String, String> {
        Err("Kho lưu trữ bí mật OS trên nền tảng này chưa được bật an toàn trong bản build hiện tại.".into())
    }
    pub fn delete(_account: &str) -> Result<(), String> {
        Ok(())
    }
}

impl SecretBackend for OsSecretBackend {
    fn seal(&self, account: &str, plaintext: &str) -> Result<String, String> {
        imp::seal(account, plaintext)
    }

    fn unseal(&self, account: &str, stored: &str) -> Result<String, String> {
        imp::unseal(account, stored)
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        imp::delete(account)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingBackend;
    impl SecretBackend for FailingBackend {
        fn seal(&self, _account: &str, _plaintext: &str) -> Result<String, String> {
            Err("simulated keyring locked".into())
        }
        fn unseal(&self, _account: &str, _stored: &str) -> Result<String, String> {
            Err("simulated keyring locked".into())
        }
        fn delete(&self, _account: &str) -> Result<(), String> {
            Err("simulated delete failed".into())
        }
    }

    #[test]
    fn failing_keyring_never_falls_back_to_plaintext() {
        let b = FailingBackend;
        assert!(b.seal("enterprise_device_token", "wp_dev_123").is_err());
        assert!(b.unseal("enterprise_device_token", "wp_dev_123").is_err());
        assert!(b.delete("enterprise_device_token").is_err());
        assert!(!is_sealed_blob("wp_dev_123"));
        assert!(is_sealed_blob("dpapi:v1:abc"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_dpapi_binds_account_entropy_and_rejects_plaintext_or_cross_account() {
        let b = OsSecretBackend;
        let secret = "wp_dev_synthetic_token_987654321";
        let sealed = b.seal("enterprise_device_token", secret).expect("DPAPI seal");
        assert!(sealed.starts_with(DPAPI_PREFIX));
        assert!(!sealed.contains(secret));

        let unsealed = b
            .unseal("enterprise_device_token", &sealed)
            .expect("DPAPI unseal");
        assert_eq!(unsealed, secret);

        // Cross-account unseal MUST fail because entropy is bound to account
        assert!(b.unseal("smart_plug_secret", &sealed).is_err());

        // Plaintext and corrupted blobs MUST fail closed
        assert!(b.unseal("enterprise_device_token", secret).is_err());
        assert!(b.unseal("enterprise_device_token", "dpapi:v1:not-valid!").is_err());
    }
}
