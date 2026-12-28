//! Core `libbhoo` UI and state machine for SpectreOS Phone (`org.spectreos.Phone`).
//!
//! Renders immediately on frame 1 from in-memory state; all SIP socket I/O, STUN probes,
//! and ModemManager calls run off-thread and arrive via [`PhoneApp::apply_event`].

#[cfg(target_arch = "wasm32")]
use crate::model::json_escape;
use crate::model::{
    ActiveCallView, CallHistoryEntry, CallKind, ContactEntry, HistoryDirection, PhoneAction,
    PhoneTab, RecentsFilter, SipAccountEntry, WorkerEvent, default_contacts, default_history,
    default_sip_account_config, format_duration,
};
use crate::theme::{Palette, mono_style, text_style};
#[cfg(target_arch = "wasm32")]
use crate::wasm_demo::WasmDemoBackend;
use bhoo::{Color, Frame, Rect, Role, SystemIcon};
use spectre_telephony::{AccountId, InviteState, MediaQualityStats, RegState, TransportKind};

const BASE_ID: u64 = 0x5048_4F4E_0000_0000;
const ID_LINE_SWITCH: u64 = BASE_ID + 1;
const ID_BACKSPACE: u64 = BASE_ID + 2;
const ID_CALL_FAB: u64 = BASE_ID + 3;
const ID_END_CALL_FAB: u64 = BASE_ID + 4;
const ID_ANSWER_BTN: u64 = BASE_ID + 5;
const ID_DECLINE_BTN: u64 = BASE_ID + 6;
const ID_T9_MATCH: u64 = BASE_ID + 7;
const ID_ADD_SIP_BTN: u64 = BASE_ID + 8;

const ID_KEY_BASE: u64 = BASE_ID + 100;
const ID_DTMF_BASE: u64 = BASE_ID + 150;
const ID_TAB_BASE: u64 = BASE_ID + 200;
const ID_FILTER_BASE: u64 = BASE_ID + 220;
const ID_RECENTS_BASE: u64 = BASE_ID + 300;
const ID_CONTACTS_BASE: u64 = BASE_ID + 500;
const ID_SIP_REG_BASE: u64 = BASE_ID + 700;
const ID_SIP_USE_BASE: u64 = BASE_ID + 750;
const ID_INCALL_MUTE: u64 = BASE_ID + 801;
const ID_INCALL_KEYPAD: u64 = BASE_ID + 802;
const ID_INCALL_SPEAKER: u64 = BASE_ID + 803;
const ID_INCALL_HOLD: u64 = BASE_ID + 804;

pub struct PhoneApp {
    pub tab: PhoneTab,
    pub dial_text: String,
    pub active_line: CallKind,
    pub cellular_available: bool,
    pub cellular_carrier: String,
    pub cellular_bars: u8,
    pub sip_accounts: Vec<SipAccountEntry>,
    pub recents_filter: RecentsFilter,
    pub history: Vec<CallHistoryEntry>,
    pub contacts: Vec<ContactEntry>,
    pub active_call: Option<ActiveCallView>,
    pub status_banner: Option<(String, f64)>,
    next_history_id: u64,
    last_time: f64,
    #[cfg(target_arch = "wasm32")]
    wasm_demo: WasmDemoBackend,
}

impl Default for PhoneApp {
    fn default() -> Self {
        #[cfg(target_arch = "wasm32")]
        let mut app = Self::new_empty();
        #[cfg(not(target_arch = "wasm32"))]
        let app = Self::new_empty();

        #[cfg(target_arch = "wasm32")]
        {
            let initial = app.wasm_demo.poll_events(0.0);
            for ev in initial {
                let _ = app.apply_event(ev, 0.0);
            }
        }
        app
    }
}

impl PhoneApp {
    fn new_empty() -> Self {
        Self {
            tab: PhoneTab::Keypad,
            dial_text: String::new(),
            active_line: CallKind::Sip(1),
            cellular_available: false,
            cellular_carrier: "Cellular SIM".into(),
            cellular_bars: 0,
            sip_accounts: Vec::new(),
            recents_filter: RecentsFilter::All,
            history: default_history(),
            contacts: default_contacts(),
            active_call: None,
            status_banner: None,
            next_history_id: 10,
            last_time: 0.0,
            #[cfg(target_arch = "wasm32")]
            wasm_demo: WasmDemoBackend::default(),
        }
    }

    /// Pre-fill dialer from a `tel:`, `sip:`, or `sips:` launch URI.
    pub fn prefill_uri(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if let Some(num) = trimmed.strip_prefix("tel:").or_else(|| trimmed.strip_prefix("TEL:")) {
            self.dial_text = num.to_owned();
            self.active_line = CallKind::Cellular;
        } else if trimmed.starts_with("sip:") || trimmed.starts_with("sips:") {
            self.dial_text = trimmed.to_owned();
            if let Some(acc) = self.sip_accounts.first() {
                self.active_line = CallKind::Sip(acc.id);
            }
        } else {
            self.dial_text = trimmed.to_owned();
        }
        self.tab = PhoneTab::Keypad;
    }

    pub fn needs_tick(&self) -> bool {
        if self.active_call.is_some() || self.status_banner.is_some() {
            return true;
        }
        #[cfg(target_arch = "wasm32")]
        if self.wasm_demo.has_pending() {
            return true;
        }
        false
    }

