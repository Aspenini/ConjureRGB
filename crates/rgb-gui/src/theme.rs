//! The interface is monochrome on purpose: the only saturated colours in the window are the
//! lights themselves. Selection, focus and switches use the ink colour.

use rune::Color;
use rune_kit::{Kit, PaletteFocus, PaletteSeed};

pub fn kit(dark: bool) -> Kit {
    let (bg, fg) = if dark { (0x15171a, 0xe9ebee) } else { (0xf5f6f7, 0x191b1f) };
    let seed = PaletteSeed { bg: Color::srgb(bg), fg: Color::srgb(fg), accent: Color::srgb(fg) };
    let mut k = Kit::from_palette_focus(seed, PaletteFocus::Ink);
    // Plain switch knobs that stand out from an ink track in both appearances.
    k.c.knob = Color::WHITE;
    k.c.knob_on = Color::srgb(if dark { bg } else { 0xffffff });
    (k.c.depth_top, k.c.depth_bottom) = (Color::TRANSPARENT, Color::TRANSPARENT);
    k
}

/// Behind the lights it is always dark, in either appearance, as a room is when lights matter.
pub fn stage() -> Color {
    Color::srgb(0x0b0c0e)
}

/// A lamp that is off.
pub const LAMP: [u8; 3] = [0x1c, 0x1e, 0x22];

pub const PAGE: f32 = 24.0;
pub const TITLEBAR: f32 = 48.0;
