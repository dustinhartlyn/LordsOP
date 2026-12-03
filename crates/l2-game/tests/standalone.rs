use std::path::PathBuf;

use l2_game::{
    input::Event,
    screen::{Ctx, Screen, ScreenId, Transition},
    screens::setup::{
        SetupPage, SetupScreen, ALL_FEWER, ALL_MORE, COUNT_PITCH, COUNT_X, COUNT_Y0, ONE_FEWER,
        ONE_MORE,
    },
    Assets, Game,
};
use l2_mods::Platform;
use l2_view::Canvas;

#[test]
fn standalone_uses_native_art_only_with_zero_legacy_pl8_fallbacks() {
    let platform = Platform::builder().build().unwrap();
    let assets = Assets::load_original(&platform.vfs).unwrap();
    assert!(assets.is_original());
    assert!(assets.has_native_art());
    assert!(assets.shell.has_artwork());
    assert!(assets.shell.missing_fonts().is_empty());
    // Zero legacy indexed .pl8 artwork sheets are bundled in standalone mode.
    assert!(assets.battle.is_none(), "legacy indexed battle sheets must be deleted");
    assert!(assets.chrome.is_none(), "legacy indexed chrome sheets must be deleted");
    assert!(assets.village.is_none(), "legacy indexed village sheets must be deleted");
    // Pure non-artwork simulation layouts and hit-test grids remain intact.
    assert!(l2_game::castle::sheet(3).is_some(), "a stone siege needs a bundled layout");
    assert!(assets.shell.has_merchant_grid(), "merchant hit grid must remain intact");
    assert!(assets.shell.has_armoury_grid(), "armoury hit grid must remain intact");
}

fn render_rgba(screen: &mut SetupScreen, game: &mut Game, assets: &Assets) -> (usize, usize, Vec<u8>) {
    let mut canvas = Canvas::new(640, 480);
    canvas.enable_sharp();
    canvas.enable_detail();
    let ctx = Ctx { game, assets };
    screen.draw(&ctx, &mut canvas);
    let scale = l2_view::detail::SCALE;
    let w = 640 * scale;
    let h = 480 * scale;
    let mut rgba = vec![0u8; w * h * 4];
    let pal = screen
        .palette()
        .and_then(|name| assets.shell.palette(name))
        .unwrap_or(&assets.palette);
    canvas.to_rgba_at(pal, scale, &mut rgba);
    (w, h, rgba)
}

fn dump_rgba_ppm(w: usize, h: usize, rgba: &[u8], dir: &str, name: &str) {
    let mut path = PathBuf::from(dir);
    std::fs::create_dir_all(&path).unwrap();
    path.push(format!("{name}.ppm"));
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    out.reserve(w * h * 3);
    for px in rgba.chunks_exact(4) {
        out.extend_from_slice(&px[..3]);
    }
    std::fs::write(path, out).unwrap();
}

fn preview_hash(w: usize, rgba: &[u8]) -> u64 {
    let scale = l2_view::detail::SCALE;
    let mut h: u64 = 0xcbf29ce484222325;
    for y in (98 * scale..250 * scale).step_by(3) {
        for x in (28 * scale..418 * scale).step_by(3) {
            let i = (y * w + x) * 4;
            for &b in &rgba[i..i + 3] {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x100000001b3);
            }
        }
    }
    h
}

fn press_and_release(
    screen: &mut SetupScreen,
    game: &mut Game,
    assets: &Assets,
    x: i32,
    y: i32,
) -> Transition {
    let mut ctx = Ctx { game, assets };
    let t1 = screen.handle(Event::Click { x, y }, &mut ctx);
    let _ = screen.update(&mut ctx);
    let _ = screen.handle(Event::Release { x, y }, &mut ctx);
    t1
}