    pub fn apply_event(&mut self, ev: WorkerEvent, now: f64) -> PhoneAction {
        match ev {
            WorkerEvent::CellularStatus {
                available,
                carrier,
                signal_bars,
            } => {
                self.cellular_available = available;
                self.cellular_carrier = carrier;
                self.cellular_bars = signal_bars;
            }
            WorkerEvent::SipAccountAdded {
                account_id,
                config,
                reg_state,
            } => {
                if let Some(existing) = self.sip_accounts.iter_mut().find(|a| a.id == account_id) {
                    existing.config = config;
                    existing.reg_state = reg_state;
                } else {
                    self.sip_accounts.push(SipAccountEntry {
                        id: account_id,
                        config,
                        reg_state,
                        last_status: match reg_state {
                            RegState::Registered => "200 OK · Registered".into(),
                            RegState::Registering => "Registering…".into(),
                            RegState::Failed => "Registration failed".into(),
                            RegState::Unregistered => "Offline".into(),
                        },
                        nat_mapped_addr: None,
                    });
                }
                if !self.cellular_available && matches!(self.active_line, CallKind::Cellular) {
                    self.active_line = CallKind::Sip(account_id);
                }
            }
            WorkerEvent::SipRegistrationChanged {
                account_id,
                state,
                status,
                nat_mapped,
            } => {
                if let Some(acc) = self.sip_accounts.iter_mut().find(|a| a.id == account_id) {
                    acc.reg_state = state;
                    acc.last_status = status;
                    if nat_mapped.is_some() {
                        acc.nat_mapped_addr = nat_mapped;
                    }
                }
            }
            WorkerEvent::OutgoingCallStarted {
                call_id,
                kind,
                target,
                display,
                transport_label,
            } => {
                self.active_call = Some(ActiveCallView {
                    call_id,
                    kind,
                    remote_display: self.resolve_contact_name(&target).unwrap_or(display),
                    remote_uri: target.clone(),
                    state: InviteState::Calling,
                    incoming: false,
                    muted: false,
                    speaker: false,
                    on_hold: false,
                    show_dtmf_pad: false,
                    dtmf_sent: String::new(),
                    codec_name: if kind.is_sip() { "PCMU".into() } else { "AMR-WB".into() },
                    transport_label,
                    started_at: now,
                    connected_at: None,
                    quality: MediaQualityStats::default(),
                });
            }
            WorkerEvent::IncomingCall {
                call_id,
                kind,
                from_display,
                from_uri,
                transport_label,
            } => {
                let resolved = self
                    .resolve_contact_name(&from_uri)
                    .unwrap_or_else(|| from_display.clone());
                self.active_call = Some(ActiveCallView {
                    call_id,
                    kind,
                    remote_display: resolved.clone(),
                    remote_uri: from_uri.clone(),
                    state: InviteState::Incoming,
                    incoming: true,
                    muted: false,
                    speaker: false,
                    on_hold: false,
                    show_dtmf_pad: false,
                    dtmf_sent: String::new(),
                    codec_name: "PCMU".into(),
                    transport_label,
                    started_at: now,
                    connected_at: None,
                    quality: MediaQualityStats::default(),
                });
                return PhoneAction::Notify {
                    title: format!("Incoming call: {resolved}"),
                    body: from_uri,
                };
            }
            WorkerEvent::CallStateChanged {
                call_id,
                state,
                reason,
            } => {
                if let Some(call) = &mut self.active_call
                    && (call.call_id == call_id || call_id == 0)
                {
                    call.state = state;
                    if state == InviteState::Confirmed && call.connected_at.is_none() {
                        call.connected_at = Some(now);
                    }
                    if state == InviteState::Disconnected {
                        let dur = call
                            .connected_at
                            .map(|c| (now - c).max(0.0) as u32)
                            .unwrap_or(0);
                        let dir = if call.incoming && call.connected_at.is_none() {
                            HistoryDirection::Missed
                        } else if call.incoming {
                            HistoryDirection::Incoming
                        } else {
                            HistoryDirection::Outgoing
                        };
                        let entry = CallHistoryEntry {
                            id: self.next_history_id,
                            display_name: call.remote_display.clone(),
                            target: call.remote_uri.clone(),
                            direction: dir,
                            is_sip: call.kind.is_sip(),
                            timestamp_label: "Just now".into(),
                            duration_secs: dur,
                        };
                        self.next_history_id += 1;
                        self.history.insert(0, entry);
                        self.active_call = None;
                        self.status_banner = Some((reason, now + 2.5));
                    }
                }
            }
            WorkerEvent::CallMediaUpdated {
                call_id,
                codec_name,
                quality,
            } => {
                if let Some(call) = &mut self.active_call
                    && call.call_id == call_id
                {
                    call.codec_name = codec_name;
                    call.quality = quality;
                }
            }
        }
        PhoneAction::None
    }

    fn resolve_contact_name(&self, target: &str) -> Option<String> {
        let needle = target.trim().to_ascii_lowercase();
        self.contacts
            .iter()
            .find(|c| {
                c.phone_number
                    .as_deref()
                    .is_some_and(|p| p.replace(' ', "").ends_with(&needle.replace(' ', "")))
                    || c.sip_uri
                        .as_deref()
                        .is_some_and(|u| u.to_ascii_lowercase() == needle)
            })
            .map(|c| c.name.clone())
    }

    fn active_line_label(&self) -> (String, bool) {
        match self.active_line {
            CallKind::Cellular => (
                if self.cellular_available {
                    format!("SIM · {}", self.cellular_carrier)
                } else {
                    "SIM · No Modem".into()
                },
                self.cellular_available,
            ),
            CallKind::Sip(id) => {
                if let Some(acc) = self.sip_accounts.iter().find(|a| a.id == id) {
                    let ok = acc.reg_state == RegState::Registered;
                    let status = match acc.reg_state {
                        RegState::Registered => "Registered",
                        RegState::Registering => "Registering",
                        RegState::Failed => "Error",
                        RegState::Unregistered => "Offline",
                    };
                    (
                        format!("SIP · {}@{} ({status})", acc.config.username, acc.config.domain),
                        ok,
                    )
                } else {
                    ("SIP · No Account".into(), false)
                }
            }
        }
    }

    fn cycle_active_line(&mut self) {
        match self.active_line {
            CallKind::Cellular => {
                if let Some(first) = self.sip_accounts.first() {
                    self.active_line = CallKind::Sip(first.id);
                }
            }
            CallKind::Sip(cur) => {
                let next_sip = self
                    .sip_accounts
                    .iter()
                    .position(|a| a.id == cur)
                    .and_then(|idx| self.sip_accounts.get(idx + 1))
                    .map(|a| a.id);
                if let Some(id) = next_sip {
                    self.active_line = CallKind::Sip(id);
                } else {
                    self.active_line = CallKind::Cellular;
                }
            }
        }
    }

