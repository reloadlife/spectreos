use super::*;
use bhoo::systems::metro::{
    BLACK, Phone,
    wp8::{self, LaunchPlane, Phase, Transition},
};

pub(super) const OPEN_SECONDS: f64 = wp8::LAUNCH_END as f64 / 1000.;
pub(super) const SETTINGS_SECONDS: f64 = wp8::END81 as f64 / 1000.;
pub(super) const RETURN_SECONDS: f64 = wp8::RETURN_END as f64 / 1000.;

// LaunchPlane emits exactly one transform and layer. Keep the system strips outside both.
pub(super) fn project(
    f: &mut Frame<'_>,
    plane: LaunchPlane,
    area: Rect,
    draw: impl FnOnce(&mut Frame<'_>),
) {
    if plane.bounds(area).is_none() {
        return;
    }
    let mut ui = Phone::<()>::new(BLACK);
    plane.begin(&mut ui, area);
    f.replay_paint(&ui.commands);
    draw(f);
    f.pop_layer();
    f.pop_transform();
}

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
        let settings = matches!(target, LaunchTarget::Builtin(AppId::Settings));
        let transition = if settings {
            Transition::Staggered
        } else {
            Transition::Classic
        };
        let age = progress * transition.duration();
        let phase = if from_shade {
            Phase::Plane(LaunchPlane::tile(
                app_rect,
                wp8::turn81(progress * wp8::ENTRY81),
            ))
        } else {
            transition.sample(app_rect, age, !settings, f.reduced_motion())
        };
        f.without_input(true, |f| {
            if !from_shade {
                f.paint_rect(phone, 0., BLACK);
            }
            match phase {
                Phase::Tiles => {
                    let status = app_rect.y - phone.y;
                    let nav = phone.height - status - app_rect.height;
                    self.render_home_layer(f, phone, status, nav, None, now, text, None);
                }
                Phase::Gap => {}
                Phase::Plane(plane) => project(f, plane, app_rect, |f| {
                    self.paint_launch_content(f, target, phone, app_rect, text);
                }),
                Phase::Bands(elapsed)
                    if self.settings_app.current_page() == settings::SettingsPage::Home =>
                {
                    self.settings_app.set_phone_entrance(Some(elapsed));
                    self.paint_launch_content(f, target, phone, app_rect, text);
                    self.settings_app.set_phone_entrance(None);
                }
                Phase::Bands(elapsed) => project(
                    f,
                    LaunchPlane::tile(app_rect, wp8::turn81(elapsed)),
                    app_rect,
                    |f| {
                        self.paint_launch_content(f, target, phone, app_rect, text);
                    },
                ),
                _ => self.paint_launch_content(f, target, phone, app_rect, text),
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
        let age = progress * wp8::RETURN_END;
        f.without_input(true, |f| {
            self.render_home_layer(f, phone, status, nav, None, now, text, None);
            let Phase::Returning(turn) =
                Transition::Return.sample(app_rect, age, true, f.reduced_motion())
            else {
                return;
            };
            project(
                f,
                LaunchPlane::app(app_rect, turn),
                app_rect,
                |f| match target {
                    LaunchTarget::Builtin(app) => {
                        self.paint_overview_app(f, app, phone, app_rect, phone, 0., text)
                    }
                    LaunchTarget::Desktop(idx) => {
                        let frame =
                            self.wayland_task_frame(TaskEntry::Desktop(idx))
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
                },
            );
        });
    }
}
