use super::*;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, files: &[&str]) -> Self {
        let root = std::env::temp_dir().join(format!("bhoo-{name}-{}", std::process::id()));
        for file in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
        }
        Self(root)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_windows_family_is_known_by_its_regular_file_in_any_case() {
    let family = family_of(&WINDOWS_SANS, Path::new("Fonts/SegoeUI.ttf")).unwrap();
    assert_eq!(family.bold, Some("segoeuib.ttf"));
    assert_eq!(family.medium, Some("seguisb.ttf"));
    assert!(family_of(&WINDOWS_SANS, Path::new("Fonts/segoeuib.ttf")).is_none());
    assert!(family_of(&WINDOWS_SANS, Path::new("Roboto-Regular.ttf")).is_none());
}

#[test]
fn font_folders_are_found_to_a_limited_depth_in_a_fixed_order() {
    let root = Folder::new(
        "dirs",
        &["b/f.ttf", "a/deep/f.ttf", "a/deep/er/f.ttf", "top.ttf"],
    );
    let mut dirs = Vec::new();
    add_tree(&mut dirs, &root.0, 2);
    let expected: Vec<PathBuf> = ["", "a", "a/deep", "b"]
        .iter()
        .map(|dir| {
            if dir.is_empty() {
                root.0.clone()
            } else {
                root.0.join(dir)
            }
        })
        .collect();
    assert_eq!(dirs, expected);
    add_tree(&mut dirs, &root.0.join("missing"), 2);
    assert_eq!(dirs, expected);
}

#[test]
fn another_distributions_font_is_used_before_an_unknown_one() {
    let root = Folder::new("known", &["AcmeSans-Regular.ttf", "Ubuntu-R.ttf"]);
    let dirs = [root.0.clone()];
    assert_eq!(other_primary_font(&dirs), Some(root.0.join("Ubuntu-R.ttf")));
}

#[test]
fn any_regular_sans_font_is_better_than_none() {
    let root = Folder::new(
        "any",
        &[
            "AcmeMono-Regular.ttf",
            "AcmeSans-Bold.ttf",
            "ZedSans-Regular.otf",
            "readme.txt",
        ],
    );
    let dirs = [root.0.clone()];
    assert_eq!(
        other_primary_font(&dirs),
        Some(root.0.join("ZedSans-Regular.otf"))
    );
    assert_eq!(other_primary_font(&[]), None);
}

#[test]
fn an_app_can_bring_its_own_fonts() {
    use super::super::fonts::FontSet;
    let broken = crate::AppFonts {
        regular: b"not a font",
        medium: None,
        bold: None,
    };
    assert!(FontSet::from_app(&broken).is_err());
    let Some(path) = super::super::fonts::find_default_primary_font() else {
        return;
    };
    let regular: &'static [u8] = std::fs::read(path).unwrap().leak();
    let fonts = crate::AppFonts {
        regular,
        medium: None,
        bold: Some(regular),
    };
    let mut set = FontSet::from_app(&fonts).unwrap();
    let chosen = |weight, italic| set.select(0, weight, italic);
    assert_eq!(chosen(1, false), (0, false, false));
    assert_eq!(chosen(2, false), (0, false, false));
    // Its own bold face, and slanted letters made from the regular one.
    let (bold, slanted, thickened) = chosen(3, false);
    assert!(bold > 0 && !slanted && !thickened);
    assert_eq!(chosen(1, true), (0, true, false));
    // Another script still has a font to look in.
    assert!(set.face(bold).has_char('a'));
    // Figures look like the rest until they have a font, and then it's used as it is.
    assert_eq!(set.select(3, 3, false), (bold, false, false));
    set.set_display(regular).unwrap();
    let (figures, slanted, thickened) = set.select(3, 3, false);
    assert!(figures > bold && !slanted && !thickened);
}