    pub fn show(&mut self, f: &mut Frame<'_>, dark: bool) -> PhoneAction {
        let now = f.time();
        self.last_time = now;

        if let Some((_, expires)) = &self.status_banner
            && now >= *expires
        {
            self.status_banner = None;
        }

        #[cfg(target_arch = "wasm32")]
        {
            let evs = self.wasm_demo.poll_events(now);
            for ev in evs {
                let _ = self.apply_event(ev, now);
            }
        }

        let pal = Palette::for_dark(dark);
        let bounds = f.viewport();
        f.paint_rect(bounds, 0.0, pal.background);

        let action = if self.active_call.is_some() {
            self.paint_active_call(f, bounds, pal, now)
        } else {
            self.paint_main_shell(f, bounds, pal, now)
        };

        #[cfg(target_arch = "wasm32")]
        if !matches!(action, PhoneAction::None) {
            self.wasm_demo.handle_action(action.clone(), now);
            let evs = self.wasm_demo.poll_events(now);
            for ev in evs {
                let _ = self.apply_event(ev, now);
            }
            if self.wasm_demo.has_pending() {
                f.wake_at(now + 0.08);
            }
        }

        action
    }

    fn paint_main_shell(&mut self, f: &mut Frame<'_>, bounds: Rect, pal: Palette, now: f64) -> PhoneAction {
        let mut action = PhoneAction::None;

        // Top header bar with line selector pill
        let top_h = 56.0;
        let top_rect = Rect {
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: top_h,
        };
        f.paint_rect(top_rect, 0.0, pal.background);

        let (line_text, line_ok) = self.active_line_label();
        let pill_w = (bounds.width - 32.0).min(340.0);
        let pill_rect = Rect {
            x: bounds.x + (bounds.width - pill_w) * 0.5,
            y: bounds.y + 10.0,
            width: pill_w,
            height: 36.0,
        };
        let r_line = f.target(ID_LINE_SWITCH, pill_rect, "Switch line", true, Role::Button);
        f.paint_rect(
            pill_rect,
            18.0,
            if line_ok { pal.sip_badge_bg } else { pal.surface_high },
        );
        f.state_layer(r_line, 18.0, pal.primary);
        let dot = Rect {
            x: pill_rect.x + 14.0,
            y: pill_rect.y + 14.0,
            width: 8.0,
            height: 8.0,
        };
        f.paint_rect(dot, 4.0, if line_ok { pal.sip_badge } else { pal.warning });
        f.styled_text(
            Rect {
                x: pill_rect.x + 28.0,
                y: pill_rect.y,
                width: pill_rect.width - 40.0,
                height: pill_rect.height,
            },
            &line_text,
            if line_ok { pal.sip_badge } else { pal.on_surface },
            text_style(12.5, 600, 0),
        );
        if r_line.clicked {
            self.cycle_active_line();
        }

        // Bottom navigation bar
        let nav_h = 68.0;
        let content_rect = Rect {
            x: bounds.x,
            y: bounds.y + top_h,
            width: bounds.width,
            height: (bounds.height - top_h - nav_h).max(120.0),
        };

        match self.tab {
            PhoneTab::Keypad => {
                let a = self.paint_keypad_tab(f, content_rect, pal);
                if !matches!(a, PhoneAction::None) {
                    action = a;
                }
            }
            PhoneTab::Recents => {
                let a = self.paint_recents_tab(f, content_rect, pal);
                if !matches!(a, PhoneAction::None) {
                    action = a;
                }
            }
            PhoneTab::Contacts => {
                let a = self.paint_contacts_tab(f, content_rect, pal);
                if !matches!(a, PhoneAction::None) {
                    action = a;
                }
            }
            PhoneTab::SipAccounts => {
                let a = self.paint_sip_tab(f, content_rect, pal, now);
                if !matches!(a, PhoneAction::None) {
                    action = a;
                }
            }
        }

        // Transient status toast
        if let Some((msg, _)) = &self.status_banner {
            let toast_w = (bounds.width - 48.0).min(320.0);
            let toast_rect = Rect {
                x: bounds.x + (bounds.width - toast_w) * 0.5,
                y: bounds.y + bounds.height - nav_h - 48.0,
                width: toast_w,
                height: 36.0,
            };
            f.paint_rect(toast_rect, 18.0, pal.surface_high);
            f.styled_text(toast_rect, msg, pal.on_surface, text_style(13.0, 500, 1));
        }

        // Bottom navigation bar painting
        let nav_rect = Rect {
            x: bounds.x,
            y: bounds.y + bounds.height - nav_h,
            width: bounds.width,
            height: nav_h,
        };
        f.paint_rect(nav_rect, 0.0, pal.surface);
        f.paint_rect(
            Rect {
                x: nav_rect.x,
                y: nav_rect.y,
                width: nav_rect.width,
                height: 1.0,
            },
            0.0,
            pal.divider,
        );

        let tabs = [
            (PhoneTab::Keypad, "Keypad", SystemIcon::AppsGrid),
            (PhoneTab::Recents, "Recents", SystemIcon::History),
            (PhoneTab::Contacts, "Contacts", SystemIcon::Accounts),
            (PhoneTab::SipAccounts, "SIP", SystemIcon::Wifi),
        ];
        let tab_w = nav_rect.width / tabs.len() as f32;
        for (idx, (tab, label, icon)) in tabs.into_iter().enumerate() {
            let r_box = Rect {
                x: nav_rect.x + idx as f32 * tab_w,
                y: nav_rect.y,
                width: tab_w,
                height: nav_h,
            };
            let selected = self.tab == tab;
            let resp = f.target(ID_TAB_BASE + idx as u64, r_box, label, true, Role::Tab);
            if selected {
                let pill = Rect {
                    x: r_box.x + (r_box.width - 56.0) * 0.5,
                    y: r_box.y + 10.0,
                    width: 56.0,
                    height: 30.0,
                };
                f.paint_rect(pill, 15.0, pal.primary_container);
            }
            f.state_layer(resp, 12.0, pal.primary);
            let ic_color = if selected {
                pal.on_primary_container
            } else {
                pal.on_surface_variant
            };
            f.paint_system_icon(
                Rect {
                    x: r_box.x + (r_box.width - 20.0) * 0.5,
                    y: r_box.y + 15.0,
                    width: 20.0,
                    height: 20.0,
                },
                icon,
                ic_color,
            );
            f.styled_text(
                Rect {
                    x: r_box.x,
                    y: r_box.y + 42.0,
                    width: r_box.width,
                    height: 20.0,
                },
                label,
                if selected { pal.on_surface } else { pal.on_surface_variant },
                text_style(11.5, if selected { 600 } else { 500 }, 1),
            );
            if resp.clicked {
                self.tab = tab;
            }
        }

        action
    }

