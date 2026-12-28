//! The cover of what is playing, from the players that tell Windows about it. Only its main colors
//! are kept.

use crate::com::Apartment;
use crate::picture;
use crate::sensors::Shared;
use rgb_core::{Listen, Live, Rgb};
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
};
use windows::Win32::System::Com::IStream;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use windows::core::{HSTRING, Result};

const EVERY: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_secs(5);
/// Players often tell the new title first and the new cover a little later.
const LATE: Duration = Duration::from_secs(6);
/// Music blends its colors, which takes two.
const LEAST: usize = 2;

pub(crate) fn follow(shared: &Shared, listen: &Listen) {
    let Ok(_apartment) = Apartment::enter() else { return };
    while !shared.has_ended() {
        // Without covers the effect shows the colors that were chosen, which is no problem.
        if watch(shared, listen).is_err() {
            shared.set(Live::default());
        }
        shared.wait(RETRY);
    }
}

fn watch(shared: &Shared, listen: &Listen) -> Result<()> {
    let manager = Manager::RequestAsync()?.join()?;
    let mut playing: Option<[HSTRING; 3]> = None;
    let mut changed = Instant::now();
    while !shared.has_ended() {
        match session(&manager, listen) {
            Some(session) => {
                let about = session.TryGetMediaPropertiesAsync()?.join()?;
                let title = Some([about.Title()?, about.Artist()?, about.AlbumTitle()?]);
                if title != playing {
                    (playing, changed) = (title, Instant::now());
                }
                if changed.elapsed() < LATE {
                    // Some things that play have no cover, or one that cannot be read.
                    let cover = about.Thumbnail().and_then(|picture| {
                        let stream = picture.OpenReadAsync()?.join()?;
                        // SAFETY: the stream is valid, and this only wraps it.
                        let stream: IStream =
                            unsafe { CreateStreamOverRandomAccessStream(&stream) }?;
                        picture::read_stream(&stream)
                    });
                    let cover = cover.map(|pixels| colors(&pixels)).unwrap_or_default();
                    shared.set(Live { cover, ..Default::default() });
                }
            }
            None if playing.take().is_some() => shared.set(Live::default()),
            None => {}
        }
        shared.wait(EVERY);
    }
    Ok(())
}

/// What is playing, in the app that is listened to if there is one.
fn session(manager: &Manager, listen: &Listen) -> Option<Session> {
    let Listen::App(app) = listen else { return manager.GetCurrentSession().ok() };
    let all = manager.GetSessions().ok()?;
    all.into_iter().find(|s| {
        s.SourceAppUserModelId().is_ok_and(|id| belongs(&id.to_string_lossy(), &app.file))
    })
}

/// Whether an app's id, such as `Spotify.exe` or `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify`, is
/// for a program such as `Spotify.exe`.
fn belongs(id: &str, file: &str) -> bool {
    let program = file.to_lowercase();
    let program = program.strip_suffix(".exe").unwrap_or(&program);
    !program.is_empty() && id.to_lowercase().contains(program)
}

fn colors(pixels: &[u8]) -> Vec<Rgb> {
    let colors = rgb_effects::main_colors(pixels, LEAST, usize::MAX);
    colors.into_iter().map(|c| c.to_rgb8().into()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_are_matched_to_the_app_listened_to() {
        for id in ["Spotify.exe", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"] {
            assert!(belongs(id, "Spotify.exe") && !belongs(id, "game.exe"), "{id}");
        }
        assert!(belongs("MSEdge", "msedge.exe"));
        assert!(!belongs("Spotify.exe", "") && !belongs("Spotify.exe", ".exe"));
    }
}
