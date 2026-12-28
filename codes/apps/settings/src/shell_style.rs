//! Shared shell presets. A new style can reuse existing surfaces independently.
//! Add it to ALL and profile(), keeping its persisted key stable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShellStyle {
    #[default]
    Android,
    WindowsPhone,
    Windows8,
    Grouped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartGrid {
    Free,
    Wp8,
    Groups,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsStyle {
    Android,
    Phone,
    Wp8,
}

#[derive(Clone, Copy)]
pub struct ShellProfile {
    pub key: &'static str,
    pub label: &'static str,
    pub tiles: bool,
    pub start_grid: StartGrid,
    pub app_list: bool,
    pub action_center: bool,
    pub phone_bars: bool,
    pub phone_motion: bool,
    pub settings: SettingsStyle,
}

impl ShellProfile {
    pub fn grouped_start(self) -> bool {
        self.start_grid == StartGrid::Groups
    }
}

impl ShellStyle {
    pub const ALL: &'static [Self] = &[
        Self::Android,
        Self::WindowsPhone,
        Self::Windows8,
        Self::Grouped,
    ];

    pub const fn profile(self) -> ShellProfile {
        match self {
            Self::Android => ShellProfile {
                key: "android",
                label: "Android",
                tiles: false,
                start_grid: StartGrid::Free,
                app_list: false,
                action_center: false,
                phone_bars: false,
                phone_motion: false,
                settings: SettingsStyle::Android,
            },
            Self::Windows8 => ShellProfile {
                key: "windows-8",
                label: "Windows Phone 8",
                start_grid: StartGrid::Wp8,
                settings: SettingsStyle::Wp8,
                ..Self::WindowsPhone.profile()
            },
            Self::Grouped => ShellProfile {
                key: "windows-8-groups",
                label: "Grouped Start",
                start_grid: StartGrid::Groups,
                settings: SettingsStyle::Wp8,
                ..Self::WindowsPhone.profile()
            },
            Self::WindowsPhone => ShellProfile {
                key: "windows-phone",
                label: "Windows Phone",
                tiles: true,
                start_grid: StartGrid::Free,
                app_list: true,
                action_center: true,
                phone_bars: true,
                phone_motion: true,
                settings: SettingsStyle::Phone,
            },
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|style| style.profile().key == key)
    }

    pub fn next(self) -> Self {
        let index = Self::ALL
            .iter()
            .position(|style| *style == self)
            .unwrap_or_default();
        Self::ALL[(index + 1) % Self::ALL.len()]
    }
}

pub use bhoo::systems::metro::motion::Background as StartBackground;

pub(crate) const BACKGROUNDS: &[(StartBackground, &str, &str)] = &[
    (StartBackground::FullScreen, "full", "Full screen wallpaper"),
    (StartBackground::Tiles, "tiles", "Wallpaper inside tiles"),
    (StartBackground::Accent, "accent", "Solid accent tiles"),
];

pub(crate) fn background_index(value: StartBackground) -> usize {
    BACKGROUNDS.iter().position(|b| b.0 == value).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_round_trip_and_cycle() {
        let mut style = ShellStyle::default();
        for &expected in ShellStyle::ALL {
            assert_eq!(style, expected);
            assert_eq!(ShellStyle::from_key(style.profile().key), Some(style));
            style = style.next();
        }
        assert_eq!(style, ShellStyle::default());
        assert_eq!(ShellStyle::from_key("unknown"), None);
    }
}
