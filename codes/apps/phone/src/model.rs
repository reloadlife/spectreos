//! Data model, actions, and worker events for SpectreOS Phone (`spectre-phone`).

use spectre_telephony::{AccountId, CallId, InviteState, MediaQualityStats, RegState, SipAccountConfig, TransportKind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PhoneTab {
    #[default]
    Keypad,
    Recents,
    Contacts,
    SipAccounts,
}

impl PhoneTab {
    pub fn slug(self) -> &'static str {
        match self {
            Self::Keypad => "keypad",
            Self::Recents => "recents",
            Self::Contacts => "contacts",
            Self::SipAccounts => "sip",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecentsFilter {
    #[default]
    All,
    Missed,
    SipOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    Cellular,
    Sip(AccountId),
}

impl CallKind {
    pub fn is_sip(self) -> bool {
        matches!(self, Self::Sip(_))
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Cellular => "cellular",
            Self::Sip(_) => "sip",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryDirection {
    Outgoing,
    Incoming,
    Missed,
}

#[derive(Clone, Debug)]
pub struct CallHistoryEntry {
    pub id: u64,
    pub display_name: String,
    pub target: String,
    pub direction: HistoryDirection,
    pub is_sip: bool,
    pub timestamp_label: String,
    pub duration_secs: u32,
}

#[derive(Clone, Debug)]
pub struct ContactEntry {
    pub id: u64,
    pub name: String,
    pub phone_number: Option<String>,
    pub sip_uri: Option<String>,
    pub initials: String,
}

#[derive(Clone, Debug)]
pub struct SipAccountEntry {
    pub id: AccountId,
    pub config: SipAccountConfig,
    pub reg_state: RegState,
    pub last_status: String,
    pub nat_mapped_addr: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ActiveCallView {
    pub call_id: CallId,
    pub kind: CallKind,
    pub remote_display: String,
    pub remote_uri: String,
    pub state: InviteState,
    pub incoming: bool,
    pub muted: bool,
    pub speaker: bool,
    pub on_hold: bool,
    pub show_dtmf_pad: bool,
    pub dtmf_sent: String,
    pub codec_name: String,
    pub transport_label: String,
    pub started_at: f64,
    pub connected_at: Option<f64>,
    pub quality: MediaQualityStats,
}

/// Actions emitted by [`crate::PhoneApp`] for the native worker or WASM demo host to execute.
#[derive(Clone, Debug)]
pub enum PhoneAction {
    None,
    PlaceCall {
        kind: CallKind,
        target: String,
    },
    AnswerCall {
        call_id: CallId,
        kind: CallKind,
    },
    HangupCall {
        call_id: CallId,
        kind: CallKind,
    },
    SetMute {
        call_id: CallId,
        muted: bool,
    },
    SetSpeaker {
        call_id: CallId,
        speaker: bool,
    },
    SetHold {
        call_id: CallId,
        kind: CallKind,
        on_hold: bool,
    },
    SendDtmf {
        call_id: CallId,
        kind: CallKind,
        digit: char,
    },
    RegisterSipAccount {
        account_id: AccountId,
    },
    UnregisterSipAccount {
        account_id: AccountId,
    },
    AddSipAccount {
        config: SipAccountConfig,
    },
    RemoveSipAccount {
        account_id: AccountId,
    },
    Notify {
        title: String,
        body: String,
    },
}

/// Asynchronous events pushed from the background telephony worker into [`crate::PhoneApp`].
#[derive(Clone, Debug)]
pub enum WorkerEvent {
    CellularStatus {
        available: bool,
        carrier: String,
        signal_bars: u8,
    },
    SipAccountAdded {
        account_id: AccountId,
        config: SipAccountConfig,
        reg_state: RegState,
    },
    SipRegistrationChanged {
        account_id: AccountId,
        state: RegState,
        status: String,
        nat_mapped: Option<String>,
    },
    OutgoingCallStarted {
        call_id: CallId,
        kind: CallKind,
        target: String,
        display: String,
        transport_label: String,
    },
    IncomingCall {
        call_id: CallId,
        kind: CallKind,
        from_display: String,
        from_uri: String,
        transport_label: String,
    },
    CallStateChanged {
        call_id: CallId,
        state: InviteState,
        reason: String,
    },
    CallMediaUpdated {
        call_id: CallId,
        codec_name: String,
        quality: MediaQualityStats,
    },
}

pub fn default_sip_account_config() -> SipAccountConfig {
    SipAccountConfig {
        display_name: "Spectre VoIP".into(),
        username: "spectre".into(),
        domain: "sip.spectre.foo".into(),
        password: String::new(),
        proxy: None,
        port: 5060,
        transport: TransportKind::Udp,
        stun_server: Some("stun.l.google.com:19302".into()),
        enable_srtp: true,
        expires_secs: 3600,
        auto_register: true,
    }
}

pub fn default_contacts() -> Vec<ContactEntry> {
    vec![
        ContactEntry {
            id: 1,
            name: "Alice Martin".into(),
            phone_number: Some("+1 555 010 1001".into()),
            sip_uri: Some("sip:alice@sip.spectre.foo".into()),
            initials: "AM".into(),
        },
        ContactEntry {
            id: 2,
            name: "Bob Chen".into(),
            phone_number: Some("+1 555 010 1002".into()),
            sip_uri: Some("sip:bob@sip.spectre.foo".into()),
            initials: "BC".into(),
        },
        ContactEntry {
            id: 3,
            name: "Echo Test (SIP)".into(),
            phone_number: None,
            sip_uri: Some("sip:echo@sip.spectre.foo".into()),
            initials: "ET".into(),
        },
        ContactEntry {
            id: 4,
            name: "Spectre Support".into(),
            phone_number: Some("+1 555 019 2048".into()),
            sip_uri: Some("sip:support@sip.spectre.foo".into()),
            initials: "SS".into(),
        },
    ]
}

pub fn default_history() -> Vec<CallHistoryEntry> {
    vec![
        CallHistoryEntry {
            id: 1,
            display_name: "Alice Martin".into(),
            target: "sip:alice@sip.spectre.foo".into(),
            direction: HistoryDirection::Outgoing,
            is_sip: true,
            timestamp_label: "Today, 14:22".into(),
            duration_secs: 245,
        },
        CallHistoryEntry {
            id: 2,
            display_name: "Bob Chen".into(),
            target: "+1 555 010 1002".into(),
            direction: HistoryDirection::Missed,
            is_sip: false,
            timestamp_label: "Today, 11:05".into(),
            duration_secs: 0,
        },
        CallHistoryEntry {
            id: 3,
            display_name: "Echo Test (SIP)".into(),
            target: "sip:echo@sip.spectre.foo".into(),
            direction: HistoryDirection::Incoming,
            is_sip: true,
            timestamp_label: "Yesterday".into(),
            duration_secs: 62,
        },
    ]
}

pub fn format_duration(secs: u32) -> String {
    let mins = secs / 60;
    let rem = secs % 60;
    format!("{mins:02}:{rem:02}")
}

#[cfg(target_arch = "wasm32")]
pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}
