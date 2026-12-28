//! RFC 3711 SRTP (AES_CM_128_HMAC_SHA1_80) & RFC 4568 SDES `a=crypto:` codec.
//!
//! Pure-Rust implementation using our FIPS-197 AES-128-CTR and RFC 2104 HMAC-SHA1.

use crate::core::{Aes128, TelephonyError, TelephonyResult, base64_decode, base64_encode, hmac_sha1, next_u64};

pub const SRTP_CRYPTO_SUITE_AES_CM_128_HMAC_SHA1_80: &str = "AES_CM_128_HMAC_SHA1_80";
const SRTP_TAG_LEN: usize = 10; // 80-bit authentication tag

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SdesCrypto {
    pub tag: u32,
    pub suite: String,
    pub master_key: [u8; 16],
    pub master_salt: [u8; 14],
}

impl SdesCrypto {
    pub fn generate(tag: u32) -> Self {
        let mut master_key = [0u8; 16];
        let mut master_salt = [0u8; 14];
        master_key[0..8].copy_from_slice(&next_u64().to_be_bytes());
        master_key[8..16].copy_from_slice(&next_u64().to_be_bytes());
        let s1 = next_u64().to_be_bytes();
        let s2 = next_u64().to_be_bytes();
        master_salt[0..8].copy_from_slice(&s1);
        master_salt[8..14].copy_from_slice(&s2[0..6]);
        Self {
            tag,
            suite: SRTP_CRYPTO_SUITE_AES_CM_128_HMAC_SHA1_80.into(),
            master_key,
            master_salt,
        }
    }

    pub fn to_sdp_value(&self) -> String {
        let mut combined = [0u8; 30];
        combined[0..16].copy_from_slice(&self.master_key);
        combined[16..30].copy_from_slice(&self.master_salt);
        format!(
            "{} {} inline:{}",
            self.tag,
            self.suite,
            base64_encode(&combined)
        )
    }

    pub fn parse_sdp_value(val: &str) -> TelephonyResult<Self> {
        let parts: Vec<&str> = val.split_whitespace().collect();
        if parts.len() < 3 {
            return Err(TelephonyError::ParseError(format!("invalid SDES a=crypto: '{val}'")));
        }
        let tag = parts[0]
            .parse::<u32>()
            .map_err(|_| TelephonyError::ParseError("invalid SDES tag".into()))?;
        let suite = parts[1].to_owned();
        let inline = parts[2]
            .strip_prefix("inline:")
            .ok_or_else(|| TelephonyError::ParseError("SDES missing inline: key".into()))?;
        let b64_part = inline.split('|').next().unwrap_or(inline);
        let raw = base64_decode(b64_part)?;
        if raw.len() < 30 {
            return Err(TelephonyError::CryptoError("SDES master key+salt shorter than 30 bytes".into()));
        }
        let mut master_key = [0u8; 16];
        let mut master_salt = [0u8; 14];
        master_key.copy_from_slice(&raw[0..16]);
        master_salt.copy_from_slice(&raw[16..30]);
        Ok(Self {
            tag,
            suite,
            master_key,
            master_salt,
        })
    }
}

/// RFC 3711 SRTP cryptographic context (AES_CM_128_HMAC_SHA1_80).
#[derive(Clone, Debug)]
pub struct SrtpContext {
    enc_cipher: Aes128,
    session_salt: [u8; 14],
    session_auth_key: [u8; 20],
    roc: u32,
}

impl SrtpContext {
    /// Derive SRTP session encryption key, auth key, and salt per RFC 3711 Section 4.3.1.
    pub fn from_sdes(sdes: &SdesCrypto) -> Self {
        let master = Aes128::new(sdes.master_key);
        let mut enc_key = [0u8; 16];
        derive_label(&master, &sdes.master_salt, 0x00, &mut enc_key);
        let mut auth_key = [0u8; 20];
        derive_label(&master, &sdes.master_salt, 0x01, &mut auth_key);
        let mut salt = [0u8; 14];
        derive_label(&master, &sdes.master_salt, 0x02, &mut salt);
        Self {
            enc_cipher: Aes128::new(enc_key),
            session_salt: salt,
            session_auth_key: auth_key,
            roc: 0,
        }
    }

    fn build_iv(&self, ssrc: u32, seq: u16) -> [u8; 16] {
        let mut iv = [0u8; 16];
        iv[0..14].copy_from_slice(&self.session_salt);
        let ssrc_b = ssrc.to_be_bytes();
        for i in 0..4 {
            iv[4 + i] ^= ssrc_b[i];
        }
        let index: u64 = ((self.roc as u64) << 16) | (seq as u64);
        let idx_b = index.to_be_bytes();
        for i in 0..6 {
            iv[8 + i] ^= idx_b[2 + i];
        }
        iv
    }

