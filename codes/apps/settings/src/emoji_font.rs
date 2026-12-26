//! User-installed color emoji font discovery, validation, installation, and Fontconfig sync.
//!
//! Keeps SpectreOS 100% open-source (`GPL-3.0-only`): no proprietary emoji font files are bundled.
//! Users can place any standard OpenType color emoji font (`.ttf`, `.otf`, `.ttc`, including
//! `sbix` and `CBDT`/`CBLC` fonts) in `~/Downloads`, `~/Documents`, or `~/.local/share/fonts`
//! and select it from **Settings → System → Languages & input**.

use bhoo::EmojiFontFormat;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredEmojiFont {
    pub path: PathBuf,
    pub family: String,
    pub file_name: String,
    pub format: EmojiFontFormat,
    pub source: &'static str,
}

impl DiscoveredEmojiFont {
    pub fn subtitle(&self) -> String {
        format!("{} · {} · {}", self.file_name, self.format.label(), self.source)
    }
}

/// Human-readable label for the active emoji font selection stored in `SystemState::emoji_font`.
pub fn active_emoji_label(emoji_font: Option<&str>) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = emoji_font;
        return "System default".into();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(raw) = emoji_font.map(str::trim).filter(|s| !s.is_empty()) else {
            return "System default".into();
        };
        let path = Path::new(raw);
        if let Some(info) = bhoo::inspect_emoji_font(path) {
            return format!("{} ({})", info.family, info.format.label());
        }
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Custom emoji font")
            .to_string()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

#[cfg(not(target_arch = "wasm32"))]
fn user_emoji_install_dir() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home_dir().map(|h| h.join(".local/share")))?;
    Some(data.join("fonts/spectre-emoji"))
}

#[cfg(not(target_arch = "wasm32"))]
fn user_fontconfig_file() -> Option<PathBuf> {
    Some(crate::xdg_config_home()?.join("fontconfig/conf.d/98-spectre-emoji.conf"))
}

fn has_font_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"))
}

#[cfg(not(target_arch = "wasm32"))]
fn scan_dir_for_emoji_fonts(
    dir: &Path,
    source: &'static str,
    max_depth: usize,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<DiscoveredEmojiFont>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if max_depth > 0 {
                scan_dir_for_emoji_fonts(&path, source, max_depth - 1, seen, out);
            }
            continue;
        }
        if !path.is_file() || !has_font_extension(&path) {
            continue;
        }
        let key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen.insert(key) {
            continue;
        }
        let Some(info) = bhoo::inspect_emoji_font(&path) else {
            continue;
        };
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("emoji.ttf")
            .to_string();
        out.push(DiscoveredEmojiFont {
            path,
            family: info.family,
            file_name,
            format: info.format,
            source,
        });
    }
}

