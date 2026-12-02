mod common;

use common::{tmp_root_with_carts, tmp_root_with_gb_carts, StubSnapshot};
use slot::app::{App, Phase};
use slot_store::{write_slot_state, BezelPick, Platform, SlotState};
use tempfile::TempDir;

fn playing(platform: Platform, files: &[&str]) -> (TempDir, App) {
    let d = match platform {
        Platform::Gb => tmp_root_with_gb_carts(&["Game", "Zzz"]),
        _ => tmp_root_with_carts(&["Game", "Zzz"]),
    };
    for f in files {
        let path = d.path().join(f);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&path).unwrap();
        let mut e = png::Encoder::new(std::io::BufWriter::new(file), 720, 480);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()
            .unwrap()
            .write_image_data(&vec![0u8; 720 * 480 * 4])
            .unwrap();
    }
    write_slot_state(
        d.path(),
        &SlotState {
            cart: Some("Game".into()),
            cart_platform: Some(platform),
            clock_set: true,
            ..SlotState::default()
        },
    )
    .unwrap();
    let mut a = App::boot(d.path());
    a.set_panel((720, 480));
    a.set_snapshot(StubSnapshot::boxed());
    a.on_core_ready();
    for _ in 0..120 {
        a.update(1.0 / 60.0);
    }
    assert!(
        matches!(a.phase(), Phase::Playing { .. }),
        "{:?}",
        a.phase()
    );
    (d, a)
}

#[test]
fn the_platform_file_is_the_overlay() {
    let (_d, a) = playing(Platform::Gba, &["Overlays/GBA.png"]);
    let entry = a.resolved_overlay(Platform::Gba).expect("no overlay");
    assert_eq!(entry.both.as_deref(), Some("GBA.png"));
}

#[test]
fn no_file_no_overlay_on_gba() {
    let (_d, a) = playing(Platform::Gba, &[]);
    assert!(a.resolved_overlay(Platform::Gba).is_none());
    assert_eq!(a.resolved_bezel(Platform::Gba), BezelPick::None);
}

#[test]
fn gb_keeps_its_built_in_frame_without_a_file() {
    let (_d, a) = playing(Platform::Gb, &[]);
    assert!(a.resolved_overlay(Platform::Gb).is_none());
    assert_eq!(a.resolved_bezel(Platform::Gb), BezelPick::Default);
}

#[test]
fn a_file_replaces_the_built_in_frame() {
    let (_d, a) = playing(Platform::Gb, &["Overlays/GB.png"]);
    assert!(a.resolved_overlay(Platform::Gb).is_some());
    assert_eq!(a.resolved_bezel(Platform::Gb), BezelPick::None);
}

#[test]
fn old_subfolders_are_ignored() {
    let (_d, a) = playing(Platform::Gb, &["Overlays/GB/foo.png", "Bezels/GB/bar.png"]);
    assert!(a.resolved_overlay(Platform::Gb).is_none());
    assert_eq!(a.resolved_bezel(Platform::Gb), BezelPick::Default);
}

#[test]
fn the_card_is_asked_for_the_overlay_at_most_once_a_second() {
    let (d, a) = playing(Platform::Gba, &[]);
    assert!(a.resolved_overlay(Platform::Gba).is_none());
    std::fs::create_dir_all(d.path().join("Overlays")).unwrap();
    std::fs::write(d.path().join("Overlays/GBA.png"), b"png").unwrap();
    assert!(
        a.resolved_overlay(Platform::Gba).is_none(),
        "the card was asked again within the second"
    );
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    assert!(
        a.resolved_overlay(Platform::Gba).is_some(),
        "a new overlay file was never seen"
    );
}
