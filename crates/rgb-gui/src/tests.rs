//! The window, driven as a user would, without a screen or an engine.

use crate::demo::{edit, fill, follow};
use crate::editor::{Kind, stops};
use crate::link::News;
use crate::state::{Colors, Page, State};
use crate::views;
use rgb_core::config::Playback;
use rgb_core::ipc::{DeviceState, LightingChange, TestColor};
use rgb_core::{Listen, Live, SoundApp, Support};
use rune::{Env, Runtime, Tx};

type Window = Runtime<State>;

const MOUSE: &str = "mock:mouse";
const BOARD: &str = "mock:motherboard";

fn open(page: Page) -> Window {
    let mut state = State::default();
    fill(&mut state, page);
    let env = Env { system_dark: true, scale: 1.0 };
    let mut window = Runtime::new(state, views::view, (1080.0, 2400.0), env);
    settle(&mut window);
    window
}

fn colors() -> Colors {
    Colors::Parameter("colors".into())
}

/// Rebuilds the view, as the tests also change the state directly, and lets animations end.
fn settle(window: &mut Window) {
    window.invalidate();
    (0..4).for_each(|_| {
        window.frame(0.5);
    });
}

fn rect(window: &Window, key: &str) -> [f32; 4] {
    let elements = window.elements();
    let found = elements.iter().find(|e| e.key.as_deref() == Some(key));
    found.unwrap_or_else(|| panic!("{key} is not shown")).rect
}

fn is_shown(window: &Window, key: &str) -> bool {
    window.elements().iter().any(|e| e.key.as_deref() == Some(key))
}

fn click(window: &mut Window, key: &str) {
    let [x, y, w, h] = rect(window, key);
    click_at(window, x + w / 2.0, y + h / 2.0);
}

/// Picks from the menu `key`, whose rows have no keys but all have the same height.
fn choose(window: &mut Window, key: &str, row: usize, rows: usize) {
    click(window, &format!("{key}-trigger"));
    let [x, y, w, h] = rect(window, &format!("{key}-scroll-area"));
    click_at(window, x + w / 2.0, y + h * (row as f32 + 0.5) / rows as f32);
    assert_eq!(window.state.open, None, "a row was picked");
}

fn click_at(window: &mut Window, x: f32, y: f32) {
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(window);
}

#[test]
fn tabs_lead_to_their_pages() {
    let mut window = open(Page::Lighting);
    for (tab, page) in [("Devices", "devices"), ("Settings", "settings"), ("Lighting", "lighting")]
    {
        click(&mut window, tab);
        assert!(is_shown(&window, page), "{tab}");
    }
}

#[test]
fn picking_an_effect_and_pausing_change_the_lighting() {
    let mut window = open(Page::Lighting);
    click(&mut window, "org.conjurergb.wave");
    assert_eq!(window.state.status.lighting.effect, "org.conjurergb.wave");
    click(&mut window, "play");
    assert!(window.state.status.lighting.paused);
    click(&mut window, "play");
    assert!(!window.state.status.lighting.paused);
}

#[test]
fn music_can_use_the_album_cover() {
    let mut window = open(Page::Lighting);
    window.state.status.lighting.effect = "org.conjurergb.music".into();
    follow(&mut window.state, Live::default());
    let about = |window: &mut Window, source: &str| {
        window.state.set_parameter("source", Some(rexf::Value::Text(source.into())));
        settle(window);
        assert!(is_shown(window, "parameter-colors"), "your colors stay yours to choose");
        assert!(is_shown(window, "following"));
        views::lighting::following(&window.state).unwrap()
    };
    assert!(!about(&mut window, "own").contains("cover"));
    assert!(about(&mut window, "cover").contains("your colors are used"));
    let cover = vec![rgb_core::Rgb::new(255, 0, 0); 3];
    follow(&mut window.state, Live { cover, ..Default::default() });
    assert!(about(&mut window, "cover").contains("from the album cover"));

    window.state.status.lighting.effect = "org.conjurergb.screen".into();
    settle(&mut window);
    assert!(views::lighting::following(&window.state).unwrap().contains("main screen"));
    assert!(is_shown(&window, "parameter-layout") && !is_shown(&window, "parameter-across"));
}

