//! Canonical Ubuntu 26.04 LTS / GNOME 50 desktop & workflow personalization contracts.
//!
//! Single Source of Truth shared between `gfl-schema`, `gfl-adapter`, `gfl-agent`, and the
//! frontend Passive Live Visual Preview Card (verified directly on Ubuntu 26.04 LTS `resolute`,
//! GNOME Shell 50.1, `ubuntu-wallpapers-resolute 26.04.2`, `ptyxis 50.1`, `ibus-libpinyin 1.16.5`).

use serde::{Deserialize, Serialize};

/// Three native Ubuntu 26.04 `ubuntu-dock` + GNOME 50 window-button paradigms (zero 3rd-party extensions).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopLayout {
    /// Stock Ubuntu left vertical dock + standard right window buttons.
    #[default]
    Ubuntu,
    /// Bottom full-width taskbar + right window buttons + minimize-on-click.
    Windows,
    /// Bottom centered floating dock (`extend-height=false`, `always-center-icons=true`) + left window buttons.
    Macos,
}

/// GNOME 50 interface color scheme (`org.gnome.desktop.interface color-scheme` & `org.gnome.shell.ubuntu color-scheme`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorScheme {
    #[default]
    Light,
    Dark,
}

impl ColorScheme {
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    pub fn gnome_color_scheme(self) -> &'static str {
        match self {
            Self::Light => "default",
            Self::Dark => "prefer-dark",
        }
    }
}

/// All 10 native GNOME 50 `org.gnome.desktop.interface accent-color` enum values, paired 1:1
/// with Ubuntu 26.04's pre-installed `Yaru-*` GTK3/Icon themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentColor {
    #[default]
    Orange,
    Blue,
    Teal,
    Green,
    Yellow,
    Red,
    Pink,
    Purple,
    Slate,
    Brown,
}

impl AccentColor {
    pub const ALL: &'static [AccentColor] = &[
        Self::Orange,
        Self::Blue,
        Self::Teal,
        Self::Green,
        Self::Yellow,
        Self::Red,
        Self::Pink,
        Self::Purple,
        Self::Slate,
        Self::Brown,
    ];

    /// Exact `org.gnome.desktop.interface accent-color` GSettings enum nick on GNOME 50.
    pub fn gnome_nick(self) -> &'static str {
        match self {
            Self::Orange => "orange",
            Self::Blue => "blue",
            Self::Teal => "teal",
            Self::Green => "green",
            Self::Yellow => "yellow",
            Self::Red => "red",
            Self::Pink => "pink",
            Self::Purple => "purple",
            Self::Slate => "slate",
            Self::Brown => "brown",
        }
    }

    /// Matching pre-installed stock Ubuntu 26.04 Yaru base theme name (`/usr/share/themes` & `/usr/share/icons`).
    pub fn yaru_base(self) -> &'static str {
        match self {
            Self::Orange => "Yaru",
            Self::Blue => "Yaru-blue",
            Self::Teal => "Yaru-prussiangreen",
            Self::Green => "Yaru-olive",
            Self::Yellow => "Yaru-yellow",
            Self::Red => "Yaru-red",
            Self::Pink => "Yaru-magenta",
            Self::Purple => "Yaru-purple",
            Self::Slate => "Yaru-sage",
            Self::Brown => "Yaru-wartybrown",
        }
    }

    /// Exact `gtk-theme` / `icon-theme` name for light or dark mode.
    pub fn yaru_theme(self, dark: bool) -> String {
        if dark {
            format!("{}-dark", self.yaru_base())
        } else {
            self.yaru_base().to_string()
        }
    }

    /// Canonical preview accent swatch hex matching Ubuntu 26.04 Yaru / GNOME 50 palette.
    pub fn preview_hex(self) -> &'static str {
        match self {
            Self::Orange => "#E95420",
            Self::Blue => "#0073E5",
            Self::Teal => "#308280",
            Self::Green => "#4B8501",
            Self::Yellow => "#C88800",
            Self::Red => "#DA3450",
            Self::Pink => "#B34CB3",
            Self::Purple => "#7764D8",
            Self::Slate => "#657B69",
            Self::Brown => "#9F6B43",
        }
    }
}

/// Curated built-in Ubuntu 26.04 (`ubuntu-wallpapers-resolute 26.04.2`) light/dark wallpaper pairs.
/// Zero extra bytes on USB, 100% offline Stage-1 instant, and 100% shareable in `#r=` recipes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperPreset {
    #[default]
    ResoluteRaccoon,
    SimpleRaccoon,
    LowPolyRaccoon,
    SnowyUbuntu,
    FlyingBoxes,
    CoffeeMug,
}

