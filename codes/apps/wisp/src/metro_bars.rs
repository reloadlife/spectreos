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
        let light = !self.sys.dark_theme;
        let ink = if light {
            metro::BLACK
        } else {
            Color(197, 200, 198, 255)
        };
        ui.fill(
            bar,
            if light {
                Color(198, 203, 199, 255)
            } else {
                metro::BLACK
            },
        );

        // Keep libbhoo's WP8 back/search placement and full-width hit regions.
        let y = bar.y + bar.height * 0.5;
        let back = bar.x + bar.width * 0.2;
        ui.line([back - 9., y], [back + 10., y], 1.2, ink);
        for sign in [-1., 1.] {
            ui.line([back - 9., y], [back - 0.4, y + sign * 8.6], 1.2, ink);
        }
        ui.image(
            metro::center(bar, 24.),
            settings::spectre_ghost(light).clone(),
        );
        let search = bar.x + bar.width * 374. / 450.;
        ui.commands.push(bhoo::DrawCommand::Outline {
            bounds: metro::rect(search - 6.3, y - 9.5, 12.6, 12.6),
            radius: 6.3,
            width: 1.2,
            color: ink,
        });
        ui.line([search - 4.4, y + 1.2], [search - 12.8, y + 9.6], 1.45, ink);
        let width = bar.width / 3.;
        for (i, (name, action)) in [
            ("Back", Key::Back),
            ("Start", Key::Start),
            ("Search", Key::Search),
        ]
        .into_iter()
        .enumerate()
        {
            ui.target(
                metro::rect(bar.x + i as f32 * width, bar.y, width, bar.height),
                name,
                action,
            );
        }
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
