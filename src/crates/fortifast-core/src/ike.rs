//! PSK aggressive mode, XAuth, Mode Config and Quick Mode (RFC 2407/2409/3947).
//! Only the algorithms explicitly present in the imported profile are offered.
use crate::{
    config::{Credentials, Profile, Proposal},
    crypto::{self, Hash, equal},
    otp::OtpProvider,
    wire::*,
};
use anyhow::{Context, Result, bail, ensure};
use num_bigint::BigUint;
use std::{
    collections::{HashMap, VecDeque},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, ToSocketAddrs, UdpSocket},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const BASE_PRIME: &str = concat!(
    "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74",
    "020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437",
    "4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED",
    "EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF05"
);

enum DhSecret {
    Modp { prime: BigUint, private: BigUint },
    P256(p256::SecretKey),
    P384(p384::SecretKey),
}
struct Dh {
    secret: DhSecret,
    pub public: Vec<u8>,
}
impl Dh {
    fn new(group: u16) -> Result<Self> {
        use p256::elliptic_curve::sec1::ToEncodedPoint;
        if group == 19 {
            let secret = loop {
                if let Ok(key) =
                    p256::SecretKey::from_slice(&*Zeroizing::new(crypto::random::<32>()?))
                {
                    break key;
                }
            };
            let public = secret.public_key().to_encoded_point(false).as_bytes()[1..].to_vec();
            return Ok(Self {
                secret: DhSecret::P256(secret),
                public,
            });
        }
        if group == 20 {
            let secret = loop {
                if let Ok(key) =
                    p384::SecretKey::from_slice(&*Zeroizing::new(crypto::random::<48>()?))
                {
                    break key;
                }
            };
            let public = secret.public_key().to_encoded_point(false).as_bytes()[1..].to_vec();
            return Ok(Self {
                secret: DhSecret::P384(secret),
                public,
            });
        }
        let tail = match group {
            2 => "",
            5 => {
                "98DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB9ED529077096966D670C354E4ABC9804F1746C08CA237327FFFFFFFFFFFFFFFF"
            }
            14 => concat!(
                "98DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB",
                "9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3BE",
                "39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF6955817183",
                "995497CEA956AE515D2261898FA051015728E5A8AACAA68FFFFFFFFFFFFFFFF"
            ),
            _ => bail!("Unsupported DH group"),
        };
        let hex = if group == 2 {
            format!(
                "{}ECE65381FFFFFFFFFFFFFFFF",
                &BASE_PRIME[..BASE_PRIME.len() - 24]
            )
        } else {
            format!("{BASE_PRIME}{tail}")
        };
        let prime =
            BigUint::parse_bytes(hex.as_bytes(), 16).context("Invalid built-in MODP prime")?;
        let private_bytes = Zeroizing::new(crypto::random::<32>()?);
        let private = BigUint::from_bytes_be(&*private_bytes) + BigUint::from(2u8);
        let public = Self::pad(&BigUint::from(2u8).modpow(&private, &prime), hex.len() / 2);
        Ok(Self {
            secret: DhSecret::Modp { prime, private },
            public,
        })
    }
    fn pad(value: &BigUint, len: usize) -> Vec<u8> {
        let bytes = value.to_bytes_be();
        let mut out = vec![0; len];
        out[len - bytes.len()..].copy_from_slice(&bytes);
        out
    }
    fn shared(&self, peer: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        ensure!(
            peer.len() == self.public.len(),
            "Wrong DH public-key length"
        );
        let (prime, private) = match &self.secret {
            DhSecret::P256(secret) => {
                let encoded = [&[4u8][..], peer].concat();
                let public = p256::PublicKey::from_sec1_bytes(&encoded)
                    .map_err(|_| anyhow::anyhow!("Invalid P-256 peer point"))?;
                return Ok(Zeroizing::new(
                    p256::ecdh::diffie_hellman(secret.to_nonzero_scalar(), public.as_affine())
                        .raw_secret_bytes()
                        .to_vec(),
                ));
            }
            DhSecret::P384(secret) => {
                let encoded = [&[4u8][..], peer].concat();
                let public = p384::PublicKey::from_sec1_bytes(&encoded)
                    .map_err(|_| anyhow::anyhow!("Invalid P-384 peer point"))?;
                return Ok(Zeroizing::new(
                    p384::ecdh::diffie_hellman(secret.to_nonzero_scalar(), public.as_affine())
                        .raw_secret_bytes()
                        .to_vec(),
                ));
            }
            DhSecret::Modp { prime, private } => (prime, private),
        };
        let peer = BigUint::from_bytes_be(peer);
        let one = BigUint::from(1u8);
        ensure!(peer > one && peer < (prime - &one), "Invalid DH public key");
        ensure!(
            peer.modpow(&((prime - &one) >> 1), prime) == one,
            "DH public key outside prime-order subgroup"
        );
        Ok(Zeroizing::new(Self::pad(
            &peer.modpow(private, prime),
            self.public.len(),
        )))
    }
}