    fn paint_keypad_tab(&mut self, f: &mut Frame<'_>, area: Rect, pal: Palette) -> PhoneAction {
        let mut action = PhoneAction::None;

        // Dialed number / SIP URI display
        let display_h = 84.0;
        let display_rect = Rect {
            x: area.x + 20.0,
            y: area.y + 8.0,
            width: area.width - 40.0,
            height: display_h,
        };
        let shown = if self.dial_text.is_empty() {
            "Enter number or SIP URI"
        } else {
            self.dial_text.as_str()
        };
        f.styled_text(
            Rect {
                x: display_rect.x,
                y: display_rect.y,
                width: display_rect.width - 44.0,
                height: 52.0,
            },
            shown,
            if self.dial_text.is_empty() {
                pal.on_surface_variant
            } else {
                pal.on_surface
            },
            if self.dial_text.is_empty() {
                text_style(18.0, 400, 1)
            } else {
                mono_style(28.0, 600, 1)
            },
        );

        // Backspace button
        if !self.dial_text.is_empty() {
            let bs_rect = Rect {
                x: display_rect.x + display_rect.width - 44.0,
                y: display_rect.y + 6.0,
                width: 40.0,
                height: 40.0,
            };
            let r_bs = f.target(ID_BACKSPACE, bs_rect, "Backspace", true, Role::Button);
            f.paint_rect(bs_rect, 20.0, pal.surface_high);
            f.state_layer(r_bs, 20.0, pal.primary);
            f.paint_system_icon(
                Rect {
                    x: bs_rect.x + 10.0,
                    y: bs_rect.y + 10.0,
                    width: 20.0,
                    height: 20.0,
                },
                SystemIcon::Back,
                pal.on_surface,
            );
            if r_bs.clicked {
                self.dial_text.pop();
            }
        }

        // Quick T9 contact match strip
        if !self.dial_text.is_empty() {
            let needle = self.dial_text.to_ascii_lowercase();
            if let Some(matched) = self.contacts.iter().find(|c| {
                c.name.to_ascii_lowercase().contains(&needle)
                    || c.phone_number
                        .as_deref()
                        .is_some_and(|p| p.replace(' ', "").contains(&needle))
                    || c.sip_uri
                        .as_deref()
                        .is_some_and(|u| u.to_ascii_lowercase().contains(&needle))
            }) {
                let strip = Rect {
                    x: area.x + 28.0,
                    y: display_rect.y + 54.0,
                    width: area.width - 56.0,
                    height: 28.0,
                };
                let target_str = matched
                    .sip_uri
                    .clone()
                    .or_else(|| matched.phone_number.clone())
                    .unwrap_or_default();
                let label = format!("{} · {}", matched.name, target_str);
                let r_m = f.target(ID_T9_MATCH, strip, &label, true, Role::Button);
                f.paint_rect(strip, 14.0, pal.surface);
                f.styled_text(strip, &label, pal.primary, text_style(12.5, 500, 1));
                if r_m.clicked {
                    self.dial_text = target_str;
                }
            }
        }

        // 3x4 Material You dialpad grid
        let keys: [(&str, &str); 12] = [
            ("1", "∞"),
            ("2", "ABC"),
            ("3", "DEF"),
            ("4", "GHI"),
            ("5", "JKL"),
            ("6", "MNO"),
            ("7", "PQRS"),
            ("8", "TUV"),
            ("9", "WXYZ"),
            ("*", ""),
            ("0", "+"),
            ("#", ""),
        ];

        let fab_area_h = 84.0;
        let pad_top = area.y + display_h + 12.0;
        let pad_avail_h = (area.height - display_h - fab_area_h - 20.0).max(200.0);
        let gap_x = 18.0;
        let gap_y = 12.0;
        let btn_w = ((area.width - 64.0 - gap_x * 2.0) / 3.0).clamp(64.0, 92.0);
        let btn_h = ((pad_avail_h - gap_y * 3.0) / 4.0).clamp(52.0, 74.0);
        let grid_w = btn_w * 3.0 + gap_x * 2.0;
        let start_x = area.x + (area.width - grid_w) * 0.5;

        for (idx, (digit, sub)) in keys.into_iter().enumerate() {
            let col = idx % 3;
            let row = idx / 3;
            let rect = Rect {
                x: start_x + col as f32 * (btn_w + gap_x),
                y: pad_top + row as f32 * (btn_h + gap_y),
                width: btn_w,
                height: btn_h,
            };
            let radius = (btn_h * 0.5).min(36.0);
            let r = f.target(ID_KEY_BASE + idx as u64, rect, digit, true, Role::Button);
            f.paint_rect(rect, radius, pal.surface);
            f.state_layer(r, radius, pal.primary);
            f.styled_text(
                Rect {
                    x: rect.x,
                    y: rect.y + if sub.is_empty() { 0.0 } else { -6.0 },
                    width: rect.width,
                    height: rect.height,
                },
                digit,
                pal.on_surface,
                text_style(26.0, 500, 1),
            );
            if !sub.is_empty() {
                f.styled_text(
                    Rect {
                        x: rect.x,
                        y: rect.y + rect.height * 0.58,
                        width: rect.width,
                        height: 18.0,
                    },
                    sub,
                    pal.on_surface_variant,
                    text_style(10.0, 600, 1),
                );
            }
            if r.clicked {
                self.dial_text.push_str(digit);
            }
        }

        // Green Call FAB
        let fab_w = 132.0;
        let fab_h = 56.0;
        let fab_rect = Rect {
            x: area.x + (area.width - fab_w) * 0.5,
            y: area.y + area.height - fab_h - 14.0,
            width: fab_w,
            height: fab_h,
        };
        let r_call = f.target(ID_CALL_FAB, fab_rect, "Call", true, Role::Button);
        f.paint_rect(fab_rect, 28.0, pal.call_green);
        f.state_layer(r_call, 28.0, Color(255, 255, 255, 255));
        f.styled_text(
            fab_rect,
            if self.active_line.is_sip() {
                "SIP Call"
            } else {
                "Call"
            },
            pal.on_call_green,
            text_style(16.0, 600, 1),
        );
        if r_call.clicked {
            let target = if self.dial_text.is_empty() {
                self.history
                    .first()
                    .map(|h| h.target.clone())
                    .unwrap_or_default()
            } else {
                self.dial_text.clone()
            };
            if !target.is_empty() {
                action = PhoneAction::PlaceCall {
                    kind: self.active_line,
                    target,
                };
            }
        }

        action
    }

