use crate::DrawCommand;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontFamily {
    #[default]
    System,
    Sans,
    Serif,
    Monospace,
    /// For large figures and titles, where the app brings a font of its own for them.
    Display,
}

/// Fonts inside the program, as TTF or OTF files, for an app that looks the same everywhere.
/// What they lack, such as other scripts and emoji, still comes from the system.
#[derive(Clone, Copy, Debug)]
pub struct AppFonts {
    pub regular: &'static [u8],
    /// For weights around 500.
    pub medium: Option<&'static [u8]>,
    /// For weights from 600.
    pub bold: Option<&'static [u8]>,
}

/// User preference for text that uses the system font.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SystemFont {
    #[default]
    Default,
    Serif,
    Monospace,
    CompactSans,
}

impl SystemFont {
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Serif,
            2 => Self::Monospace,
            3 => Self::CompactSans,
            _ => Self::Default,
        }
    }

    /// Read the Spectre session preference used by native libbhoo hosts.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_session() -> Self {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
            });
        config
            .and_then(|path| std::fs::read_to_string(path.join("wisp/settings.conf")).ok())
            .and_then(|settings| {
                settings.lines().rev().find_map(|line| {
                    let (key, value) = line.split_once('=')?;
                    if key.trim() != "font_style" {
                        return None;
                    }
                    value.trim().parse::<usize>().ok()
                })
            })
            .map_or(Self::Default, |index| Self::from_index(index.min(3)))
    }

    /// Apply the preference to text commands built outside a libbhoo frame.
    pub fn resolve_commands(self, commands: &mut [DrawCommand]) {
        for command in commands {
            if let DrawCommand::Text { style, .. } = command
                && style.family == FontFamily::System
            {
                *style = self.apply(*style);
            }
        }
    }

    /// Apply this choice explicitly, for example when painting a font sample.
    pub fn apply(self, mut style: TextStyle) -> TextStyle {
        style.family = match self {
            Self::Default | Self::CompactSans => FontFamily::Sans,
            Self::Serif => FontFamily::Serif,
            Self::Monospace => FontFamily::Monospace,
        };
        if self == Self::CompactSans {
            style.letter_spacing -= 0.38;
        }
        style
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: u16,
    /// 0 = start, 1 = center, 2 = end.
    pub align: u8,
    pub padding: f32,
    pub letter_spacing: f32,
    pub italic: bool,
    pub family: FontFamily,
}
impl Default for TextStyle {
    fn default() -> Self {
        Self {
            size: 16.0,
            weight: 400,
            align: 0,
            padding: 0.0,
            letter_spacing: 0.0,
            italic: false,
            family: FontFamily::System,
        }
    }
}
impl TextStyle {
    pub const LABEL: Self = Self {
        size: 14.0,
        weight: 500,
        align: 1,
        padding: 16.0,
        letter_spacing: 0.096,
        italic: false,
        family: FontFamily::System,
    };
}

/// Signs outside ASCII that buttons, titles and sentences have all the time.
pub(crate) const SIGNS: [char; 8] = ['…', '“', '”', '‘', '’', '–', '—', '·'];