pub struct ModeConfig {
    pub address: Ipv4Addr,
    pub dns: Vec<Ipv4Addr>,
    pub routes: Vec<(Ipv4Addr, u8)>,
}
pub struct EspKeys {
    pub spi: u32,
    pub proposal: Proposal,
    pub encryption: Zeroizing<Vec<u8>>,
    pub authentication: Zeroizing<Vec<u8>>,
}
pub struct ChildSa {
    pub inbound: EspKeys,
    pub outbound: EspKeys,
    pub created: Instant,
    pub lifetime: Duration,
}
pub struct Ike {
    pub socket: UdpSocket,
    pub peer: SocketAddrV4,
    ci: [u8; 8],
    cr: [u8; 8],
    proposal: Proposal,
    skeyid_a: Zeroizing<Vec<u8>>,
    skeyid_d: Zeroizing<Vec<u8>>,
    key: Zeroizing<Vec<u8>>,
    phase1_iv: Vec<u8>,
    ivs: HashMap<u32, Vec<u8>>,
    seen: VecDeque<(Vec<u8>, Option<Vec<u8>>)>,
    last_received: Option<Vec<u8>>,
    pub established: Instant,
    pub lifetime: Duration,
    dpd_pending: Option<(u32, Instant, u8)>,
    dpd_last: Instant,
    dpd_sequence: u32,
}

fn algo(attrs: &[Attribute], esp: bool) -> Result<Proposal> {
    let hash = match attr_num(attrs, if esp { 5 } else { 2 })?.context("SA hash missing")? {
        2 => Hash::Sha1,
        v if v == if esp { 5 } else { 4 } => Hash::Sha256,
        _ => bail!("Gateway selected an unsupported hash"),
    };
    let key_len = usize::try_from(
        attr_num(attrs, if esp { 6 } else { 14 })?.context("SA AES key length missing")?,
    )? / 8;
    ensure!(matches!(key_len, 16 | 32), "Unsupported AES key length");
    Ok(Proposal { key_len, hash })
}
fn ike_sa(profile: &Profile) -> Result<Vec<u8>> {
    let mut transforms = Vec::new();
    for p in &profile.ike {
        for auth in [65001, 1] {
            let mut a = Vec::new();
            for (k, v) in [
                (1, 7),
                (2, if p.hash == Hash::Sha1 { 2 } else { 4 }),
                (3, auth),
                (4, profile.group),
                (11, 1),
                (14, (p.key_len * 8) as u16),
            ] {
                short(&mut a, k, v);
            }
            long(&mut a, 12, &profile.ike_lifetime.to_be_bytes())?;
            transforms.push((1, a));
        }
    }
    sa(&transforms, 1, &[])
}
fn msg(ci: [u8; 8], cr: [u8; 8], exchange: u8, id: u32, p: &[Payload]) -> Result<Message> {
    Ok(Message {
        ci,
        cr,
        first: p.first().context("Empty IKE message")?.kind,
        exchange,
        encrypted: false,
        id,
        body: encode(p)?,
    })
}
fn nat_hash(hash: Hash, ci: &[u8], cr: &[u8], address: Ipv4Addr, port: u16) -> Vec<u8> {
    hash.digest(&[ci, cr, &address.octets(), &port.to_be_bytes()].concat())
}
fn raw_send(socket: &UdpSocket, message: &[u8], natt: bool) -> Result<()> {
    if natt {
        socket.send(&[&[0u8; 4][..], message].concat())?;
    } else {
        socket.send(message)?;
    }
    Ok(())
}
fn raw_recv(socket: &UdpSocket, natt: bool) -> Result<Vec<u8>> {
    let mut buffer = [0u8; 65536];
    let n = socket.recv(&mut buffer)?;
    let b = &buffer[..n];
    if natt {
        ensure!(
            b.starts_with(&[0; 4]),
            "Received ESP/keepalive while waiting for IKE"
        );
        Ok(b[4..].to_vec())
    } else {
        Ok(b.to_vec())
    }
}