#[test]
fn a_color_can_be_picked_added_and_removed() {
    let mut window = open(Page::Lighting);
    click(&mut window, "Color 2");
    assert!(is_shown(&window, "picker"));
    let state = &mut window.state;
    state.pick(rune_kit::Hsv::from_color(rune::Color::srgb(0x00ff00)));
    assert_eq!(state.stops(&colors())[1].color.to_string(), "#00ff00");
    state.insert_stop(&colors(), 1);
    assert_eq!(state.stops(&colors()).len(), 5);
    state.remove_stop(&colors(), 2);
    state.remove_stop(&colors(), 0);
    assert_eq!(state.stops(&colors())[0].color.to_string(), "#00ff00");
    assert!(state.is_customized());

    let (_, exported) = state.export().unwrap();
    let exported = rexf::Document::from_json(&exported).unwrap();
    assert_eq!(exported.metadata.id, None, "a changed effect is a different effect");
    assert_eq!(exported.parameters[0].default_value(), rexf::Value::Stops(state.stops(&colors())));

    state.reset_effect();
    assert!(!state.is_customized());
    assert!(state.export().unwrap().1.contains("org.conjurergb.neon-shift"));
}

#[test]
fn a_picture_gives_an_effect_its_colors() {
    let mut window = open(Page::Lighting);
    assert!(is_shown(&window, "from-picture"));
    let colors = |hex: [&str; 2]| hex.map(|c| c.parse::<rexf::Color>().unwrap()).to_vec();
    let hear = |window: &mut Window, effect: &str, colors| {
        let news = News::Picture { effect: effect.into(), target: self::colors(), colors };
        window.state.hear(news, &mut Tx::default());
        settle(window);
    };
    let shown = |w: &Window| -> Vec<String> {
        w.state.stops(&self::colors()).iter().map(|s| s.color.to_string()).collect()
    };
    hear(&mut window, "org.conjurergb.neon-shift", Ok(colors(["#ff0000", "#0000ff"])));
    assert_eq!(shown(&window), ["#ff0000", "#0000ff"]);
    hear(&mut window, "org.conjurergb.wave", Ok(colors(["#00ff00", "#ffff00"])));
    assert_eq!(shown(&window), ["#ff0000", "#0000ff"], "it was for another effect");
    hear(&mut window, "org.conjurergb.neon-shift", Err("it is gone".into()));
    assert_eq!(shown(&window), ["#ff0000", "#0000ff"]);
    assert!(window.state.notice.as_ref().is_some_and(|n| n.bad && n.text.contains("it is gone")));

    // An effect with a single color has no list to fill.
    click(&mut window, "org.conjurergb.breathing");
    assert!(!is_shown(&window, "from-picture"));
    window.state.use_picture(std::path::Path::new("any.png"), None);
    assert_eq!(window.state.status.lighting.effect, "org.conjurergb.image");
}

