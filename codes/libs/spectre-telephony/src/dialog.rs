//! RFC 3261 Dialog (with Route/Record-Route), Registration Client, and INVITE Session
//! (INVITE auth retry, 100rel PRACK, re-INVITE hold/resume, REFER transfer, Session-Expires).

use crate::auth::{DigestChallenge, DigestCredentials};
use crate::core::{generate_branch, generate_call_id, generate_tag};
use crate::msg::{CSeq, Method, SipMessage, Via, default_reason_phrase};
use crate::sdp::{MediaDirection, NegotiatedAudio, RtpMap, SdpSession};
use crate::srtp::SdesCrypto;
use crate::transport::TransportKind;
use crate::uri::{NameAddr, SipUri};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogState {
    Null,
    Early,
    Confirmed,
    Terminated,
}

#[derive(Clone, Debug)]
pub struct SipDialog {
    pub call_id: String,
    pub local_uri: NameAddr,
    pub remote_uri: NameAddr,
    pub remote_target: SipUri,
    pub local_tag: String,
    pub remote_tag: Option<String>,
    pub local_cseq: u32,
    pub remote_cseq: Option<u32>,
    pub route_set: Vec<NameAddr>,
    pub state: DialogState,
}

impl SipDialog {
    pub fn new_uac(local_uri: NameAddr, remote_uri: NameAddr, host: &str) -> Self {
        let local_tag = generate_tag();
        let mut local = local_uri;
        local.set_param("tag", Some(&local_tag));
        let remote_target = remote_uri.uri.clone();
        Self {
            call_id: generate_call_id(host),
            local_uri: local,
            remote_uri,
            remote_target,
            local_tag,
            remote_tag: None,
            local_cseq: 1,
            remote_cseq: None,
            route_set: Vec::new(),
            state: DialogState::Null,
        }
    }

    pub fn from_incoming_invite(req: &SipMessage) -> Option<Self> {
        let call_id = req.call_id()?.to_owned();
        let remote_uri = req.from()?;
        let remote_tag = remote_uri.tag().map(ToOwned::to_owned);
        let mut local_uri = req.to()?;
        let local_tag = generate_tag();
        local_uri.set_param("tag", Some(&local_tag));
        let remote_target = req
            .contact()
            .map(|c| c.uri)
            .unwrap_or_else(|| remote_uri.uri.clone());
        let remote_cseq = req.cseq().map(|c| c.seq);
        let route_set: Vec<NameAddr> = req
            .headers_named("Record-Route")
            .into_iter()
            .filter_map(|rr| NameAddr::parse(rr).ok())
            .collect();
        Some(Self {
            call_id,
            local_uri,
            remote_uri,
            remote_target,
            local_tag,
            remote_tag,
            local_cseq: 1,
            remote_cseq,
            route_set,
            state: DialogState::Early,
        })
    }

    pub fn update_route_set_from_response(&mut self, resp: &SipMessage) {
        let rrs: Vec<NameAddr> = resp
            .headers_named("Record-Route")
            .into_iter()
            .rev()
            .filter_map(|rr| NameAddr::parse(rr).ok())
            .collect();
        if !rrs.is_empty() {
            self.route_set = rrs;
        }
    }

    pub fn next_cseq(&mut self) -> u32 {
        let cur = self.local_cseq;
        self.local_cseq = self.local_cseq.wrapping_add(1);
        cur
    }

    pub fn build_in_dialog_request(
        &mut self,
        method: Method,
        via_host: &str,
        via_port: u16,
        transport: TransportKind,
        contact: &SipUri,
    ) -> SipMessage {
        let cseq = self.next_cseq();
        let mut req = SipMessage::new_request(method.clone(), self.remote_target.clone());
        req.add_header(
            "Via",
            Via::new(transport.via_token(), via_host, Some(via_port), generate_branch()).to_string(),
        );
        req.add_header("Max-Forwards", "70");
        for route in &self.route_set {
            req.add_header("Route", route.to_string());
        }
        req.add_header("From", self.local_uri.to_string());
        let mut to = self.remote_uri.clone();
        if let Some(rt) = &self.remote_tag {
            to.set_param("tag", Some(rt));
        }
        req.add_header("To", to.to_string());
        req.add_header("Call-ID", self.call_id.clone());
        req.add_header("CSeq", CSeq::new(cseq, method).to_string());
        req.add_header("Contact", NameAddr::new(None, contact.clone()).to_string());
        req.add_header("User-Agent", "SpectreOS-Phone/0.1 (spectre-telephony)");
        req
    }

