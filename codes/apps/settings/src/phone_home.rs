//! Windows Phone Settings pivot. The shell still owns vertical list scrolling.
use super::{SettingsAction, SettingsApp, SettingsHostContext, SettingsPage, SystemState};
use crate::state::Palette;
use bhoo::systems::metro::{
    Phone, Symbol,
    controls::Plane,
    layout::{Pager, Pivot},
    rect, wp8,
};
use bhoo::{Color, Frame, Rect, Role, SystemIcon};

pub(super) type Category<'a> = (Option<SettingsPage>, SystemIcon, Color, &'a str, String);

#[derive(Default)]
pub(super) struct Home {
    pager: Pager,
    origin: Option<[f32; 2]>,
    other_scroll: f32,
}

impl Home {
    fn gesture(&mut self, f: &Frame<'_>, area: Rect, ms: f64, reduced: bool) -> bool {
        let input = f.input();
        if input.cancelled || input.blurred || input.touch_count > 1 {
            self.origin = None;
            self.pager.finish();
            return true;
        }
        if input.pressed {
            self.pager.finish();
            self.origin = input.pointer.filter(|&pt| area.contains(pt));
        }
        let Some([x, y]) = self.origin else { return false };
        if let Some([px, py]) = input.pointer {
            let dx = px - x;
            let dy = py - y;
            if !self.pager.dragging() && dy.abs() > 9. && dy.abs() >= dx.abs() {
                self.origin = None;
                return false;
            }
            if self.pager.dragging() || dx.abs() > 9. {
                self.pager.drag(dx, area.width, 2, ms);
            }
        }
        let drag = self.pager.dragging();
        if input.released {
            self.origin = None;
            if drag {
                let delta = self.pager.selected() as f32 - self.pager.position(ms);
                self.pager.release(delta, delta.abs() >= 0.22, 2, ms, reduced);
            }
        }
        drag
    }
}

