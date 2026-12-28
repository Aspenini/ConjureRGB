//! The ConjureRGB window. It draws and edits; the engine in `conjured` does the work, and keeps
//! doing it when this window is closed.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(any(test, feature = "scenes"))]
mod demo;
mod editor;
mod finder;
mod icons;
mod link;
mod preview;
mod state;
#[cfg(test)]
mod tests;
mod theme;
mod views;

use rune::{App, AppSpec, Titlebar};
use state::State;

const APP_ID: &str = "org.conjurergb.app";

fn main() {
    // A copy with its own folder is its own program, beside the normal one.
    let id = match rgb_core::Paths::discover().ok().and_then(|p| p.instance) {
        Some(instance) => format!("{APP_ID}.{instance}"),
        None => APP_ID.to_string(),
    };
    rune::set_app_id(&id);
    if !rune::is_headless() && !rune::single_instance(&id) {
        return;
    }
    let spec = AppSpec::<State> {
        min_size: Some((920.0, 620.0)),
        poll: Some(|s, _, tx| s.tick(tx)),
        #[cfg(feature = "scenes")]
        scenes: demo::SCENES,
        ..AppSpec::new("ConjureRGB", (1080.0, 760.0), State::default, views::view)
    };
    let app = App::new(spec).titlebar(Titlebar::new(theme::TITLEBAR));
    let handle = app.handle();
    app.on_close(|s, _| s.close())
        .init(move || {
            let mut state = State::default();
            if !rune::is_headless() {
                state.preview.start();
                state.link = Some(link::Link::start(handle));
            }
            state
        })
        .run();
}
