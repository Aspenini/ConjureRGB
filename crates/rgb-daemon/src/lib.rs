//! The background engine: it owns the devices, plays the selected effect and answers clients.
//!
//! - One *animator* thread renders frames. It sleeps between frames, and entirely when nothing
//!   moves.
//! - One *worker* thread per controlled device writes to it. It holds at most one waiting frame,
//!   and a newer one replaces it, so a slow device never builds a queue or delays another.
//! - One *housekeeping* thread detects devices and saves settings.
//!
//! No lock is held while a device is opened, written or detected.

#![forbid(unsafe_code)]

mod engine;
mod worker;

pub use engine::{CloseAura, Engine, Environment, Notify, OpenSensor, StopReason};