/// Backend-supplied normalized ASCII advances. Fixed storage; no per-frame font queries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextMetrics {
    pub normal: [f32; 95],
    pub medium: [f32; 95],
    /// From weight 600, where the system font has a bold face. Otherwise it's `medium`.
    pub bold: Option<[f32; 95]>,
    pub serif: [[f32; 95]; 2],
    pub monospace: [[f32; 95]; 2],
    /// Without a font for it, it's as the system font.
    pub display: Option<[f32; 95]>,
    /// Normalized password-mask bullet advance, by font family and weight.
    pub bullet: [[f32; 2]; 3],
    /// Advances of `… “ ” ‘ ’ – — ·` in the system font: normal, medium and bold. Without them
    /// they are estimated, and a label that ends in one can be cut off.
    pub signs: Option<[[f32; 8]; 3]>,
    pub system_font: SystemFont,
    /// Baseline displacement from the center of a text line, in em units.
    pub normal_baseline_offset: f32,
    pub medium_baseline_offset: f32,
}
impl Default for TextMetrics {
    fn default() -> Self {
        Self {
            normal: [0.55; 95],
            medium: [0.55; 95],
            bold: None,
            serif: [[0.55; 95]; 2],
            monospace: [[0.60; 95]; 2],
            display: None,
            bullet: [[0.35; 2], [0.35; 2], [0.60; 2]],
            signs: None,
            system_font: SystemFont::Default,
            normal_baseline_offset: 0.3,
            medium_baseline_offset: 0.3,
        }
    }
}
impl TextMetrics {
    /// Set browser-calibrated ASCII advances for a family and two weight groups.
    pub fn set_family_advance(&mut self, family: u32, code: u32, normal: f32, medium: f32) {
        if code == '•' as u32
            && family < 3
            && (0.0..=2.0).contains(&normal)
            && (0.0..=2.0).contains(&medium)
        {
            self.bullet[family as usize] = [normal, medium];
            return;
        }
        if !(32..127).contains(&code)
            || !(0.0..=2.0).contains(&normal)
            || !(0.0..=2.0).contains(&medium)
        {
            return;
        }
        let index = code as usize - 32;
        match family {
            0 => {
                self.normal[index] = normal;
                self.medium[index] = medium;
            }
            1 => {
                self.serif[0][index] = normal;
                self.serif[1][index] = medium;
            }
            2 => {
                self.monospace[0][index] = normal;
                self.monospace[1][index] = medium;
            }
            _ => {}
        }
    }

    #[inline]
    pub(crate) fn resolve(&self, style: TextStyle) -> TextStyle {
        if style.family == FontFamily::System {
            self.system_font.apply(style)
        } else {
            style
        }
    }

    fn advances(&self, style: TextStyle) -> &[f32; 95] {
        let medium = style.weight >= 500;
        match style.family {
            FontFamily::Serif => &self.serif[usize::from(medium)],
            FontFamily::Monospace => &self.monospace[usize::from(medium)],
            FontFamily::Display if self.display.is_some() => {
                self.display.as_ref().unwrap_or(&self.normal)
            }
            _ if style.weight >= 600 => self.bold.as_ref().unwrap_or(&self.medium),
            _ if medium => &self.medium,
            _ => &self.normal,
        }
    }

    pub(crate) fn ascii_advances(&self, style: TextStyle) -> (&[f32; 95], f32) {
        let style = self.resolve(style);
        (self.advances(style), style.size)
    }