/// Discover valid OpenType color emoji fonts on the device (installed user fonts, Downloads,
/// Documents, and system font directories).
pub fn discover_emoji_fonts(active_path: Option<&str>) -> Vec<DiscoveredEmojiFont> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = active_path;
        return Vec::new();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();

        if let Some(install_dir) = user_emoji_install_dir() {
            scan_dir_for_emoji_fonts(&install_dir, "Installed", 0, &mut seen, &mut out);
        }
        if let Some(home) = home_dir() {
            scan_dir_for_emoji_fonts(&home.join(".local/share/fonts"), "User fonts", 1, &mut seen, &mut out);
            scan_dir_for_emoji_fonts(&home.join("Downloads"), "Downloads", 1, &mut seen, &mut out);
            scan_dir_for_emoji_fonts(&home.join("Documents"), "Documents", 1, &mut seen, &mut out);
        }

        let mut system_dirs: Vec<PathBuf> = Vec::new();
        if let Some(env_dirs) = std::env::var_os("BHOO_FONT_DIRS") {
            for part in std::env::split_paths(&env_dirs) {
                if part.is_dir() && !system_dirs.contains(&part) {
                    system_dirs.push(part);
                }
            }
        }
        for cfg in ["/etc/fonts/conf.d/00-nixos-cache.conf", "/etc/fonts/fonts.conf"] {
            if let Ok(text) = std::fs::read_to_string(cfg) {
                let mut rest = text.as_str();
                while let Some(start) = rest.find("<dir>") {
                    let after = &rest[start + 5..];
                    let Some(end) = after.find("</dir>") else {
                        break;
                    };
                    let raw = after[..end].trim();
                    if raw.starts_with('/') {
                        let p = PathBuf::from(raw);
                        if p.is_dir() && !system_dirs.contains(&p) {
                            system_dirs.push(p);
                        }
                    }
                    rest = &after[end + 6..];
                }
            }
        }
        for root in [
            "/run/current-system/sw/share/fonts",
            "/usr/share/fonts",
        ] {
            let p = PathBuf::from(root);
            if p.is_dir() && !system_dirs.contains(&p) {
                system_dirs.push(p);
            }
        }
        for dir in system_dirs {
            scan_dir_for_emoji_fonts(&dir, "System", 2, &mut seen, &mut out);
        }

        if let Some(raw) = active_path.map(str::trim).filter(|s| !s.is_empty()) {
            let path = PathBuf::from(raw);
            if path.is_file() {
                let key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if seen.insert(key)
                    && let Some(info) = bhoo::inspect_emoji_font(&path)
                {
                    let file_name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("emoji.ttf")
                        .to_string();
                    out.push(DiscoveredEmojiFont {
                        path,
                        family: info.family,
                        file_name,
                        format: info.format,
                        source: "Active",
                    });
                }
            }
        }

        let source_rank = |src: &str| match src {
            "Active" | "Installed" => 0,
            "User fonts" => 1,
            "Downloads" | "Documents" => 2,
            _ => 3,
        };
        out.sort_by(|a, b| {
            source_rank(a.source)
                .cmp(&source_rank(b.source))
                .then_with(|| a.family.to_ascii_lowercase().cmp(&b.family.to_ascii_lowercase()))
                .then_with(|| a.file_name.cmp(&b.file_name))
        });
        out
    }
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn render_emoji_fontconfig_xml(family: &str) -> String {
    let escaped = xml_escape(family);
    format!(
        concat!(
            "<?xml version=\"1.0\"?>\n",
            "<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n",
            "<fontconfig>\n",
            "  <!-- Managed by SpectreOS Settings (user-selected emoji font) -->\n",
            "  <alias>\n",
            "    <family>emoji</family>\n",
            "    <prefer><family>{family}</family></prefer>\n",
            "  </alias>\n",
            "  <match target=\"pattern\">\n",
            "    <test name=\"family\" qual=\"any\"><string>emoji</string></test>\n",
            "    <edit name=\"family\" mode=\"prepend\" binding=\"strong\"><string>{family}</string></edit>\n",
            "  </match>\n",
            "</fontconfig>\n",
        ),
        family = escaped
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn find_fc_cache() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let cand = dir.join("fc-cache");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    for dir in ["/run/current-system/sw/bin", "/usr/bin", "/bin"] {
        let cand = Path::new(dir).join("fc-cache");
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn refresh_fontconfig_cache_async() {
    let Some(fc_cache) = find_fc_cache() else {
        return;
    };
    let Some(home) = home_dir() else {
        return;
    };
    let fonts_dir = home.join(".local/share/fonts");
    let _ = std::thread::Builder::new()
        .name("settings-fc-cache".into())
        .spawn(move || {
            let _ = std::process::Command::new(fc_cache)
                .arg("-f")
                .arg(fonts_dir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        });
}

#[cfg(not(target_arch = "wasm32"))]
fn install_into_dir(
    source: &Path,
    install_dir: &Path,
    fontconfig_path: Option<&Path>,
) -> Result<(PathBuf, String), String> {
    let info = bhoo::inspect_emoji_font(source)
        .ok_or_else(|| "Selected file is not a valid OpenType color emoji font".to_string())?;
    let is_system_path = source.starts_with("/nix/store")
        || source.starts_with("/run/current-system")
        || source.starts_with("/usr/share/fonts");
    let final_path = if is_system_path || source.starts_with(install_dir) {
        source.to_path_buf()
    } else {
        std::fs::create_dir_all(install_dir)
            .map_err(|e| format!("Could not prepare user font directory: {e}"))?;
        let file_name = source
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty() && !s.contains('/') && !s.contains('\\'))
            .ok_or_else(|| "Invalid font filename".to_string())?;
        let dest = install_dir.join(file_name);
        let tmp = install_dir.join(format!(".{file_name}.tmp"));
        std::fs::copy(source, &tmp)
            .map_err(|e| format!("Could not copy emoji font: {e}"))?;
        std::fs::rename(&tmp, &dest)
            .map_err(|e| format!("Could not install emoji font: {e}"))?;
        dest
    };

    if let Some(fc_path) = fontconfig_path {
        if let Some(parent) = fc_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let xml = render_emoji_fontconfig_xml(&info.family);
        let tmp = fc_path.with_extension("conf.tmp");
        if std::fs::write(&tmp, xml).is_ok() {
            let _ = std::fs::rename(&tmp, fc_path);
        }
    }

    Ok((final_path, info.family))
}

/// Validate, install (if copied from Downloads/Documents), and configure Fontconfig for the
/// selected user emoji font. Returns `(installed_path, font_family_name)`.
pub fn install_and_select_emoji_font(source: &Path) -> Result<(PathBuf, String), String> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = source;
        Err("Custom emoji fonts require native Linux storage".into())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let install_dir = user_emoji_install_dir()
            .ok_or_else(|| "User home directory is not configured".to_string())?;
        let fc_path = user_fontconfig_file();
        let result = install_into_dir(source, &install_dir, fc_path.as_deref())?;
        refresh_fontconfig_cache_async();
        Ok(result)
    }
}

/// Clear the user Fontconfig emoji override so apps return to the system default emoji font.
pub fn reset_emoji_font_to_default() {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(fc_path) = user_fontconfig_file() {
            let _ = std::fs::remove_file(fc_path);
        }
        refresh_fontconfig_cache_async();
    }
}

