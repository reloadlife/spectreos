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
