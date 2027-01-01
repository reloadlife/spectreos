use super::{Renderer, Result, system_fonts, system_fonts::Family};
use crate::{AppFonts, FontFamily, TextStyle, fast_hash::FastHashMap};
use harfrust::{Buffer, Direction, Font as HbFont, ShapeOptions, ShaperFont, shape};
use skrifa::{
    FontRef, MetadataProvider,
    bitmap::{BitmapData, BitmapFormat, BitmapStrikes, Origin as BitmapOrigin},
    instance::{LocationRef, Size},
    outline::{
        DrawSettings, Engine, GlyphStyles, HintingInstance, HintingOptions, OutlineGlyphFormat,
        OutlinePen, SmoothMode, Target,
    },
};
use std::{
    cell::{OnceCell, RefCell},
    path::{Path, PathBuf},
    sync::Arc,
};
use unicode_bidi::BidiInfo;
use zeno::{Command as ZenoCmd, Mask, Origin, Point, Scratch, Vector};

#[derive(Clone, Debug)]
pub(super) struct ShapedGlyph {
    pub(super) font_id: u16,
    pub(super) glyph_id: u32,
    /// Byte offset in the line of the first character it belongs to.
    pub(super) cluster: u32,
    pub(super) x_advance: f32, // physical pixels at px_size
    pub(super) x_offset: f32,  // physical pixels at px_size
    pub(super) y_offset: f32,  // physical pixels at px_size (Y-up from baseline)
    pub(super) synthetic_italic: bool,
    pub(super) synthetic_bold: bool,
    pub(super) is_color: bool,
    pub(super) rtl: bool,
}

#[derive(Clone, Debug)]
pub(super) struct ShapedLine {
    pub(super) glyphs: Vec<ShapedGlyph>,
    pub(super) total_advance_px: f32,
    pub(super) baseline_offset_px: f32, // (ascent + descent) * 0.5 in physical px
    pub(super) has_color_glyphs: bool,
    /// Whether the line as a whole runs from right to left.
    pub(super) rtl: bool,
}

pub(super) struct RasterizedGlyph {
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) bitmap: Vec<u8>,
}

pub(super) struct RasterizedColorGlyph {
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) rgba: Vec<u8>,
}

struct ZenoPen<'a> {
    cmds: &'a mut Vec<ZenoCmd>,
}

impl OutlinePen for ZenoPen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.cmds.push(ZenoCmd::MoveTo(Point::new(x, -y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.cmds.push(ZenoCmd::LineTo(Point::new(x, -y)));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.cmds
            .push(ZenoCmd::QuadTo(Point::new(cx0, -cy0), Point::new(x, -y)));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.cmds.push(ZenoCmd::CurveTo(
            Point::new(cx0, -cy0),
            Point::new(cx1, -cy1),
            Point::new(x, -y),
        ));
    }
    fn close(&mut self) {
        self.cmds.push(ZenoCmd::Close);
    }
}

/// Read-only font backing using shared OS page-cache `mmap` on Unix (0 private dirty RAM)
/// with an owned `Vec<u8>` fallback.
pub(super) enum FontBytes {
    #[cfg(unix)]
    Mmap { ptr: *const u8, len: usize },
    #[cfg(windows)]
    Mapped(super::system_fonts::MappedFile),
    Static(&'static [u8]),
    Owned(Vec<u8>),
}

// SAFETY: `Mmap` points to an immutable `PROT_READ` mapping valid until `Drop`.
unsafe impl Send for FontBytes {}
unsafe impl Sync for FontBytes {}

impl AsRef<[u8]> for FontBytes {
    fn as_ref(&self) -> &[u8] {
        match self {
            #[cfg(unix)]
            Self::Mmap { ptr, len } => unsafe { std::slice::from_raw_parts(*ptr, *len) },
            #[cfg(windows)]
            Self::Mapped(file) => file.bytes(),
            Self::Static(bytes) => bytes,
            Self::Owned(v) => v.as_slice(),
        }
    }
}

impl Drop for FontBytes {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Self::Mmap { ptr, len } = *self
            && len > 0
            && !ptr.is_null()
        {
            unsafe extern "C" {
                fn munmap(addr: *mut std::ffi::c_void, len: usize) -> i32;
            }
            unsafe {
                let _ = munmap(ptr as *mut std::ffi::c_void, len);
            }
        }
    }
}

impl FontBytes {
    fn load(path: &Path) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            const PROT_READ: i32 = 1;
            const MAP_SHARED: i32 = 1;
            unsafe extern "C" {
                fn mmap(
                    addr: *mut std::ffi::c_void,
                    len: usize,
                    prot: i32,
                    flags: i32,
                    fd: i32,
                    offset: i64,
                ) -> *mut std::ffi::c_void;
            }
            let file = std::fs::File::open(path)?;
            let len = file.metadata()?.len() as usize;
            if len == 0 {
                return Ok(Self::Owned(Vec::new()));
            }
            let ptr = unsafe {
                mmap(
                    std::ptr::null_mut(),
                    len,
                    PROT_READ,
                    MAP_SHARED,
                    file.as_raw_fd(),
                    0,
                )
            };
            if ptr != usize::MAX as *mut std::ffi::c_void && !ptr.is_null() {
                return Ok(Self::Mmap {
                    ptr: ptr.cast::<u8>(),
                    len,
                });
            }
        }
        #[cfg(windows)]
        if let Some(file) = super::system_fonts::MappedFile::open(path) {
            return Ok(Self::Mapped(file));
        }
        Ok(Self::Owned(std::fs::read(path)?))
    }
}

pub(super) struct FontFace {
    data: Arc<FontBytes>,
    font_index: u32,
    hb_font: HbFont,
    upem: f32,
    ascent_norm: f32,
    descent_norm: f32,
    use_autohint: bool,
    has_color_bitmaps: bool,
    autohint_styles: RefCell<Option<GlyphStyles>>,
    hinters: RefCell<FastHashMap<u16, HintingInstance>>,
}

impl FontFace {
    fn from_path(path: &Path) -> Option<Self> {
        let bytes = FontBytes::load(path).ok()?;
        Self::from_font_bytes(bytes, 0)
    }

    fn from_path_emoji(path: &Path) -> Option<Self> {
        let index = crate::inspect_emoji_font(path).map_or(0, |info| info.face_index);
        let bytes = FontBytes::load(path).ok()?;
        Self::from_font_bytes(bytes, index)
    }

    fn from_font_bytes(bytes: FontBytes, font_index: u32) -> Option<Self> {
        let data = Arc::new(bytes);
        let font_ref = FontRef::from_index(data.as_ref().as_ref(), font_index).ok()?;
        let shared_blob: Arc<dyn AsRef<[u8]> + Send + Sync> = data.clone();
        let hb_font = HbFont::new(shared_blob, font_index)?;
        let upem = (hb_font.units_per_em() as f32).max(1.0);
        let m = font_ref.metrics(Size::unscaled(), LocationRef::default());
        let outlines = font_ref.outline_glyphs();
        // Match FreeType's FT_LOAD_TARGET_LIGHT: always use the autohinter for non-tricky
        // TrueType (`glyf`) fonts so vertical stem/x-height alignment works even on unhinted
        // fonts that include a dummy `prep` stub (e.g. Google Fonts), while CFF/OTF fonts
        // keep their native vertical stem hinter and hint-reliant fonts keep the interpreter.
        let use_autohint = outlines.format() == Some(OutlineGlyphFormat::Glyf)
            && !outlines.require_interpreter();
        let strikes = BitmapStrikes::new(&font_ref);
        let has_color_bitmaps = matches!(
            strikes.format(),
            Some(BitmapFormat::Sbix | BitmapFormat::Cbdt)
        ) && !strikes.is_empty();
        Some(Self {
            data,
            font_index,
            hb_font,
            upem,
            ascent_norm: m.ascent / upem,
            descent_norm: m.descent / upem,
            use_autohint,
            has_color_bitmaps,
            autohint_styles: RefCell::new(None),
            hinters: RefCell::new(FastHashMap::default()),
        })
    }

