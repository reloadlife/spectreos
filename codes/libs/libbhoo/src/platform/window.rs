//! Native window runner. The `wayland` feature opens windows on Wayland only, as SpectreOS does.
//! The `desktop` feature adds X11 and Windows. See `context.rs` for OpenGL and `pacing.rs` for
//! frame timing.
pub use crate::platform::gles::BackgroundOptions;
use crate::{
    ColorScheme, DrawCommand, Editing, Frame, Input, Key as UiKey, KeyInput, MotionPreference,
    PointerKind, PointerShape, Rect, TextEditCommand, Ui, Waker,
    platform::{
        clipboard::Clipboard,
        context::{self, Opened, nonzero},
        gles::{BackgroundMode, Renderer},
        keys::{EditKey, edit_key, window_key},
        pacing::{Pace, Pacer},
        profile::{EnvOverrides, FrameSample, InputScript, Profiler, ScriptAction},
    },
};
use glutin::{
    context::PossiblyCurrentContext,
    prelude::*,
    surface::{Surface, SwapInterval, WindowSurface},
};
use std::{
    collections::VecDeque,
    error::Error,
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize},
    event::{ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, ModifiersState, NamedKey},
    window::{CursorIcon, ImePurpose, Theme, Window, WindowAttributes, WindowId},
};

#[cfg(not(any(target_os = "linux", feature = "desktop")))]
compile_error!("The `wayland` feature alone is for Linux. Use `desktop` for other systems.");

/// Whether the system has SpectreOS session settings, whose fonts an open window follows.
const SESSION_SETTINGS: bool = cfg!(target_os = "linux");
/// How often an open window looks for changed session fonts.
const SESSION_CHECK: Duration = Duration::from_secs(1);
/// How often a window that is drawing looks at which display it is on.
const DISPLAY_CHECK: Duration = Duration::from_secs(1);
/// How long the first frame waits to hear whether the system is light or dark.
#[cfg(feature = "desktop")]
const SCHEME_WAIT: Duration = Duration::from_millis(150);

type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub struct WindowOptions {
    pub title: String,
    /// Optional application ID (e.g. `"org.spectreos.Settings"`): the Wayland `app_id`, the X11
    /// window class, or the Windows window class. Defaults to `"org.spectreos.bhoo"`.
    pub app_id: Option<String>,
    /// Initial content size in logical pixels.
    pub size: [u32; 2],
    /// The smallest content size the window can be given, in logical pixels.
    pub min_size: Option<[u32; 2]>,
    /// Whether Escape closes the window when nothing in it uses the key. Turn it off for an app
    /// people keep open.
    pub close_on_escape: bool,
    /// Whether the window should request client/server window decorations (titlebar/borders).
    /// Set `false` for mobile/fullscreen Wayland apps inside Wisp.
    pub decorations: bool,
    /// Opt in to text input in password mode for a dedicated prompt window (Wayland).
    pub password_ime: bool,
    /// TTF/OTF path. Otherwise tries BHOO_FONT, then the system's common font folders.
    pub font: Option<PathBuf>,
    /// Fonts inside the program, used instead of `font`.
    pub app_fonts: Option<crate::AppFonts>,
    /// A font inside the program for `FontFamily::Display`. Without one that is the font of all
    /// other text.
    pub display_font: Option<&'static [u8]>,
    /// Optional PPM capture of the frame presented with FrameAction::Exit.
    pub capture: Option<PathBuf>,
    pub motion: MotionPreference,
    pub ripple_style: crate::RippleStyle,
    /// Opt-in scaling and update-interval caching for the background fragment shader.
    pub background: BackgroundOptions,
}

impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            title: "Bhoo".into(),
            app_id: None,
            size: [420, 360],
            min_size: None,
            close_on_escape: true,
            decorations: true,
            password_ime: false,
            font: None,
            app_fonts: None,
            display_font: None,
            capture: None,
            motion: MotionPreference::Full,
            ripple_style: crate::RippleStyle::default(),
            background: BackgroundOptions::default(),
        }
    }
}

/// Returned after building a frame. Normal apps should use Wait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameAction {
    #[default]
    Wait,
    /// Request another frame (e.g. a running animation).
    Redraw,
    /// Wait for input or a scheduled wake while ignoring window close requests, of which
    /// `Frame::close_requested` tells.
    BlockClose,
    /// Present this frame, then close the window.
    Exit,
}

