use super::*;
use bhoo::systems::metro::{BLACK, motion};

// The last Start row disappears at frame 16. Let the app overlap the departing rows.
pub(super) const OPEN_SECONDS: f64 = 0.52;
pub(super) const RETURN_SECONDS: f64 = motion::START_RETURN_MS as f64 / 1000.;

impl<E: EmbeddedApps> LauncherDemo<E> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn metro_launch(
        &mut self,
        f: &mut Frame<'_>,
        target: LaunchTarget,
        phone: Rect,
        app_rect: Rect,
        progress: f32,
        from_shade: bool,
        now: f64,
        text: &mut String,
    ) {
        let age = progress * OPEN_SECONDS as f32 * 1000.;
        let pose = if f.reduced_motion() {
            motion::Pose::default()
        } else if from_shade {
            motion::app_entry(progress * 300.)
        } else {
            motion::app_entry(age - 115.)
        };
        f.without_input(true, |f| {
            if !from_shade {
                f.paint_rect(phone, 0., BLACK);
                if pose.alpha < 1. {
                    let status = app_rect.y - phone.y;
                    let nav = phone.height - status - app_rect.height;
                    self.render_home_layer(f, phone, status, nav, None, now, text, None);
                    f.paint_rect(phone, 0., BLACK.opacity((age / 240.).clamp(0., 1.)));
                }
            }
            if pose.alpha > 0.001 {
                let center = [phone.x + phone.width * 0.5, phone.y + phone.height * 0.5];
                f.push_transform(center, [0.; 2], [pose.scale; 2], 0.);
                f.push_layer(phone, pose.alpha);
                self.paint_launch_content(f, target, phone, app_rect, text);
                f.pop_layer();
                f.pop_transform();
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn metro_return(
        &mut self,
        f: &mut Frame<'_>,
        target: LaunchTarget,
        phone: Rect,
        app_rect: Rect,
        progress: f32,
        now: f64,
        text: &mut String,
    ) {
        let status = app_rect.y - phone.y;
        let nav = phone.height - status - app_rect.height;
        let pose = motion::app_exit(progress * motion::START_RETURN_MS);
        f.without_input(true, |f| {
            self.render_home_layer(f, phone, status, nav, None, now, text, None);
            if pose.alpha <= 0.001 || f.reduced_motion() {
                return;
            }
            let center = [phone.x + phone.width * 0.5, phone.y + phone.height * 0.5];
            f.push_layer(phone, pose.alpha);
            f.push_transform(center, [0.; 2], [pose.scale; 2], 0.);
            match target {
                LaunchTarget::Builtin(app) => {
                    self.paint_overview_app(f, app, phone, app_rect, phone, 0., text)
                }
                LaunchTarget::Desktop(idx) => {
                    let frame = self
                        .wayland_task_frame(TaskEntry::Desktop(idx))
                        .or_else(|| {
                            let entry = self.desktop_registry.apps.get(idx)?;
                            self.wayland_exit_frame
                                .as_ref()
                                .and_then(|(id, frame)| (id == &entry.id).then_some(frame))
                        });
                    if let Some(frame) = frame {
                        self.paint_wayland_window_frame(f, phone, app_rect, frame);
                    } else {
                        self.paint_desktop_launch_splash(f, idx, phone);
                    }
                }
            }
            f.pop_transform();
            f.pop_layer();
        });
    }
}