    pub(super) fn has_color_bitmaps(&self) -> bool {
        self.has_color_bitmaps
    }

    pub(super) fn has_char(&self, ch: char) -> bool {
        self.hb_font.charmap().map_unicode(ch).is_some()
    }

    pub(super) fn baseline_offset_px(&self, px_size: u16) -> f32 {
        (self.ascent_norm + self.descent_norm) * 0.5 * px_size as f32
    }

    pub(super) fn rasterize_color_glyph(
        &self,
        glyph_id: u32,
        px_size: u16,
    ) -> Option<RasterizedColorGlyph> {
        if !self.has_color_bitmaps {
            return None;
        }
        let font_ref = FontRef::from_index(self.data.as_ref().as_ref(), self.font_index).ok()?;
        let strikes = BitmapStrikes::new(&font_ref);
        let glyph = strikes.glyph_for_size(Size::new(px_size as f32), skrifa::GlyphId::new(glyph_id))?;
        let (src_w, src_h, src_rgba) = match glyph.data {
            BitmapData::Png(png_bytes) => decode_png_rgba(png_bytes)?,
            BitmapData::Bgra(bgra_bytes) => {
                let w = glyph.width as usize;
                let h = glyph.height as usize;
                if w == 0 || h == 0 || bgra_bytes.len() < w.checked_mul(h)?.checked_mul(4)? {
                    return None;
                }
                let mut rgba = Vec::with_capacity(w * h * 4);
                for px in bgra_bytes[..w * h * 4].chunks_exact(4) {
                    rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
                (w, h, rgba)
            }
            BitmapData::Mask(_) => return None,
        };
        if src_w == 0 || src_h == 0 {
            return None;
        }
        let scale_x = px_size as f32 / glyph.ppem_x.max(1.0);
        let scale_y = px_size as f32 / glyph.ppem_y.max(1.0);
        let dst_w = ((src_w as f32 * scale_x).round() as usize).clamp(1, 256);
        let dst_h = ((src_h as f32 * scale_y).round() as usize).clamp(1, 256);
        let rgba = if dst_w == src_w && dst_h == src_h {
            src_rgba
        } else {
            resample_rgba(&src_rgba, src_w, src_h, dst_w, dst_h)
        };
        let unit_scale = px_size as f32 / self.upem;
        let left = (glyph.bearing_x * unit_scale + glyph.inner_bearing_x * scale_x).round() as i32;
        let top = match glyph.placement_origin {
            BitmapOrigin::TopLeft => {
                -(glyph.bearing_y * unit_scale + glyph.inner_bearing_y * scale_y).round() as i32
            }
            BitmapOrigin::BottomLeft => {
                let bottom_up = glyph.bearing_y * unit_scale + glyph.inner_bearing_y * scale_y;
                -(bottom_up + dst_h as f32).round() as i32
            }
        };
        Some(RasterizedColorGlyph {
            left,
            top,
            width: dst_w,
            height: dst_h,
            rgba,
        })
    }

    pub(super) fn rasterize_glyph(
        &self,
        glyph_id: u32,
        px_size: u16,
        sub_bin: u8,
        synthetic_bold: bool,
        scratch: &mut Scratch,
        pen_cmds: &mut Vec<ZenoCmd>,
    ) -> Option<RasterizedGlyph> {
        let font_ref = FontRef::from_index(self.data.as_ref().as_ref(), self.font_index).ok()?;
        let outlines = font_ref.outline_glyphs();
        let glyph = outlines.get(skrifa::GlyphId::new(glyph_id))?;
        let size = Size::new(px_size as f32);

        pen_cmds.clear();
        let mut pen = ZenoPen { cmds: pen_cmds };

        // FreeType/Android-style light vertical-only hinting (preserves linear horizontal metrics
        // so 4x horizontal subpixel positioning stays jitter-free while snapping horizontal bars,
        // x-height, cap-height, and baselines to crisp pixel rows).
        let drawn = if px_size <= 96 {
            let mut hinters = self.hinters.borrow_mut();
            if !hinters.contains_key(&px_size) {
                if hinters.len() >= 32 {
                    hinters.clear();
                }
                let engine = if self.use_autohint {
                    let mut styles = self.autohint_styles.borrow_mut();
                    let styles = styles
                        .get_or_insert_with(|| GlyphStyles::new(&outlines))
                        .clone();
                    Engine::Auto(Some(styles))
                } else {
                    Engine::AutoFallback
                };
                let target = if outlines.require_interpreter() {
                    Target::Mono
                } else {
                    Target::Smooth {
                        mode: SmoothMode::Light,
                        symmetric_rendering: true,
                        preserve_linear_metrics: true,
                    }
                };
                let options = HintingOptions { engine, target };
                if let Ok(hinter) =
                    HintingInstance::new(&outlines, size, LocationRef::default(), options)
                {
                    hinters.insert(px_size, hinter);
                }
            }
            if let Some(hinter) = hinters.get(&px_size) {
                glyph
                    .draw(DrawSettings::hinted(hinter, false), &mut pen)
                    .is_ok()
            } else {
                glyph
                    .draw(
                        DrawSettings::unhinted(size, LocationRef::default()),
                        &mut pen,
                    )
                    .is_ok()
            }
        } else {
            glyph
                .draw(
                    DrawSettings::unhinted(size, LocationRef::default()),
                    &mut pen,
                )
                .is_ok()
        };

        if !drawn || pen.cmds.is_empty() {
            return Some(RasterizedGlyph {
                left: 0,
                top: 0,
                width: 0,
                height: 0,
                bitmap: Vec::new(),
            });
        }

        let sub_x = (sub_bin & 3) as f32 * 0.25;
        let sub_offset = Vector::new(sub_x, 0.0);
        let (bitmap, placement) = Mask::with_scratch(pen.cmds.as_slice(), scratch)
            .origin(Origin::TopLeft)
            .offset(sub_offset)
            .render_offset(sub_offset)
            .render();

        let (width, height, bitmap) =
            if synthetic_bold && placement.width > 0 && placement.height > 0 {
                dilate_bold_bitmap(
                    placement.width as usize,
                    placement.height as usize,
                    bitmap,
                    px_size,
                )
            } else {
                (placement.width as usize, placement.height as usize, bitmap)
            };

        Some(RasterizedGlyph {
            left: placement.left,
            top: placement.top,
            width,
            height,
            bitmap,
        })
    }
}

#[derive(Default)]
pub(super) struct FamilyFaces {
    light: Option<u16>,
    regular: Option<u16>,
    medium: Option<u16>,
    bold: Option<u16>,
    black: Option<u16>,
    italic: Option<u16>,
    bold_italic: Option<u16>,
}

impl FamilyFaces {
    pub(super) fn select(&self, weight_bucket: u8, italic: bool) -> Option<(u16, bool, bool)> {
        if italic && weight_bucket >= 3 {
            if let Some(f) = self.bold_italic {
                return Some((f, false, false));
            }
            if let Some(f) = self.bold {
                return Some((f, true, false));
            }
            if let Some(f) = self.italic {
                return Some((f, false, true));
            }
            return self.regular.map(|f| (f, true, true));
        }
        if italic {
            if let Some(f) = self.italic {
                return Some((f, false, false));
            }
            return self.regular.map(|f| (f, true, false));
        }
        if weight_bucket >= 4 {
            if let Some(f) = self.black {
                return Some((f, false, false));
            }
            if let Some(f) = self.bold {
                return Some((f, false, false));
            }
            return self.regular.map(|f| (f, false, true));
        }
        if weight_bucket >= 3 {
            if let Some(f) = self.bold {
                return Some((f, false, false));
            }
            if let Some(f) = self.medium {
                return Some((f, false, true));
            }
            return self.regular.map(|f| (f, false, true));
        }
        if weight_bucket == 2
            && let Some(f) = self.medium
        {
            return Some((f, false, false));
        }
        if weight_bucket == 0
            && let Some(f) = self.light
        {
            return Some((f, false, false));
        }
        self.regular.map(|f| (f, false, false))
    }
}

struct FontSlot {
    path: Option<PathBuf>,
    emoji: bool,
    loaded: OnceCell<Option<FontFace>>,
}

impl FontSlot {
    fn eager(face: FontFace) -> Self {
        let loaded = OnceCell::new();
        let _ = loaded.set(Some(face));
        Self {
            path: None,
            emoji: false,
            loaded,
        }
    }

