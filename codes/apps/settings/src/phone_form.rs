//! Native Phone Settings composition from libbhoo/examples/wp_settings.rs.
//! The Wisp page stack owns navigation, preferences, and the extra device actions.
use super::*;
use bhoo::systems::metro::{
    Phone, PressFeedback,
    app::{CommandBar, Form},
    controls::{Button, Plane},
    layout::{Insets, MetroPage, Theme, Type},
    motion::Switches,
    slider::{Rail, Scale, Slider},
};

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Category(usize),
    Search,
    Light,
    Large,
    Back,
    Style,
    Background,
    Wallpaper,
    Brightness,
    Adaptive,
    Night,
    Timeout,
    Rotate,
    AlwaysOn,
    Emoji,
}

impl Action {
    fn id(self) -> u64 {
        match self {
            Self::Category(i) => 20 + i as u64,
            Self::Search => 1,
            Self::Back => 100,
            Self::Light => 332,
            Self::Large => 340,
            Self::Style => 337,
            Self::Background => 339,
            Self::Wallpaper => 349,
            Self::Brightness => 330,
            Self::Adaptive => 331,
            Self::Night => 333,
            Self::Timeout => 334,
            Self::Rotate => 335,
            Self::AlwaysOn => 336,
            Self::Emoji => 338,
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    switches: Switches<Action>,
    large: bool,
    press: Option<PressFeedback>,
}

impl State {
    pub(super) fn theme(&self, dark: bool) -> Theme {
        Theme {
            plane: if dark { Plane::Dark } else { Plane::Light },
            text_scale: if self.large { 1.35 } else { 1. },
            ..Theme::default()
        }
    }
}

pub(super) fn layout(bounds: Rect, theme: Theme, detail: bool) -> MetroPage {
    MetroPage::new(
        bounds,
        Insets::default(),
        theme.line(Type::Title) + 24.,
        if detail {
            CommandBar::measure(bounds.width - 32., 1, theme) + 16.
        } else {
            0.
        },
        0.,
    )
}

fn back(ui: &mut Phone<Action>, page: &MetroPage, theme: Theme) {
    CommandBar(Insets::xy(16., 8.).apply(page.commands)).show(ui, theme, &[("Back", Action::Back)]);
}

fn present(
    f: &mut Frame<'_>,
    id: u64,
    ui: Phone<Action>,
    mut feedback: Option<&mut Option<PressFeedback>>,
) -> Option<Action> {
    if let Some(press) = feedback.as_deref_mut() {
        *press = None;
    }
    f.replay_paint(&ui.commands);
    let mut clicked = None;
    for target in ui.targets {
        let (role, label) = match target.action {
            Action::Back => (Role::Button, "Navigate up"),
            Action::Brightness => (Role::Slider, "Brightness"),
            Action::Light
            | Action::Large
            | Action::Adaptive
            | Action::Night
            | Action::Rotate
            | Action::AlwaysOn => (
                Role::Switch,
                target.label.split(',').next().unwrap_or_default(),
            ),
            _ => (Role::Button, target.label.as_str()),
        };
        let response = f.target(id + target.action.id(), target.bounds, label, true, role);
        if response.pressed
            && let Some(press) = feedback.as_deref_mut()
        {
            *press = Some(PressFeedback {
                bounds: target.bounds,
                down: true,
                compression: 1.,
            });
            f.continuous(target.bounds);
        }
        if response.clicked || (target.action == Action::Brightness && response.pressed) {
            clicked = Some(target.action);
        }
    }
    clicked
}

impl SettingsApp {
    pub(super) fn form_home(
        &mut self,
        f: &mut Frame<'_>,
        bounds: Rect,
        id: u64,
        dark: bool,
        scroll: Option<f32>,
        categories: &[super::phone_home::Category<'_>],
    ) -> SettingsAction {
        let theme = self.phone_form.theme(dark);
        let mut ui = Phone::new(theme.accent);
        if !f.input().released && !f.input().cancelled && !f.input().blurred {
            ui.press = self.phone_form.press;
        }
        let page = layout(bounds, theme, false);
        let mut limit = 0.;
        page.compose(&mut ui, theme, "settings", |ui, body| {
            let viewer = Form::scroll(ui, body, theme, scroll.unwrap_or(self.scroll), |form| {
                form.text("system", Type::Section);
                if let Some(i) = categories
                    .iter()
                    .position(|c| c.0 == Some(SettingsPage::Display))
                {
                    form.button("Display", Button::Primary, Action::Category(i));
                }
                form.button("Search settings", Button::Standard, Action::Search);
                for (i, category) in categories.iter().enumerate() {
                    if category.0 != Some(SettingsPage::Display) {
                        form.button(category.3, Button::Standard, Action::Category(i));
                    }
                }
            });
            limit = viewer.limit;
        });
        if scroll.is_none() {
            self.last_max_scroll = limit;
            self.scroll = self.scroll.clamp(0., limit);
            f.scroll_viewport(id + 5, page.content, &mut self.scroll, limit);
        }
        match present(f, id, ui, Some(&mut self.phone_form.press)) {
            Some(Action::Search) => self.open_search(f.time()),
            Some(Action::Category(i)) => {
                if let Some(page) = categories[i].0.clone() {
                    self.navigate(page, f.time());
                } else {
                    return SettingsAction::OpenWallpaperStyle;
                }
            }
            _ => {}
        }
        SettingsAction::None
    }

    pub(super) fn form_display(
        &mut self,
        f: &mut Frame<'_>,
        bounds: Rect,
        id: u64,
        sys: &mut SystemState,
        scroll: Option<f32>,
    ) -> SettingsAction {
        let now = f.time();
        let ms = now * 1000. / f64::from(sys.anim_scale().max(0.01));
        let reduced = f.reduced_motion() || sys.anim_scale() <= 0.01;
        let theme = self.phone_form.theme(sys.dark_theme);
        let mut ui = Phone::new(theme.accent);
        if !f.input().released && !f.input().cancelled && !f.input().blurred {
            ui.press = self.phone_form.press;
        }
        let page = layout(bounds, theme, true);
        let state = &mut self.phone_form;
        state.switches.tick(ms, reduced);
        let mut limit = 0.;
        let mut rail = None;
        page.compose(&mut ui, theme, "display", |ui, body| {
            let viewer = Form::scroll(ui, body, theme, scroll.unwrap_or(self.sub_scroll), |form| {
                let toggle = |form: &mut Form<'_, Action>, name: &str, value, action| {
                    form.toggle_at(
                        name,
                        value,
                        state.switches.position(action, value, ms),
                        action,
                    );
                };
                form.text("appearance", Type::Section);
                toggle(form, "Light theme", !sys.dark_theme, Action::Light);
                toggle(form, "Large text", state.large, Action::Large);
                form.button("System style", Button::Standard, Action::Style)
                    .button("Start background", Button::Standard, Action::Background)
                    .button("Choose wallpaper", Button::Standard, Action::Wallpaper)
                    .button("Screen timeout", Button::Standard, Action::Timeout)
                    .text(
                        &format!("Brightness · {:.0}%", sys.brightness * 100.),
                        Type::Body,
                    )
                    .child(Theme::CONTROL, |ui, r| {
                        let track = Rail {
                            left: r.x + 8.,
                            right: r.x + r.width - 8.,
                            y: r.y + r.height / 2.,
                        };
                        let slider = Slider::new(
                            Scale {
                                min: 15,
                                max: 100,
                                step: 1,
                            },
                            (sys.brightness * 100.).round() as i32,
                        );
                        ui.slider(
                            track,
                            &slider,
                            ms,
                            !sys.dark_theme,
                            "Brightness",
                            Action::Brightness,
                        );
                        rail = Some(track);
                    });
                toggle(
                    form,
                    "Adaptive brightness",
                    sys.auto_brightness,
                    Action::Adaptive,
                );
                toggle(form, "Night Light", sys.night_light, Action::Night);
                toggle(form, "Auto-rotate screen", sys.auto_rotate, Action::Rotate);
                toggle(
                    form,
                    "Always show time and info (AOD)",
                    sys.aod,
                    Action::AlwaysOn,
                );
                form.button("Emoji font", Button::Standard, Action::Emoji);
            });
            limit = viewer.limit;
        });
        back(&mut ui, &page, theme);
        if scroll.is_none() {
            self.last_max_scroll = limit;
            self.sub_scroll = self.sub_scroll.clamp(0., limit);
            f.scroll_viewport(id + 101, page.content, &mut self.sub_scroll, limit);
        }
        if state.switches.active(ms) {
            f.continuous(bounds);
        }
        let Some(action) = present(f, id, ui, Some(&mut state.press)) else {
            return SettingsAction::None;
        };
        let toggle = match action {
            Action::Light => {
                sys.dark_theme = !sys.dark_theme;
                Some(!sys.dark_theme)
            }
            Action::Large => {
                state.large = !state.large;
                Some(state.large)
            }
            Action::Adaptive => {
                sys.auto_brightness = !sys.auto_brightness;
                Some(sys.auto_brightness)
            }
            Action::Night => {
                sys.night_light = !sys.night_light;
                Some(sys.night_light)
            }
            Action::Rotate => {
                sys.auto_rotate = !sys.auto_rotate;
                Some(sys.auto_rotate)
            }
            Action::AlwaysOn => {
                sys.aod = !sys.aod;
                Some(sys.aod)
            }
            _ => None,
        };
        if let Some(value) = toggle {
            state.switches.settle(action, value, ms, reduced);
            f.continuous(bounds);
        }
        match action {
            Action::Back => {
                self.go_back(now);
            }
            Action::Style | Action::Timeout => {
                self.dialog = if action == Action::Style {
                    SettingsDialog::SystemStyle
                } else {
                    SettingsDialog::ScreenTimeout
                };
                self.dialog_start = now;
            }
            Action::Background => {
                let next = (background_index(sys.start_background) + 1) % BACKGROUNDS.len();
                sys.start_background = BACKGROUNDS[next].0;
                return SettingsAction::ShowToast(BACKGROUNDS[next].2.into());
            }
            Action::Wallpaper => return SettingsAction::OpenWallpaperStyle,
            Action::Brightness => {
                if let (Some(track), Some([x, _])) = (rail, f.input().pointer) {
                    sys.brightness = 0.15 + 0.85 * track.fraction(x);
                }
            }
            Action::Emoji => {
                self.emoji_fonts_loaded = false;
                self.navigate(SettingsPage::EmojiFont, now);
            }
            _ => {}
        }
        SettingsAction::None
    }
}

pub(super) fn chrome(
    f: &mut Frame<'_>,
    id: u64,
    page: &MetroPage,
    theme: Theme,
    title: &str,
) -> bool {
    let mut ui = Phone::new(theme.accent);
    let margin = bhoo::systems::metro::layout::Adaptive::new(page.content.width).margin;
    let header = Insets::xy(margin, 0.).apply(page.header);
    ui.text(
        header,
        &title.to_lowercase(),
        theme.size(Type::Title),
        theme.plane.ink(),
        0,
    );
    back(&mut ui, page, theme);
    present(f, id, ui, None) == Some(Action::Back)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bhoo::{DrawCommand, Input, PointerKind, Ui, systems::metro::rect};

    #[test]
    fn native_settings_and_display_follow_the_libbhoo_example() {
        let ctx = SettingsHostContext {
            clock: "12:00",
            date: "Sunday",
            apps: &[],
            active_notif_count: 0,
            history: &[],
            device: &DeviceRuntimeInfo::default(),
            paint_app_icon: None,
            foreground: false,
        };
        let mut sys = SystemState::default();
        sys.shell_style = ShellStyle::WindowsPhone;
        sys.dark_theme = true;
        let view = rect(0., 0., 360., 640.);
        let mut ui = Ui::default();
        let mut app = SettingsApp::default();
        let mut frame = |app: &mut SettingsApp, time, pointer, pressed, released| {
            let input = Input {
                time,
                pointer,
                pressed,
                released,
                pointer_kind: PointerKind::Touch,
                ..Default::default()
            };
            let commands = ui.frame(input, view, 0., |f| {
                app.show(f, view, 0x1000, &mut sys, pointer, &ctx);
            });
            let texts = commands
                .iter()
                .filter_map(|command| {
                    if let DrawCommand::Text { text, style, .. } = command {
                        Some((text.to_string(), style.size))
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>();
            let targets = ui
                .semantics()
                .iter()
                .map(|n| (n.label.to_string(), n.bounds))
                .collect::<Vec<_>>();
            (texts, targets)
        };
        let theme = Theme::default();
        let mut reference = Phone::new(theme.accent);
        let page = MetroPage::new(
            view,
            Insets::default(),
            theme.line(Type::Title) + 24.,
            0.,
            0.,
        );
        page.compose(&mut reference, theme, "settings", |ui, body| {
            Form::scroll(ui, body, theme, 0., |form| {
                form.text("system", Type::Section)
                    .button("Display", Button::Primary, ());
            });
        });
        let (labels, targets) = frame(&mut app, 0., None, false, false);
        assert!(labels.contains(&("settings".into(), 40.)));
        assert!(labels.contains(&("system".into(), 28.)));
        assert!(!labels.iter().any(|(s, _)| s == "applications"));
        let target =
            |nodes: &[(String, Rect)], name: &str| nodes.iter().find(|(s, _)| s == name).unwrap().1;
        let display = target(&targets, "Display");
        assert_eq!(display, reference.targets[0].bounds);
        let center = |r: Rect| Some([r.x + r.width / 2., r.y + r.height / 2.]);
        frame(&mut app, 0.1, center(display), true, false);
        frame(&mut app, 0.15, center(display), false, true);
        assert_eq!(app.current_page(), SettingsPage::Display);
        let (labels, targets) = frame(&mut app, 0.6, None, false, false);
        assert!(labels.contains(&("appearance".into(), 28.)));
        assert!(labels.contains(&("display".into(), 40.)));
        let large = target(&targets, "Large text");
        assert!(large.y > target(&targets, "Light theme").y);
        frame(&mut app, 0.7, center(large), true, false);
        frame(&mut app, 0.75, center(large), false, true);
        let (labels, targets) = frame(&mut app, 1.1, None, false, false);
        assert!(labels.contains(&("display".into(), 54.)));
        let back = target(&targets, "Navigate up");
        assert_eq!(
            back,
            Insets::xy(16., 8.).apply(layout(view, app.phone_form.theme(true), true).commands)
        );
        frame(&mut app, 1.2, center(back), true, false);
        frame(&mut app, 1.25, center(back), false, true);
        assert_eq!(app.current_page(), SettingsPage::Home);
    }
}