    fn paint_recents_tab(&mut self, f: &mut Frame<'_>, area: Rect, pal: Palette) -> PhoneAction {
        let mut action = PhoneAction::None;

        // Filter chips
        let filters = [
            (RecentsFilter::All, "All"),
            (RecentsFilter::Missed, "Missed"),
            (RecentsFilter::SipOnly, "SIP"),
        ];
        let mut cx = area.x + 16.0;
        for (idx, (filt, label)) in filters.into_iter().enumerate() {
            let chip = Rect {
                x: cx,
                y: area.y + 8.0,
                width: 82.0,
                height: 32.0,
            };
            let active = self.recents_filter == filt;
            let r = f.target(ID_FILTER_BASE + idx as u64, chip, label, true, Role::Button);
            f.paint_rect(
                chip,
                16.0,
                if active {
                    pal.primary_container
                } else {
                    pal.surface
                },
            );
            f.state_layer(r, 16.0, pal.primary);
            f.styled_text(
                chip,
                label,
                if active {
                    pal.on_primary_container
                } else {
                    pal.on_surface_variant
                },
                text_style(13.0, 600, 1),
            );
            if r.clicked {
                self.recents_filter = filt;
            }
            cx += 90.0;
        }

        let mut y = area.y + 52.0;
        for (idx, item) in self.history.iter().enumerate() {
            let matches = match self.recents_filter {
                RecentsFilter::All => true,
                RecentsFilter::Missed => item.direction == HistoryDirection::Missed,
                RecentsFilter::SipOnly => item.is_sip,
            };
            if !matches {
                continue;
            }
            if y + 68.0 > area.y + area.height {
                break;
            }
            let row = Rect {
                x: area.x + 14.0,
                y,
                width: area.width - 28.0,
                height: 64.0,
            };
            let r = f.target(ID_RECENTS_BASE + idx as u64, row, &item.display_name, true, Role::Button);
            f.paint_rect(row, 16.0, pal.surface);
            f.state_layer(r, 16.0, pal.primary);

            let dir_str = match item.direction {
                HistoryDirection::Outgoing => "↗ Outgoing",
                HistoryDirection::Incoming => "↙ Incoming",
                HistoryDirection::Missed => "✕ Missed",
            };
            let name_color = if item.direction == HistoryDirection::Missed {
                pal.end_red
            } else {
                pal.on_surface
            };
            f.styled_text(
                Rect {
                    x: row.x + 16.0,
                    y: row.y + 10.0,
                    width: row.width - 108.0,
                    height: 22.0,
                },
                &item.display_name,
                name_color,
                text_style(15.0, 600, 0),
            );
            let sub = format!(
                "{dir_str} · {} · {}",
                item.timestamp_label,
                if item.duration_secs > 0 {
                    format_duration(item.duration_secs)
                } else {
                    "00:00".into()
                }
            );
            f.styled_text(
                Rect {
                    x: row.x + 16.0,
                    y: row.y + 34.0,
                    width: row.width - 108.0,
                    height: 18.0,
                },
                &sub,
                pal.on_surface_variant,
                text_style(12.0, 400, 0),
            );

            // SIP / SIM tag
            let badge = Rect {
                x: row.x + row.width - 74.0,
                y: row.y + 20.0,
                width: 60.0,
                height: 24.0,
            };
            f.paint_rect(
                badge,
                12.0,
                if item.is_sip {
                    pal.sip_badge_bg
                } else {
                    pal.surface_high
                },
            );
            f.styled_text(
                badge,
                if item.is_sip { "SIP" } else { "SIM" },
                if item.is_sip {
                    pal.sip_badge
                } else {
                    pal.on_surface_variant
                },
                text_style(11.0, 600, 1),
            );

            if r.clicked {
                let kind = if item.is_sip {
                    self.sip_accounts
                        .first()
                        .map(|a| CallKind::Sip(a.id))
                        .unwrap_or(self.active_line)
                } else {
                    CallKind::Cellular
                };
                action = PhoneAction::PlaceCall {
                    kind,
                    target: item.target.clone(),
                };
            }
            y += 72.0;
        }

        action
    }

    fn paint_contacts_tab(&mut self, f: &mut Frame<'_>, area: Rect, pal: Palette) -> PhoneAction {
        let mut action = PhoneAction::None;
        let mut y = area.y + 10.0;

        for (idx, c) in self.contacts.iter().enumerate() {
            if y + 74.0 > area.y + area.height {
                break;
            }
            let row = Rect {
                x: area.x + 14.0,
                y,
                width: area.width - 28.0,
                height: 70.0,
            };
            let r = f.target(ID_CONTACTS_BASE + idx as u64, row, &c.name, true, Role::Button);
            f.paint_rect(row, 16.0, pal.surface);
            f.state_layer(r, 16.0, pal.primary);

            let avatar = Rect {
                x: row.x + 14.0,
                y: row.y + 15.0,
                width: 40.0,
                height: 40.0,
            };
            f.paint_rect(avatar, 20.0, pal.primary_container);
            f.styled_text(avatar, &c.initials, pal.on_primary_container, text_style(14.0, 700, 1));

            f.styled_text(
                Rect {
                    x: row.x + 66.0,
                    y: row.y + 12.0,
                    width: row.width - 80.0,
                    height: 22.0,
                },
                &c.name,
                pal.on_surface,
                text_style(15.0, 600, 0),
            );
            let sub = match (&c.sip_uri, &c.phone_number) {
                (Some(sip), Some(num)) => format!("{sip} · {num}"),
                (Some(sip), None) => sip.clone(),
                (None, Some(num)) => num.clone(),
                (None, None) => "No address".into(),
            };
            f.styled_text(
                Rect {
                    x: row.x + 66.0,
                    y: row.y + 36.0,
                    width: row.width - 80.0,
                    height: 18.0,
                },
                &sub,
                pal.on_surface_variant,
                text_style(12.0, 400, 0),
            );

            if r.clicked {
                if let Some(sip) = &c.sip_uri
                    && let Some(acc) = self.sip_accounts.first()
                {
                    action = PhoneAction::PlaceCall {
                        kind: CallKind::Sip(acc.id),
                        target: sip.clone(),
                    };
                } else if let Some(num) = &c.phone_number {
                    action = PhoneAction::PlaceCall {
                        kind: CallKind::Cellular,
                        target: num.clone(),
                    };
                }
            }
            y += 78.0;
        }

        action
    }

