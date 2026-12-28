//! Made-up states for snapshots and tests. Compiled for tests and the `scenes` feature only.

use crate::link::News;
use crate::state::{ColorTarget, Colors, Engine, Page, State, Update};
use rgb_core::config::{Appearance, DevicePrefs, ZonePrefs};
use rgb_core::ipc::{ColorTest, DeviceState, DeviceStatus, EffectEntry, TestColor};
use rgb_core::{Backend, Listen, Live, Rgb, SoundApp};
use rgb_devices::mock::MockBackend;
use rgb_effects::Library;
use rune::Tx;

#[cfg_attr(not(feature = "scenes"), allow(unused_imports))]
use crate::editor::{Kind, new_layer};

type Scene = (&'static str, fn(&mut State));

#[cfg_attr(not(feature = "scenes"), allow(dead_code))]
pub const SCENES: &[Scene] = &[
    ("lighting", |s| fill(s, Page::Lighting)),
    ("palette", |s| {
        fill(s, Page::Lighting);
        s.edit_color(ColorTarget::Stop(Colors::Parameter("colors".into()), 1));
    }),
    ("wave", |s| {
        s.status.lighting.effect = "org.conjurergb.wave".into();
        fill(s, Page::Lighting);
    }),
    ("music", |s| {
        s.status.lighting.effect = "org.conjurergb.music".into();
        fill(s, Page::Lighting);
        let style = rexf::Value::Text("meter".into());
        s.set_parameter("style", Some(style));
        follow(s, Live { level: 0.55, bass: 0.7, treble: 0.2, ..Default::default() });
    }),
    ("listen", |s| {
        s.status.lighting.effect = "org.conjurergb.music".into();
        fill(s, Page::Lighting);
        let app = |name: &str| SoundApp { file: format!("{name}.exe"), name: name.into() };
        s.sound_apps = vec![app("Browser"), app("Game"), app("Music Player")];
        s.status.lighting.listen = Listen::App(app("Music Player"));
        s.open = Some("listen".into());
        let live = Live { level: 0.8, bass: 0.2, middle: 0.5, pitch: 0.8, ..Default::default() };
        follow(s, live);
    }),
    ("cover", |s| {
        s.status.lighting.effect = "org.conjurergb.music".into();
        fill(s, Page::Lighting);
        s.set_parameter("source", Some(rexf::Value::Text("cover".into())));
        let cover = [(255, 90, 0), (255, 0, 60), (90, 0, 200)].map(|(r, g, b)| Rgb::new(r, g, b));
        follow(s, Live { level: 0.8, bass: 0.4, cover: cover.into(), ..Default::default() });
    }),
    ("screen", |s| {
        s.status.lighting.effect = "org.conjurergb.screen".into();
        fill(s, Page::Lighting);
        let color = |i: u8| Rgb::new(i * 16, 60, 240 - i * 14);
        follow(s, Live { screen: (0..16).map(color).collect(), ..Default::default() });
    }),
    ("editor", |s| {
        s.status.lighting.effect = "org.conjurergb.starlight".into();
        fill(s, Page::Lighting);
        edit(s);
    }),
    ("editor-colors", |s| {
        s.status.lighting.effect = "org.conjurergb.rainbow".into();
        fill(s, Page::Lighting);
        edit(s);
        let top = new_layer(Kind::Rings, &["#ff2d55", "#00c2ff"].map(|c| c.parse().unwrap()));
        s.edit("add", |d| d.layers.push(top));
        s.select_layer(1);
        s.edit_color(ColorTarget::Stop(Colors::Layer(1), 0));
        s.preview.draw_at(1.2);
    }),
    ("power", |s| {
        s.status.lighting.effect = "org.conjurergb.cpu-power".into();
        fill(s, Page::Lighting);
        follow(s, Live { cpu_power: Some(96.0), ..Default::default() });
    }),
    ("temperature", |s| {
        s.status.lighting.effect = "org.conjurergb.gpu-temperature".into();
        fill(s, Page::Lighting);
        follow(s, Live { gpu_temperature: Some(66.0), ..Default::default() });
    }),
    ("devices", |s| fill(s, Page::Devices)),
    ("board", |s| {
        fill(s, Page::Devices);
        s.select("mock:motherboard");
        s.preview.draw_at(1.2);
    }),
    ("finder", |s| {
        fill(s, Page::Devices);
        s.toggle_device("mock:motherboard");
        s.accept_experimental();
        s.select("mock:motherboard");
        s.status.devices.iter_mut().for_each(|d| d.state = DeviceState::Active);
        s.find_leds("mock:motherboard", "argb-1", 120);
    }),
    ("colors", |s| {
        fill(s, Page::Devices);
        s.select("mock:gpu");
        s.test_colors("mock:gpu", Some(ColorTest::Only(TestColor::Amber)));
    }),
    ("profiles", |s| {
        fill(s, Page::Settings);
        s.status.profiles = ["Default", "Gaming", "Night"].map(String::from).into();
        s.ask_name(false);
    }),
    ("unsupported", |s| {
        fill(s, Page::Devices);
        s.select("mock:keyboard");
    }),
    ("report", |s| {
        fill(s, Page::Devices);
        report(s);
        s.report_about(&["1234:0001".into()], true);
    }),
    ("report-all", |s| {
        fill(s, Page::Devices);
        report(s);
        let all = rgb_devices::mock::survey(false);
        let all: Vec<String> = all.unsupported().into_iter().map(Into::into).collect();
        s.report_about(&all, true);
    }),
    ("confirm", |s| {
        fill(s, Page::Devices);
        s.toggle_device("mock:motherboard");
    }),
    ("settings", |s| fill(s, Page::Settings)),
    ("update", |s| {
        fill(s, Page::Lighting);
        s.update = Update::Found(rgb_platform_windows::update::Release::made_up());
        s.confirm_update = true;
    }),
    ("lost", |s| {
        fill(s, Page::Devices);
        s.status.devices.clear();
        s.status.conflicts.clear();
        s.engine = Engine::Lost("The engine stopped.".into());
    }),
];

/// Opens the editor as if the current effect was not a built-in one.
pub fn edit(s: &mut State) {
    let current = s.status.lighting.effect.clone();
    s.effects.iter_mut().filter(|e| e.id == current).for_each(|e| e.built_in = false);
    s.edit_effect();
}

/// Starts a hardware report, as if the engine had listed the simulated hardware.
pub fn report(s: &mut State) {
    s.start_report(None);
    let listed = News::Hardware(Ok(Box::new(rgb_devices::mock::survey(false))));
    s.hear(listed, &mut Tx::default());
}

/// As if the engine had these readings.
pub fn follow(s: &mut State, live: Live) {
    s.preview.set_live(Some(live.clone()));
    s.status.live = Some(live);
    s.preview.draw_at(1.2);
}

/// A connected engine with the simulated devices.
pub fn fill(s: &mut State, page: Page) {
    s.engine = Engine::Connected;
    s.status.scanning = false;
    s.status.conflicts = vec!["SignalRGB".into(), "Windows Dynamic Lighting".into()];
    s.status.aura = true;
    s.status.settings.appearance = Appearance::System;
    let devices = MockBackend::demo().detect().expect("simulated devices");
    s.status.devices = devices
        .into_iter()
        .map(|d| {
            let on = d.info.id == "mock:gpu" || d.info.id == "mock:mouse";
            DeviceStatus {
                state: match (d.info.is_supported(), on) {
                    (false, _) => DeviceState::Unsupported,
                    (_, true) => DeviceState::Active,
                    _ => DeviceState::Off,
                },
                prefs: DevicePrefs {
                    enabled: on,
                    zones: [(
                        "fans".to_string(),
                        ZonePrefs { reversed: true, ..Default::default() },
                    )]
                    .into(),
                    ..Default::default()
                },
                writes: if on { 1284 } else { 0 },
                only: None,
                testing: None,
                info: d.info,
            }
        })
        .collect();
    let (library, _) = Library::load(std::path::Path::new("does-not-exist"));
    s.effects = library
        .effects()
        .iter()
        .map(|e| EffectEntry { id: e.id.clone(), built_in: true, document: e.document.clone() })
        .collect();
    s.draw_swatches();
    s.load_preview();
    s.go(page);
    s.preview.set_size(1032.0, 212.0);
    s.preview.draw_at(1.2);
}
