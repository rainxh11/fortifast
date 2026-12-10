//! Editable profile format used by both front ends; secrets must be protected when persisted.
use crate::{
    config::{Profile, Proposal},
    crypto::Hash,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{net::Ipv4Addr, path::Path};
use zeroize::Zeroizing;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ManualProfile {
    pub name: String,
    pub description: String,
    pub gateway: String,
    pub port: u16,
    pub username: String,
    pub preshared_key: String,
    pub local_id: String,
    pub peer_id: String,
    pub phase1: Vec<String>,
    pub phase2: Vec<String>,
    pub dh_group: u16,
    pub pfs: bool,
    pub pfs_group: u16,
    pub ike_lifetime: u32,
    pub esp_lifetime: u32,
    pub esp_lifetime_kb: Option<u64>,
    pub dead_peer_detection: bool,
    pub routes: Vec<String>,
}
impl Default for ManualProfile {
    fn default() -> Self {
        Self {
            name: "New VPN".into(),
            description: String::new(),
            gateway: String::new(),
            port: 500,
            username: String::new(),
            preshared_key: String::new(),
            local_id: String::new(),
            peer_id: String::new(),
            phase1: vec!["AES128|SHA1".into(), "AES256|SHA256".into()],
            phase2: vec!["AES128|SHA1".into(), "AES256|SHA256".into()],
            dh_group: 14,
            pfs: true,
            pfs_group: 14,
            ike_lifetime: 86400,
            esp_lifetime: 43200,
            esp_lifetime_kb: None,
            dead_peer_detection: true,
            routes: vec!["0.0.0.0/0".into()],
        }
    }
}
impl ManualProfile {
    pub fn load(path: &Path) -> Result<Self> {
        ensure!(
            std::fs::metadata(path)?.len() <= 1024 * 1024,
            "Manual profile exceeds 1 MiB"
        );
        let data = Zeroizing::new(std::fs::read_to_string(path)?);
        toml::from_str(&data).map_err(|_| anyhow::anyhow!("Invalid manual profile TOML"))
    }
    pub fn build(&self) -> Result<Profile> {
        ensure!(
            !self.name.trim().is_empty() && !self.gateway.trim().is_empty() && self.port > 0,
            "Name, gateway and a nonzero port are required"
        );
        ensure!(
            !self.username.is_empty() && !self.preshared_key.is_empty(),
            "Username and preshared key are required"
        );
        ensure!(
            !self.gateway.chars().any(|c| c.is_control()
                || c.is_whitespace()
                || matches!(c, '\'' | '"' | '`' | '$' | ';' | '\\' | '/')),
            "Invalid gateway hostname or IPv4 address"
        );
        ensure!(
            matches!(self.dh_group, 2 | 5 | 14 | 19 | 20)
                && (!self.pfs || matches!(self.pfs_group, 2 | 5 | 14 | 19 | 20)),
            "Supported DH groups: 2, 5, 14, 19, 20"
        );
        ensure!(
            (60..=604800).contains(&self.ike_lifetime)
                && (60..=604800).contains(&self.esp_lifetime),
            "SA lifetimes must be 60..604800 seconds"
        );
        ensure!(
            self.esp_lifetime_kb.is_none_or(|n| n >= 64),
            "Byte lifetime must be at least 64 KB"
        );
        let proposals = |values: &[String]| -> Result<Vec<Proposal>> {
            ensure!(
                !values.is_empty() && values.len() <= 16,
                "Expected 1..16 proposals"
            );
            values.iter().map(|v| Proposal::parse(v)).collect()
        };
        let routes = self
            .routes
            .iter()
            .map(|route| -> Result<_> {
                let (addr, prefix) = route
                    .trim()
                    .split_once('/')
                    .ok_or_else(|| anyhow::anyhow!("Routes must use IPv4/prefix notation"))?;
                let addr: Ipv4Addr = addr
                    .parse()
                    .map_err(|_| anyhow::anyhow!("Invalid route IPv4 address"))?;
                let prefix: u8 = prefix
                    .parse()
                    .map_err(|_| anyhow::anyhow!("Invalid route prefix"))?;
                ensure!(prefix <= 32, "IPv4 route prefix exceeds 32");
                let mask = u32::MAX.checked_shl(u32::from(32 - prefix)).unwrap_or(0);
                Ok((Ipv4Addr::from(u32::from(addr) & mask), prefix))
            })
            .collect::<Result<Vec<_>>>()?;
        ensure!(!routes.is_empty(), "At least one IPv4 route is required");
        Ok(Profile {
            name: self.name.clone(),
            server: self.gateway.clone(),
            port: self.port,
            username: Zeroizing::new(self.username.clone()),
            psk: Zeroizing::new(self.preshared_key.clone()),
            local_id: self.local_id.clone(),
            peer_id: self.peer_id.clone(),
            ike: proposals(&self.phase1)?,
            esp: proposals(&self.phase2)?,
            group: self.dh_group,
            pfs: self.pfs,
            pfs_group: self.pfs_group,
            ike_lifetime: self.ike_lifetime,
            esp_lifetime: self.esp_lifetime,
            esp_lifetime_kb: self.esp_lifetime_kb,
            dead_peer_detection: self.dead_peer_detection,
            routes,
        })
    }
    pub fn from_import(profile: &Profile) -> Self {
        let proposal = |p: &Proposal| {
            format!(
                "AES{}|{}",
                p.key_len * 8,
                if p.hash == Hash::Sha1 {
                    "SHA1"
                } else {
                    "SHA256"
                }
            )
        };
        Self {
            name: profile.name.clone(),
            gateway: profile.server.clone(),
            port: profile.port,
            username: profile.username.to_string(),
            preshared_key: profile.psk.to_string(),
            local_id: profile.local_id.clone(),
            peer_id: profile.peer_id.clone(),
            phase1: profile.ike.iter().map(proposal).collect(),
            phase2: profile.esp.iter().map(proposal).collect(),
            dh_group: profile.group,
            pfs: profile.pfs,
            pfs_group: profile.pfs_group,
            ike_lifetime: profile.ike_lifetime,
            esp_lifetime: profile.esp_lifetime,
            esp_lifetime_kb: profile.esp_lifetime_kb,
            dead_peer_detection: profile.dead_peer_detection,
            routes: profile
                .routes
                .iter()
                .map(|(a, p)| format!("{a}/{p}"))
                .collect(),
            ..Self::default()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_validation_and_import_roundtrip() {
        let mut p = ManualProfile {
            gateway: "vpn.example.com".into(),
            username: "test".into(),
            preshared_key: "synthetic".into(),
            ..Default::default()
        };
        p.routes = vec!["10.3.2.6/16".into()];
        assert_eq!(
            p.build().unwrap().routes[0],
            (Ipv4Addr::new(10, 3, 0, 0), 16)
        );
        assert_eq!(
            ManualProfile::from_import(&p.build().unwrap()).gateway,
            p.gateway
        );
        p.dh_group = 21;
        assert!(p.build().is_err());
        p.dh_group = 14;
        p.routes = vec!["1.2.3.4/33".into()];
        assert!(p.build().is_err());
    }
}