    fn paint_sip_tab(&mut self, f: &mut Frame<'_>, area: Rect, pal: Palette, _now: f64) -> PhoneAction {
        let mut action = PhoneAction::None;

        // Header card with spectre-telephony stack summary
        let info_card = Rect {
            x: area.x + 14.0,
            y: area.y + 8.0,
            width: area.width - 28.0,
            height: 76.0,
        };
        f.paint_rect(info_card, 16.0, pal.surface);
        f.styled_text(
            Rect {
                x: info_card.x + 16.0,
                y: info_card.y + 12.0,
                width: info_card.width - 32.0,
                height: 22.0,
            },
            "SpectreOS Telephony Engine (spectre-telephony)",
            pal.on_surface,
            text_style(14.5, 700, 0),
        );
        f.styled_text(
            Rect {
                x: info_card.x + 16.0,
                y: info_card.y + 38.0,
                width: info_card.width - 32.0,
                height: 26.0,
            },
            "RFC 3261 SIP · SDP · RTP/SRTP · STUN/TURN/ICE · G.711/L16 · SIM",
            pal.on_surface_variant,
            text_style(11.5, 500, 0),
        );

        let mut y = info_card.y + info_card.height + 12.0;
        let mut toggle_reg: Option<(AccountId, bool)> = None;
        let mut select_line: Option<AccountId> = None;

        for (idx, acc) in self.sip_accounts.iter().enumerate() {
            if y + 132.0 > area.y + area.height - 56.0 {
                break;
            }
            let card = Rect {
                x: area.x + 14.0,
                y,
                width: area.width - 28.0,
                height: 126.0,
            };
            f.paint_rect(card, 16.0, pal.surface);

            let is_reg = acc.reg_state == RegState::Registered;
            f.styled_text(
                Rect {
                    x: card.x + 16.0,
                    y: card.y + 12.0,
                    width: card.width - 120.0,
                    height: 22.0,
                },
                &acc.config.display_name,
                pal.on_surface,
                text_style(15.0, 600, 0),
            );
            let pill = Rect {
                x: card.x + card.width - 104.0,
                y: card.y + 10.0,
                width: 90.0,
                height: 24.0,
            };
            f.paint_rect(
                pill,
                12.0,
                if is_reg { pal.sip_badge_bg } else { pal.warning_bg },
            );
            f.styled_text(
                pill,
                match acc.reg_state {
                    RegState::Registered => "Registered",
                    RegState::Registering => "Registering",
                    RegState::Failed => "Failed",
                    RegState::Unregistered => "Offline",
                },
                if is_reg { pal.sip_badge } else { pal.warning },
                text_style(11.0, 600, 1),
            );

            let aor_line = format!(
                "sip:{}@{}:{} ({})",
                acc.config.username, acc.config.domain, acc.config.port, acc.config.transport
            );
            f.styled_text(
                Rect {
                    x: card.x + 16.0,
                    y: card.y + 36.0,
                    width: card.width - 32.0,
                    height: 18.0,
                },
                &aor_line,
                pal.on_surface_variant,
                mono_style(11.5, 500, 0),
            );
            let status_line = match &acc.nat_mapped_addr {
                Some(nat) => format!("{} · NAT {nat}", acc.last_status),
                None => acc.last_status.clone(),
            };
            f.styled_text(
                Rect {
                    x: card.x + 16.0,
                    y: card.y + 56.0,
                    width: card.width - 32.0,
                    height: 18.0,
                },
                &status_line,
                pal.on_surface_variant,
                text_style(11.5, 400, 0),
            );

            // Action buttons: Register/Unregister & Set Active Line
            let reg_btn = Rect {
                x: card.x + 16.0,
                y: card.y + 82.0,
                width: 116.0,
                height: 32.0,
            };
            let reg_label = if is_reg { "Unregister" } else { "Register" };
            let r_reg = f.target(ID_SIP_REG_BASE + idx as u64, reg_btn, reg_label, true, Role::Button);
            f.paint_rect(reg_btn, 16.0, pal.surface_high);
            f.state_layer(r_reg, 16.0, pal.primary);
            f.styled_text(reg_btn, reg_label, pal.on_surface, text_style(12.5, 600, 1));
            if r_reg.clicked {
                toggle_reg = Some((acc.id, !is_reg));
            }

            let is_active = self.active_line == CallKind::Sip(acc.id);
            let use_btn = Rect {
                x: card.x + 142.0,
                y: card.y + 82.0,
                width: 120.0,
                height: 32.0,
            };
            let use_label = if is_active { "Active Line" } else { "Use for Calls" };
            let r_use = f.target(ID_SIP_USE_BASE + idx as u64, use_btn, use_label, true, Role::Button);
            f.paint_rect(
                use_btn,
                16.0,
                if is_active {
                    pal.primary_container
                } else {
                    pal.surface_high
                },
            );
            f.state_layer(r_use, 16.0, pal.primary);
            f.styled_text(
                use_btn,
                use_label,
                if is_active {
                    pal.on_primary_container
                } else {
                    pal.on_surface
                },
                text_style(12.5, 600, 1),
            );
            if r_use.clicked {
                select_line = Some(acc.id);
            }

            y += 136.0;
        }

        if let Some((acc_id, do_reg)) = toggle_reg {
            action = if do_reg {
                PhoneAction::RegisterSipAccount { account_id: acc_id }
            } else {
                PhoneAction::UnregisterSipAccount { account_id: acc_id }
            };
        }
        if let Some(acc_id) = select_line {
            self.active_line = CallKind::Sip(acc_id);
        }

        // Add SIP Account button
        let add_btn = Rect {
            x: area.x + 14.0,
            y: (y + 4.0).min(area.y + area.height - 52.0),
            width: area.width - 28.0,
            height: 44.0,
        };
        let r_add = f.target(ID_ADD_SIP_BTN, add_btn, "Add SIP Account", true, Role::Button);
        f.paint_rect(add_btn, 22.0, pal.primary_container);
        f.state_layer(r_add, 22.0, pal.primary);
        f.styled_text(
            add_btn,
            "+ Add SIP Account",
            pal.on_primary_container,
            text_style(14.0, 600, 1),
        );
        if r_add.clicked {
            let mut cfg = default_sip_account_config();
            let n = self.sip_accounts.len() + 1;
            cfg.display_name = format!("SIP Account #{n}");
            cfg.username = format!("user{n}");
            cfg.transport = TransportKind::Udp;
            action = PhoneAction::AddSipAccount { config: cfg };
        }

        action
    }

