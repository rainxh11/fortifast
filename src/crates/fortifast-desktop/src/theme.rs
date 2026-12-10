//! FortiFast design tokens; UI adapter intentionally independent of GPUI version.

pub mod color {
    pub const BACKGROUND: u32 = 0x09131E;
    pub const TITLEBAR: u32 = 0x0F1E2B;
    pub const SIDEBAR: u32 = 0x0C1824;
    pub const PANEL: u32 = 0x142433;
    pub const PANEL_HOVER: u32 = 0x1B3041;
    pub const PANEL_ACTIVE: u32 = 0x142C36;
    pub const STATS_BACKGROUND: u32 = 0x000B17;
    pub const PRIMARY: u32 = 0x00D9FC;
    pub const PRIMARY_HOVER: u32 = 0x59E8FF;
    pub const PRIMARY_PRESSED: u32 = 0x00ABC9;
    pub const BORDER: u32 = 0x00D9FC;
    pub const TEXT: u32 = 0xF2F7FC;
    pub const TEXT_SECONDARY: u32 = 0xB4C6D6;
    pub const TEXT_MUTED: u32 = 0x8296A9;
    pub const ON_PRIMARY: u32 = 0x00131D;
    pub const SUCCESS: u32 = 0x76F53C;
    pub const SUCCESS_BACKGROUND: u32 = 0x122B1E;
    pub const ON_SUCCESS: u32 = 0x0A2005;
    pub const WARNING: u32 = 0xFFC857;
    pub const WARNING_BACKGROUND: u32 = 0x342A15;
    pub const DANGER: u32 = 0xFF6478;
    pub const DANGER_BUTTON: u32 = 0xE53935;
    pub const DANGER_HOVER: u32 = 0xF4514C;
    pub const DANGER_PRESSED: u32 = 0xC62828;
    pub const DANGER_BACKGROUND: u32 = 0x321B27;
    pub const OFFLINE: u32 = 0x93A5B5;
    pub const DISABLED: u32 = 0x526476;
    pub const FOCUS: u32 = 0xFFFFFF;
    pub const BRAND_DEEP_BLUE: u32 = 0x0848A5;
    pub const BRAND_FAST_BLUE: u32 = 0x008DF5;
    pub const SHADOW: u32 = 0x000000;
}

pub mod metric {
    pub const WINDOW_DEFAULT_WIDTH: f32 = 780.0;
    pub const WINDOW_DEFAULT_HEIGHT: f32 = 306.0;
    pub const WINDOW_MIN_WIDTH: f32 = 690.0;
    pub const WINDOW_MIN_HEIGHT: f32 = 290.0;
    pub const TITLEBAR_HEIGHT: f32 = 46.0;
    pub const SIDEBAR_WIDTH: f32 = 158.0;
    pub const STATS_WIDTH: f32 = 212.0;
    pub const FOOTER_HEIGHT: f32 = 26.0;
    pub const PADDING: f32 = 12.0;
    pub const GAP: f32 = 8.0;
    pub const PROFILE_ROW_HEIGHT: f32 = 58.0;
    pub const CONTROL_HEIGHT: f32 = 32.0;
    pub const CONTROL_MIN_WIDTH: f32 = 32.0;
    pub const BORDER_WIDTH: f32 = 1.0;
    pub const ACTIVE_BORDER_WIDTH: f32 = 2.0;
    pub const CORNER_CHAMFER: f32 = 12.0;
    pub const SHELL_CHAMFER: f32 = 22.0;
    pub const CORNER_RADIUS: f32 = 6.0;
    pub const FOCUS_WIDTH: f32 = 2.0;
    pub const ICON_SIZE: f32 = 16.0;
    pub const ANIMATION_MS: u64 = 120;
    pub const STATS_REFRESH_MS: u64 = 1000;
}

pub const FONT_FAMILY: &str = "Rajdhani";