#[test]
fn skirmish_menu_previews_five_castle_tiers_role_swap_and_armies_editor_without_freeze() {
    let platform = Platform::builder().build().unwrap();
    let assets = Assets::load_original(&platform.vfs).unwrap();
    let mut game = Game::new(1);
    let mut screen = SetupScreen::new(SetupPage::Skirmish);
    {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        screen.update(&mut ctx);
    }

    let dump_dir = std::env::var("L2_DUMP_SKIRMISH").ok();

    // 1. Field battle main screen + live preview
    let (w, h, field0) = render_rgba(&mut screen, &mut game, &assets);
    if let Some(dir) = &dump_dir {
        dump_rgba_ppm(w, h, &field0, dir, "skirmish_field");
    }
    let h_field0 = preview_hash(w, &field0);

    // Pick another field battle row and verify the live preview updates
    press_and_release(&mut screen, &mut game, &assets, 520, 185 + 2 * 16 + 7);
    let (w, _, field2) = render_rgba(&mut screen, &mut game, &assets);
    assert_ne!(
        h_field0,
        preview_hash(w, &field2),
        "selecting a different field map must change the live preview"
    );

    // 2. Click Sieges category via its full-width label bar (x=540, y=305)
    press_and_release(&mut screen, &mut game, &assets, 540, 305);
    assert_eq!(screen.skirmish().kind, 2, "Sieges category selected");

    let expected_castles = [
        ("Wooden Palisade", "skirmish_siege_0_palisade"),
        ("Motte & Bailey", "skirmish_siege_1_motte"),
        ("Stone Keep", "skirmish_siege_2_keep"),
        ("Stone Castle", "skirmish_siege_3_castle"),
        ("Royal Castle", "skirmish_siege_4_royal"),
    ];
    let mut castle_hashes = Vec::new();
    for (row, (expected_name, dump_name)) in expected_castles.iter().enumerate() {
        press_and_release(&mut screen, &mut game, &assets, 520, 185 + row as i32 * 16 + 7);
        let ctx = Ctx { game: &mut game, assets: &assets };
        let text = screen.battle_text(&ctx, row);
        assert_eq!(text.name, *expected_name);
        assert_eq!(screen.skirmish().castle_level(), Some(row as u8));

        let (w, h, c) = render_rgba(&mut screen, &mut game, &assets);
        if let Some(dir) = &dump_dir {
            dump_rgba_ppm(w, h, &c, dir, dump_name);
        }
        castle_hashes.push(preview_hash(w, &c));
    }
    // Every castle tier must render a distinct map preview
    for i in 0..castle_hashes.len() {
        for j in (i + 1)..castle_hashes.len() {
            assert_ne!(
                castle_hashes[i], castle_hashes[j],
                "castle tiers {i} and {j} must have distinct previews"
            );
        }
    }

    // 3. Test Defender <-> Attacker swap on Stone Castle (row 3) via center Swap Side button
    press_and_release(&mut screen, &mut game, &assets, 520, 185 + 3 * 16 + 7);
    assert!(screen.skirmish().local_defends, "starts as Defender");
    let (w, _, before_buf) = render_rgba(&mut screen, &mut game, &assets);
    let before_swap = preview_hash(w, &before_buf);
    press_and_release(&mut screen, &mut game, &assets, 223, 284);
    assert!(!screen.skirmish().local_defends, "swapped to Attacker");
    let (w, h, after_swap_canvas) = render_rgba(&mut screen, &mut game, &assets);
    assert_ne!(
        before_swap,
        preview_hash(w, &after_swap_canvas),
        "swapping Defender/Attacker must update deployment markers in preview"
    );
    if let Some(dir) = &dump_dir {
        dump_rgba_ppm(w, h, &after_swap_canvas, dir, "skirmish_siege_3_castle_atk");
    }

    // Verify Fight launches a siege battle with the player attacking (SIDE_B)
    let t = press_and_release(&mut screen, &mut game, &assets, 488, 442);
    assert_eq!(t, Transition::Push(ScreenId::Battlefield));
    let b = game.battle.as_ref().expect("siege battle launched");
    assert_eq!(b.castle_level, Some(3));
    let attackers: Vec<_> = b
        .runner
        .sim
        .figures
        .iter()
        .filter(|f| f.is_alive() && f.side == l2_sim::SIDE_B)
        .collect();
    assert!(!attackers.is_empty());
    assert!(
        attackers.iter().all(|f| f.owner == game.player),
        "when player chooses Attacker, player owns the besieging force"
    );
    game.battle = None;

    // 4. Open Armies customizer (middle button at x=547, y=442) in Siege mode (54 widgets > 32!)
    press_and_release(&mut screen, &mut game, &assets, 547, 442);
    assert!(screen.skirmish().custom, "Armies editor opened");
    if let Some(dir) = &dump_dir {
        let (w, h, c) = render_rgba(&mut screen, &mut game, &assets);
        dump_rgba_ppm(w, h, &c, dir, "skirmish_armies_siege_atk");
    }

    // Exercise EVERY single count button across all 11 siege rows (44 widgets!) + difficulty + swap
    // via full Click -> Update (hold repeat) -> Release cycles to verify zero panic or freeze.
    for row in 0..11usize {
        let y = COUNT_Y0 + row as i32 * COUNT_PITCH + 8;
        for col in [ONE_FEWER, ONE_MORE, ALL_MORE, ALL_FEWER] {
            let x = COUNT_X[col] + 8;
            press_and_release(&mut screen, &mut game, &assets, x, y);
        }
    }
    // Swap Defender/Attacker inside Armies editor (widget index past 50!)
    press_and_release(&mut screen, &mut game, &assets, 339, 430);
    assert!(screen.skirmish().local_defends, "swapped back to Defender inside Armies editor");
    // Sell one knight (row 6) and buy peasants (row 0) so spare points > 0 shows cleanly
    press_and_release(&mut screen, &mut game, &assets, COUNT_X[ONE_FEWER] + 8, COUNT_Y0 + 6 * COUNT_PITCH + 8);
    press_and_release(&mut screen, &mut game, &assets, COUNT_X[ONE_MORE] + 8, COUNT_Y0 + 8);
    assert!(screen.skirmish().spare_strength(screen.troops()) > 0);
    // Click Your Tier & Foe Tier difficulty buttons (widgets past index 48!)
    press_and_release(&mut screen, &mut game, &assets, 339, 226);
    assert_eq!(screen.skirmish().difficulty[0], 3);
    press_and_release(&mut screen, &mut game, &assets, 339, 350);
    assert_eq!(screen.skirmish().difficulty[1], 3);
    // Re-sell one knight so screenshot displays nonzero spare points
    press_and_release(&mut screen, &mut game, &assets, COUNT_X[ONE_FEWER] + 8, COUNT_Y0 + 6 * COUNT_PITCH + 8);

    if let Some(dir) = &dump_dir {
        let (w, h, c) = render_rgba(&mut screen, &mut game, &assets);
        dump_rgba_ppm(w, h, &c, dir, "skirmish_armies_siege_def");
    }

    // Switch to Field battles while in Armies editor and dump screenshot
    press_and_release(&mut screen, &mut game, &assets, 540, 336);
    assert_eq!(screen.skirmish().kind, 0);
    if let Some(dir) = &dump_dir {
        let (w, h, c) = render_rgba(&mut screen, &mut game, &assets);
        dump_rgba_ppm(w, h, &c, dir, "skirmish_armies_field");
    }
}