impl Ike {
    pub fn aggressive(profile: &Profile) -> Result<Self> {
        let peer = profile
            .server
            .to_socket_addrs()
            .ok()
            .and_then(|mut it| {
                it.find_map(|a| {
                    if let SocketAddr::V4(a) = a {
                        Some(a)
                    } else {
                        None
                    }
                })
            })
            .or_else(|| {
                format!("{}:{}", profile.server, profile.port)
                    .to_socket_addrs()
                    .ok()
                    .and_then(|mut it| {
                        it.find_map(|a| {
                            if let SocketAddr::V4(a) = a {
                                Some(a)
                            } else {
                                None
                            }
                        })
                    })
            })
            .context("Cannot resolve an IPv4 VPN gateway")?;
        let peer = SocketAddrV4::new(*peer.ip(), profile.port);
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.connect(peer)?;
        socket.set_read_timeout(Some(Duration::from_secs(4)))?;
        let SocketAddr::V4(local) = socket.local_addr()? else {
            bail!("IPv4 socket required")
        };
        let dh = Dh::new(profile.group)?;
        let ni = crypto::random::<32>()?;
        let ci = crypto::random::<8>()?;
        let sai = ike_sa(profile)?;
        let idi = if profile.local_id.is_empty() {
            [&[1u8, 0, 0, 0][..], &local.ip().octets()].concat()
        } else {
            [&[2u8, 0, 0, 0][..], profile.local_id.as_bytes()].concat()
        };
        let initial = msg(
            ci,
            [0; 8],
            4,
            0,
            &[
                Payload::new(SA, sai.clone()),
                Payload::new(KE, dh.public.clone()),
                Payload::new(NONCE, ni),
                Payload::new(ID, idi.clone()),
                Payload::new(VID, hex::decode("4a131c81070358455c5728f20e95452f")?), // RFC 3947 NAT-T
                Payload::new(VID, hex::decode("09002689dfd6b712")?),                 // XAuth
                Payload::new(VID, hex::decode("afcad71368a1f1c96b8696fc77570100")?), // DPD, RFC 3706
            ],
        )?
        .bytes()?;
        let mut response = None;
        for attempt in 1..=3 {
            crate::diagnostics::check_cancelled()?;
            crate::diagnostics::write(
                log::Level::Info,
                format!("IKE aggressive exchange: attempt {attempt}/3"),
            );
            raw_send(&socket, &initial, false)?;
            match raw_recv(&socket, false) {
                Ok(bytes) => {
                    let m = Message::parse(&bytes)?;
                    if m.ci == ci && m.exchange == 4 && m.id == 0 {
                        response = Some(m);
                        break;
                    }
                }
                Err(e)
                    if e.downcast_ref::<std::io::Error>().is_some_and(|e| {
                        matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        )
                    }) => {}
                Err(e) => return Err(e),
            }
        }
        let response = response.context("No IKE aggressive response from gateway")?;
        ensure!(
            !response.encrypted && response.cr != [0; 8],
            "Invalid aggressive response"
        );
        let (payloads, used) = decode(response.first, &response.body)?;
        ensure!(used == response.body.len(), "Trailing plaintext IKE data");
        reject_notifies(&payloads)?;
        let selected = selection(one(&payloads, SA)?)?;
        ensure!(
            selected.protocol == 1 && selected.transform == 1 && selected.spi.is_empty(),
            "Invalid IKE SA selection"
        );
        let proposal = algo(&selected.attributes, false)?;
        ensure!(
            profile.ike.contains(&proposal)
                && attr_num(&selected.attributes, 1)? == Some(7)
                && attr_num(&selected.attributes, 4)? == Some(u32::from(profile.group)),
            "Gateway selected an unoffered IKE transform"
        );
        ensure!(
            matches!(attr_num(&selected.attributes, 3)?, Some(1 | 65001)),
            "Gateway selected an unoffered authentication method"
        );
        let nr = one(&payloads, NONCE)?;
        ensure!((8..=256).contains(&nr.len()), "Invalid responder nonce");
        let gr = one(&payloads, KE)?;
        let shared = dh.shared(gr)?;
        let cr = response.cr;
        let idr = one(&payloads, ID)?;
        ensure!(idr.len() >= 4, "Short responder ID");
        if !profile.peer_id.is_empty() {
            ensure!(
                equal(profile.peer_id.as_bytes(), &idr[4..]),
                "Gateway identity does not match peerid"
            );
        }
        let skeyid = Zeroizing::new(proposal.hash.mac(profile.psk.as_bytes(), &[&ni, nr]));
        let hash_r = proposal
            .hash
            .mac(&skeyid, &[gr, &dh.public, &cr, &ci, &sai, idr]);
        ensure!(
            equal(&hash_r, one(&payloads, HASH)?),
            "Gateway PSK authentication failed (HASH_R mismatch)"
        );
        crate::diagnostics::write(
            log::Level::Info,
            "Gateway authenticated with the configured PSK.",
        );
        let d = Zeroizing::new(proposal.hash.mac(&skeyid, &[&shared, &ci, &cr, &[0]]));
        let a = Zeroizing::new(proposal.hash.mac(&skeyid, &[&d, &shared, &ci, &cr, &[1]]));
        let e = Zeroizing::new(proposal.hash.mac(&skeyid, &[&a, &shared, &ci, &cr, &[2]]));
        let mut key = Zeroizing::new(Vec::new());
        if e.len() >= proposal.key_len {
            key.extend(&e[..proposal.key_len]);
        } else {
            let mut previous = Zeroizing::new(vec![0]);
            while key.len() < proposal.key_len {
                previous = Zeroizing::new(proposal.hash.mac(&e, &[&previous]));
                key.extend(&*previous);
            }
            key.truncate(proposal.key_len);
        }
        let iv = proposal.hash.digest(&[&dh.public[..], gr].concat())[..16].to_vec();
        ensure!(
            payloads.iter().any(|p| p.kind == VID
                && p.body == hex::decode("4a131c81070358455c5728f20e95452f").unwrap_or_default()),
            "Gateway did not negotiate RFC 3947 NAT-T"
        );
        let hash_i = proposal
            .hash
            .mac(&skeyid, &[&dh.public, gr, &ci, &cr, &sai, &idi]);
        let p = vec![
            Payload::new(HASH, hash_i),
            Payload::new(
                NATD,
                nat_hash(proposal.hash, &ci, &cr, *peer.ip(), peer.port()),
            ),
            // RFC 3947 force encapsulation: deliberately advertise port zero.
            Payload::new(NATD, nat_hash(proposal.hash, &ci, &cr, *local.ip(), 0)),
        ];
        let mut plain = Zeroizing::new(encode(&p)?);
        let padded = plain.len().div_ceil(16) * 16;
        plain.resize(padded, 0);
        let cipher = crypto::cbc_encrypt(&key, &iv, &plain)?;
        let last_iv = cipher[cipher.len() - 16..].to_vec();
        let final_message = Message {
            ci,
            cr,
            first: HASH,
            exchange: 4,
            encrypted: true,
            id: 0,
            body: cipher,
        }
        .bytes()?;
        let peer = SocketAddrV4::new(*peer.ip(), 4500);
        socket.connect(peer)?;
        raw_send(&socket, &final_message, true)?;
        let mut ivs = HashMap::new();
        ivs.insert(0, last_iv.clone());
        let lifetime = attr_num(&selected.attributes, 12)?
            .unwrap_or(profile.ike_lifetime)
            .min(profile.ike_lifetime);
        ensure!(lifetime >= 30, "IKE lifetime too short");
        let mut ike = Self {
            socket,
            peer,
            ci,
            cr,
            proposal,
            skeyid_a: a,
            skeyid_d: d,
            key,
            phase1_iv: last_iv,
            ivs,
            seen: VecDeque::new(),
            last_received: None,
            established: Instant::now(),
            lifetime: Duration::from_secs(u64::from(lifetime)),
            dpd_pending: None,
            dpd_last: Instant::now(),
            dpd_sequence: u32::from_be_bytes(crypto::random()?),
        };
        // Resending the exact final ciphertext on timeout must not advance its IV.
        ike.seen.push_back((Vec::new(), Some(final_message)));
        Ok(ike)
    }

    fn iv(&self, id: u32) -> Vec<u8> {
        self.ivs.get(&id).cloned().unwrap_or_else(|| {
            self.proposal
                .hash
                .digest(&[&self.phase1_iv[..], &id.to_be_bytes()].concat())[..16]
                .to_vec()
        })
    }
    fn seal(
        &mut self,
        exchange: u8,
        id: u32,
        payloads: &[Payload],
        hash_override: Option<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        ensure!(
            self.ivs.len() < 4096,
            "IKE exchange limit reached; reconnect required"
        );
        let encoded = encode(payloads)?;
        let hash = hash_override.unwrap_or_else(|| {
            self.proposal
                .hash
                .mac(&self.skeyid_a, &[&id.to_be_bytes(), &encoded])
        });
        let mut all = vec![Payload::new(HASH, hash)];
        all.extend_from_slice(payloads);
        let mut plain = Zeroizing::new(encode(&all)?);
        let padded = plain.len().div_ceil(16) * 16;
        plain.resize(padded, 0);
        let cipher = crypto::cbc_encrypt(&self.key, &self.iv(id), &plain)?;
        self.ivs.insert(id, cipher[cipher.len() - 16..].to_vec());
        Message {
            ci: self.ci,
            cr: self.cr,
            first: HASH,
            exchange,
            encrypted: true,
            id,
            body: cipher,
        }
        .bytes()
    }
    fn send(&mut self, exchange: u8, id: u32, payloads: &[Payload]) -> Result<Vec<u8>> {
        let bytes = self.seal(exchange, id, payloads, None)?;
        raw_send(&self.socket, &bytes, true)?;
        if let Some(previous) = self.last_received.take() {
            if self.seen.len() >= 64 {
                self.seen.pop_front();
            }
            self.seen.push_back((previous, Some(bytes.clone())));
        }
        Ok(bytes)
    }
    fn open(&mut self, bytes: &[u8], nonce: Option<&[u8]>) -> Result<(Message, Vec<Payload>)> {
        let message = Message::parse(bytes)?;
        ensure!(
            message.ci == self.ci
                && message.cr == self.cr
                && message.encrypted
                && message.first == HASH,
            "Invalid authenticated IKE message"
        );
        let plain = crypto::cbc_decrypt(&self.key, &self.iv(message.id), &message.body)?;
        let (payloads, used) = decode(message.first, &plain)?;
        ensure!(
            payloads
                .first()
                .is_some_and(|p| p.kind == HASH && p.body.len() == self.proposal.hash.output_len()),
            "IKE HASH payload missing"
        );
        let content = &plain[4 + self.proposal.hash.output_len()..used];
        let id = message.id.to_be_bytes();
        let hash = if let Some(nonce) = nonce {
            self.proposal
                .hash
                .mac(&self.skeyid_a, &[&id, nonce, content])
        } else {
            self.proposal.hash.mac(&self.skeyid_a, &[&id, content])
        };
        ensure!(
            equal(&hash, &payloads[0].body),
            "IKE message integrity check failed"
        );
        self.ivs
            .insert(message.id, message.body[message.body.len() - 16..].to_vec());
        self.last_received = Some(bytes.to_vec());
        reject_notifies(&payloads)?;
        Ok((message, payloads[1..].to_vec()))
    }
    fn receive(
        &mut self,
        retry: Option<&[u8]>,
        quick_nonce: Option<&[u8]>,
    ) -> Result<(Message, Vec<Payload>)> {
        for attempt in 0..4 {
            crate::diagnostics::check_cancelled()?;
            let deadline = Instant::now() + Duration::from_secs(4);
            while Instant::now() < deadline {
                crate::diagnostics::check_cancelled()?;
                let bytes = match raw_recv(&self.socket, true) {
                    Ok(b) => b,
                    Err(e)
                        if e.downcast_ref::<std::io::Error>().is_some_and(|e| {
                            matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            )
                        }) =>
                    {
                        break;
                    }
                    Err(_) => continue,
                };
                if let Some((_, response)) = self.seen.iter().find(|(b, _)| b == &bytes) {
                    if let Some(response) = response {
                        raw_send(&self.socket, response, true)?;
                    }
                    continue;
                }
                let header = Message::parse(&bytes)?;
                if header.ci != self.ci || header.cr != self.cr {
                    continue;
                }
                let nonce = if header.exchange == 32 {
                    quick_nonce
                } else {
                    None
                };
                let (message, payloads) = self.open(&bytes, nonce)?;
                if message.exchange == 5 {
                    self.informational(&message, &payloads)?;
                    continue;
                }
                return Ok((message, payloads));
            }
            if attempt < 3
                && let Some(retry) = retry
            {
                raw_send(&self.socket, retry, true)?;
            }
        }
        bail!("Timed out waiting for authenticated IKE response")
    }

    pub fn authenticate(
        &mut self,
        profile: &Profile,
        credentials: &Credentials,
        otp: &mut dyn OtpProvider,
    ) -> Result<ModeConfig> {
        let mut sent_password = false;
        let mut sent_otp = false;
        let mut authenticated = false;
        let mut last = self.seen.front().and_then(|(_, p)| p.clone());
        let mut address = None;
        let mut dns = Vec::new();
        let mut routes = Vec::new();
        for _ in 0..12 {
            crate::diagnostics::check_cancelled()?;
            let (message, payloads) = self.receive(last.as_deref(), None)?;
            ensure!(
                message.exchange == 6,
                "Expected XAuth/Mode Config transaction"
            );
            let cfg = one(&payloads, CFG)?;
            ensure!(cfg.len() >= 4, "Short Mode Config payload");
            let attrs = attributes(&cfg[4..])?;
            read_mode(&attrs, &mut address, &mut dns, &mut routes)?;
            let mut response = Vec::new();
            match cfg[0] {
                1 => {
                    ensure!(
                        !authenticated,
                        "Unexpected credential request after XAuth completed"
                    );
                    let requests: Vec<_> = attrs.iter().map(|a| a.kind).collect();
                    ensure!(
                        requests.contains(&16521)
                            || requests.contains(&16522)
                            || requests.contains(&16523)
                            || requests.contains(&16529),
                        "Unsupported XAuth challenge"
                    );
                    let wants_otp = requests.contains(&16523)
                        || requests.contains(&16529)
                        || (requests.contains(&16522) && sent_password);
                    ensure!(
                        !wants_otp || !sent_otp,
                        "Gateway requested another OTP after one was submitted"
                    );
                    let token = if wants_otp { Some(otp.code()?) } else { None };
                    if let Some(code) = &token {
                        ensure!(
                            (6..=8).contains(&code.len())
                                && code.bytes().all(|b| b.is_ascii_digit()),
                            "OTP provider must return 6..8 digits"
                        );
                    }
                    for a in &attrs {
                        match a.kind {
                            16520 => {
                                ensure!(a.number()? == 0, "Only generic XAuth is supported");
                                short(&mut response, 16520, 0);
                            }
                            16521 => long(&mut response, 16521, profile.username.as_bytes())?,
                            16522 => {
                                let value = if let Some(token) = &token {
                                    token.as_bytes()
                                } else {
                                    sent_password = true;
                                    credentials.vpn_password.as_bytes()
                                };
                                long(&mut response, 16522, value)?;
                            }
                            16523 | 16529 => long(
                                &mut response,
                                a.kind,
                                token.as_ref().context("OTP required")?.as_bytes(),
                            )?,
                            16524 | 16525 => {} // Challenge text is untrusted and can contain account information.
                            _ => bail!("Unsupported XAuth request attribute {}", a.kind),
                        }
                    }
                    if wants_otp {
                        sent_otp = true;
                        crate::diagnostics::write(
                            log::Level::Info,
                            "Responding to the gateway's OTP challenge.",
                        );
                    } else {
                        crate::diagnostics::write(
                            log::Level::Info,
                            "Submitting XAuth username and password.",
                        );
                    }
                    let mut reply = vec![2, 0, cfg[2], cfg[3]];
                    reply.extend(response);
                    last = Some(self.send(6, message.id, &[Payload::new(CFG, reply)])?);
                }
                3 => {
                    if let Some(status) = attrs.iter().find(|a| a.kind == 16527) {
                        ensure!(status.number()? == 1, "Gateway rejected XAuth credentials");
                        authenticated = true;
                        crate::diagnostics::write(
                            log::Level::Info,
                            "XAuth authentication succeeded.",
                        );
                    }
                    let mut ack = cfg.to_vec();
                    ack[0] = 4;
                    self.send(6, message.id, &[Payload::new(CFG, ack)])?;
                    if authenticated && address.is_some() {
                        break;
                    }
                    if authenticated {
                        let mut request = vec![1, 0, 0, 1];
                        for kind in [1, 2, 3, 4, 28676] {
                            long(&mut request, kind, &[])?;
                        }
                        let id = u32::from_be_bytes(crypto::random()?);
                        last = Some(self.send(6, id, &[Payload::new(CFG, request)])?);
                    }
                }
                2 => {
                    ensure!(authenticated, "Mode Config arrived before XAuth success");
                    if address.is_some() {
                        break;
                    }
                    bail!("Gateway returned no virtual IPv4 address");
                }
                _ => bail!("Unexpected Mode Config message type {}", cfg[0]),
            }
        }
        ensure!(authenticated, "XAuth did not complete");
        let address = address.context("Gateway did not assign a virtual IPv4 address")?;
        ensure!(
            !address.is_unspecified() && !address.is_multicast() && !address.is_loopback(),
            "Invalid virtual address"
        );
        if routes.is_empty() {
            routes = profile.routes.clone();
        }
        Ok(ModeConfig {
            address,
            dns,
            routes,
        })
    }

    pub fn quick_mode(&mut self, profile: &Profile, address: Ipv4Addr) -> Result<ChildSa> {
        let spi = u32::from_be_bytes(crypto::random()?).max(256);
        let ni = crypto::random::<32>()?;
        let dh = if profile.pfs {
            Some(Dh::new(profile.pfs_group)?)
        } else {
            None
        };
        let mut transforms = Vec::new();
        for proposal in &profile.esp {
            let mut attrs = Vec::new();
            for (k, v) in [
                (1, 1),
                (4, 3),
                (5, if proposal.hash == Hash::Sha1 { 2 } else { 5 }),
                (6, (proposal.key_len * 8) as u16),
            ] {
                short(&mut attrs, k, v);
            }
            long(&mut attrs, 2, &profile.esp_lifetime.to_be_bytes())?;
            if profile.pfs {
                short(&mut attrs, 3, profile.pfs_group);
            }
            transforms.push((12, attrs));
        }
        let sai = sa(&transforms, 3, &spi.to_be_bytes())?;
        let idi = [&[1, 0, 0, 0][..], &address.octets()].concat();
        let idr = vec![4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut p = vec![Payload::new(SA, sai), Payload::new(NONCE, ni)];
        if let Some(dh) = &dh {
            p.push(Payload::new(KE, dh.public.clone()));
        }
        p.extend([Payload::new(ID, idi.clone()), Payload::new(ID, idr.clone())]);
        let id = u32::from_be_bytes(crypto::random()?);
        ensure!(id != 0, "Invalid random message ID");
        self.last_received = None;
        let retry = self.send(32, id, &p)?;
        let (message, response) = self.receive(Some(&retry), Some(&ni))?;
        ensure!(
            message.exchange == 32 && message.id == id,
            "Quick Mode response has wrong exchange/message ID"
        );
        let selected = selection(one(&response, SA)?)?;
        ensure!(
            selected.protocol == 3 && selected.transform == 12 && selected.spi.len() == 4,
            "Invalid ESP SA selection"
        );
        let proposal = algo(&selected.attributes, true)?;
        ensure!(
            profile.esp.contains(&proposal) && attr_num(&selected.attributes, 4)? == Some(3),
            "Gateway selected unoffered ESP parameters"
        );
        ensure!(
            attr_num(&selected.attributes, 3)?
                == if profile.pfs {
                    Some(u32::from(profile.pfs_group))
                } else {
                    None
                },
            "ESP PFS selection differs from config"
        );
        let peer_spi = u32_at(&selected.spi, 0)?;
        ensure!(peer_spi >= 256, "Invalid peer ESP SPI");
        let nr = one(&response, NONCE)?;
        ensure!((8..=256).contains(&nr.len()), "Invalid Quick Mode nonce");
        let shared = if let Some(dh) = dh {
            dh.shared(one(&response, KE)?)?
        } else {
            Zeroizing::new(Vec::new())
        };
        let ids: Vec<_> = response.iter().filter(|p| p.kind == ID).collect();
        ensure!(
            ids.len() == 2 && ids[0].body == idi && ids[1].body == idr,
            "Gateway changed Quick Mode traffic selectors"
        );
        let hash3 = self
            .proposal
            .hash
            .mac(&self.skeyid_a, &[&[0], &id.to_be_bytes(), &ni, nr]);
        let bytes = self.seal(32, id, &[], Some(hash3))?;
        raw_send(&self.socket, &bytes, true)?;
        if let Some(received) = self.last_received.take() {
            self.seen.push_back((received, Some(bytes)));
        }
        let make_keys = |spi: u32| -> EspKeys {
            let mut material = Zeroizing::new(Vec::new());
            let mut previous = Zeroizing::new(Vec::new());
            while material.len() < proposal.key_len + proposal.hash.output_len() {
                previous = Zeroizing::new(self.proposal.hash.mac(
                    &self.skeyid_d,
                    &[&previous, &shared, &[3], &spi.to_be_bytes(), &ni, nr],
                ));
                material.extend(&*previous);
            }
            EspKeys {
                spi,
                proposal,
                encryption: Zeroizing::new(material[..proposal.key_len].to_vec()),
                authentication: Zeroizing::new(
                    material[proposal.key_len..proposal.key_len + proposal.hash.output_len()]
                        .to_vec(),
                ),
            }
        };
        let lifetime = attr_num(&selected.attributes, 2)?
            .unwrap_or(profile.esp_lifetime)
            .min(profile.esp_lifetime);
        ensure!(lifetime >= 30, "ESP lifetime too short");
        crate::diagnostics::write(
            log::Level::Info,
            format!(
                "IPsec child SA established with PFS {}; AES-{} / {:?}.",
                profile.pfs,
                proposal.key_len * 8,
                proposal.hash
            ),
        );
        Ok(ChildSa {
            inbound: make_keys(spi),
            outbound: make_keys(peer_spi),
            created: Instant::now(),
            lifetime: Duration::from_secs(u64::from(lifetime)),
        })
    }

    fn informational(&mut self, message: &Message, payloads: &[Payload]) -> Result<()> {
        for p in payloads {
            if p.kind == DELETE {
                bail!("Gateway deleted the IPsec session");
            }
            if p.kind == NOTIFY && p.body.len() >= 8 {
                let kind = u16_at(&p.body, 6)?;
                if kind == 36136 {
                    ensure!(
                        p.body.len() == 28
                            && p.body[5] == 16
                            && p.body[8..24] == [self.ci, self.cr].concat(),
                        "Invalid DPD notification"
                    );
                    let mut reply = p.body.clone();
                    reply[6..8].copy_from_slice(&36137u16.to_be_bytes());
                    let id = u32::from_be_bytes(crypto::random()?);
                    self.send(5, id, &[Payload::new(NOTIFY, reply)])?;
                } else if kind == 36137
                    && p.body.len() == 28
                    && p.body[5] == 16
                    && p.body[8..24] == [self.ci, self.cr].concat()
                    && self
                        .dpd_pending
                        .is_some_and(|(seq, _, _)| u32_at(&p.body, 24).ok() == Some(seq))
                {
                    self.dpd_pending = None;
                    self.dpd_last = Instant::now();
                }
            }
        }
        if let Some(received) = self.last_received.take() {
            if self.seen.len() >= 64 {
                self.seen.pop_front();
            }
            self.seen.push_back((received, None));
        }
        let _ = message;
        Ok(())
    }
    pub fn handle_ike(&mut self, bytes: &[u8]) -> Result<()> {
        if let Some((_, reply)) = self.seen.iter().find(|(b, _)| b == bytes) {
            if let Some(reply) = reply {
                raw_send(&self.socket, reply, true)?;
            }
            return Ok(());
        }
        let (message, p) = self.open(bytes, None)?;
        ensure!(
            message.exchange == 5,
            "Unexpected post-connect IKE exchange; reconnect required"
        );
        self.informational(&message, &p)
    }
    pub fn disconnect(&mut self) -> Result<()> {
        let mut delete = vec![0, 0, 0, 1, 1, 16, 0, 1];
        delete.extend(self.ci);
        delete.extend(self.cr);
        let id = u32::from_be_bytes(crypto::random()?);
        self.send(5, id, &[Payload::new(DELETE, delete)])?;
        Ok(())
    }
    pub fn tick_dpd(&mut self) -> Result<()> {
        let request = if let Some((seq, time, tries)) = self.dpd_pending {
            if time.elapsed() < Duration::from_secs(5) {
                return Ok(());
            }
            ensure!(
                tries < 3,
                "VPN gateway stopped answering dead-peer detection"
            );
            Some((seq, tries + 1))
        } else if self.dpd_last.elapsed() >= Duration::from_secs(15) {
            self.dpd_sequence = self.dpd_sequence.wrapping_add(1);
            Some((self.dpd_sequence, 1))
        } else {
            None
        };
        if let Some((seq, tries)) = request {
            let mut body = vec![0, 0, 0, 1, 1, 16];
            body.extend(36136u16.to_be_bytes());
            body.extend(self.ci);
            body.extend(self.cr);
            body.extend(seq.to_be_bytes());
            let id = u32::from_be_bytes(crypto::random()?);
            self.last_received = None;
            self.send(5, id, &[Payload::new(NOTIFY, body)])?;
            self.dpd_pending = Some((seq, Instant::now(), tries));
        }
        Ok(())
    }
}