    fn paint_active_call(&mut self, f: &mut Frame<'_>, bounds: Rect, pal: Palette, now: f64) -> PhoneAction {
        let mut action = PhoneAction::None;
        let Some(call) = self.active_call.as_mut() else {
            return PhoneAction::None;
        };

        // Top line & codec badge
        let badge_w = (bounds.width - 48.0).min(280.0);
        let badge_rect = Rect {
            x: bounds.x + (bounds.width - badge_w) * 0.5,
            y: bounds.y + 28.0,
            width: badge_w,
            height: 30.0,
        };
        f.paint_rect(
            badge_rect,
            15.0,
            if call.kind.is_sip() {
                pal.sip_badge_bg
            } else {
                pal.surface_high
            },
        );
        let badge_text = format!("{} · {}", call.transport_label, call.codec_name);
        f.styled_text(
            badge_rect,
            &badge_text,
            if call.kind.is_sip() {
                pal.sip_badge
            } else {
                pal.on_surface
            },
            text_style(12.0, 600, 1),
        );

        // Caller avatar circle
        let avatar = Rect {
            x: bounds.x + (bounds.width - 88.0) * 0.5,
            y: bounds.y + 76.0,
            width: 88.0,
            height: 88.0,
        };
        f.paint_rect(avatar, 44.0, pal.primary_container);
        let init: String = call
            .remote_display
            .chars()
            .filter(|c| c.is_alphanumeric())
            .take(2)
            .collect::<String>()
            .to_uppercase();
        f.styled_text(
            avatar,
            if init.is_empty() { "?" } else { &init },
            pal.on_primary_container,
            text_style(30.0, 700, 1),
        );

        // Caller name & URI
        f.styled_text(
            Rect {
                x: bounds.x + 20.0,
                y: bounds.y + 178.0,
                width: bounds.width - 40.0,
                height: 34.0,
            },
            &call.remote_display,
            pal.on_surface,
            text_style(26.0, 600, 1),
        );
        f.styled_text(
            Rect {
                x: bounds.x + 20.0,
                y: bounds.y + 214.0,
                width: bounds.width - 40.0,
                height: 22.0,
            },
            &call.remote_uri,
            pal.on_surface_variant,
            mono_style(12.5, 400, 1),
        );

        // Call state / duration
        let state_str = if call.on_hold {
            "On Hold".to_owned()
        } else {
            match call.state {
                InviteState::Incoming => "Incoming Call…".to_owned(),
                InviteState::Calling => "Calling…".to_owned(),
                InviteState::Early => "Ringing…".to_owned(),
                InviteState::Confirmed => {
                    let secs = call
                        .connected_at
                        .map(|c| (now - c).max(0.0) as u32)
                        .unwrap_or(0);
                    format_duration(secs)
                }
                _ => "Ending…".to_owned(),
            }
        };
        f.styled_text(
            Rect {
                x: bounds.x + 20.0,
                y: bounds.y + 244.0,
                width: bounds.width - 40.0,
                height: 26.0,
            },
            &state_str,
            pal.primary,
            mono_style(16.0, 600, 1),
        );

        // Live SIP RTP quality telemetry pill when connected
        if call.kind.is_sip() && call.state == InviteState::Confirmed {
            let mos = if call.quality.mos > 0.0 {
                call.quality.mos
            } else {
                4.3
            };
            let q_text = format!(
                "RTP · Jitter {:.1} ms · Loss {} · MOS {:.1}",
                call.quality.jitter_ms, call.quality.packets_lost, mos
            );
            f.styled_text(
                Rect {
                    x: bounds.x + 20.0,
                    y: bounds.y + 274.0,
                    width: bounds.width - 40.0,
                    height: 20.0,
                },
                &q_text,
                pal.on_surface_variant,
                mono_style(11.0, 500, 1),
            );
        }

        // Incoming Call: Answer / Decline buttons
        if call.state == InviteState::Incoming {
            let btn_y = bounds.y + bounds.height - 130.0;
            let decline_rect = Rect {
                x: bounds.x + 40.0,
                y: btn_y,
                width: 132.0,
                height: 58.0,
            };
            let r_dec = f.target(ID_DECLINE_BTN, decline_rect, "Decline", true, Role::Button);
            f.paint_rect(decline_rect, 29.0, pal.end_red);
            f.styled_text(decline_rect, "Decline", pal.on_end_red, text_style(15.0, 600, 1));
            if r_dec.clicked {
                action = PhoneAction::HangupCall {
                    call_id: call.call_id,
                    kind: call.kind,
                };
            }

            let ans_rect = Rect {
                x: bounds.x + bounds.width - 172.0,
                y: btn_y,
                width: 132.0,
                height: 58.0,
            };
            let r_ans = f.target(ID_ANSWER_BTN, ans_rect, "Answer", true, Role::Button);
            f.paint_rect(ans_rect, 29.0, pal.call_green);
            f.styled_text(ans_rect, "Answer", pal.on_call_green, text_style(15.0, 600, 1));
            if r_ans.clicked {
                action = PhoneAction::AnswerCall {
                    call_id: call.call_id,
                    kind: call.kind,
                };
            }
            return action;
        }

        // In-Call DTMF overlay or 2x2 action controls
        if call.show_dtmf_pad {
            let digits = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '*', '0', '#'];
            let pad_y = bounds.y + 310.0;
            let btn_w = 72.0;
            let btn_h = 48.0;
            let gap = 12.0;
            let start_x = bounds.x + (bounds.width - (btn_w * 3.0 + gap * 2.0)) * 0.5;
            for (idx, d) in digits.into_iter().enumerate() {
                let r_box = Rect {
                    x: start_x + (idx % 3) as f32 * (btn_w + gap),
                    y: pad_y + (idx / 3) as f32 * (btn_h + gap),
                    width: btn_w,
                    height: btn_h,
                };
                let mut buf = [0u8; 4];
                let s = d.encode_utf8(&mut buf);
                let resp = f.target(ID_DTMF_BASE + idx as u64, r_box, s, true, Role::Button);
                f.paint_rect(r_box, 24.0, pal.surface);
                f.state_layer(resp, 24.0, pal.primary);
                f.styled_text(r_box, s, pal.on_surface, text_style(20.0, 600, 1));
                if resp.clicked {
                    call.dtmf_sent.push(d);
                    action = PhoneAction::SendDtmf {
                        call_id: call.call_id,
                        kind: call.kind,
                        digit: d,
                    };
                }
            }
        } else {
            let controls = [
                (ID_INCALL_MUTE, "Mute", SystemIcon::Mic, call.muted),
                (ID_INCALL_KEYPAD, "Keypad", SystemIcon::AppsGrid, call.show_dtmf_pad),
                (ID_INCALL_SPEAKER, "Speaker", SystemIcon::Sound, call.speaker),
                (ID_INCALL_HOLD, "Hold", SystemIcon::Silent, call.on_hold),
            ];
            let grid_y = bounds.y + 340.0;
            let cell_w = 132.0;
            let cell_h = 74.0;
            let gap = 18.0;
            let start_x = bounds.x + (bounds.width - (cell_w * 2.0 + gap)) * 0.5;
            for (idx, (id, label, icon, active)) in controls.into_iter().enumerate() {
                let rect = Rect {
                    x: start_x + (idx % 2) as f32 * (cell_w + gap),
                    y: grid_y + (idx / 2) as f32 * (cell_h + gap),
                    width: cell_w,
                    height: cell_h,
                };
                let resp = f.target(id, rect, label, true, Role::Button);
                f.paint_rect(
                    rect,
                    20.0,
                    if active {
                        pal.primary_container
                    } else {
                        pal.surface
                    },
                );
                f.state_layer(resp, 20.0, pal.primary);
                let fg = if active {
                    pal.on_primary_container
                } else {
                    pal.on_surface
                };
                f.paint_system_icon(
                    Rect {
                        x: rect.x + (rect.width - 22.0) * 0.5,
                        y: rect.y + 14.0,
                        width: 22.0,
                        height: 22.0,
                    },
                    icon,
                    fg,
                );
                f.styled_text(
                    Rect {
                        x: rect.x,
                        y: rect.y + 42.0,
                        width: rect.width,
                        height: 20.0,
                    },
                    label,
                    fg,
                    text_style(13.0, 600, 1),
                );
                if resp.clicked {
                    match id {
                        ID_INCALL_MUTE => {
                            call.muted = !call.muted;
                            action = PhoneAction::SetMute {
                                call_id: call.call_id,
                                muted: call.muted,
                            };
                        }
                        ID_INCALL_KEYPAD => {
                            call.show_dtmf_pad = !call.show_dtmf_pad;
                        }
                        ID_INCALL_SPEAKER => {
                            call.speaker = !call.speaker;
                            action = PhoneAction::SetSpeaker {
                                call_id: call.call_id,
                                speaker: call.speaker,
                            };
                        }
                        ID_INCALL_HOLD => {
                            call.on_hold = !call.on_hold;
                            action = PhoneAction::SetHold {
                                call_id: call.call_id,
                                kind: call.kind,
                                on_hold: call.on_hold,
                            };
                        }
                        _ => {}
                    }
                }
            }
        }

