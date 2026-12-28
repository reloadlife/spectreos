use bhoo::{Input, PointerKind, Rect, Ui};
use spectre_settings::{
    DeviceRuntimeInfo, SettingsApp, SettingsHostContext, SettingsPage, ShellStyle, SystemState,
};

#[test]
fn collapsed_search_owns_taps_over_scrolled_rows() {
    let bounds = Rect {
        x: 0.,
        y: 0.,
        width: 400.,
        height: 777.,
    };
    let device = DeviceRuntimeInfo::default();
    let ctx = SettingsHostContext {
        clock: "10:00",
        date: "",
        apps: &[],
        active_notif_count: 0,
        history: &[],
        device: &device,
        paint_app_icon: None,
        foreground: false,
    };

    // The first row spans y=30..104 after scrolling. The pinned search bar covers y=10..62.
    for (y, expected_page) in [(36., SettingsPage::Search), (80., SettingsPage::Network)] {
        let mut ui = Ui::default();
        let mut app = SettingsApp::default();
        let mut sys = SystemState::default();
        sys.shell_style = ShellStyle::Android;
        for input in [
            Input {
                pointer: Some([200., 300.]),
                scroll: [0., 130.],
                ..Input::default()
            },
            Input {
                time: 0.1,
                pointer: Some([200., y]),
                pointer_kind: PointerKind::Touch,
                touch_count: 1,
                pressed: true,
                ..Input::default()
            },
            Input {
                time: 0.2,
                pointer: Some([200., y]),
                pointer_kind: PointerKind::Touch,
                released: true,
                ..Input::default()
            },
        ] {
            ui.frame(input, bounds, 0., |f| {
                app.show(
                    f,
                    bounds,
                    0x4C04_0000_0000_0000,
                    &mut sys,
                    input.pointer,
                    &ctx,
                );
            });
        }
        assert_eq!(app.current_page(), expected_page);
    }
}
