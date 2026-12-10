//! RFC 4303 ESP tunnel mode; RFC 2404 SHA1-96 / RFC 4868 SHA256-128.
use crate::{
    crypto::{self, Hash, equal},
    ike::EspKeys,
    wire::u32_at,
};
use anyhow::{Context, Result, ensure};

#[derive(Default)]
pub struct ReplayWindow {
    top: u32,
    seen: u64,
}
impl ReplayWindow {
    fn acceptable(&self, seq: u32) -> bool {
        seq != 0
            && (seq > self.top
                || (self.top - seq < 64 && self.seen & (1u64 << (self.top - seq)) == 0))
    }
    fn accept(&mut self, seq: u32) {
        if seq > self.top {
            let delta = seq - self.top;
            self.seen = if delta >= 64 {
                1
            } else {
                (self.seen << delta) | 1
            };
            self.top = seq;
        } else {
            self.seen |= 1u64 << (self.top - seq);
        }
    }
}
pub struct Esp {
    pub keys: EspKeys,
    sequence: u32,
    replay: ReplayWindow,
}
impl Esp {
    pub fn new(keys: EspKeys) -> Self {
        Self {
            keys,
            sequence: 0,
            replay: ReplayWindow::default(),
        }
    }
    fn tag_len(&self) -> usize {
        match self.keys.proposal.hash {
            Hash::Sha1 => 12,
            Hash::Sha256 => 16,
        }
    }
    pub fn encode(&mut self, packet: &[u8]) -> Result<Vec<u8>> {
        validate_ipv4(packet)?;
        ensure!(
            self.sequence < u32::MAX - 1024,
            "ESP sequence nearly exhausted; rekey required"
        );
        self.sequence += 1;
        let pad = (16 - (packet.len() + 2) % 16) % 16;
        let mut plain = zeroize::Zeroizing::new(packet.to_vec());
        plain.extend(1..=pad as u8);
        plain.extend([pad as u8, 4]);
        let iv = crypto::random::<16>()?;
        let cipher = crypto::cbc_encrypt(&self.keys.encryption, &iv, &plain)?;
        let mut out = Vec::new();
        out.extend(self.keys.spi.to_be_bytes());
        out.extend(self.sequence.to_be_bytes());
        out.extend(iv);
        out.extend(cipher);
        let tag = self
            .keys
            .proposal
            .hash
            .mac(&self.keys.authentication, &[&out]);
        out.extend(&tag[..self.tag_len()]);
        Ok(out)
    }
    pub fn decode(&mut self, packet: &[u8]) -> Result<Vec<u8>> {
        let tag_len = self.tag_len();
        ensure!(
            packet.len() >= 8 + 16 + 16 + tag_len,
            "Truncated ESP packet"
        );
        ensure!(u32_at(packet, 0)? == self.keys.spi, "ESP SPI mismatch");
        let seq = u32_at(packet, 4)?;
        ensure!(
            self.replay.acceptable(seq),
            "ESP replay or expired sequence"
        );
        let body_end = packet.len() - tag_len;
        let tag = self
            .keys
            .proposal
            .hash
            .mac(&self.keys.authentication, &[&packet[..body_end]]);
        ensure!(
            equal(&tag[..tag_len], &packet[body_end..]),
            "ESP integrity check failed"
        );
        let mut plain =
            crypto::cbc_decrypt(&self.keys.encryption, &packet[8..24], &packet[24..body_end])?;
        let len = plain.len();
        ensure!(
            len >= 2 && plain[len - 1] == 4,
            "ESP payload is not IPv4 tunnel mode"
        );
        let pad = usize::from(plain[len - 2]);
        ensure!(pad <= len - 2, "Invalid ESP padding length");
        for (i, b) in plain[len - 2 - pad..len - 2].iter().enumerate() {
            ensure!(*b == i as u8 + 1, "Invalid ESP padding");
        }
        plain.truncate(len - 2 - pad);
        validate_ipv4(&plain)?;
        self.replay.accept(seq);
        Ok(plain.to_vec())
    }
}
pub fn validate_ipv4(packet: &[u8]) -> Result<()> {
    ensure!(
        packet.len() >= 20 && packet[0] >> 4 == 4,
        "Expected IPv4 packet"
    );
    let header = usize::from(packet[0] & 15) * 4;
    ensure!(
        header >= 20 && packet.len() >= header,
        "Truncated IPv4 header"
    );
    ensure!(
        usize::from(u16::from_be_bytes([packet[2], packet[3]])) == packet.len(),
        "IPv4 length mismatch"
    );
    Ok(())
}
pub fn checksum(data: &[u8]) -> u16 {
    let mut sum = 0u32;
    for c in data.chunks(2) {
        sum += u32::from(c[0]) << 8 | u32::from(c.get(1).copied().unwrap_or(0));
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}
/// Creates a normal DNS A query for example.com, with a complete IPv4/UDP header.
pub fn dns_probe(src: std::net::Ipv4Addr, dst: std::net::Ipv4Addr) -> Result<(u16, Vec<u8>)> {
    let id = u16::from_be_bytes(crypto::random()?);
    let source_port = 49152 + (id % 16000);
    let mut dns = Vec::new();
    dns.extend(id.to_be_bytes());
    dns.extend([1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    dns.extend(b"\x07example\x03com\0\0\x01\0\x01");
    let mut packet = vec![0u8; 28];
    packet[0] = 0x45;
    packet[8] = 64;
    packet[9] = 17;
    packet[12..16].copy_from_slice(&src.octets());
    packet[16..20].copy_from_slice(&dst.octets());
    packet[20..22].copy_from_slice(&source_port.to_be_bytes());
    packet[22..24].copy_from_slice(&53u16.to_be_bytes());
    packet[24..26].copy_from_slice(&u16::try_from(dns.len() + 8)?.to_be_bytes());
    packet.extend(dns);
    let len = u16::try_from(packet.len())?;
    packet[2..4].copy_from_slice(&len.to_be_bytes());
    let sum = checksum(&packet[..20]);
    packet[10..12].copy_from_slice(&sum.to_be_bytes());
    Ok((id, packet))
}
pub fn is_dns_response(
    packet: &[u8],
    id: u16,
    src: std::net::Ipv4Addr,
    dst: std::net::Ipv4Addr,
) -> Result<bool> {
    validate_ipv4(packet)?;
    let h = usize::from(packet[0] & 15) * 4;
    let udp = packet.get(h..).context("Missing UDP header")?;
    if packet[9] != 17
        || packet[12..16] != src.octets()
        || packet[16..20] != dst.octets()
        || udp.len() < 20
    {
        return Ok(false);
    }
    Ok(udp[..2] == 53u16.to_be_bytes()
        && udp[2..4] == (49152 + (id % 16000)).to_be_bytes()
        && udp[8..10] == id.to_be_bytes()
        && udp[10] & 0x80 != 0)
}

pub struct TcpProbe {
    pub source: std::net::Ipv4Addr,
    pub destination: std::net::Ipv4Addr,
    port: u16,
    sequence: u32,
}
impl TcpProbe {
    pub fn new(source: std::net::Ipv4Addr, destination: std::net::Ipv4Addr) -> Result<Self> {
        Ok(Self {
            source,
            destination,
            port: 49152 + u16::from_be_bytes(crypto::random()?) % 16000,
            sequence: u32::from_be_bytes(crypto::random()?),
        })
    }
    fn packet(&self, seq: u32, ack: u32, flags: u8) -> Vec<u8> {
        let mut ip = vec![0u8; 40];
        ip[0] = 0x45;
        ip[2..4].copy_from_slice(&40u16.to_be_bytes());
        ip[8] = 64;
        ip[9] = 6;
        ip[12..16].copy_from_slice(&self.source.octets());
        ip[16..20].copy_from_slice(&self.destination.octets());
        ip[20..22].copy_from_slice(&self.port.to_be_bytes());
        ip[22..24].copy_from_slice(&443u16.to_be_bytes());
        ip[24..28].copy_from_slice(&seq.to_be_bytes());
        ip[28..32].copy_from_slice(&ack.to_be_bytes());
        ip[32] = 0x50;
        ip[33] = flags;
        ip[34..36].copy_from_slice(&65535u16.to_be_bytes());
        let mut pseudo = ip[12..20].to_vec();
        pseudo.extend([0, 6, 0, 20]);
        pseudo.extend(&ip[20..]);
        let sum = checksum(&pseudo);
        ip[36..38].copy_from_slice(&sum.to_be_bytes());
        let sum = checksum(&ip[..20]);
        ip[10..12].copy_from_slice(&sum.to_be_bytes());
        ip
    }
    pub fn syn(&self) -> Vec<u8> {
        self.packet(self.sequence, 0, 2)
    }
    pub fn response(&self, ip: &[u8]) -> Result<Option<(bool, Vec<u8>)>> {
        validate_ipv4(ip)?;
        let h = usize::from(ip[0] & 15) * 4;
        let tcp = &ip[h..];
        if ip[9] != 6
            || ip[12..16] != self.destination.octets()
            || ip[16..20] != self.source.octets()
            || tcp.len() < 20
            || tcp[..2] != 443u16.to_be_bytes()
            || tcp[2..4] != self.port.to_be_bytes()
        {
            return Ok(None);
        }
        if u32_at(tcp, 8)? != self.sequence.wrapping_add(1) {
            return Ok(None);
        }
        let accepted = tcp[13] & 0x12 == 0x12 && tcp[13] & 4 == 0;
        let rst = self.packet(
            self.sequence.wrapping_add(1),
            u32_at(tcp, 4)?.wrapping_add(1),
            0x14,
        );
        Ok(Some((accepted, rst)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Proposal;
    use zeroize::Zeroizing;
    fn keys(hash: Hash) -> EspKeys {
        EspKeys {
            spi: 0x12345678,
            proposal: Proposal { key_len: 16, hash },
            encryption: Zeroizing::new(vec![7; 16]),
            authentication: Zeroizing::new(vec![3; hash.output_len()]),
        }
    }
    #[test]
    fn authentication_precedes_replay_commit_and_decryption() {
        for hash in [Hash::Sha1, Hash::Sha256] {
            let (_, ip) =
                dns_probe("10.0.0.1".parse().unwrap(), "10.0.0.2".parse().unwrap()).unwrap();
            let mut tx = Esp::new(keys(hash));
            let mut rx = Esp::new(keys(hash));
            let good = tx.encode(&ip).unwrap();
            let mut bad = good.clone();
            bad[26] ^= 1;
            assert!(rx.decode(&bad).is_err());
            assert_eq!(rx.decode(&good).unwrap(), ip);
            assert!(rx.decode(&good).is_err());
        }
    }
    #[test]
    fn replay_window_edges() {
        let mut w = ReplayWindow::default();
        assert!(!w.acceptable(0));
        w.accept(65);
        assert!(!w.acceptable(1));
        assert!(w.acceptable(2));
        w.accept(2);
        assert!(!w.acceptable(2));
        w.accept(130);
        assert!(!w.acceptable(65));
    }
}
