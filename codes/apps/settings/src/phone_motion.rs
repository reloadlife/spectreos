//! WP8.1 Settings uses one clock for the heading, controls, and return wave.
use bhoo::systems::metro::{BLACK, Phone, wp8};
use bhoo::{Frame, Rect};

pub(super) const LIST_MS: f32 = wp8::END81 - wp8::START81;
const CONTROL_DELAY: f32 = 55.;

/// The shell supplies the list clock on launch. Internal page changes use
/// the same clock, compressed to the library's Settings navigation duration.
pub(super) fn turn<T>(
    f: &mut Frame<'_>,
    area: Rect,
    elapsed: Option<f32>,
    paint: impl FnOnce(&mut Frame<'_>) -> T,
) -> T {
    let Some(ms) = elapsed.filter(|&ms| ms < wp8::ENTRY81) else {
        return paint(f);
    };
    let mut ui = Phone::<()>::new(BLACK);
    wp8::LaunchPlane::tile(area, wp8::turn81(ms.max(0.))).begin(&mut ui, area);
    f.replay_paint(&ui.commands);
    let result = paint(f);
    f.pop_layer();
    f.pop_transform();
    result
}

pub(super) fn controls(
    f: &mut Frame<'_>,
    area: Rect,
    elapsed: Option<f32>,
    paint: impl FnOnce(&mut Frame<'_>),
) {
    turn(f, area, elapsed.map(|ms| ms - CONTROL_DELAY), |f| {
        f.within(area, paint);
    });
}

#[cfg(test)]
mod tests {
    use crate::{
        DefaultAppRole, DeviceRuntimeInfo, SettingsApp, SettingsHostContext, SettingsPage::*,
        ShellStyle, SystemState,
    };
    use bhoo::{DrawCommand, Input, Ui};

    #[test]
    fn phone_pages_turn_on_entry_and_back() {
        let pages = [
            Search,
            Network,
            Internet,
            WifiDetails("Test".into()),
            SavedWifiNetworks,
            WifiPreferences,
            WifiPassword("Test".into()),
            Connected,
            Apps,
            DefaultApps,
            DefaultAppPicker(DefaultAppRole::Browser),
            Shiraz,
            AppInfo(0),
            Notifications,
            NotificationHistory,
            Battery,
            Storage,
            SystemMonitor,
            Sound,
            Display,
            EmojiFont,
            EmojiFontBrowser,
            Accessibility,
            Security,
            ScreenLock,
            Fingerprint,
            Privacy,
            Location,
            Safety,
            Accounts,
            System,
            LanguagesInput,
            DateTime,
            TimeZoneRegion("Europe".into()),
            Gestures,
            Navigation,
            RecentsAnimation,
            LineageButtons,
            LineageStatusBar,
            DevOptions,
            About,
        ];
        let ctx = SettingsHostContext {
            clock: "12:00",
            date: "Sunday",
            apps: &[],
            active_notif_count: 0,
            history: &[],
            device: &DeviceRuntimeInfo::default(),
            paint_app_icon: None,
            foreground: false,
        };
        let mut sys = SystemState::default();
        sys.shell_style = ShellStyle::WindowsPhone;
        sys.anim_scale_idx = 2;
        let bounds = bhoo::systems::metro::rect(0., 0., 411., 772.);
        let mut ui = Ui::default();
        let mut app = SettingsApp::default();
        let mut turns = |app: &mut SettingsApp, time| {
            let frame = ui.frame(
                Input {
                    time,
                    ..Default::default()
                },
                bounds,
                0.,
                |f| {
                    app.show(f, bounds, 0x1000, &mut sys, None, &ctx);
                },
            );
            frame
                .iter()
                .any(|cmd| matches!(cmd, DrawCommand::PushProjective { .. }))
        };
        for (i, page) in pages.into_iter().enumerate() {
            let t = i as f64;
            app.navigate(page.clone(), t);
            assert!(turns(&mut app, t + 0.1), "enter {page:?}");
            assert!(!turns(&mut app, t + 0.4), "settle {page:?}");
            assert!(app.go_back(t + 0.5), "leave {page:?}");
            assert!(turns(&mut app, t + 0.6), "return from {page:?}");
            assert!(!turns(&mut app, t + 0.9));
            assert_eq!(app.current_page(), Home);
        }
    }
}
