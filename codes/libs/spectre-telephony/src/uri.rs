//! RFC 3261 `sip:`/`sips:` and RFC 3966 `tel:` URI parser, serializer, and `NameAddr`.

use crate::core::{TelephonyError, TelephonyResult};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UriScheme {
    Sip,
    Sips,
    Tel,
}

impl UriScheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sip => "sip",
            Self::Sips => "sips",
            Self::Tel => "tel",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Sip => 5060,
            Self::Sips => 5061,
            Self::Tel => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SipUri {
    pub scheme: UriScheme,
    pub user: Option<String>,
    pub password: Option<String>,
    pub host: String,
    pub port: Option<u16>,
    pub params: Vec<(String, Option<String>)>,
    pub headers: Vec<(String, String)>,
}

impl SipUri {
    pub fn sip(user: Option<&str>, host: &str, port: Option<u16>) -> Self {
        Self {
            scheme: UriScheme::Sip,
            user: user.map(ToOwned::to_owned),
            password: None,
            host: host.to_owned(),
            port,
            params: Vec::new(),
            headers: Vec::new(),
        }
    }

    pub fn tel(number: &str) -> Self {
        Self {
            scheme: UriScheme::Tel,
            user: Some(number.to_owned()),
            password: None,
            host: String::new(),
            port: None,
            params: Vec::new(),
            headers: Vec::new(),
        }
    }

    pub fn with_param(mut self, key: &str, value: Option<&str>) -> Self {
        self.params.push((key.to_owned(), value.map(ToOwned::to_owned)));
        self
    }

    pub fn param(&self, key: &str) -> Option<Option<&str>> {
        self.params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_deref())
    }

    pub fn effective_port(&self) -> u16 {
        self.port.unwrap_or_else(|| self.scheme.default_port())
    }

    pub fn parse(input: &str) -> TelephonyResult<Self> {
        let s = input.trim();
        let (scheme, rest) = if let Some(r) = s.strip_prefix("sips:").or_else(|| s.strip_prefix("SIPS:")) {
            (UriScheme::Sips, r)
        } else if let Some(r) = s.strip_prefix("sip:").or_else(|| s.strip_prefix("SIP:")) {
            (UriScheme::Sip, r)
        } else if let Some(r) = s.strip_prefix("tel:").or_else(|| s.strip_prefix("TEL:")) {
            (UriScheme::Tel, r)
        } else {
            return Err(TelephonyError::InvalidUri(format!("missing sip:/sips:/tel: scheme in '{input}'")));
        };

        if scheme == UriScheme::Tel {
            let mut parts = rest.split(';');
            let number = parts
                .next()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .ok_or_else(|| TelephonyError::InvalidUri("empty tel: URI".into()))?;
            let mut params = Vec::new();
            for p in parts {
                if let Some((k, v)) = p.split_once('=') {
                    params.push((k.trim().to_owned(), Some(v.trim().to_owned())));
                } else if !p.trim().is_empty() {
                    params.push((p.trim().to_owned(), None));
                }
            }
            return Ok(Self {
                scheme,
                user: Some(number.to_owned()),
                password: None,
                host: String::new(),
                port: None,
                params,
                headers: Vec::new(),
            });
        }

        let (before_hdrs, hdr_part) = match rest.split_once('?') {
            Some((a, b)) => (a, Some(b)),
            None => (rest, None),
        };

        let mut semi_parts = before_hdrs.split(';');
        let authority = semi_parts.next().unwrap_or("");
        let mut params = Vec::new();
        for p in semi_parts {
            let p = p.trim();
            if p.is_empty() {
                continue;
            }
            if let Some((k, v)) = p.split_once('=') {
                params.push((k.trim().to_owned(), Some(v.trim().to_owned())));
            } else {
                params.push((p.to_owned(), None));
            }
        }

        let mut headers = Vec::new();
        if let Some(h) = hdr_part {
            for kv in h.split('&') {
                if let Some((k, v)) = kv.split_once('=') {
                    headers.push((k.to_owned(), v.to_owned()));
                }
            }
        }

        let (userinfo, hostport) = match authority.rsplit_once('@') {
            Some((u, hp)) => (Some(u), hp),
            None => (None, authority),
        };

        let (user, password) = match userinfo {
            Some(u) => match u.split_once(':') {
                Some((usr, pwd)) => (Some(usr.to_owned()), Some(pwd.to_owned())),
                None => (Some(u.to_owned()), None),
            },
            None => (None, None),
        };

        let (host, port) = if hostport.starts_with('[') {
            let close = hostport
                .find(']')
                .ok_or_else(|| TelephonyError::InvalidUri(format!("unclosed IPv6 host in '{input}'")))?;
            let h = &hostport[..=close];
            let rem = &hostport[close + 1..];
            let p = if let Some(ps) = rem.strip_prefix(':') {
                Some(
                    ps.parse::<u16>()
                        .map_err(|_| TelephonyError::InvalidUri(format!("invalid port '{ps}'")))?,
                )
            } else {
                None
            };
            (h.to_owned(), p)
        } else if let Some((h, ps)) = hostport.rsplit_once(':') {
            let p = ps
                .parse::<u16>()
                .map_err(|_| TelephonyError::InvalidUri(format!("invalid port '{ps}'")))?;
            (h.to_owned(), Some(p))
        } else {
            (hostport.to_owned(), None)
        };

        if host.is_empty() {
            return Err(TelephonyError::InvalidUri(format!("empty host in '{input}'")));
        }

        Ok(Self {
            scheme,
            user,
            password,
            host,
            port,
            params,
            headers,
        })
    }

    pub fn aor(&self) -> String {
        match self.scheme {
            UriScheme::Tel => format!("tel:{}", self.user.as_deref().unwrap_or("")),
            _ => match &self.user {
                Some(u) => format!("{}:{u}@{}", self.scheme.as_str(), self.host),
                None => format!("{}:{}", self.scheme.as_str(), self.host),
            },
        }
    }
}