fn reject_notifies(payloads: &[Payload]) -> Result<()> {
    for p in payloads {
        if p.kind == NOTIFY && p.body.len() >= 8 {
            let kind = u16_at(&p.body, 6)?;
            ensure!(kind >= 16384, "Gateway sent IKE error notification {kind}");
        }
    }
    Ok(())
}
fn read_mode(
    attrs: &[Attribute],
    address: &mut Option<Ipv4Addr>,
    dns: &mut Vec<Ipv4Addr>,
    routes: &mut Vec<(Ipv4Addr, u8)>,
) -> Result<()> {
    for a in attrs {
        match a.kind {
            1 => {
                ensure!(a.value.len() == 4, "Invalid assigned IPv4 address");
                *address = Some(Ipv4Addr::from(<[u8; 4]>::try_from(&a.value[..])?));
            }
            3 => {
                ensure!(a.value.len().is_multiple_of(4), "Invalid DNS attribute");
                for b in a.value.as_chunks::<4>().0 {
                    let ip = Ipv4Addr::from(*b);
                    if !ip.is_unspecified() && !dns.contains(&ip) {
                        dns.push(ip);
                    }
                }
            }
            28676 => {
                ensure!(
                    a.value.len().is_multiple_of(14),
                    "Invalid split-include attribute"
                );
                for b in a.value.as_chunks::<14>().0 {
                    let mask = u32_at(b, 4)?;
                    let prefix = mask.leading_ones() as u8;
                    ensure!(
                        mask == if prefix == 0 {
                            0
                        } else {
                            u32::MAX << (32 - prefix)
                        },
                        "Invalid split-include mask"
                    );
                    ensure!(
                        b[8..14] == [0; 6],
                        "Protocol-specific split routes are unsupported"
                    );
                    routes.push((Ipv4Addr::from(u32_at(b, 0)? & mask), prefix));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rfc5903_group20_known_secret() {
        let private = hex::decode("099F3C7034D4A2C699884D73A375A67F7624EF7C6B3C0F160647B67414DCE655E35B538041E649EE3FAEF896783AB194").unwrap();
        let peer = hex::decode(concat!("E558DBEF53EECDE3D3FCCFC1AEA08A89A987475D12FD950D83CFA41732BC509D0D1AC43A0336DEF96FDA41D0774A3571", "DCFBEC7AACF3196472169E838430367F66EEBE3C6E70C416DD5F0C68759DD1FFF83FA40142209DFF5EAAD96DB9E6386C")).unwrap();
        let dh = Dh {
            secret: DhSecret::P384(p384::SecretKey::from_slice(&private).unwrap()),
            public: vec![0; 96],
        };
        assert_eq!(
            hex::encode_upper(&*dh.shared(&peer).unwrap()),
            "11187331C279962D93D604243FD592CB9D0A926F422E47187521287E7156C5C4D603135569B9E9D09CF5D4A270F59746"
        );
        assert!(dh.shared(&peer[..95]).is_err());
    }
    #[test]
    fn modp_sizes_and_shared_secret() {
        for (group, size) in [(2, 128), (5, 192), (14, 256), (19, 64), (20, 96)] {
            let a = Dh::new(group).unwrap();
            let b = Dh::new(group).unwrap();
            assert_eq!(a.public.len(), size);
            assert_eq!(
                &*a.shared(&b.public).unwrap(),
                &*b.shared(&a.public).unwrap()
            );
            assert!(a.shared(&vec![0; size]).is_err());
        }
    }
}
