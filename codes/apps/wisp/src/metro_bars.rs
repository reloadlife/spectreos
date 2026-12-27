use super::*;
use bhoo::systems::metro::{self, Phone};
use chrono::Timelike;

#[derive(Clone, Copy)]
enum Key {
    Back,
    Start,
    Search,
}

impl<E: EmbeddedApps> LauncherDemo<E> {
    pub(super) fn metro_status(&self, f: &mut Frame<'_>, bar: Rect, light_ink: bool) {
        let mut ui = Phone::new(metro::BLUE);
        let minutes = (self.clock.0.hour() * 60 + self.clock.0.minute()) as u16;
        ui.status_strip_theme(
            bar.width,
            minutes,
            self.sys.battery_level as f32 / 100.,
            true,
            !light_ink,
            (),
        );
        f.push_transform(
            [0.; 2],
            [bar.x, bar.y + (bar.height - 27.) / 2.],
            [1.; 2],
            0.,
        );
        f.replay_paint(&ui.commands);
        f.pop_transform();
    }

    pub(super) fn metro_navigation(&mut self, f: &mut Frame<'_>, bar: Rect, now: f64) {
        let mut ui = Phone::new(metro::BLUE);
        ui.navigation_bar_theme(
            bar,
            [Key::Back, Key::Start, Key::Search],
            !self.sys.dark_theme,
        );
        f.replay_paint(&ui.commands);
        for (i, key) in ui.targets.iter().enumerate() {
            let response = f.target(
                SHELL_ID + 33 + i as u64,
                key.bounds,
                &key.label,
                true,
                Role::Button,
            );
            if response.pressed {
                f.paint_rect(key.bounds, 0., metro::BLUE.opacity(0.35));
                if matches!(key.action, Key::Back) && !self.long_press_fired {
                    let deadline = self.press_time + metro::tasks::HOLD_MS / 1000.;
                    if now >= deadline {
                        self.long_press_fired = true;
                        self.open_overview(now);
                    } else {
                        f.wake_at(deadline);
                    }
                }
            }
            if !response.clicked || self.long_press_fired {
                continue;
            }
            self.trigger_haptic(services::HapticEffect::Click);
            match key.action {
                Key::Back => self.go_back(now),
                Key::Start => self.go_home(now),
                Key::Search => {
                    self.go_home(now);
                    self.app_transition = AppTransition::None;
                    self.drawer_open = true;
                    self.drawer_scroll = 0.;
                    self.drawer_search.clear();
                    self.drawer_anim.set(1., now, 0.28, 0.22);
                    self.open_ime_for(ID_DRAWER_SEARCH);
                    f.request_focus(ID_DRAWER_SEARCH);
                }
            }
        }
    }
}
