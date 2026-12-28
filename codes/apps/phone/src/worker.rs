//! Native background telephony worker thread (`#[cfg(not(target_arch = "wasm32"))]`).
//!
//! Owns the real `spectre_telephony::UserAgent<UdpSipTransport>` socket loop, ModemManager (`mmcli`)
//! cellular call bridge, STUN NAT reflexive discovery, and Wisp dark-theme polling so the UI
//! thread never blocks on network or D-Bus I/O.

use crate::model::{CallKind, PhoneAction, WorkerEvent, default_sip_account_config};
use spectre_telephony::cellular::{dial_cellular, hangup_cellular_all, probe_modem};
use spectre_telephony::stun::probe_stun_server;
use spectre_telephony::transport::UdpSipTransport;
use spectre_telephony::{
    InviteState, MediaQualityStats, RegState, SipAccountConfig, SipTransport, UaEvent, UserAgent,
};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

pub struct PhoneWorker {
    tx: Sender<PhoneAction>,
    rx: Receiver<WorkerEvent>,
}

impl PhoneWorker {
    pub fn spawn() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<PhoneAction>();
        let (ev_tx, ev_rx) = mpsc::channel::<WorkerEvent>();

        thread::Builder::new()
            .name("spectre-phone-worker".into())
            .spawn(move || run_worker(cmd_rx, ev_tx))
            .expect("spawn spectre-phone-worker");

        Self {
            tx: cmd_tx,
            rx: ev_rx,
        }
    }

    pub fn send(&self, action: PhoneAction) {
        if !matches!(action, PhoneAction::None) {
            let _ = self.tx.send(action);
        }
    }

    pub fn try_recv(&self) -> Option<WorkerEvent> {
        self.rx.try_recv().ok()
    }
}

