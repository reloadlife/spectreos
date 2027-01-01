//! Where ordinary desktop systems keep their fonts, and what Windows calls its own.
//!
//! Windows font files do not follow the `Family-Style.ttf` pattern, so a family's styles are
//! listed here by name.
use std::path::{Path, PathBuf};

/// File names of one family's styles.
#[derive(Clone, Copy, Debug)]
pub(super) struct Family {
    pub(super) regular: &'static str,
    pub(super) light: Option<&'static str>,
    pub(super) medium: Option<&'static str>,
    pub(super) bold: Option<&'static str>,
    pub(super) black: Option<&'static str>,
    pub(super) italic: Option<&'static str>,
    pub(super) bold_italic: Option<&'static str>,
}

impl Family {
    const fn new(
        regular: &'static str,
        bold: &'static str,
        italic: &'static str,
        bold_italic: &'static str,
    ) -> Self {
        Self {
            regular,
            light: None,
            medium: None,
            bold: Some(bold),
            black: None,
            italic: Some(italic),
            bold_italic: Some(bold_italic),
        }
    }
}

pub(super) const WINDOWS_SANS: [Family; 2] = [
    Family {
        light: Some("segoeuil.ttf"),
        medium: Some("seguisb.ttf"),
        black: Some("seguibl.ttf"),
        ..Family::new(
            "segoeui.ttf",
            "segoeuib.ttf",
            "segoeuii.ttf",
            "segoeuiz.ttf",
        )
    },
    Family {
        black: Some("ariblk.ttf"),
        ..Family::new("arial.ttf", "arialbd.ttf", "ariali.ttf", "arialbi.ttf")
    },
];
pub(super) const WINDOWS_SERIF: [Family; 2] = [
    Family::new(
        "georgia.ttf",
        "georgiab.ttf",
        "georgiai.ttf",
        "georgiaz.ttf",
    ),
    Family::new("times.ttf", "timesbd.ttf", "timesi.ttf", "timesbi.ttf"),
];
pub(super) const WINDOWS_MONO: [Family; 2] = [
    Family::new(
        "consola.ttf",
        "consolab.ttf",
        "consolai.ttf",
        "consolaz.ttf",
    ),
    Family::new("cour.ttf", "courbd.ttf", "couri.ttf", "courbi.ttf"),
];

/// Fonts for characters the main ones lack: symbols, then Chinese, Japanese, Korean, Indian and
/// Southeast Asian scripts. Each is opened only when a character needs it.
pub(super) const DESKTOP_FALLBACKS: [&[&str]; 6] = [
    &["seguisym.ttf"],
    &[
        "NotoSansCJK-Regular.ttc",
        "NotoSansCJKsc-Regular.otf",
        "msyh.ttc",
        "DroidSansFallbackFull.ttf",
    ],
    &["YuGothR.ttc", "msgothic.ttc"],
    &["malgun.ttf"],
    &[
        "Nirmala.ttf",
        "Nirmala.ttc",
        "NotoSansDevanagari-Regular.ttf",
    ],
    &["LeelawUI.ttf", "NotoSansThai-Regular.ttf"],
];

/// Main fonts of other Linux distributions, tried after the ones SpectreOS ships.
const LINUX_SANS: [&str; 9] = [
    "Cantarell-Regular.otf",
    "Cantarell-VF.otf",
    "Ubuntu-R.ttf",
    "Ubuntu[wdth,wght].ttf",
    "NotoSans[wght].ttf",
    "Inter-Regular.otf",
    "Inter-Regular.ttf",
    "OpenSans-Regular.ttf",
    "FreeSans.ttf",
];

/// The family `file` is the regular style of. Windows ignores case in file names.
pub(super) fn family_of<'a>(families: &'a [Family], file: &Path) -> Option<&'a Family> {
    let name = file.file_name()?.to_str()?;
    families
        .iter()
        .find(|family| family.regular.eq_ignore_ascii_case(name))
}

