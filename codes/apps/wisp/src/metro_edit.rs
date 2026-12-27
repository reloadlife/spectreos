//! Start owns its tile order and sizes. Seed from Home until the first edit.
use super::*;
use bhoo::systems::metro::{self, Span};

type Pins = Vec<(HomeApp, Span)>;

#[derive(Default)]
pub(super) struct Editor {
    layouts: [Option<Pins>; 2],
    pub active: bool,
    pub selected: Option<HomeApp>,
    pub bar: Option<Rect>,
    pub drag: Option<[f32; 2]>,
    pub from_list: bool,
    anchor: Option<Rect>,
}

impl Editor {
    pub fn layout(&self, grouped: bool) -> Option<&Pins> {
        self.layouts[grouped as usize].as_ref()
    }

    pub fn finish(&mut self) {
        self.active = false;
        self.selected = None;
        self.bar = None;
        self.drag = None;
        self.anchor = None;
        self.from_list = false;
    }

    pub fn select(&mut self, app: Option<HomeApp>, rect: Option<Rect>, list: bool) {
        self.active = true;
        self.selected = app;
        self.anchor = rect;
        self.from_list = list;
    }

    pub fn tile(&mut self, f: &mut Frame<'_>, app: &HomeApp, rect: Rect, clicked: bool) {
        if clicked {
            self.select(Some(app.clone()), Some(rect), false);
        }
        if self.selected.as_ref() == Some(app) {
            self.anchor = Some(rect);
            let mut ui = metro::Phone::<()>::new(metro::BLUE);
            ui.stroke(rect.inset(2.), metro::WHITE, 4.);
            f.replay_paint(&ui.commands);
        } else {
            f.paint_rect(rect, 0., metro::BLACK.opacity(0.37));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn path(grouped: bool) -> std::io::Result<std::path::PathBuf> {
        let name = if grouped {
            "start-groups"
        } else {
            "start-tiles"
        };
        Ok(settings::xdg_config_home()
            .ok_or(std::io::ErrorKind::NotFound)?
            .join("wisp")
            .join(name))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(&mut self) {
        for grouped in [false, true] {
            self.layouts[grouped as usize] = Self::path(grouped)
                .ok()
                .and_then(|path| std::fs::read_to_string(path).ok())
                .and_then(|text| Self::parse(&text, grouped));
        }
    }

    fn parse(text: &str, grouped: bool) -> Option<Pins> {
        let mut lines = text.lines();
        if lines.next()? != "1" {
            return None;
        }
        let mut pins = Vec::new();
        for line in lines {
            let (size, shortcut) = line.split_once('\t')?;
            let (kind, id) = shortcut.split_once('\t')?;
            if id.contains('\t') {
                return None;
            }
            let span = match size {
                "small" if !grouped => Span::Small,
                "square" => Span::Square,
                "wide" => Span::Wide,
                _ => return None,
            };
            if let Some(app) = HomeLayout::parse_shortcut(kind, id)? {
                if pins.iter().any(|(a, _)| a == &app) {
                    return None;
                }
                pins.push((app, span));
            }
        }
        Some(pins)
    }

    fn encode(pins: &Pins) -> String {
        use std::fmt::Write;
        let mut text = String::from("1\n");
        for (app, span) in pins {
            let size = match span {
                Span::Small => "small",
                Span::Wide => "wide",
                _ => "square",
            };
            let (kind, id) = match app {
                HomeApp::Builtin(id) => ("builtin", id.package()),
                HomeApp::Desktop(id) if !id.contains(['\n', '\t', '\r']) => {
                    ("desktop", id.as_str())
                }
                _ => continue,
            };
            let _ = writeln!(text, "{size}\t{kind}\t{id}");
        }
        text
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save(grouped: bool, pins: &Pins) -> std::io::Result<()> {
        let path = Self::path(grouped)?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        let temp = path.with_extension("new");
        std::fs::write(&temp, Self::encode(pins))?;
        std::fs::rename(temp, path)
    }
}

#[derive(Clone, Copy)]
enum Action {
    Pin,
    Unpin,
    Resize,
    Earlier,
    Later,
    Add,
    Done,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Pin => "Pin to Start",
            Self::Unpin => "Unpin",
            Self::Resize => "Resize",
            Self::Earlier => "Earlier",
            Self::Later => "Later",
            Self::Add => "Add apps",
            Self::Done => "Done",
        }
    }
}

impl<E: EmbeddedApps> LauncherDemo<E> {
    fn save_tiles(&mut self, pins: Pins, now: f64) -> bool {
        if self.sys.lock_layout {
            return false;
        }
        let grouped = self.style().grouped_start;
        #[cfg(not(target_arch = "wasm32"))]
        if self.native_compositor && Editor::save(grouped, &pins).is_err() {
            self.show_toast("Could not save Start layout", now);
            return false;
        }
        self.start_editor.layouts[grouped as usize] = Some(pins);
        true
    }

    fn reveal_selected_tile(&mut self, view: Rect, now: f64) {
        let layout = self.start_layout(view, 0., 0.);
        if self.style().grouped_start {
            self.tile_groups.reveal(&layout, now);
        } else if let Some((_, rect, _)) = layout
            .apps
            .iter()
            .find(|(app, _, _)| Some(app) == self.start_editor.selected.as_ref())
        {
            let delta =
                (rect.y - view.y).min(0.) + (rect.y + rect.height - view.y - view.height).max(0.);
            self.start_scroll = (self.start_scroll + delta).clamp(0., layout.limit);
        }
    }

    fn edit_pins(&self) -> Pins {
        self.start_editor
            .layout(self.style().grouped_start)
            .cloned()
            .unwrap_or_else(|| self.start_pins())
    }

    pub(super) fn drop_tile(&mut self, target: &HomeApp, now: f64) {
        let mut pins = self.edit_pins();
        if let Some(src) = pins
            .iter()
            .position(|(a, _)| Some(a) == self.start_editor.selected.as_ref())
            && let Some(dst) = pins.iter().position(|(a, _)| a == target)
            && src != dst
        {
            let pin = pins.remove(src);
            pins.insert(dst, pin);
            self.save_tiles(pins, now);
        }
    }

    pub(super) fn render_start_editor(&mut self, f: &mut Frame<'_>, view: Rect, now: f64) {
        use Action::*;
        let mut pins = self.edit_pins();
        let selected = self.start_editor.selected.clone();
        let index = pins.iter().position(|(a, _)| Some(a) == selected.as_ref());
        let list = self.start_editor.from_list;
        if let Some([x, y]) = self.start_editor.drag {
            if let Some(app) = &selected {
                let r = metro::rect(x - 68., y - 34., 136., 68.);
                f.paint_rect(r, 0., metro::BLUE.opacity(0.94));
                f.styled_text(
                    r.inset(6.),
                    self.home_shortcut_name(app),
                    metro::WHITE,
                    text_style(16., 500, 1),
                );
            }
            return;
        }
        let actions: &[Action] = match (index, selected.is_some(), list) {
            (Some(_), _, true) => &[Unpin, Done],
            (Some(_), _, false) => &[Earlier, Later, Resize, Unpin, Done],
            (None, true, _) => &[Pin, Done],
            _ => &[Add, Done],
        };
        let above = self
            .start_editor
            .anchor
            .is_some_and(|r| r.y + r.height / 2. > view.y + view.height / 2.);
        let y = if above {
            view.y
        } else {
            view.y + view.height - 86.
        };
        let bar = metro::rect(view.x, y, view.width, 86.);
        self.start_editor.bar = Some(bar);
        f.paint_rect(bar, 0., metro::SURFACE);
        f.paint_rect(metro::rect(bar.x, bar.y, bar.width, 3.), 0., metro::BLUE);
        let title = selected
            .as_ref()
            .map(|app| self.home_shortcut_name(app))
            .unwrap_or(if self.drawer_open {
                "Choose an app to pin"
            } else {
                "Edit Start · select a tile"
            });
        f.styled_text(
            metro::rect(bar.x + 14., y + 5., bar.width - 28., 30.),
            title,
            metro::WHITE,
            text_style(18., 300, 0),
        );
        let width = bar.width / actions.len() as f32;
        for (i, &action) in actions.iter().enumerate() {
            let rect = metro::rect(bar.x + i as f32 * width, y + 35., width, 51.);
            let enabled = match action {
                Earlier => index != Some(0),
                Later => index.is_some_and(|n| n + 1 < pins.len()),
                _ => true,
            };
            let resp = f.target(
                LAUNCHER_ID + 48_000 + action as u64,
                rect,
                action.label(),
                enabled,
                Role::Button,
            );
            if resp.pressed || matches!(action, Done) {
                f.paint_rect(rect, 0., metro::BLUE);
            }
            f.styled_text(
                rect,
                action.label(),
                if enabled { metro::WHITE } else { metro::MUTED },
                text_style(15., 400, 1),
            );
            if !enabled || !resp.clicked {
                continue;
            }
            match action {
                Done => self.start_editor.finish(),
                Add => {
                    self.start_editor.finish();
                    self.drawer_open = true;
                    self.drawer_anim.set(1., now, 0.32, 0.22);
                    self.show_toast("Hold an app to pin it to Start", now);
                }
                Pin => {
                    pins.push((selected.unwrap(), Span::Square));
                    if self.save_tiles(pins, now) {
                        self.reveal_selected_tile(view, now);
                        self.start_editor.finish();
                        self.drawer_open = false;
                        self.drawer_search.clear();
                        self.drawer_anim.set(0., now, 0.26, 0.20);
                        self.show_toast("Pinned to Start", now);
                    }
                }
                Unpin => {
                    pins.remove(index.unwrap());
                    self.save_tiles(pins, now);
                    self.start_editor.finish();
                }
                Earlier | Later | Resize => {
                    let i = index.unwrap();
                    match action {
                        Earlier => pins.swap(i, i - 1),
                        Later => pins.swap(i, i + 1),
                        _ => {
                            pins[i].1 = match pins[i].1 {
                                Span::Small => Span::Square,
                                Span::Square => Span::Wide,
                                _ if self.style().grouped_start => Span::Square,
                                _ => Span::Small,
                            }
                        }
                    }
                    if self.save_tiles(pins, now) {
                        self.reveal_selected_tile(view, now);
                    }
                }
            }
            f.continuous(view);
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tile_layout_round_trip() {
        let pins = vec![
            (
                HomeApp::Desktop("org.example.Test.desktop".into()),
                Span::Wide,
            ),
            (HomeApp::Builtin(AppId::Clock), Span::Small),
        ];
        let encoded = Editor::encode(&pins);
        assert_eq!(Editor::parse(&encoded, false), Some(pins));
        assert_eq!(Editor::parse("1\n", true), Some(vec![]));
        assert!(Editor::parse(&encoded, true).is_none());
        assert!(Editor::parse("1\nwide\tdesktop\ta\nwide\tdesktop\ta\n", true).is_none());
    }
}