    fn lazy(path: PathBuf) -> Self {
        Self {
            path: Some(path),
            emoji: false,
            loaded: OnceCell::new(),
        }
    }

    fn lazy_emoji(path: PathBuf) -> Self {
        Self {
            path: Some(path),
            emoji: true,
            loaded: OnceCell::new(),
        }
    }

    fn get(&self) -> Option<&FontFace> {
        self.loaded
            .get_or_init(|| {
                self.path.as_deref().and_then(|p| {
                    if self.emoji {
                        FontFace::from_path_emoji(p)
                    } else {
                        FontFace::from_path(p)
                    }
                })
            })
            .as_ref()
    }
}

pub(super) struct FontSet {
    faces: Vec<FontSlot>,
    sans: FamilyFaces,
    serif: FamilyFaces,
    mono: FamilyFaces,
    display: FamilyFaces,
    fallbacks: Vec<u16>,
    system_emoji_face: Option<u16>,
    emoji_face: Option<u16>,
    emoji_override_path: Option<PathBuf>,
}

/// Discover system font directories across NixOS (`/etc/fonts/conf.d/00-nixos-cache.conf`,
/// `/etc/fonts/fonts.conf`), `BHOO_FONT_DIRS`, standard FHS font roots, and the
/// font folders of other Linux desktops and Windows.
pub(crate) fn discover_system_font_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push_dir = |p: PathBuf| {
        if p.is_dir() && !dirs.contains(&p) {
            dirs.push(p);
        }
    };
    let push_font_root = |root: &Path, push: &mut dyn FnMut(PathBuf)| {
        push(root.to_path_buf());
        let sf = root.join("share/fonts");
        if sf.is_dir() {
            push(sf.clone());
            if let Ok(entries) = std::fs::read_dir(&sf) {
                for entry in entries.flatten() {
                    let sub = entry.path();
                    if sub.is_dir() {
                        push(sub);
                    }
                }
            }
        }
    };

    if let Some(env_dirs) = std::env::var_os("BHOO_FONT_DIRS") {
        for part in std::env::split_paths(&env_dirs) {
            push_font_root(&part, &mut push_dir);
        }
    }

    for cfg in [
        "/etc/fonts/conf.d/00-nixos-cache.conf",
        "/etc/fonts/fonts.conf",
    ] {
        if let Ok(text) = std::fs::read_to_string(cfg) {
            let mut rest = text.as_str();
            while let Some(start) = rest.find("<dir>") {
                let after = &rest[start + 5..];
                let Some(end) = after.find("</dir>") else {
                    break;
                };
                let raw = after[..end].trim();
                if raw.starts_with('/') {
                    push_font_root(Path::new(raw), &mut push_dir);
                }
                rest = &after[end + 6..];
            }
        }
    }

    for dir in [
        "/run/current-system/sw/share/fonts/truetype",
        "/run/current-system/sw/share/fonts/shabnam-fonts",
        "/run/current-system/sw/share/fonts/Adwaita",
        "/run/current-system/sw/share/fonts/noto",
        "/run/current-system/sw/share/fonts",
        "/usr/share/fonts/truetype/roboto",
        "/usr/share/fonts/roboto",
        "/usr/share/fonts/Adwaita",
        "/usr/share/fonts/truetype/dejavu",
        "/usr/share/fonts/TTF",
        "/usr/share/fonts/truetype/liberation",
        "/usr/share/fonts/liberation",
        "/usr/share/fonts/noto",
        "/usr/share/fonts/truetype/noto",
        "/system/fonts",
        "/var/lib/waydroid/rootfs/system/fonts",
        "/var/lib/waydroid/rootfs/system/product/fonts",
    ] {
        push_dir(PathBuf::from(dir));
    }
    for dir in system_fonts::desktop_dirs() {
        push_dir(dir);
    }
    dirs
}

