//! Debug-only WASM loopback backend using the real `spectre-telephony` UserAgent + LoopbackTransport.
//!
//! Never compiled into native Linux / ARM64 phone builds (`#[cfg(target_arch = "wasm32")]`).

use crate::model::{CallKind, PhoneAction, WorkerEvent, default_sip_account_config};
use spectre_telephony::msg::{Method, SipMessage};
use spectre_telephony::sdp::{MediaDirection, SdpSession};
use spectre_telephony::{
    AudioCodec, CallId, InviteState, LoopbackTransport, MediaQualityStats, RegState, SdesCrypto,
    TransportKind, UaEvent, UserAgent,
};

pub struct WasmDemoBackend {
    ua: UserAgent<LoopbackTransport>,
    next_cell_call_id: CallId,
    pending_events: Vec<(f64, WorkerEvent)>,
}

impl Default for WasmDemoBackend {
    fn default() -> Self {
        let mut ua = UserAgent::new(LoopbackTransport::new("10.0.0.42:5060"), "10.0.0.42", 5060);
        let mut cfg = default_sip_account_config();
        cfg.transport = TransportKind::Loopback;
        let acc_id = ua.add_account(cfg.clone());
        let _ = ua.register_account(acc_id, 0);
        // Immediately satisfy REGISTER via loopback 200 OK
        for pkt in ua.transport.drain_outbound() {
            let mut ok = SipMessage::response_from_request(&pkt.message, 200, "OK");
            ok.add_header("Expires", "3600");
            ua.transport.inject_inbound("127.0.0.1:5060", ok);
        }
        ua.poll(10);
        let _ = ua.drain_events();

        Self {
            ua,
            next_cell_call_id: 900,
            pending_events: vec![
                (
                    0.0,
                    WorkerEvent::CellularStatus {
                        available: true,
                        carrier: "Spectre 5G (Sim)".into(),
                        signal_bars: 4,
                    },
                ),
                (
                    0.0,
                    WorkerEvent::SipAccountAdded {
                        account_id: acc_id,
                        config: cfg,
                        reg_state: RegState::Registered,
                    },
                ),
            ],
        }
    }
}