    pub fn lines(
        &self,
        text: &str,
        max_width: f32,
        style: TextStyle,
        mut line: impl FnMut(&str),
    ) -> usize {
        let style = self.resolve(style);
        let medium = style.weight >= 500;
        let advances = self.advances(style);
        if text.is_ascii() {
            let bytes = text.as_bytes();
            let len = bytes.len();
            let size = style.size;
            let ls = style.letter_spacing;
            let space_w = advances[0] * size;
            let mut i = 0;
            let mut start = 0;
            let mut end = 0;
            let mut width = 0.0_f32;
            let mut count = 0;
            while i < len {
                let gap_start = i;
                let mut has_newline = false;
                while i < len && bytes[i].is_ascii_whitespace() {
                    if bytes[i] == b'\n' {
                        has_newline = true;
                    }
                    i += 1;
                }
                if i >= len {
                    break;
                }
                let word_start = i;
                let mut word_sum = 0.0_f32;
                let mut word_chars = 0_i32;
                while i < len && !bytes[i].is_ascii_whitespace() {
                    let idx = bytes[i].wrapping_sub(32);
                    if idx < 95 {
                        word_sum += advances[idx as usize];
                        word_chars += 1;
                    }
                    i += 1;
                }
                let w = word_sum * size + (word_chars - 1).max(0) as f32 * ls;
                let gap = if end > start {
                    if word_start - gap_start == 1 && bytes[gap_start] == b' ' {
                        space_w
                    } else {
                        let mut gap_sum = 0.0_f32;
                        let mut gap_chars = 0_i32;
                        for &b in &bytes[gap_start..word_start] {
                            let idx = b.wrapping_sub(32);
                            if idx < 95 {
                                gap_sum += advances[idx as usize];
                                gap_chars += 1;
                            }
                        }
                        gap_sum * size + (gap_chars - 1).max(0) as f32 * ls
                    }
                } else {
                    0.0
                };
                if end > start && (width + gap + w > max_width || has_newline) {
                    line(&text[start..end]);
                    count += 1;
                    start = word_start;
                    width = w;
                } else {
                    if end == start {
                        start = word_start;
                    }
                    width += gap + w;
                }
                end = i;
            }
            if end > start {
                line(&text[start..end]);
                count += 1;
            } else if count == 0 {
                line("");
                count = 1;
            }
            return count;
        }
        let mut start = 0;
        let mut end = 0;
        let mut width = 0.0;
        let mut count = 0;
        for word in text.split_whitespace() {
            let offset = word.as_ptr() as usize - text.as_ptr() as usize;
            let w = self.width_resolved(word, style, medium, advances);
            let gap = if end > start {
                self.width_resolved(&text[end..offset], style, medium, advances)
            } else {
                0.0
            };
            if end > start && (width + gap + w > max_width || text[end..offset].contains('\n')) {
                line(&text[start..end]);
                count += 1;
                start = offset;
                width = w;
            } else {
                if end == start {
                    start = offset;
                }
                width += gap + w;
            }
            end = offset + word.len();
        }
        if end > start {
            line(&text[start..end]);
            count += 1;
        } else if count == 0 {
            line("");
            count = 1;
        }
        count
    }

    pub fn width(&self, text: &str, style: TextStyle) -> f32 {
        let style = self.resolve(style);
        let medium = style.weight >= 500;
        let advances = self.advances(style);
        self.width_resolved(text, style, medium, advances)
    }

    #[inline]
    fn width_resolved(
        &self,
        text: &str,
        style: TextStyle,
        medium: bool,
        advances: &[f32; 95],
    ) -> f32 {
        // Single-pass ASCII fast path (no UTF-8 decoding or per-char size multiply).
        let bytes = text.as_bytes();
        let mut sum = 0.0_f32;
        let mut count = 0_i32;
        let mut all_ascii = true;
        for &b in bytes {
            let idx = b.wrapping_sub(32);
            if idx < 95 {
                sum += advances[idx as usize];
                count += 1;
            } else if b >= 128 {
                all_ascii = false;
                break;
            }
        }
        if all_ascii {
            return sum * style.size + (count - 1).max(0) as f32 * style.letter_spacing;
        }

        // Non-ASCII fallback: one advance per grapheme so combining marks and
        // joined emoji are not counted twice.
        let mut g_count = 0_i32;
        let mut width = 0.0_f32;
        let visible = |c: char| {
            !c.is_control()
                && !matches!(
                    c,
                    '\u{00ad}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{feff}'
                )
        };
        let signs = match (style.family, style.weight) {
            (FontFamily::Serif | FontFamily::Monospace, _) => None,
            (_, 600..) => self.signs.as_ref().map(|signs| &signs[2]),
            _ => self.signs.as_ref().map(|signs| &signs[usize::from(medium)]),
        };
        let sign = |ch: char| Some(signs?[SIGNS.iter().position(|sign| *sign == ch)?]);
        let mut add = |ch: char, wide: bool| {
            let code = ch as usize;
            width += if wide {
                style.size
            } else if ch == '•' {
                let family = match style.family {
                    FontFamily::Serif => 1,
                    FontFamily::Monospace => 2,
                    _ => 0,
                };
                self.bullet[family][usize::from(medium)] * style.size
            } else if (32..127).contains(&code) {
                advances[code - 32] * style.size
            } else {
                style.size * sign(ch).unwrap_or(0.6)
            };
            g_count += 1;
        };
        for grapheme in text.graphemes(true) {
            let columns = UnicodeWidthStr::width(grapheme);
            if columns > 0
                && let Some(ch) = grapheme.chars().find(|c| visible(*c))
            {
                add(ch, columns >= 2);
            }
        }
        width + (g_count - 1).max(0) as f32 * style.letter_spacing
    }
}