/// Locate the best available primary UI font (preferring Roboto, then Segoe UI on Windows, then
/// Adwaita/DejaVu/Liberation/Noto, then whatever else the system has).
#[cfg_attr(not(feature = "wayland"), allow(dead_code))]
pub(crate) fn find_default_primary_font() -> Option<PathBuf> {
    let dirs = discover_system_font_dirs();
    let windows = system_fonts::WINDOWS_SANS
        .iter()
        .map(|family| family.regular)
        .filter(|_| cfg!(windows));
    for name in ["Roboto-Regular.ttf", "RobotoStatic-Regular.ttf"]
        .into_iter()
        .chain(windows)
        .chain([
            "AdwaitaSans-Regular.ttf",
            "DejaVuSans.ttf",
            "LiberationSans-Regular.ttf",
            "NotoSans-Regular.ttf",
        ])
    {
        for dir in &dirs {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    system_fonts::other_primary_font(&dirs)
}

impl FontSet {
    pub(super) fn load(primary_path: &Path) -> Result<Self> {
        let bytes = FontBytes::load(primary_path)
            .map_err(|e| format!("Font {}: {e}", primary_path.display()))?;
        let primary = FontFace::from_font_bytes(bytes, 0).ok_or("Invalid primary font")?;
        Self::around(primary, primary_path)
    }

    /// The app's own fonts for its text, and the system's for everything else.
    pub(super) fn from_app(fonts: &AppFonts) -> Result<Self> {
        let face = |bytes| {
            FontFace::from_font_bytes(FontBytes::Static(bytes), 0).ok_or("Invalid font in the app")
        };
        let mut set = Self::around(face(fonts.regular)?, Path::new(""))?;
        let mut add = |bytes: Option<&'static [u8]>| -> Result<Option<u16>> {
            let Some(bytes) = bytes else { return Ok(None) };
            set.faces.push(FontSlot::eager(face(bytes)?));
            Ok(Some(set.faces.len() as u16 - 1))
        };
        let (medium, bold) = (add(fonts.medium)?, add(fonts.bold)?);
        // Styles the app has no font for are made from these, not taken from another family.
        set.sans = FamilyFaces {
            regular: Some(0),
            medium,
            bold,
            ..FamilyFaces::default()
        };
        Ok(set)
    }

    /// A font in one weight, which is used for all.
    pub(super) fn set_display(&mut self, bytes: &'static [u8]) -> Result<()> {
        let face = FontFace::from_font_bytes(FontBytes::Static(bytes), 0)
            .ok_or("Invalid font in the app")?;
        self.faces.push(FontSlot::eager(face));
        let only = Some(self.faces.len() as u16 - 1);
        self.display = FamilyFaces {
            regular: only,
            medium: only,
            bold: only,
            ..FamilyFaces::default()
        };
        Ok(())
    }

    fn around(primary: FontFace, primary_path: &Path) -> Result<Self> {
        let mut faces: Vec<FontSlot> = vec![FontSlot::eager(primary)];
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(parent) = primary_path.parent()
            && !parent.as_os_str().is_empty()
        {
            dirs.push(parent.to_path_buf());
        }
        for p in discover_system_font_dirs() {
            if !dirs.contains(&p) {
                dirs.push(p);
            }
        }

        let sibling_dir = primary_path.parent();
        let stem = primary_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let base_stem = stem
            .strip_suffix("-Regular")
            .or_else(|| stem.strip_suffix("Regular"))
            .unwrap_or(stem);

        let try_add = |faces: &mut Vec<FontSlot>, path: &Path| -> Option<u16> {
            if !path.is_file() {
                return None;
            }
            let id = faces.len() as u16;
            faces.push(FontSlot::lazy(path.to_path_buf()));
            Some(id)
        };

        let load_sibling = |faces: &mut Vec<FontSlot>, suffixes: &[&str]| -> Option<u16> {
            let dir = sibling_dir?;
            if base_stem.is_empty() {
                return None;
            }
            for suffix in suffixes {
                for ext in ["ttf", "otf"] {
                    let candidate = dir.join(format!("{base_stem}{suffix}.{ext}"));
                    if candidate != primary_path
                        && let Some(id) = try_add(faces, &candidate)
                    {
                        return Some(id);
                    }
                }
            }
            None
        };

        let load_from_dirs = |faces: &mut Vec<FontSlot>, names: &[&str]| -> Option<u16> {
            for dir in &dirs {
                for name in names {
                    let candidate = dir.join(name);
                    if let Some(id) = try_add(faces, &candidate) {
                        return Some(id);
                    }
                }
            }
            None
        };

        // Every style of one family, from the first folder that has it.
        let load_family = |faces: &mut Vec<FontSlot>, family: &Family| -> Option<FamilyFaces> {
            let dir = dirs.iter().find(|dir| dir.join(family.regular).is_file())?;
            let mut add = |name: Option<&str>| try_add(faces, &dir.join(name?));
            Some(FamilyFaces {
                light: add(family.light),
                regular: add(Some(family.regular)),
                medium: add(family.medium),
                bold: add(family.bold),
                black: add(family.black),
                italic: add(family.italic),
                bold_italic: add(family.bold_italic),
            })
        };
        let load_windows = |faces: &mut Vec<FontSlot>, families: &[Family]| {
            families
                .iter()
                .filter(|_| cfg!(windows))
                .find_map(|family| load_family(faces, family))
        };

        let sans_light = load_sibling(&mut faces, &["-Light", "Light"]).or_else(|| {
            load_from_dirs(
                &mut faces,
                &[
                    "RobotoStatic-Light.ttf",
                    "Roboto-Light.ttf",
                    "NotoSans-Light.ttf",
                ],
            )
        });
        let sans_medium = load_sibling(&mut faces, &["-Medium", "Medium"]).or_else(|| {
            load_from_dirs(
                &mut faces,
                &[
                    "RobotoStatic-Medium.ttf",
                    "Roboto-Medium.ttf",
                    "Lato-Medium.ttf",
                    "NotoSans-Medium.ttf",
                ],
            )
        });
        let sans_bold = load_sibling(&mut faces, &["-Bold", "Bold"]).or_else(|| {
            load_from_dirs(
                &mut faces,
                &[
                    "RobotoStatic-Bold.ttf",
                    "Roboto-Bold.ttf",
                    "DejaVuSans-Bold.ttf",
                    "LiberationSans-Bold.ttf",
                    "NotoSans-Bold.ttf",
                    "SourceSansPro-Bold.ttf",
                    "Lato-Bold.ttf",
                ],
            )
        });
        let sans_black = load_sibling(&mut faces, &["-Black", "Black"]).or_else(|| {
            load_from_dirs(&mut faces, &["RobotoStatic-Black.ttf", "Roboto-Black.ttf"])
        });
        let sans_italic = load_sibling(&mut faces, &["-Italic", "-Oblique", "Italic", "Oblique"])
            .or_else(|| {
                load_from_dirs(
                    &mut faces,
                    &[
                        "RobotoStatic-Italic.ttf",
                        "Roboto-Italic.ttf",
                        "AdwaitaSans-Italic.ttf",
                        "DejaVuSans-Oblique.ttf",
                        "LiberationSans-Italic.ttf",
                        "NotoSans-Italic.ttf",
                        "SourceSansPro-Italic.ttf",
                        "Lato-Italic.ttf",
                    ],
                )
            });
        let sans_bold_italic = load_sibling(
            &mut faces,
            &["-BoldItalic", "-BoldOblique", "BoldItalic", "BoldOblique"],
        )
        .or_else(|| {
            load_from_dirs(
                &mut faces,
                &[
                    "RobotoStatic-BoldItalic.ttf",
                    "Roboto-BoldItalic.ttf",
                    "DejaVuSans-BoldOblique.ttf",
                    "LiberationSans-BoldItalic.ttf",
                    "NotoSans-BoldItalic.ttf",
                    "SourceSansPro-BoldItalic.ttf",
                    "Lato-BoldItalic.ttf",
                ],
            )
        });

        let sans = FamilyFaces {
            light: sans_light,
            regular: Some(0),
            medium: sans_medium,
            bold: sans_bold,
            black: sans_black,
            italic: sans_italic,
            bold_italic: sans_bold_italic,
        };
        // Keep one family's styles together, whatever else is installed.
        let sans = match system_fonts::family_of(&system_fonts::WINDOWS_SANS, primary_path)
            .and_then(|family| load_family(&mut faces, family))
        {
            Some(known) => FamilyFaces {
                regular: Some(0),
                ..known
            },
            None => sans,
        };

        let serif = FamilyFaces {
            light: None,
            regular: load_from_dirs(
                &mut faces,
                &[
                    "NotoSerif-Regular.ttf",
                    "DejaVuSerif.ttf",
                    "LiberationSerif-Regular.ttf",
                    "DroidSerif-Regular.ttf",
                ],
            ),
            medium: None,
            bold: load_from_dirs(
                &mut faces,
                &[
                    "NotoSerif-Bold.ttf",
                    "DejaVuSerif-Bold.ttf",
                    "LiberationSerif-Bold.ttf",
                    "DroidSerif-Bold.ttf",
                ],
            ),
            black: None,
            italic: load_from_dirs(
                &mut faces,
                &[
                    "NotoSerif-Italic.ttf",
                    "DejaVuSerif-Italic.ttf",
                    "LiberationSerif-Italic.ttf",
                    "DroidSerif-Italic.ttf",
                ],
            ),
            bold_italic: load_from_dirs(
                &mut faces,
                &[
                    "NotoSerif-BoldItalic.ttf",
                    "DejaVuSerif-BoldItalic.ttf",
                    "LiberationSerif-BoldItalic.ttf",
                    "DroidSerif-BoldItalic.ttf",
                ],
            ),
        };

        let mono = FamilyFaces {
            light: None,
            regular: load_from_dirs(
                &mut faces,
                &[
                    "AdwaitaMono-Regular.ttf",
                    "DroidSansMono.ttf",
                    "DejaVuSansMono.ttf",
                    "LiberationMono-Regular.ttf",
                    "NotoSansMono-Regular.ttf",
                ],
            ),
            medium: None,
            bold: load_from_dirs(
                &mut faces,
                &[
                    "AdwaitaMono-Bold.ttf",
                    "DejaVuSansMono-Bold.ttf",
                    "LiberationMono-Bold.ttf",
                    "NotoSansMono-Bold.ttf",
                ],
            ),
            black: None,
            italic: load_from_dirs(
                &mut faces,
                &[
                    "AdwaitaMono-Italic.ttf",
                    "DejaVuSansMono-Oblique.ttf",
                    "LiberationMono-Italic.ttf",
                    "NotoSansMono-Italic.ttf",
                ],
            ),
            bold_italic: load_from_dirs(
                &mut faces,
                &[
                    "AdwaitaMono-BoldItalic.ttf",
                    "DejaVuSansMono-BoldOblique.ttf",
                    "LiberationMono-BoldItalic.ttf",
                    "NotoSansMono-BoldItalic.ttf",
                ],
            ),
        };

        let serif = load_windows(&mut faces, &system_fonts::WINDOWS_SERIF).unwrap_or(serif);
        let mono = load_windows(&mut faces, &system_fonts::WINDOWS_MONO).unwrap_or(mono);

        // Fallback faces for Persian/Arabic scripts & UI symbols missing in primary Latin face.
        let mut fallbacks = Vec::new();
        for candidates in [
            &[
                "Shabnam-FD.ttf",
                "Shabnam.ttf",
                "Vazirmatn-Regular.ttf",
                "NotoSansArabic-Regular.ttf",
            ][..],
            &["NotoSansHebrew-Regular.ttf"][..],
            &["DejaVuSans.ttf"][..],
            &["NotoSansSymbols2-Regular.ttf", "AdwaitaSans-Regular.ttf"][..],
        ]
        .into_iter()
        .chain(system_fonts::DESKTOP_FALLBACKS)
        {
            if let Some(id) = load_from_dirs(&mut faces, candidates) {
                fallbacks.push(id);
            }
        }

        // System default color emoji font discovery (open-source defaults first).
        let emoji_candidates = [
            "NotoColorEmoji.ttf",
            "NotoColorEmoji-Regular.ttf",
            "TwemojiMozilla.ttf",
            "TwitterColorEmoji-SVGinOT.ttf",
            "OpenMoji-Color.ttf",
            "JoyPixels-Color.ttf",
            "AppleColorEmoji.ttc",
            "AppleColorEmoji.ttf",
            // Windows. Its color layers are not drawn yet, so these show in the text's color.
            "seguiemj.ttf",
        ];
        let mut system_emoji_face = None;
        'emoji_search: for name in emoji_candidates {
            for dir in &dirs {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    let id = faces.len() as u16;
                    faces.push(FontSlot::lazy_emoji(candidate));
                    system_emoji_face = Some(id);
                    break 'emoji_search;
                }
            }
        }

        let mut set = Self {
            faces,
            sans,
            serif,
            mono,
            display: FamilyFaces::default(),
            fallbacks,
            system_emoji_face,
            emoji_face: system_emoji_face,
            emoji_override_path: None,
        };
        if let Some(session_emoji) = crate::load_session_emoji_font() {
            let _ = set.set_emoji_font(Some(&session_emoji));
        }
        Ok(set)
    }

    /// Update the active user emoji font override (or `None` to restore the system default).
    /// Returns `true` when the active emoji font changed and glyph/shape caches should be cleared.
    pub(super) fn set_emoji_font(&mut self, override_path: Option<&Path>) -> bool {
        let next = override_path
            .filter(|p| !p.as_os_str().is_empty() && p.is_file())
            .map(Path::to_path_buf);
        if self.emoji_override_path == next {
            return false;
        }
        self.emoji_override_path = next.clone();
        if let Some(path) = next {
            if let Some(face) = FontFace::from_path_emoji(&path) {
                let id = self.faces.len() as u16;
                self.faces.push(FontSlot::eager(face));
                self.emoji_face = Some(id);
            } else {
                self.emoji_face = self.system_emoji_face;
            }
        } else {
            self.emoji_face = self.system_emoji_face;
        }
        true
    }

    pub(super) fn face(&self, id: u16) -> &FontFace {
        self.faces
            .get(id as usize)
            .and_then(FontSlot::get)
            .unwrap_or_else(|| self.faces[0].get().expect("primary font loaded"))
    }

    pub(super) fn select(&self, family: u8, weight_bucket: u8, italic: bool) -> (u16, bool, bool) {
        let faces = match family {
            1 => &self.serif,
            2 => &self.mono,
            3 => &self.display,
            _ => &self.sans,
        };
        faces
            .select(weight_bucket, italic)
            .or_else(|| self.sans.select(weight_bucket, italic))
            .unwrap_or((0, italic, weight_bucket >= 3))
    }

    fn resolve_face_for_char(
        &self,
        ch: char,
        next_ch: Option<char>,
        primary_id: u16,
        syn_i: bool,
        syn_b: bool,
        italic: bool,
        weight_bucket: u8,
    ) -> (u16, bool, bool) {
        if is_emoji_preferred(ch, next_ch)
            && let Some(emoji_id) = self.emoji_face
            && self.faces[emoji_id as usize]
                .get()
                .is_some_and(|f| f.has_char(ch))
        {
            return (emoji_id, false, false);
        }
        if self.face(primary_id).has_char(ch) {
            return (primary_id, syn_i, syn_b);
        }
        for &fb_id in &self.fallbacks {
            if self.faces[fb_id as usize]
                .get()
                .is_some_and(|f| f.has_char(ch))
            {
                return (fb_id, italic, weight_bucket >= 3);
            }
        }
        if let Some(emoji_id) = self.emoji_face
            && self.faces[emoji_id as usize]
                .get()
                .is_some_and(|f| f.has_char(ch))
        {
            return (emoji_id, false, false);
        }
        (primary_id, syn_i, syn_b)
    }

    /// Shape a single line of UTF-8 text using `unicode-bidi` (for Arabic/Persian RTL + mixed BiDi)
    /// and `harfrust` (full HarfBuzz OpenType GSUB/GPOS shaping, kerning, ligatures, contextual joining).
    pub(super) fn shape_line(
        &self,
        text: &str,
        family: u8,
        weight_bucket: u8,
        italic: bool,
        px_size: u16,
        shaper_buf: &mut Buffer,
    ) -> ShapedLine {
        let (primary_id, syn_i, syn_b) = self.select(family, weight_bucket, italic);
        let baseline_offset_px = self.face(primary_id).baseline_offset_px(px_size);
        let mut glyphs = Vec::with_capacity(text.len());
        let mut total_advance_px = 0.0f32;
        let mut has_color_glyphs = false;

        // Fast-path pure ASCII LTR strings directly into HarfRust without BiDi allocation overhead
        if text.is_ascii() {
            let mut filtered = String::new();
            let src: &str = if text.bytes().any(|b| b < 0x20 || b == 0x7f) {
                filtered.extend(text.chars().filter(|c| is_visible_text_char(*c)));
                &filtered
            } else {
                text
            };
            self.shape_subrun(
                src,
                0,
                false,
                primary_id,
                syn_i,
                syn_b,
                px_size,
                shaper_buf,
                &mut glyphs,
                &mut total_advance_px,
                &mut has_color_glyphs,
            );
            return ShapedLine {
                glyphs,
                total_advance_px,
                baseline_offset_px,
                has_color_glyphs,
                rtl: false,
            };
        }

        // Full Unicode BiDi visual run decomposition for Persian/Arabic & mixed text
        let bidi = BidiInfo::new(text, None);
        if bidi.paragraphs.is_empty() {
            return ShapedLine {
                glyphs,
                total_advance_px,
                baseline_offset_px,
                has_color_glyphs,
                rtl: false,
            };
        }
        for para in &bidi.paragraphs {
            let line = para.range.clone();
            let (levels, runs) = bidi.visual_runs(para, line);
            for run in runs {
                let is_rtl = levels[run.start].is_rtl();
                let run_start = run.start;
                let slice = &text[run];
                // Split the BiDi run into contiguous font-face sub-runs
                let mut subruns: Vec<(u16, bool, bool, usize, usize)> = Vec::new();
                let mut iter = slice.char_indices().peekable();
                while let Some((byte_idx, ch)) = iter.next() {
                    if !is_visible_text_char(ch) {
                        continue;
                    }
                    let next_ch = iter.peek().map(|&(_, c)| c);
                    let end = byte_idx + ch.len_utf8();
                    let (fid, si, sb) = if is_emoji_continuation(ch)
                        && let Some(last) = subruns.last()
                    {
                        (last.0, last.1, last.2)
                    } else if ch.is_whitespace() && !subruns.is_empty() {
                        let last = subruns.last().unwrap();
                        if !self.face(last.0).has_color_bitmaps() && self.face(last.0).has_char(ch) {
                            (last.0, last.1, last.2)
                        } else {
                            self.resolve_face_for_char(
                                ch,
                                next_ch,
                                primary_id,
                                syn_i,
                                syn_b,
                                italic,
                                weight_bucket,
                            )
                        }
                    } else {
                        self.resolve_face_for_char(
                            ch,
                            next_ch,
                            primary_id,
                            syn_i,
                            syn_b,
                            italic,
                            weight_bucket,
                        )
                    };
                    if let Some(last) = subruns.last_mut()
                        && last.0 == fid
                        && last.1 == si
                        && last.2 == sb
                        && last.4 == byte_idx
                    {
                        last.4 = end;
                    } else {
                        subruns.push((fid, si, sb, byte_idx, end));
                    }
                }
                if is_rtl {
                    for &(fid, si, sb, s, e) in subruns.iter().rev() {
                        self.shape_subrun(
                            &slice[s..e],
                            run_start + s,
                            true,
                            fid,
                            si,
                            sb,
                            px_size,
                            shaper_buf,
                            &mut glyphs,
                            &mut total_advance_px,
                            &mut has_color_glyphs,
                        );
                    }
                } else {
                    for &(fid, si, sb, s, e) in &subruns {
                        self.shape_subrun(
                            &slice[s..e],
                            run_start + s,
                            false,
                            fid,
                            si,
                            sb,
                            px_size,
                            shaper_buf,
                            &mut glyphs,
                            &mut total_advance_px,
                            &mut has_color_glyphs,
                        );
                    }
                }
            }
        }

        ShapedLine {
            glyphs,
            total_advance_px,
            baseline_offset_px,
            has_color_glyphs,
            rtl: bidi.paragraphs[0].level.is_rtl(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shape_subrun(
        &self,
        slice: &str,
        offset: usize,
        is_rtl: bool,
        font_id: u16,
        synthetic_italic: bool,
        synthetic_bold: bool,
        px_size: u16,
        shaper_buf: &mut Buffer,
        out: &mut Vec<ShapedGlyph>,
        total_advance_px: &mut f32,
        has_color_glyphs: &mut bool,
    ) {
        if slice.is_empty() {
            return;
        }
        let face = self.face(font_id);
        let is_color = face.has_color_bitmaps;
        shaper_buf.clear();
        shaper_buf.push_str(slice);
        shaper_buf.set_direction(if is_rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        shaper_buf.guess_segment_properties();
        let shaper_font = ShaperFont::new(&face.hb_font);
        if shape(&shaper_font, shaper_buf, ShapeOptions::new()).is_err() {
            return;
        }
        let unit_scale = px_size as f32 / face.upem;
        let infos = shaper_buf.glyph_infos();
        let positions = shaper_buf.glyph_positions();
        for (info, pos) in infos.iter().zip(positions.iter()) {
            let x_advance = pos.x_advance as f32 * unit_scale;
            let x_offset = pos.x_offset as f32 * unit_scale;
            let y_offset = pos.y_offset as f32 * unit_scale;
            *total_advance_px += x_advance;
            if is_color {
                *has_color_glyphs = true;
            }
            out.push(ShapedGlyph {
                font_id,
                glyph_id: info.glyph_id,
                cluster: offset as u32 + info.cluster,
                x_advance,
                x_offset,
                y_offset,
                synthetic_italic,
                synthetic_bold,
                is_color,
                rtl: is_rtl,
            });
        }
    }
}

pub(super) fn family_index(family: FontFamily) -> u8 {
    match family {
        FontFamily::System | FontFamily::Sans => 0,
        FontFamily::Serif => 1,
        FontFamily::Monospace => 2,
        FontFamily::Display => 3,
    }
}

pub(super) fn weight_bucket(weight: u16) -> u8 {
    if weight >= 800 {
        4
    } else if weight >= 600 {
        3
    } else if weight >= 480 {
        2
    } else if weight <= 350 {
        0
    } else {
        1
    }
}

pub(super) fn text_glyph_params(style: TextStyle, scale: f32) -> (u8, u8, bool, u16, f32) {
    let target_px = (style.size * scale).max(1.0);
    let px_size = target_px.round().clamp(8.0, 256.0) as u16;
    let factor = target_px / px_size as f32;
    (
        family_index(style.family),
        weight_bucket(style.weight),
        style.italic,
        px_size,
        factor,
    )
}

#[inline]
pub(super) fn quantize_subpixel_x(px_x: f32, px_size: u16) -> (f32, u8) {
    if px_size <= 48 {
        if px_x >= 0.0 && px_x < 16_777_216.0 {
            let q = (px_x * 4.0 + 0.5) as i32;
            ((q >> 2) as f32, (q & 3) as u8)
        } else {
            let q = (px_x * 4.0).round() as i32;
            (q.div_euclid(4) as f32, q.rem_euclid(4) as u8)
        }
    } else if px_x >= 0.0 && px_x < 16_777_216.0 {
        (((px_x + 0.5) as i32) as f32, 0)
    } else {
        (px_x.round(), 0)
    }
}

pub(super) fn is_visible_text_char(c: char) -> bool {
    !c.is_control() && !matches!(c, '\u{00ad}' | '\u{200b}' | '\u{2060}' | '\u{feff}')
}

fn is_emoji_continuation(c: char) -> bool {
    matches!(
        c,
        '\u{200c}'
            | '\u{200d}'
            | '\u{fe0f}'
            | '\u{20e3}'
            | '\u{1f3fb}'..='\u{1f3ff}'
            | '\u{e0020}'..='\u{e007f}'
    )
}

fn is_emoji_preferred(c: char, next_ch: Option<char>) -> bool {
    if next_ch == Some('\u{fe0f}') && !c.is_ascii_alphanumeric() && !matches!(c, '#' | '*') {
        return true;
    }
    if next_ch == Some('\u{fe0f}') && (c.is_ascii_digit() || matches!(c, '#' | '*')) {
        // Keycap sequence base (e.g. 1️⃣, #️⃣, *️⃣)
        return true;
    }
    let cp = c as u32;
    matches!(
        cp,
        0x1F000..=0x1FAFF
            | 0x231A..=0x231B
            | 0x23E9..=0x23F3
            | 0x23F8..=0x23FA
            | 0x25FD..=0x25FE
            | 0x2600..=0x26FF
            | 0x2700..=0x27BF
            | 0x2934..=0x2935
            | 0x2B05..=0x2B07
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
            | 0x3030
            | 0x303D
            | 0x3297
            | 0x3299
    )
}

fn decode_png_rgba(png_bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let w = info.width as usize;
    let h = info.height as usize;
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(w * h * 4);
            for px in raw.chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(w * h * 4);
            for px in raw.chunks_exact(2) {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(w * h * 4);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => return None,
    };
    if rgba.len() < w.checked_mul(h)?.checked_mul(4)? {
        return None;
    }
    Some((w, h, rgba))
}

/// Premultiplied-alpha box/bilinear resampling so high-resolution emoji strikes (e.g. 160x160
/// `sbix` or 136x128 `CBDT`) downscale smoothly without dark edge halos.
fn resample_rgba(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> Vec<u8> {
    let mut out = vec![0u8; dst_w * dst_h * 4];
    let scale_x = src_w as f32 / dst_w as f32;
    let scale_y = src_h as f32 / dst_h as f32;
    if scale_x >= 1.0 && scale_y >= 1.0 {
        for dy in 0..dst_h {
            let sy0 = dy as f32 * scale_y;
            let sy1 = ((dy + 1) as f32 * scale_y).min(src_h as f32);
            let iy0 = sy0.floor() as usize;
            let iy1 = (sy1.ceil() as usize).min(src_h);
            for dx in 0..dst_w {
                let sx0 = dx as f32 * scale_x;
                let sx1 = ((dx + 1) as f32 * scale_x).min(src_w as f32);
                let ix0 = sx0.floor() as usize;
                let ix1 = (sx1.ceil() as usize).min(src_w);
                let mut pr = 0.0f32;
                let mut pg = 0.0f32;
                let mut pb = 0.0f32;
                let mut pa = 0.0f32;
                let mut wsum = 0.0f32;
                for sy in iy0..iy1 {
                    let wy = ((sy + 1) as f32).min(sy1) - (sy as f32).max(sy0);
                    let row = sy * src_w;
                    for sx in ix0..ix1 {
                        let wx = ((sx + 1) as f32).min(sx1) - (sx as f32).max(sx0);
                        let w = wx * wy;
                        let off = (row + sx) * 4;
                        let a = src[off + 3] as f32 * (1.0 / 255.0);
                        pr += src[off] as f32 * a * w;
                        pg += src[off + 1] as f32 * a * w;
                        pb += src[off + 2] as f32 * a * w;
                        pa += a * w;
                        wsum += w;
                    }
                }
                let dst_off = (dy * dst_w + dx) * 4;
                if wsum > 0.0 && pa > 1e-6 {
                    let inv_a = 1.0 / pa;
                    out[dst_off] = (pr * inv_a).round().clamp(0.0, 255.0) as u8;
                    out[dst_off + 1] = (pg * inv_a).round().clamp(0.0, 255.0) as u8;
                    out[dst_off + 2] = (pb * inv_a).round().clamp(0.0, 255.0) as u8;
                    out[dst_off + 3] = ((pa / wsum) * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    } else {
        for dy in 0..dst_h {
            let fy = ((dy as f32 + 0.5) * scale_y - 0.5).clamp(0.0, (src_h - 1) as f32);
            let y0 = fy.floor() as usize;
            let y1 = (y0 + 1).min(src_h - 1);
            let ty = fy - y0 as f32;
            for dx in 0..dst_w {
                let fx = ((dx as f32 + 0.5) * scale_x - 0.5).clamp(0.0, (src_w - 1) as f32);
                let x0 = fx.floor() as usize;
                let x1 = (x0 + 1).min(src_w - 1);
                let tx = fx - x0 as f32;
                let weights = [
                    ((y0, x0), (1.0 - tx) * (1.0 - ty)),
                    ((y0, x1), tx * (1.0 - ty)),
                    ((y1, x0), (1.0 - tx) * ty),
                    ((y1, x1), tx * ty),
                ];
                let mut pr = 0.0f32;
                let mut pg = 0.0f32;
                let mut pb = 0.0f32;
                let mut pa = 0.0f32;
                for &((sy, sx), w) in &weights {
                    let off = (sy * src_w + sx) * 4;
                    let a = src[off + 3] as f32 * (1.0 / 255.0);
                    pr += src[off] as f32 * a * w;
                    pg += src[off + 1] as f32 * a * w;
                    pb += src[off + 2] as f32 * a * w;
                    pa += a * w;
                }
                let dst_off = (dy * dst_w + dx) * 4;
                if pa > 1e-6 {
                    let inv_a = 1.0 / pa;
                    out[dst_off] = (pr * inv_a).round().clamp(0.0, 255.0) as u8;
                    out[dst_off + 1] = (pg * inv_a).round().clamp(0.0, 255.0) as u8;
                    out[dst_off + 2] = (pb * inv_a).round().clamp(0.0, 255.0) as u8;
                    out[dst_off + 3] = (pa * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    out
}

fn dilate_bold_bitmap(
    old_w: usize,
    h: usize,
    bitmap: Vec<u8>,
    px_size: u16,
) -> (usize, usize, Vec<u8>) {
    if old_w == 0 || h == 0 {
        return (old_w, h, bitmap);
    }
    let extra = ((px_size as f32) / 24.0).round().clamp(1.0, 3.0) as usize;
    let new_w = old_w + extra;
    let mut out = vec![0u8; new_w * h];
    for row in 0..h {
        let src = &bitmap[row * old_w..(row + 1) * old_w];
        let dst = &mut out[row * new_w..(row + 1) * new_w];
        for (col, slot) in dst.iter_mut().enumerate() {
            let mut best = 0u8;
            for dx in 0..=extra {
                if col >= dx && col - dx < old_w {
                    best = best.max(src[col - dx]);
                }
            }
            *slot = best;
        }
    }
    (new_w, h, out)
}

impl Renderer {
    /// The font of `FontFamily::Display`. Set it before the first frame.
    pub fn set_display_font(&mut self, font: &'static [u8]) -> Result<()> {
        self.fonts.set_display(font)
    }

    pub fn text_metrics(&self) -> crate::TextMetrics {
        let mut metrics = crate::TextMetrics::default();
        let reg_id = self.fonts.sans.regular.unwrap_or(0);
        let med_id = self.fonts.sans.medium.unwrap_or(reg_id);
        let reg = self.fonts.face(reg_id);
        let med = self.fonts.face(med_id);

        let fill_ascii = |face: &FontFace, dst: &mut [f32; 95]| {
            let Ok(font_ref) = FontRef::from_index(face.data.as_ref().as_ref(), 0) else {
                dst.fill(0.5);
                return;
            };
            let gm = font_ref.glyph_metrics(Size::unscaled(), LocationRef::default());
            let cmap = face.hb_font.charmap();
            let inv_upem = 1.0 / face.upem;
            for (idx, slot) in dst.iter_mut().enumerate() {
                let ch = (32 + idx as u8) as char;
                *slot = cmap
                    .map_unicode(ch)
                    .and_then(|gid| gm.advance_width(skrifa::GlyphId::new(gid.to_u32())))
                    .map_or(0.5, |adv| adv * inv_upem);
            }
        };

        let measure_one = |face: &FontFace, ch: char| -> f32 {
            let Ok(font_ref) = FontRef::from_index(face.data.as_ref().as_ref(), 0) else {
                return 0.5;
            };
            let Some(gid) = face.hb_font.charmap().map_unicode(ch) else {
                return 0.5;
            };
            let gm = font_ref.glyph_metrics(Size::unscaled(), LocationRef::default());
            gm.advance_width(skrifa::GlyphId::new(gid.to_u32()))
                .unwrap_or(face.upem * 0.5)
                / face.upem
        };

        fill_ascii(reg, &mut metrics.normal);
        if med_id == reg_id {
            metrics.medium = metrics.normal;
        } else {
            fill_ascii(med, &mut metrics.medium);
        }
        if let Some(bold) = self.fonts.sans.bold.filter(|bold| *bold != med_id) {
            fill_ascii(self.fonts.face(bold), metrics.bold.insert([0.5; 95]));
        }
        metrics.set_family_advance(0, '•' as u32, measure_one(reg, '•'), measure_one(med, '•'));
        let bold = self.fonts.face(self.fonts.sans.bold.unwrap_or(med_id));
        metrics.signs = Some([reg, med, bold].map(|face| {
            crate::text::SIGNS.map(|sign| {
                let is_there = face.hb_font.charmap().map_unicode(sign).is_some();
                if is_there { measure_one(face, sign) } else { 0.6 }
            })
        }));
        for (family, advances) in [(1, &mut metrics.serif), (2, &mut metrics.monospace)] {
            let (id_reg, _, _) = self.fonts.select(family, weight_bucket(400), false);
            let (id_med, _, _) = self.fonts.select(family, weight_bucket(500), false);
            if id_reg == reg_id {
                advances[0] = metrics.normal;
            } else {
                fill_ascii(self.fonts.face(id_reg), &mut advances[0]);
            }
            if id_med == id_reg {
                advances[1] = advances[0];
            } else if id_med == med_id {
                advances[1] = metrics.medium;
            } else {
                fill_ascii(self.fonts.face(id_med), &mut advances[1]);
            }
        }
        if let Some(display) = self.fonts.display.regular {
            fill_ascii(self.fonts.face(display), metrics.display.insert([0.5; 95]));
        }
        for family in 1..=2 {
            let (regular, _, _) = self.fonts.select(family, weight_bucket(400), false);
            let (medium, _, _) = self.fonts.select(family, weight_bucket(500), false);
            metrics.set_family_advance(
                family as u32,
                '•' as u32,
                measure_one(self.fonts.face(regular), '•'),
                measure_one(self.fonts.face(medium), '•'),
            );
        }
        metrics.normal_baseline_offset = (reg.ascent_norm + reg.descent_norm) * 0.5;
        metrics.medium_baseline_offset = (med.ascent_norm + med.descent_norm) * 0.5;
        metrics
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harfrust_shapes_latin_and_bidi_and_skrifa_rasterizes_4_subpixel_phases() {
        let Some(font_path) = find_default_primary_font() else {
            return;
        };
        let fonts = FontSet::load(&font_path).expect("load system font");
        let mut buf = Buffer::new();
        let shaped = fonts.shape_line("AVATAR 12:30", 0, 1, false, 36, &mut buf);
        assert!(shaped.glyphs.len() >= 10);
        assert!(shaped.total_advance_px > 40.0);

        let mut scratch = Scratch::new();
        let mut pen_cmds = Vec::new();
        let first = &shaped.glyphs[0];
        for bin in 0..4u8 {
            let r = fonts
                .face(first.font_id)
                .rasterize_glyph(first.glyph_id, 36, bin, false, &mut scratch, &mut pen_cmds)
                .expect("rasterize hinted glyph");
            assert!(r.width > 0 && r.height > 0);
            assert!(r.bitmap.iter().any(|&a| a > 200));
        }

        // Verify BiDi + HarfRust handles mixed Latin + Persian/Arabic cleanly without panic
        let bidi = fonts.shape_line("12:30 سلام دنیا", 0, 1, false, 36, &mut buf);
        assert!(!bidi.glyphs.is_empty());
        assert!(bidi.total_advance_px > 20.0);
    }

    #[test]
    fn subpixel_phases_preserve_ink_mass_and_advance_centroid() {
        let Some(font_path) = find_default_primary_font() else {
            return;
        };
        let fonts = FontSet::load(&font_path).expect("load system font");
        let mut buf = Buffer::new();
        let shaped = fonts.shape_line("l", 0, 1, false, 16, &mut buf);
        let sg = &shaped.glyphs[0];
        let mut scratch = Scratch::new();
        let mut pen_cmds = Vec::new();
        let mut masses = Vec::new();
        let mut centroids = Vec::new();
        for bin in 0..4u8 {
            let r = fonts
                .face(sg.font_id)
                .rasterize_glyph(sg.glyph_id, 16, bin, false, &mut scratch, &mut pen_cmds)
                .expect("rasterize 'l'");
            let mut mass = 0.0f64;
            let mut weighted_x = 0.0f64;
            for y in 0..r.height {
                for x in 0..r.width {
                    let a = r.bitmap[y * r.width + x] as f64;
                    mass += a;
                    weighted_x += a * (r.left as f64 + x as f64 + 0.5);
                }
            }
            assert!(mass > 0.0);
            masses.push(mass);
            centroids.push(weighted_x / mass);
        }
        // Every subpixel bin must preserve the glyph's full ink mass (no clipped stems).
        let base_mass = masses[0];
        for (bin, &mass) in masses.iter().enumerate() {
            assert!(
                (mass - base_mass).abs() / base_mass < 0.08,
                "bin {bin} ink mass {mass} diverged from bin 0 ({base_mass}): {masses:?}"
            );
        }
        // Subpixel phase must advance the rasterized centroid monotonically by ~0.75 px across
        // bins 0..3 (individual steps on a ~1px stem vary slightly from discrete pixel centers).
        for bin in 1..4 {
            let step = centroids[bin] - centroids[bin - 1];
            assert!(
                step > 0.10 && step < 0.42,
                "bin {bin} centroid step {step:.3} out of range: {centroids:?}"
            );
        }
        let total_shift = centroids[3] - centroids[0];
        assert!(
            (total_shift - 0.75).abs() < 0.12,
            "total centroid shift {total_shift:.3} not ~0.75: {centroids:?}"
        );
    }

    #[test]
    fn quantize_subpixel_x_rounds_to_nearest_quarter_pixel() {
        assert_eq!(quantize_subpixel_x(10.0, 16), (10.0, 0));
        assert_eq!(quantize_subpixel_x(10.12, 16), (10.0, 0));
        assert_eq!(quantize_subpixel_x(10.13, 16), (10.0, 1));
        assert_eq!(quantize_subpixel_x(10.50, 16), (10.0, 2));
        assert_eq!(quantize_subpixel_x(10.74, 16), (10.0, 3));
        assert_eq!(quantize_subpixel_x(10.88, 16), (11.0, 0));
        assert_eq!(quantize_subpixel_x(-0.25, 16), (-1.0, 3));
        assert_eq!(quantize_subpixel_x(-0.12, 16), (0.0, 0));
        assert_eq!(quantize_subpixel_x(10.3, 64), (10.0, 0));
        assert_eq!(quantize_subpixel_x(10.6, 64), (11.0, 0));
    }

    #[test]
    fn truetype_face_uses_cached_light_autohinter() {
        let Some(font_path) = find_default_primary_font() else {
            return;
        };
        let fonts = FontSet::load(&font_path).expect("load system font");
        let face = fonts.face(0);
        let font_ref = FontRef::from_index(face.data.as_ref().as_ref(), 0).expect("valid font");
        let outlines = font_ref.outline_glyphs();
        if outlines.format() == Some(OutlineGlyphFormat::Glyf) && !outlines.require_interpreter() {
            assert!(face.use_autohint);
        }
        let mut buf = Buffer::new();
        let shaped = fonts.shape_line("Hover", 0, 1, false, 16, &mut buf);
        let mut scratch = Scratch::new();
        let mut pen_cmds = Vec::new();
        for sg in &shaped.glyphs {
            let r = fonts
                .face(sg.font_id)
                .rasterize_glyph(sg.glyph_id, 16, 0, false, &mut scratch, &mut pen_cmds)
                .expect("rasterize");
            assert!(r.width > 0 && r.height > 0);
        }
        assert!(face.hinters.borrow().contains_key(&16));
    }

    #[test]
    fn emoji_preference_and_premultiplied_resample_preserve_edges() {
        assert!(is_emoji_preferred('😀', None));
        assert!(is_emoji_preferred('🚀', None));
        assert!(is_emoji_preferred('❤', Some('\u{fe0f}')));
        assert!(is_emoji_preferred('1', Some('\u{fe0f}')));
        assert!(!is_emoji_preferred('1', None));
        assert!(!is_emoji_preferred('A', None));
        assert!(!is_emoji_preferred('س', None));

        // 2x2 image: left column opaque bright red, right column transparent black.
        // Premultiplied downscale to 1x1 must keep RGB pure red (255,0,0) with ~50% alpha,
        // NOT darkened to (128,0,0).
        let src = [
            255, 0, 0, 255, 0, 0, 0, 0, //
            255, 0, 0, 255, 0, 0, 0, 0, //
        ];
        let dst = resample_rgba(&src, 2, 2, 1, 1);
        assert_eq!(dst[0], 255);
        assert_eq!(dst[1], 0);
        assert_eq!(dst[2], 0);
        assert!((dst[3] as i32 - 128).abs() <= 1);
    }
}
