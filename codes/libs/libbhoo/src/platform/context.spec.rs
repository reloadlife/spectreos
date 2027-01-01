use super::*;

#[test]
fn only_contexts_that_take_the_renderers_shaders_are_used() {
    for good in [
        "OpenGL ES 3.0",
        "OpenGL ES 3.2 Mesa 25.2.8",
        "OpenGL ES 3.0.0 (ANGLE 2.1.24614 git hash: abc)",
        "4.3.0 - Build 31.0.101.2111",
        "4.6.0 NVIDIA 560.94",
        "10.0",
    ] {
        assert!(can_render(good), "{good}");
    }
    for bad in [
        "OpenGL ES 2.0 (ANGLE)",
        "1.1.0",
        "3.3.0 - Build 20.19.15.5171",
        "4.2",
        "",
        "unknown",
    ] {
        assert!(!can_render(bad), "{bad}");
    }
}

#[test]
fn angle_counts_only_when_both_libraries_are_beside_the_program() {
    let folder = std::env::temp_dir().join(format!("bhoo-angle-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let program = folder.join("app.exe");
    assert!(!ships_angle(&program));
    std::fs::write(folder.join("libEGL.dll"), b"").unwrap();
    assert!(!ships_angle(&program));
    std::fs::write(folder.join("libGLESv2.dll"), b"").unwrap();
    assert!(ships_angle(&program));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_surface_is_never_asked_for_with_no_size() {
    assert_eq!(nonzero(0).get(), 1);
    assert_eq!(nonzero(640).get(), 640);
}
