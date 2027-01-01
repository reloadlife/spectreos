//! Opens the native window together with an OpenGL context the renderer can draw with.
//!
//! The renderer is written for OpenGL ES 3.0 and its shaders are GLSL ES 3.00.
//!
//! - **Linux (Wayland and X11):** EGL with OpenGL ES 3.0. There is no other path.
//! - **Windows:** ANGLE (OpenGL ES on Direct3D) when an app ships its two libraries beside its own
//!   program, then the graphics driver's own OpenGL ES 3.0, then desktop OpenGL 4.3, the first
//!   version that must also accept GLSL ES 3.00 shaders.
use glow::HasContext;
use glutin::{
    config::{Api, Config, ConfigTemplateBuilder},
    context::{ContextApi, ContextAttributesBuilder, PossiblyCurrentContext, Version},
    display::GetGlDisplay,
    prelude::*,
    surface::{Surface, SurfaceAttributesBuilder, WindowSurface},
};
use glutin_winit::{ApiPreference, DisplayBuilder};
use raw_window_handle::HasWindowHandle;
use std::{error::Error, ffi::CString, num::NonZeroU32};
use winit::{
    event_loop::ActiveEventLoop,
    window::{Window, WindowAttributes},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Drop order is intentional: the surface and context go before the window they belong to.
pub(super) struct Opened {
    pub(super) gl: glow::Context,
    pub(super) surface: Surface<WindowSurface>,
    pub(super) context: PossiblyCurrentContext,
    pub(super) window: Window,
}

pub(super) fn open(event_loop: &ActiveEventLoop, attributes: &WindowAttributes) -> Result<Opened> {
    let mut first_error = None;
    for preference in preferences() {
        match open_with(event_loop, attributes.clone(), preference) {
            Ok(opened) => return Ok(opened),
            Err(error) => first_error = first_error.or(Some(error)),
        }
    }
    Err(first_error.unwrap_or_else(|| "No way to open an OpenGL window".into()))
}

/// Which system libraries to try, best first. Each one needs a window of its own, because a
/// Windows window can be set up for OpenGL only once.
fn preferences() -> Vec<ApiPreference> {
    #[cfg(windows)]
    if std::env::current_exe().is_ok_and(|exe| ships_angle(&exe)) {
        return vec![ApiPreference::PreferEgl, ApiPreference::FallbackEgl];
    }
    vec![ApiPreference::FallbackEgl]
}

/// Only libraries beside the program count. Some graphics drivers install an EGL library for the
/// whole system, and that one is not ANGLE.
#[cfg(any(windows, test))]
fn ships_angle(program: &std::path::Path) -> bool {
    program.parent().is_some_and(|folder| {
        ["libEGL.dll", "libGLESv2.dll"]
            .iter()
            .all(|name| folder.join(name).is_file())
    })
}

/// Which kinds of context to ask for, best first.
const APIS: &[ContextApi] = &[
    ContextApi::Gles(Some(Version::new(3, 0))),
    #[cfg(windows)]
    ContextApi::OpenGl(Some(Version::new(4, 3))),
];

fn open_with(
    event_loop: &ActiveEventLoop,
    attributes: WindowAttributes,
    preference: ApiPreference,
) -> Result<Opened> {
    let template = ConfigTemplateBuilder::new()
        .with_api(Api::GLES3)
        .with_alpha_size(8)
        .with_depth_size(0)
        .with_stencil_size(0);
    let (window, config) = DisplayBuilder::new()
        .with_preference(preference)
        .with_window_attributes(Some(attributes))
        .build(event_loop, template, |configs| {
            configs
                .min_by_key(suitability)
                .expect("The OpenGL library returned no configs")
        })?;
    let window = window.ok_or("Window creation returned no window")?;
    let handle = window.window_handle()?.as_raw();
    let display = config.display();
    let size = window.inner_size();
    let surface_attributes = SurfaceAttributesBuilder::<WindowSurface>::new().build(
        handle,
        nonzero(size.width),
        nonzero(size.height),
    );
    let mut first_error: Option<Box<dyn Error>> = None;
    for api in APIS {
        let context_attributes = ContextAttributesBuilder::new()
            .with_context_api(*api)
            .build(Some(handle));
        // SAFETY: the window outlives its surface and context.
        let made = unsafe {
            display
                .create_context(&config, &context_attributes)
                .and_then(|context| {
                    let surface = display.create_window_surface(&config, &surface_attributes)?;
                    Ok((context.make_current(&surface)?, surface))
                })
        };
        let (context, surface) = match made {
            Ok(made) => made,
            Err(error) => {
                first_error = first_error.or(Some(error.into()));
                continue;
            }
        };
        // SAFETY: functions are loaded from the display of the context that is now current.
        let gl = unsafe {
            glow::Context::from_loader_function(|name| {
                display.get_proc_address(&CString::new(name).expect("GL symbol contains NUL"))
            })
        };
        // A driver without modern contexts quietly gives an old one instead of an error, and
        // the renderer's first call would then end the program.
        // SAFETY: reading the version is valid in every context.
        let version = unsafe { gl.get_parameter_string(glow::VERSION) };
        if !can_render(&version) {
            first_error = first_error.or(Some(too_old(&version).into()));
            continue;
        }
        keep_colors_as_given(&gl);
        #[cfg(windows)]
        skip_geometry_shaders(&gl, &display);
        return Ok(Opened {
            gl,
            surface,
            context,
            window,
        });
    }
    Err(first_error.unwrap_or_else(|| "No way to create an OpenGL context".into()))
}

/// Lower is better.
#[cfg(not(feature = "desktop"))]
fn suitability(config: &Config) -> u8 {
    config.num_samples()
}

/// Lower is better. Text and shapes smooth their own edges, so samples only cost memory. Colors
/// are already sRGB, and the window is opaque.
#[cfg(feature = "desktop")]
fn suitability(config: &Config) -> (u8, bool, bool) {
    (
        config.num_samples(),
        config.srgb_capable(),
        config.supports_transparency() == Some(true),
    )
}

/// Whether the renderer can run on a context that reports this version.
fn can_render(version: &str) -> bool {
    let (number, wanted) = match version.strip_prefix("OpenGL ES ") {
        Some(number) => (number, (3, 0)),
        None => (version, (4, 3)),
    };
    let mut parts = number
        .split(|c: char| !c.is_ascii_digit())
        .map(|part| part.parse::<u32>().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= wanted
}

fn too_old(version: &str) -> String {
    let advice = if cfg!(windows) {
        " Update the graphics driver, or ship ANGLE's libEGL.dll and libGLESv2.dll beside the app."
    } else {
        ""
    };
    format!("This needs OpenGL ES 3.0, and the graphics driver offers \"{version}\".{advice}")
}

/// Stop the driver from converting colors that are already sRGB. OpenGL ES converts by default
/// when the window's format allows it, which makes everything too light.
fn keep_colors_as_given(gl: &glow::Context) {
    if gl
        .supported_extensions()
        .contains("GL_EXT_sRGB_write_control")
    {
        // SAFETY: the extension that defines this switch was just checked.
        unsafe { gl.disable(glow::FRAMEBUFFER_SRGB) };
    }
}

/// Direct3D takes `flat` shader values from a triangle's first corner, and OpenGL from its last.
/// To make up for it, ANGLE runs a geometry shader for every draw. The renderer gives all corners
/// of a triangle the same `flat` values, so the first corner will do and that work can go.
#[cfg(windows)]
fn skip_geometry_shaders(gl: &glow::Context, display: &glutin::display::Display) {
    const FIRST_VERTEX_CONVENTION: u32 = 0x8E4D;
    if !gl
        .supported_extensions()
        .contains("GL_ANGLE_provoking_vertex")
    {
        return;
    }
    let function = display.get_proc_address(c"glProvokingVertexANGLE");
    if !function.is_null() {
        // SAFETY: the context is current, and the extension that defines this function, with this
        // signature, was just checked.
        unsafe {
            let provoking_vertex: unsafe extern "system" fn(u32) = std::mem::transmute(function);
            provoking_vertex(FIRST_VERTEX_CONVENTION);
        }
    }
}

pub(super) fn nonzero(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value.max(1)).unwrap()
}

#[cfg(test)]
#[path = "context.spec.rs"]
mod tests;
