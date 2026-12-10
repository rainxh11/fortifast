use crate::crypto::Hash;
use anyhow::{Context, Result, bail, ensure};
use data_encoding::BASE32_NOPAD;
use url::Url;
use zeroize::Zeroizing;

pub struct Totp {
    secret: Zeroizing<Vec<u8>>,
    hash: Hash,
    digits: u32,
    period: u64,
}

impl Totp {
    pub fn parse(uri: &str) -> Result<Self> {
        let uri = Url::parse(uri).map_err(|_| anyhow::anyhow!("Invalid OTP URI"))?;
        ensure!(
            uri.scheme() == "otpauth" && uri.host_str() == Some("totp"),
            "Expected an otpauth://totp URI"
        );
        let mut secret = None;
        let mut hash = Hash::Sha1;
        let mut digits = 6;
        let mut period = 30;
        let mut seen = std::collections::HashSet::new();
        for (k, v) in uri.query_pairs() {
            ensure!(seen.insert(k.to_string()), "Duplicate OTP parameter");
            match k.as_ref() {
                "secret" => {
                    secret = Some(Zeroizing::new(
                        BASE32_NOPAD
                            .decode(v.trim_end_matches('=').to_ascii_uppercase().as_bytes())
                            .map_err(|_| anyhow::anyhow!("Invalid OTP base32 secret"))?,
                    ))
                }
                "algorithm" => {
                    hash = match v.to_ascii_uppercase().as_str() {
                        "SHA1" => Hash::Sha1,
                        "SHA256" => Hash::Sha256,
                        _ => bail!("Unsupported OTP hash"),
                    }
                }
                "digits" => {
                    digits = v
                        .parse()
                        .map_err(|_| anyhow::anyhow!("Invalid OTP digits"))?
                }
                "period" => {
                    period = v
                        .parse()
                        .map_err(|_| anyhow::anyhow!("Invalid OTP period"))?
                }
                "issuer" => {}
                _ => bail!("Unknown OTP parameter"),
            }
        }
        let secret = secret.context("OTP secret missing")?;
        ensure!(
            !secret.is_empty() && matches!(digits, 6 | 8) && (1..=3600).contains(&period),
            "Invalid OTP parameters"
        );
        Ok(Self {
            secret,
            hash,
            digits,
            period,
        })
    }
    pub fn at(&self, seconds: u64) -> String {
        let h = self
            .hash
            .mac(&self.secret, &[&(seconds / self.period).to_be_bytes()]);
        let offset = usize::from(h[h.len() - 1] & 15);
        let value = u32::from_be_bytes([h[offset], h[offset + 1], h[offset + 2], h[offset + 3]])
            & 0x7fffffff;
        format!(
            "{:0width$}",
            value % 10u32.pow(self.digits),
            width = self.digits as usize
        )
    }
    pub fn now(&self) -> Result<Zeroizing<String>> {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        if self.period - seconds % self.period < 3 {
            std::thread::sleep(std::time::Duration::from_secs(
                self.period - seconds % self.period,
            ));
        }
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        Ok(Zeroizing::new(self.at(seconds)))
    }
}

/// Supplies a fresh code only when the gateway requests it. A provider may prompt a user.
pub trait OtpProvider {
    fn code(&mut self) -> Result<Zeroizing<String>>;
}
impl OtpProvider for Totp {
    fn code(&mut self) -> Result<Zeroizing<String>> {
        self.now()
    }
}
impl<F: FnMut() -> Result<Zeroizing<String>>> OtpProvider for F {
    fn code(&mut self) -> Result<Zeroizing<String>> {
        self()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rfc6238() {
        let otp =
            Totp::parse("otpauth://totp/test?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&digits=8")
                .unwrap();
        for (t, code) in [
            (59, "94287082"),
            (1111111109, "07081804"),
            (1111111111, "14050471"),
            (1234567890, "89005924"),
            (2000000000, "69279037"),
            (20000000000, "65353130"),
        ] {
            assert_eq!(otp.at(t), code);
        }
    }
    #[test]
    fn rejects_bad_inputs() {
        for s in [
            "otpauth://hotp/a?secret=AA",
            "otpauth://totp/a?secret=AA&period=0",
            "otpauth://totp/a?secret=AA&secret=BB",
        ] {
            assert!(Totp::parse(s).is_err());
        }
    }
}
