//! RFC 2617 & RFC 7616 SIP HTTP Digest Authentication (`MD5`, `MD5-sess`, `SHA-256`).

use crate::core::{TelephonyError, TelephonyResult, md5_hex, next_u64, sha256_hex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigestAlgorithm {
    Md5,
    Md5Sess,
    Sha256,
}

impl DigestAlgorithm {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_uppercase().as_str() {
            "SHA-256" | "SHA256" => Self::Sha256,
            "MD5-SESS" => Self::Md5Sess,
            _ => Self::Md5,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Md5 => "MD5",
            Self::Md5Sess => "MD5-sess",
            Self::Sha256 => "SHA-256",
        }
    }

    fn hash_hex(self, input: &str) -> String {
        match self {
            Self::Sha256 => sha256_hex(input.as_bytes()),
            Self::Md5 | Self::Md5Sess => md5_hex(input.as_bytes()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DigestChallenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    pub qop: Option<String>,
    pub algorithm: DigestAlgorithm,
    pub stale: bool,
    pub is_proxy: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DigestCredentials {
    pub username: String,
    pub password: String,
    pub realm: Option<String>,
}

impl DigestChallenge {
    pub fn parse(header_value: &str, is_proxy: bool) -> TelephonyResult<Self> {
        let rest = header_value
            .trim()
            .strip_prefix("Digest ")
            .or_else(|| header_value.trim().strip_prefix("digest "))
            .ok_or_else(|| TelephonyError::AuthFailed(format!("not a Digest challenge: '{header_value}'")))?;

        let mut realm = String::new();
        let mut nonce = String::new();
        let mut opaque = None;
        let mut qop = None;
        let mut algorithm = DigestAlgorithm::Md5;
        let mut stale = false;

        for (k, v) in parse_kv_list(rest) {
            match k.to_ascii_lowercase().as_str() {
                "realm" => realm = v,
                "nonce" => nonce = v,
                "opaque" => opaque = Some(v),
                "qop" => qop = Some(v),
                "algorithm" => algorithm = DigestAlgorithm::parse(&v),
                "stale" => stale = v.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }

        if realm.is_empty() || nonce.is_empty() {
            return Err(TelephonyError::AuthFailed("Digest challenge missing realm or nonce".into()));
        }

        Ok(Self {
            realm,
            nonce,
            opaque,
            qop,
            algorithm,
            stale,
            is_proxy,
        })
    }

    pub fn build_authorization(
        &self,
        creds: &DigestCredentials,
        method: &str,
        uri: &str,
        nc: u32,
        cnonce: Option<&str>,
    ) -> String {
        let cnonce_owned;
        let cnonce_str = match cnonce {
            Some(c) => c,
            None => {
                cnonce_owned = format!("{:016x}", next_u64());
                &cnonce_owned
            }
        };

        let ha1_base = self
            .algorithm
            .hash_hex(&format!("{}:{}:{}", creds.username, self.realm, creds.password));
        let ha1 = if self.algorithm == DigestAlgorithm::Md5Sess {
            self.algorithm
                .hash_hex(&format!("{ha1_base}:{}:{cnonce_str}", self.nonce))
        } else {
            ha1_base
        };
        let ha2 = self.algorithm.hash_hex(&format!("{method}:{uri}"));

        let use_qop_auth = self
            .qop
            .as_deref()
            .map(|q| q.split(',').any(|tok| tok.trim().eq_ignore_ascii_case("auth")))
            .unwrap_or(false);

        let nc_hex = format!("{nc:08x}");
        let response = if use_qop_auth {
            self.algorithm.hash_hex(&format!(
                "{ha1}:{}:{nc_hex}:{cnonce_str}:auth:{ha2}",
                self.nonce
            ))
        } else {
            self.algorithm
                .hash_hex(&format!("{ha1}:{}:{ha2}", self.nonce))
        };

        let mut hdr = format!(
            "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{}\", algorithm={}",
            creds.username,
            self.realm,
            self.nonce,
            uri,
            response,
            self.algorithm.as_str()
        );
        if use_qop_auth {
            hdr.push_str(&format!(", qop=auth, nc={nc_hex}, cnonce=\"{cnonce_str}\""));
        }
        if let Some(op) = &self.opaque {
            hdr.push_str(&format!(", opaque=\"{op}\""));
        }
        hdr
    }
}

fn parse_kv_list(input: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b',' || bytes[i] == b'\t') {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b'=' && bytes[i] != b',' {
            i += 1;
        }
        let key = input[key_start..i].trim().to_owned();
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i] == b' ' {
            i += 1;
        }
        let val = if i < bytes.len() && bytes[i] == b'"' {
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            let v = input[val_start..i].to_owned();
            if i < bytes.len() {
                i += 1;
            }
            v
        } else {
            let val_start = i;
            while i < bytes.len() && bytes[i] != b',' {
                i += 1;
            }
            input[val_start..i].trim().to_owned()
        };
        if !key.is_empty() {
            out.push((key, val));
        }
    }
    out
}