impl SettingsApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn phone_home(
        &mut self,
        f: &mut Frame<'_>,
        bounds: Rect,
        id: u64,
        sys: &SystemState,
        p: &Palette,
        ctx: &SettingsHostContext<'_>,
        now: f64,
        scroll_override: Option<f32>,
        categories: &[Category<'_>],
    ) -> SettingsAction {
        let layout = wp8::PageLayout::new(bounds, 94., 52.);
        let plane = if p.dark { Plane::Dark } else { Plane::Light };
        let scale = sys.anim_scale();
        let reduced = f.reduced_motion() || scale <= 0.01;
        let ms = now * 1000. / f64::from(scale.max(0.01));
        let elapsed = self.phone_entrance.unwrap_or(wp8::END81);
        let home = &mut self.phone_home;
        let before = home.pager.selected();
        let area = Rect { height: bounds.height - layout.bar.height, ..bounds };
        let drag = scroll_override.is_none() && home.gesture(f, area, ms, reduced);
        let position = home.pager.position(ms);
        let advance = |label| f.text_width(label, crate::widgets::text_style(46., 300, 0)) + 22.;
        let mut chrome = Phone::new(p.primary);
        let labels = [
            ("system", advance("system")),
            ("applications", advance("applications")),
            ("system", advance("system")),
        ];
        wp8::entrance_band(&mut chrome, bounds, layout.header, elapsed, 0, |ui| {
            wp8::pivot_plane(
                ui,
                layout.header,
                "SETTINGS",
                if position == 0. { &labels[..2] } else { &labels },
                position,
                plane,
                |i| i % 2,
            );
        });
        f.replay_paint(&chrome.commands);
        for (i, tab) in chrome.targets.iter().enumerate() {
            let hit = tab.bounds.intersect(layout.header);
            if hit.width > 0. && !(position == 1. && i == 0) {
                let tap = f.target(id + 10 + i as u64, hit, &tab.label, true, Role::Tab);
                if tap.clicked && !drag {
                    home.pager.select(tab.action, 2, ms, reduced);
                    f.continuous(bounds);
                }
            }
        }
        let selected = home.pager.selected();
        if selected != before {
            std::mem::swap(&mut self.scroll, &mut home.other_scroll);
        }
        let moving = home.pager.active(ms) || before != selected;
        if moving {
            f.continuous(bounds);
        }
        let mut apps: Vec<(usize, &crate::InstalledAppInfo)> = Vec::new();
        if position > 0. || selected == 1 {
            apps.extend(ctx.apps.iter().enumerate());
        }
        apps.sort_by_cached_key(|(_, app)| app.name.to_lowercase());
        let rows = [categories.len(), apps.len() + 1];
        let row_h = 66.;
        let limit = |index: usize| (rows[index] as f32 * row_h + 12. - layout.body.height).max(0.);
        if scroll_override.is_none() {
            self.last_max_scroll = limit(selected);
            self.scroll = self.scroll.clamp(0., self.last_max_scroll);
            if !drag && !moving {
                f.scroll_viewport(
                    id + 5 + selected as u64,
                    layout.body,
                    &mut self.scroll,
                    self.last_max_scroll,
                );
            }
        }
        let pivot = Pivot::new(layout.body, position);
        let mut next = None;
        let mut wallpaper = false;
        f.within(layout.body, |f| {
            for (index, count) in rows.into_iter().enumerate() {
                let page = pivot.page(index);
                if page.intersect(layout.body).width <= 0. {
                    continue;
                }
                let scroll = if index == selected {
                    scroll_override.unwrap_or(self.scroll)
                } else {
                    home.other_scroll
                };
                let (stretch, sign) = self.edge_stretch;
                f.with_edge_stretch(page, false, stretch, sign, |f| {
                    let first = (scroll / row_h).floor() as usize;
                    for i in first..count {
                        let y = page.y + i as f32 * row_h - scroll;
                        if y >= page.y + page.height {
                            break;
                        }
                        let row = rect(page.x, y, page.width, row_h);
                        let (target, title, detail) = if index == 0 {
                            let (page, _, _, label, detail) = &categories[i];
                            (page.clone(), *label, detail.as_str())
                        } else if i == 0 {
                            (
                                Some(SettingsPage::DefaultApps),
                                "Default apps",
                                "Choose which apps open links and files",
                            )
                        } else {
                            let (app_index, app) = apps[i - 1];
                            let page = if app.package == "org.spectreos.ShirazManager" {
                                SettingsPage::Shiraz
                            } else {
                                SettingsPage::AppInfo(app_index)
                            };
                            (Some(page), app.name.as_str(), app.package.as_str())
                        };
                        let mut ui = Phone::new(p.primary);
                        wp8::entrance_band(&mut ui, bounds, row, elapsed, i - first + 1, |ui| {
                            let name =
                                if index == 0 || i == 0 { title.to_lowercase() } else { title.into() };
                            wp8::settings_row(ui, row, &name, detail, plane, ());
                        });
                        f.replay_paint(&ui.commands);
                        if index == selected && !drag && !moving && let Some(hit) = ui.targets.first() {
                            let key = if index == 0 { 20 } else { 10000 };
                            let tap = f.target(
                                id + key + i as u64,
                                hit.bounds.intersect(layout.body),
                                title,
                                true,
                                Role::ListItem,
                            );
                            f.state_layer(tap, 0., p.on_surface);
                            if tap.clicked {
                                wallpaper = target.is_none();
                                next = target;
                            }
                        }
                    }
                });
            }
        });

        let mut bar = Phone::new(p.primary);
        wp8::AppBar(layout.bar).show(
            &mut bar,
            &[("Search settings", Symbol::Icon(SystemIcon::Search), ())],
            None,
        );
        f.replay_paint(&bar.commands);
        let search = &bar.targets[0];
        let tap = f.target(id + 1, search.bounds, &search.label, true, Role::Button);
        f.state_layer(tap, 0., bhoo::systems::metro::WHITE);
        if tap.clicked {
            self.open_search(now);
        } else if wallpaper {
            return SettingsAction::OpenWallpaperStyle;
        } else if let Some(page) = next {
            self.navigate(page, now);
        }
        SettingsAction::None
    }
}

fn fitted_size(f: &Frame<'_>, text: &str, width: f32, size: f32) -> f32 {
    let measured = f.text_width(text, crate::widgets::text_style(size, 300, 0));
    (size * width / measured.max(1.)).clamp(17., size)
}

pub(super) fn heading(f: &mut Frame<'_>, bar: Rect, title: &str, p: &Palette, collapse: f32) {
    let label = title.to_lowercase();
    let mut ui = Phone::<()>::new(p.primary);
    let compact = crate::widgets::smoothstep(0., 1., collapse);
    let plane = if p.dark { Plane::Dark } else { Plane::Light };
    let w = bar.width - 30.;
    let size = fitted_size(f, &label, w, 49.);
    if size == 49. && compact == 0. {
        wp8::PageLayout::new(bar, bar.height, 0.).heading(&mut ui, "SETTINGS", &label, plane);
    } else {
        ui.text(rect(bar.x + 15., bar.y, w, 28.), "SETTINGS", 15., plane.ink(), 0);
        ui.text(
            rect(bar.x + 13., bar.y + 22., w, 66. - compact * 34.),
            &label,
            size.min(49. - compact * 26.),
            plane.ink(),
            0,
        );
    }
    f.within(bar, |f| f.replay_paint(&ui.commands));
}