#[test]
fn an_effect_is_built_from_layers() {
    let mut window = open(Page::Lighting);
    edit(&mut window.state);
    settle(&mut window);
    assert!(is_shown(&window, "layers") && !is_shown(&window, "effects"));
    let layers = |w: &Window| w.state.current().unwrap().document.layers.clone();
    let before = window.state.current().unwrap().document.clone();
    let count = layers(&window).len();

    click(&mut window, "add-Rings");
    assert_eq!(layers(&window).len(), count + 1);
    assert_eq!(Kind::of(&layers(&window)[count]), Kind::Rings);
    click(&mut window, "Color 1");
    window.state.pick(rune_kit::Hsv::from_color(rune::Color::srgb(0x00ff00)));
    let document = window.state.current().unwrap().document.clone();
    assert_eq!(stops(&document, count).unwrap()[0].color.to_string(), "#00ff00");
    window.state.insert_stop(&Colors::Layer(count), 0);
    settle(&mut window);
    assert!(is_shown(&window, "Color 3"));

    click(&mut window, "layer-down");
    assert_eq!(Kind::of(&layers(&window)[count - 1]), Kind::Rings);
    assert_eq!(window.state.editor.as_ref().unwrap().layer, count - 1, "it stays selected");
    click(&mut window, "hide-layer");
    assert_eq!(layers(&window)[count - 1].visible, rexf::Number::Constant(0.0));
    click(&mut window, "layer-duplicate");
    click(&mut window, "layer-remove");
    assert_eq!(layers(&window).len(), count + 1);
    while window.state.editor.as_ref().unwrap().can_undo() {
        click(&mut window, "undo");
    }
    assert_eq!(window.state.current().unwrap().document, before);

    window.state.editor.as_mut().unwrap().name = rune::TextEdit::new(" Night sky ");
    click(&mut window, "done");
    assert!(is_shown(&window, "effects") && window.state.editor.is_none());
    assert_eq!(window.state.current().unwrap().document.metadata.name, "Night sky");
}

#[test]
fn every_effect_can_be_opened_in_the_editor() {
    let mut window = open(Page::Lighting);
    let ids: Vec<String> = window.state.effects.iter().map(|e| e.id.clone()).collect();
    for id in ids {
        window.state.status.lighting.effect = id.clone();
        edit(&mut window.state);
        for layer in 0..window.state.current().unwrap().document.layers.len() {
            window.state.select_layer(layer);
            settle(&mut window);
            assert!(is_shown(&window, "strength-row") || is_shown(&window, "e-opacity"), "{id}");
        }
        assert!(!window.state.editor.as_ref().unwrap().can_undo(), "{id} was only looked at");
        window.state.stop_editing();
    }
}

#[test]
fn a_copy_is_edited_once_the_engine_has_it() {
    let mut window = open(Page::Lighting);
    let state = &mut window.state;
    let playback = Playback { speed: 2.0, brightness: 0.4, reverse: true };
    state.status.lighting.playback.insert("org.conjurergb.neon-shift".into(), playback);
    let green: rexf::Color = "#00ff00".parse().unwrap();
    state.set_stops(&colors(), vec![green.into(); 2]);
    state.edit_effect();
    assert!(state.editor.is_none());

    // What the engine then says, in the order it says it.
    let id = "user.fx-neon-shift-copy".to_string();
    let tx = &mut Tx::default();
    state.hear(News::Imported { effect: id.clone(), warnings: Vec::new() }, tx);
    let mut entry = state.current().unwrap().clone();
    (entry.id, entry.built_in) = (id.clone(), false);
    let mut effects = state.effects.clone();
    effects.push(entry);
    state.hear(News::Effects(effects.clone()), tx);
    let mut status = state.status.clone();
    status.revision += 1;
    status.lighting.effect = id.clone();
    state.hear(News::Status { status: Box::new(status.clone()), seen: u64::MAX }, tx);
    assert_eq!(state.editor.as_ref().map(|e| e.effect.as_str()), Some(id.as_str()));
    assert_eq!(state.status.lighting.now(), playback, "it plays as the one it was made from");

    // An older list does not take a change back, and another effect ends the editor.
    state.edit("length", |d| d.duration = 33.0);
    state.hear(News::Effects(effects), tx);
    assert_eq!(state.current().unwrap().document.duration, 33.0);
    status.revision += 1;
    status.lighting.effect = "org.conjurergb.wave".into();
    state.hear(News::Status { status: Box::new(status), seen: u64::MAX }, tx);
    assert!(state.editor.is_none());
}

