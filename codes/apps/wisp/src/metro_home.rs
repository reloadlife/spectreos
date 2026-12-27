use super::*;
use bhoo::systems::metro::{self, Phone, Span, Symbol, motion, motion::Background, wp8};

const TILE_ID: u64 = LAUNCHER_ID + 30_000;

pub(super) struct StartLayout {
    pub(super) apps: Vec<(HomeApp, Rect, Span)>,
    notifications: Rect,
    all_apps: Rect,
    limit: f32,
}

fn face(app: &HomeApp, clock: ClockReading) -> Option<wp8::TileFace<'static>> {
    use chrono::Datelike;
    let HomeApp::Builtin(id) = app else {
        return None;
    };
    Some(wp8::TileFace::Icon(match id {
        AppId::Phone => Symbol::Handset,
        AppId::Settings => Symbol::Icon(SysIcon::Settings),
        AppId::Camera => Symbol::Icon(SysIcon::Camera),
        AppId::Contacts => Symbol::Icon(SysIcon::Accounts),
        AppId::Browser => Symbol::Icon(SysIcon::Language),
        AppId::Files => Symbol::Explorer,
        AppId::Clock => Symbol::Icon(SysIcon::Alarm),
        AppId::Music => Symbol::Icon(SysIcon::MusicNote),
        AppId::Recorder => Symbol::Icon(SysIcon::Mic),
        AppId::FDroid => Symbol::Bitmap(wp8::store_bag),
        AppId::Calendar => return Some(wp8::TileFace::Calendar(clock.0.day())),
        AppId::Gmail => return Some(wp8::TileFace::Mail),
        _ => return None,
    }))
}

