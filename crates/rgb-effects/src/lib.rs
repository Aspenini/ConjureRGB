//! The lighting engine's arithmetic: which effects exist, what time it is for them, and what
//! colour each LED gets. It knows nothing about windows, threads or hardware.

#![forbid(unsafe_code)]

mod clock;
mod library;
mod live;
mod picture;
mod player;
mod render;

pub use clock::Clock;
pub use library::{Effect, Library};
pub use live::{is_live, senses};
pub use picture::{across, main_colors};
pub use player::Player;
pub use render::{Correction, Layout};
