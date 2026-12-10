//! IKEv1 framing (RFC 2408), IPsec DOI (RFC 2407), Mode Config/XAuth attributes.
use anyhow::{Context, Result, ensure};

pub const SA: u8 = 1;
pub const KE: u8 = 4;
pub const ID: u8 = 5;
pub const HASH: u8 = 8;
pub const NONCE: u8 = 10;
pub const NOTIFY: u8 = 11;
pub const DELETE: u8 = 12;
pub const VID: u8 = 13;
pub const CFG: u8 = 14;
pub const NATD: u8 = 20;

pub fn u16_at(b: &[u8], i: usize) -> Result<u16> {
    Ok(u16::from_be_bytes(
        b.get(i..i + 2).context("Truncated u16")?.try_into()?,
    ))
}
pub fn u32_at(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_be_bytes(
        b.get(i..i + 4).context("Truncated u32")?.try_into()?,
    ))
}

#[derive(Clone, Debug)]
pub struct Payload {
    pub kind: u8,
    pub body: Vec<u8>,
}
impl Payload {
    pub fn new(kind: u8, body: impl Into<Vec<u8>>) -> Self {
        Self {
            kind,
            body: body.into(),
        }
    }
}

pub fn encode(payloads: &[Payload]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for (i, p) in payloads.iter().enumerate() {
        out.push(payloads.get(i + 1).map_or(0, |p| p.kind));
        out.push(0);
        out.extend(u16::try_from(p.body.len() + 4)?.to_be_bytes());
        out.extend(&p.body);
    }
    Ok(out)
}

pub fn decode(mut kind: u8, data: &[u8]) -> Result<(Vec<Payload>, usize)> {
    let mut out = Vec::new();
    let mut pos = 0;
    while kind != 0 {
        ensure!(out.len() < 128, "Too many IKE payloads");
        let header = data.get(pos..pos + 4).context("Truncated payload header")?;
        let len = usize::from(u16_at(header, 2)?);
        ensure!(len >= 4, "Invalid IKE payload length");
        let body = data
            .get(pos + 4..pos + len)
            .context("Truncated IKE payload")?;
        out.push(Payload::new(kind, body));
        kind = header[0];
        pos += len;
    }
    Ok((out, pos))
}

pub struct Message {
    pub ci: [u8; 8],
    pub cr: [u8; 8],
    pub first: u8,
    pub exchange: u8,
    pub encrypted: bool,
    pub id: u32,
    pub body: Vec<u8>,
}
impl Message {
    pub fn parse(data: &[u8]) -> Result<Self> {
        ensure!(
            data.len() >= 28 && data[17] == 0x10 && data[19] & !1 == 0,
            "Invalid IKEv1 header"
        );
        ensure!(
            u32_at(data, 24)? as usize == data.len(),
            "IKE datagram length mismatch"
        );
        Ok(Self {
            ci: data[..8].try_into()?,
            cr: data[8..16].try_into()?,
            first: data[16],
            exchange: data[18],
            encrypted: data[19] & 1 != 0,
            id: u32_at(data, 20)?,
            body: data[28..].to_vec(),
        })
    }
    pub fn bytes(&self) -> Result<Vec<u8>> {
        let mut b = Vec::with_capacity(28 + self.body.len());
        b.extend(self.ci);
        b.extend(self.cr);
        b.extend([self.first, 0x10, self.exchange, u8::from(self.encrypted)]);
        b.extend(self.id.to_be_bytes());
        b.extend(u32::try_from(28 + self.body.len())?.to_be_bytes());
        b.extend(&self.body);
        Ok(b)
    }
}

pub fn one(payloads: &[Payload], kind: u8) -> Result<&[u8]> {
    let values: Vec<_> = payloads.iter().filter(|p| p.kind == kind).collect();
    ensure!(
        values.len() == 1,
        "Expected one payload of type {kind}, got {}",
        values.len()
    );
    Ok(&values[0].body)
}

