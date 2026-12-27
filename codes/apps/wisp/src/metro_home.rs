use super::*;
use bhoo::systems::metro::{self, Phone, Span, motion, wp8};

const TILE_ID: u64 = LAUNCHER_ID + 30_000;

impl<E: EmbeddedApps> LauncherDemo<E> {
    pub(super) fn metro_tiles(&self, phone: Rect, status: f32, nav: f32) -> Vec<(HomeApp, Rect)> {
        let width = (phone.width - 32.0).clamp(0.0, 620.0);
        let x = phone.x + (phone.width - width) * 0.5;
        let y = phone.y + status + 112.0;
        let bottom = phone.y + phone.height - nav - 12.0;
        let grid = wp8::StartGrid {
            area: metro::rect(x, y, width, (bottom - y).max(0.)),
            gap: 8.,
        };
        let mut apps = vec![HomeApp::Builtin(AppId::Settings)];
        for app in self
            .home_dock
            .iter()
            .flatten()
            .chain(self.home_icons.iter().map(|(_, _, app)| app))
        {
            for shortcut in match app {
                HomeApp::Folder(items) => items.as_slice(),
                _ => std::slice::from_ref(app),
            } {
                let available = match shortcut {
                    HomeApp::Builtin(app) => !self.is_app_hidden(*app),
                    HomeApp::Desktop(id) => self.desktop_shortcut_index(id).is_some(),
                    HomeApp::Folder(_) => false,
                };
                if available && !apps.contains(shortcut) {
                    apps.push(shortcut.clone());
                }
            }
        }
        let cells = grid.pack(apps.iter().enumerate().map(|(index, _)| {
            if index == 0 || index % 5 == 0 {
                Span::Square
            } else {
                Span::Small
            }
        }));
        apps.into_iter()
            .zip(cells)
            .filter_map(|(app, mut cell)| {
                cell.height = cell.height.min(bottom - cell.y);
                (cell.height >= 48. && cell.width >= 32.).then_some((app, cell))
            })
            .collect()
    }