/// Runs on the main thread. On Linux this requires EGL with OpenGL ES 3.0, and a Wayland
/// compositor unless the `desktop` feature is on: that one also opens on X11 when there is no
/// Wayland session, and on Windows.
/// Escape dismisses active transient UI/capture before closing the window.
/// Widgets support keyboard focus/activation and primary touch input.
pub fn run(options: WindowOptions, build: impl FnMut(&mut Frame<'_>) -> FrameAction) -> Result<()> {
    run_with_background(options, None, build)
}

/// Runs a native window with an optional GLES 3 fragment shader below the UI.
/// The shader receives `u_time` (seconds) and `u_res` (physical pixel size).
pub fn run_with_background(
    mut options: WindowOptions,
    fragment: Option<&'static str>,
    build: impl FnMut(&mut Frame<'_>) -> FrameAction,
) -> Result<()> {
    let overrides = EnvOverrides::from_env();
    if let Some(size) = overrides.size {
        options.size = size;
    }
    if let Some(scale) = overrides.bg_scale {
        options.background.scale = scale;
    }
    if let Some(interval) = overrides.bg_interval {
        options.background.update_interval = interval;
    }
    if options.size.contains(&0) {
        return Err("Window dimensions must be nonzero".into());
    }
    let event_loop = event_loop()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let waker = waker(event_loop.create_proxy());
    let motion = overrides.apply_motion(options.motion);
    let ripple_style = options.ripple_style;
    let profiler = Profiler::from_env(&overrides);
    let script = InputScript::from_env();
    let mut app = App {
        options,
        overrides,
        profiler,
        script,
        fragment,
        build,
        #[cfg(feature = "desktop")]
        system_scheme: super::color_scheme::follow(waker.clone()),
        ui: Ui {
            waker,
            motion_preference: motion,
            ripple_style,
            ..Ui::default()
        },
        commands: Vec::new(),
        ime_field: None,
        graphics: None,
        input: PendingInput::default(),
        error: None,
        exit_requested: false,
        block_close: false,
        started: Instant::now(),
        next_font_check: Instant::now(),
        pacer: Pacer::new(Pace::Compositor),
        next_display_check: Instant::now(),
        held: ModifiersState::empty(),
        clipboard: Clipboard::default(),
        editing: None,
        pointer_shape: PointerShape::Default,
        refocus: None,
        drawn_scheme: None,
        occluded: false,
        pending_resize_ns: None,
        pending_wake_deadline_ns: None,
        pending_wake_fired_ns: None,
        pending_font_check_us: None,
    };
    event_loop.run_app(&mut app)?;
    app.clipboard.close();
    if let Some(profiler) = app.profiler.as_mut() {
        if let Some(graphics) = app.graphics.as_mut() {
            let drain_start = Instant::now();
            loop {
                let timings = graphics.renderer.drain_gpu_timings();
                if !timings.is_empty() {
                    profiler.merge_gpu_timings(&timings);
                }
                if !graphics.renderer.has_pending_gpu_timings()
                    || drain_start.elapsed() >= Duration::from_millis(50)
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        profiler.dump(app.started.elapsed().as_nanos() as u64);
    }
    // Ensure GL resources are released while their context is still current.
    app.graphics.take();
    match app.error {
        Some(error) => Err(error.into()),
        None => Ok(()),
    }
}

fn event_loop() -> Result<EventLoop<()>> {
    #[cfg(feature = "desktop")]
    return Ok(EventLoop::new()?);
    #[cfg(not(feature = "desktop"))]
    {
        use winit::platform::wayland::EventLoopBuilderExtWayland;
        Ok(EventLoop::builder().with_wayland().build()?)
    }
}

/// Wakes the event loop from any thread.
fn waker(proxy: EventLoopProxy<()>) -> Waker {
    // On Windows only one thread at a time may use it.
    let proxy = Mutex::new(proxy);
    Waker::new(move || {
        let proxy = proxy.lock().unwrap_or_else(PoisonError::into_inner);
        // After the window has closed there is nothing to wake.
        let _ = proxy.send_event(());
    })
}

/// Whether the compositor tells this app when to draw, as Wayland ones do.
fn compositor_paces(event_loop: &ActiveEventLoop) -> bool {
    #[cfg(target_os = "linux")]
    return winit::platform::wayland::ActiveEventLoopExtWayland::is_wayland(event_loop);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = event_loop;
        false
    }
}

fn with_app_id(attributes: WindowAttributes, app_id: &str, title: &str) -> WindowAttributes {
    // The same name is the X11 window class.
    #[cfg(target_os = "linux")]
    return winit::platform::wayland::WindowAttributesExtWayland::with_name(
        attributes, app_id, title,
    );
    #[cfg(windows)]
    {
        let _ = title;
        winit::platform::windows::WindowAttributesExtWindows::with_class_name(attributes, app_id)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (app_id, title);
        attributes
    }
}

// Drop order is intentional: renderer while context is current, then surface,
// context, and finally the native window they belong to.
struct Graphics {
    renderer: Renderer,
    surface: Surface<WindowSurface>,
    surface_size: [u32; 2],
    context: PossiblyCurrentContext,
    window: Window,
    pace: Pace,
}

impl Graphics {
    fn new(
        event_loop: &ActiveEventLoop,
        options: &WindowOptions,
        fragment: Option<&str>,
        bg_mode: BackgroundMode,
        enable_gpu_timers: bool,
    ) -> Result<Self> {
        let font = match options.app_fonts {
            Some(_) => PathBuf::new(),
            None => resolve_font(options.font.as_ref())?,
        };
        let app_id = options.app_id.as_deref().unwrap_or("org.spectreos.bhoo");
        let attributes = Window::default_attributes()
            .with_title(&options.title)
            .with_decorations(options.decorations)
            .with_inner_size(LogicalSize::new(options.size[0], options.size[1]));
        let attributes = match options.min_size {
            Some([width, height]) => {
                attributes.with_min_inner_size(LogicalSize::new(width, height))
            }
            None => attributes,
        };
        let attributes = with_app_id(attributes, app_id, &options.title);
        // Windows can need several tries, and shows an empty white window until the first frame.
        // With a theme of its own, winit leaves the title bar to us when the system's changes.
        #[cfg(windows)]
        let attributes = attributes
            .with_visible(false)
            .with_theme(Some(Theme::Light));
        let Opened {
            gl,
            surface,
            context,
            window,
        } = context::open(event_loop, &attributes)?;
        let size = window.inner_size();
        let pace = if compositor_paces(event_loop) {
            // On Wayland, `window.pre_present_notify()` already paces redraws to
            // `wl_surface.frame` callbacks. Keeping EGL swap interval = 1 adds a
            // second synchronous wait inside `eglSwapBuffers` that blocks the event
            // loop while the window is minimized, occluded, or on another workspace,
            // starving `xdg_wm_base.ping` and causing the compositor to disconnect.
            let _ = surface.set_swap_interval(&context, SwapInterval::DontWait);
            Pace::Compositor
        } else {
            // Nobody else holds frames back here. An X11 server can accept the wait and never
            // do it, so there frames are also spaced by time.
            let waits = surface
                .set_swap_interval(&context, SwapInterval::Wait(nonzero(1)))
                .is_ok();
            if waits && cfg!(windows) {
                Pace::Swap
            } else {
                Pace::Timer
            }
        };
        let mut renderer = match &options.app_fonts {
            Some(fonts) => Renderer::with_app_fonts(gl, fonts)?,
            None => Renderer::new(gl, &font)?,
        };
        if let Some(font) = options.display_font {
            renderer.set_display_font(font)?;
        }
        renderer.set_background_mode(bg_mode);
        if enable_gpu_timers {
            renderer.set_gpu_timers(true);
        }
        if let Some(fragment) = fragment {
            renderer.set_background(fragment, options.background)?;
        }
        Ok(Self {
            renderer,
            surface,
            surface_size: [size.width.max(1), size.height.max(1)],
            context,
            window,
            pace,
        })
    }
}

/// Ask for a frame now, or as soon as the display can show another one.
fn request_frame(pacer: &mut Pacer, window: &Window) {
    if pacer.may_draw(Instant::now()) {
        window.request_redraw();
    }
}

/// How often the window's display shows a new frame, if the system says.
fn refresh_rate(window: &Window) -> Option<u32> {
    window.current_monitor()?.refresh_rate_millihertz()
}

fn resolve_font(explicit: Option<&PathBuf>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(path.clone());
    }
    if let Some(path) = std::env::var_os("BHOO_FONT") {
        return Ok(path.into());
    }
    super::gles::fonts::find_default_primary_font()
        .ok_or_else(|| "No default font found. Set BHOO_FONT to a TTF/OTF file.".into())
}

#[derive(Default)]
struct PendingInput {
    kind: PointerKind,
    touch: Option<u64>,
    /// The mouse button is down, and the system keeps sending this window its movements.
    held: bool,
    /// The pointer went outside the window while the button was down.
    outside: bool,
    pointer: Option<[f32; 2]>,
    events: VecDeque<Queued>,
}

/// Whether keys go to a text field, now or once the waiting frames have given it focus again.
fn editing(ui: &Ui, input: &PendingInput, refocus: Option<u64>) -> bool {
    ui.editing().is_some() || refocus.is_some() && input.events.iter().any(|queued| queued.refocus)
}

/// Input for one frame.
#[derive(Default)]
struct Queued {
    input: Input,
    time_ns: Option<u64>,
    /// What keys, the input method and the clipboard do to the text being edited.
    edits: Vec<TextEditCommand>,
    /// The window has the keyboard again, and so does the field that had it.
    refocus: bool,
}

impl PendingInput {
    fn push(&mut self, pressed: bool, released: bool, cancelled: bool) {
        self.push_at(pressed, released, cancelled, None);
    }
    fn push_at(&mut self, pressed: bool, released: bool, cancelled: bool, time_ns: Option<u64>) {
        let event = Input {
            pointer: self.pointer,
            pointer_kind: self.kind,
            pressed,
            released,
            cancelled,
            ..Input::default()
        };
        // Coalesce motion, but preserve press/release ordering even between redraws.
        if !pressed
            && !released
            && !cancelled
            && let Some(last) = self.events.back_mut()
            && !last.input.pressed
            && !last.input.released
            && !last.input.cancelled
            && last.input.key.is_none()
            && last.input.scroll == [0.0; 2]
            && !last.input.blurred
            && last.edits.is_empty()
            && !last.refocus
        {
            last.input = event;
            last.time_ns = last.time_ns.or(time_ns);
        } else {
            self.queue(event, time_ns, None);
        }
    }
    fn queue(&mut self, input: Input, time_ns: Option<u64>, edit: Option<TextEditCommand>) {
        self.events.push_back(Queued {
            input,
            time_ns,
            edits: edit.into_iter().collect(),
            refocus: false,
        });
    }
    /// Keys that only change text share a frame when they come faster than frames do.
    fn push_edit_at(&mut self, key: Option<KeyInput>, edit: TextEditCommand, time_ns: Option<u64>) {
        if edit.always_used()
            && let Some(last) = self.events.back_mut()
            && last.edits.last().is_some_and(TextEditCommand::always_used)
        {
            last.edits.push(edit);
            return;
        }
        let input = Input {
            pointer: self.pointer,
            pointer_kind: self.kind,
            key,
            ..Input::default()
        };
        self.queue(input, time_ns, Some(edit));
    }
    fn push_event_at(&mut self, event: Input, time_ns: Option<u64>) {
        let is_pure_scroll = |e: &Input| {
            !e.pressed
                && !e.released
                && !e.cancelled
                && !e.blurred
                && e.key.is_none()
                && e.scroll != [0.0; 2]
        };
        if is_pure_scroll(&event)
            && let Some(Queued {
                input: prev, edits, ..
            }) = self.events.back_mut()
            && is_pure_scroll(prev)
            && edits.is_empty()
        {
            prev.pointer = event.pointer;
            prev.scroll[0] += event.scroll[0];
            prev.scroll[1] += event.scroll[1];
            return;
        }
        self.queue(event, time_ns, None);
    }
    /// What was typed before the window lost the keyboard still counts.
    fn cancel_but_typing(&mut self) {
        let mut kept = std::mem::take(&mut self.events);
        kept.retain(|queued| queued.refocus || !queued.edits.is_empty());
        self.cancel();
        kept.append(&mut self.events);
        self.events = kept;
    }
    fn next_queued(&mut self) -> Queued {
        self.events.pop_front().unwrap_or_else(|| Queued {
            input: Input {
                pointer: self.pointer,
                pointer_kind: self.kind,
                ..Input::default()
            },
            ..Queued::default()
        })
    }
    #[cfg(test)]
    fn next(&mut self) -> Input {
        self.next_queued().input
    }
    fn mouse_button(&mut self, pressed: bool, time_ns: Option<u64>) {
        self.push_at(pressed, !pressed, false, time_ns);
        self.held = pressed;
        if !pressed && std::mem::take(&mut self.outside) {
            self.pointer = None;
            self.push_at(false, false, false, time_ns);
        }
    }
    /// X11 and Windows report the pointer leaving even in the middle of a drag, which must go on.
    /// Wayland waits until the button is up.
    fn mouse_left(&mut self) {
        if self.held {
            self.outside = true;
        } else {
            self.cancel();
        }
    }
    fn cancel(&mut self) {
        self.touch = None;
        self.held = false;
        self.outside = false;
        self.events.clear();
        self.pointer = None;
        self.push(false, false, true);
    }
}

fn keep_ime(input: Input, bounds: Option<Rect>) -> bool {
    let Some(bounds) = bounds else { return false };
    if input.blurred || input.key.is_some_and(|k| k.pressed && k.key == UiKey::Escape) {
        return false;
    }
    !input.released || input.cancelled || input.pointer.is_none_or(|pt| bounds.contains(pt))
}

struct App<F> {
    options: WindowOptions,
    overrides: EnvOverrides,
    profiler: Option<Profiler>,
    script: Option<InputScript>,
    fragment: Option<&'static str>,
    build: F,
    ui: Ui,
    commands: Vec<DrawCommand>,
    ime_field: Option<u64>,
    graphics: Option<Graphics>,
    input: PendingInput,
    error: Option<String>,
    exit_requested: bool,
    block_close: bool,
    started: Instant,
    next_font_check: Instant,
    pacer: Pacer,
    next_display_check: Instant,
    held: ModifiersState,
    clipboard: Clipboard,
    /// What the system was last told about the text being edited.
    editing: Option<Editing>,
    pointer_shape: PointerShape,
    /// The text field that had the keyboard when the window lost it.
    refocus: Option<u64>,
    #[cfg(feature = "desktop")]
    system_scheme: crate::Background<Option<ColorScheme>>,
    /// What the window's title bar was last told to look like.
    drawn_scheme: Option<ColorScheme>,
    occluded: bool,
    pending_resize_ns: Option<u64>,
    pending_wake_deadline_ns: Option<u64>,
    pending_wake_fired_ns: Option<u64>,
    pending_font_check_us: Option<u32>,
}

impl<F: FnMut(&mut Frame<'_>) -> FrameAction> App<F> {
    /// Tell the system where text is being edited, and hand it what was copied.
    fn follow_editing(&mut self) {
        let Some(graphics) = &self.graphics else {
            return;
        };
        let editing = self.ui.editing();
        if let Some(now) = editing {
            self.clipboard.open(&graphics.window);
            if self.editing.map(|before| before.caret) != Some(now.caret) {
                // The input method shows its suggestions there.
                graphics.window.set_ime_cursor_area(
                    LogicalPosition::new(now.caret.x, now.caret.y),
                    LogicalSize::new(now.caret.width, now.caret.height),
                );
            }
            if !self.options.password_ime
                && self.editing.is_some_and(|before| before.secret) != now.secret
            {
                graphics.window.set_ime_purpose(if now.secret {
                    ImePurpose::Password
                } else {
                    ImePurpose::Normal
                });
            }
            self.editing = editing;
        }
        if let Some(text) = self.ui.take_copied_text() {
            self.clipboard.open(&graphics.window);
            self.clipboard.write(text);
        }
        let shape = self.ui.pointer_shape();
        if shape != self.pointer_shape {
            self.pointer_shape = shape;
            graphics.window.set_cursor(match shape {
                PointerShape::Default => CursorIcon::Default,
                PointerShape::Text => CursorIcon::Text,
                PointerShape::Hand => CursorIcon::Pointer,
            });
        }
    }

    /// Show the file dialogs the frame asked for, and make the title bar fit its colors.
    fn follow_frame(&mut self) {
        // Without a dialog, letting go of a request tells the app that nothing was chosen.
        let requests = self.ui.take_file_dialogs();
        #[cfg(feature = "desktop")]
        if let Some(graphics) = &self.graphics {
            for request in requests {
                super::file_dialog::show(request, &graphics.window);
            }
        }
        #[cfg(not(feature = "desktop"))]
        drop(requests);
        self.fit_title_bar();
    }

    fn fit_title_bar(&mut self) {
        let Some(graphics) = &self.graphics else {
            return;
        };
        // An app that doesn't say what it draws gets the system's title bar.
        let system = self.ui.color_scheme.filter(|_| cfg!(windows));
        let drawn = self.ui.drawn_color_scheme().or(system);
        if drawn != self.drawn_scheme {
            self.drawn_scheme = drawn;
            graphics.window.set_theme(drawn.map(|scheme| match scheme {
                ColorScheme::Light => Theme::Light,
                ColorScheme::Dark => Theme::Dark,
            }));
        }
    }

    /// Take the system's light or dark setting, when there is news about it.
    fn hear_color_scheme(&mut self) {
        #[cfg(feature = "desktop")]
        while let Some(scheme) = self.system_scheme.take() {
            self.ui.color_scheme = scheme;
        }
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: impl std::fmt::Display) {
        self.error = Some(error.to_string());
        event_loop.exit();
    }

    fn now_ns(&self) -> Option<u64> {
        self.profiler
            .is_some()
            .then(|| self.started.elapsed().as_nanos() as u64)
    }

    /// Stop drawing until the window can be seen again.
    fn hide(&mut self) {
        self.occluded = true;
        self.pacer.cancel();
        self.ui.pause_animations();
        self.input.cancel();
    }

    fn draw(&mut self) -> Result<()> {
        if self.occluded {
            return Ok(());
        }
        self.hear_color_scheme();
        let Some(graphics) = self.graphics.as_mut() else {
            return Ok(());
        };
        let size = graphics.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        let now = Instant::now();
        self.pacer.frame_started(now);
        if graphics.pace != Pace::Compositor && now >= self.next_display_check {
            self.next_display_check = now + DISPLAY_CHECK;
            self.pacer.set_refresh_rate(refresh_rate(&graphics.window));
            // X11 says nothing when a window is minimized, and an animation would go on unseen.
            // It does report the window as visible again afterwards.
            if cfg!(target_os = "linux") && graphics.window.is_minimized() == Some(true) {
                self.hide();
                return Ok(());
            }
        }
        if graphics.surface_size != [size.width, size.height] {
            graphics.surface.resize(
                &graphics.context,
                nonzero(size.width),
                nonzero(size.height),
            );
            graphics.surface_size = [size.width, size.height];
        }
        let profiling = self.profiler.is_some();
        let draw_start_ns = if profiling {
            self.started.elapsed().as_nanos() as u64
        } else {
            0
        };
        let pending_resize_ns = self.pending_resize_ns.take();
        let wake_deadline_ns = self.pending_wake_deadline_ns.take();
        let wake_fired_ns = self.pending_wake_fired_ns.take();
        let font_check_us = self.pending_font_check_us.take();
        let scale = graphics.window.scale_factor() as f32;
        let logical = size.to_logical::<f32>(scale as f64);
        let mut action = FrameAction::Wait;
        let Queued {
            mut input,
            time_ns: input_event_ns,
            edits,
            refocus,
        } = self.input.next_queued();
        input.time = self.started.elapsed().as_secs_f64();
        self.ui.viewport = Some(Rect {
            x: 0.0,
            y: 0.0,
            width: logical.width,
            height: logical.height,
        });
        let previous_focus = self.ui.focused();
        let mut requested = None;
        let mut active_bounds = None;
        self.ui.shift = self.held.shift_key();
        // Only this event asks for the focus back.
        self.ui.window_activated = refocus;
        if input.blurred {
            self.refocus = self.ui.editing().and(self.ui.focused()).or(self.refocus);
        } else if refocus && let Some(id) = self.refocus.take() {
            self.ui.adapter_focus(Some(id));
            if self.ui.focused().is_some() {
                graphics.window.set_ime_allowed(true);
                self.ime_field = Some(id);
            }
        }
        for edit in edits {
            self.ui.send_text_edit(edit);
        }
        self.ui.frame_shaped_into(
            input,
            Rect {
                x: 24.0,
                y: 24.0,
                width: (logical.width - 48.0).max(0.0),
                height: (logical.height - 48.0).max(0.0),
            },
            12.0,
            &mut self.commands,
            Some(&mut graphics.renderer.text_shaper(scale)),
            |frame| {
                action = (self.build)(frame);
                requested = frame.take_text_input_request().or_else(|| {
                    let id = frame.focused_id()?;
                    if input.pressed || Some(id) == previous_focus {
                        return None;
                    }
                    frame.text_input_bounds(id).map(|bounds| (id, bounds))
                });
                active_bounds = self.ime_field.and_then(|id| frame.text_input_bounds(id));
            },
        );
        if let Some((id, _)) = requested.filter(|_| !input.blurred) {
            // Winit coalesces identical requests. Re-tapping a field after
            // system Back needs a new Wayland enable even if focus stayed put.
            if self.ime_field.is_some() {
                graphics.window.set_ime_allowed(false);
            }
            graphics.window.set_ime_allowed(true);
            self.ime_field = Some(id);
        } else if self.ime_field.is_some()
            && ((!input.pressed && self.ui.focused() != self.ime_field)
                || !keep_ime(input, active_bounds))
        {
            graphics.window.set_ime_allowed(false);
            self.ime_field = None;
        }
        self.ui.close_requested = false;
        self.follow_editing();
        self.follow_frame();
        let Some(graphics) = self.graphics.as_mut() else {
            return Ok(());
        };
        let ui_build_end_ns = if profiling {
            self.started.elapsed().as_nanos() as u64
        } else {
            0
        };
        let static_background = self.ui.motion_preference == MotionPreference::Reduced;
        graphics.renderer.render_at(
            &self.commands,
            [size.width, size.height],
            scale,
            if static_background { 0.0 } else { input.time },
            static_background,
        )?;
        let render_end_ns = if profiling {
            self.started.elapsed().as_nanos() as u64
        } else {
            0
        };
        self.block_close = action == FrameAction::BlockClose;
        if action == FrameAction::Exit
            && let Some(path) = self.options.capture.take()
        {
            graphics
                .renderer
                .capture(&path, [size.width, size.height])?;
        }
        graphics.window.pre_present_notify();
        graphics.surface.swap_buffers(&graphics.context)?;
        if let Some(profiler) = self.profiler.as_mut() {
            let swap_end_ns = self.started.elapsed().as_nanos() as u64;
            let gpu_timings = graphics.renderer.drain_gpu_timings();
            if !gpu_timings.is_empty() {
                profiler.merge_gpu_timings(&gpu_timings);
            }
            let input_enqueued_ns = match (input_event_ns, pending_resize_ns) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            let action_code = match action {
                FrameAction::Wait => 0,
                FrameAction::Redraw => 1,
                FrameAction::BlockClose => 2,
                FrameAction::Exit => 3,
            };
            let tag = self
                .script
                .as_ref()
                .map_or_else(|| "run".to_string(), |s| s.tag().to_string());
            profiler.record_frame(FrameSample {
                frame: graphics.renderer.frame_counter(),
                tag,
                logical_w: logical.width,
                logical_h: logical.height,
                phys_w: size.width,
                phys_h: size.height,
                scale,
                input_enqueued_ns,
                wake_deadline_ns,
                wake_fired_ns,
                draw_start_ns,
                ui_build_end_ns,
                render_end_ns,
                swap_end_ns,
                cmd_count: self.commands.len() as u32,
                stats: graphics.renderer.last_stats(),
                action: action_code,
                needs_redraw: self.ui.needs_redraw(),
                font_check_us,
                gpu_bg_ns: None,
                gpu_fg_ns: None,
                gpu_disjoint: false,
            });
            if profiler.should_exit(swap_end_ns) {
                self.exit_requested = true;
            }
        }
        if action == FrameAction::Exit {
            self.exit_requested = true;
        }
        if action == FrameAction::Redraw || self.ui.needs_redraw() || !self.input.events.is_empty()
        {
            request_frame(&mut self.pacer, &graphics.window);
        }
        Ok(())
    }
}

impl<F: FnMut(&mut Frame<'_>) -> FrameAction> ApplicationHandler for App<F> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.graphics.is_some() {
            return;
        }
        match Graphics::new(
            event_loop,
            &self.options,
            self.fragment,
            self.overrides.bg_mode,
            self.profiler.is_some(),
        ) {
            Ok(graphics) => {
                if let Some(profiler) = self.profiler.as_mut() {
                    profiler.set_gl_info(
                        graphics.renderer.gl_version().to_string(),
                        graphics.renderer.gl_renderer().to_string(),
                        graphics.renderer.supports_gpu_timers(),
                        self.started.elapsed().as_nanos() as u64,
                    );
                }
                self.pacer = Pacer::new(graphics.pace);
                self.ui.text_metrics = graphics.renderer.text_metrics();
                self.ui.text_metrics.system_font = crate::SystemFont::load_session();
                if self.options.password_ime {
                    graphics.window.set_ime_purpose(ImePurpose::Password);
                }
                #[cfg(feature = "desktop")]
                self.system_scheme.wait(Instant::now() + SCHEME_WAIT);
                self.hear_color_scheme();
                let graphics = self.graphics.insert(graphics);
                graphics.window.request_redraw();
                #[cfg(windows)]
                {
                    self.fit_title_bar();
                    if let Some(graphics) = &self.graphics {
                        graphics.window.set_visible(true);
                    }
                }
            }
            Err(error) => self.fail(event_loop, error),
        }
    }

    /// Something on another thread has news for the view.
    fn user_event(&mut self, _: &ActiveEventLoop, (): ()) {
        if let Some(graphics) = &self.graphics {
            request_frame(&mut self.pacer, &graphics.window);
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.ime_field = None;
        self.graphics.take();
        self.input.cancel();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let now_ns = now.saturating_duration_since(self.started).as_nanos() as u64;
        if self
            .profiler
            .as_ref()
            .is_some_and(|p| p.should_exit(now_ns))
        {
            event_loop.exit();
            return;
        }
        if let Some(script) = self.script.as_mut() {
            let mut needs_script_redraw = false;
            let time_ns = self.profiler.is_some().then_some(now_ns);
            while let Some(action) = script.pop_due(now_ns) {
                match action {
                    ScriptAction::Tag(_) => {}
                    ScriptAction::Resize(w, h) => {
                        if let Some(graphics) = &self.graphics {
                            if let Some(ns) = time_ns {
                                self.pending_resize_ns.get_or_insert(ns);
                            }
                            let _ = graphics.window.request_inner_size(LogicalSize::new(w, h));
                            needs_script_redraw = true;
                        }
                    }
                    ScriptAction::Move(x, y) => {
                        self.input.kind = PointerKind::Mouse;
                        self.input.pointer = Some([x, y]);
                        self.input.push_at(false, false, false, time_ns);
                        needs_script_redraw = true;
                    }
                    ScriptAction::Press(x, y) => {
                        self.input.kind = PointerKind::Mouse;
                        self.input.pointer = Some([x, y]);
                        self.input.push_at(true, false, false, time_ns);
                        needs_script_redraw = true;
                    }
                    ScriptAction::Release(x, y) => {
                        self.input.kind = PointerKind::Mouse;
                        self.input.pointer = Some([x, y]);
                        self.input.push_at(false, true, false, time_ns);
                        needs_script_redraw = true;
                    }
                    ScriptAction::Scroll(dx, dy) => {
                        self.input.push_event_at(
                            Input {
                                pointer: self.input.pointer,
                                scroll: [dx, dy],
                                ..Input::default()
                            },
                            time_ns,
                        );
                        needs_script_redraw = true;
                    }
                    ScriptAction::Key(key, pressed) => {
                        self.input.push_event_at(
                            Input {
                                pointer: self.input.pointer,
                                key: Some(KeyInput {
                                    key,
                                    pressed,
                                    repeat: false,
                                    shift: false,
                                }),
                                ..Input::default()
                            },
                            time_ns,
                        );
                        needs_script_redraw = true;
                    }
                    ScriptAction::Exit => {
                        event_loop.exit();
                        return;
                    }
                }
            }
            if needs_script_redraw
                && let Some(graphics) = &self.graphics
            {
                request_frame(&mut self.pacer, &graphics.window);
            }
        }
        if SESSION_SETTINGS && now >= self.next_font_check {
            self.next_font_check = now + SESSION_CHECK;
            let fc_start = self.profiler.is_some().then(Instant::now);
            let font = crate::SystemFont::load_session();
            let emoji_font = crate::load_session_emoji_font();
            if let Some(t0) = fc_start {
                self.pending_font_check_us = Some(t0.elapsed().as_micros().min(u32::MAX as u128) as u32);
            }
            let mut font_changed = false;
            if self.ui.text_metrics.system_font != font {
                self.ui.text_metrics.system_font = font;
                font_changed = true;
            }
            if let Some(graphics) = self.graphics.as_mut() {
                if graphics.renderer.set_emoji_font(emoji_font.as_deref()) {
                    font_changed = true;
                }
                if font_changed {
                    request_frame(&mut self.pacer, &graphics.window);
                }
            }
        }
        let mut next = SESSION_SETTINGS.then_some(self.next_font_check);
        let mut wake_at = |when: Instant| next = Some(next.map_or(when, |next| next.min(when)));
        if let Some(when) = self.pacer.due() {
            if now >= when {
                if let Some(graphics) = &self.graphics {
                    self.pacer.cancel();
                    graphics.window.request_redraw();
                }
            } else {
                wake_at(when);
            }
        }
        if let Some(deadline) = self.ui.next_wakeup() {
            let dur = Duration::from_secs_f64(deadline.max(0.0));
            let when = self.started + dur;
            if self.profiler.is_some() {
                self.pending_wake_deadline_ns = Some(dur.as_nanos() as u64);
            }
            if now >= when {
                if self.profiler.is_some() && self.pending_wake_fired_ns.is_none() {
                    self.pending_wake_fired_ns = Some(now_ns);
                }
                if let Some(graphics) = &self.graphics {
                    request_frame(&mut self.pacer, &graphics.window);
                }
            } else {
                wake_at(when);
            }
        }
        if let Some(script_ns) = self.script.as_ref().and_then(InputScript::next_deadline_ns) {
            wake_at(self.started + Duration::from_nanos(script_ns));
        }
        if let Some(dur) = self.profiler.as_ref().and_then(Profiler::duration_deadline) {
            wake_at(self.started + dur);
        }
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let event_now_ns = self.now_ns();
        let Some(graphics) = self.graphics.as_ref() else {
            return;
        };
        if graphics.window.id() != id {
            return;
        }
        match event {
            WindowEvent::CloseRequested if !self.block_close => event_loop.exit(),
            WindowEvent::CloseRequested => {
                self.ui.close_requested = true;
                request_frame(&mut self.pacer, &graphics.window);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let shortcut_modifier =
                    self.held.control_key() || self.held.alt_key() || self.held.super_key();
                let editing = editing(&self.ui, &self.input, self.refocus);
                let edit = (editing && event.state == ElementState::Pressed)
                    .then(|| {
                        edit_key(
                            &event.logical_key,
                            event.physical_key,
                            event.text.as_deref(),
                            self.held,
                        )
                    })
                    .flatten()
                    .and_then(|edit| match edit {
                        EditKey::Command(command) => Some(command),
                        EditKey::Paste => self.clipboard.read().map(TextEditCommand::Paste),
                    });
                let key = match event.logical_key {
                    Key::Named(NamedKey::Tab) => Some(UiKey::Tab),
                    Key::Named(NamedKey::Enter) => Some(UiKey::Enter),
                    Key::Named(NamedKey::Backspace) => Some(UiKey::Character('\u{8}')),
                    Key::Named(NamedKey::Delete) => Some(UiKey::Character('\u{7f}')),
                    Key::Named(NamedKey::Space) => Some(UiKey::Space),
                    Key::Named(NamedKey::ArrowLeft) => Some(UiKey::Left),
                    Key::Named(NamedKey::ArrowRight) => Some(UiKey::Right),
                    Key::Named(NamedKey::ArrowUp) => Some(UiKey::Up),
                    Key::Named(NamedKey::ArrowDown) => Some(UiKey::Down),
                    Key::Named(NamedKey::Home) => Some(UiKey::Home),
                    Key::Named(NamedKey::End) => Some(UiKey::End),
                    Key::Named(NamedKey::PageUp) => Some(UiKey::PageUp),
                    Key::Named(NamedKey::PageDown) => Some(UiKey::PageDown),
                    Key::Named(NamedKey::Escape) => Some(UiKey::Escape),
                    Key::Named(NamedKey::ContextMenu) => Some(UiKey::Menu),
                    Key::Named(NamedKey::F10) if self.held.shift_key() => Some(UiKey::Menu),
                    Key::Character(ref value) if !shortcut_modifier => {
                        let mut chars = value.chars();
                        chars
                            .next()
                            .filter(|c| !c.is_control())
                            .filter(|_| chars.next().is_none())
                            .map(UiKey::Character)
                    }
                    ref key => window_key(key, event.physical_key, self.held),
                };
                if let Some(edit) = edit {
                    let key = key.map(|key| KeyInput {
                        key,
                        pressed: true,
                        repeat: event.repeat,
                        shift: self.held.shift_key(),
                    });
                    self.input.push_edit_at(key, edit, event_now_ns);
                    request_frame(&mut self.pacer, &graphics.window);
                } else if let Some(key) = key {
                    if self.options.close_on_escape
                        && key == UiKey::Escape
                        && event.state == ElementState::Pressed
                        && !self.ui.has_escape_target()
                        && !self.block_close
                    {
                        event_loop.exit();
                    } else if !editing || event.state == ElementState::Pressed {
                        self.input.push_event_at(
                            Input {
                                pointer: self.input.pointer,
                                key: Some(KeyInput {
                                    key,
                                    pressed: event.state == ElementState::Pressed,
                                    repeat: event.repeat,
                                    shift: self.held.shift_key(),
                                }),
                                ..Input::default()
                            },
                            event_now_ns,
                        );
                        request_frame(&mut self.pacer, &graphics.window);
                    }
                }
            }
            WindowEvent::Ime(Ime::Preedit(text, mark))
                if editing(&self.ui, &self.input, self.refocus) =>
            {
                let edit = TextEditCommand::Compose(text, mark);
                self.input.push_edit_at(None, edit, event_now_ns);
                request_frame(&mut self.pacer, &graphics.window);
            }
            WindowEvent::Ime(Ime::Commit(text)) if editing(&self.ui, &self.input, self.refocus) => {
                let edit = TextEditCommand::Insert(text);
                self.input.push_edit_at(None, edit, event_now_ns);
                request_frame(&mut self.pacer, &graphics.window);
            }
            WindowEvent::Ime(Ime::Commit(text)) if self.ime_field.is_some() => {
                for ch in text.chars().filter(|ch| !ch.is_control()) {
                    self.input.push_event_at(
                        Input {
                            key: Some(KeyInput {
                                key: UiKey::Character(ch),
                                pressed: true,
                                repeat: false,
                                shift: false,
                            }),
                            ..Input::default()
                        },
                        event_now_ns,
                    );
                }
                request_frame(&mut self.pacer, &graphics.window);
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.held = modifiers.state();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let scroll = match delta {
                    MouseScrollDelta::LineDelta(x, y) => [-x * 40.0, -y * 40.0],
                    MouseScrollDelta::PixelDelta(p) => {
                        let p = p.to_logical::<f32>(graphics.window.scale_factor());
                        [-p.x, -p.y]
                    }
                };
                self.input.push_event_at(
                    Input {
                        pointer: self.input.pointer,
                        scroll,
                        ..Input::default()
                    },
                    event_now_ns,
                );
                request_frame(&mut self.pacer, &graphics.window);
            }
            WindowEvent::Resized(size) => {
                if size.width == 0 || size.height == 0 {
                    // Windows makes a minimized window this small, and gives it its size back
                    // afterwards.
                    self.hide();
                } else {
                    self.occluded = false;
                    if let Some(ns) = event_now_ns {
                        self.pending_resize_ns.get_or_insert(ns);
                    }
                    if let Some(graphics) = self.graphics.as_mut() {
                        graphics.surface.resize(
                            &graphics.context,
                            nonzero(size.width),
                            nonzero(size.height),
                        );
                        graphics.surface_size = [size.width, size.height];
                        graphics.window.request_redraw();
                    }
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(ns) = event_now_ns {
                    self.pending_resize_ns.get_or_insert(ns);
                }
                self.input.cancel();
                request_frame(&mut self.pacer, &graphics.window);
            }
            WindowEvent::Occluded(occluded) => {
                if occluded {
                    self.hide();
                    event_loop.set_control_flow(ControlFlow::Wait);
                } else {
                    self.occluded = false;
                    request_frame(&mut self.pacer, &graphics.window);
                }
            }
            WindowEvent::Touch(touch) => {
                let owned = self.input.touch == Some(touch.id);
                if touch.phase == TouchPhase::Started && self.input.touch.is_none() {
                    self.input.touch = Some(touch.id);
                }
                if owned || self.input.touch == Some(touch.id) {
                    let p = touch
                        .location
                        .to_logical::<f32>(graphics.window.scale_factor());
                    self.input.pointer = Some([p.x, p.y]);
                    self.input.kind = PointerKind::Touch;
                    match touch.phase {
                        TouchPhase::Started => self.input.push_at(true, false, false, event_now_ns),
                        TouchPhase::Moved => self.input.push_at(false, false, false, event_now_ns),
                        TouchPhase::Ended => {
                            self.input.push_at(false, true, false, event_now_ns);
                            self.input.touch = None;
                            self.input.pointer = None;
                        }
                        TouchPhase::Cancelled => {
                            self.input.cancel();
                            self.input.touch = None;
                        }
                    }
                    request_frame(&mut self.pacer, &graphics.window);
                }
            }
            WindowEvent::CursorMoved { position, .. } if self.input.touch.is_none() => {
                self.input.kind = PointerKind::Mouse;
                let p = position.to_logical::<f32>(graphics.window.scale_factor());
                self.input.pointer = Some([p.x, p.y]);
                self.input.push_at(false, false, false, event_now_ns);
                request_frame(&mut self.pacer, &graphics.window);
            }
            WindowEvent::Focused(true) => {
                self.ui.window_in_front = true;
                self.input.events.push_back(Queued {
                    input: Input {
                        pointer: self.input.pointer,
                        pointer_kind: self.input.kind,
                        ..Input::default()
                    },
                    refocus: true,
                    ..Queued::default()
                });
                request_frame(&mut self.pacer, &graphics.window);
            }
            WindowEvent::Focused(false) => {
                self.ui.window_in_front = false;
                if self.ime_field.take().is_some() {
                    graphics.window.set_ime_allowed(false);
                }
                self.input.cancel_but_typing();
                if let Some(last) = self.input.events.back_mut() {
                    last.input.blurred = true;
                }
                self.held = ModifiersState::empty();
                request_frame(&mut self.pacer, &graphics.window);
            }
            WindowEvent::CursorEntered { .. } => self.input.outside = false,
            WindowEvent::CursorLeft { .. } if self.input.touch.is_none() => {
                self.input.mouse_left();
                request_frame(&mut self.pacer, &graphics.window);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } if self.input.touch.is_none() => {
                self.input.push_event_at(
                    Input {
                        pointer: self.input.pointer,
                        key: Some(KeyInput {
                            key: UiKey::Menu,
                            pressed: true,
                            repeat: false,
                            shift: self.held.shift_key(),
                        }),
                        ..Input::default()
                    },
                    event_now_ns,
                );
                request_frame(&mut self.pacer, &graphics.window);
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } if self.input.touch.is_none() => {
                self.input.kind = PointerKind::Mouse;
                self.input
                    .mouse_button(state == ElementState::Pressed, event_now_ns);
                request_frame(&mut self.pacer, &graphics.window);
            }
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.draw() {
                    self.fail(event_loop, error);
                }
                if self.exit_requested {
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_text_outlives_the_focus_and_clicks_do_not() {
        let mut input = PendingInput::default();
        let typed = |text: &str| TextEditCommand::Insert(text.into());
        input.push_edit_at(None, typed("a"), None);
        input.push_edit_at(None, typed("b"), None);
        input.push_edit_at(None, TextEditCommand::Enter, None);
        input.push_event_at(
            Input {
                pressed: true,
                ..Input::default()
            },
            None,
        );
        input.cancel_but_typing();
        let typing = input.next_queued();
        assert_eq!(typing.edits, [typed("a"), typed("b")], "both in one frame");
        assert_eq!(input.next_queued().edits, [TextEditCommand::Enter]);
        assert!(input.next_queued().input.cancelled);
        assert!(input.events.is_empty());
    }

    #[test]
    fn ime_keeps_inside_taps_and_dismisses_on_outside_release_or_blur() {
        let field = Some(Rect { x: 10., y: 10., width: 100., height: 40. });
        let mut input = Input { released: true, pointer: Some([20., 20.]), ..Input::default() };
        assert!(keep_ime(input, field));
        assert!(!keep_ime(input, None));
        input.pointer = Some([20., 80.]);
        assert!(!keep_ime(input, field));
        input.cancelled = true;
        assert!(keep_ime(input, field));
        input.blurred = true;
        assert!(!keep_ime(input, field));
    }

    #[test]
    fn input_keeps_fast_click_edges_in_order() {
        let mut input = PendingInput {
            pointer: Some([10.0, 10.0]),
            ..Default::default()
        };
        input.push(true, false, false);
        input.push(false, true, false);
        assert!(input.next().pressed);
        assert!(input.next().released);
        assert!(!input.next().released);
    }
    #[test]
    fn focus_loss_discards_pending_clicks() {
        let mut input = PendingInput::default();
        input.push(true, false, false);
        input.cancel();
        assert!(input.next().cancelled);
        assert!(input.events.is_empty());
    }
    #[test]
    fn a_drag_goes_on_outside_the_window_and_ends_there() {
        let mut input = PendingInput {
            pointer: Some([10.0, 10.0]),
            ..Default::default()
        };
        input.mouse_button(true, None);
        input.mouse_left();
        input.pointer = Some([-50.0, 10.0]);
        input.push(false, false, false);
        input.mouse_button(false, None);
        assert!(input.next().pressed);
        let moved = input.next();
        assert!(!moved.cancelled && moved.pointer == Some([-50.0, 10.0]));
        assert!(input.next().released);
        assert_eq!(input.next().pointer, None, "nothing stays hovered");
        assert!(input.events.is_empty());
    }
    #[test]
    fn a_drag_that_comes_back_keeps_its_pointer() {
        let mut input = PendingInput {
            pointer: Some([10.0, 10.0]),
            ..Default::default()
        };
        input.mouse_button(true, None);
        input.mouse_left();
        input.outside = false;
        input.mouse_button(false, None);
        assert_eq!(input.pointer, Some([10.0, 10.0]));
    }
    #[test]
    fn leaving_with_no_button_down_cancels_as_before() {
        let mut input = PendingInput {
            pointer: Some([10.0, 10.0]),
            ..Default::default()
        };
        input.mouse_left();
        assert!(input.next().cancelled);
        assert_eq!(input.pointer, None);
    }
    #[test]
    fn pointer_motion_coalesces() {
        let mut input = PendingInput::default();
        for i in 0..100 {
            input.pointer = Some([i as f32, 0.0]);
            input.push(false, false, false);
        }
        assert_eq!(input.events.len(), 1);
        assert_eq!(input.next().pointer, Some([99.0, 0.0]));
    }
}