impl fmt::Display for SipUri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.scheme.as_str())?;
        if self.scheme == UriScheme::Tel {
            if let Some(u) = &self.user {
                write!(f, "{u}")?;
            }
        } else {
            if let Some(u) = &self.user {
                write!(f, "{u}")?;
                if let Some(pw) = &self.password {
                    write!(f, ":{pw}")?;
                }
                write!(f, "@")?;
            }
            write!(f, "{}", self.host)?;
            if let Some(port) = self.port {
                write!(f, ":{port}")?;
            }
        }
        for (k, v) in &self.params {
            match v {
                Some(val) => write!(f, ";{k}={val}")?,
                None => write!(f, ";{k}")?,
            }
        }
        if !self.headers.is_empty() {
            write!(f, "?")?;
            for (i, (k, v)) in self.headers.iter().enumerate() {
                if i > 0 {
                    write!(f, "&")?;
                }
                write!(f, "{k}={v}")?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameAddr {
    pub display_name: Option<String>,
    pub uri: SipUri,
    pub params: Vec<(String, Option<String>)>,
}

impl NameAddr {
    pub fn new(display_name: Option<&str>, uri: SipUri) -> Self {
        Self {
            display_name: display_name.map(ToOwned::to_owned),
            uri,
            params: Vec::new(),
        }
    }

    pub fn with_tag(mut self, tag: &str) -> Self {
        self.set_param("tag", Some(tag));
        self
    }

    pub fn tag(&self) -> Option<&str> {
        self.param("tag").flatten()
    }

    pub fn param(&self, key: &str) -> Option<Option<&str>> {
        self.params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_deref())
    }

    pub fn set_param(&mut self, key: &str, value: Option<&str>) {
        if let Some((_, existing)) = self.params.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            *existing = value.map(ToOwned::to_owned);
        } else {
            self.params.push((key.to_owned(), value.map(ToOwned::to_owned)));
        }
    }

    pub fn parse(input: &str) -> TelephonyResult<Self> {
        let s = input.trim();
        if let Some(lt) = s.find('<') {
            let gt = s
                .find('>')
                .ok_or_else(|| TelephonyError::InvalidUri(format!("missing '>' in NameAddr '{input}'")))?;
            let display = s[..lt].trim().trim_matches('"').trim();
            let display_name = if display.is_empty() {
                None
            } else {
                Some(display.to_owned())
            };
            let uri = SipUri::parse(&s[lt + 1..gt])?;
            let mut params = Vec::new();
            for p in s[gt + 1..].split(';') {
                let p = p.trim();
                if p.is_empty() {
                    continue;
                }
                if let Some((k, v)) = p.split_once('=') {
                    params.push((k.trim().to_owned(), Some(v.trim().to_owned())));
                } else {
                    params.push((p.to_owned(), None));
                }
            }
            Ok(Self {
                display_name,
                uri,
                params,
            })
        } else {
            let mut parts = s.split(';');
            let uri_str = parts.next().unwrap_or("");
            let uri = SipUri::parse(uri_str)?;
            let mut params = Vec::new();
            for p in parts {
                let p = p.trim();
                if p.is_empty() {
                    continue;
                }
                if let Some((k, v)) = p.split_once('=') {
                    params.push((k.trim().to_owned(), Some(v.trim().to_owned())));
                } else {
                    params.push((p.to_owned(), None));
                }
            }
            Ok(Self {
                display_name: None,
                uri,
                params,
            })
        }
    }
}

impl fmt::Display for NameAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(name) = &self.display_name {
            write!(f, "\"{name}\" ")?;
        }
        write!(f, "<{}>", self.uri)?;
        for (k, v) in &self.params {
            match v {
                Some(val) => write!(f, ";{k}={val}")?,
                None => write!(f, ";{k}")?,
            }
        }
        Ok(())
    }
}
