//! RFC 5389 STUN & RFC 5766 TURN message codec and native UDP reflexive probe.

use crate::core::{TelephonyError, TelephonyResult, crc32, hmac_sha1, next_u64};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

pub const STUN_MAGIC_COOKIE: u32 = 0x2112_A442;
pub const STUN_FINGERPRINT_XOR: u32 = 0x5354_554E;

pub const METHOD_BINDING_REQUEST: u16 = 0x0001;
pub const METHOD_BINDING_RESPONSE: u16 = 0x0101;
pub const METHOD_BINDING_ERROR: u16 = 0x0111;
pub const METHOD_ALLOCATE_REQUEST: u16 = 0x0003;
pub const METHOD_ALLOCATE_RESPONSE: u16 = 0x0103;
pub const METHOD_REFRESH_REQUEST: u16 = 0x0004;
pub const METHOD_CREATE_PERMISSION_REQUEST: u16 = 0x0008;

pub const ATTR_MAPPED_ADDRESS: u16 = 0x0001;
pub const ATTR_USERNAME: u16 = 0x0006;
pub const ATTR_MESSAGE_INTEGRITY: u16 = 0x0008;
pub const ATTR_ERROR_CODE: u16 = 0x0009;
pub const ATTR_LIFETIME: u16 = 0x000D;
pub const ATTR_XOR_PEER_ADDRESS: u16 = 0x0012;
pub const ATTR_REALM: u16 = 0x0014;
pub const ATTR_NONCE: u16 = 0x0015;
pub const ATTR_XOR_RELAYED_ADDRESS: u16 = 0x0016;
pub const ATTR_REQUESTED_TRANSPORT: u16 = 0x0019;
pub const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;
pub const ATTR_SOFTWARE: u16 = 0x8022;
pub const ATTR_FINGERPRINT: u16 = 0x8028;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StunAttribute {
    MappedAddress(SocketAddr),
    XorMappedAddress(SocketAddr),
    XorRelayedAddress(SocketAddr),
    XorPeerAddress(SocketAddr),
    Username(String),
    Realm(String),
    Nonce(String),
    Lifetime(u32),
    RequestedTransport(u8),
    Software(String),
    ErrorCode { code: u16, reason: String },
    MessageIntegrity([u8; 20]),
    Fingerprint(u32),
    Unknown { attr_type: u16, value: Vec<u8> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StunMessage {
    pub msg_type: u16,
    pub transaction_id: [u8; 12],
    pub attributes: Vec<StunAttribute>,
}

fn new_tid() -> [u8; 12] {
    let mut tid = [0u8; 12];
    let a = next_u64().to_be_bytes();
    let b = next_u64().to_be_bytes();
    tid[0..8].copy_from_slice(&a);
    tid[8..12].copy_from_slice(&b[0..4]);
    tid
}

impl StunMessage {
    pub fn new_binding_request() -> Self {
        Self {
            msg_type: METHOD_BINDING_REQUEST,
            transaction_id: new_tid(),
            attributes: vec![StunAttribute::Software("spectre-telephony/0.1".into())],
        }
    }

    pub fn new_binding_response(transaction_id: [u8; 12], mapped: SocketAddr) -> Self {
        Self {
            msg_type: METHOD_BINDING_RESPONSE,
            transaction_id,
            attributes: vec![StunAttribute::XorMappedAddress(mapped)],
        }
    }

    /// Build a TURN Allocate Request (RFC 5766) requesting UDP relay (protocol 17).
    pub fn new_turn_allocate_request(username: Option<&str>, realm: Option<&str>, nonce: Option<&str>) -> Self {
        let mut attributes = vec![
            StunAttribute::RequestedTransport(17),
            StunAttribute::Lifetime(600),
            StunAttribute::Software("spectre-telephony/0.1".into()),
        ];
        if let Some(u) = username {
            attributes.push(StunAttribute::Username(u.to_owned()));
        }
        if let Some(r) = realm {
            attributes.push(StunAttribute::Realm(r.to_owned()));
        }
        if let Some(n) = nonce {
            attributes.push(StunAttribute::Nonce(n.to_owned()));
        }
        Self {
            msg_type: METHOD_ALLOCATE_REQUEST,
            transaction_id: new_tid(),
            attributes,
        }
    }

    pub fn mapped_address(&self) -> Option<SocketAddr> {
        for attr in &self.attributes {
            if let StunAttribute::XorMappedAddress(addr) = attr {
                return Some(*addr);
            }
        }
        for attr in &self.attributes {
            if let StunAttribute::MappedAddress(addr) = attr {
                return Some(*addr);
            }
        }
        None
    }

    pub fn relayed_address(&self) -> Option<SocketAddr> {
        self.attributes.iter().find_map(|a| match a {
            StunAttribute::XorRelayedAddress(addr) => Some(*addr),
            _ => None,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        self.encode_with_options(None, true)
    }

    pub fn encode_with_options(&self, integrity_key: Option<&[u8]>, fingerprint: bool) -> Vec<u8> {
        let mut body = Vec::new();
        for attr in &self.attributes {
            match attr {
                StunAttribute::MappedAddress(addr) => {
                    encode_attr(&mut body, ATTR_MAPPED_ADDRESS, &encode_addr(*addr, false, &self.transaction_id));
                }
                StunAttribute::XorMappedAddress(addr) => {
                    encode_attr(&mut body, ATTR_XOR_MAPPED_ADDRESS, &encode_addr(*addr, true, &self.transaction_id));
                }
                StunAttribute::XorRelayedAddress(addr) => {
                    encode_attr(&mut body, ATTR_XOR_RELAYED_ADDRESS, &encode_addr(*addr, true, &self.transaction_id));
                }
                StunAttribute::XorPeerAddress(addr) => {
                    encode_attr(&mut body, ATTR_XOR_PEER_ADDRESS, &encode_addr(*addr, true, &self.transaction_id));
                }
                StunAttribute::Username(u) => encode_attr(&mut body, ATTR_USERNAME, u.as_bytes()),
                StunAttribute::Realm(r) => encode_attr(&mut body, ATTR_REALM, r.as_bytes()),
                StunAttribute::Nonce(n) => encode_attr(&mut body, ATTR_NONCE, n.as_bytes()),
                StunAttribute::Lifetime(secs) => encode_attr(&mut body, ATTR_LIFETIME, &secs.to_be_bytes()),
                StunAttribute::RequestedTransport(proto) => {
                    encode_attr(&mut body, ATTR_REQUESTED_TRANSPORT, &[*proto, 0, 0, 0]);
                }
                StunAttribute::Software(s) => encode_attr(&mut body, ATTR_SOFTWARE, s.as_bytes()),
                StunAttribute::ErrorCode { code, reason } => {
                    let mut v = Vec::with_capacity(4 + reason.len());
                    v.push(0);
                    v.push(0);
                    v.push((code / 100) as u8);
                    v.push((code % 100) as u8);
                    v.extend_from_slice(reason.as_bytes());
                    encode_attr(&mut body, ATTR_ERROR_CODE, &v);
                }
                StunAttribute::MessageIntegrity(hmac) => encode_attr(&mut body, ATTR_MESSAGE_INTEGRITY, hmac),
                StunAttribute::Fingerprint(fp) => encode_attr(&mut body, ATTR_FINGERPRINT, &fp.to_be_bytes()),
                StunAttribute::Unknown { attr_type, value } => encode_attr(&mut body, *attr_type, value),
            }
        }

        let mut packet = Vec::with_capacity(20 + body.len() + 32);
        packet.extend_from_slice(&self.msg_type.to_be_bytes());
        packet.extend_from_slice(&(body.len() as u16).to_be_bytes());
        packet.extend_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
        packet.extend_from_slice(&self.transaction_id);
        packet.extend_from_slice(&body);

        if let Some(key) = integrity_key {
            let new_len = (packet.len() - 20 + 24) as u16;
            packet[2..4].copy_from_slice(&new_len.to_be_bytes());
            let mac = hmac_sha1(key, &packet);
            encode_attr(&mut packet, ATTR_MESSAGE_INTEGRITY, &mac);
        }

        if fingerprint {
            let new_len = (packet.len() - 20 + 8) as u16;
            packet[2..4].copy_from_slice(&new_len.to_be_bytes());
            let fp = crc32(&packet) ^ STUN_FINGERPRINT_XOR;
            encode_attr(&mut packet, ATTR_FINGERPRINT, &fp.to_be_bytes());
        }

        packet
    }

    pub fn decode(data: &[u8]) -> TelephonyResult<Self> {
        if data.len() < 20 {
            return Err(TelephonyError::ParseError("STUN packet shorter than 20 bytes".into()));
        }
        let msg_type = u16::from_be_bytes([data[0], data[1]]);
        if msg_type & 0xC000 != 0 {
            return Err(TelephonyError::ParseError("STUN top two bits must be zero".into()));
        }
        let msg_len = u16::from_be_bytes([data[2], data[3]]) as usize;
        let cookie = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
        if cookie != STUN_MAGIC_COOKIE {
            return Err(TelephonyError::ParseError("invalid STUN magic cookie".into()));
        }
        if data.len() < 20 + msg_len {
            return Err(TelephonyError::ParseError("truncated STUN payload".into()));
        }
        let mut tid = [0u8; 12];
        tid.copy_from_slice(&data[8..20]);

        let mut attributes = Vec::new();
        let mut offset = 20;
        let end = 20 + msg_len;
        while offset + 4 <= end {
            let attr_type = u16::from_be_bytes([data[offset], data[offset + 1]]);
            let attr_len = u16::from_be_bytes([data[offset + 2], data[offset + 3]]) as usize;
            offset += 4;
            if offset + attr_len > end {
                return Err(TelephonyError::ParseError("truncated STUN attribute".into()));
            }
            let val = &data[offset..offset + attr_len];
            let attr = match attr_type {
                ATTR_MAPPED_ADDRESS => StunAttribute::MappedAddress(decode_addr(val, false, &tid)?),
                ATTR_XOR_MAPPED_ADDRESS => StunAttribute::XorMappedAddress(decode_addr(val, true, &tid)?),
                ATTR_XOR_RELAYED_ADDRESS => StunAttribute::XorRelayedAddress(decode_addr(val, true, &tid)?),
                ATTR_XOR_PEER_ADDRESS => StunAttribute::XorPeerAddress(decode_addr(val, true, &tid)?),
                ATTR_USERNAME => StunAttribute::Username(String::from_utf8_lossy(val).into_owned()),
                ATTR_REALM => StunAttribute::Realm(String::from_utf8_lossy(val).into_owned()),
                ATTR_NONCE => StunAttribute::Nonce(String::from_utf8_lossy(val).into_owned()),
                ATTR_LIFETIME if val.len() == 4 => {
                    StunAttribute::Lifetime(u32::from_be_bytes([val[0], val[1], val[2], val[3]]))
                }
                ATTR_REQUESTED_TRANSPORT if !val.is_empty() => StunAttribute::RequestedTransport(val[0]),
                ATTR_SOFTWARE => StunAttribute::Software(String::from_utf8_lossy(val).into_owned()),
                ATTR_ERROR_CODE if val.len() >= 4 => {
                    let class = (val[2] & 0x07) as u16;
                    let number = val[3] as u16;
                    StunAttribute::ErrorCode {
                        code: class * 100 + number,
                        reason: String::from_utf8_lossy(&val[4..]).into_owned(),
                    }
                }
                ATTR_MESSAGE_INTEGRITY if val.len() == 20 => {
                    let mut mac = [0u8; 20];
                    mac.copy_from_slice(val);
                    StunAttribute::MessageIntegrity(mac)
                }
                ATTR_FINGERPRINT if val.len() == 4 => {
                    let fp = u32::from_be_bytes([val[0], val[1], val[2], val[3]]);
                    let expected = crc32(&data[..offset - 4]) ^ STUN_FINGERPRINT_XOR;
                    if fp != expected {
                        return Err(TelephonyError::ParseError("STUN fingerprint mismatch".into()));
                    }
                    StunAttribute::Fingerprint(fp)
                }
                _ => StunAttribute::Unknown {
                    attr_type,
                    value: val.to_vec(),
                },
            };
            attributes.push(attr);
            offset += (attr_len + 3) & !3;
        }

        Ok(Self {
            msg_type,
            transaction_id: tid,
            attributes,
        })
    }
}

fn encode_attr(buf: &mut Vec<u8>, attr_type: u16, value: &[u8]) {
    buf.extend_from_slice(&attr_type.to_be_bytes());
    buf.extend_from_slice(&(value.len() as u16).to_be_bytes());
    buf.extend_from_slice(value);
    let pad = (4 - (value.len() % 4)) % 4;
    for _ in 0..pad {
        buf.push(0);
    }
}

fn encode_addr(addr: SocketAddr, xor: bool, tid: &[u8; 12]) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(0);
    let port = if xor {
        addr.port() ^ ((STUN_MAGIC_COOKIE >> 16) as u16)
    } else {
        addr.port()
    };
    match addr.ip() {
        IpAddr::V4(v4) => {
            out.push(0x01);
            out.extend_from_slice(&port.to_be_bytes());
            let mut octets = v4.octets();
            if xor {
                let cookie = STUN_MAGIC_COOKIE.to_be_bytes();
                for i in 0..4 {
                    octets[i] ^= cookie[i];
                }
            }
            out.extend_from_slice(&octets);
        }
        IpAddr::V6(v6) => {
            out.push(0x02);
            out.extend_from_slice(&port.to_be_bytes());
            let mut octets = v6.octets();
            if xor {
                let cookie = STUN_MAGIC_COOKIE.to_be_bytes();
                for i in 0..4 {
                    octets[i] ^= cookie[i];
                }
                for i in 0..12 {
                    octets[4 + i] ^= tid[i];
                }
            }
            out.extend_from_slice(&octets);
        }
    }
    out
}

fn decode_addr(val: &[u8], xor: bool, tid: &[u8; 12]) -> TelephonyResult<SocketAddr> {
    if val.len() < 8 {
        return Err(TelephonyError::ParseError("STUN address attribute too short".into()));
    }
    let family = val[1];
    let raw_port = u16::from_be_bytes([val[2], val[3]]);
    let port = if xor {
        raw_port ^ ((STUN_MAGIC_COOKIE >> 16) as u16)
    } else {
        raw_port
    };
    match family {
        0x01 => {
            let mut octets = [val[4], val[5], val[6], val[7]];
            if xor {
                let cookie = STUN_MAGIC_COOKIE.to_be_bytes();
                for i in 0..4 {
                    octets[i] ^= cookie[i];
                }
            }
            Ok(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(octets)), port))
        }
        0x02 if val.len() >= 20 => {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&val[4..20]);
            if xor {
                let cookie = STUN_MAGIC_COOKIE.to_be_bytes();
                for i in 0..4 {
                    octets[i] ^= cookie[i];
                }
                for i in 0..12 {
                    octets[4 + i] ^= tid[i];
                }
            }
            Ok(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), port))
        }
        _ => Err(TelephonyError::ParseError(format!("unknown STUN address family {family}"))),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn probe_stun_server(server: &str, timeout_ms: u64) -> TelephonyResult<SocketAddr> {
    use std::net::UdpSocket;
    use std::time::Duration;

    let sock = UdpSocket::bind("0.0.0.0:0")
        .map_err(|e| TelephonyError::TransportError(format!("STUN bind failed: {e}")))?;
    sock.set_read_timeout(Some(Duration::from_millis(timeout_ms)))
        .map_err(|e| TelephonyError::TransportError(format!("STUN timeout config failed: {e}")))?;
    let req = StunMessage::new_binding_request();
    sock.send_to(&req.encode(), server)
        .map_err(|e| TelephonyError::TransportError(format!("STUN send failed: {e}")))?;
    let mut buf = [0u8; 512];
    let (n, _) = sock
        .recv_from(&mut buf)
        .map_err(|e| TelephonyError::Timeout(format!("STUN recv timed out: {e}")))?;
    let resp = StunMessage::decode(&buf[..n])?;
    if resp.transaction_id != req.transaction_id {
        return Err(TelephonyError::ParseError("STUN transaction ID mismatch".into()));
    }
    resp.mapped_address()
        .ok_or_else(|| TelephonyError::ParseError("STUN response missing mapped address".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stun_and_turn_roundtrip() {
        let req = StunMessage::new_turn_allocate_request(Some("alice"), Some("spectre.foo"), Some("n1"));
        let decoded_req = StunMessage::decode(&req.encode()).unwrap();
        assert_eq!(decoded_req.msg_type, METHOD_ALLOCATE_REQUEST);

        let relay: SocketAddr = "198.51.100.20:49152".parse().unwrap();
        let resp = StunMessage {
            msg_type: METHOD_ALLOCATE_RESPONSE,
            transaction_id: req.transaction_id,
            attributes: vec![StunAttribute::XorRelayedAddress(relay)],
        };
        let dec_resp = StunMessage::decode(&resp.encode_with_options(Some(b"turn-key"), true)).unwrap();
        assert_eq!(dec_resp.relayed_address(), Some(relay));
    }
}
