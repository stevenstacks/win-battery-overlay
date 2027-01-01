//! All colors, sizes and times of the UI. Lengths are logical pixels.

/// Color as 0xRRGGBB and an alpha from 0.0 to 1.0.
#[derive(Clone, Copy)]
pub struct Rgba(pub u32, pub f32);

// Colors. The card is almost opaque for bright scenes.
pub const CARD: Rgba = Rgba(0x1C1C20, 0.94);
pub const BORDER: Rgba = Rgba(0xFFFFFF, 0.16);
pub const TEXT: Rgba = Rgba(0xFFFFFF, 1.0);
pub const TEXT_DIM: Rgba = Rgba(0xFFFFFF, 0.72);
pub const TRACK: Rgba = Rgba(0xFFFFFF, 0.16);
pub const AMBER: Rgba = Rgba(0xFFB93B, 1.0);
pub const RED: Rgba = Rgba(0xFF6B6B, 1.0);
pub const GREEN: Rgba = Rgba(0x5BD98A, 1.0);

// Card.
pub const CARD_WIDTH: i32 = 320;
pub const CARD_RADIUS: f32 = 16.0;
pub const BORDER_WIDTH: f32 = 1.0;
pub const PADDING: i32 = 16;
pub const SCREEN_MARGIN: i32 = 16;
pub const STACK_GAP: i32 = 8;

// Row.
/// A wide gap keeps each bar with its own name.
pub const ROW_GAP: i32 = 16;
pub const ICON_SIZE: i32 = 24;
pub const ICON_STROKE: f32 = 1.5;
pub const TEXT_LEFT: i32 = 40;
pub const VALUE_WIDTH: i32 = 64;
pub const NAME_TOP: i32 = 0;
pub const NAME_HEIGHT: i32 = 20;
pub const STATUS_TOP: i32 = 20;
pub const STATUS_HEIGHT: i32 = 16;
pub const BAR_TOP: i32 = 40;
pub const BAR_TOP_NO_STATUS: i32 = 28;
pub const BAR_HEIGHT: i32 = 4;

// Text sizes in DIPs.
pub const NAME_SIZE: f32 = 14.0;
pub const STATUS_SIZE: f32 = 12.0;
pub const VALUE_SIZE: f32 = 16.0;

// Fonts. The first one that exists is used.
pub const FONTS: [&str; 2] = ["Segoe UI Variable Text", "Segoe UI"];

// Times in milliseconds.
pub const FADE_MS: u64 = 120;
pub const FADE_TICK_MS: u32 = 15;
pub const POPUP_MS: u32 = 6000;

// Tray icon colors. The dark edge shows on light taskbars.
pub const TRAY_EDGE: u32 = 0x202020;
pub const TRAY_FILL: u32 = 0xFFFFFF;
pub const TRAY_EMPTY: u32 = 0x808080;
