use anyhow::{Context, Result, ensure};
use fortifast_core::profile::ManualProfile;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use zeroize::Zeroizing;

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedProfile {
    pub id: u64,
    pub profile: ManualProfile,
    pub password: String,
    pub otp_uri: String,
    pub auto_connect: bool,
    pub auto_retry: bool,
    pub max_retries: u32,
}
impl Default for SavedProfile {
    fn default() -> Self {
        Self {
            id: 0,
            profile: ManualProfile::default(),
            password: String::new(),
            otp_uri: String::new(),
            auto_connect: false,
            auto_retry: true,
            max_retries: 10,
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
pub struct Store {
    pub profiles: Vec<SavedProfile>,
}
pub(crate) fn data_dir() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is unavailable")?)
            .join("FortiFast"),
    )
}

impl Store {
    fn path() -> Result<PathBuf> {
        Ok(data_dir()?.join("profiles.dat"))
    }
    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        if !path.exists() {
            return Ok(Self::default());
        }
        ensure!(
            std::fs::metadata(&path)?.len() < 16 * 1024 * 1024,
            "Profile store exceeds 16 MiB"
        );
        let encrypted = std::fs::read(path)?;
        let plain = protect(&encrypted, false)?;
        serde_json::from_slice(&plain)
            .map_err(|_| anyhow::anyhow!("Invalid encrypted profile store"))
    }
    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        self.save_at(&path)
    }
    fn save_at(&self, path: &std::path::Path) -> Result<()> {
        std::fs::create_dir_all(path.parent().context("Missing store directory")?)?;
        let plain = Zeroizing::new(serde_json::to_vec(self)?);
        let encrypted = protect(&plain, true)?;
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, &encrypted)?;
        std::fs::rename(temporary, path)?;
        Ok(())
    }
}
fn protect(input: &[u8], encrypt: bool) -> Result<Zeroizing<Vec<u8>>> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let source = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len())?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI borrows input for the synchronous call and allocates the output with LocalAlloc.
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &source,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &source,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    ensure!(
        ok != 0,
        "Windows could not {} the profile store for this account",
        if encrypt { "encrypt" } else { "decrypt" }
    );
    // SAFETY: The successful DPAPI call returns cbData readable bytes, owned until LocalFree.
    let result = unsafe {
        let result = Zeroizing::new(
            std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec(),
        );
        std::ptr::write_bytes(output.pbData, 0, output.cbData as usize);
        LocalFree(output.pbData.cast());
        result
    };
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn account_encryption_roundtrip_and_tamper_rejection() {
        let secret = b"synthetic secret for DPAPI test";
        let mut encrypted = protect(secret, true).unwrap();
        assert!(!encrypted.windows(secret.len()).any(|w| w == secret));
        assert_eq!(&*protect(&encrypted, false).unwrap(), secret);
        let end = encrypted.len() - 1;
        encrypted[end] ^= 1;
        assert!(protect(&encrypted, false).is_err());
    }
    #[test]
    fn persist_and_replace_remain_encrypted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profiles.dat");
        let mut store = Store {
            profiles: vec![SavedProfile {
                password: "synthetic-password".into(),
                ..Default::default()
            }],
        };
        store.save_at(&path).unwrap();
        store.profiles[0].profile.name = "Edited profile".into();
        store.save_at(&path).unwrap();
        let data = std::fs::read(&path).unwrap();
        assert!(!data.windows(18).any(|w| w == b"synthetic-password"));
        let recovered: Store = serde_json::from_slice(&protect(&data, false).unwrap()).unwrap();
        assert_eq!(recovered.profiles[0].profile.name, "Edited profile");
        assert_eq!(recovered.profiles[0].max_retries, 10);
    }
}
