use aes::cipher::{
    BlockDecryptMut, BlockEncrypt, BlockEncryptMut, KeyInit, KeyIvInit, block_padding::NoPadding,
};
use anyhow::{Result, bail, ensure};
use hmac::{Hmac, Mac};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Sha1,
    Sha256,
}

impl Hash {
    pub fn output_len(self) -> usize {
        match self {
            Self::Sha1 => 20,
            Self::Sha256 => 32,
        }
    }
    pub fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            Self::Sha1 => Sha1::digest(data).to_vec(),
            Self::Sha256 => Sha256::digest(data).to_vec(),
        }
    }
    pub fn mac(self, key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
        macro_rules! run {
            ($t:ty) => {{
                // INFALLIBLE: HMAC accepts keys of any length.
                let mut h = <Hmac<$t> as Mac>::new_from_slice(key).expect("HMAC accepts any key");
                for part in parts {
                    h.update(part);
                }
                h.finalize().into_bytes().to_vec()
            }};
        }
        match self {
            Self::Sha1 => run!(Sha1),
            Self::Sha256 => run!(Sha256),
        }
    }
}

pub fn equal(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0; N];
    getrandom::fill(&mut out).map_err(|_| anyhow::anyhow!("OS random number generation failed"))?;
    Ok(out)
}

pub fn aes_block(key: &[u8], block: &mut [u8; 16]) -> Result<()> {
    macro_rules! run {
        ($t:ty) => {
            <$t>::new_from_slice(key)?.encrypt_block(block.into())
        };
    }
    match key.len() {
        16 => run!(aes::Aes128),
        24 => run!(aes::Aes192),
        32 => run!(aes::Aes256),
        _ => bail!("Invalid AES key length"),
    }
    Ok(())
}

pub fn cbc_encrypt(key: &[u8], iv: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        plain.len().is_multiple_of(16) && !plain.is_empty(),
        "Unaligned AES plaintext"
    );
    macro_rules! run {
        ($t:ty) => {
            cbc::Encryptor::<$t>::new_from_slices(key, iv)?
                .encrypt_padded_vec_mut::<NoPadding>(plain)
        };
    }
    Ok(match key.len() {
        16 => run!(aes::Aes128),
        32 => run!(aes::Aes256),
        _ => bail!("Unsupported AES key length"),
    })
}

pub fn cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(
        !data.is_empty() && data.len().is_multiple_of(16),
        "Unaligned AES ciphertext"
    );
    macro_rules! run {
        ($t:ty) => {
            cbc::Decryptor::<$t>::new_from_slices(key, iv)?
                .decrypt_padded_vec_mut::<NoPadding>(data)
                .map_err(|_| anyhow::anyhow!("AES decryption failed"))?
        };
    }
    Ok(Zeroizing::new(match key.len() {
        16 => run!(aes::Aes128),
        32 => run!(aes::Aes256),
        _ => bail!("Unsupported AES key length"),
    }))
}

/// Port of utilsdll.dll 7.4.3.4726, 0x1800073a0 and 0x18000b580.
/// Format is WinZip AES: PBKDF2-SHA1(1000), little-endian CTR starting at 1,
/// a two-byte password verifier, and HMAC-SHA1(ciphertext)[0..10].
pub fn decrypt_encx(value: &str, password: &str) -> Result<Zeroizing<String>> {
    let Some(encoded) = value.strip_prefix("EncX ") else {
        ensure!(
            !value.starts_with("Enc"),
            "Unsupported FortiClient secret encoding"
        );
        return Ok(Zeroizing::new(value.to_owned()));
    };
    ensure!(
        password.is_ascii() && (8..=128).contains(&password.len()),
        "Export password must be 8..128 ASCII bytes for this importer"
    );
    let key_len = match password.len() {
        8..=31 => 16,
        32..=47 => 24,
        _ => 32,
    };
    let salt_len = key_len / 2;
    let input = hex::decode(encoded.trim()).map_err(|_| anyhow::anyhow!("Invalid EncX hex"))?;
    ensure!(input.len() >= salt_len + 12, "Truncated EncX value");
    let mut keys = Zeroizing::new(vec![0; 2 * key_len + 2]);
    pbkdf2::pbkdf2_hmac::<Sha1>(password.as_bytes(), &input[..salt_len], 1000, &mut keys);
    ensure!(
        equal(&keys[2 * key_len..], &input[salt_len..salt_len + 2]),
        "Incorrect config password"
    );
    let body = &input[salt_len + 2..input.len() - 10];
    let tag = Hash::Sha1.mac(&keys[key_len..2 * key_len], &[body]);
    ensure!(
        equal(&tag[..10], &input[input.len() - 10..]),
        "Config secret integrity check failed"
    );
    let mut plain = Zeroizing::new(body.to_vec());
    for (i, chunk) in plain.chunks_mut(16).enumerate() {
        let mut block = [0; 16];
        block[..8].copy_from_slice(&((i as u64) + 1).to_le_bytes());
        aes_block(&keys[..key_len], &mut block)?;
        for (dst, src) in chunk.iter_mut().zip(block) {
            *dst ^= src;
        }
    }
    let text =
        std::str::from_utf8(&plain).map_err(|_| anyhow::anyhow!("Config secret is not UTF-8"))?;
    Ok(Zeroizing::new(text.trim_end_matches('\0').to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_encx_vectors_and_tampering() {
        #[derive(serde::Deserialize)]
        struct Vector {
            password: String,
            plain: String,
            encoded: String,
        }
        let cases: Vec<Vector> =
            serde_json::from_str(include_str!("../tests/fixtures/encx.json")).unwrap();
        assert_eq!(cases.len(), 24);
        for case in cases {
            assert_eq!(
                &*decrypt_encx(&case.encoded, &case.password).unwrap(),
                &case.plain
            );
            let raw = hex::decode(case.encoded.strip_prefix("EncX ").unwrap()).unwrap();
            for length in 0..raw.len() {
                assert!(
                    decrypt_encx(
                        &format!("EncX {}", hex::encode(&raw[..length])),
                        &case.password
                    )
                    .is_err()
                );
            }
            let mut bad = raw.clone();
            let last = bad.len() - 1;
            bad[last] ^= 1;
            assert!(decrypt_encx(&format!("EncX {}", hex::encode(bad)), &case.password).is_err());
            assert!(decrypt_encx(&case.encoded, &"x".repeat(case.password.len())).is_err());
        }
    }
    #[test]
    fn rfc2202_hmac() {
        assert_eq!(
            hex::encode(Hash::Sha1.mac(&[0x0b; 20], &[b"Hi There"])),
            "b617318655057264e28bc0b6fb378c8ef146be00"
        );
    }
    #[test]
    fn nist_aes_cbc() {
        let key = hex::decode("2b7e151628aed2a6abf7158809cf4f3c").unwrap();
        let iv = hex::decode("000102030405060708090a0b0c0d0e0f").unwrap();
        let plain = hex::decode("6bc1bee22e409f96e93d7e117393172a").unwrap();
        let cipher = cbc_encrypt(&key, &iv, &plain).unwrap();
        assert_eq!(hex::encode(&cipher), "7649abac8119b246cee98e9b12e9197d");
        assert_eq!(&*cbc_decrypt(&key, &iv, &cipher).unwrap(), &plain);
    }
}
