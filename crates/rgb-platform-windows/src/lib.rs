//! Everything specific to Windows that is not a device driver: the private pipe between the
//! engine and its clients, the tray icon, power and session events, and start at login.

#![cfg(windows)]

pub mod apps;
pub mod aura;
mod client;
mod com;
mod cover;
mod nvml;
pub mod picture;
pub mod pipe;
mod power;
mod screen;
pub mod sensors;
pub mod shell;
mod sound;
pub mod system;
pub mod update;

pub use client::{Client, launch_sibling, start_engine};

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