pub(super) fn preference(f: &mut Frame<'_>, row: Rect, title: &str, detail: &str, p: &Palette) {
    let plane = if p.dark { Plane::Dark } else { Plane::Light };
    if p.phone_form {
        let mut ui = Phone::new(bhoo::systems::metro::BLUE);
        let mut controls = ui.controls(plane);
        let inset = bhoo::systems::metro::layout::Insets::xy(16., 0.).apply(row);
        if detail.is_empty() || row.height < 54. {
            controls.heading(inset, title);
        } else {
            controls.row(inset, title, detail, Symbol::None, ());
        }
        f.within(row, |f| f.replay_paint(&ui.commands));
        return;
    }
    let name = title.to_lowercase();
    let w = (row.width - 34.).max(1.);
    let size = fitted_size(f, &name, w, 26.);
    let mut ui = Phone::new(p.primary);
    if size == 26. && !detail.is_empty() && row.height >= 54. {
        wp8::settings_row(&mut ui, row, &name, detail, plane, ());
    } else {
        let single = detail.is_empty() || row.height < 42.;
        let height = if single { row.height } else { (row.height - 20.).min(34.) };
        ui.text(rect(row.x + 16., row.y, w, height), &name, size, plane.ink(), 0);
        if !single {
            ui.text(rect(row.x + 17., row.y + height - 2., w, 22.), detail, 14., plane.muted(), 0);
        }
    }
    f.within(row, |f| f.replay_paint(&ui.commands));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeviceRuntimeInfo, InstalledAppInfo, ShellStyle};
    use bhoo::{Input, PointerKind, Ui};

    #[test]
    fn pivot_preserves_scroll_and_opens_original_index_after_sorting() {
        let apps = ["Zulu", "Alpine"].map(|name| InstalledAppInfo {
            id: name.into(),
            name: name.into(),
            package: format!("org.demo.{name}"),
            version: "1".into(),
            storage_mb: 5,
            builtin_idx: None,
            desktop_id: None,
            is_android: false,
        });
        let ctx = SettingsHostContext {
            clock: "12:00",
            date: "Sunday",
            apps: &apps,
            active_notif_count: 0,
            history: &[],
            device: &DeviceRuntimeInfo::default(),
            paint_app_icon: None,
            foreground: false,
        };
        let mut sys = SystemState::default();
        sys.shell_style = ShellStyle::Windows8;
        sys.anim_scale_idx = 2;
        let mut ui = Ui::default();
        let bounds = rect(0., 0., 360., 650.);
        let mut app = SettingsApp::default();
        app.set_home_scroll(130.);
        let mut frame = |app: &mut SettingsApp, time, pointer, pressed, released| {
            let input = Input {
                time,
                pointer,
                pressed,
                released,
                pointer_kind: PointerKind::Touch,
                touch_count: if pointer.is_some() && !released { 1 } else { 0 },
                ..Default::default()
            };
            ui.frame(input, bounds, 0., |f| {
                app.show(f, bounds, 0x1000, &mut sys, pointer, &ctx);
            });
            ui.semantics().iter().map(|n| (n.label.to_string(), n.bounds)).collect::<Vec<_>>()
        };
        let labels = frame(&mut app, 0., None, false, false);
        assert!(labels.iter().any(|(s, _)| s == "applications"));
        frame(&mut app, 0.1, Some([290., 235.]), true, false);
        frame(&mut app, 0.2, Some([80., 231.]), false, false);
        frame(&mut app, 0.3, Some([80., 231.]), false, true);
        let labels = frame(&mut app, 1., None, false, false);
        assert_eq!(app.phone_home.pager.selected(), 1);
        assert_eq!(app.scroll, 0.);
        let find = |name: &str| labels.iter().find(|(s, _)| s == name).unwrap().1;
        let row = find("Alpine");
        assert!(row.y < find("Zulu").y);
        let tap = Some([row.x + 40., row.y + 20.]);
        frame(&mut app, 1.1, tap, true, false);
        frame(&mut app, 1.15, tap, false, true);
        assert_eq!(app.current_page(), SettingsPage::AppInfo(1));
        assert!(app.go_back(1.7));
        frame(&mut app, 2.2, None, false, false);
        let tab = find("system");
        let p = Some([tab.x + tab.width * 0.5, tab.y + 24.]);
        frame(&mut app, 2.3, p, true, false);
        frame(&mut app, 2.4, p, false, true);
        frame(&mut app, 3., None, false, false);
        assert_eq!(app.phone_home.pager.selected(), 0);
        assert_eq!(app.scroll, 130.);
    }
}
