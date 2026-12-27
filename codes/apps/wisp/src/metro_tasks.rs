use super::*;
use bhoo::systems::metro::{
    self, Phone, Symbol,
    tasks::{self, Card, Preview},
};

impl<E: EmbeddedApps> LauncherDemo<E> {
    pub(super) fn metro_tasks(
        &mut self,
        f: &mut Frame<'_>,
        phone: Rect,
        body: Rect,
        now: f64,
        text: &mut String,
    ) {
        let scale = phone.width.max(1.) / 360.;
        let height = body.height / scale;
        let progress = self.overview_anim.value.clamp(0., 1.);
        let pitch = tasks::PITCH * scale;
        let maximum = self.tasks.len().saturating_sub(1) as f32 * pitch;
        self.last_overview_rect = body;
        self.last_overview_step = pitch;
        self.last_overview_max = maximum;
        if let Some(task) = self.overview_focus_task.take()
            && let Some(index) = self.tasks.iter().position(|&entry| entry == task)
        {
            self.overview_scroll = index as f32 * pitch;
        }
        if !matches!(self.gesture, ActiveGesture::OverviewHorizontal { .. }) {
            self.overview_scroll = self.overview_scroll.clamp(0., maximum);
        }
        let screen = |r: Rect| {
            metro::rect(
                body.x + r.x * scale,
                body.y + r.y * scale,
                r.width * scale,
                r.height * scale,
            )
        };
        let mut selected = None;
        let mut close = None;
        let mut ui = Phone::new(metro::BLUE);
        f.paint_rect(phone, 0., metro::BLACK);
        if self.tasks.is_empty() {
            f.styled_text(
                body,
                "No recent apps",
                metro::WHITE,
                text_style(24., 300, 1),
            );
        }
        f.within(body, |f| {
            for i in 0..self.tasks.len() {
                let task = self.tasks[i];
                let dy = match self.gesture {
                    ActiveGesture::OverviewVertical {
                        task_idx, offset_y, ..
                    } if task_idx == i => offset_y,
                    _ => self
                        .overview_vertical_settle
                        .as_ref()
                        .filter(|(entry, _, _)| *entry == task)
                        .map_or(0., |(_, slide, _)| slide.value),
                };
                let card = Card::at(
                    height,
                    progress,
                    self.overview_scroll / scale - i as f32 * tasks::PITCH,
                    dy / scale,
                );
                let surface = screen(card.surface);
                if surface.intersect(body).width <= 0. {
                    continue;
                }
                let name = match task {
                    TaskEntry::Single(id) => id.name(),
                    TaskEntry::Desktop(idx) => self
                        .desktop_registry
                        .apps
                        .get(idx)
                        .map_or("App", |e| e.name.as_str()),
                    TaskEntry::SplitPair(..) => "Split screen",
                };
                ui.begin_frame(metro::BLUE);
                ui.task_card(
                    card,
                    Preview {
                        label: name,
                        icon: Symbol::Icon(SysIcon::AppsGrid),
                        light: false,
                        commands: &[],
                    },
                    [false, true],
                );
                f.push_transform([0.; 2], [body.x, body.y], [scale; 2], 0.);
                f.replay_paint(&ui.commands);
                f.pop_transform();
                self.last_overview_cards.push((i, surface));
                for target in &ui.targets {
                    let id = SHELL_ID + 90000 + i as u64 * 2 + u64::from(target.action);
                    if f.target(id, screen(target.bounds), &target.label, true, Role::Button)
                        .clicked
                    {
                        if target.action {
                            close = Some(i);
                        } else {
                            selected = Some((task, surface));
                        }
                    }
                }
                f.without_input(true, |f| {
                    if let TaskEntry::Single(id) = task {
                        self.paint_overview_app(f, id, phone, body, surface, 0., text);
                    } else if let Some(image) = self.wayland_task_frame(task) {
                        f.paint_image(surface, image, ImageFit::Contain, 0.);
                    } else {
                        f.paint_rect(surface, 0., metro::SURFACE);
                        f.styled_text(
                            surface,
                            &ui.targets[0].label,
                            metro::WHITE,
                            text_style(15., 400, 1),
                        );
                    }
                });
            }
        });
        if let Some(index) = close {
            self.dismiss_overview_task(index, now);
        } else if let Some((task, origin)) = selected {
            self.reopen_overview_task(task, origin, 0., now);
        }
    }
}