/// Font folders to look in after the known ones.
pub(super) fn desktop_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if cfg!(windows) {
        let windows = std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
        dirs.push(Path::new(&windows).join("Fonts"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(Path::new(&local).join(r"Microsoft\Windows\Fonts"));
        }
    } else if cfg!(target_os = "linux") {
        add_tree(&mut dirs, Path::new("/usr/share/fonts"), 2);
        add_tree(&mut dirs, Path::new("/usr/local/share/fonts"), 2);
        if let Some(home) = std::env::var_os("HOME") {
            let home = Path::new(&home);
            add_tree(&mut dirs, &home.join(".local/share/fonts"), 1);
            add_tree(&mut dirs, &home.join(".fonts"), 1);
        }
    }
    dirs
}

/// `root` and the folders in it, `depth` levels down, in a fixed order.
fn add_tree(dirs: &mut Vec<PathBuf>, root: &Path, depth: usize) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    dirs.push(root.to_path_buf());
    if depth == 0 {
        return;
    }
    let mut inside: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_file()))
        .map(|entry| entry.path())
        .collect();
    inside.sort();
    for dir in inside {
        add_tree(dirs, &dir, depth - 1);
    }
}

/// The main font of a system with none of the fonts SpectreOS ships: another known one, or else
/// any regular sans-serif font there is.
#[cfg_attr(not(feature = "wayland"), allow(dead_code))]
pub(super) fn other_primary_font(dirs: &[PathBuf]) -> Option<PathBuf> {
    let known = LINUX_SANS
        .iter()
        .flat_map(|name| dirs.iter().map(move |dir| dir.join(name)))
        .find(|file| file.is_file());
    known.or_else(|| {
        dirs.iter().find_map(|dir| {
            let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
                .ok()?
                .flatten()
                .map(|entry| entry.path())
                .filter(|file| is_plain_sans(file))
                .collect();
            files.sort();
            files.into_iter().next()
        })
    })
}

fn is_plain_sans(file: &Path) -> bool {
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    (name.ends_with(".ttf") || name.ends_with(".otf"))
        && name.contains("sans")
        && name.contains("regular")
}

/// A font file mapped into memory, so that only the parts in use take any. Fonts for Chinese,
/// Japanese and Korean are 10 to 20 MB each.
#[cfg(windows)]
pub(super) struct MappedFile {
    data: *const u8,
    len: usize,
}

// SAFETY: the mapping is read-only, never changes, and lasts until `Drop`.
#[cfg(windows)]
unsafe impl Send for MappedFile {}
#[cfg(windows)]
unsafe impl Sync for MappedFile {}

#[cfg(windows)]
impl MappedFile {
    pub(super) fn open(path: &Path) -> Option<Self> {
        use std::{ffi::c_void, os::windows::io::AsRawHandle, ptr::null};
        const PAGE_READONLY: u32 = 2;
        const FILE_MAP_READ: u32 = 4;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CreateFileMappingW(
                file: *mut c_void,
                security: *const c_void,
                protect: u32,
                size_high: u32,
                size_low: u32,
                name: *const u16,
            ) -> *mut c_void;
            fn MapViewOfFile(
                mapping: *mut c_void,
                access: u32,
                offset_high: u32,
                offset_low: u32,
                len: usize,
            ) -> *mut c_void;
            fn CloseHandle(handle: *mut c_void) -> i32;
        }
        let file = std::fs::File::open(path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if len == 0 {
            return None;
        }
        // SAFETY: the file is open for the whole call. The view keeps the mapping alive after
        // both handles are closed.
        let data = unsafe {
            let handle = file.as_raw_handle();
            let mapping = CreateFileMappingW(handle, null(), PAGE_READONLY, 0, 0, null());
            if mapping.is_null() {
                return None;
            }
            let data = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
            CloseHandle(mapping);
            data
        };
        (!data.is_null()).then_some(Self {
            data: data.cast(),
            len,
        })
    }

    pub(super) fn bytes(&self) -> &[u8] {
        // SAFETY: the view covers the whole file, `len` bytes, until `Drop`.
        unsafe { std::slice::from_raw_parts(self.data, self.len) }
    }
}

#[cfg(windows)]
impl Drop for MappedFile {
    fn drop(&mut self) {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn UnmapViewOfFile(view: *const std::ffi::c_void) -> i32;
        }
        // SAFETY: this is the address the system returned for the view, unmapped once.
        unsafe { UnmapViewOfFile(self.data.cast()) };
    }
}

#[cfg(test)]
#[path = "system_fonts.spec.rs"]
mod tests;
