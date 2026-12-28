//! Start editing. libbhoo owns the grid rules and Lumia motion curves.
use super::*;
use bhoo::systems::metro::{
    self, Grid, Span,
    edit::{self, Cell},
    menu,
};
use settings::StartGrid;

type Pins = Vec<(HomeApp, Span)>;
type Tile = (HomeApp, Rect, Span);
const ID: u64 = LAUNCHER_ID + 48_000;

pub(super) fn grid(view: Rect) -> Grid {
    Grid {
        width: (view.width - 24.).clamp(1., 620.),
        gap: 5.,
    }
}

fn spans(pins: &Pins) -> Vec<Span> {
    pins.iter().map(|p| p.1).collect()
}

#[derive(Clone, Copy)]
enum Change {
    Resize,
    Drop,
    Unpin,
}

struct Transition {
    kind: Change,
    app: HomeApp,
    start: f64,
    before: Vec<Tile>,
}

// Retarget from the last painted frame, including a half-finished selection.
#[derive(Clone)]
struct Focus {
    app: HomeApp,
    expansion: f32,
    brightness: f32,
}

pub(super) struct Painted {
    pub index: usize,
    pub face_scale: f32,
    pub tile: Tile,
    pub alpha: f32,
    pub shade: f32,
    pub ghost: bool,
}

#[derive(Default)]
pub(super) struct Editor {
    layouts: [Option<Pins>; 3],
    cells: Vec<Cell>,
    pub active: bool,
    pub selected: Option<HomeApp>,
    pub from_list: bool,
    pub drag: Option<[f32; 2]>,
    anchor: Option<Rect>,
    handles: Vec<Rect>,
    visible: Vec<Tile>,
    motion: edit::EditMotion,
    selected_at: f64,
    focus: Vec<Focus>,
    focus_from: Vec<Focus>,
    transition: Option<Transition>,
    edge: edit::EdgePan,
    dwell: Option<([f32; 2], f64)>,
    pub strip: Option<(Vec<Cell>, f32, f64)>,
    reduced: bool,
    scale: f64,
}

impl Editor {
    pub fn layout(&self, board: StartGrid) -> Option<&Pins> {
        self.layouts[board as usize].as_ref()
    }

    pub fn positions(&self, pins: &Pins) -> Vec<Cell> {
        if let Some(all) = self.layout(StartGrid::Free) {
            if all.len() == pins.len() {
                return self.cells.clone();
            }
            return pins
                .iter()
                .map(|(app, _)| self.cells[all.iter().position(|(a, _)| a == app).unwrap()])
                .collect();
        }
        Grid::pack_cells(spans(pins))
    }

    pub fn control(&self, pt: [f32; 2]) -> bool {
        self.handles.iter().any(|r| r.contains(pt))
    }

    pub fn hit(&self, pt: [f32; 2]) -> Option<Tile> {
        self.visible
            .iter()
            .rev()
            .find(|(_, r, _)| r.contains(pt))
            .cloned()
    }

    pub fn finish(&mut self) {
        self.active = false;
        self.selected = None;
        self.from_list = false;
        self.anchor = None;
        self.handles.clear();
        self.end_drag();
    }

    fn end_drag(&mut self) {
        self.drag = None;
        self.strip = None;
        self.dwell = None;
        self.edge = Default::default();
    }

    pub fn select(&mut self, app: HomeApp, rect: Rect, list: bool, now: f64) {
        // The first held tile stays at full size while the rest contract.
        // Libbhoo's selection curve is for changing tiles on a contracted grid.
        self.focus_from = if self.active && !self.from_list && !list {
            self.focus.clone()
        } else {
            vec![Focus {
                app: app.clone(),
                expansion: 1.,
                brightness: 1.,
            }]
        };
        self.active = true;
        self.selected = Some(app);
        self.selected_at = now;
        self.anchor = Some(rect);
        self.from_list = list;
        self.handles.clear();
    }

    fn age(&self, start: f64, now: f64) -> f32 {
        if self.reduced {
            1e6
        } else {
            ((now - start) * 1000. / self.scale.max(0.01)) as f32
        }
    }

    fn transition(&mut self, kind: Change, app: HomeApp, now: f64) {
        if !self.from_list && !self.reduced {
            self.transition = Some(Transition {
                kind,
                app,
                start: now,
                before: self.visible.clone(),
            });
        }
    }