impl WallpaperPreset {
    /// Exact `(picture-uri, picture-uri-dark)` verified in `/usr/share/backgrounds/` on Ubuntu 26.04 LTS.
    pub fn uri_pair(self) -> (&'static str, &'static str) {
        match self {
            // Ubuntu 26.04 stock default plum/charcoal Resolute Raccoon pair (`ubuntu-wallpapers.xml`
            // & `10_ubuntu-settings.gschema.override`), NOT the monochrome greyscale variants.
            Self::ResoluteRaccoon => (
                "file:///usr/share/backgrounds/warty-final-ubuntu.png",
                "file:///usr/share/backgrounds/ubuntu-wallpaper-d.png",
            ),
            Self::SimpleRaccoon => (
                "file:///usr/share/backgrounds/cnusr25-Simple_Raccoon_Light.png",
                "file:///usr/share/backgrounds/cnusr25-Simple_Raccoon_Dark.png",
            ),
            // Dark URI matches `resolute-wallpapers.xml` (`Low_poly_Raccoon_Very_Dark.webp`) so
            // GNOME Settings highlights the active stock tile.
            Self::LowPolyRaccoon => (
                "file:///usr/share/backgrounds/moskalenko-v-Low_poly_Raccoon_Light.webp",
                "file:///usr/share/backgrounds/moskalenko-v-Low_poly_Raccoon_Very_Dark.webp",
            ),
            Self::SnowyUbuntu => (
                "file:///usr/share/backgrounds/moskalenko-v-Snowy_Ubuntu_Light.webp",
                "file:///usr/share/backgrounds/moskalenko-v-Snowy_Ubuntu_Dark.webp",
            ),
            Self::FlyingBoxes => (
                "file:///usr/share/backgrounds/endycal-Flying_Boxes_Light.png",
                "file:///usr/share/backgrounds/endycal-Flying_Boxes_Dark.png",
            ),
            Self::CoffeeMug => (
                "file:///usr/share/backgrounds/ezspain-Ubuntu_Coffee_Mug_Light.png",
                "file:///usr/share/backgrounds/ezspain-Ubuntu_Coffee_Mug_Dark.png",
            ),
        }
    }
}

/// Top-bar clock format (`org.gnome.desktop.interface clock-format`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockFormat {
    #[default]
    H24,
    H12,
}

impl ClockFormat {
    pub fn gnome_value(self) -> &'static str {
        match self {
            Self::H24 => "24h",
            Self::H12 => "12h",
        }
    }
}

/// Programmer CapsLock remap (`org.gnome.desktop.input-sources xkb-options`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapsLockRemap {
    #[default]
    None,
    Ctrl,
    Escape,
}

impl CapsLockRemap {
    pub fn xkb_option(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Ctrl => Some("caps:ctrl_modifier"),
            Self::Escape => Some("caps:escape"),
        }
    }
}

/// Honest monitor-independent text size (`org.gnome.desktop.interface text-scaling-factor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextScale {
    #[default]
    Standard,
    Large,
}

impl TextScale {
    pub fn gnome_factor(self) -> f64 {
        match self {
            Self::Standard => 1.0,
            Self::Large => 1.25,
        }
    }
}

/// Explicit default browser preference (wired into Dock + `/etc/xdg/mimeapps.list`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultBrowser {
    /// Automatic: Chrome > Edge > Flatpak Firefox based on selected apps.
    #[default]
    Auto,
    Firefox,
    Chrome,
    Edge,
}

impl DefaultBrowser {
    pub fn desktop_file(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Firefox => Some("org.mozilla.firefox.desktop"),
            Self::Chrome => Some("google-chrome.desktop"),
            Self::Edge => Some("microsoft-edge.desktop"),
        }
    }
}

/// Native `ibus-libpinyin 1.16.5` Shuangpin schema (`com.github.libpinyin.ibus-libpinyin.libpinyin`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShuangpinSchema {
    #[default]
    FullPinyin,
    Mspy,
    Zrm,
    Xiaohe,
    Abc,
    Zgpy,
    Pyjj,
}

impl ShuangpinSchema {
    /// Returns `Some(0..=5)` matching `ibus-libpinyin`'s `double-pinyin-schema` enum, or `None` for Full Pinyin.
    pub fn ibus_schema_id(self) -> Option<u8> {
        match self {
            Self::FullPinyin => None,
            Self::Mspy => Some(0),
            Self::Zrm => Some(1),
            Self::Abc => Some(2),
            Self::Zgpy => Some(3),
            Self::Pyjj => Some(4),
            Self::Xiaohe => Some(5),
        }
    }
}

