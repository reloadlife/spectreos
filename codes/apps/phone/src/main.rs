//! Standalone SpectreOS Phone Wayland application (`spectre-phone`).
//!
//! Launches natively inside Wisp (or any Wayland compositor) with `app_id = "org.spectreos.Phone"`,
//! handles `tel:` / `sip:` / `sips:` URI launch arguments, runs the `spectre-telephony` SIP stack and
//! ModemManager cellular bridge on a background worker thread, and syncs dark/light theme with Wisp.

use bhoo::window::{self, FrameAction, WindowOptions};
use spectre_phone::worker::{PhoneWorker, read_wisp_dark_theme};
use spectre_phone::{PhoneAction, PhoneApp};
use std::process::{Command, Stdio};

fn send_freedesktop_notification(title: &str, body: &str) {
    let _ = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.Notifications",
            "--object-path",
            "/org/freedesktop/Notifications",
            "--method",
            "org.freedesktop.Notifications.Notify",
            "Phone",
            "0",
            "org.spectreos.Phone",
            title,
            body,
            "['default', 'Open Phone']",
            "{'urgency': <byte 2>, 'desktop-entry': <'org.spectreos.Phone'>}",
            "10000",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut initial_uri: Option<String> = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("spectre-phone [tel:<number> | sip:<user@host> | sips:<user@host>]");
                return Ok(());
            }
            other if !other.starts_with('-') => {
                initial_uri = Some(other.to_owned());
            }
            _ => {}
        }
    }

    let worker = PhoneWorker::spawn();
    let mut app = PhoneApp::default();
    if let Some(uri) = initial_uri {
        app.prefill_uri(&uri);
    }

    let mut dark = read_wisp_dark_theme();
    let mut last_theme_poll = -10.0_f64;

    window::run(
        WindowOptions {
            title: "Phone".into(),
            app_id: Some("org.spectreos.Phone".into()),
            size: [400, 765],
            decorations: false,
            capture: std::env::var_os("BHOO_CAPTURE").map(Into::into),
            ..WindowOptions::default()
        },
        move |f| {
            let now = f.time();
            if now - last_theme_poll >= 1.5 {
                last_theme_poll = now;
                dark = read_wisp_dark_theme();
            }

            let mut got_event = false;
            while let Some(ev) = worker.try_recv() {
                got_event = true;
                let follow = app.apply_event(ev, now);
                if let PhoneAction::Notify { title, body } = follow {
                    send_freedesktop_notification(&title, &body);
                } else {
                    worker.send(follow);
                }
            }

            let action = app.show(f, dark);
            let acted = !matches!(action, PhoneAction::None);
            match action {
                PhoneAction::None => {}
                PhoneAction::Notify { title, body } => send_freedesktop_notification(&title, &body),
                other => worker.send(other),
            }

            if app.needs_tick() {
                f.wake_at(now + 0.25);
            }

            if got_event || acted {
                FrameAction::Redraw
            } else {
                FrameAction::Wait
            }
        },
    )
}
