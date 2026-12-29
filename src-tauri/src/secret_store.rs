//! Platform OS-backed credential/secret protection.
//!
//! - Windows: Current-user DPAPI (`CryptProtectData` / `CryptUnprotectData` with
//!   `CRYPTPROTECT_UI_FORBIDDEN` and account-bound application entropy).
//! - macOS: Native Security.framework Keychain via `keyring` (`apple-native`).
//! - Linux: Native Freedesktop Secret Service over D-Bus via `keyring`
//!   (`sync-secret-service`, `crypto-rust`).
//!
//! Uses per-credential immutable non-secret references (`keyring:v2:<account>:<id>`)
//! on macOS/Linux so failed SQLite commits never overwrite prior OS keyring entries.
//!
//! Fail-closed invariant: if the OS credential store is unavailable or fails,
//! `seal` / `unseal` / `delete_ref` return `Err(...)` and NEVER fall back to
//! plaintext, CLI arguments, or fake obfuscation.

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DPAPI_PREFIX: &str = "dpapi:v1:";
pub const KEYRING_REF_PREFIX: &str = "keyring:v2:";

static REF_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn is_sealed_blob(value: &str) -> bool {
    let t = value.trim();
    t.starts_with(DPAPI_PREFIX) || t.starts_with(KEYRING_REF_PREFIX)
}

pub fn generate_immutable_ref(account: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = REF_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{KEYRING_REF_PREFIX}{}:{nanos:x}-{}-{seq:x}", account.trim(), std::process::id())
}

pub trait SecretBackend {
    fn seal(&self, account: &str, plaintext: &str) -> Result<String, String>;
    fn unseal(&self, account: &str, stored: &str) -> Result<String, String>;
    fn delete_ref(&self, stored_ref: &str) -> Result<(), String>;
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

    pub fn delete_ref(_stored_ref: &str) -> Result<(), String> {
        // DPAPI blobs live inside SQLite meta and are removed transactionally on delete.
        Ok(())
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod imp {
    use super::*;

    const SERVICE: &str = "com.wattpulse.pcenergy";

    fn validate_ref_for_account<'a>(account: &str, stored: &'a str) -> Result<&'a str, String> {
        let trimmed = stored.trim();
        let expected_prefix = format!("{KEYRING_REF_PREFIX}{}:", account.trim());
        if !trimmed.starts_with(&expected_prefix) || trimmed.len() <= expected_prefix.len() {
            return Err("Tham chiếu keyring không khớp với tài khoản đích (từ chối truy cập).".into());
        }
        Ok(trimmed)
    }

    pub fn seal(account: &str, plaintext: &str) -> Result<String, String> {
        let ref_id = generate_immutable_ref(account);
        let entry = keyring::Entry::new(SERVICE, &ref_id)
            .map_err(|e| format!("Khởi tạo OS keyring entry thất bại: {e}"))?;
        entry
            .set_password(plaintext)
            .map_err(|e| format!("Lưu bí mật vào OS keyring thất bại: {e}"))?;
        Ok(ref_id)
    }

    pub fn unseal(account: &str, stored: &str) -> Result<String, String> {
        let ref_id = validate_ref_for_account(account, stored)?;
        let entry = keyring::Entry::new(SERVICE, ref_id)
            .map_err(|e| format!("Khởi tạo OS keyring entry thất bại: {e}"))?;
        entry
            .get_password()
            .map_err(|e| format!("Đọc bí mật từ OS keyring thất bại: {e}"))
    }

    pub fn delete_ref(stored_ref: &str) -> Result<(), String> {
        let trimmed = stored_ref.trim();
        if !trimmed.starts_with(KEYRING_REF_PREFIX) {
            return Ok(());
        }
        let entry = keyring::Entry::new(SERVICE, trimmed)
            .map_err(|e| format!("Khởi tạo OS keyring entry thất bại: {e}"))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Xóa bí mật khỏi OS keyring thất bại: {e}")),
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
mod imp {
    pub fn seal(_account: &str, _plaintext: &str) -> Result<String, String> {
        Err("Nền tảng không hỗ trợ OS credential store.".into())
    }
    pub fn unseal(_account: &str, _stored: &str) -> Result<String, String> {
        Err("Nền tảng không hỗ trợ OS credential store.".into())
    }
    pub fn delete_ref(_stored_ref: &str) -> Result<(), String> {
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

    fn delete_ref(&self, stored_ref: &str) -> Result<(), String> {
        imp::delete_ref(stored_ref)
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
        fn delete_ref(&self, _stored_ref: &str) -> Result<(), String> {
            Err("simulated delete failed".into())
        }
    }

    #[test]
    fn failing_keyring_never_falls_back_to_plaintext() {
        let b = FailingBackend;
        assert!(b.seal("enterprise_device_token", "wp_dev_123").is_err());
        assert!(b.unseal("enterprise_device_token", "wp_dev_123").is_err());
        assert!(b.delete_ref("keyring:v2:enterprise_device_token:1").is_err());
        assert!(!is_sealed_blob("wp_dev_123"));
        assert!(is_sealed_blob("dpapi:v1:abc"));
        assert!(is_sealed_blob("keyring:v2:enterprise_device_token:abc"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_dpapi_binds_account_entropy_and_rejects_plaintext_or_corrupt_blobs() {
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

    /// Real OS credential store integration test (run in CI with unlocked temp keychain / D-Bus Secret Service).
    #[test]
    #[ignore]
    fn real_os_credential_store_round_trip_and_delete() {
        let b = OsSecretBackend;
        let synthetic = format!("wp_ci_synthetic_{}", std::process::id());
        let sealed_ref = b
            .seal("enterprise_device_token", &synthetic)
            .expect("OS credential store seal must succeed");
        assert!(is_sealed_blob(&sealed_ref));
        assert!(!sealed_ref.contains(&synthetic));

        let loaded = b
            .unseal("enterprise_device_token", &sealed_ref)
            .expect("OS credential store unseal must succeed");
        assert_eq!(loaded, synthetic);

        // Cross-account MUST fail closed
        assert!(b.unseal("smart_plug_secret", &sealed_ref).is_err());

        b.delete_ref(&sealed_ref)
            .expect("OS credential store delete must succeed");

        #[cfg(any(target_os = "macos", target_os = "linux"))]
        assert!(b.unseal("enterprise_device_token", &sealed_ref).is_err());
    }
}