/// Interactive terminal/login shell preference.
/// - `Bash`: default `/bin/bash`.
/// - `Zsh`: installs official Ubuntu `zsh` and switches login shell only after verifying `/etc/shells`.
/// - `Fish`: installs official Ubuntu `fish` and configures Ptyxis `custom-command='/usr/bin/fish'`
///   only once `/usr/bin/fish` exists, preserving POSIX `/bin/bash` login shell for GDM Wayland safety.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserShell {
    #[default]
    Bash,
    Zsh,
    Fish,
}

/// Monospace font preference for GNOME & Ptyxis terminal (all official Ubuntu 26.04 APT packages).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalFont {
    #[default]
    System,
    JetbrainsMono,
    CascadiaCode,
}

impl TerminalFont {
    pub fn apt_package(self) -> Option<&'static str> {
        match self {
            Self::System => None,
            Self::JetbrainsMono => Some("fonts-jetbrains-mono"),
            Self::CascadiaCode => Some("fonts-cascadia-code"),
        }
    }

    pub fn pango_font_name(self) -> Option<&'static str> {
        match self {
            Self::System => None,
            Self::JetbrainsMono => Some("JetBrains Mono 11"),
            Self::CascadiaCode => Some("Cascadia Code 11"),
        }
    }
}

/// Curated subset of Ptyxis 50.1's empirically verified built-in palettes (`/org/gnome/Ptyxis/palettes/<id>.palette`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalPalette {
    #[default]
    Ubuntu,
    Gnome,
    Dracula,
    CatppuccinMocha,
    TokyoNight,
    Nord,
    Gruvbox,
    Solarized,
}

impl TerminalPalette {
    /// Exact Ptyxis 50.1 `org.gnome.Ptyxis.Profile palette` resource ID (case-sensitive!).
    pub fn ptyxis_id(self) -> &'static str {
        match self {
            Self::Ubuntu => "Ubuntu",
            Self::Gnome => "gnome",
            Self::Dracula => "dracula",
            Self::CatppuccinMocha => "Catppuccin Mocha",
            Self::TokyoNight => "Tokyo Night",
            Self::Nord => "nord",
            Self::Gruvbox => "Gruvbox",
            Self::Solarized => "solarized",
        }
    }
}

/// Dual-boot GRUB default OS preference (typed enum — never interpolates free-form strings into `/etc/default/grub`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DualBootDefaultOs {
    #[default]
    Ubuntu,
    Windows,
    Saved,
}

/// Validate local-only Git `user.name` (strictly rejecting control chars & INI syntax chars to block
/// `.gitconfig` section/key injection such as `[core]\nsshCommand=...`).
pub fn is_valid_git_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed.chars().count() <= 128
        && !trimmed
            .chars()
            .any(|c| c.is_control() || matches!(c, '[' | ']' | '=' | '\0' | '\r' | '\n'))
}

/// Validate local-only Git `user.email` (strictly rejecting whitespace, control chars, & INI chars).
pub fn is_valid_git_email(email: &str) -> bool {
    let trimmed = email.trim();
    if trimmed.is_empty()
        || trimmed.len() > 254
        || trimmed.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '[' | ']' | '=' | '"' | '\'' | '\\' | '<' | '>' | ';')
        })
    {
        return false;
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_wallpaper_maps_to_colorful_ubuntu_stock_pair_not_greyscale() {
        let (light, dark) = WallpaperPreset::ResoluteRaccoon.uri_pair();
        assert_eq!(
            light,
            "file:///usr/share/backgrounds/warty-final-ubuntu.png"
        );
        assert_eq!(dark, "file:///usr/share/backgrounds/ubuntu-wallpaper-d.png");
        assert!(!light.contains("Resolute_Raccoon_Wallpaper_"));
        assert!(!dark.contains("Resolute_Raccoon_Wallpaper_"));

        let (lp_light, lp_dark) = WallpaperPreset::LowPolyRaccoon.uri_pair();
        assert_eq!(
            lp_light,
            "file:///usr/share/backgrounds/moskalenko-v-Low_poly_Raccoon_Light.webp"
        );
        assert_eq!(
            lp_dark,
            "file:///usr/share/backgrounds/moskalenko-v-Low_poly_Raccoon_Very_Dark.webp"
        );
    }
}