fn run_worker(cmd_rx: Receiver<PhoneAction>, ev_tx: Sender<WorkerEvent>) {
    let start = Instant::now();
    let modem = probe_modem();
    let _ = ev_tx.send(WorkerEvent::CellularStatus {
        available: modem.available,
        carrier: modem.carrier,
        signal_bars: modem.signal_bars,
    });

    let transport = UdpSipTransport::bind("0.0.0.0:0")
        .or_else(|_| UdpSipTransport::bind("127.0.0.1:0"))
        .expect("bind local UDP SIP port");
    let local_port = transport
        .local_addr()
        .rsplit_once(':')
        .and_then(|(_, p)| p.parse::<u16>().ok())
        .unwrap_or(5060);
    let mut ua = UserAgent::new(transport, "127.0.0.1", local_port);

    // Load persisted SIP accounts or seed a default editable profile.
    let saved = load_saved_accounts();
    if saved.is_empty() {
        let cfg = default_sip_account_config();
        let acc_id = ua.add_account(cfg.clone());
        let _ = ev_tx.send(WorkerEvent::SipAccountAdded {
            account_id: acc_id,
            config: cfg,
            reg_state: RegState::Unregistered,
        });
    } else {
        for cfg in saved {
            let auto = cfg.auto_register && !cfg.password.is_empty();
            let acc_id = ua.add_account(cfg.clone());
            let _ = ev_tx.send(WorkerEvent::SipAccountAdded {
                account_id: acc_id,
                config: cfg,
                reg_state: RegState::Unregistered,
            });
            if auto {
                let now_ms = start.elapsed().as_millis() as u64;
                let _ = ua.register_account(acc_id, now_ms);
            }
        }
    }

    let mut next_cell_call_id = 900u32;

    loop {
        let now_ms = start.elapsed().as_millis() as u64;
        while let Ok(action) = cmd_rx.try_recv() {
            match action {
                PhoneAction::RegisterSipAccount { account_id } => {
                    let nat_mapped = ua
                        .account(account_id)
                        .and_then(|a| a.config.stun_server.clone())
                        .and_then(|srv| probe_stun_server(&srv, 600).ok())
                        .map(|addr| addr.to_string());
                    if let Some(ref mapped) = nat_mapped {
                        let _ = ev_tx.send(WorkerEvent::SipRegistrationChanged {
                            account_id,
                            state: RegState::Registering,
                            status: "Registering (STUN OK)".into(),
                            nat_mapped: Some(mapped.clone()),
                        });
                    }
                    if let Err(e) = ua.register_account(account_id, now_ms) {
                        let _ = ev_tx.send(WorkerEvent::SipRegistrationChanged {
                            account_id,
                            state: RegState::Failed,
                            status: e.to_string(),
                            nat_mapped,
                        });
                    }
                }
                PhoneAction::UnregisterSipAccount { account_id } => {
                    let _ = ua.unregister_account(account_id, now_ms);
                }
                PhoneAction::AddSipAccount { config } => {
                    let acc_id = ua.add_account(config.clone());
                    let all: Vec<SipAccountConfig> =
                        ua.accounts().into_iter().map(|a| a.config.clone()).collect();
                    save_accounts(&all);
                    let _ = ev_tx.send(WorkerEvent::SipAccountAdded {
                        account_id: acc_id,
                        config,
                        reg_state: RegState::Unregistered,
                    });
                }
                PhoneAction::RemoveSipAccount { account_id } => {
                    ua.remove_account(account_id);
                    let all: Vec<SipAccountConfig> =
                        ua.accounts().into_iter().map(|a| a.config.clone()).collect();
                    save_accounts(&all);
                }
                PhoneAction::PlaceCall { kind, target } => match kind {
                    CallKind::Sip(acc_id) => match ua.make_call(acc_id, &target, now_ms) {
                        Ok(call_id) => {
                            let tr = ua
                                .account(acc_id)
                                .map(|a| format!("SIP · {}", a.config.transport))
                                .unwrap_or_else(|| "SIP".into());
                            let _ = ev_tx.send(WorkerEvent::OutgoingCallStarted {
                                call_id,
                                kind,
                                target: target.clone(),
                                display: target,
                                transport_label: tr,
                            });
                        }
                        Err(e) => {
                            let _ = ev_tx.send(WorkerEvent::CallStateChanged {
                                call_id: 0,
                                state: InviteState::Disconnected,
                                reason: e.to_string(),
                            });
                        }
                    },
                    CallKind::Cellular => {
                        let call_id = next_cell_call_id;
                        next_cell_call_id += 1;
                        let _ = ev_tx.send(WorkerEvent::OutgoingCallStarted {
                            call_id,
                            kind,
                            target: target.clone(),
                            display: target.clone(),
                            transport_label: "Cellular · ModemManager".into(),
                        });
                        if dial_cellular(&target) {
                            let _ = ev_tx.send(WorkerEvent::CallStateChanged {
                                call_id,
                                state: InviteState::Early,
                                reason: "Dialing via SIM".into(),
                            });
                        } else {
                            let _ = ev_tx.send(WorkerEvent::CallStateChanged {
                                call_id,
                                state: InviteState::Disconnected,
                                reason: "No active cellular modem".into(),
                            });
                        }
                    }
                },
                PhoneAction::AnswerCall { call_id, kind } => {
                    if kind.is_sip() {
                        let _ = ua.answer_call(call_id, now_ms);
                    }
                }
                PhoneAction::HangupCall { call_id, kind } => {
                    if kind.is_sip() {
                        let _ = ua.hangup_call(call_id, now_ms);
                    } else {
                        hangup_cellular_all();
                        let _ = ev_tx.send(WorkerEvent::CallStateChanged {
                            call_id,
                            state: InviteState::Disconnected,
                            reason: "Call ended".into(),
                        });
                    }
                }
                PhoneAction::SetMute { call_id, muted } => {
                    if let Some(call) = ua.call_mut(call_id) {
                        call.media.muted = muted;
                    }
                }
                PhoneAction::SetSpeaker { call_id, speaker } => {
                    if let Some(call) = ua.call_mut(call_id) {
                        call.media.speaker = speaker;
                    }
                }
                PhoneAction::SetHold {
                    call_id,
                    kind,
                    on_hold,
                } => {
                    if kind.is_sip() {
                        let _ = ua.set_call_hold(call_id, on_hold, now_ms);
                    }
                }
                PhoneAction::SendDtmf {
                    call_id,
                    kind,
                    digit,
                } => {
                    if kind.is_sip() {
                        let _ = ua.send_dtmf(call_id, digit);
                    }
                }
                PhoneAction::None | PhoneAction::Notify { .. } => {}
            }
        }

        ua.poll(now_ms);
        for ev in ua.drain_events() {
            match ev {
                UaEvent::AccountRegistrationChanged {
                    account_id,
                    state,
                    reason,
                    ..
                } => {
                    let _ = ev_tx.send(WorkerEvent::SipRegistrationChanged {
                        account_id,
                        state,
                        status: reason,
                        nat_mapped: None,
                    });
                }
                UaEvent::IncomingCall {
                    call_id,
                    account_id,
                    from_display,
                    from_uri,
                } => {
                    let _ = ev_tx.send(WorkerEvent::IncomingCall {
                        call_id,
                        kind: CallKind::Sip(account_id),
                        from_display,
                        from_uri,
                        transport_label: "SIP · Incoming".into(),
                    });
                }
                UaEvent::CallStateChanged {
                    call_id,
                    state,
                    reason,
                    ..
                } => {
                    let _ = ev_tx.send(WorkerEvent::CallStateChanged {
                        call_id,
                        state,
                        reason,
                    });
                }
                UaEvent::CallMediaReady {
                    call_id,
                    codec_name,
                    srtp_active,
                    ..
                } => {
                    let quality = ua
                        .call(call_id)
                        .map(|c| c.media.stats())
                        .unwrap_or_else(MediaQualityStats::default);
                    let label = if srtp_active {
                        format!("{codec_name} · SRTP")
                    } else {
                        codec_name
                    };
                    let _ = ev_tx.send(WorkerEvent::CallMediaUpdated {
                        call_id,
                        codec_name: label,
                        quality,
                    });
                }
                _ => {}
            }
        }

        thread::sleep(Duration::from_millis(25));
    }
}