/// An item displayed inside the in-Settings emoji font file chooser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserEntry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub emoji_info: Option<bhoo::EmojiFontInfo>,
}

impl BrowserEntry {
    pub fn subtitle(&self) -> String {
        if self.is_dir {
            "Folder".into()
        } else if let Some(info) = &self.emoji_info {
            format!(
                "{} · {} · {}",
                info.family,
                info.format.label(),
                format_file_size(self.size_bytes)
            )
        } else {
            format!(
                "Standard font (no color emoji table) · {}",
                format_file_size(self.size_bytes)
            )
        }
    }
}

pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{:.0} KB", bytes as f64 / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Default starting directory for the in-Settings emoji font file browser.
pub fn default_browse_dir() -> PathBuf {
    #[cfg(target_arch = "wasm32")]
    {
        PathBuf::from("/")
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(home) = home_dir() {
            let downloads = home.join("Downloads");
            if downloads.is_dir() {
                return downloads;
            }
            if home.is_dir() {
                return home;
            }
        }
        PathBuf::from("/")
    }
}

/// Quick-jump shortcut chips shown at the top of the emoji font file chooser.
pub fn quick_browse_roots() -> Vec<(&'static str, PathBuf)> {
    #[cfg(target_arch = "wasm32")]
    {
        Vec::new()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut out = Vec::new();
        if let Some(home) = home_dir() {
            let candidates = [
                ("Downloads", home.join("Downloads")),
                ("Home", home.clone()),
                ("Documents", home.join("Documents")),
                ("Fonts", home.join(".local/share/fonts")),
            ];
            for (label, path) in candidates {
                if path.is_dir() {
                    out.push((label, path));
                }
            }
        }
        if Path::new("/run/current-system/sw/share/fonts").is_dir() {
            out.push(("System", PathBuf::from("/run/current-system/sw/share/fonts")));
        } else if Path::new("/usr/share/fonts").is_dir() {
            out.push(("System", PathBuf::from("/usr/share/fonts")));
        }
        out
    }
}