/// Color table format detected inside an OpenType/TrueType emoji font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmojiFontFormat {
    /// Apple-style embedded PNG bitmap strikes (`sbix`).
    Sbix,
    /// Google/Noto-style color bitmap strikes (`CBDT`/`CBLC`).
    Cbdt,
    /// Vector color glyphs (`COLR`).
    Colr,
    /// OpenType SVG glyphs (`SVG `).
    Svg,
}

impl EmojiFontFormat {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sbix => "sbix",
            Self::Cbdt => "CBDT",
            Self::Colr => "COLR",
            Self::Svg => "SVG",
        }
    }

    pub const fn is_bitmap(self) -> bool {
        matches!(self, Self::Sbix | Self::Cbdt)
    }
}

/// Metadata inspected from a user-provided or system OpenType emoji font.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiFontInfo {
    pub family: String,
    pub format: EmojiFontFormat,
    pub face_index: u32,
}

fn read_be_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice: [u8; 2] = bytes.get(offset..offset + 2)?.try_into().ok()?;
    Some(u16::from_be_bytes(slice))
}

fn read_be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(slice))
}

fn parse_sfnt_name_table(table: &[u8]) -> Option<String> {
    let count = read_be_u16(table, 2)? as usize;
    let string_offset = read_be_u16(table, 4)? as usize;
    let mut best: Option<(u8, String)> = None;
    for i in 0..count {
        let rec = 6 + i * 12;
        let platform_id = read_be_u16(table, rec)?;
        let encoding_id = read_be_u16(table, rec + 2)?;
        let language_id = read_be_u16(table, rec + 4)?;
        let name_id = read_be_u16(table, rec + 6)?;
        let length = read_be_u16(table, rec + 8)? as usize;
        let offset = read_be_u16(table, rec + 10)? as usize;
        // Name ID 16 = Typographic Family, 1 = Font Family, 4 = Full Name.
        let id_rank = match name_id {
            16 => 3,
            1 => 2,
            4 => 1,
            _ => continue,
        };
        let start = string_offset.checked_add(offset)?;
        let end = start.checked_add(length)?;
        let raw = table.get(start..end)?;
        let (plat_rank, decoded) = match (platform_id, encoding_id) {
            (3, 1 | 10) | (0, _) => {
                if raw.len() % 2 != 0 {
                    continue;
                }
                let units: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                let s = String::from_utf16_lossy(&units);
                let lang_bonus = u8::from(language_id == 0x0409 || language_id == 0);
                (4 + lang_bonus, s)
            }
            (1, 0) => {
                let s: String = raw.iter().map(|&b| b as char).collect();
                let lang_bonus = u8::from(language_id == 0);
                (2 + lang_bonus, s)
            }
            _ => continue,
        };
        let cleaned = decoded.trim().trim_matches('\0').to_string();
        if cleaned.is_empty() {
            continue;
        }
        let rank = id_rank * 10 + plat_rank;
        if best.as_ref().is_none_or(|(b, _)| rank > *b) {
            best = Some((rank, cleaned));
        }
    }
    best.map(|(_, s)| s)
}

fn is_sfnt_magic(magic: [u8; 4]) -> bool {
    matches!(
        &magic,
        b"\x00\x01\x00\x00" | b"OTTO" | b"true" | b"typ1"
    )
}