    pub fn build_ack(
        &self,
        invite_cseq: u32,
        via_host: &str,
        via_port: u16,
        transport: TransportKind,
    ) -> SipMessage {
        let mut req = SipMessage::new_request(Method::Ack, self.remote_target.clone());
        req.add_header(
            "Via",
            Via::new(transport.via_token(), via_host, Some(via_port), generate_branch()).to_string(),
        );
        req.add_header("Max-Forwards", "70");
        for route in &self.route_set {
            req.add_header("Route", route.to_string());
        }
        req.add_header("From", self.local_uri.to_string());
        let mut to = self.remote_uri.clone();
        if let Some(rt) = &self.remote_tag {
            to.set_param("tag", Some(rt));
        }
        req.add_header("To", to.to_string());
        req.add_header("Call-ID", self.call_id.clone());
        req.add_header("CSeq", CSeq::new(invite_cseq, Method::Ack).to_string());
        req
    }

    /// Build RFC 3262 PRACK acknowledging a reliable 18x provisional response (`RSeq`).
    pub fn build_prack(
        &mut self,
        rseq: u32,
        invite_cseq: u32,
        via_host: &str,
        via_port: u16,
        transport: TransportKind,
        contact: &SipUri,
    ) -> SipMessage {
        let mut req = self.build_in_dialog_request(Method::Prack, via_host, via_port, transport, contact);
        req.add_header("RAck", format!("{rseq} {invite_cseq} INVITE"));
        req
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegState {
    Unregistered,
    Registering,
    Registered,
    Failed,
}

#[derive(Clone, Debug)]
pub struct RegClient {
    pub aor: SipUri,
    pub registrar: SipUri,
    pub contact: SipUri,
    pub credentials: DigestCredentials,
    pub transport: TransportKind,
    pub expires_secs: u32,
    pub call_id: String,
    pub from_tag: String,
    pub cseq: u32,
    pub auth_nc: u32,
    pub state: RegState,
    pub last_status_code: Option<u16>,
    pub last_reason: String,
    pub refresh_at_ms: Option<u64>,
}

impl RegClient {
    pub fn new(
        aor: SipUri,
        registrar: SipUri,
        contact: SipUri,
        credentials: DigestCredentials,
        transport: TransportKind,
        expires_secs: u32,
    ) -> Self {
        let host = aor.host.clone();
        Self {
            aor,
            registrar,
            contact,
            credentials,
            transport,
            expires_secs,
            call_id: generate_call_id(&host),
            from_tag: generate_tag(),
            cseq: 0,
            auth_nc: 0,
            state: RegState::Unregistered,
            last_status_code: None,
            last_reason: String::new(),
            refresh_at_ms: None,
        }
    }

    pub fn build_register(
        &mut self,
        via_host: &str,
        via_port: u16,
        expires_override: Option<u32>,
        challenge: Option<&DigestChallenge>,
    ) -> SipMessage {
        self.cseq = self.cseq.wrapping_add(1);
        let expires = expires_override.unwrap_or(self.expires_secs);
        let mut req = SipMessage::new_request(Method::Register, self.registrar.clone());
        req.add_header(
            "Via",
            Via::new(
                self.transport.via_token(),
                via_host,
                Some(via_port),
                generate_branch(),
            )
            .to_string(),
        );
        req.add_header("Max-Forwards", "70");
        req.add_header(
            "From",
            NameAddr::new(None, self.aor.clone())
                .with_tag(&self.from_tag)
                .to_string(),
        );
        req.add_header("To", NameAddr::new(None, self.aor.clone()).to_string());
        req.add_header("Call-ID", self.call_id.clone());
        req.add_header("CSeq", CSeq::new(self.cseq, Method::Register).to_string());
        req.add_header("Contact", NameAddr::new(None, self.contact.clone()).to_string());
        req.add_header("Expires", expires.to_string());
        req.add_header(
            "Allow",
            "INVITE, ACK, CANCEL, OPTIONS, BYE, REFER, NOTIFY, SUBSCRIBE, MESSAGE, PRACK, INFO",
        );
        req.add_header("Supported", "100rel, timer, replaces");
        req.add_header("User-Agent", "SpectreOS-Phone/0.1 (spectre-telephony)");

        if let Some(ch) = challenge {
            self.auth_nc = self.auth_nc.wrapping_add(1);
            let auth_val = ch.build_authorization(
                &self.credentials,
                "REGISTER",
                &self.registrar.to_string(),
                self.auth_nc,
                None,
            );
            req.add_header(
                if ch.is_proxy { "Proxy-Authorization" } else { "Authorization" },
                auth_val,
            );
        }

        self.state = if expires == 0 {
            RegState::Unregistered
        } else {
            RegState::Registering
        };
        req
    }

    pub fn on_response(&mut self, resp: &SipMessage, now_ms: u64) -> Option<DigestChallenge> {
        let code = resp.status_code()?;
        self.last_status_code = Some(code);
        self.last_reason = resp
            .reason_phrase()
            .unwrap_or(default_reason_phrase(code))
            .to_owned();

        match code {
            200..=299 => {
                if self.state == RegState::Unregistered {
                    self.refresh_at_ms = None;
                } else {
                    self.state = RegState::Registered;
                    let exp = resp
                        .header("Expires")
                        .and_then(|v| v.parse::<u64>().ok())
                        .unwrap_or(self.expires_secs as u64);
                    let refresh_secs = (exp * 4 / 5).max(30);
                    self.refresh_at_ms = Some(now_ms + refresh_secs * 1000);
                }
                None
            }
            401 => resp
                .header("WWW-Authenticate")
                .and_then(|h| DigestChallenge::parse(h, false).ok()),
            407 => resp
                .header("Proxy-Authenticate")
                .and_then(|h| DigestChallenge::parse(h, true).ok()),
            300..=699 => {
                self.state = RegState::Failed;
                None
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InviteState {
    Null,
    Calling,
    Incoming,
    Early,
    Connecting,
    Confirmed,
    Disconnected,
}

#[derive(Clone, Debug)]
pub struct InviteSession {
    pub dialog: SipDialog,
    pub state: InviteState,
    pub local_sdp: Option<SdpSession>,
    pub remote_sdp: Option<SdpSession>,
    pub negotiated: Option<NegotiatedAudio>,
    pub on_hold: bool,
    pub last_invite_cseq: u32,
    pub auth_attempts: u8,
    pub session_expires_secs: Option<u32>,
    pub incoming_invite: Option<SipMessage>,
}

impl InviteSession {
    pub fn new_outgoing(
        local_uri: NameAddr,
        remote_uri: NameAddr,
        local_ip: &str,
        local_rtp_port: u16,
        enable_srtp: bool,
    ) -> Self {
        let dialog = SipDialog::new_uac(local_uri, remote_uri, local_ip);
        let crypto = enable_srtp.then(|| SdesCrypto::generate(1));
        let offer = SdpSession::default_audio_offer(
            local_ip,
            local_rtp_port,
            1000 + (crate::core::next_u64() % 900_000),
            1,
            MediaDirection::SendRecv,
            &[],
            crypto,
        );
        Self {
            dialog,
            state: InviteState::Null,
            local_sdp: Some(offer),
            remote_sdp: None,
            negotiated: None,
            on_hold: false,
            last_invite_cseq: 1,
            auth_attempts: 0,
            session_expires_secs: Some(1800),
            incoming_invite: None,
        }
    }

    pub fn from_incoming(req: SipMessage) -> Option<Self> {
        let dialog = SipDialog::from_incoming_invite(&req)?;
        let remote_sdp = if !req.body.is_empty() {
            SdpSession::parse(req.body_str()).ok()
        } else {
            None
        };
        let last_invite_cseq = req.cseq().map(|c| c.seq).unwrap_or(1);
        Some(Self {
            dialog,
            state: InviteState::Incoming,
            local_sdp: None,
            remote_sdp,
            negotiated: None,
            on_hold: false,
            last_invite_cseq,
            auth_attempts: 0,
            session_expires_secs: Some(1800),
            incoming_invite: Some(req),
        })
    }

    pub fn build_invite(
        &mut self,
        via_host: &str,
        via_port: u16,
        transport: TransportKind,
        contact: &SipUri,
        challenge: Option<(&DigestChallenge, &DigestCredentials)>,
    ) -> SipMessage {
        let mut req = self
            .dialog
            .build_in_dialog_request(Method::Invite, via_host, via_port, transport, contact);
        self.last_invite_cseq = req.cseq().map(|c| c.seq).unwrap_or(1);
        req.add_header("Allow", "INVITE, ACK, CANCEL, OPTIONS, BYE, REFER, NOTIFY, PRACK, INFO");
        req.add_header("Supported", "100rel, timer, replaces");
        if let Some(se) = self.session_expires_secs {
            req.add_header("Session-Expires", se.to_string());
        }
        if let Some((ch, creds)) = challenge {
            self.auth_attempts = self.auth_attempts.saturating_add(1);
            let auth = ch.build_authorization(
                creds,
                "INVITE",
                &self.dialog.remote_target.to_string(),
                self.auth_attempts as u32,
                None,
            );
            req.add_header(
                if ch.is_proxy { "Proxy-Authorization" } else { "Authorization" },
                auth,
            );
        }
        if let Some(sdp) = &self.local_sdp {
            req.set_body("application/sdp", sdp.to_string().into_bytes());
        }
        if self.state == InviteState::Null {
            self.state = InviteState::Calling;
        }
        req
    }

    pub fn build_answer_200(
        &mut self,
        local_ip: &str,
        local_rtp_port: u16,
        contact: &SipUri,
    ) -> Option<SipMessage> {
        let req = self.incoming_invite.as_ref()?;
        let mut resp = SipMessage::response_from_request(req, 200, "OK");
        resp.set_header("To", self.dialog.local_uri.to_string());
        resp.add_header("Contact", NameAddr::new(None, contact.clone()).to_string());
        if let Some(remote_offer) = &self.remote_sdp {
            let local_codecs = [RtpMap::pcmu(), RtpMap::pcma(), RtpMap::l16_16k(), RtpMap::l16_8k()];
            if let Ok((answer, negotiated)) =
                SdpSession::negotiate_answer(remote_offer, local_ip, local_rtp_port, &local_codecs)
            {
                resp.set_body("application/sdp", answer.to_string().into_bytes());
                self.local_sdp = Some(answer);
                self.negotiated = Some(negotiated);
            }
        }
        self.dialog.state = DialogState::Confirmed;
        self.state = InviteState::Confirmed;
        Some(resp)
    }

    /// Answer an inbound in-dialog re-INVITE (e.g., remote Hold `sendonly` or Resume `sendrecv`).
    pub fn answer_reinvite(
        &mut self,
        req: &SipMessage,
        local_ip: &str,
        local_rtp_port: u16,
        contact: &SipUri,
    ) -> SipMessage {
        let mut resp = SipMessage::response_from_request(req, 200, "OK");
        resp.set_header("To", self.dialog.local_uri.to_string());
        resp.add_header("Contact", NameAddr::new(None, contact.clone()).to_string());
        if !req.body.is_empty()
            && let Ok(remote_offer) = SdpSession::parse(req.body_str())
        {
            if let Some(m) = remote_offer.media.first() {
                self.on_hold = matches!(m.direction, MediaDirection::SendOnly | MediaDirection::Inactive);
            }
            let local_codecs = [RtpMap::pcmu(), RtpMap::pcma(), RtpMap::l16_16k(), RtpMap::l16_8k()];
            if let Ok((answer, negotiated)) =
                SdpSession::negotiate_answer(&remote_offer, local_ip, local_rtp_port, &local_codecs)
            {
                resp.set_body("application/sdp", answer.to_string().into_bytes());
                self.local_sdp = Some(answer);
                self.negotiated = Some(negotiated);
            }
            self.remote_sdp = Some(remote_offer);
        }
        resp
    }

    pub fn build_hold_reinvite(
        &mut self,
        hold: bool,
        via_host: &str,
        via_port: u16,
        transport: TransportKind,
        contact: &SipUri,
    ) -> SipMessage {
        self.on_hold = hold;
        if let Some(sdp) = &mut self.local_sdp {
            sdp.session_version = sdp.session_version.wrapping_add(1);
            if let Some(m) = sdp.media.first_mut() {
                m.direction = if hold {
                    MediaDirection::SendOnly
                } else {
                    MediaDirection::SendRecv
                };
            }
        }
        self.build_invite(via_host, via_port, transport, contact, None)
    }

    pub fn build_refer(
        &mut self,
        refer_to: &SipUri,
        via_host: &str,
        via_port: u16,
        transport: TransportKind,
        contact: &SipUri,
    ) -> SipMessage {
        let mut req = self
            .dialog
            .build_in_dialog_request(Method::Refer, via_host, via_port, transport, contact);
        req.add_header("Refer-To", format!("<{refer_to}>"));
        req.add_header("Referred-By", self.dialog.local_uri.to_string());
        req
    }

    pub fn build_bye(
        &mut self,
        via_host: &str,
        via_port: u16,
        transport: TransportKind,
        contact: &SipUri,
    ) -> SipMessage {
        self.dialog.state = DialogState::Terminated;
        self.state = InviteState::Disconnected;
        self.dialog
            .build_in_dialog_request(Method::Bye, via_host, via_port, transport, contact)
    }
}
