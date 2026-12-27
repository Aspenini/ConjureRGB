//! The window, driven as a user would, without a screen or an engine.

use crate::demo::fill;
use crate::link::News;
use crate::state::{Page, State};
use crate::views;
use rgb_core::Support;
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
    let (x, y) = (x + w / 2.0, y + h / 2.0);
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
fn a_color_can_be_picked_added_and_removed() {
    let mut window = open(Page::Lighting);
    click(&mut window, "Color 2");
    assert!(is_shown(&window, "picker"));
    let state = &mut window.state;
    state.pick(rune_kit::Hsv::from_color(rune::Color::srgb(0x00ff00)));
    assert_eq!(state.stops("colors")[1].color.to_string(), "#00ff00");
    state.insert_stop("colors", 1);
    assert_eq!(state.stops("colors").len(), 5);
    state.remove_stop("colors", 2);
    state.remove_stop("colors", 0);
    assert_eq!(state.stops("colors")[0].color.to_string(), "#00ff00");
    assert!(state.is_customized());

    let (_, exported) = state.export().unwrap();
    let exported = rexf::Document::from_json(&exported).unwrap();
    assert_eq!(exported.metadata.id, None, "a changed effect is a different effect");
    assert_eq!(exported.parameters[0].default_value(), rexf::Value::Stops(state.stops("colors")));

    state.reset_parameters();
    assert!(!state.is_customized());
    assert!(state.export().unwrap().1.contains("org.conjurergb.neon-shift"));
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