#[test]
fn an_experimental_driver_starts_only_after_a_yes() {
    let mut window = open(Page::Devices);
    let on = |w: &Window, id: &str| w.state.device(id).unwrap().prefs.enabled;
    let board = window.state.device(BOARD).unwrap();
    assert!(matches!(board.info.support, Support::Experimental { .. }));

    window.state.toggle_device(BOARD);
    settle(&mut window);
    assert!(format!("{:?}", window.accessibility_tree()).contains("This driver is experimental"));
    assert!(!on(&window, BOARD));
    window.state.confirm = None;
    assert!(!on(&window, BOARD), "cancelled");

    window.state.toggle_device(BOARD);
    window.state.accept_experimental();
    assert!(on(&window, BOARD));
}

#[test]
fn the_switch_turns_a_device_off() {
    let mut window = open(Page::Devices);
    click(&mut window, &format!("on-{MOUSE}"));
    assert!(!window.state.device(MOUSE).unwrap().prefs.enabled);
}

#[test]
fn only_what_a_device_can_do_is_offered() {
    let mut window = open(Page::Devices);
    let offered = |w: &mut Window, id: &str| {
        w.state.select(id);
        w.state.open = Some(format!("Exit-{id}"));
        settle(w);
        let labels = w.accessibility_tree();
        w.state.open = None;
        format!("{labels:?}").contains("Release control")
    };
    assert!(offered(&mut window, MOUSE), "the mouse can be released");
    assert!(!offered(&mut window, "mock:gpu"), "the card cannot");
}

#[test]
fn an_old_answer_does_not_undo_a_newer_choice() {
    let mut window = open(Page::Devices);
    let before = window.state.status.clone();
    window.state.update_prefs(MOUSE, |p| p.brightness = 0.25);
    let late = News::Status { status: Box::new(before), seen: 0 };
    assert!(!window.state.hear(late, &mut Tx::default()));
    assert_eq!(window.state.device(MOUSE).unwrap().prefs.brightness, 0.25);
}

/// Turns the simulated motherboard on, as if the engine had started it.
fn open_board() -> Window {
    let mut window = open(Page::Devices);
    window.state.toggle_device(BOARD);
    window.state.accept_experimental();
    window.state.select(BOARD);
    window.state.status.devices.iter_mut().for_each(|d| d.state = DeviceState::Active);
    settle(&mut window);
    window
}

fn leds(window: &Window, zone: &str) -> Option<usize> {
    window.state.device(BOARD).unwrap().prefs.zones.get(zone).and_then(|z| z.leds)
}

#[test]
fn leds_are_set_one_at_a_time_within_the_limits() {
    let mut window = open_board();
    click(&mut window, "less-argb-2");
    assert_eq!(leds(&window, "argb-2").unwrap_or(0), 0, "never below none");
    (0..3).for_each(|_| click(&mut window, "more-argb-2"));
    click(&mut window, "less-argb-2");
    assert_eq!(leds(&window, "argb-2"), Some(2));
    window.state.set_leds(BOARD, "argb-2", 120);
    settle(&mut window);
    click(&mut window, "more-argb-2");
    assert_eq!(leds(&window, "argb-2"), Some(120), "never past the end");
}

#[test]
fn the_finder_counts_by_asking() {
    let mut window = open_board();
    let lit = |w: &Window| w.state.device(BOARD).unwrap().only.clone();
    click(&mut window, "find-argb-2");
    for _ in 0..20 {
        let Some(led) = lit(&window) else { break };
        assert_eq!(led.zone, "argb-2");
        click(&mut window, if led.index < 12 { "finder-yes" } else { "finder-no" });
    }
    assert_eq!(leds(&window, "argb-2"), Some(12));
    assert!(window.state.finder.is_none() && !is_shown(&window, "finder"));
}