fn inspect_sfnt_face_bytes(bytes: &[u8], face_offset: usize, face_index: u32) -> Option<EmojiFontInfo> {
    let magic: [u8; 4] = bytes.get(face_offset..face_offset + 4)?.try_into().ok()?;
    if !is_sfnt_magic(magic) {
        return None;
    }
    let num_tables = read_be_u16(bytes, face_offset + 4)? as usize;
    if num_tables == 0 || num_tables > 512 {
        return None;
    }
    let mut has_sbix = false;
    let mut has_cbdt = false;
    let mut has_cblc = false;
    let mut has_colr = false;
    let mut has_svg = false;
    let mut name_loc: Option<(usize, usize)> = None;

    for i in 0..num_tables {
        let rec = face_offset.checked_add(12 + i * 16)?;
        let tag = bytes.get(rec..rec + 4)?;
        let offset = read_be_u32(bytes, rec + 8)? as usize;
        let length = read_be_u32(bytes, rec + 12)? as usize;
        match tag {
            b"sbix" => has_sbix = true,
            b"CBDT" => has_cbdt = true,
            b"CBLC" => has_cblc = true,
            b"COLR" => has_colr = true,
            b"SVG " => has_svg = true,
            b"name" => name_loc = Some((offset, length)),
            _ => {}
        }
    }

    let format = if has_sbix {
        EmojiFontFormat::Sbix
    } else if has_cbdt && has_cblc {
        EmojiFontFormat::Cbdt
    } else if has_colr {
        EmojiFontFormat::Colr
    } else if has_svg {
        EmojiFontFormat::Svg
    } else {
        return None;
    };

    let family = name_loc
        .and_then(|(off, len)| bytes.get(off..off.checked_add(len)?))
        .and_then(parse_sfnt_name_table)
        .unwrap_or_default();

    Some(EmojiFontInfo {
        family,
        format,
        face_index,
    })
}

/// Inspect in-memory OpenType/TrueType font bytes (`.ttf`, `.otf`, `.ttc`) and return metadata
/// if the font contains color emoji tables (`sbix`, `CBDT`/`CBLC`, `COLR`, or `SVG `).
pub fn inspect_emoji_font_bytes(bytes: &[u8]) -> Option<EmojiFontInfo> {
    let magic: [u8; 4] = bytes.get(0..4)?.try_into().ok()?;
    if &magic == b"ttcf" {
        let num_fonts = read_be_u32(bytes, 8)?.min(64);
        let mut fallback: Option<EmojiFontInfo> = None;
        for idx in 0..num_fonts {
            let off = read_be_u32(bytes, 12 + idx as usize * 4)? as usize;
            if let Some(info) = inspect_sfnt_face_bytes(bytes, off, idx) {
                if info.format.is_bitmap() {
                    return Some(info);
                }
                fallback.get_or_insert(info);
            }
        }
        fallback
    } else {
        inspect_sfnt_face_bytes(bytes, 0, 0)
    }
}

