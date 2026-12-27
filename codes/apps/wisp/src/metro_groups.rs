//! Windows 8 grouped Start, using libbhoo's Metro grid, pager and semantic zoom.
use super::metro_home::StartLayout;
use super::*;
use bhoo::systems::metro::{self, Span, groups, layout};

const ID: u64 = LAUNCHER_ID + 46_000;
const GAP: f32 = 8.;

#[derive(Default)]
pub(super) struct State {
    pager: layout::Pager,
    zoom: groups::Zoom,
    pub directory: bool,
    pitch: f32,
    count: usize,
    scale: f32,
    scroll: f32,
}

impl State {
    fn ms(&self, now: f64) -> f64 {
        now * 1000. / self.scale.max(0.01) as f64
    }

    pub fn reveal(&mut self, layout: &StartLayout, now: f64) {
        if let Some(page) = layout.selected_page {
            self.pager
                .select(page, layout.groups.len(), self.ms(now), self.scale == 0.);
        }
    }

    pub fn drag(&mut self, dx: f32, now: f64) {
        self.pager.drag(dx, self.pitch, self.count, self.ms(now));
    }

    pub fn release(&mut self, dx: f32, vx: f32, cancelled: bool, now: f64) {
        let travel = dx + vx * 0.1;
        let commit = !cancelled && travel.abs() > self.pitch * 0.23;
        self.pager
            .release(travel, commit, self.count, self.ms(now), self.scale == 0.);
    }

    pub fn can_go_back(&self) -> bool {
        self.directory || self.pager.selected() != 0
    }

    pub fn back(&mut self, now: f64) -> bool {
        if self.directory {
            self.directory = false;
            self.zoom.restore(self.ms(now), self.scale == 0.);
        } else if self.pager.selected() != 0 {
            self.home(now);
        } else {
            return false;
        }
        true
    }

    pub fn home(&mut self, now: f64) {
        if self.directory {
            self.back(now);
        }
        self.pager
            .select(0, self.count, self.ms(now), self.scale == 0.);
    }

    pub fn prepare(&mut self, f: &mut Frame<'_>, view: Rect, now: f64, scale: f32, enabled: bool) {
        if self.scale != scale {
            self.pager.finish();
            self.zoom.finish();
            self.scale = scale;
        }
        let ms = self.ms(now);
        if enabled && !self.directory && f.scroll_y(view) != 0. {
            let next = if f.scroll_y(view) > 0. {
                self.pager.selected() + 1
            } else {
                self.pager.selected().saturating_sub(1)
            };
            self.pager.select(next, self.count, ms, scale == 0.);
        }
        if self.pager.active(ms) || self.zoom.active(ms) {
            f.continuous(view);
        }
    }

    pub fn header(
        &mut self,
        f: &mut Frame<'_>,
        view: Rect,
        layout: &StartLayout,
        now: f64,
        ink: Color,
    ) {
        self.count = layout.groups.len();
        self.pitch = layout.pitch;
        let ms = self.ms(now);
        if self.pager.selected() >= self.count {
            self.pager
                .select(self.count.saturating_sub(1), self.count, ms, true);
        }
        let button = metro::rect(view.x + view.width - 68., view.y + 6., 52., 52.);
        let header = metro::rect(view.x + 18., view.y + 4., view.width - 94., 56.);
        let name = if self.directory {
            "Groups"
        } else {
            &layout.groups[self.pager.selected()]
        };
        f.styled_text(header, name, ink, text_style(35., 300, 0));
        f.paint_system_icon(
            button.inset(12.),
            if self.directory {
                SysIcon::Close
            } else {
                SysIcon::AppsGrid
            },
            ink,
        );
        if f.target(
            ID,
            button,
            if self.directory {
                "Close groups"
            } else {
                "Groups"
            },
            true,
            Role::Button,
        )
        .clicked
        {
            self.directory = !self.directory;
            self.scroll = 0.;
            self.zoom.set(
                self.directory,
                [button.x + 26., button.y + 26.],
                ms,
                self.scale == 0.,
            );
            f.continuous(view);
        }
    }