#[test]
fn leaving_the_finder_brings_the_effect_back() {
    type Leave = fn(&mut Window);
    let ways: [(&str, Leave); 5] = [
        ("cancel", |w| click(w, "finder-cancel")),
        ("another page", |w| click(w, "Settings")),
        ("another device", |w| w.state.select(MOUSE)),
        ("off", |w| w.state.toggle_device(BOARD)),
        ("closing", |w| w.state.close()),
    ];
    for (way, leave) in ways {
        let mut window = open_board();
        let before = leds(&window, "argb-1");
        click(&mut window, "find-argb-1");
        assert!(is_shown(&window, "finder"));
        leave(&mut window);
        assert!(window.state.finder.is_none(), "{way}");
        assert_eq!(window.state.device(BOARD).unwrap().only, None, "{way}");
        assert_eq!(leds(&window, "argb-1"), before, "{way}");
    }
}

#[test]
fn the_finder_closes_when_the_engine_ends_it() {
    let mut window = open_board();
    click(&mut window, "find-argb-1");
    let mut status = window.state.status.clone();
    status.devices.iter_mut().for_each(|d| d.only = None);
    let news = News::Status { status: Box::new(status), seen: u64::MAX };
    assert!(window.state.hear(news, &mut Tx::default()), "the window is redrawn");
    assert!(window.state.finder.is_none());
}

#[test]
fn a_header_that_is_off_hides_its_led_controls() {
    let mut window = open_board();
    let controls = ["leds-argb-1", "less-argb-1", "more-argb-1", "find-argb-1"];
    let shown = |w: &Window| controls.map(|c| is_shown(w, c));
    assert_eq!(shown(&window), [true; 4]);
    window.state.set_leds(BOARD, "argb-1", 12);
    settle(&mut window);
    click(&mut window, "find-argb-1");
    click(&mut window, "zone-argb-1");
    assert_eq!(shown(&window), [false; 4]);
    assert!(!is_shown(&window, "finder") && window.state.finder.is_none(), "the search ends");
    assert!(is_shown(&window, "find-argb-2"), "other headers keep theirs");
    click(&mut window, "zone-argb-1");
    assert_eq!(shown(&window), [true; 4]);
    assert_eq!(leds(&window, "argb-1"), Some(12), "the number is kept");
}

#[test]
fn what_a_reading_sets_is_shown_but_not_offered() {
    let mut window = open(Page::Lighting);
    click(&mut window, "org.conjurergb.gpu-temperature");
    assert!(is_shown(&window, "parameter-hot") && !is_shown(&window, "parameter-heat"));
    let says = |w: &Window, text: &str| format!("{:?}", w.accessibility_tree()).contains(text);
    assert!(says(&window, "Turn on a device to see it move"));
    follow(&mut window.state, Live { gpu_temperature: Some(66.4), ..Default::default() });
    settle(&mut window);
    assert!(says(&window, "66 °C"));

    // A new degree is worth redrawing the window for; less is not.
    let mut news = |celsius| {
        let mut status = window.state.status.clone();
        status.live = Some(Live { gpu_temperature: Some(celsius), ..Default::default() });
        let news = News::Status { status: Box::new(status), seen: u64::MAX };
        window.state.hear(news, &mut Tx::default())
    };
    assert_eq!([news(66.3), news(67.0), news(67.1)], [false, true, false]);

    click(&mut window, "org.conjurergb.music");
    follow(&mut window.state, Live { problem: Some("No sound output.".into()), ..Live::default() });
    settle(&mut window);
    assert!(says(&window, "No sound output."));
    click(&mut window, "org.conjurergb.static");
    assert!(!is_shown(&window, "following"));
}

