# Bhoo

Minimal GUI foundations for SpectreOS, written in Rust. The package is `libbhoo`; the Rust API is `bhoo`.

Inspired by CUI's immediate-mode approach. The core provides controlled widgets, shared pointer/keyboard state, focus, bounded motion/effects, cached labels, semantic snapshots, clipping, fixed-height list virtualization, and Android XML layout/widget support. The optional `wayland` feature adds a native Wayland window and an OpenGL ES 3.0 renderer, and the `desktop` feature adds windows on X11 and Windows to it.

Run from this directory (run `make help` for all build, test, web, and WebXDC targets):

```sh
make help
make test
make run-launcher
make run-components
make webxdc-gallery
```

The example opens a window with a working click counter and a close button. Escape also closes it. Run it inside an active Wayland desktop session. This backend requires Linux, a Wayland compositor, EGL with OpenGL ES 3.0 or newer, libxkbcommon, and a TTF/OTF font. With `wayland` alone it does not fall back to X11 or desktop OpenGL. For other desktops, see [Other Linux desktops and Windows](#other-linux-desktops-and-windows).

Native apps can pass a GLSL ES 3.00 fragment shader to
`window::run_with_background`. It draws before the UI into the same GLES
surface. The optional uniforms `u_time` and `u_res` receive elapsed seconds and
the background render target size in pixels. Apps can opt into
`WindowOptions::background` (`BackgroundOptions { scale, update_interval }`) to
render the background into an aspect-preserving scaled offscreen texture,
bilinearly composite it under the full-resolution UI, reuse it between
background updates, and cache the static reduced-motion frame until physical
resize or scale changes. Apps schedule animated redraws with `Frame::wake_at`.
The runner freezes shader time when reduced motion is enabled. Set
`BHOO_PROFILE=/path/to/trace.json` to record buffered per-frame CPU/GPU timings
once on exit.


If a default font cannot be found, supply one explicitly (useful on NixOS):

```sh
BHOO_FONT=/absolute/path/to/font.ttf cargo run --release --features wayland --example launcher
```

## Other Linux desktops and Windows

Turn on the `desktop` feature instead of `wayland`. The API is the same, and SpectreOS apps, which use `wayland`, are not affected.

```sh
cargo run --release --features desktop --example components
```

- **Linux:** opens on Wayland when there is a Wayland session, and on X11 otherwise. Both need EGL with OpenGL ES 3.0. X11 also needs `libX11`, `libXcursor`, `libXi` and `libxkbcommon-x11` at run time.
- **Windows:** draws with the graphics driver's OpenGL ES 3.0, or with its desktop OpenGL 4.3 or newer when it has no ES. To run where neither works, such as in a virtual machine without graphics, ship ANGLE's `libEGL.dll` and `libGLESv2.dll` beside the program: they draw through Direct3D, and are used first when both are there.
- **Fonts:** Segoe UI, Georgia and Consolas on Windows; on Linux the usual font folders, including `~/.local/share/fonts`. Emoji from Segoe UI Emoji show in the text's color for now.
- **Light and dark:** [`use_color_scheme`](docs/components/theme-tokens.md#light-and-dark) follows the system, and the title bar fits.
- **Files and folders:** [`file_dialog`](docs/components/file-chooser-integration.md#in-native-windows) shows the system's own dialog.
- **An app's own look:** its [fonts](docs/components/typography-text.md#an-apps-own-fonts) and [line icons](docs/components/icon.md#icons-of-an-apps-own) can be inside the program.
- **Window:** `min_size` sets how small it can get. Escape closes a window when nothing in it uses the key; `close_on_escape: false` turns that off for apps people keep open. `FrameAction::BlockClose` keeps a window open while it finishes something, and `Frame::close_requested` tells that someone wants it closed. `Frame::window_activated` tells that the window came to the front, which is when to look again at what other programs may have changed, and `Frame::window_in_front` whether it still is, so that live figures can rest while nobody looks.
- **Shortcuts:** [`Key::Shortcut` and `Key::Function`](docs/components/shortcut-hint.md), for Ctrl with a letter or digit and for F1 to F24.
- **Drawing of an app's own:** `paint_rect`, `paint_line`, `paint_arc`, `paint_text` and `paint_quad`, which fills any convex shape with four corners. `control` makes a place in it one to click, and `pointer` tells where in it the pointer is.
- **Resources:** an untouched window does not draw. Animations draw no more often than the display can show, even where the driver would allow more, and stop while the window is minimized.

The `desktop_basics` example shows these together with a [map of what fills a folder](docs/components/treemap.md), measured on another thread:

```sh
cargo run --release --features desktop --example desktop_basics -- ~/Downloads
```

The `file_list` example is a small file browser with fonts and icons of its own and a [list for mouse and keyboard](docs/components/pick-list.md). `packing_list` has boxes to tick in such a list, shortcuts, and a [question](docs/components/dialog.md#in-an-apps-own-looks) before it does something.

## Work on other threads

`Frame::background` runs work on a thread and returns where its messages arrive. Each one wakes the window, so the app neither blocks nor polls:

```rust
if frame.button(1, "Measure").clicked {
    self.measuring = Some(frame.background(|report| {
        for (count, file) in files().enumerate() {
            if report.is_cancelled() { return; }
            measure(file);
            report.update(count); // Takes the place of an update that wasn't shown yet.
        }
    }));
}
while let Some(count) = self.measuring.as_ref().and_then(|work| work.take()) { self.count = count; }
```

Use `send` for messages that must all arrive, such as results. Dropping the `Background` cancels the work, and work that panics is simply finished. A hidden window doesn't draw; the messages wait. So does progress that the app leaves for later, to draw it a few times a second; it asks for that frame with `Frame::wake_at`. Code with threads of its own can use `Background::pair` or `Frame::waker`. This works in every native window, with both features.

## Project Layout & Development Guide

`libbhoo` is organized so every subsystem has one predictable home and scales cleanly across multiple design systems (Material, Android, and future systems such as Apple HIG / Cupertino) and platform backends:

```text
codes/libs/libbhoo/
├── src/
│   ├── lib.rs, motion.rs, timing.rs, scroll.rs, media.rs, ripple.rs
│   │     → Core UI engine (Ui, Frame, Input, DrawCommand, physics)
│   ├── platform/       → OS windowing (window.rs) & GPU renderer (gles/)
│   ├── icons/          → Bundled icon catalogs (Material Symbols, 59 Material system icons, Android icons)
│   ├── shapes/         → Auto-generated non-icon vector shapes + shape_data()
│   └── systems/        → Design systems & UI compatibility layers
│       ├── material/   → Material Design 3 / Bhoo native widgets (1 file per family)
│       └── android/    → Android state models (state/), XML runtime (xml/), reference bridge
├── tests/
│   ├── allocations.rs  → Standalone #[global_allocator] heap-allocation test
│   ├── core/           → Core cross-module integration tests
│   ├── material/       → Cross-component Material integration tests
│   └── android/        → End-to-end Android XML fixture integration tests
├── docs/               → Technical design docs, component specs, motion & review records
├── examples/           → Native Wayland/GLES demos & capture harnesses
└── DEVELOPMENT.md      → Full architecture, folder rules, testing rules & extension recipes
```

Unit tests live next to their source file with the **exact same filename stem** (`card.rs` + `card.spec.rs`); multi-module and fixture-based integration tests live in `tests/`. Read [DEVELOPMENT.md](DEVELOPMENT.md) for the full folder guide, test commands, and step-by-step instructions for adding widgets, shapes, backends, or new design systems.

## Window and renderer

- `winit`: native window, events, physical/logical coordinates, and redraw notifications.
- `glutin` / `glutin-winit`: window surface and explicitly requested GLES 3.0 context (`src/platform/context.rs`). `src/platform/pacing.rs` keeps frames to the display's rate.
- `glow`: GLES calls and custom GLSL ES 3.00 shaders (`src/platform/gles/shaders.rs`).
- `fontdue`: glyph rasterization into a fixed grayscale atlas (`src/platform/gles/atlas.rs`, `fonts.rs`).
- `bytemuck`: safe conversion of vertex floats to upload bytes.

Normal callbacks return `FrameAction::Wait`; the runner requests more frames while core effects are active, or waits for input/tooltip deadlines when settled. Use `FrameAction::Redraw` for additional application-owned animation, or `FrameAction::Exit` to submit the final frame and close. CPU/GPU buffers retain capacity, labels use a bounded shared-text cache, and text/geometry share one indexed draw batch with premultiplied alpha. The glyph atlas is uploaded only when changed and rebuilt on scale changes.

## Components & Documentation

Read the technical documentation under [docs/](docs/README.md), including:

- [Development Guide](DEVELOPMENT.md) — folder structure, colocated `.spec.rs` tests, and adding new widgets or design systems.
- [Implementation Progress](docs/implementation-progress.md) — tested states, source references, optimization evidence, and remaining variants.
- [Component Catalog](docs/components/README.md) — per-family specifications, tokens, and motion records.
- [Goal & Review Workflow](docs/goal.md) — overall Android UI and Material Design 3 parity goal.

On Wayland this is an ordinary toplevel, not yet a layer-shell launcher surface. Text is shaped with font fallback in both directions, and [text fields](docs/components/text-field.md#editable-text) can be edited with selection, clipboard, undo and input methods. SpectreOS apps do not use these fields yet. Native screen-reader integration, full widget variants, atlas paging/eviction, and partial repainting remain ongoing. A full atlas produces an error rather than silently corrupting text.

## Validation

```sh
cargo test --all-features
cargo test --test allocations
cargo clippy --all-targets --all-features -- -D warnings
```

From the repository root, run the headless graphics test with Weston installed:

```sh
python3 tools/test-bhoo-wayland.py
```

It starts isolated Weston sessions at 1× and 2× scale and checks launcher/gallery framebuffer pixels, disabled fill, text and clipping, including the gallery with reduced motion. It uses Mesa software rendering for repeatability; it is not a hardware performance benchmark.

For the `desktop` feature, run this on Linux with Xvfb, xdotool, xclip, dbus-daemon, python3-dbus and python3-gi installed, or on Windows:

```sh
python3 tools/test-bhoo-desktop.py
```

It checks the same pixels on X11 (1× and 2×) or Windows, that an endless animation keeps to the display's rate, and that an untouched window uses next to no processor time. On Windows, set `BHOO_ANGLE` to a folder with ANGLE's two libraries to test with them.

Dev/test builds omit debug information and incremental caches; release strips symbols and uses thin LTO. Use `cargo clean --profile dev` to reclaim debug/test build artifacts while retaining release output.

For a diagnostic screenshot inside a Wayland session:

```sh
BHOO_CAPTURE=/tmp/bhoo.ppm cargo run --features wayland --example launcher -- --smoke-test
```

Keep `Ui` between frames and supply pointer press/release edges to `Ui::frame`, or reuse a command buffer with `Ui::frame_into`. Build widgets each frame with unique, stable widget IDs. Application state stays with the caller.

Licensed under the [GNU GPL v3](../../../../LICENSE).