    pub fn show_directory(
        &mut self,
        f: &mut Frame<'_>,
        view: Rect,
        layout: &StartLayout,
        now: f64,
        ink: Color,
    ) {
        let ms = self.ms(now);
        let frame = self.zoom.frame(self.directory, ms, view);
        let area = metro::rect(
            view.x + 18.,
            view.y + 68.,
            view.width - 36.,
            (view.height - 78.).max(1.),
        );
        let columns = ((area.width + GAP) / 152.).floor().max(1.) as usize;
        let grid = layout::GridView::new(area, columns, 84., GAP);
        let max = grid.scroll(self.count, 0.).limit;
        self.scroll = self.scroll.min(max);
        f.scroll_viewport(ID + 1, area, &mut self.scroll, max);
        let pose = frame.directory;
        let mut ui = metro::Phone::<()>::new(metro::BLUE);
        f.within(area, |f| {
            for (index, label) in layout.groups.iter().enumerate() {
                let mut cell = grid.cell(index);
                cell.y -= self.scroll;
                let cell = frame.project(cell, pose);
                if cell.y + cell.height <= area.y || cell.y >= area.y + area.height {
                    continue;
                }
                ui.fill(cell, color(index).opacity(pose.alpha));
                ui.text(
                    cell.inset(10.),
                    label,
                    19.,
                    metro::WHITE.opacity(pose.alpha),
                    0,
                );
                if index == self.pager.selected() {
                    ui.stroke(cell, ink.opacity(pose.alpha), 2.);
                }
                if f.target(ID + 2 + index as u64, cell, label, true, Role::Button)
                    .clicked
                {
                    self.pager.select(index, self.count, ms, true);
                    self.back(now);
                    f.continuous(view);
                }
            }
            f.replay_paint(&ui.commands);
        });
    }

    pub fn restore_pose(&self, now: f64, view: Rect) -> Option<(Rect, f32, f32)> {
        let ms = self.ms(now);
        if !self.zoom.active(ms) {
            return None;
        }
        let z = self.zoom.frame(false, ms, view);
        Some((z.pivot, z.detail.scale, z.detail.alpha))
    }
}

pub(super) fn color(index: usize) -> Color {
    const COLORS: [Color; 8] = [
        Color(0, 128, 112, 255),
        Color(0, 104, 181, 255),
        Color(179, 27, 82, 255),
        Color(94, 57, 171, 255),
        Color(0, 119, 145, 255),
        Color(197, 67, 18, 255),
        Color(41, 125, 39, 255),
        Color(145, 38, 151, 255),
    ];
    COLORS[index % COLORS.len()]
}

impl<E: EmbeddedApps> LauncherDemo<E> {
    pub(super) fn grouped_layout(&self, view: Rect, pinned: Vec<(HomeApp, Span)>) -> StartLayout {
        let available = (view.height - 132.).max(80.);
        let width = (view.width - 54.).max(80.);
        let cols = ((width + GAP) / 155.).floor().clamp(2., 6.) as usize;
        let rows = ((available + GAP) / 150.).round().clamp(1., 5.) as usize;
        let side = ((width + GAP) / cols as f32).min((available + GAP) / rows as f32) - GAP;
        let pitch = (side + GAP) * cols as f32 + 18.;
        let mut groups = Vec::new();
        let mut pages = Vec::new();
        let mut selected_page = None;
        let others: Vec<_> = self
            .drawer_items("")
            .iter()
            .map(DrawerItem::shortcut)
            .filter(|item| !pinned.iter().any(|(app, _)| app == item))
            .map(|app| (app, Span::Square))
            .collect();
        for (label, items) in [("Pinned", pinned), ("Apps", others)] {
            let first = pages.len();
            let mut slot = 0;
            for (app, span) in items {
                let w = if span == Span::Wide { 2 } else { 1 };
                if slot % cols + w > cols {
                    slot += cols - slot % cols;
                }
                if slot >= cols * rows {
                    slot = 0;
                }
                if slot == 0 {
                    pages.push(Vec::new());
                }
                if self.start_editor.selected.as_ref() == Some(&app) {
                    selected_page = Some(pages.len() - 1);
                }
                pages.last_mut().unwrap().push((app, span, slot, w));
                slot += w;
            }
            let count = pages.len() - first;
            for i in 1..=count {
                groups.push(if count == 1 {
                    label.to_owned()
                } else {
                    format!("{label} {i}")
                });
            }
        }
        if groups.is_empty() {
            groups.push("Pinned".into());
        }
        let position = self
            .tile_groups
            .pager
            .position(self.tile_groups.ms(self.last_frame_time))
            .clamp(0., groups.len().saturating_sub(1) as f32);
        let pivot = layout::Pivot::new(
            metro::rect(view.x + 18., view.y + 66., pitch, available),
            position,
        );
        let mut apps = Vec::new();
        for (page, items) in pages.into_iter().enumerate() {
            let area = pivot.page(page);
            if area.x >= view.x + view.width || area.x + pitch <= view.x {
                continue;
            }
            let grid = layout::GridView::new(
                Rect {
                    width: pitch - 18. - GAP,
                    ..area
                },
                cols,
                side,
                GAP,
            );
            for (app, span, slot, w) in items {
                let cell = grid.span(slot % cols, slot / cols, w, 1);
                apps.push((app, cell, span));
            }
        }
        let all_apps = metro::rect(view.x + 10., view.y + view.height - 58., 52., 52.);
        StartLayout {
            apps,
            groups,
            pitch,
            selected_page,
            all_apps,
            limit: 0.,
        }
    }
}