        // End Call FAB
        let end_w = 160.0;
        let end_h = 58.0;
        let end_rect = Rect {
            x: bounds.x + (bounds.width - end_w) * 0.5,
            y: bounds.y + bounds.height - end_h - 32.0,
            width: end_w,
            height: end_h,
        };
        let r_end = f.target(ID_END_CALL_FAB, end_rect, "End Call", true, Role::Button);
        f.paint_rect(end_rect, 29.0, pal.end_red);
        f.state_layer(r_end, 29.0, Color(255, 255, 255, 255));
        f.styled_text(end_rect, "End Call", pal.on_end_red, text_style(16.0, 600, 1));
        if r_end.clicked {
            action = PhoneAction::HangupCall {
                call_id: call.call_id,
                kind: call.kind,
            };
        }

        action
    }

    /// JSON snapshot consumed by `tools/bhoo-web-debug` Live App State & `assertState`.
    #[cfg(target_arch = "wasm32")]
    pub fn debug_state_json(&self) -> String {
        let in_call = self.active_call.is_some();
        let muted = self.active_call.as_ref().is_some_and(|c| c.muted);
        let on_hold = self.active_call.as_ref().is_some_and(|c| c.on_hold);
        let speaker = self.active_call.as_ref().is_some_and(|c| c.speaker);
        let call_state = self
            .active_call
            .as_ref()
            .map(|c| format!("{:?}", c.state).to_ascii_lowercase())
            .unwrap_or_else(|| "idle".into());
        format!(
            "{{\"tab\":\"{}\",\"dialText\":\"{}\",\"activeLine\":\"{}\",\"inCall\":{},\"callState\":\"{}\",\"muted\":{},\"onHold\":{},\"speaker\":{},\"sipAccountCount\":{},\"historyCount\":{}}}",
            self.tab.slug(),
            json_escape(&self.dial_text),
            self.active_line.slug(),
            in_call,
            call_state,
            muted,
            on_hold,
            speaker,
            self.sip_accounts.len(),
            self.history.len()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::default_sip_account_config;

    #[test]
    fn phone_app_prefill_and_call_lifecycle() {
        let mut app = PhoneApp::default();
        let _ = app.apply_event(
            WorkerEvent::SipAccountAdded {
                account_id: 1,
                config: default_sip_account_config(),
                reg_state: RegState::Registered,
            },
            0.0,
        );
        app.prefill_uri("sip:alice@sip.spectre.foo");
        assert_eq!(app.dial_text, "sip:alice@sip.spectre.foo");
        assert_eq!(app.active_line, CallKind::Sip(1));

        let _ = app.apply_event(
            WorkerEvent::OutgoingCallStarted {
                call_id: 7,
                kind: CallKind::Sip(1),
                target: "sip:alice@sip.spectre.foo".into(),
                display: "Alice".into(),
                transport_label: "SIP · UDP".into(),
            },
            1.0,
        );
        assert!(app.active_call.is_some());
        let _ = app.apply_event(
            WorkerEvent::CallStateChanged {
                call_id: 7,
                state: InviteState::Confirmed,
                reason: "OK".into(),
            },
            2.0,
        );
        assert_eq!(app.active_call.as_ref().unwrap().state, InviteState::Confirmed);
        let _ = app.apply_event(
            WorkerEvent::CallStateChanged {
                call_id: 7,
                state: InviteState::Disconnected,
                reason: "Ended".into(),
            },
            12.0,
        );
        assert!(app.active_call.is_none());
        assert_eq!(app.history[0].duration_secs, 10);
    }
}
