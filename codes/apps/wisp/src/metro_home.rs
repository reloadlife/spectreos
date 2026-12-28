use super::*;
use bhoo::systems::metro::{self, Phone, Span, Symbol, edit, motion, motion::Background, wp8};

const TILE_ID: u64 = LAUNCHER_ID + 30_000;

pub(super) struct StartLayout {
    pub(super) apps: Vec<(HomeApp, Rect, Span)>,
    pub(super) all_apps: Rect,
    pub(super) groups: Vec<String>,
    pub(super) pitch: f32,
    pub(super) selected_page: Option<usize>,
    pub(super) limit: f32,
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
        let grid = super::metro_edit::grid(phone);
        let width = grid.width;
        let x = phone.x + (phone.width - width) * 0.5;
        let y = phone.y + status + 8.;
        let bottom = phone.y + phone.height - nav;
        let pins = self.start_pins();
        if self.style().grouped_start() {
            let view = metro::rect(
                phone.x,
                y - 8.,
                phone.width,
                (phone.height - status - nav).max(1.),
            );
            return self.grouped_layout(view, pins);
        }
        let classic = self.style().start_grid == settings::StartGrid::Wp8;
        let positions = if classic {
            Vec::new()
        } else {
            self.start_editor.positions(&pins)
        };
        let (apps, spans): (Vec<_>, Vec<_>) = pins.into_iter().unzip();
        let mut cells = if classic {
            wp8::StartGrid {
                area: metro::rect(x, y, width, (bottom - y).max(0.)),
                gap: 6.,
            }
            .pack(spans.iter().copied())
        } else {
            positions
                .iter()
                .zip(&spans)
                .map(|(&[col, row], &span)| {
                    let mut r = grid.at(col, row, span);
                    r.x += x;
                    r.y += y;
                    r
                })
                .collect()
        };
        let end = cells.iter().map(|r| r.y + r.height).fold(y, f32::max);
        let limit = (end + 66. - bottom).max(0.);
        let offset = self.start_scroll.clamp(0., limit);
        for cell in &mut cells {
            cell.y -= offset;
        }
        if let Some((preview, half, at)) = &self.start_editor.strip {
            let t = if self.sys.anim_scale() <= 0.01 {
                1.
            } else {
                edit::OPEN_STRIP.sample(
                    (((self.last_frame_time - at) * 1000.) as f32
                        / self.sys.anim_scale()
                        / edit::INSERT_MS)
                        .clamp(0., 1.),
                )
            };
            for (index, ((app, cell), &[_, row])) in
                apps.iter().zip(&mut cells).zip(&positions).enumerate()
            {
                let i = self
                    .start_editor
                    .layout(settings::StartGrid::Free)
                    .and_then(|pins| pins.iter().position(|(a, _)| a == app))
                    .unwrap_or(index);
                if let Some(next) = preview.get(i) {
                    cell.y += if next[1] > row { *half * t } else { -*half * t };
                }
            }
        }
        StartLayout {
            apps: apps
                .into_iter()
                .zip(cells)
                .zip(spans)
                .map(|((app, rect), span)| (app, rect, span))
                .collect(),
            groups: Vec::new(),
            pitch: 0.,
            selected_page: None,
            all_apps: metro::rect(x + width - 52., end + 6. - offset, 52., 52.),
            limit,
        }
    }

    pub(super) fn start_pins(&self) -> Vec<(HomeApp, Span)> {
        if let Some(pins) = self.start_editor.layout(self.style().start_grid) {
            return pins
                .iter()
                .filter(|(app, _)| match app {
                    HomeApp::Builtin(id) => !self.is_app_hidden(*id),
                    HomeApp::Desktop(id) => self.desktop_shortcut_index(id).is_some(),
                    HomeApp::Folder(_) => false,
                })
                .cloned()
                .collect();
        }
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

        apps.insert(apps.len().min(5), settings);
        if !self.is_app_hidden(AppId::Calendar) {
            apps.push(calendar);
        }
        apps.into_iter()
            .enumerate()
            .map(|(index, app)| {
                let span = if app == HomeApp::Builtin(AppId::Calendar) {
                    Span::Wide
                } else if self.style().start_grid == settings::StartGrid::Wp8
                    && (2..6).contains(&index)
                {
                    Span::Small
                } else {
                    Span::Square
                };
                (app, span)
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
        let grouped = self.style().grouped_start();
        let background = self.sys.start_background;
        let light = !self.sys.dark_theme && background != Background::FullScreen;
        let backdrop = if light {
            metro::WHITE
        } else if grouped {
            Color(30, 12, 73, 255)
        } else {
            metro::BLACK
        };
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
        let staggered = self.style().settings == settings::SettingsStyle::Wp8
            && self.style().start_grid != settings::StartGrid::Wp8
            && matches!(
                self.app_transition,
                AppTransition::Opening {
                    app: AppId::Settings,
                    ..
                }
            );
        let turn = |cell, selected| match age {
            Some(ms) if animate && returning => wp8::arrival(ms, view, cell),
            Some(ms) if animate && staggered => wp8::departure81(ms, view, cell, selected),
            Some(ms) if animate => wp8::departure(ms, view, cell, selected),
            _ => 0.,
        };
        let drawer = self.drawer_anim.value.clamp(0.0, 1.0);
        if alpha < 1.0 {
            f.push_layer(phone, alpha);
        }
        if grouped {
            self.tile_groups.prepare(
                f,
                view,
                now,
                if animate { self.sys.anim_scale() } else { 0. },
                allow_input,
            );
        }
        let mut layout = self.start_layout(phone, status, nav);
        let limit = layout.limit;
        self.last_scroll_max[ScrollTarget::Start as usize] = limit;
        if !grouped {
            self.start_scroll = self.start_scroll.clamp(0., limit);
        }
        if allow_input && !grouped && f.scroll_y(view) != 0. {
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
            f.paint_rect(
                phone,
                0.,
                if grouped {
                    Color(31, 10, 78, 196)
                } else {
                    Color(0, 0, 0, 64)
                },
            );
        } else {
            f.paint_rect(phone, 0., backdrop);
        }
        if drawer > 0.0 {
            f.push_layer(phone, 1.0 - drawer);
        }
        f.within(view, |f| {
            f.without_input(!allow_input, |f| {
                if grouped && age.is_none() {
                    self.tile_groups.header(f, view, &layout, now, ink);
                    if self.tile_groups.directory {
                        self.tile_groups.show_directory(f, view, &layout, now, ink);
                        return;
                    }
                }
                let mut ui = Phone::<()>::new(tile_color);
                let all_apps_rect = layout.all_apps;
                let visible = |r: Rect| {
                    r.y < view.y + view.height
                        && r.y + r.height > view.y
                        && r.x < view.x + view.width
                        && r.x + r.width > view.x
                };
                // WP8 app-list shortcut. The accessible name stays on the
                // touch target while the surface only displays the arrow.
                let circle = metro::center(all_apps_rect, 34.);
                ui.commands.push(bhoo::DrawCommand::Outline {
                    bounds: circle,
                    radius: 17.,
                    width: 2.,
                    color: ink,
                });
                let x = circle.x + 17.;
                let y = circle.y + 17.;
                let arrow = |dx, dy| {
                    if grouped {
                        [x + dy, y + dx]
                    } else {
                        [x + dx, y + dy]
                    }
                };
                ui.line(arrow(-9., 0.), arrow(9., 0.), 2., ink);
                for sign in [-1., 1.] {
                    ui.line(arrow(9., 0.), arrow(1., sign * 8.), 2., ink);
                }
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
                if f.target(TILE_ID + 1, all_apps_rect, "All apps", true, Role::Button)
                    .clicked
                {
                    self.start_editor.finish();
                    self.drawer_open = true;
                    self.drawer_anim.set(1.0, now, 0.32, 0.22);
                }

                let restore = if grouped && age.is_none() {
                    self.tile_groups.restore_pose(now, view)
                } else {
                    None
                };
                if let Some((pivot, scale, opacity)) = restore {
                    f.push_transform(
                        [pivot.x + pivot.width / 2., pivot.y + pivot.height / 2.],
                        [0.; 2],
                        [scale; 2],
                        0.,
                    );
                    f.push_layer(view, opacity);
                }
                let painted = self.start_editor.paint_tiles(
                    f,
                    view,
                    layout.apps,
                    now,
                    if animate { self.sys.anim_scale() } else { 0. },
                );
                for tile_frame in painted {
                    // Sorting the selected tile to the front must not transfer its touch ID.
                    let index = tile_frame.index;
                    let (app, rect, span) = tile_frame.tile;
                    if !visible(rect) {
                        continue;
                    }
                    let tile_color = if grouped && background != Background::Tiles {
                        let key = match &app {
                            HomeApp::Builtin(id) => *id as usize,
                            HomeApp::Desktop(id) => id.bytes().map(usize::from).sum(),
                            HomeApp::Folder(_) => index,
                        };
                        super::metro_groups::color(key).opacity(
                            if background == Background::FullScreen {
                                0.94
                            } else {
                                1.
                            },
                        )
                    } else {
                        tile_color
                    };
                    let selected = match self.app_transition {
                        AppTransition::Opening { app: id, .. } => app == HomeApp::Builtin(id),
                        AppTransition::OpeningDesktop { origin, .. } => origin == rect,
                        _ => false,
                    };
                    let name = self.home_shortcut_name(&app).to_owned();
                    let response = f.target(
                        TILE_ID + 2 + index as u64,
                        rect,
                        &name,
                        !tile_frame.ghost,
                        Role::Button,
                    );
                    let angle = turn(rect, selected);
                    if angle >= 1. {
                        continue;
                    }
                    if tile_frame.alpha < 1. {
                        f.push_layer(rect, tile_frame.alpha);
                    }
                    let pressed =
                        animate && response.pressed && age.is_none() && !self.start_editor.active;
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
                    // Scale glyphs, captions and counters together around the tile center.
                    // Keep the wallpaper in screen coordinates behind the moving cutout.
                    let scale = tile_frame.face_scale;
                    let face_scaled = scale > 0. && (scale - 1.).abs() > 0.0001;
                    let bounds = rect;
                    let rect = if face_scaled {
                        let center = [rect.x + rect.width * 0.5, rect.y + rect.height * 0.5];
                        f.push_transform(center, [0.; 2], [scale; 2], 0.);
                        let w = rect.width / scale;
                        let h = rect.height / scale;
                        metro::rect(center[0] - w * 0.5, center[1] - h * 0.5, w, h)
                    } else {
                        rect
                    };
                    ui.begin_frame(tile_color);
                    if app == HomeApp::Builtin(AppId::Calendar) && span != Span::Small {
                        ui.text(
                            metro::rect(rect.x + 10., rect.y + 8., rect.width - 20., 42.),
                            &self
                                .clock
                                .0
                                .format(if span == Span::Wide { "%A" } else { "%a" })
                                .to_string(),
                            30.,
                            metro::WHITE,
                            0,
                        );
                    }
                    let tile = face(&app, self.clock);
                    if tile.is_none() {
                        let area =
                            metro::center(rect, (rect.width.min(rect.height) * 0.76).min(112.));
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
                    if let (Some(wp8::TileFace::Calendar(day)), Span::Small) = (&tile, span) {
                        ui.text(rect, &day.to_string(), rect.height * 0.6, metro::WHITE, 1);
                    } else {
                        tile.unwrap_or(wp8::TileFace::Icon(Symbol::None))
                            .paint(&mut ui, rect, span, tile_color, &name);
                    }
                    let count = self
                        .notifications
                        .iter()
                        .filter(|n| {
                            if n.snoozed || n.dismissing || n.ongoing {
                                return false;
                            }
                            match &app {
                                HomeApp::Builtin(id) => n.target_app == Some(*id),
                                HomeApp::Desktop(id) => {
                                    n.target_app.is_none()
                                        && n.desktop_entry.as_deref().is_some_and(|entry| {
                                            id.eq_ignore_ascii_case(entry)
                                                || id.strip_suffix(".desktop").is_some_and(|stem| {
                                                    stem.eq_ignore_ascii_case(entry)
                                                })
                                        })
                                }
                                HomeApp::Folder(_) => false,
                            }
                        })
                        .count();
                    if count > 0 {
                        let label = if count > 99 {
                            "99+".into()
                        } else {
                            count.to_string()
                        };
                        ui.text(
                            metro::rect(rect.x + rect.width - 44., rect.y + 2., 38., 22.),
                            &label,
                            16.,
                            metro::WHITE,
                            2,
                        );
                    }
                    f.replay_paint(&ui.commands);
                    if face_scaled {
                        f.pop_transform();
                    }
                    let rect = bounds;
                    if angle > 0. || pressed {
                        f.pop_layer();
                        f.pop_transform();
                    }
                    if tile_frame.shade > 0. {
                        f.paint_rect(rect, 0., metro::BLACK.opacity(tile_frame.shade));
                    }
                    if tile_frame.alpha < 1. {
                        f.pop_layer();
                    }
                    if tile_frame.ghost {
                        continue;
                    }
                    if self.start_editor.active && age.is_none() {
                        if response.clicked {
                            if self.start_editor.selected.as_ref() == Some(&app) {
                                self.start_editor.finish();
                            } else {
                                self.start_editor.select(app, rect, false, now);
                            }
                        }
                        continue;
                    }
                    if response.clicked && restore.is_none() {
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
                if restore.is_some() {
                    f.pop_layer();
                    f.pop_transform();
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