impl<E: EmbeddedApps> LauncherDemo<E> {
    pub(super) fn start_layout(&self, phone: Rect, status: f32, nav: f32) -> StartLayout {
        let width = (phone.width - 24.).clamp(0., 620.);
        let x = phone.x + (phone.width - width) * 0.5;
        let y = phone.y + status + 8.;
        let bottom = phone.y + phone.height - nav;
        let grid = wp8::StartGrid {
            area: metro::rect(x, y, width, (bottom - y).max(0.)),
            gap: 6.,
        };
        let mut apps = Vec::new();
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
        // A fresh device has fewer pinned apps than the demo. Fill the first
        // group with available phone utilities without changing the Android grid.
        for id in [
            AppId::Phone,
            AppId::Camera,
            AppId::Clock,
            AppId::Files,
            AppId::Calculator,
        ] {
            let item = HomeApp::Builtin(id);
            if apps.len() < 8 && !self.is_app_hidden(id) && !apps.contains(&item) {
                apps.push(item);
            }
        }
        let settings = HomeApp::Builtin(AppId::Settings);
        let calendar = HomeApp::Builtin(AppId::Calendar);
        apps.retain(|app| *app != settings && *app != calendar);

        // A 2×2 block holds four small apps or one square. Give the
        // remaining apps full faces instead of leaving a partial block.
        let small = apps.len() / 4 * 4;
        let blocks = small / 4 + apps.len() - small;
        let mut spans = vec![Span::Small; small];
        spans.resize(apps.len(), Span::Square);
        if blocks % 2 == 1 && apps.len() > small {
            *spans.last_mut().unwrap() = Span::Wide;
        }
        let slot = small.min(4);
        apps.insert(slot, settings);
        spans.insert(slot, Span::Square);
        if !self.is_app_hidden(AppId::Calendar) {
            apps.push(calendar);
            spans.push(Span::Wide);
        }
        let mut cells = grid.pack(std::iter::once(Span::Square).chain(spans.iter().copied()));
        let end = cells.iter().map(|r| r.y + r.height).fold(y, f32::max);
        let limit = (end + 66. - bottom).max(0.);
        let offset = self.start_scroll.clamp(0., limit);
        for cell in &mut cells {
            cell.y -= offset;
        }
        StartLayout {
            notifications: cells[0],
            apps: apps
                .into_iter()
                .zip(cells.into_iter().skip(1))
                .zip(spans)
                .map(|((app, rect), span)| (app, rect, span))
                .collect(),
            all_apps: metro::rect(x + width - 140., end + 6. - offset, 140., 52.),
            limit,
        }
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
        let background = self.sys.start_background;
        let light = !self.sys.dark_theme && background != Background::FullScreen;
        let backdrop = if light { metro::WHITE } else { metro::BLACK };
        let ink = if light { metro::BLACK } else { metro::WHITE };
        let tile_color = match background {
            Background::FullScreen => motion::PICTURE_TINT,
            Background::Tiles => Color(0, 0, 0, 68),
            Background::Accent => metro::BLUE,
        };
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
        let mut layout = self.start_layout(phone, status, nav);
        let limit = layout.limit;
        self.last_scroll_max[ScrollTarget::Start as usize] = limit;
        self.start_scroll = self.start_scroll.clamp(0., limit);
        if allow_input && f.scroll_y(view) != 0. {
            self.start_scroll = (self.start_scroll + f.scroll_y(view)).clamp(0., limit);
            layout = self.start_layout(phone, status, nav);
        }
        let picture = Rect {
            y: phone.y - motion::picture_travel(self.start_scroll, limit),
            height: phone.height + motion::picture_travel(limit, limit),
            ..phone
        };
        if background == Background::FullScreen {
            f.within(phone, |f| self.paint_home_wallpaper(f, picture, now));
            f.paint_rect(phone, 0., Color(0, 0, 0, 64));
        } else {
            f.paint_rect(phone, 0., backdrop);
        }
        if drawer > 0.0 {
            f.push_layer(phone, 1.0 - drawer);
        }
        f.within(view, |f| {
            f.without_input(!allow_input, |f| {
                let mut ui = Phone::<()>::new(tile_color);
                let notifications_rect = layout.notifications;
                let all_apps_rect = layout.all_apps;
                let visible = |r: Rect| r.y < view.y + view.height && r.y + r.height > view.y;
                let notifications = self
                    .notifications
                    .iter()
                    .filter(|item| !item.snoozed && !item.dismissing && !item.ongoing);
                let count = notifications.clone().count();
                let latest = notifications
                    .max_by(|a, b| a.arrived_at.total_cmp(&b.arrived_at))
                    .map(|item| item.app.as_str());
                let frame = self.metro_notification_cycle.flip81(
                    now * 1000.0,
                    allow_input && animate && visible(notifications_rect),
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
                    let r = notifications_rect;
                    ui.symbol(
                        metro::rect(
                            r.x + r.width * 0.5 - if count > 0 { 44. } else { 28. },
                            r.y + r.height * 0.5 - 28.,
                            56.,
                            56.,
                        ),
                        Symbol::Icon(SysIcon::Bell),
                        metro::WHITE,
                    );
                    if count > 0 {
                        ui.text(
                            metro::rect(
                                r.x + r.width * 0.5 + 14.,
                                r.y + r.height * 0.5 - 26.,
                                r.width * 0.5 - 18.,
                                52.,
                            ),
                            &if count > 99 {
                                "99+".into()
                            } else {
                                count.to_string()
                            },
                            32.,
                            metro::WHITE,
                            0,
                        );
                    }
                    ui.text(
                        metro::rect(r.x + 8., r.y + r.height - 27., r.width - 16., 24.),
                        label,
                        14.,
                        metro::WHITE,
                        0,
                    );
                });
                let draw = |f: &mut Frame<'_>| {
                    if background == Background::Tiles {
                        f.within(notifications_rect, |f| {
                            self.wallpapers
                                .home
                                .paint(f, picture, self.sys.wallpaper_idx)
                        });
                    }
                    f.replay_paint(&ui.commands);
                };
                let angle = turn(notifications_rect, false);
                if angle > 0. {
                    super::metro_launch::project(
                        f,
                        wp8::LaunchPlane::tile(view, angle),
                        notifications_rect,
                        draw,
                    );
                } else {
                    draw(f);
                }
                ui.begin_frame(tile_color);
                ui.text(
                    Rect {
                        width: 100.,
                        ..all_apps_rect
                    },
                    "All apps",
                    19.,
                    ink,
                    2,
                );
                ui.symbol(
                    metro::center(
                        Rect {
                            x: all_apps_rect.x + 104.,
                            width: 36.,
                            ..all_apps_rect
                        },
                        30.,
                    ),
                    Symbol::Icon(SysIcon::ChevronRight),
                    ink,
                );
                let angle = turn(all_apps_rect, false);
                if angle > 0. {
                    super::metro_launch::project(
                        f,
                        wp8::LaunchPlane::tile(view, angle),
                        all_apps_rect,
                        |f| f.replay_paint(&ui.commands),
                    );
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

                for (index, (app, rect, span)) in layout.apps.into_iter().enumerate() {
                    if !visible(rect) {
                        continue;
                    }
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
                    if background == Background::Tiles {
                        f.within(rect, |f| {
                            self.wallpapers
                                .home
                                .paint(f, picture, self.sys.wallpaper_idx)
                        });
                    }
                    f.paint_rect(rect, 0.0, tile_color);
                    ui.begin_frame(tile_color);
                    if app == HomeApp::Builtin(AppId::Calendar) {
                        ui.text(
                            metro::rect(rect.x + 10., rect.y + 8., rect.width - 20., 42.),
                            &self.clock.0.format("%A").to_string(),
                            30.,
                            metro::WHITE,
                            0,
                        );
                    }
                    let tile = face(&app, self.clock);
                    if tile.is_none() {
                        let area = metro::center(rect, (rect.width * 0.76).min(112.));
                        if let HomeApp::Builtin(id) = &app {
                            f.paint_image(
                                area,
                                &icons::start_glyph(*id),
                                bhoo::ImageFit::Cover,
                                0.,
                            );
                        } else {
                            self.paint_home_shortcut(f, area, &app, &palette);
                        }
                    }
                    tile.unwrap_or(wp8::TileFace::Icon(Symbol::None))
                        .paint(&mut ui, rect, span, tile_color, &name);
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
            })
        });
        if drawer > 0.0 {
            f.pop_layer();
        }
        if alpha < 1.0 {
            f.pop_layer();
        }
    }
}