#[test]
fn one_app_can_be_chosen_and_stays_listed_while_closed() {
    let mut window = open(Page::Lighting);
    assert!(!is_shown(&window, "listen-trigger"), "only for effects that hear");
    click(&mut window, "org.conjurergb.music");
    let player = SoundApp { file: "player.exe".into(), name: "Player".into() };
    window.state.hear(News::SoundApps(vec![player.clone()]), &mut Tx::default());
    choose(&mut window, "listen", 1, 2);
    let app = Listen::App(player);
    assert_eq!(window.state.status.lighting.listen, app);
    window.state.hear(News::SoundApps(Vec::new()), &mut Tx::default());
    settle(&mut window);
    choose(&mut window, "listen", 1, 2);
    assert_eq!(window.state.status.lighting.listen, app, "it is closed, but still offered");
    choose(&mut window, "listen", 0, 2);
    assert_eq!(window.state.status.lighting.listen, Listen::Everything);
}

#[test]
fn speed_brightness_and_direction_belong_to_one_effect() {
    let mut window = open(Page::Lighting);
    click(&mut window, "org.conjurergb.wave");
    assert!(!is_shown(&window, "reset"));
    click(&mut window, "reverse");
    window.state.change(LightingChange {
        speed: Some(2.0),
        brightness: Some(0.3),
        ..Default::default()
    });
    let own = Playback { speed: 2.0, brightness: 0.3, reverse: true };
    assert_eq!(window.state.status.lighting.now(), own);
    click(&mut window, "org.conjurergb.rainbow");
    assert_eq!(window.state.status.lighting.now(), Playback::default());
    assert!(!is_shown(&window, "reset"));
    click(&mut window, "org.conjurergb.wave");
    assert_eq!(window.state.status.lighting.now(), own);
    click(&mut window, "reset");
    assert_eq!(window.state.status.lighting.now(), Playback::default());
}

#[test]
fn the_color_test_is_shown_and_ends_when_left() {
    type Leave = fn(&mut Window);
    let ways: [(&str, Leave); 5] = [
        ("done", |w| click(w, "test-done")),
        ("another page", |w| click(w, "Settings")),
        ("another device", |w| w.state.select(MOUSE)),
        ("off", |w| w.state.toggle_device(BOARD)),
        ("closing", |w| w.state.close()),
    ];
    for (way, leave) in ways {
        let mut window = open_board();
        let testing = |w: &Window| w.state.device(BOARD).unwrap().testing;
        click(&mut window, "find-argb-1");
        click(&mut window, "test-colors");
        assert_eq!(testing(&window), Some(TestColor::Red));
        assert!(is_shown(&window, "color-test") && !is_shown(&window, "finder"));
        window.state.update_prefs(BOARD, |p| p.gamma = 2.2);
        assert_eq!(testing(&window), Some(TestColor::Red), "it can be tuned meanwhile");
        leave(&mut window);
        assert_eq!(testing(&window), None, "{way}");
    }
}

#[test]
fn profiles_are_offered_once_there_are_several() {
    let mut window = open(Page::Settings);
    assert!(!is_shown(&window, "profile-trigger"));
    click(&mut window, "new-profile");
    assert!(is_shown(&window, "profile-name"));
    click(&mut window, "save-profile");
    assert!(window.state.naming.is_some(), "a name is needed");
    window.state.naming.as_mut().unwrap().text = rune::TextEdit::new(" Night ");
    settle(&mut window);
    click(&mut window, "save-profile");
    assert!(window.state.naming.is_none());

    // The engine answers with the new list.
    let mut status = window.state.status.clone();
    status.profiles = vec!["Default".into(), "Night".into()];
    status.profile = "Night".into();
    status.revision += 1;
    let news = News::Status { status: Box::new(status), seen: u64::MAX };
    assert!(window.state.hear(news, &mut Tx::default()));
    settle(&mut window);
    assert!(is_shown(&window, "profile-trigger"));
    assert!(is_shown(&window, "use-profile-Default") && !is_shown(&window, "use-profile-Night"));
    click(&mut window, "delete-profile-Default");
    assert_eq!(window.state.deleting_profile.as_deref(), Some("Default"));
    window.state.delete_profile();
    settle(&mut window);
    choose(&mut window, "profile", 0, 2);
}