    pub(super) fn render_metro_home(
        &mut self,
        f: &mut Frame<'_>,
        phone: Rect,
        status: f32,
        nav: f32,
        now: f64,
        alpha: f32,
    ) {
        let palette = self.sys.palette();
        let backdrop = metro::BLACK;
        let tile_color = metro::BLUE;
        let width = (phone.width - 32.0).clamp(0.0, 620.0);
        let x = phone.x + (phone.width - width) * 0.5;
        let y = phone.y + status;
        let allow_input = self.mode == ShellMode::Home
            && !self.drawer_open
            && self.drawer_anim.value < 0.05
            && !self.notification_shade_visible()
            && self.freeform.is_none()
            && !self.lockscreen.locked
            && matches!(self.app_transition, AppTransition::None);
        let animate = !f.reduced_motion() && self.sys.anim_scale() > 0.01;
        let (age, returning) = match self.app_transition {
            AppTransition::Opening { start, .. } | AppTransition::OpeningDesktop { start, .. } => (
                Some((now - start) as f32 * 1000.0 / self.sys.anim_scale().max(0.01)),
                false,
            ),
            AppTransition::Closing {
                start, duration, ..
            }
            | AppTransition::ClosingDesktop {
                start, duration, ..
            } => (
                Some(((now - start) / duration).clamp(0.0, 1.0) as f32 * wp8::RETURN_END),
                true,
            ),
            AppTransition::None => (None, false),
        };
        let view = metro::rect(
            phone.x,
            y,
            phone.width,
            (phone.height - status - nav).max(1.),
        );
        let settings = matches!(
            self.app_transition,
            AppTransition::Opening {
                app: AppId::Settings,
                ..
            }
        );
        let turn = |cell, selected| match age {
            Some(ms) if animate && returning => wp8::arrival(ms, view, cell),
            Some(ms) if animate && settings => wp8::departure81(ms, view, cell, selected),
            Some(ms) if animate => wp8::departure(ms, view, cell, selected),
            _ => 0.,
        };
        let drawer = self.drawer_anim.value.clamp(0.0, 1.0);
        if alpha < 1.0 {
            f.push_layer(phone, alpha);
        }
        f.paint_rect(phone, 0.0, backdrop);
        if drawer > 0.0 {
            f.push_layer(phone, 1.0 - drawer);
        }
        f.without_input(!allow_input, |f| {
            let mut ui = Phone::<()>::new(tile_color);
            ui.text(
                metro::rect(x, y + 2.0, width, 36.0),
                "Start",
                30.0,
                metro::WHITE,
                0,
            );

            let notifications = self
                .notifications
                .iter()
                .filter(|item| !item.snoozed && !item.dismissing && !item.ongoing);
            let count = notifications.clone().count();
            let latest = notifications
                .max_by(|a, b| a.arrived_at.total_cmp(&b.arrived_at))
                .map(|item| item.app.as_str());
            let notifications_rect = metro::rect(x, y + 42.0, (width - 8.0) * 0.58, 60.0);
            let all_apps_rect = metro::rect(
                notifications_rect.x + notifications_rect.width + 8.0,
                notifications_rect.y,
                width - notifications_rect.width - 8.0,
                60.0,
            );
            let frame = self.metro_notification_cycle.flip81(
                now * 1000.0,
                allow_input && animate,
                if latest.is_some() && animate { 2 } else { 1 },
                6000.0,
            );
            if frame.moving {
                f.continuous(notifications_rect);
            }
            if let Some(delay) = frame.wake_after {
                f.wake_at(now + delay / 1000.0);
            }
            ui.flip_tile81(notifications_rect, frame, |ui, face| {
                ui.fill(notifications_rect, tile_color);
                let label = if face == 0 {
                    "Notifications"
                } else {
                    latest.unwrap_or("Notifications")
                };
                ui.text(
                    metro::rect(
                        x + 10.0,
                        notifications_rect.y + 11.0,
                        (notifications_rect.width - 20.0).max(0.0),
                        22.0,
                    ),
                    label,
                    15.0,
                    metro::WHITE,
                    0,
                );
                if count > 0 {
                    ui.text(
                        metro::rect(x + 10.0, notifications_rect.y + 34.0, 36.0, 18.0),
                        &if count > 99 {
                            "99+".into()
                        } else {
                            count.to_string()
                        },
                        12.0,
                        metro::WHITE,
                        0,
                    );
                }
            });
            ui.button(all_apps_rect, "All apps", ());
            let header = metro::rect(x, y, width, 108.);
            let angle = turn(header, false);
            if angle > 0. {
                super::metro_launch::project(f, wp8::LaunchPlane::tile(view, angle), header, |f| {
                    f.replay_paint(&ui.commands)
                });
            } else {
                f.replay_paint(&ui.commands);
            }
            if f.target(
                TILE_ID,
                notifications_rect,
                "Notifications",
                true,
                Role::Button,
            )
            .clicked
            {
                self.settle_shade(1, now);
            }
            if f.target(TILE_ID + 1, all_apps_rect, "All apps", true, Role::Button)
                .clicked
            {
                self.drawer_open = true;
                self.drawer_anim.set(1.0, now, 0.32, 0.22);
            }

            for (index, (app, rect)) in self.metro_tiles(phone, status, nav).into_iter().enumerate()
            {
                let selected = match self.app_transition {
                    AppTransition::Opening { app: id, .. } => app == HomeApp::Builtin(id),
                    AppTransition::OpeningDesktop { origin, .. } => origin == rect,
                    _ => false,
                };
                let name = self.home_shortcut_name(&app).to_owned();
                let response =
                    f.target(TILE_ID + 2 + index as u64, rect, &name, true, Role::Button);
                let angle = turn(rect, selected);
                if angle >= 1. {
                    continue;
                }
                let pressed = animate && response.pressed && age.is_none();
                if angle > 0. || pressed {
                    ui.begin_frame(tile_color);
                    if pressed {
                        ui.begin_pose(rect, motion::tile_press(1.));
                    } else {
                        wp8::LaunchPlane::tile(view, angle).begin(&mut ui, rect);
                    }
                    f.replay_paint(&ui.commands);
                }
                f.paint_rect(rect, 0.0, tile_color);
                let size = (rect.height * 0.40).min(rect.width * 0.44).min(42.0);
                let icon_area = Rect {
                    height: (rect.height - 19.0).max(0.0),
                    ..rect
                };
                self.paint_home_shortcut(f, metro::center(icon_area, size), &app, &palette);
                ui.begin_frame(tile_color);
                ui.text(
                    metro::rect(
                        rect.x + 7.0,
                        rect.y + rect.height - 20.0,
                        rect.width - 14.0,
                        18.0,
                    ),
                    &name,
                    12.0,
                    metro::WHITE,
                    0,
                );
                f.replay_paint(&ui.commands);
                if angle > 0. || pressed {
                    f.pop_layer();
                    f.pop_transform();
                }
                if response.clicked {
                    match app {
                        HomeApp::Builtin(app) => self.open_app_from(
                            app,
                            Some(rect),
                            true,
                            false,
                            self.sys.themed_icons,
                            now,
                        ),
                        HomeApp::Desktop(id) => {
                            if let Some(index) = self.desktop_shortcut_index(&id) {
                                self.open_desktop_app_from(index, None, Some(rect), false, now);
                            }
                        }
                        HomeApp::Folder(_) => {}
                    }
                }
            }
        });
        if drawer > 0.0 {
            f.pop_layer();
        }
        if alpha < 1.0 {
            f.pop_layer();
        }
    }
}
