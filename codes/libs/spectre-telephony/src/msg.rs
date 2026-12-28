//! RFC 3261 SIP message model, parser, serializer, and TCP/TLS stream framing.

use crate::core::{TelephonyError, TelephonyResult};
use crate::uri::{NameAddr, SipUri};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Method {
    Invite,
    Ack,
    Bye,
    Cancel,
    Register,
    Options,
    Info,
    Refer,
    Notify,
    Subscribe,
    Message,
    Update,
    Prack,
    Other(String),
}

impl Method {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Invite => "INVITE",
            Self::Ack => "ACK",
            Self::Bye => "BYE",
            Self::Cancel => "CANCEL",
            Self::Register => "REGISTER",
            Self::Options => "OPTIONS",
            Self::Info => "INFO",
            Self::Refer => "REFER",
            Self::Notify => "NOTIFY",
            Self::Subscribe => "SUBSCRIBE",
            Self::Message => "MESSAGE",
            Self::Update => "UPDATE",
            Self::Prack => "PRACK",
            Self::Other(s) => s,
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_uppercase().as_str() {
            "INVITE" => Self::Invite,
            "ACK" => Self::Ack,
            "BYE" => Self::Bye,
            "CANCEL" => Self::Cancel,
            "REGISTER" => Self::Register,
            "OPTIONS" => Self::Options,
            "INFO" => Self::Info,
            "REFER" => Self::Refer,
            "NOTIFY" => Self::Notify,
            "SUBSCRIBE" => Self::Subscribe,
            "MESSAGE" => Self::Message,
            "UPDATE" => Self::Update,
            "PRACK" => Self::Prack,
            other => Self::Other(other.to_owned()),
        }
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Via {
    pub transport: String,
    pub host: String,
    pub port: Option<u16>,
    pub branch: String,
    pub rport: Option<Option<u16>>,
    pub received: Option<String>,
}

impl Via {
    pub fn new(transport: &str, host: &str, port: Option<u16>, branch: String) -> Self {
        Self {
            transport: transport.to_ascii_uppercase(),
            host: host.to_owned(),
            port,
            branch,
            rport: Some(None),
            received: None,
        }
    }