pub fn short(out: &mut Vec<u8>, kind: u16, value: u16) {
    out.extend((kind | 0x8000).to_be_bytes());
    out.extend(value.to_be_bytes());
}
pub fn long(out: &mut Vec<u8>, kind: u16, value: &[u8]) -> Result<()> {
    out.extend(kind.to_be_bytes());
    out.extend(u16::try_from(value.len())?.to_be_bytes());
    out.extend(value);
    Ok(())
}
#[derive(Clone, Debug)]
pub struct Attribute {
    pub kind: u16,
    pub value: Vec<u8>,
    pub basic: bool,
}
impl Attribute {
    pub fn number(&self) -> Result<u32> {
        ensure!(
            self.value.len() <= 4 && (!self.basic || self.value.len() == 2),
            "Oversize or malformed numeric attribute"
        );
        Ok(self.value.iter().fold(0, |a, b| (a << 8) | u32::from(*b)))
    }
}
pub fn attributes(b: &[u8]) -> Result<Vec<Attribute>> {
    let mut pos = 0;
    let mut out = Vec::new();
    while pos < b.len() {
        ensure!(out.len() < 256, "Too many attributes");
        let kind = u16_at(b, pos)?;
        let val = u16_at(b, pos + 2)?;
        pos += 4;
        let basic = kind & 0x8000 != 0;
        let value = if basic {
            val.to_be_bytes().to_vec()
        } else {
            let len = usize::from(val);
            let v = b
                .get(pos..pos + len)
                .context("Truncated attribute")?
                .to_vec();
            pos += len;
            v
        };
        out.push(Attribute {
            kind: kind & 0x7fff,
            value,
            basic,
        });
    }
    Ok(out)
}
pub fn attr_num(attrs: &[Attribute], kind: u16) -> Result<Option<u32>> {
    let found: Vec<_> = attrs.iter().filter(|a| a.kind == kind).collect();
    ensure!(found.len() <= 1, "Duplicate SA attribute {kind}");
    found.first().map(|a| a.number()).transpose()
}

pub fn sa(proposals: &[(u8, Vec<u8>)], protocol: u8, spi: &[u8]) -> Result<Vec<u8>> {
    let mut transforms = Vec::new();
    for (i, (transform_id, attrs)) in proposals.iter().enumerate() {
        let mut body = vec![u8::try_from(i + 1)?, *transform_id, 0, 0];
        body.extend(attrs);
        transforms.push(Payload::new(3, body));
    }
    let mut proposal = vec![
        1,
        protocol,
        u8::try_from(spi.len())?,
        u8::try_from(transforms.len())?,
    ];
    proposal.extend(spi);
    proposal.extend(encode(&transforms)?);
    let mut out = vec![0, 0, 0, 1, 0, 0, 0, 1];
    out.extend(encode(&[Payload::new(2, proposal)])?);
    Ok(out)
}

pub struct Selection {
    pub protocol: u8,
    pub spi: Vec<u8>,
    pub transform: u8,
    pub attributes: Vec<Attribute>,
}
pub fn selection(body: &[u8]) -> Result<Selection> {
    ensure!(
        u32_at(body, 0)? == 1 && u32_at(body, 4)? == 1,
        "Unsupported IPsec DOI/situation"
    );
    let (props, used) = decode(2, body.get(8..).context("Short SA")?)?;
    ensure!(
        props.len() == 1 && used + 8 == body.len(),
        "Expected a single selected proposal"
    );
    let p = &props[0].body;
    ensure!(p.len() >= 4 && p[3] == 1, "Expected one selected transform");
    let spi_len = usize::from(p[2]);
    let spi = p
        .get(4..4 + spi_len)
        .context("Truncated proposal SPI")?
        .to_vec();
    let (transforms, used) = decode(3, p.get(4 + spi_len..).context("Truncated transform")?)?;
    ensure!(
        transforms.len() == 1 && used + 4 + spi_len == p.len(),
        "Invalid selected transform"
    );
    let t = &transforms[0].body;
    ensure!(t.len() >= 4, "Short transform");
    Ok(Selection {
        protocol: p[1],
        spi,
        transform: t[1],
        attributes: attributes(&t[4..])?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_truncation_and_cycles() {
        assert!(decode(1, &[0, 0, 0, 3]).is_err());
        assert!(decode(1, &[1, 0, 0, 5]).is_err());
        assert!(Message::parse(&[0; 28]).is_err());
        assert!(attributes(&[0, 1, 0, 8]).is_err());
    }
    #[test]
    fn byte_exact_header_and_attributes() {
        let mut a = Vec::new();
        short(&mut a, 1, 7);
        long(&mut a, 12, &[0, 1]).unwrap();
        assert_eq!(hex::encode(&a), "80010007000c00020001");
        let attrs = attributes(&a).unwrap();
        assert_eq!(attrs[0].number().unwrap(), 7);
        assert!(!attrs[1].basic);
        let p = encode(&[Payload::new(8, vec![1, 2]), Payload::new(14, vec![3, 4])]).unwrap();
        assert_eq!(hex::encode(&p), "0e0000060102000000060304");
        let (decoded, n) = decode(8, &p).unwrap();
        assert_eq!(n, p.len());
        assert_eq!(decoded[1].kind, 14);
    }
}