fn accounts_config_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".config/spectreos/phone-accounts.conf"))
}

fn load_saved_accounts() -> Vec<SipAccountConfig> {
    let Some(path) = accounts_config_path() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() >= 6 {
            out.push(SipAccountConfig {
                display_name: parts[0].to_owned(),
                username: parts[1].to_owned(),
                domain: parts[2].to_owned(),
                password: parts[3].to_owned(),
                proxy: None,
                port: parts[4].parse().unwrap_or(5060),
                transport: spectre_telephony::TransportKind::parse(parts[5]),
                stun_server: parts.get(6).filter(|s| !s.is_empty()).map(|s| (*s).to_owned()),
                enable_srtp: true,
                expires_secs: 3600,
                auto_register: true,
            });
        }
    }
    out
}

fn save_accounts(accounts: &[SipAccountConfig]) {
    let Some(path) = accounts_config_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut body = String::new();
    for a in accounts {
        body.push_str(&format!(
            "{}|{}|{}|{}|{}|{}|{}\n",
            a.display_name,
            a.username,
            a.domain,
            a.password,
            a.port,
            a.transport,
            a.stun_server.as_deref().unwrap_or("")
        ));
    }
    let _ = std::fs::write(path, body);
}

/// Read `~/.config/wisp/settings.conf` for live dark/light theme synchronization.
pub fn read_wisp_dark_theme() -> bool {
    let Some(home) = std::env::var_os("HOME") else {
        return true;
    };
    let path = PathBuf::from(home).join(".config/wisp/settings.conf");
    let Ok(content) = std::fs::read_to_string(path) else {
        return true;
    };
    for line in content.lines() {
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == "dark_theme"
        {
            return v.trim() != "false" && v.trim() != "0";
        }
    }
    true
}