    pub fn parse(input: &str) -> TelephonyResult<Self> {
        let s = input.trim();
        let rest = s
            .strip_prefix("SIP/2.0/")
            .ok_or_else(|| TelephonyError::ParseError(format!("invalid Via prefix '{input}'")))?;
        let mut ws = rest.splitn(2, char::is_whitespace);
        let transport = ws
            .next()
            .ok_or_else(|| TelephonyError::ParseError("missing Via transport".into()))?
            .to_ascii_uppercase();
        let tail = ws
            .next()
            .ok_or_else(|| TelephonyError::ParseError("missing Via sent-by".into()))?
            .trim();
        let mut parts = tail.split(';');
        let hostport = parts.next().unwrap_or("").trim();
        let (host, port) = if let Some((h, p)) = hostport.rsplit_once(':') {
            if let Ok(port_num) = p.parse::<u16>() {
                (h.to_owned(), Some(port_num))
            } else {
                (hostport.to_owned(), None)
            }
        } else {
            (hostport.to_owned(), None)
        };
        let mut branch = String::new();
        let mut rport = None;
        let mut received = None;
        for param in parts {
            let param = param.trim();
            if param.is_empty() {
                continue;
            }
            if let Some((k, v)) = param.split_once('=') {
                let k = k.trim();
                let v = v.trim();
                if k.eq_ignore_ascii_case("branch") {
                    branch = v.to_owned();
                } else if k.eq_ignore_ascii_case("rport") {
                    rport = Some(v.parse::<u16>().ok());
                } else if k.eq_ignore_ascii_case("received") {
                    received = Some(v.to_owned());
                }
            } else if param.eq_ignore_ascii_case("rport") {
                rport = Some(None);
            }
        }
        Ok(Self {
            transport,
            host,
            port,
            branch,
            rport,
            received,
        })
    }
}

impl fmt::Display for Via {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SIP/2.0/{} {}", self.transport, self.host)?;
        if let Some(p) = self.port {
            write!(f, ":{p}")?;
        }
        if !self.branch.is_empty() {
            write!(f, ";branch={}", self.branch)?;
        }
        if let Some(rp) = self.rport {
            match rp {
                Some(p) => write!(f, ";rport={p}")?,
                None => write!(f, ";rport")?,
            }
        }
        if let Some(rec) = &self.received {
            write!(f, ";received={rec}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CSeq {
    pub seq: u32,
    pub method: Method,
}

impl CSeq {
    pub fn new(seq: u32, method: Method) -> Self {
        Self { seq, method }
    }

    pub fn parse(input: &str) -> TelephonyResult<Self> {
        let mut parts = input.split_whitespace();
        let seq = parts
            .next()
            .ok_or_else(|| TelephonyError::ParseError("missing CSeq number".into()))?
            .parse::<u32>()
            .map_err(|_| TelephonyError::ParseError(format!("invalid CSeq '{input}'")))?;
        let method = Method::parse(
            parts
                .next()
                .ok_or_else(|| TelephonyError::ParseError("missing CSeq method".into()))?,
        );
        Ok(Self { seq, method })
    }
}

impl fmt::Display for CSeq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.seq, self.method)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartLine {
    Request { method: Method, uri: SipUri },
    Response { status_code: u16, reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SipMessage {
    pub start_line: StartLine,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl SipMessage {
    pub fn new_request(method: Method, uri: SipUri) -> Self {
        Self {
            start_line: StartLine::Request { method, uri },
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn new_response(status_code: u16, reason: &str) -> Self {
        Self {
            start_line: StartLine::Response {
                status_code,
                reason: reason.to_owned(),
            },
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn is_request(&self) -> bool {
        matches!(self.start_line, StartLine::Request { .. })
    }

    pub fn is_response(&self) -> bool {
        matches!(self.start_line, StartLine::Response { .. })
    }

    pub fn method(&self) -> Option<&Method> {
        match &self.start_line {
            StartLine::Request { method, .. } => Some(method),
            StartLine::Response { .. } => None,
        }
    }

    pub fn request_uri(&self) -> Option<&SipUri> {
        match &self.start_line {
            StartLine::Request { uri, .. } => Some(uri),
            StartLine::Response { .. } => None,
        }
    }

    pub fn status_code(&self) -> Option<u16> {
        match &self.start_line {
            StartLine::Response { status_code, .. } => Some(*status_code),
            StartLine::Request { .. } => None,
        }
    }

    pub fn reason_phrase(&self) -> Option<&str> {
        match &self.start_line {
            StartLine::Response { reason, .. } => Some(reason),
            StartLine::Request { .. } => None,
        }
    }

    pub fn add_header(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.headers.push((name.into(), value.into()));
    }

    pub fn set_header(&mut self, name: impl Into<String>, value: impl Into<String>) {
        let name_s = name.into();
        let val_s = value.into();
        if let Some((_, existing)) = self
            .headers
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case(&name_s))
        {
            *existing = val_s;
        } else {
            self.headers.push((name_s, val_s));
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn headers_named<'a>(&'a self, name: &'a str) -> Vec<&'a str> {
        self.headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .collect()
    }

    pub fn call_id(&self) -> Option<&str> {
        self.header("Call-ID")
    }

    pub fn cseq(&self) -> Option<CSeq> {
        self.header("CSeq").and_then(|v| CSeq::parse(v).ok())
    }

    pub fn from(&self) -> Option<NameAddr> {
        self.header("From").and_then(|v| NameAddr::parse(v).ok())
    }

    pub fn to(&self) -> Option<NameAddr> {
        self.header("To").and_then(|v| NameAddr::parse(v).ok())
    }

    pub fn contact(&self) -> Option<NameAddr> {
        self.header("Contact").and_then(|v| NameAddr::parse(v).ok())
    }

    pub fn top_via(&self) -> Option<Via> {
        self.header("Via").and_then(|v| Via::parse(v).ok())
    }

    pub fn set_body(&mut self, content_type: &str, body: Vec<u8>) {
        self.set_header("Content-Type", content_type);
        self.set_header("Content-Length", body.len().to_string());
        self.body = body;
    }

    pub fn body_str(&self) -> &str {
        std::str::from_utf8(&self.body).unwrap_or("")
    }

    pub fn response_from_request(req: &SipMessage, status_code: u16, reason: &str) -> Self {
        let mut resp = Self::new_response(status_code, reason);
        for v in req.headers_named("Via") {
            resp.add_header("Via", v);
        }
        if let Some(f) = req.header("From") {
            resp.add_header("From", f);
        }
        if let Some(t) = req.header("To") {
            resp.add_header("To", t);
        }
        if let Some(cid) = req.header("Call-ID") {
            resp.add_header("Call-ID", cid);
        }
        if let Some(cseq) = req.header("CSeq") {
            resp.add_header("CSeq", cseq);
        }
        for rr in req.headers_named("Record-Route") {
            resp.add_header("Record-Route", rr);
        }
        resp.set_header("Content-Length", "0");
        resp
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = String::new();
        match &self.start_line {
            StartLine::Request { method, uri } => {
                out.push_str(&format!("{method} {uri} SIP/2.0\r\n"));
            }
            StartLine::Response { status_code, reason } => {
                out.push_str(&format!("SIP/2.0 {status_code} {reason}\r\n"));
            }
        }
        let mut has_content_len = false;
        for (k, v) in &self.headers {
            if k.eq_ignore_ascii_case("Content-Length") {
                has_content_len = true;
                out.push_str(&format!("Content-Length: {}\r\n", self.body.len()));
            } else {
                out.push_str(&format!("{k}: {v}\r\n"));
            }
        }
        if !has_content_len {
            out.push_str(&format!("Content-Length: {}\r\n", self.body.len()));
        }
        out.push_str("\r\n");
        let mut bytes = out.into_bytes();
        bytes.extend_from_slice(&self.body);
        bytes
    }

    pub fn parse(data: &[u8]) -> TelephonyResult<Self> {
        let (head_bytes, body_bytes) = if let Some(idx) = find_subslice(data, b"\r\n\r\n") {
            (&data[..idx], &data[idx + 4..])
        } else if let Some(idx) = find_subslice(data, b"\n\n") {
            (&data[..idx], &data[idx + 2..])
        } else {
            (data, &[][..])
        };

        let head_str = std::str::from_utf8(head_bytes)
            .map_err(|_| TelephonyError::ParseError("SIP headers are not valid UTF-8".into()))?;
        let mut lines = head_str.lines();
        let first = lines
            .next()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .ok_or_else(|| TelephonyError::ParseError("empty SIP message".into()))?;

        let start_line = if let Some(rest) = first.strip_prefix("SIP/2.0 ") {
            let mut parts = rest.splitn(2, ' ');
            let code = parts
                .next()
                .ok_or_else(|| TelephonyError::ParseError("missing SIP status code".into()))?
                .parse::<u16>()
                .map_err(|_| TelephonyError::ParseError(format!("invalid status code in '{first}'")))?;
            let reason = parts.next().unwrap_or("").trim().to_owned();
            StartLine::Response {
                status_code: code,
                reason,
            }
        } else {
            let mut parts = first.split_whitespace();
            let method = Method::parse(
                parts
                    .next()
                    .ok_or_else(|| TelephonyError::ParseError("missing SIP method".into()))?,
            );
            let uri_str = parts
                .next()
                .ok_or_else(|| TelephonyError::ParseError("missing SIP Request-URI".into()))?;
            let version = parts.next().unwrap_or("");
            if !version.eq_ignore_ascii_case("SIP/2.0") {
                return Err(TelephonyError::ParseError(format!("unsupported SIP version '{version}'")));
            }
            let uri = SipUri::parse(uri_str)?;
            StartLine::Request { method, uri }
        };

        let mut headers: Vec<(String, String)> = Vec::new();
        for raw_line in lines {
            if raw_line.starts_with(' ') || raw_line.starts_with('\t') {
                if let Some((_, last_val)) = headers.last_mut() {
                    last_val.push(' ');
                    last_val.push_str(raw_line.trim());
                }
                continue;
            }
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            let (raw_name, raw_val) = line
                .split_once(':')
                .ok_or_else(|| TelephonyError::ParseError(format!("malformed SIP header '{line}'")))?;
            let name = expand_compact_header(raw_name.trim());
            headers.push((name.to_owned(), raw_val.trim().to_owned()));
        }

        let content_len = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("Content-Length"))
            .and_then(|(_, v)| v.parse::<usize>().ok());
        let body = match content_len {
            Some(len) if len <= body_bytes.len() => body_bytes[..len].to_vec(),
            _ => body_bytes.to_vec(),
        };

        Ok(Self {
            start_line,
            headers,
            body,
        })
    }

    /// Extract one complete SIP message from a TCP/TLS byte stream buffer using `Content-Length`.
    /// Returns `Ok(Some((msg, bytes_consumed)))` if a full message is ready, or `Ok(None)` if incomplete.
    pub fn parse_stream_frame(buf: &[u8]) -> TelephonyResult<Option<(Self, usize)>> {
        // Skip leading CRLF keep-alive pings (RFC 5626)
        let mut start = 0;
        while start + 1 < buf.len() && buf[start] == b'\r' && buf[start + 1] == b'\n' {
            start += 2;
        }
        let slice = &buf[start..];
        let Some(sep) = find_subslice(slice, b"\r\n\r\n") else {
            return Ok(None);
        };
        let header_end = sep + 4;
        let head_str = std::str::from_utf8(&slice[..sep])
            .map_err(|_| TelephonyError::ParseError("non-UTF8 SIP TCP headers".into()))?;
        let mut content_len = 0usize;
        for line in head_str.lines().skip(1) {
            if let Some((k, v)) = line.split_once(':') {
                let k = k.trim();
                if k.eq_ignore_ascii_case("Content-Length") || k.eq_ignore_ascii_case("l") {
                    content_len = v.trim().parse::<usize>().unwrap_or(0);
                }
            }
        }
        let total = header_end + content_len;
        if slice.len() < total {
            return Ok(None);
        }
        let msg = Self::parse(&slice[..total])?;
        Ok(Some((msg, start + total)))
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn expand_compact_header(name: &str) -> &str {
    match name {
        "i" | "I" => "Call-ID",
        "m" | "M" => "Contact",
        "e" | "E" => "Content-Encoding",
        "l" | "L" => "Content-Length",
        "c" | "C" => "Content-Type",
        "f" | "F" => "From",
        "s" | "S" => "Subject",
        "k" | "K" => "Supported",
        "t" | "T" => "To",
        "v" | "V" => "Via",
        "o" | "O" => "Event",
        "r" | "R" => "Refer-To",
        "x" | "X" => "Session-Expires",
        other => other,
    }
}

pub fn default_reason_phrase(code: u16) -> &'static str {
    match code {
        100 => "Trying",
        180 => "Ringing",
        183 => "Session Progress",
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        422 => "Session Interval Too Small",
        480 => "Temporarily Unavailable",
        481 => "Call/Transaction Does Not Exist",
        486 => "Busy Here",
        487 => "Request Terminated",
        488 => "Not Acceptable Here",
        500 => "Server Internal Error",
        503 => "Service Unavailable",
        603 => "Decline",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tcp_stream_framing_splits_back_to_back_messages() {
        let mut m1 = SipMessage::new_request(Method::Options, SipUri::sip(None, "spectre.foo", None));
        m1.set_body("text/plain", b"hello".to_vec());
        let m2 = SipMessage::new_response(200, "OK");

        let mut stream = b"\r\n\r\n".to_vec();
        stream.extend_from_slice(&m1.to_bytes());
        stream.extend_from_slice(&m2.to_bytes());

        // Partial slice must return None
        assert!(SipMessage::parse_stream_frame(&stream[..20]).unwrap().is_none());

        let (p1, n1) = SipMessage::parse_stream_frame(&stream).unwrap().unwrap();
        assert_eq!(p1.body_str(), "hello");
        let (p2, n2) = SipMessage::parse_stream_frame(&stream[n1..]).unwrap().unwrap();
        assert_eq!(p2.status_code(), Some(200));
        assert_eq!(n1 + n2, stream.len());
    }
}