/// Inspect an OpenType/TrueType font file on disk without loading its entire payload into RAM.
/// Returns `Some(EmojiFontInfo)` when the file contains color emoji tables (`sbix`, `CBDT`/`CBLC`,
/// `COLR`, or `SVG `).
#[cfg(not(target_arch = "wasm32"))]
pub fn inspect_emoji_font(path: &std::path::Path) -> Option<EmojiFontInfo> {
    use std::io::{Read, Seek, SeekFrom};

    fn inspect_face_file(
        file: &mut std::fs::File,
        face_offset: u64,
        face_index: u32,
    ) -> Option<EmojiFontInfo> {
        file.seek(SeekFrom::Start(face_offset)).ok()?;
        let mut hdr = [0u8; 12];
        file.read_exact(&mut hdr).ok()?;
        let magic: [u8; 4] = hdr[0..4].try_into().ok()?;
        if !is_sfnt_magic(magic) {
            return None;
        }
        let num_tables = u16::from_be_bytes([hdr[4], hdr[5]]) as usize;
        if num_tables == 0 || num_tables > 512 {
            return None;
        }
        let mut dir = vec![0u8; num_tables * 16];
        file.read_exact(&mut dir).ok()?;
        let mut has_sbix = false;
        let mut has_cbdt = false;
        let mut has_cblc = false;
        let mut has_colr = false;
        let mut has_svg = false;
        let mut name_loc: Option<(u64, usize)> = None;

        for chunk in dir.chunks_exact(16) {
            let tag = &chunk[0..4];
            let offset = u32::from_be_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]) as u64;
            let length = u32::from_be_bytes([chunk[12], chunk[13], chunk[14], chunk[15]]) as usize;
            match tag {
                b"sbix" => has_sbix = true,
                b"CBDT" => has_cbdt = true,
                b"CBLC" => has_cblc = true,
                b"COLR" => has_colr = true,
                b"SVG " => has_svg = true,
                b"name" if length <= 256 * 1024 => name_loc = Some((offset, length)),
                _ => {}
            }
        }
        let format = if has_sbix {
            EmojiFontFormat::Sbix
        } else if has_cbdt && has_cblc {
            EmojiFontFormat::Cbdt
        } else if has_colr {
            EmojiFontFormat::Colr
        } else if has_svg {
            EmojiFontFormat::Svg
        } else {
            return None;
        };
        let family = name_loc
            .and_then(|(off, len)| {
                file.seek(SeekFrom::Start(off)).ok()?;
                let mut buf = vec![0u8; len];
                file.read_exact(&mut buf).ok()?;
                parse_sfnt_name_table(&buf)
            })
            .unwrap_or_default();
        Some(EmojiFontInfo {
            family,
            format,
            face_index,
        })
    }

    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0u8; 12];
    file.read_exact(&mut header).ok()?;
    let mut result = if &header[0..4] == b"ttcf" {
        let num_fonts = u32::from_be_bytes([header[8], header[9], header[10], header[11]]).min(64);
        let mut offsets_buf = vec![0u8; num_fonts as usize * 4];
        file.read_exact(&mut offsets_buf).ok()?;
        let mut fallback: Option<EmojiFontInfo> = None;
        let mut picked = None;
        for (idx, chunk) in offsets_buf.chunks_exact(4).enumerate() {
            let off = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as u64;
            if let Some(info) = inspect_face_file(&mut file, off, idx as u32) {
                if info.format.is_bitmap() {
                    picked = Some(info);
                    break;
                }
                fallback.get_or_insert(info);
            }
        }
        picked.or(fallback)
    } else {
        inspect_face_file(&mut file, 0, 0)
    }?;
    if result.family.is_empty() {
        result.family = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Emoji Font")
            .to_string();
    }
    Some(result)
}

/// Read the optional user-selected color emoji font path from `BHOO_EMOJI_FONT` or
/// `~/.config/wisp/settings.conf` (`emoji_font=...`). Returns `None` for System default.
#[cfg(not(target_arch = "wasm32"))]
pub fn load_session_emoji_font() -> Option<std::path::PathBuf> {
    if let Some(env_path) = std::env::var_os("BHOO_EMOJI_FONT") {
        let path = std::path::PathBuf::from(env_path);
        if !path.as_os_str().is_empty() && path.is_file() {
            return Some(path);
        }
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
        })?;
    let settings = std::fs::read_to_string(config.join("wisp/settings.conf")).ok()?;
    let value = settings.lines().rev().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        if key.trim() == "emoji_font" {
            Some(value.trim())
        } else {
            None
        }
    })?;
    if value.is_empty() || value.eq_ignore_ascii_case("default") {
        return None;
    }
    let path = std::path::PathBuf::from(value);
    path.is_file().then_some(path)
}

#[cfg(test)]
mod emoji_font_tests {
    use super::*;

