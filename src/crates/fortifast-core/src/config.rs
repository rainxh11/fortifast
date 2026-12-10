use crate::crypto::{Hash, decrypt_encx};
use anyhow::{Context, Result, bail, ensure};
use roxmltree::Node;
use serde::Deserialize;
use std::{fs, net::Ipv4Addr, path::Path};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

#[derive(Clone, Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
pub struct Credentials {
    #[serde(default)]
    pub config_password: String,
    #[serde(default)]
    pub vpn_password: String,
    #[serde(default)]
    pub otp_uri: String,
}

impl Credentials {
    pub fn load(path: &Path) -> Result<Self> {
        let text = Zeroizing::new(fs::read_to_string(path).context("Cannot read config.toml")?);
        toml::from_str(&text).map_err(|_| {
            anyhow::anyhow!("Invalid config.toml: expected config_password, vpn_password, otp_uri")
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub key_len: usize,
    pub hash: Hash,
}

impl Proposal {
    pub fn parse(value: &str) -> Result<Self> {
        let (cipher, hash) = value.split_once('|').context("Invalid proposal")?;
        Ok(Self {
            key_len: match cipher {
                "AES128" => 16,
                "AES256" => 32,
                _ => bail!("Unsupported cipher in config"),
            },
            hash: match hash {
                "SHA1" => Hash::Sha1,
                "SHA256" => Hash::Sha256,
                _ => bail!("Unsupported hash in config"),
            },
        })
    }
}

#[derive(Clone)]
pub struct Profile {
    pub name: String,
    pub server: String,
    pub port: u16,
    pub username: Zeroizing<String>,
    pub psk: Zeroizing<String>,
    pub local_id: String,
    pub peer_id: String,
    pub ike: Vec<Proposal>,
    pub esp: Vec<Proposal>,
    pub group: u16,
    pub pfs: bool,
    pub pfs_group: u16,
    pub dead_peer_detection: bool,
    pub esp_lifetime_kb: Option<u64>,
    pub ike_lifetime: u32,
    pub esp_lifetime: u32,
    pub routes: Vec<(Ipv4Addr, u8)>,
}

fn child<'a, 'input>(n: Node<'a, 'input>, name: &str) -> Result<Node<'a, 'input>> {
    n.children()
        .find(|c| c.has_tag_name(name))
        .with_context(|| format!("Missing config field {name}"))
}
fn text<'a, 'input>(n: Node<'a, 'input>, name: &str) -> &'a str {
    n.children()
        .find(|c| c.has_tag_name(name))
        .and_then(|c| c.text())
        .unwrap_or("")
        .trim()
}
fn number(n: Node<'_, '_>, name: &str) -> Result<u32> {
    text(n, name)
        .parse()
        .with_context(|| format!("Invalid numeric config field {name}"))
}
fn proposals(n: Node<'_, '_>) -> Result<Vec<Proposal>> {
    let values: Vec<_> = child(n, "proposals")?
        .children()
        .filter(|c| c.has_tag_name("proposal"))
        .map(|c| Proposal::parse(c.text().unwrap_or("").trim()))
        .collect::<Result<_>>()?;
    ensure!(
        !values.is_empty() && values.len() <= 16,
        "Expected 1..16 proposals"
    );
    Ok(values)
}

impl Profile {
    pub fn load(path: &Path, password: &str, name: Option<&str>) -> Result<Self> {
        ensure!(
            fs::metadata(path)?.len() <= 16 * 1024 * 1024,
            "Config exceeds 16 MiB"
        );
        let xml =
            Zeroizing::new(fs::read_to_string(path).context("Cannot read FortiClient config")?);
        Self::parse(&xml, password, name)
    }
    fn parse(xml: &str, password: &str, name: Option<&str>) -> Result<Self> {
        let doc = roxmltree::Document::parse(xml).map_err(|_| {
            anyhow::anyhow!(
                "Config must be an XML FortiClient export (outer-file encryption is unsupported)"
            )
        })?;
        let profiles: Vec<_> = doc
            .descendants()
            .filter(|n| {
                n.has_tag_name("connection")
                    && n.parent().is_some_and(|p| p.has_tag_name("connections"))
                    && n.ancestors().any(|p| p.has_tag_name("ipsecvpn"))
            })
            .filter(|n| name.is_none_or(|name| text(*n, "name") == name))
            .collect();
        ensure!(
            profiles.len() == 1,
            "Expected exactly one matching IPsec profile; select one with --profile"
        );
        let n = profiles[0];
        let ike = child(n, "ike_settings")?;
        let esp = child(n, "ipsec_settings")?;
        ensure!(
            text(ike, "version") == "1" && text(ike, "mode") == "aggressive",
            "Only IKEv1 aggressive mode is supported"
        );
        ensure!(
            text(ike, "authentication_method") == "Preshared Key",
            "Only PSK authentication is supported"
        );
        ensure!(
            text(ike, "nat_traversal") == "1" && text(ike, "mode_config") == "1",
            "NAT-T and Mode Config are required"
        );
        ensure!(
            text(ike, "transport_mode") == "0",
            "Transport mode is unsupported"
        );
        ensure!(
            text(ike, "sso_enabled") != "1" && text(ike, "use_external_browser") != "1",
            "SSO profiles are unsupported"
        );
        let xauth = child(ike, "xauth")?;
        ensure!(text(xauth, "enabled") == "1", "XAuth is required");
        let group: u16 = text(ike, "dhgroup")
            .trim_end_matches(';')
            .parse()
            .context("Expected one DH group")?;
        ensure!(
            matches!(group, 2 | 5 | 14 | 19 | 20),
            "Only DH groups 2, 5, 14, 19 and 20 are supported"
        );
        let pfs = text(esp, "pfs") == "1";
        let pfs_group = if pfs {
            text(esp, "dhgroup")
                .trim_end_matches(';')
                .parse()
                .context("Invalid PFS DH group")?
        } else {
            group
        };
        ensure!(
            matches!(pfs_group, 2 | 5 | 14 | 19 | 20),
            "Unsupported PFS DH group"
        );
        let mut routes = Vec::new();
        for network in child(esp, "remote_networks")?
            .children()
            .filter(|n| n.has_tag_name("network"))
        {
            if text(network, "addr").contains(':') {
                continue;
            } // IPv6 is blocked by the adapter guard.
            let addr: Ipv4Addr = text(network, "addr")
                .parse()
                .context("Invalid route address")?;
            let mask: Ipv4Addr = text(network, "mask")
                .parse()
                .context("Invalid route mask")?;
            let bits = u32::from(mask);
            let prefix = bits.leading_ones() as u8;
            ensure!(
                bits == if prefix == 0 {
                    0
                } else {
                    u32::MAX << (32 - prefix)
                },
                "Non-contiguous route mask"
            );
            routes.push((Ipv4Addr::from(u32::from(addr) & bits), prefix));
        }
        ensure!(!routes.is_empty(), "No IPv4 routes in config");
        let profile = Self {
            name: text(n, "name").to_owned(),
            server: text(ike, "server").to_owned(),
            port: u16::try_from(number(ike, "udp_port")?)?,
            username: decrypt_encx(text(xauth, "username"), password)?,
            psk: decrypt_encx(text(child(ike, "auth_data")?, "preshared_key"), password)?,
            local_id: text(ike, "localid").to_owned(),
            peer_id: text(ike, "peerid").to_owned(),
            ike: proposals(ike)?,
            esp: proposals(esp)?,
            group,
            pfs,
            pfs_group,
            dead_peer_detection: text(ike, "dpd") != "0",
            esp_lifetime_kb: None,
            ike_lifetime: number(ike, "key_life")?,
            esp_lifetime: number(esp, "key_life_seconds")?,
            routes,
        };
        ensure!(
            !profile.psk.is_empty() && !profile.username.is_empty(),
            "Config must contain a preshared key and username"
        );
        ensure!(
            !profile.server.is_empty() && profile.port != 0,
            "Invalid gateway"
        );
        Ok(profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn xml() -> String {
        r#"<forticlient_configuration><vpn><ipsecvpn><connections><connection>
        <name>test-vpn</name><ike_settings><version>1</version><mode>aggressive</mode>
        <authentication_method>Preshared Key</authentication_method><auth_data><preshared_key>synthetic-psk</preshared_key></auth_data>
        <server>vpn.example.invalid</server><udp_port>500</udp_port><nat_traversal>1</nat_traversal><mode_config>1</mode_config><transport_mode>0</transport_mode>
        <xauth><enabled>1</enabled><username>test-user</username></xauth><dhgroup>5;</dhgroup><key_life>86400</key_life>
        <proposals><proposal>AES128|SHA1</proposal></proposals></ike_settings>
        <ipsec_settings><pfs>1</pfs><dhgroup>5</dhgroup><key_life_seconds>43200</key_life_seconds>
        <proposals><proposal>AES128|SHA1</proposal></proposals><remote_networks><network><addr>10.42.1.10</addr><mask>255.255.0.0</mask></network></remote_networks></ipsec_settings>
        </connection></connections></ipsecvpn></vpn></forticlient_configuration>"#.to_owned()
    }
    #[test]
    fn imports_and_normalizes_network() {
        let p = Profile::parse(&xml(), "unused-password", None).unwrap();
        assert_eq!(&*p.username, "test-user");
        assert_eq!(&*p.psk, "synthetic-psk");
        assert_eq!(p.routes, vec![(Ipv4Addr::new(10, 42, 0, 0), 16)]);
        assert!(Profile::parse(&xml(), "unused-password", Some("wrong-profile")).is_err());
    }
    #[test]
    fn rejects_unsupported_or_dangerous_imports() {
        for (old, new) in [
            ("<version>1</version>", "<version>2</version>"),
            ("aggressive", "main"),
            ("AES128|SHA1", "DES|MD5"),
            ("255.255.0.0", "255.0.255.0"),
            (
                "<pfs>1</pfs><dhgroup>5</dhgroup>",
                "<pfs>1</pfs><dhgroup>21</dhgroup>",
            ),
            ("synthetic-psk", "EncY 1234"),
            (
                "<transport_mode>0</transport_mode>",
                "<transport_mode>1</transport_mode>",
            ),
        ] {
            assert!(
                Profile::parse(&xml().replace(old, new), "unused-password", None).is_err(),
                "Accepted invalid {new}"
            );
        }
        assert!(
            Profile::parse(
                "<!DOCTYPE a [<!ENTITY x SYSTEM 'file:///private'>]><a>&x;</a>",
                "unused-password",
                None
            )
            .is_err()
        );
    }
}
