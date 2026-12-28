//! RFC 3856 / RFC 6665 SIP Presence (`SUBSCRIBE` / `NOTIFY`, PIDF XML) & RFC 3428 SIP `MESSAGE` IM.

use crate::core::{generate_branch, generate_call_id, generate_tag};
use crate::msg::{CSeq, Method, SipMessage, Via};
use crate::transport::TransportKind;
use crate::uri::{NameAddr, SipUri};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresenceStatus {
    Open,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PidfPresence {
    pub entity: String,
    pub status: PresenceStatus,
    pub note: Option<String>,
}

impl PidfPresence {
    pub fn to_xml(&self) -> String {
        let basic = match self.status {
            PresenceStatus::Open => "open",
            PresenceStatus::Closed => "closed",
        };
        let note_xml = match &self.note {
            Some(n) => format!("    <note>{n}</note>\n"),
            None => String::new(),
        };
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <presence xmlns=\"urn:ietf:params:xml:ns:pidf\" entity=\"{}\">\n\
             \x20\x20<tuple id=\"spectre\">\n\
             \x20\x20\x20\x20<status><basic>{basic}</basic></status>\n\
             {note_xml}\
             \x20\x20</tuple>\n\
             </presence>\n",
            self.entity
        )
    }

    pub fn parse_xml(xml: &str) -> Option<Self> {
        let entity = extract_attr(xml, "entity").unwrap_or_default();
        let basic = extract_tag(xml, "basic")?;
        let status = if basic.eq_ignore_ascii_case("open") {
            PresenceStatus::Open
        } else {
            PresenceStatus::Closed
        };
        let note = extract_tag(xml, "note");
        Some(Self {
            entity,
            status,
            note,
        })
    }
}

fn extract_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(xml[start..end].trim().to_owned())
}

fn extract_attr(xml: &str, attr: &str) -> Option<String> {
    let pat = format!("{attr}=\"");
    let start = xml.find(&pat)? + pat.len();
    let end = xml[start..].find('"')? + start;
    Some(xml[start..end].to_owned())
}

/// Build an RFC 3428 SIP `MESSAGE` instant message request.
pub fn build_sip_message(
    from: &NameAddr,
    to: &SipUri,
    body_text: &str,
    via_host: &str,
    via_port: u16,
    transport: TransportKind,
) -> SipMessage {
    let mut from_tagged = from.clone();
    if from_tagged.tag().is_none() {
        from_tagged.set_param("tag", Some(&generate_tag()));
    }
    let mut req = SipMessage::new_request(Method::Message, to.clone());
    req.add_header(
        "Via",
        Via::new(transport.via_token(), via_host, Some(via_port), generate_branch()).to_string(),
    );
    req.add_header("Max-Forwards", "70");
    req.add_header("From", from_tagged.to_string());
    req.add_header("To", NameAddr::new(None, to.clone()).to_string());
    req.add_header("Call-ID", generate_call_id(via_host));
    req.add_header("CSeq", CSeq::new(1, Method::Message).to_string());
    req.add_header("User-Agent", "SpectreOS-Phone/0.1 (spectre-telephony)");
    req.set_body("text/plain; charset=UTF-8", body_text.as_bytes().to_vec());
    req
}

/// Build an RFC 3856 SIP `SUBSCRIBE` for `Event: presence`.
pub fn build_presence_subscribe(
    from: &NameAddr,
    target: &SipUri,
    contact: &SipUri,
    expires_secs: u32,
    via_host: &str,
    via_port: u16,
    transport: TransportKind,
) -> SipMessage {
    let mut from_tagged = from.clone();
    if from_tagged.tag().is_none() {
        from_tagged.set_param("tag", Some(&generate_tag()));
    }
    let mut req = SipMessage::new_request(Method::Subscribe, target.clone());
    req.add_header(
        "Via",
        Via::new(transport.via_token(), via_host, Some(via_port), generate_branch()).to_string(),
    );
    req.add_header("Max-Forwards", "70");
    req.add_header("From", from_tagged.to_string());
    req.add_header("To", NameAddr::new(None, target.clone()).to_string());
    req.add_header("Call-ID", generate_call_id(via_host));
    req.add_header("CSeq", CSeq::new(1, Method::Subscribe).to_string());
    req.add_header("Contact", NameAddr::new(None, contact.clone()).to_string());
    req.add_header("Event", "presence");
    req.add_header("Accept", "application/pidf+xml");
    req.add_header("Expires", expires_secs.to_string());
    req
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pidf_xml_roundtrip() {
        let p = PidfPresence {
            entity: "sip:alice@spectre.foo".into(),
            status: PresenceStatus::Open,
            note: Some("Available on SpectreOS".into()),
        };
        let parsed = PidfPresence::parse_xml(&p.to_xml()).unwrap();
        assert_eq!(parsed, p);
    }
}