    fn build_name_table_utf16(family: &str) -> Vec<u8> {
        let mut string_bytes = Vec::new();
        for unit in family.encode_utf16() {
            string_bytes.extend_from_slice(&unit.to_be_bytes());
        }
        let mut table = Vec::new();
        table.extend_from_slice(&0u16.to_be_bytes()); // format
        table.extend_from_slice(&1u16.to_be_bytes()); // count
        table.extend_from_slice(&18u16.to_be_bytes()); // stringOffset = 6 + 12
        // NameRecord: platform 3 (Windows), encoding 1 (Unicode BMP), lang 0x0409, nameID 1
        table.extend_from_slice(&3u16.to_be_bytes());
        table.extend_from_slice(&1u16.to_be_bytes());
        table.extend_from_slice(&0x0409u16.to_be_bytes());
        table.extend_from_slice(&1u16.to_be_bytes());
        table.extend_from_slice(&(string_bytes.len() as u16).to_be_bytes());
        table.extend_from_slice(&0u16.to_be_bytes());
        table.extend_from_slice(&string_bytes);
        table
    }

    fn build_sfnt(tables: &[([u8; 4], &[u8])], base_offset: u32) -> Vec<u8> {
        let header_len = 12 + tables.len() * 16;
        let mut out = Vec::new();
        out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
        out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
        out.extend_from_slice(&[0u8; 6]);
        let mut data_offset = base_offset + header_len as u32;
        for (tag, data) in tables {
            out.extend_from_slice(tag);
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&data_offset.to_be_bytes());
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            data_offset += data.len() as u32;
        }
        for (_, data) in tables {
            out.extend_from_slice(data);
        }
        out
    }

    #[test]
    fn inspects_cbdt_and_sbix_ttc_and_rejects_plain_fonts() {
        let name_noto = build_name_table_utf16("Noto Color Emoji");
        let noto_sfnt = build_sfnt(
            &[
                (*b"CBDT", b"cbdt"),
                (*b"CBLC", b"cblc"),
                (*b"name", &name_noto),
            ],
            0,
        );
        let info = inspect_emoji_font_bytes(&noto_sfnt).expect("CBDT emoji font");
        assert_eq!(info.family, "Noto Color Emoji");
        assert_eq!(info.format, EmojiFontFormat::Cbdt);
        assert_eq!(info.face_index, 0);

        let plain = build_sfnt(&[(*b"glyf", b"glyf"), (*b"name", &name_noto)], 0);
        assert!(inspect_emoji_font_bytes(&plain).is_none());

        // TTC collection where face 0 is plain and face 1 has Apple-style `sbix`.
        let name_apple = build_name_table_utf16("Apple Color Emoji");
        let ttc_header_len = 12 + 2 * 4;
        let face0_off = ttc_header_len as u32;
        let face0 = build_sfnt(&[(*b"glyf", b"glyf")], face0_off);
        let face1_off = face0_off + face0.len() as u32;
        let face1 = build_sfnt(
            &[(*b"sbix", b"sbix"), (*b"name", &name_apple)],
            face1_off,
        );
        let mut ttc = Vec::new();
        ttc.extend_from_slice(b"ttcf");
        ttc.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        ttc.extend_from_slice(&2u32.to_be_bytes());
        ttc.extend_from_slice(&face0_off.to_be_bytes());
        ttc.extend_from_slice(&face1_off.to_be_bytes());
        ttc.extend_from_slice(&face0);
        ttc.extend_from_slice(&face1);

        let ttc_info = inspect_emoji_font_bytes(&ttc).expect("TTC sbix emoji font");
        assert_eq!(ttc_info.family, "Apple Color Emoji");
        assert_eq!(ttc_info.format, EmojiFontFormat::Sbix);
        assert_eq!(ttc_info.face_index, 1);

        let tmp = std::env::temp_dir().join(format!("bhoo-test-emoji-{}.ttc", std::process::id()));
        std::fs::write(&tmp, &ttc).unwrap();
        let disk_info = inspect_emoji_font(&tmp).expect("inspect from disk");
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(disk_info, ttc_info);
    }
}