impl WasmDemoBackend {
    pub fn handle_action(&mut self, action: PhoneAction, now: f64) {
        let now_ms = (now * 1000.0) as u64;
        match action {
            PhoneAction::PlaceCall { kind, target } => match kind {
                CallKind::Sip(acc_id) => {
                    if let Ok(call_id) = self.ua.make_call(acc_id, &target, now_ms) {
                        let out = self.ua.transport.drain_outbound();
                        self.pending_events.push((
                            now,
                            WorkerEvent::OutgoingCallStarted {
                                call_id,
                                kind,
                                target: target.clone(),
                                display: target.clone(),
                                transport_label: "SIP · UDP".into(),
                            },
                        ));
                        // Simulate realistic 180 Ringing + 200 OK SDP answer through the real SIP stack
                        if let Some(inv) = out.into_iter().find(|p| p.message.method() == Some(&Method::Invite)) {
                            let mut ringing = SipMessage::response_from_request(&inv.message, 180, "Ringing");
                            ringing.set_header("To", "<sip:peer@sip.spectre.foo>;tag=simpeer");
                            self.ua.transport.inject_inbound("127.0.0.1:5060", ringing);

                            let mut ok = SipMessage::response_from_request(&inv.message, 200, "OK");
                            ok.set_header("To", "<sip:peer@sip.spectre.foo>;tag=simpeer");
                            ok.add_header("Contact", "<sip:peer@10.0.0.99:5060>");
                            let sdp = SdpSession::default_audio_offer(
                                "10.0.0.99",
                                41200,
                                55512,
                                1,
                                MediaDirection::SendRecv,
                                &[],
                                Some(SdesCrypto::generate(1)),
                            );
                            ok.set_body("application/sdp", sdp.to_string().into_bytes());
                            self.ua.transport.inject_inbound("127.0.0.1:5060", ok);
                            self.ua.poll(now_ms + 50);
                            let _ = self.ua.transport.drain_outbound();
                            self.forward_ua_events(now + 0.12);
                        }
                    }
                }
                CallKind::Cellular => {
                    let call_id = self.next_cell_call_id;
                    self.next_cell_call_id += 1;
                    self.pending_events.push((
                        now,
                        WorkerEvent::OutgoingCallStarted {
                            call_id,
                            kind,
                            target: target.clone(),
                            display: target,
                            transport_label: "Cellular · VoLTE".into(),
                        },
                    ));
                    self.pending_events.push((
                        now + 0.15,
                        WorkerEvent::CallStateChanged {
                            call_id,
                            state: InviteState::Confirmed,
                            reason: "Connected".into(),
                        },
                    ));
                }
            },
            PhoneAction::HangupCall { call_id, kind } => {
                if kind.is_sip() {
                    let _ = self.ua.hangup_call(call_id, now_ms);
                    let _ = self.ua.transport.drain_outbound();
                    let _ = self.ua.drain_events();
                }
                self.pending_events.push((
                    now,
                    WorkerEvent::CallStateChanged {
                        call_id,
                        state: InviteState::Disconnected,
                        reason: "Call ended".into(),
                    },
                ));
            }
            PhoneAction::AnswerCall { call_id, kind } => {
                if kind.is_sip() {
                    let _ = self.ua.answer_call(call_id, now_ms);
                    let _ = self.ua.transport.drain_outbound();
                    let _ = self.ua.drain_events();
                }
                self.pending_events.push((
                    now,
                    WorkerEvent::CallStateChanged {
                        call_id,
                        state: InviteState::Confirmed,
                        reason: "Connected".into(),
                    },
                ));
            }
            PhoneAction::SetHold {
                call_id,
                kind,
                on_hold,
            } => {
                if kind.is_sip() {
                    let _ = self.ua.set_call_hold(call_id, on_hold, now_ms);
                    let _ = self.ua.transport.drain_outbound();
                    let _ = self.ua.drain_events();
                }
            }
            PhoneAction::SendDtmf {
                call_id,
                kind,
                digit,
            } => {
                if kind.is_sip() {
                    let _ = self.ua.send_dtmf(call_id, digit);
                    let _ = self.ua.drain_events();
                }
            }
            PhoneAction::RegisterSipAccount { account_id } => {
                let _ = self.ua.register_account(account_id, now_ms);
                for pkt in self.ua.transport.drain_outbound() {
                    let mut ok = SipMessage::response_from_request(&pkt.message, 200, "OK");
                    ok.add_header("Expires", "3600");
                    self.ua.transport.inject_inbound("127.0.0.1:5060", ok);
                }
                self.ua.poll(now_ms + 20);
                self.forward_ua_events(now);
            }
            PhoneAction::UnregisterSipAccount { account_id } => {
                let _ = self.ua.unregister_account(account_id, now_ms);
                let _ = self.ua.transport.drain_outbound();
                self.forward_ua_events(now);
            }
            PhoneAction::AddSipAccount { mut config } => {
                config.transport = TransportKind::Loopback;
                let acc_id = self.ua.add_account(config.clone());
                self.pending_events.push((
                    now,
                    WorkerEvent::SipAccountAdded {
                        account_id: acc_id,
                        config,
                        reg_state: RegState::Unregistered,
                    },
                ));
            }
            PhoneAction::RemoveSipAccount { account_id } => {
                self.ua.remove_account(account_id);
            }
            _ => {}
        }
    }

    fn forward_ua_events(&mut self, at: f64) {
        for ev in self.ua.drain_events() {
            match ev {
                UaEvent::AccountRegistrationChanged {
                    account_id,
                    state,
                    reason,
                    ..
                } => {
                    self.pending_events.push((
                        at,
                        WorkerEvent::SipRegistrationChanged {
                            account_id,
                            state,
                            status: reason,
                            nat_mapped: Some("198.51.100.42:5060".into()),
                        },
                    ));
                }
                UaEvent::CallStateChanged {
                    call_id,
                    state,
                    reason,
                    ..
                } => {
                    self.pending_events.push((
                        at,
                        WorkerEvent::CallStateChanged {
                            call_id,
                            state,
                            reason,
                        },
                    ));
                }
                UaEvent::CallMediaReady {
                    call_id,
                    codec_name,
                    srtp_active,
                    ..
                } => {
                    let mut quality = MediaQualityStats {
                        packets_received: 42,
                        packets_lost: 0,
                        packets_discarded: 0,
                        jitter_ms: 4.2,
                        rtt_ms: 24.0,
                        mos: 4.4,
                    };
                    quality.recompute_mos();
                    let _ = AudioCodec::from_name(&codec_name);
                    let label = if srtp_active {
                        format!("{codec_name} · SRTP")
                    } else {
                        codec_name
                    };
                    self.pending_events.push((
                        at,
                        WorkerEvent::CallMediaUpdated {
                            call_id,
                            codec_name: label,
                            quality,
                        },
                    ));
                }
                _ => {}
            }
        }
    }

    pub fn poll_events(&mut self, now: f64) -> Vec<WorkerEvent> {
        let mut ready = Vec::new();
        let mut i = 0;
        while i < self.pending_events.len() {
            if self.pending_events[i].0 <= now {
                ready.push(self.pending_events.remove(i).1);
            } else {
                i += 1;
            }
        }
        ready
    }

    pub fn has_pending(&self) -> bool {
        !self.pending_events.is_empty()
    }
}
