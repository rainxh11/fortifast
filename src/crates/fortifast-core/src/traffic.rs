//! Metadata only: observe destination tuples and plaintext DNS questions on the tunnel.
//! Encrypted DNS, TLS application data and QUIC cannot reveal requested domains here.
use std::{collections::HashSet, net::Ipv4Addr};
#[derive(Default)]
pub struct Observer {
    seen: HashSet<String>,
}
impl Observer {
    pub fn observe(&mut self, packet: &[u8]) -> Option<String> {
        if packet.len() < 20 || packet[0] >> 4 != 4 {
            return None;
        }
        let header = usize::from(packet[0] & 15) * 4;
        let transport = matches!(packet[9], 6 | 17);
        if header < 20
            || packet.len() < header + if transport { 4 } else { 0 }
            || packet[6] & 0x1f != 0
            || packet[7] != 0
        {
            return None;
        }
        let destination = Ipv4Addr::new(packet[16], packet[17], packet[18], packet[19]);
        let message = if transport {
            let port = u16::from_be_bytes([packet[header + 2], packet[header + 3]]);
            let name = (packet[9] == 17 && port == 53)
                .then(|| packet.get(header + 8..).and_then(dns_question))
                .flatten();
            if let Some(name) = name {
                format!("DNS query {name} → {destination}:53")
            } else {
                format!(
                    "Request {} → {destination}:{port}",
                    if packet[9] == 6 { "TCP" } else { "UDP" }
                )
            }
        } else if packet[9] == 1 {
            format!("Request ICMP → {destination}")
        } else {
            format!("Request IP protocol {} → {destination}", packet[9])
        };
        // Bounded per session; after capacity, stop adding new entries rather than growing forever.
        if self.seen.contains(&message) || self.seen.len() >= 8192 {
            return None;
        }
        self.seen.insert(message.clone());
        Some(message)
    }
}
pub fn dns_question(data: &[u8]) -> Option<String> {
    if data.len() < 13 || data[2] & 0x80 != 0 || data[4..6] != [0, 1] {
        return None;
    }
    let mut i = 12;
    let mut parts = Vec::new();
    loop {
        let len = usize::from(*data.get(i)?);
        i += 1;
        if len == 0 {
            break;
        }
        if len > 63 || i + len > data.len() {
            return None;
        }
        let label = &data[i..i + len];
        if !label
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return None;
        }
        parts.push(std::str::from_utf8(label).ok()?);
        i += len;
        if i > 267 {
            return None;
        }
    }
    if parts.is_empty() || data.len() < i + 4 {
        return None;
    }
    Some(parts.join("."))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transport_metadata_never_invents_ports_for_control_packets() {
        let mut packet = vec![0; 28];
        packet[0] = 0x45;
        packet[9] = 2;
        packet[16..20].copy_from_slice(&[224, 0, 0, 22]);
        packet[22..24].copy_from_slice(&[0xfa, 0x01]);
        let mut observer = Observer::default();
        assert_eq!(
            observer.observe(&packet).as_deref(),
            Some("Request IP protocol 2 → 224.0.0.22")
        );
        assert!(observer.observe(&packet).is_none());
        packet[9] = 6;
        packet[16..20].copy_from_slice(&[192, 0, 2, 1]);
        packet[22..24].copy_from_slice(&443u16.to_be_bytes());
        assert_eq!(
            observer.observe(&packet).as_deref(),
            Some("Request TCP → 192.0.2.1:443")
        );
        for n in 0..24 {
            assert!(Observer::default().observe(&packet[..n]).is_none());
        }
    }
    #[test]
    fn bounded_dns_parser() {
        let query = [
            vec![0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0],
            b"\x06gitlab\x07example\x03com\x00\x00\x01\x00\x01".to_vec(),
        ]
        .concat();
        assert_eq!(dns_question(&query).as_deref(), Some("gitlab.example.com"));
        for i in 0..query.len() {
            assert!(dns_question(&query[..i]).is_none());
        }
        let mut compressed = query.clone();
        compressed[12] = 0xc0;
        assert!(dns_question(&compressed).is_none());
    }
}