    pub fn paint_tiles(
        &mut self,
        f: &mut Frame<'_>,
        view: Rect,
        tiles: Vec<Tile>,
        now: f64,
        scale: f32,
    ) -> Vec<Painted> {
        let editing = self.active && !self.from_list;
        self.scale = scale as f64;
        self.reduced = scale <= 0.01;
        let ms = now * 1000. / self.scale.max(0.01);
        self.motion.set(editing, ms, self.reduced);
        let k = self.motion.value(ms);
        let drift = self.motion.drift(ms);
        let origin = [view.x + view.width * 0.5, view.y + view.height * 0.5];
        let selection = edit::selection(self.age(self.selected_at, now));
        if self.transition.as_ref().is_some_and(|t| {
            self.age(t.start, now)
                >= match t.kind {
                    Change::Drop => edit::DROP_MS,
                    Change::Resize => edit::RESIZE_MS,
                    Change::Unpin => edit::UNPIN_HOLD as f32 + edit::CLOSE_MS,
                }
        }) {
            self.transition = None;
        }
        if self.motion.active(ms) || (editing && !self.reduced) || self.transition.is_some() {
            f.continuous(view);
        }
        let mut out = Vec::with_capacity(tiles.len() + 1);
        if editing || k == 0. {
            self.focus.clear();
        }
        for (i, (app, base, span)) in tiles.into_iter().enumerate() {
            let selected = editing && self.selected.as_ref() == Some(&app);
            let source = if editing {
                &self.focus_from
            } else {
                &self.focus
            };
            let old = source.iter().find(|f| f.app == app);
            let (mut expansion, mut brightness) =
                old.map_or((0., 0.), |f| (f.expansion, f.brightness));
            if editing {
                let target = if selected { 1. } else { 0. };
                expansion += (target - expansion) * selection.expansion;
                brightness += (target - brightness) * selection.brightness;
                if expansion > 0. || brightness > 0. {
                    self.focus.push(Focus {
                        app: app.clone(),
                        expansion,
                        brightness,
                    });
                }
            }
            // On exit keep the selected face bright and full size as the pitch returns.
            let mut r = edit::tile_bounds(base, origin, k, false);
            let full = edit::tile_bounds(base, origin, k, true);
            r = lerp_rect(r, full, expansion, expansion);
            let mut alpha = 1.;
            if selected && let Some([x, y]) = self.drag {
                r.x = x - r.width * 0.5;
                r.y = y - r.height * 0.5;
                alpha = edit::CARRY_ALPHA;
            } else if drift > 0. && expansion < 1. {
                let [dx, dy] = edit::tile_drift(i, self.motion.seconds(ms));
                let factor = drift * (1. - expansion) * view.width / 450.;
                r.x += dx * factor;
                r.y += dy * factor;
            }
            if self.drag.is_none()
                && let Some(t) = &self.transition
                && let Some((_, old, _)) = t.before.iter().find(|(a, _, _)| a == &app)
            {
                let age = self.age(t.start, now);
                let progress = match t.kind {
                    Change::Drop => edit::drop_progress(age / edit::DROP_MS, t.app == app),
                    Change::Resize if t.app == app => 1.,
                    Change::Resize => edit::resize(age / edit::RESIZE_MS).neighbors,
                    Change::Unpin => {
                        edit::close_progress((age - edit::UNPIN_HOLD as f32) / edit::CLOSE_MS)
                    }
                };
                r = lerp_rect(*old, r, progress, progress);
            }
            let shade = self.motion.dim(ms) * 0.45 * (1. - brightness);
            out.push(Painted {
                index: i,
                face_scale: r.width / base.width.max(1.),
                tile: (app, r, span),
                alpha,
                shade,
                ghost: false,
            });
        }
        if editing {
            out.sort_by_key(|t| Some(&t.tile.0) == self.selected.as_ref());
        }
        self.visible = out.iter().map(|t| t.tile.clone()).collect();
        if let Some(t) = &self.transition
            && let Some((app, r, span)) = t.before.iter().find(|(a, _, _)| a == &t.app)
        {
            let age = self.age(t.start, now);
            let pose = match t.kind {
                Change::Drop => metro::motion::Pose::fade(0.),
                Change::Resize => {
                    metro::motion::Pose::fade(edit::resize(age / edit::RESIZE_MS).previous)
                }
                Change::Unpin => edit::unpin(age),
            };
            if pose.alpha > 0. {
                let w = r.width * pose.scale;
                let h = r.height * pose.scale;
                let old = metro::rect(r.x + (r.width - w) / 2., r.y + (r.height - h) / 2., w, h);
                out.push(Painted {
                    index: out.len(),
                    face_scale: pose.scale,
                    tile: (app.clone(), old, *span),
                    alpha: pose.alpha,
                    shade: 0.,
                    ghost: true,
                });
            }
        }
        out
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn path(board: StartGrid) -> std::io::Result<std::path::PathBuf> {
        let name = match board {
            StartGrid::Free => "start-tiles",
            StartGrid::Groups => "start-groups",
            StartGrid::Wp8 => "start-wp8",
        };
        Ok(settings::xdg_config_home()
            .ok_or(std::io::ErrorKind::NotFound)?
            .join("wisp")
            .join(name))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(&mut self) {
        for board in [StartGrid::Free, StartGrid::Groups, StartGrid::Wp8] {
            let loaded = Self::path(board)
                .ok()
                .and_then(|path| std::fs::read_to_string(path).ok())
                .and_then(|text| Self::parse(&text, board));
            if let Some((pins, cells)) = loaded {
                self.layouts[board as usize] = Some(pins);
                if board == StartGrid::Free {
                    self.cells = cells;
                }
            }
        }
    }

    fn parse(text: &str, board: StartGrid) -> Option<(Pins, Vec<Cell>)> {
        let mut lines = text.lines();
        let version = lines.next()?;
        if version != "1" && (board != StartGrid::Free || version != "2") {
            return None;
        }
        let mut pins = Vec::new();
        let mut cells = Vec::new();
        for line in lines {
            let (cell, line) = if version == "2" {
                let (x, line) = line.split_once('\t')?;
                let (y, line) = line.split_once('\t')?;
                ([x.parse().ok()?, y.parse().ok()?], line)
            } else {
                ([0, 0], line)
            };
            let (size, shortcut) = line.split_once('\t')?;
            let (kind, id) = shortcut.split_once('\t')?;
            if id.contains('\t') {
                return None;
            }
            let span = match size {
                "small" if board != StartGrid::Groups => Span::Small,
                "square" => Span::Square,
                "wide" => Span::Wide,
                _ => return None,
            };
            if let Some(app) = HomeLayout::parse_shortcut(kind, id)? {
                if pins.iter().any(|(a, _)| a == &app) {
                    return None;
                }
                pins.push((app, span));
                cells.push(cell);
            }
        }
        if board != StartGrid::Free {
            return Some((pins, vec![]));
        }
        if version == "1" {
            cells = Grid::pack_cells(spans(&pins));
        }
        Grid::valid(&spans(&pins), &cells).then_some((pins, cells))
    }

    fn encode(pins: &Pins, cells: Option<&[Cell]>) -> String {
        use std::fmt::Write;
        let mut text = String::from(if cells.is_some() { "2\n" } else { "1\n" });
        for (i, (app, span)) in pins.iter().enumerate() {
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
            if let Some(cells) = cells {
                let [x, y] = cells[i];
                let _ = write!(text, "{x}\t{y}\t");
            }
            let _ = writeln!(text, "{size}\t{kind}\t{id}");
        }
        text
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save(board: StartGrid, pins: &Pins, cells: &[Cell]) -> std::io::Result<()> {
        let path = Self::path(board)?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        let temp = path.with_extension("new");
        std::fs::write(
            &temp,
            Self::encode(pins, (board == StartGrid::Free).then_some(cells)),
        )?;
        std::fs::rename(temp, path)
    }
}

impl<E: EmbeddedApps> LauncherDemo<E> {
    fn save_tiles(&mut self, pins: Pins, cells: Vec<Cell>, now: f64) -> bool {
        if self.sys.lock_layout {
            return false;
        }
        let board = self.style().start_grid;
        if board == StartGrid::Free && !Grid::valid(&spans(&pins), &cells) {
            self.show_toast("No space for that tile", now);
            return false;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.native_compositor && Editor::save(board, &pins, &cells).is_err() {
            self.show_toast("Could not save Start layout", now);
            return false;
        }
        if board == StartGrid::Free {
            self.start_editor.cells = cells;
        }
        self.start_editor.layouts[board as usize] = Some(pins);
        true
    }

    fn reveal_selected_tile(&mut self, view: Rect, now: f64) {
        let layout = self.start_layout(view, 0., 0.);
        if self.style().grouped_start() {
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
            .layout(self.style().start_grid)
            .cloned()
            .unwrap_or_else(|| self.start_pins())
    }

    fn carry_center(&self, view: Rect, point: [f32; 2], now: f64) -> [f32; 2] {
        let grid = grid(view);
        let k = self
            .start_editor
            .motion
            .value(now * 1000. / self.start_editor.scale.max(0.01));
        let inv = 1. / (1. - 0.1 * k);
        [
            (point[0] - view.x - view.width / 2.) * inv + grid.width / 2.,
            (point[1] - view.y - view.height / 2.) * inv + view.height / 2. - 8.
                + self.start_scroll,
        ]
    }

    pub(super) fn carry_tile(&mut self, view: Rect, pt: [f32; 2], now: f64) {
        self.start_editor.drag = Some(pt);
        if self.style().grouped_start() {
            return;
        }
        let Some((_, mut rect, _)) = self
            .start_editor
            .visible
            .iter()
            .find(|(a, _, _)| Some(a) == self.start_editor.selected.as_ref())
            .cloned()
        else {
            return;
        };
        rect.x = pt[0] - rect.width / 2.;
        rect.y = pt[1] - rect.height / 2.;
        let ms = now * 1000.;
        let pan = self.start_editor.edge.advance(ms, pt[1], rect, view);
        let old = self.start_scroll;
        self.start_scroll =
            (old + pan).clamp(0., self.last_scroll_max[ScrollTarget::Start as usize]);
        if self.style().start_grid == StartGrid::Wp8 {
            return;
        }
        let editor = &mut self.start_editor;
        let (origin, start) = *editor.dwell.get_or_insert((pt, ms));
        if (pt[0] - origin[0]).hypot(pt[1] - origin[1]) > edit::STRIP_SLOP
            || old != self.start_scroll
        {
            editor.dwell = Some((pt, ms));
            editor.strip = None;
        } else if editor.strip.is_none() && ms - start >= editor.edge.insert_hold(ms) {
            let pins = self.edit_pins();
            if let Some(i) = pins
                .iter()
                .position(|(a, _)| Some(a) == self.start_editor.selected.as_ref())
            {
                let cells = self.start_editor.positions(&pins);
                let center = self.carry_center(view, pt, now);
                self.start_editor.strip = grid(view)
                    .insert_strip(&spans(&pins), &cells, i, center)
                    .map(|(cells, h)| (cells, h, now));
            }
        }
    }

    pub(super) fn drop_tile(&mut self, view: Rect, commit: bool, now: f64) {
        let Some(point) = self.start_editor.drag else {
            return;
        };
        let strip = self.start_editor.strip.take();
        self.start_editor.end_drag();
        // Even a cancelled drag or a release over a gutter needs to settle
        // from the last carried position. Only a valid drop changes the pins.
        if let Some(app) = self.start_editor.selected.clone() {
            self.start_editor.transition(Change::Drop, app, now);
        }
        if !commit {
            return;
        }
        let mut pins = self.edit_pins();
        let Some(i) = pins
            .iter()
            .position(|(a, _)| Some(a) == self.start_editor.selected.as_ref())
        else {
            return;
        };
        let cells = if self.style().start_grid != StartGrid::Free {
            let Some((target, _, _)) = self
                .start_editor
                .visible
                .iter()
                .find(|(a, r, _)| a != &pins[i].0 && r.contains(point))
            else {
                return;
            };
            let Some(j) = pins.iter().position(|(a, _)| a == target) else {
                return;
            };
            let pin = pins.remove(i);
            pins.insert(j, pin);
            Vec::new()
        } else if let Some((cells, _, _)) = strip {
            cells
        } else {
            let cells = self.start_editor.positions(&pins);
            let [x, y] = self.carry_center(view, point, now);
            let dest = grid(view).cell(x, y, pins[i].1, pins.len() * 4);
            Grid::relocate(&spans(&pins), &cells, i, dest)
        };
        if self.save_tiles(pins, cells, now) {
            self.reveal_selected_tile(view, now);
        }
    }

    pub(super) fn render_start_editor(&mut self, f: &mut Frame<'_>, view: Rect, now: f64) {
        self.start_editor.handles.clear();
        let Some(app) = self.start_editor.selected.clone() else {
            return;
        };
        if self.start_editor.drag.is_some() {
            f.continuous(view);
            return;
        }
        let mut pins = self.edit_pins();
        let index = pins.iter().position(|(a, _)| a == &app);
        let board = self.style().start_grid;
        let list = self.start_editor.from_list;
        let age = self.start_editor.age(self.start_editor.selected_at, now);
        let mut action = None;
        if list || index.is_none() {
            let Some(anchor) = self.start_editor.anchor else {
                return;
            };
            let choices = if index.is_some() {
                vec![
                    ("Resize", Action::Resize),
                    ("Unpin from Start", Action::Unpin),
                ]
            } else {
                vec![("Pin to Start", Action::Pin)]
            };
            let layout = menu::Layout::anchored(view, anchor, choices.len());
            let mut ui = metro::Phone::new(metro::BLUE);
            let progress = emphasized_decelerate((age / 200.).min(1.));
            if progress < 1. {
                f.continuous(view);
            }
            ui.context_menu(view, layout, progress, !self.sys.dark_theme, choices);
            f.replay_paint(&ui.commands);
            self.start_editor.handles.push(layout.bounds);
            for target in ui.targets {
                if f.target(
                    ID + target.action as u64,
                    target.bounds,
                    &target.label,
                    true,
                    Role::Button,
                )
                .clicked
                {
                    action = Some(target.action);
                }
            }
        } else if let Some((_, r, span)) =
            self.start_editor.visible.iter().find(|(a, _, _)| a == &app)
        {
            if r.intersect(view).height == 0. || r.intersect(view).width == 0. {
                return;
            }
            let dropping = self
                .start_editor
                .transition
                .as_ref()
                .is_some_and(|t| matches!(t.kind, Change::Drop) && t.app == app);
            let pose = edit::selection(if dropping {
                edit::SELECTION_MS as f32
            } else {
                age
            })
            .handle;
            for (cmd, label, y) in [
                (Action::Unpin, "Unpin", r.y),
                (Action::Resize, "Resize", r.y + r.height),
            ] {
                let x = (r.x + r.width).clamp(view.x + 16., view.x + view.width.max(32.) - 16.);
                if y < view.y || y > view.y + view.height {
                    continue;
                }
                let y = y.clamp(view.y + 16., view.y + view.height.max(32.) - 16.);
                let hit = metro::rect(x - 21., y - 21., 42., 42.);
                self.start_editor.handles.push(hit);
                let response = f.target(ID + cmd as u64, hit, label, true, Role::Button);
                if response.clicked {
                    action = Some(cmd);
                }
                let paper = if response.pressed {
                    metro::BLUE
                } else {
                    metro::BLACK
                };
                let ink = metro::WHITE.opacity(pose.alpha);
                let size = 32. * pose.scale;
                let circle = metro::center(hit, size);
                f.paint_rect(circle, size * 0.5, paper.opacity(pose.alpha));
                let mut ui = metro::Phone::<()>::new(ink);
                ui.commands.push(DrawCommand::Outline {
                    bounds: circle,
                    radius: size * 0.5,
                    width: 2.,
                    color: ink,
                });
                let mut line = |a: f32, b: f32, c: f32, d: f32| {
                    ui.line(
                        [x + a * pose.scale, y + b * pose.scale],
                        [x + c * pose.scale, y + d * pose.scale],
                        2.,
                        ink,
                    )
                };
                if matches!(cmd, Action::Unpin) {
                    // Crossed pushpin.
                    line(-7., 7., 3., -3.);
                    line(0., -7., 7., 0.);
                    line(-5., -3., 3., 5.);
                    line(-1., -5., -4., -2.);
                    line(5., 1., 2., 4.);
                    line(-7., -7., 7., 7.);
                } else {
                    let s = if *span == Span::Wide { -1. } else { 1. };
                    line(-5. * s, -5. * s, 5. * s, 5. * s);
                    line(5. * s, 5. * s, -2. * s, 5. * s);
                    line(5. * s, 5. * s, 5. * s, -2. * s);
                }
                f.replay_paint(&ui.commands);
            }
        }
        let Some(action) = action else { return };
        let mut cells = if board != StartGrid::Free {
            vec![]
        } else {
            self.start_editor.positions(&pins)
        };
        match action {
            Action::Pin => {
                if board == StartGrid::Free {
                    let mut trial = spans(&pins);
                    trial.push(Span::Square);
                    cells.push([0, 0]);
                    'slot: for y in 0..=pins.len() * 4 {
                        for x in 0..=4 {
                            cells[pins.len()] = [x, y];
                            if Grid::valid(&trial, &cells) {
                                break 'slot;
                            }
                        }
                    }
                }
                pins.push((app.clone(), Span::Square));
            }
            Action::Unpin => {
                let i = index.unwrap();
                let (_, span) = pins.remove(i);
                if board == StartGrid::Free {
                    let [_, row] = cells.remove(i);
                    let sizes = spans(&pins);
                    Grid::close_strip(&sizes, &mut cells, row, span.cells().1);
                    if !Grid::valid(&sizes, &cells) {
                        cells = Grid::pack_cells(sizes);
                    }
                }
            }
            Action::Resize => {
                let i = index.unwrap();
                pins[i].1 = match pins[i].1 {
                    Span::Small => Span::Square,
                    Span::Square => Span::Wide,
                    _ if board == StartGrid::Groups => Span::Square,
                    _ => Span::Small,
                };
                if board == StartGrid::Free {
                    cells = Grid::resized(&spans(&pins), &cells, i);
                }
            }
        }
        if !self.save_tiles(pins, cells, now) {
            return;
        }
        match action {
            Action::Pin => {
                self.reveal_selected_tile(view, now);
                self.start_editor.finish();
                self.drawer_open = false;
                self.drawer_search.clear();
                self.drawer_anim.set(0., now, 0.26, 0.2);
            }
            Action::Unpin => {
                self.start_editor.transition(Change::Unpin, app, now);
                self.start_editor.selected = None;
                self.start_editor.handles.clear();
                if list || self.start_pins().is_empty() {
                    self.start_editor.finish();
                }
            }
            Action::Resize => {
                self.start_editor.transition(Change::Resize, app, now);
                if list {
                    self.start_editor.finish();
                } else {
                    self.reveal_selected_tile(view, now);
                }
            }
        }
        f.continuous(view);
    }
}

#[derive(Clone, Copy)]
enum Action {
    Pin,
    Unpin,
    Resize,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(editor: &mut Editor, time: f64, scale: f32, tiles: &[Tile]) -> Vec<Painted> {
        let view = metro::rect(0., 0., 450., 800.);
        let mut ui = Ui::default();
        let mut output = vec![];
        ui.frame(
            Input {
                time,
                ..Default::default()
            },
            view,
            0.,
            |f| {
                output = editor.paint_tiles(f, view, tiles.to_vec(), time, scale);
            },
        );
        output.sort_by_key(|tile| tile.index);
        output
    }

    #[test]
    fn held_face_and_selection_match_libbhoo_frame_samples() {
        let mut editor = Editor::default();
        let tiles = [
            (
                HomeApp::Builtin(AppId::Phone),
                metro::rect(10., 36., 143., 143.),
                Span::Square,
            ),
            (
                HomeApp::Builtin(AppId::Camera),
                metro::rect(158., 36., 143., 143.),
                Span::Square,
            ),
        ];
        editor.select(tiles[0].0.clone(), tiles[0].1, false, 1.);
        let mut reference = edit::EditMotion::default();
        reference.set(true, 1000., false);
        for frame in 0..=15 {
            let time = 1. + frame as f64 / 15.;
            let painted = sample(&mut editor, time, 1., &tiles);
            for (i, face) in painted.iter().enumerate() {
                let target = edit::tile_bounds(
                    tiles[i].1,
                    [225., 400.],
                    reference.value(time * 1000.),
                    i == 0,
                );
                assert!((face.tile.1.width - target.width).abs() < 0.001);
                assert!((face.face_scale * 143. - target.width).abs() < 0.001);
            }
            assert_eq!(painted[0].shade, 0.);
            assert!((painted[1].shade - 0.45 * reference.dim(time * 1000.)).abs() < 0.001);
        }
        editor.select(tiles[1].0.clone(), tiles[1].1, false, 2.);
        for frame in 0..=6 {
            let time = frame as f64 / 15.;
            let painted = sample(&mut editor, 2. + time, 1., &tiles);
            let focus = edit::selection((time * 1000.) as f32);
            assert!((painted[0].face_scale - (1. - 0.17 * focus.expansion)).abs() < 0.001);
            assert!((painted[1].face_scale - (0.83 + 0.17 * focus.expansion)).abs() < 0.001);
            assert!((painted[0].shade - 0.45 * focus.brightness).abs() < 0.001);
        }
        editor.finish();
        reference.set(false, 2500., false);
        for frame in 0..=8 {
            let time = 2.5 + frame as f64 / 15.;
            let painted = sample(&mut editor, time, 1., &tiles);
            assert_eq!(painted[1].face_scale, 1.);
            assert_eq!(painted[1].shade, 0.);
            assert!(
                (painted[0].face_scale - (1. - 0.17 * reference.value(time * 1000.))).abs() < 0.001
            );
        }
    }

    #[test]
    fn drop_and_unpin_use_independent_libbhoo_clocks() {
        let mut editor = Editor::default();
        let app = HomeApp::Builtin(AppId::Phone);
        let rect = metro::rect(10., 36., 143., 143.);
        let tiles = [(app.clone(), rect, Span::Square)];
        editor.select(app.clone(), rect, false, 0.);
        sample(&mut editor, 0., 1., &tiles);
        editor.drag = Some([300., 500.]);
        let carried = sample(&mut editor, 1., 1., &tiles);
        assert_eq!(carried[0].alpha, edit::CARRY_ALPHA);
        editor.end_drag();
        editor.transition(Change::Drop, app.clone(), 1.);
        let end = edit::tile_bounds(rect, [225., 400.], 1., true);
        for frame in 0..=13 {
            let progress = edit::drop_progress(frame as f32 / 13., true);
            let expected = lerp_rect(carried[0].tile.1, end, progress, progress);
            let painted = sample(&mut editor, 1. + frame as f64 / 15., 1., &tiles);
            assert!((painted[0].tile.1.y - expected.y).abs() < 0.001);
        }
        editor.transition(Change::Unpin, app, 2.);
        editor.selected = None;
        let ghost = sample(&mut editor, 2.2, 1., &[]);
        assert!(ghost[0].ghost);
        assert_eq!(ghost[0].face_scale, edit::unpin(200.).scale);
        assert!(sample(&mut editor, 2.5, 1., &[]).is_empty());
        assert!(sample(&mut editor, 2.5, 0., &[]).is_empty());
        assert!(editor.transition.is_none());
    }

    #[test]
    fn tile_layout_round_trip() {
        let pins = vec![
            (
                HomeApp::Desktop("org.example.Test.desktop".into()),
                Span::Wide,
            ),
            (HomeApp::Builtin(AppId::Clock), Span::Small),
        ];
        let cells = vec![[2, 1], [0, 4]];
        let encoded = Editor::encode(&pins, Some(&cells));
        assert_eq!(
            Editor::parse(&encoded, StartGrid::Free),
            Some((pins.clone(), cells))
        );
        let old = Editor::encode(&pins, None);
        assert_eq!(
            Editor::parse(&old, StartGrid::Wp8),
            Some((pins.clone(), vec![]))
        );
        assert!(Editor::parse(&encoded, StartGrid::Wp8).is_none());
        assert_eq!(
            Editor::parse(&old, StartGrid::Free),
            Some((pins.clone(), Grid::pack_cells(spans(&pins))))
        );
        assert_eq!(
            Editor::parse("1\n", StartGrid::Groups),
            Some((vec![], vec![]))
        );
        assert!(Editor::parse(&old, StartGrid::Groups).is_none());
        assert!(
            Editor::parse("1\nwide\tdesktop\ta\nwide\tdesktop\ta\n", StartGrid::Groups).is_none()
        );
        assert!(Editor::parse("2\n4\t0\twide\tdesktop\ta\n", StartGrid::Free).is_none());
        assert!(
            Editor::parse(
                "2\n0\t0\twide\tdesktop\ta\n1\t1\tsmall\tdesktop\tb\n",
                StartGrid::Free
            )
            .is_none()
        );
    }
}
