//! High-level multi-account, multi-call `UserAgent` engine combining SIP VoIP and Cellular lines.

use crate::auth::{DigestChallenge, DigestCredentials};
use crate::codec::{AudioCodec, ToneGenerator};
use crate::conference::ConferenceBridge;
use crate::dialog::{DialogState, InviteSession, InviteState, RegClient, RegState};
use crate::jbuf::{JitterBuffer, MediaQualityStats};
use crate::msg::{Method, SipMessage, default_reason_phrase};
use crate::presence::{PidfPresence, build_presence_subscribe, build_sip_message};
use crate::core::{TelephonyError, TelephonyResult};
use crate::rtp::{RtpPacket, RtpSession};
use crate::sdp::{RtpMap, SdpSession};
use crate::srtp::SrtpContext;
use crate::transaction::TransactionManager;
use crate::transport::{SipTransport, TransportKind, TransportPacket};
use crate::uri::{NameAddr, SipUri};
use std::collections::HashMap;

pub type AccountId = u32;
pub type CallId = u32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallLine {
    Cellular { sim_slot: u8, carrier: String },
    Sip { account_id: AccountId, label: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SipAccountConfig {
    pub display_name: String,
    pub username: String,
    pub domain: String,
    pub password: String,
    pub proxy: Option<String>,
    pub port: u16,
    pub transport: TransportKind,
    pub stun_server: Option<String>,
    pub enable_srtp: bool,
    pub expires_secs: u32,
    pub auto_register: bool,
}

impl SipAccountConfig {
    pub fn aor(&self) -> SipUri {
        SipUri::sip(Some(&self.username), &self.domain, None)
    }

    pub fn registrar_uri(&self) -> SipUri {
        let host = self.proxy.as_deref().unwrap_or(&self.domain);
        let port = if self.port == self.transport.default_port() {
            None
        } else {
            Some(self.port)
        };
        SipUri::sip(None, host, port)
    }

    pub fn server_socket_addr(&self) -> String {
        let host = self.proxy.as_deref().unwrap_or(&self.domain);
        format!("{host}:{}", self.port)
    }
}

#[derive(Clone, Debug)]
pub struct SipAccount {
    pub id: AccountId,
    pub config: SipAccountConfig,
    pub reg: RegClient,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallDirection {
    Outgoing,
    Incoming,
}

#[derive(Clone, Debug)]
pub struct CallMedia {
    pub codec: AudioCodec,
    pub rtp: RtpSession,
    pub dtmf_pt: u8,
    pub jbuf: JitterBuffer,
    pub tonegen: ToneGenerator,
    pub tx_srtp: Option<SrtpContext>,
    pub rx_srtp: Option<SrtpContext>,
    pub muted: bool,
    pub speaker: bool,
}

impl CallMedia {
    pub fn new(codec: AudioCodec, pt: u8, dtmf_pt: u8) -> Self {
        Self {
            codec,
            rtp: RtpSession::new(pt),
            dtmf_pt,
            jbuf: JitterBuffer::new(8000, 2, 24),
            tonegen: ToneGenerator::new(8000),
            tx_srtp: None,
            rx_srtp: None,
            muted: false,
            speaker: false,
        }
    }

    pub fn is_encrypted(&self) -> bool {
        self.tx_srtp.is_some() || self.rx_srtp.is_some()
    }

    pub fn encode_audio_frame(&mut self, pcm: &[i16]) -> RtpPacket {
        let payload = if self.muted {
            self.codec.encode(&vec![0i16; pcm.len()])
        } else {
            self.codec.encode(pcm)
        };
        self.rtp.build_packet(payload, pcm.len() as u32, false)
    }

    pub fn receive_rtp(&mut self, pkt: &RtpPacket, arrival_ms: u64) {
        self.rtp.record_received(pkt);
        let pcm = self.codec.decode(&pkt.payload);
        self.jbuf.push(pkt.sequence_number, pkt.timestamp, arrival_ms, pcm);
    }

    pub fn stats(&self) -> MediaQualityStats {
        self.jbuf.stats
    }
}

#[derive(Clone, Debug)]
pub struct CallRecord {
    pub id: CallId,
    pub account_id: AccountId,
    pub direction: CallDirection,
    pub remote_display: String,
    pub remote_uri: String,
    pub session: InviteSession,
    pub media: CallMedia,
    pub started_at_ms: u64,
    pub connected_at_ms: Option<u64>,
    pub dtmf_history: String,
}

#[derive(Clone, Debug)]
pub enum UaEvent {
    AccountRegistrationChanged {
        account_id: AccountId,
        state: RegState,
        status_code: Option<u16>,
        reason: String,
    },
    IncomingCall {
        call_id: CallId,
        account_id: AccountId,
        from_display: String,
        from_uri: String,
    },
    CallStateChanged {
        call_id: CallId,
        state: InviteState,
        status_code: Option<u16>,
        reason: String,
    },
    CallHoldChanged {
        call_id: CallId,
        on_hold: bool,
    },
    CallMediaReady {
        call_id: CallId,
        codec_name: String,
        remote_rtp: String,
        srtp_active: bool,
    },
    CallTransferRequested {
        call_id: CallId,
        refer_to: String,
    },
    IncomingMessage {
        from_uri: String,
        body: String,
    },
    PresenceUpdated(PidfPresence),
    DtmfSent {
        call_id: CallId,
        digit: char,
    },
}

pub struct UserAgent<T: SipTransport> {
    pub transport: T,
    pub local_ip: String,
    pub local_sip_port: u16,
    next_rtp_port: u16,
    next_account_id: AccountId,
    next_call_id: CallId,
    accounts: HashMap<AccountId, SipAccount>,
    calls: HashMap<CallId, CallRecord>,
    pub transactions: TransactionManager,
    pub conference: ConferenceBridge,
    events: Vec<UaEvent>,
}

impl<T: SipTransport> UserAgent<T> {
    pub fn new(transport: T, local_ip: impl Into<String>, local_sip_port: u16) -> Self {
        Self {
            transport,
            local_ip: local_ip.into(),
            local_sip_port,
            next_rtp_port: 40000,
            next_account_id: 1,
            next_call_id: 1,
            accounts: HashMap::new(),
            calls: HashMap::new(),
            transactions: TransactionManager::new(),
            conference: ConferenceBridge::new(8000, 20),
            events: Vec::new(),
        }
    }

    fn alloc_rtp_port(&mut self) -> u16 {
        let p = self.next_rtp_port;
        self.next_rtp_port = if self.next_rtp_port >= 49990 {
            40000
        } else {
            self.next_rtp_port + 2
        };
        p
    }

    pub fn contact_uri(&self, username: &str, transport: TransportKind) -> SipUri {
        SipUri::sip(Some(username), &self.local_ip, Some(self.local_sip_port))
            .with_param("transport", Some(transport.uri_param()))
    }

    pub fn add_account(&mut self, config: SipAccountConfig) -> AccountId {
        let id = self.next_account_id;
        self.next_account_id += 1;
        let contact = self.contact_uri(&config.username, config.transport);
        let reg = RegClient::new(
            config.aor(),
            config.registrar_uri(),
            contact,
            DigestCredentials {
                username: config.username.clone(),
                password: config.password.clone(),
                realm: Some(config.domain.clone()),
            },
            config.transport,
            config.expires_secs.max(60),
        );
        self.accounts.insert(id, SipAccount { id, config, reg });
        id
    }

    pub fn remove_account(&mut self, account_id: AccountId) -> bool {
        self.accounts.remove(&account_id).is_some()
    }

    pub fn account(&self, account_id: AccountId) -> Option<&SipAccount> {
        self.accounts.get(&account_id)
    }

    pub fn accounts(&self) -> Vec<&SipAccount> {
        let mut list: Vec<_> = self.accounts.values().collect();
        list.sort_by_key(|a| a.id);
        list
    }

    pub fn call(&self, call_id: CallId) -> Option<&CallRecord> {
        self.calls.get(&call_id)
    }

    pub fn call_mut(&mut self, call_id: CallId) -> Option<&mut CallRecord> {
        self.calls.get_mut(&call_id)
    }

    pub fn drain_events(&mut self) -> Vec<UaEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn register_account(&mut self, account_id: AccountId, now_ms: u64) -> TelephonyResult<()> {
        let (dest, transport, req) = {
            let acc = self
                .accounts
                .get_mut(&account_id)
                .ok_or_else(|| TelephonyError::NotFound(format!("account {account_id}")))?;
            let req = acc
                .reg
                .build_register(&self.local_ip, self.local_sip_port, None, None);
            (acc.config.server_socket_addr(), acc.config.transport, req)
        };
        self.transport.send(&dest, &req)?;
        self.transactions.start_client(req, dest, transport, now_ms);
        self.events.push(UaEvent::AccountRegistrationChanged {
            account_id,
            state: RegState::Registering,
            status_code: None,
            reason: "Registering".into(),
        });
        Ok(())
    }

    pub fn unregister_account(&mut self, account_id: AccountId, now_ms: u64) -> TelephonyResult<()> {
        let (dest, transport, req) = {
            let acc = self
                .accounts
                .get_mut(&account_id)
                .ok_or_else(|| TelephonyError::NotFound(format!("account {account_id}")))?;
            let req = acc
                .reg
                .build_register(&self.local_ip, self.local_sip_port, Some(0), None);
            (acc.config.server_socket_addr(), acc.config.transport, req)
        };
        self.transport.send(&dest, &req)?;
        self.transactions.start_client(req, dest, transport, now_ms);
        self.events.push(UaEvent::AccountRegistrationChanged {
            account_id,
            state: RegState::Unregistered,
            status_code: None,
            reason: "Unregistered".into(),
        });
        Ok(())
    }

    pub fn make_call(
        &mut self,
        account_id: AccountId,
        target: &str,
        now_ms: u64,
    ) -> TelephonyResult<CallId> {
        let (local_na, remote_uri, dest, transport, contact, enable_srtp) = {
            let acc = self
                .accounts
                .get(&account_id)
                .ok_or_else(|| TelephonyError::NotFound(format!("account {account_id}")))?;
            let remote_uri = if target.contains(':') {
                SipUri::parse(target)?
            } else if target.contains('@') {
                SipUri::parse(&format!("sip:{target}"))?
            } else {
                SipUri::sip(Some(target.trim()), &acc.config.domain, None)
            };
            let local_na = NameAddr::new(
                if acc.config.display_name.is_empty() {
                    None
                } else {
                    Some(acc.config.display_name.as_str())
                },
                acc.config.aor(),
            );
            let contact = self.contact_uri(&acc.config.username, acc.config.transport);
            (
                local_na,
                remote_uri,
                acc.config.server_socket_addr(),
                acc.config.transport,
                contact,
                acc.config.enable_srtp,
            )
        };

        let rtp_port = self.alloc_rtp_port();
        let remote_display = remote_uri
            .user
            .clone()
            .unwrap_or_else(|| remote_uri.host.clone());
        let remote_uri_str = remote_uri.to_string();
        let mut session = InviteSession::new_outgoing(
            local_na,
            NameAddr::new(None, remote_uri),
            &self.local_ip,
            rtp_port,
            enable_srtp,
        );
        let invite = session.build_invite(&self.local_ip, self.local_sip_port, transport, &contact, None);
        self.transport.send(&dest, &invite)?;
        self.transactions.start_client(invite, dest, transport, now_ms);

        let call_id = self.next_call_id;
        self.next_call_id += 1;
        self.calls.insert(
            call_id,
            CallRecord {
                id: call_id,
                account_id,
                direction: CallDirection::Outgoing,
                remote_display,
                remote_uri: remote_uri_str,
                session,
                media: CallMedia::new(AudioCodec::Pcmu, 0, 101),
                started_at_ms: now_ms,
                connected_at_ms: None,
                dtmf_history: String::new(),
            },
        );
        self.events.push(UaEvent::CallStateChanged {
            call_id,
            state: InviteState::Calling,
            status_code: None,
            reason: "Calling".into(),
        });
        Ok(call_id)
    }

    pub fn answer_call(&mut self, call_id: CallId, now_ms: u64) -> TelephonyResult<()> {
        let rtp_port = self.alloc_rtp_port();
        let account_id = self
            .calls
            .get(&call_id)
            .ok_or_else(|| TelephonyError::NotFound(format!("call {call_id}")))?
            .account_id;
        let (dest, contact) = {
            let acc = self
                .accounts
                .get(&account_id)
                .ok_or_else(|| TelephonyError::NotFound(format!("account {account_id}")))?;
            (
                acc.config.server_socket_addr(),
                self.contact_uri(&acc.config.username, acc.config.transport),
            )
        };

        let call = self
            .calls
            .get_mut(&call_id)
            .ok_or_else(|| TelephonyError::NotFound(format!("call {call_id}")))?;
        let resp = call
            .session
            .build_answer_200(&self.local_ip, rtp_port, &contact)
            .ok_or_else(|| TelephonyError::InvalidState("no incoming INVITE to answer".into()))?;
        call.connected_at_ms = Some(now_ms);
        if let Some(neg) = &call.session.negotiated {
            let codec = AudioCodec::from_name(&neg.codec.encoding_name).unwrap_or(AudioCodec::Pcmu);
            let mut media = CallMedia::new(
                codec,
                neg.codec.payload_type,
                neg.dtmf_payload_type.unwrap_or(101),
            );
            if let Some(lc) = &neg.local_crypto {
                media.tx_srtp = Some(SrtpContext::from_sdes(lc));
            }
            if let Some(rc) = &neg.remote_crypto {
                media.rx_srtp = Some(SrtpContext::from_sdes(rc));
            }
            let srtp_active = media.is_encrypted();
            call.media = media;
            self.events.push(UaEvent::CallMediaReady {
                call_id,
                codec_name: neg.codec.encoding_name.clone(),
                remote_rtp: format!("{}:{}", neg.remote_addr, neg.remote_port),
                srtp_active,
            });
        }
        self.transactions.on_server_response(&resp, now_ms);
        self.transport.send(&dest, &resp)?;
        self.events.push(UaEvent::CallStateChanged {
            call_id,
            state: InviteState::Confirmed,
            status_code: Some(200),
            reason: "OK".into(),
        });
        Ok(())
    }

    pub fn hangup_call(&mut self, call_id: CallId, now_ms: u64) -> TelephonyResult<()> {
        let account_id = self
            .calls
            .get(&call_id)
            .ok_or_else(|| TelephonyError::NotFound(format!("call {call_id}")))?
            .account_id;
        let (dest, transport, contact) = {
            let acc = self
                .accounts
                .get(&account_id)
                .ok_or_else(|| TelephonyError::NotFound(format!("account {account_id}")))?;
            (
                acc.config.server_socket_addr(),
                acc.config.transport,
                self.contact_uri(&acc.config.username, acc.config.transport),
            )
        };

        let call = self
            .calls
            .get_mut(&call_id)
            .ok_or_else(|| TelephonyError::NotFound(format!("call {call_id}")))?;

        let msg = match call.session.state {
            InviteState::Incoming => {
                call.session.state = InviteState::Disconnected;
                if let Some(inv) = &call.session.incoming_invite {
                    let mut resp = SipMessage::response_from_request(inv, 603, "Decline");
                    resp.set_header("To", call.session.dialog.local_uri.to_string());
                    self.transactions.on_server_response(&resp, now_ms);
                    resp
                } else {
                    return Ok(());
                }
            }
            InviteState::Calling | InviteState::Early => {
                call.session.state = InviteState::Disconnected;
                call.session.dialog.build_in_dialog_request(
                    Method::Cancel,
                    &self.local_ip,
                    self.local_sip_port,
                    transport,
                    &contact,
                )
            }
            InviteState::Confirmed | InviteState::Connecting => {
                call.session
                    .build_bye(&self.local_ip, self.local_sip_port, transport, &contact)
            }
            _ => return Ok(()),
        };

        self.transport.send(&dest, &msg)?;
        if msg.is_request() {
            self.transactions.start_client(msg, dest, transport, now_ms);
        }
        self.events.push(UaEvent::CallStateChanged {
            call_id,
            state: InviteState::Disconnected,
            status_code: None,
            reason: "Call ended".into(),
        });
        Ok(())
    }

    pub fn set_call_hold(&mut self, call_id: CallId, hold: bool, now_ms: u64) -> TelephonyResult<()> {
        let account_id = self
            .calls
            .get(&call_id)
            .ok_or_else(|| TelephonyError::NotFound(format!("call {call_id}")))?
            .account_id;
        let (dest, transport, contact) = {
            let acc = self
                .accounts
                .get(&account_id)
                .ok_or_else(|| TelephonyError::NotFound(format!("account {account_id}")))?;
            (
                acc.config.server_socket_addr(),
                acc.config.transport,
                self.contact_uri(&acc.config.username, acc.config.transport),
            )
        };
        let call = self
            .calls
            .get_mut(&call_id)
            .ok_or_else(|| TelephonyError::NotFound(format!("call {call_id}")))?;
        let reinvite = call
            .session
            .build_hold_reinvite(hold, &self.local_ip, self.local_sip_port, transport, &contact);
        self.transport.send(&dest, &reinvite)?;
        self.transactions.start_client(reinvite, dest, transport, now_ms);
        self.events.push(UaEvent::CallHoldChanged {
            call_id,
            on_hold: hold,
        });
        Ok(())
    }

    /// Blind-transfer an active call via RFC 3515 `REFER`.
    pub fn transfer_call(&mut self, call_id: CallId, target_uri: &str, now_ms: u64) -> TelephonyResult<()> {
        let account_id = self
            .calls
            .get(&call_id)
            .ok_or_else(|| TelephonyError::NotFound(format!("call {call_id}")))?
            .account_id;
        let (dest, transport, contact, domain) = {
            let acc = self
                .accounts
                .get(&account_id)
                .ok_or_else(|| TelephonyError::NotFound(format!("account {account_id}")))?;
            (
                acc.config.server_socket_addr(),
                acc.config.transport,
                self.contact_uri(&acc.config.username, acc.config.transport),
                acc.config.domain.clone(),
            )
        };
        let refer_to = if target_uri.contains(':') {
            SipUri::parse(target_uri)?
        } else {
            SipUri::sip(Some(target_uri), &domain, None)
        };
        let call = self
            .calls
            .get_mut(&call_id)
            .ok_or_else(|| TelephonyError::NotFound(format!("call {call_id}")))?;
        let refer = call
            .session
            .build_refer(&refer_to, &self.local_ip, self.local_sip_port, transport, &contact);
        self.transport.send(&dest, &refer)?;
        self.transactions.start_client(refer, dest, transport, now_ms);
        Ok(())
    }

    /// Send an RFC 3428 SIP instant message (`MESSAGE`).
    pub fn send_instant_message(
        &mut self,
        account_id: AccountId,
        target: &str,
        body: &str,
        now_ms: u64,
    ) -> TelephonyResult<()> {
        let (from_na, to_uri, dest, transport) = {
            let acc = self
                .accounts
                .get(&account_id)
                .ok_or_else(|| TelephonyError::NotFound(format!("account {account_id}")))?;
            let to = if target.contains(':') {
                SipUri::parse(target)?
            } else {
                SipUri::sip(Some(target), &acc.config.domain, None)
            };
            (
                NameAddr::new(Some(&acc.config.display_name), acc.config.aor()),
                to,
                acc.config.server_socket_addr(),
                acc.config.transport,
            )
        };
        let msg = build_sip_message(&from_na, &to_uri, body, &self.local_ip, self.local_sip_port, transport);
        self.transport.send(&dest, &msg)?;
        self.transactions.start_client(msg, dest, transport, now_ms);
        Ok(())
    }

    /// Subscribe to a peer's presence via RFC 3856 `SUBSCRIBE`.
    pub fn subscribe_presence(
        &mut self,
        account_id: AccountId,
        target: &str,
        now_ms: u64,
    ) -> TelephonyResult<()> {
        let (from_na, to_uri, contact, dest, transport) = {
            let acc = self
                .accounts
                .get(&account_id)
                .ok_or_else(|| TelephonyError::NotFound(format!("account {account_id}")))?;
            let to = if target.contains(':') {
                SipUri::parse(target)?
            } else {
                SipUri::sip(Some(target), &acc.config.domain, None)
            };
            (
                NameAddr::new(Some(&acc.config.display_name), acc.config.aor()),
                to,
                self.contact_uri(&acc.config.username, acc.config.transport),
                acc.config.server_socket_addr(),
                acc.config.transport,
            )
        };
        let sub = build_presence_subscribe(
            &from_na,
            &to_uri,
            &contact,
            3600,
            &self.local_ip,
            self.local_sip_port,
            transport,
        );
        self.transport.send(&dest, &sub)?;
        self.transactions.start_client(sub, dest, transport, now_ms);
        Ok(())
    }

    pub fn send_dtmf(&mut self, call_id: CallId, digit: char) -> TelephonyResult<Vec<RtpPacket>> {
        let call = self
            .calls
            .get_mut(&call_id)
            .ok_or_else(|| TelephonyError::NotFound(format!("call {call_id}")))?;
        let pkts = call.media.rtp.build_dtmf_packets(call.media.dtmf_pt, digit);
        call.dtmf_history.push(digit);
        self.events.push(UaEvent::DtmfSent { call_id, digit });
        Ok(pkts)
    }

    pub fn poll(&mut self, now_ms: u64) {
        let packets = self.transport.poll_recv();
        for pkt in packets {
            self.handle_packet(pkt, now_ms);
        }

        let tx_events = self.transactions.poll_timers(now_ms);
        for ev in tx_events {
            if let crate::transaction::TransactionEvent::Retransmit { dest, message } = ev {
                let _ = self.transport.send(&dest, &message);
            }
        }

        let due_accounts: Vec<AccountId> = self
            .accounts
            .values()
            .filter(|a| a.reg.refresh_at_ms.is_some_and(|t| now_ms >= t))
            .map(|a| a.id)
            .collect();
        for acc_id in due_accounts {
            let _ = self.register_account(acc_id, now_ms);
        }
    }

    fn handle_packet(&mut self, pkt: TransportPacket, now_ms: u64) {
        let msg = pkt.message;
        if msg.is_response() {
            self.transactions.on_response(&msg, now_ms);
            self.handle_response(msg, now_ms);
        } else {
            self.handle_request(msg, pkt.remote, pkt.transport, now_ms);
        }
    }

    fn handle_response(&mut self, resp: SipMessage, now_ms: u64) {
        let Some(cseq) = resp.cseq() else { return };
        let Some(call_id_hdr) = resp.call_id().map(ToOwned::to_owned) else {
            return;
        };
        let code = resp.status_code().unwrap_or(0);
        let reason = resp
            .reason_phrase()
            .unwrap_or(default_reason_phrase(code))
            .to_owned();

        if cseq.method == Method::Register {
            let matching_acc = self
                .accounts
                .values()
                .find(|a| a.reg.call_id == call_id_hdr)
                .map(|a| a.id);
            if let Some(acc_id) = matching_acc {
                let mut auth_retry: Option<(String, TransportKind, SipMessage)> = None;
                let state_after;
                {
                    let acc = self.accounts.get_mut(&acc_id).unwrap();
                    if let Some(challenge) = acc.reg.on_response(&resp, now_ms) {
                        let retry_req = acc.reg.build_register(
                            &self.local_ip,
                            self.local_sip_port,
                            None,
                            Some(&challenge),
                        );
                        auth_retry = Some((
                            acc.config.server_socket_addr(),
                            acc.config.transport,
                            retry_req,
                        ));
                    }
                    state_after = acc.reg.state;
                }
                if let Some((dest, transport, req)) = auth_retry {
                    let _ = self.transport.send(&dest, &req);
                    self.transactions.start_client(req, dest, transport, now_ms);
                } else {
                    self.events.push(UaEvent::AccountRegistrationChanged {
                        account_id: acc_id,
                        state: state_after,
                        status_code: Some(code),
                        reason,
                    });
                }
            }
            return;
        }

        if cseq.method == Method::Invite {
            let matching_call = self
                .calls
                .values()
                .find(|c| c.session.dialog.call_id == call_id_hdr)
                .map(|c| c.id);
            if let Some(call_id) = matching_call {
                let account_id = self.calls[&call_id].account_id;
                let (dest, transport, contact, creds) = {
                    let acc = &self.accounts[&account_id];
                    (
                        acc.config.server_socket_addr(),
                        acc.config.transport,
                        self.contact_uri(&acc.config.username, acc.config.transport),
                        acc.reg.credentials.clone(),
                    )
                };

                // Handle 401 / 407 Digest Auth challenge on INVITE automatically!
                if (code == 401 || code == 407) && self.calls[&call_id].session.auth_attempts < 2 {
                    let challenge = if code == 401 {
                        resp.header("WWW-Authenticate")
                            .and_then(|h| DigestChallenge::parse(h, false).ok())
                    } else {
                        resp.header("Proxy-Authenticate")
                            .and_then(|h| DigestChallenge::parse(h, true).ok())
                    };
                    if let Some(ch) = challenge {
                        let call = self.calls.get_mut(&call_id).unwrap();
                        if let Some(to) = resp.to()
                            && let Some(tag) = to.tag()
                        {
                            call.session.dialog.remote_tag = Some(tag.to_owned());
                        }
                        let ack = call.session.dialog.build_ack(
                            cseq.seq,
                            &self.local_ip,
                            self.local_sip_port,
                            transport,
                        );
                        call.session.dialog.remote_tag = None;
                        let auth_invite = call.session.build_invite(
                            &self.local_ip,
                            self.local_sip_port,
                            transport,
                            &contact,
                            Some((&ch, &creds)),
                        );
                        let _ = self.transport.send(&dest, &ack);
                        let _ = self.transport.send(&dest, &auth_invite);
                        self.transactions.start_client(auth_invite, dest, transport, now_ms);
                        return;
                    }
                }

                let mut to_send: Vec<SipMessage> = Vec::new();
                let new_state;
                let mut media_ready: Option<(String, String, bool)> = None;

                {
                    let call = self.calls.get_mut(&call_id).unwrap();
                    if let Some(to) = resp.to()
                        && let Some(tag) = to.tag()
                    {
                        call.session.dialog.remote_tag = Some(tag.to_owned());
                    }
                    if let Some(contact_hdr) = resp.contact() {
                        call.session.dialog.remote_target = contact_hdr.uri;
                    }
                    call.session.dialog.update_route_set_from_response(&resp);

                    match code {
                        100 => new_state = call.session.state,
                        180 | 183 => {
                            call.session.dialog.state = DialogState::Early;
                            call.session.state = InviteState::Early;
                            // RFC 3262 100rel: send PRACK if RSeq header is present
                            if let Some(rseq) = resp.header("RSeq").and_then(|s| s.parse::<u32>().ok()) {
                                let prack = call.session.dialog.build_prack(
                                    rseq,
                                    cseq.seq,
                                    &self.local_ip,
                                    self.local_sip_port,
                                    transport,
                                    &contact,
                                );
                                to_send.push(prack);
                            }
                            new_state = InviteState::Early;
                        }
                        200..=299 => {
                            call.session.dialog.state = DialogState::Confirmed;
                            call.session.state = InviteState::Confirmed;
                            if call.connected_at_ms.is_none() {
                                call.connected_at_ms = Some(now_ms);
                            }
                            if !resp.body.is_empty()
                                && let Ok(remote_sdp) = SdpSession::parse(resp.body_str())
                            {
                                let local_codecs = [
                                    RtpMap::pcmu(),
                                    RtpMap::pcma(),
                                    RtpMap::l16_16k(),
                                    RtpMap::l16_8k(),
                                ];
                                let local_port = call
                                    .session
                                    .local_sdp
                                    .as_ref()
                                    .and_then(|s| s.media.first())
                                    .map(|m| m.port)
                                    .unwrap_or(40000);
                                let local_crypto = call
                                    .session
                                    .local_sdp
                                    .as_ref()
                                    .and_then(|s| s.media.first())
                                    .and_then(|m| m.cryptos.first())
                                    .cloned();
                                if let Ok((_, mut neg)) = SdpSession::negotiate_answer(
                                    &remote_sdp,
                                    &self.local_ip,
                                    local_port,
                                    &local_codecs,
                                ) {
                                    neg.local_crypto = local_crypto;
                                    let codec = AudioCodec::from_name(&neg.codec.encoding_name)
                                        .unwrap_or(AudioCodec::Pcmu);
                                    let mut media = CallMedia::new(
                                        codec,
                                        neg.codec.payload_type,
                                        neg.dtmf_payload_type.unwrap_or(101),
                                    );
                                    if let Some(lc) = &neg.local_crypto {
                                        media.tx_srtp = Some(SrtpContext::from_sdes(lc));
                                    }
                                    if let Some(rc) = &neg.remote_crypto {
                                        media.rx_srtp = Some(SrtpContext::from_sdes(rc));
                                    }
                                    let srtp_active = media.is_encrypted();
                                    call.media = media;
                                    media_ready = Some((
                                        neg.codec.encoding_name.clone(),
                                        format!("{}:{}", neg.remote_addr, neg.remote_port),
                                        srtp_active,
                                    ));
                                    call.session.negotiated = Some(neg);
                                }
                                call.session.remote_sdp = Some(remote_sdp);
                            }
                            to_send.push(call.session.dialog.build_ack(
                                cseq.seq,
                                &self.local_ip,
                                self.local_sip_port,
                                transport,
                            ));
                            new_state = InviteState::Confirmed;
                        }
                        300..=699 => {
                            call.session.dialog.state = DialogState::Terminated;
                            call.session.state = InviteState::Disconnected;
                            to_send.push(call.session.dialog.build_ack(
                                cseq.seq,
                                &self.local_ip,
                                self.local_sip_port,
                                transport,
                            ));
                            new_state = InviteState::Disconnected;
                        }
                        _ => new_state = call.session.state,
                    }
                }

                for msg in to_send {
                    let _ = self.transport.send(&dest, &msg);
                }
                if let Some((codec_name, remote_rtp, srtp_active)) = media_ready {
                    self.events.push(UaEvent::CallMediaReady {
                        call_id,
                        codec_name,
                        remote_rtp,
                        srtp_active,
                    });
                }
                self.events.push(UaEvent::CallStateChanged {
                    call_id,
                    state: new_state,
                    status_code: Some(code),
                    reason,
                });
            }
        }
    }

    fn handle_request(
        &mut self,
        req: SipMessage,
        remote: String,
        transport: TransportKind,
        now_ms: u64,
    ) {
        let Some(method) = req.method().cloned() else {
            return;
        };
        match method {
            Method::Ack => {
                self.transactions.on_ack(&req, now_ms);
            }
            Method::Options => {
                let mut resp = SipMessage::response_from_request(&req, 200, "OK");
                resp.add_header(
                    "Allow",
                    "INVITE, ACK, CANCEL, OPTIONS, BYE, REFER, NOTIFY, SUBSCRIBE, MESSAGE, PRACK, INFO",
                );
                let _ = self.transport.send(&remote, &resp);
            }
            Method::Message => {
                let resp = SipMessage::response_from_request(&req, 200, "OK");
                let _ = self.transport.send(&remote, &resp);
                let from_uri = req.from().map(|f| f.uri.to_string()).unwrap_or_default();
                self.events.push(UaEvent::IncomingMessage {
                    from_uri,
                    body: req.body_str().to_owned(),
                });
            }
            Method::Notify => {
                let resp = SipMessage::response_from_request(&req, 200, "OK");
                let _ = self.transport.send(&remote, &resp);
                if let Some(pidf) = PidfPresence::parse_xml(req.body_str()) {
                    self.events.push(UaEvent::PresenceUpdated(pidf));
                }
            }
            Method::Refer => {
                let resp = SipMessage::response_from_request(&req, 202, "Accepted");
                let _ = self.transport.send(&remote, &resp);
                if let Some(cid) = req.call_id()
                    && let Some(refer_to) = req.header("Refer-To")
                    && let Some(call) = self.calls.values().find(|c| c.session.dialog.call_id == cid)
                {
                    self.events.push(UaEvent::CallTransferRequested {
                        call_id: call.id,
                        refer_to: refer_to.trim_matches(['<', '>']).to_owned(),
                    });
                }
            }
            Method::Invite => {
                // Check if this is an in-dialog re-INVITE (Hold / Resume / codec renegotiation)
                if let Some(cid) = req.call_id()
                    && let Some(call_id) = self
                        .calls
                        .values()
                        .find(|c| c.session.dialog.call_id == cid && c.session.state == InviteState::Confirmed)
                        .map(|c| c.id)
                {
                    let acc_id = self.calls[&call_id].account_id;
                    let contact = {
                        let acc = &self.accounts[&acc_id];
                        self.contact_uri(&acc.config.username, acc.config.transport)
                    };
                    let call = self.calls.get_mut(&call_id).unwrap();
                    let local_port = call
                        .session
                        .local_sdp
                        .as_ref()
                        .and_then(|s| s.media.first())
                        .map(|m| m.port)
                        .unwrap_or(40000);
                    let resp = call.session.answer_reinvite(&req, &self.local_ip, local_port, &contact);
                    let on_hold = call.session.on_hold;
                    let _ = self.transport.send(&remote, &resp);
                    self.events.push(UaEvent::CallHoldChanged { call_id, on_hold });
                    return;
                }

                let account_id = self.accounts.keys().copied().min().unwrap_or(0);
                if account_id == 0 {
                    let resp = SipMessage::response_from_request(&req, 480, "Temporarily Unavailable");
                    let _ = self.transport.send(&remote, &resp);
                    return;
                }
                self.transactions
                    .start_server(req.clone(), remote.clone(), transport, now_ms);
                let trying = SipMessage::response_from_request(&req, 100, "Trying");
                let _ = self.transport.send(&remote, &trying);

                if let Some(session) = InviteSession::from_incoming(req.clone()) {
                    let mut ringing = SipMessage::response_from_request(&req, 180, "Ringing");
                    ringing.set_header("To", session.dialog.local_uri.to_string());
                    let _ = self.transport.send(&remote, &ringing);

                    let from_na = req.from();
                    let from_display = from_na
                        .as_ref()
                        .and_then(|f| f.display_name.clone().or_else(|| f.uri.user.clone()))
                        .unwrap_or_else(|| "Unknown".into());
                    let from_uri = from_na.as_ref().map(|f| f.uri.to_string()).unwrap_or_default();

                    let call_id = self.next_call_id;
                    self.next_call_id += 1;
                    self.calls.insert(
                        call_id,
                        CallRecord {
                            id: call_id,
                            account_id,
                            direction: CallDirection::Incoming,
                            remote_display: from_display.clone(),
                            remote_uri: from_uri.clone(),
                            session,
                            media: CallMedia::new(AudioCodec::Pcmu, 0, 101),
                            started_at_ms: now_ms,
                            connected_at_ms: None,
                            dtmf_history: String::new(),
                        },
                    );
                    self.events.push(UaEvent::IncomingCall {
                        call_id,
                        account_id,
                        from_display,
                        from_uri,
                    });
                }
            }
            Method::Bye => {
                let resp = SipMessage::response_from_request(&req, 200, "OK");
                let _ = self.transport.send(&remote, &resp);
                if let Some(cid) = req.call_id()
                    && let Some(call) = self.calls.values_mut().find(|c| c.session.dialog.call_id == cid)
                {
                    call.session.dialog.state = DialogState::Terminated;
                    call.session.state = InviteState::Disconnected;
                    let call_id = call.id;
                    self.events.push(UaEvent::CallStateChanged {
                        call_id,
                        state: InviteState::Disconnected,
                        status_code: Some(200),
                        reason: "Remote hangup".into(),
                    });
                }
            }
            Method::Cancel => {
                let resp = SipMessage::response_from_request(&req, 200, "OK");
                let _ = self.transport.send(&remote, &resp);
                if let Some(cid) = req.call_id()
                    && let Some(call) = self.calls.values_mut().find(|c| c.session.dialog.call_id == cid)
                {
                    call.session.state = InviteState::Disconnected;
                    let call_id = call.id;
                    self.events.push(UaEvent::CallStateChanged {
                        call_id,
                        state: InviteState::Disconnected,
                        status_code: Some(487),
                        reason: "Request Terminated".into(),
                    });
                }
            }
            _ => {}
        }
    }
}