/// List folders and font files (`.ttf`, `.otf`, `.ttc`) inside `dir` for the emoji font picker.
pub fn list_browser_entries(dir: &Path) -> Result<Vec<BrowserEntry>, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = dir;
        Ok(Vec::new())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let read = std::fs::read_dir(dir)
            .map_err(|e| format!("Could not open {}: {e}", dir.display()))?;
        let mut entries = Vec::new();
        for entry in read.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()).map(str::to_owned) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                entries.push(BrowserEntry {
                    path,
                    name,
                    is_dir: true,
                    size_bytes: 0,
                    emoji_info: None,
                });
            } else if meta.is_file() && has_font_extension(&path) {
                let emoji_info = bhoo::inspect_emoji_font(&path);
                entries.push(BrowserEntry {
                    path,
                    name,
                    is_dir: false,
                    size_bytes: meta.len(),
                    emoji_info,
                });
            }
        }
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| b.emoji_info.is_some().cmp(&a.emoji_info.is_some()))
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
        });
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_name_table(family: &str) -> Vec<u8> {
        let mut string_bytes = Vec::new();
        for unit in family.encode_utf16() {
            string_bytes.extend_from_slice(&unit.to_be_bytes());
        }
        let mut table = Vec::new();
        table.extend_from_slice(&0u16.to_be_bytes());
        table.extend_from_slice(&1u16.to_be_bytes());
        table.extend_from_slice(&18u16.to_be_bytes());
        table.extend_from_slice(&3u16.to_be_bytes());
        table.extend_from_slice(&1u16.to_be_bytes());
        table.extend_from_slice(&0x0409u16.to_be_bytes());
        table.extend_from_slice(&1u16.to_be_bytes());
        table.extend_from_slice(&(string_bytes.len() as u16).to_be_bytes());
        table.extend_from_slice(&0u16.to_be_bytes());
        table.extend_from_slice(&string_bytes);
        table
    }

    fn build_sfnt(tables: &[([u8; 4], &[u8])]) -> Vec<u8> {
        let header_len = 12 + tables.len() * 16;
        let mut out = Vec::new();
        out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
        out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
        out.extend_from_slice(&[0u8; 6]);
        let mut data_offset = header_len as u32;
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
    fn scans_and_installs_only_valid_color_emoji_fonts_and_writes_fontconfig() {
        let root = std::env::temp_dir().join(format!("spectre-emoji-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let downloads = root.join("Downloads");
        let install_dir = root.join("installed");
        let fc_file = root.join("fontconfig/98-spectre-emoji.conf");
        std::fs::create_dir_all(&downloads).unwrap();

        let sbix_font = build_sfnt(&[
            (*b"sbix", b"sbix"),
            (*b"name", &build_name_table("Apple & Friends Emoji")),
        ]);
        let plain_font = build_sfnt(&[
            (*b"glyf", b"glyf"),
            (*b"name", &build_name_table("Regular Sans")),
        ]);
        let sbix_path = downloads.join("CustomEmoji.ttf");
        let plain_path = downloads.join("RegularSans.ttf");
        std::fs::write(&sbix_path, &sbix_font).unwrap();
        std::fs::write(&plain_path, &plain_font).unwrap();

        let mut seen = BTreeSet::new();
        let mut found = Vec::new();
        scan_dir_for_emoji_fonts(&downloads, "Downloads", 1, &mut seen, &mut found);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].family, "Apple & Friends Emoji");
        assert_eq!(found[0].format, EmojiFontFormat::Sbix);

        let (installed, family) =
            install_into_dir(&sbix_path, &install_dir, Some(&fc_file)).expect("install emoji font");
        assert_eq!(family, "Apple & Friends Emoji");
        assert_eq!(installed, install_dir.join("CustomEmoji.ttf"));
        assert!(installed.is_file());

        let xml = std::fs::read_to_string(&fc_file).unwrap();
        assert!(xml.contains("<family>Apple &amp; Friends Emoji</family>"));
        assert!(install_into_dir(&plain_path, &install_dir, Some(&fc_file)).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn emoji_font_page_and_browser_render_and_filter_font_files() {
        use crate::{DeviceRuntimeInfo, SettingsApp, SettingsHostContext, SettingsPage};
        use bhoo::{DrawCommand, Input, Rect, Ui};

        assert_eq!(SettingsPage::from_cli_arg("emoji"), SettingsPage::EmojiFont);
        assert_eq!(SettingsPage::from_cli_arg("emoji-font"), SettingsPage::EmojiFont);
        assert_eq!(SettingsPage::from_cli_arg("languages"), SettingsPage::LanguagesInput);

        // Verify browser lists folders + font files only, sorting dirs -> color emoji -> plain fonts.
        let root = std::env::temp_dir().join(format!("spectre-emoji-browse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("SubFolder")).unwrap();
        let sbix_font = build_sfnt(&[
            (*b"sbix", b"sbix"),
            (*b"name", &build_name_table("Apple Color Emoji")),
        ]);
        let plain_font = build_sfnt(&[
            (*b"glyf", b"glyf"),
            (*b"name", &build_name_table("Plain Sans")),
        ]);
        std::fs::write(root.join("AppleColorEmoji.ttc"), &sbix_font).unwrap();
        std::fs::write(root.join("PlainSans.ttf"), &plain_font).unwrap();
        std::fs::write(root.join("notes.txt"), b"ignored").unwrap();

        let entries = list_browser_entries(&root).expect("list directory");
        assert_eq!(entries.len(), 3);
        assert!(entries[0].is_dir && entries[0].name == "SubFolder");
        assert!(!entries[1].is_dir && entries[1].name == "AppleColorEmoji.ttc");
        assert_eq!(
            entries[1].emoji_info.as_ref().map(|i| i.format),
            Some(EmojiFontFormat::Sbix)
        );
        assert!(!entries[2].is_dir && entries[2].name == "PlainSans.ttf");
        assert!(entries[2].emoji_info.is_none());
        let _ = std::fs::remove_dir_all(&root);

        let mut ui = Ui::default();
        let mut sys = crate::state::SystemState::default();
        let device = DeviceRuntimeInfo::default();
        let ctx = SettingsHostContext {
            clock: "12:00",
            date: "Sun, Dec 27",
            apps: &[],
            active_notif_count: 0,
            history: &[],
            device: &device,
            paint_app_icon: None,
            foreground: true,
        };
        let bounds = Rect { x: 0.0, y: 0.0, width: 390.0, height: 844.0 };

        // Home lists the top-level Emoji font section (use tall viewport to include all rows).
        let tall_bounds = Rect { x: 0.0, y: 0.0, width: 390.0, height: 1600.0 };
        let mut home_app = SettingsApp::default();
        let home_cmds = ui.frame(Input::default(), tall_bounds, 1.0, |f| {
            let _ = home_app.show(f, tall_bounds, 0x1000, &mut sys, None, &ctx);
        });
        let home_texts: Vec<&str> = home_cmds
            .iter()
            .filter_map(|cmd| match cmd {
                DrawCommand::Text { text, .. } => Some(text.as_ref()),
                _ => None,
            })
            .collect();
        assert!(home_texts.iter().any(|t| *t == "Emoji font"));

        // EmojiFontBrowser renders the file picker header cleanly.
        let mut browser_app = SettingsApp::default();
        browser_app.set_subpage_preview(SettingsPage::EmojiFontBrowser, 0.0);
        let browser_cmds = ui.frame(Input::default(), bounds, 1.0, |f| {
            let _ = browser_app.show(f, bounds, 0x3000, &mut sys, None, &ctx);
        });
        assert!(browser_cmds.iter().any(|cmd| matches!(
            cmd,
            DrawCommand::Text { text, .. } if text.as_ref() == "Choose emoji font"
        )));

        // EmojiFont page renders preview, Choose font file… button, Rescan, and System default.
        let mut app = SettingsApp::default();
        app.set_subpage_preview(SettingsPage::EmojiFont, 0.0);
        let commands = ui.frame(Input::default(), bounds, 1.0, |f| {
            let _ = app.show(f, bounds, 0x2000, &mut sys, None, &ctx);
        });
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|cmd| match cmd {
                DrawCommand::Text { text, .. } => Some(text.as_ref()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| *t == "Choose font file…"));
        assert!(texts.iter().any(|t| *t == "System default"));
        assert!(texts.iter().any(|t| *t == "Rescan"));
        assert!(texts.iter().any(|t| t.contains('😀')));
    }
}