    /// Protect a serialized RTP packet: encrypt payload in-place with AES-128-CTR and append 80-bit HMAC-SHA1 tag.
    pub fn protect(&self, rtp_bytes: &[u8]) -> TelephonyResult<Vec<u8>> {
        if rtp_bytes.len() < 12 {
            return Err(TelephonyError::CryptoError("RTP packet too short for SRTP".into()));
        }
        let cc = (rtp_bytes[0] & 0x0f) as usize;
        let header_len = 12 + cc * 4;
        if rtp_bytes.len() < header_len {
            return Err(TelephonyError::CryptoError("truncated RTP header".into()));
        }
        let seq = u16::from_be_bytes([rtp_bytes[2], rtp_bytes[3]]);
        let ssrc = u32::from_be_bytes([rtp_bytes[8], rtp_bytes[9], rtp_bytes[10], rtp_bytes[11]]);

        let mut out = rtp_bytes.to_vec();
        let iv = self.build_iv(ssrc, seq);
        self.enc_cipher.apply_ctr(iv, &mut out[header_len..]);

        // RFC 3711 Section 4.2: HMAC-SHA1 over (encrypted_packet || ROC)
        let mut auth_input = Vec::with_capacity(out.len() + 4);
        auth_input.extend_from_slice(&out);
        auth_input.extend_from_slice(&self.roc.to_be_bytes());
        let mac = hmac_sha1(&self.session_auth_key, &auth_input);
        out.extend_from_slice(&mac[..SRTP_TAG_LEN]);
        Ok(out)
    }

    /// Verify the 80-bit HMAC-SHA1 authentication tag and decrypt the RTP payload.
    pub fn unprotect(&self, srtp_bytes: &[u8]) -> TelephonyResult<Vec<u8>> {
        if srtp_bytes.len() < 12 + SRTP_TAG_LEN {
            return Err(TelephonyError::CryptoError("SRTP packet too short".into()));
        }
        let body_len = srtp_bytes.len() - SRTP_TAG_LEN;
        let packet_part = &srtp_bytes[..body_len];
        let tag_part = &srtp_bytes[body_len..];

        let mut auth_input = Vec::with_capacity(body_len + 4);
        auth_input.extend_from_slice(packet_part);
        auth_input.extend_from_slice(&self.roc.to_be_bytes());
        let expected_mac = hmac_sha1(&self.session_auth_key, &auth_input);
        if expected_mac[..SRTP_TAG_LEN] != *tag_part {
            return Err(TelephonyError::CryptoError("SRTP authentication tag mismatch".into()));
        }

        let cc = (packet_part[0] & 0x0f) as usize;
        let header_len = 12 + cc * 4;
        if body_len < header_len {
            return Err(TelephonyError::CryptoError("truncated SRTP header".into()));
        }
        let seq = u16::from_be_bytes([packet_part[2], packet_part[3]]);
        let ssrc = u32::from_be_bytes([packet_part[8], packet_part[9], packet_part[10], packet_part[11]]);

        let mut out = packet_part.to_vec();
        let iv = self.build_iv(ssrc, seq);
        self.enc_cipher.apply_ctr(iv, &mut out[header_len..]);
        Ok(out)
    }
}

fn derive_label(master: &Aes128, salt: &[u8; 14], label: u8, out: &mut [u8]) {
    let mut iv = [0u8; 16];
    iv[0..14].copy_from_slice(salt);
    iv[7] ^= label;
    out.fill(0);
    master.apply_ctr(iv, out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rtp::RtpPacket;

    #[test]
    fn sdes_and_srtp_protect_unprotect_roundtrip() {
        let sdes = SdesCrypto::generate(1);
        let parsed = SdesCrypto::parse_sdp_value(&sdes.to_sdp_value()).unwrap();
        assert_eq!(parsed, sdes);

        let ctx = SrtpContext::from_sdes(&parsed);
        let pkt = RtpPacket::new(0, 42, 3200, 0x1122_3344, vec![0x55; 160]);
        let plain = pkt.encode();
        let mut protected = ctx.protect(&plain).unwrap();
        assert_ne!(&protected[12..172], &plain[12..172]);

        let recovered = ctx.unprotect(&protected).unwrap();
        assert_eq!(recovered, plain);

        // Tampering with a single byte must fail authentication
        protected[20] ^= 0x01;
        assert!(ctx.unprotect(&protected).is_err());
    }
}
