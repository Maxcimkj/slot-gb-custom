mod common;

use slot::app::{App, Phase};
use slot_gfx::{Canvas, Draw};
use slot_input::Action;
use slot_store::{Cart, Platform};

fn app_with_carts(stems: &[&str], panel: (u32, u32)) -> App {
    let mut a = App::new(
        stems
            .iter()
            .map(|stem| Cart {
                platform: Platform::Gba,
                stem: (*stem).to_string(),
                rom: format!("Games/GBA/{stem}.gba").into(),
                label: None,
                code: String::new(),
                shell: None,
                title: stem.to_uppercase(),
                tags: Vec::new(),
            })
            .collect(),
    );
    a.set_panel(panel);
    a
}

fn tick(a: &mut App) {
    a.update(1.0 / 60.0);
}

fn playing(panel: (u32, u32)) -> App {
    let mut a = app_with_carts(&["Emerald", "Zzz"], panel);
    a.apply(Action::Insert);
    a.on_core_ready();
    for _ in 0..120 {
        tick(&mut a);
    }
    a
}

#[test]
fn every_screen_is_the_framed_canvas_on_a_720_panel() {
    let mut a = app_with_carts(&["Emerald", "Zzz"], (720, 480));
    assert_eq!(a.canvas(), Canvas::FRAMED);
    a.apply(Action::QuickMenu);
    assert_eq!(a.canvas(), Canvas::FRAMED);
    let mut a = playing((720, 480));
    assert_eq!(a.canvas(), Canvas::FRAMED);
    a.apply(Action::QuickMenu);
    for _ in 0..30 {
        tick(&mut a);
    }
    assert_eq!(
        a.canvas(),
        Canvas::FRAMED,
        "the in-game menu on a 720 panel"
    );
}

#[test]
fn the_shelf_still_shows_behind_the_power_on_on_a_720_panel() {
    let mut a = app_with_carts(&["Emerald", "Zzz"], (720, 480));
    a.set_ground(slot_gfx::TexId::from_raw(900));
    a.apply(Action::Insert);
    a.on_core_ready();
    while !matches!(a.phase(), Phase::Playing { .. }) {
        tick(&mut a);
    }
    tick(&mut a);
    let mut out = Vec::new();
    a.draw(&mut out);
    assert!(
        out.iter()
            .any(|d| matches!(d, Draw::Part { tex, .. } if *tex == slot_gfx::TexId::from_raw(900))),
        "the 720 power-on lost the wallpaper behind it"
    );
}

fn plates(out: &[Draw]) -> Vec<(f32, f32)> {
    out.iter()
        .filter_map(|d| match *d {
            Draw::Rect { x, y, w, h, .. } if x == 0.0 && h == slot_ui::PLATE_H => Some((y, w)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_hud_spans_a_720_panel() {
    let mut a = playing((720, 480));
    a.apply(Action::BrightnessUp);
    let mut out = Vec::new();
    a.draw(&mut out);
    assert_eq!(plates(&out), vec![(0.0, Canvas::FRAMED.w)]);
}

#[test]
fn an_unlisted_canvas_gets_the_placeholder_not_a_stretched_bezel() {
    let a = playing((1000, 700));
    assert!(a.placeholder_bezel().is_some());
    assert_eq!(a.bezel_art(), None);
    assert!(playing((720, 480)).placeholder_bezel().is_none());
}
