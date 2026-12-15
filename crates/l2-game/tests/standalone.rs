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

/// Hash the 1:1 square live map preview inside `(255, 24, 168, 168)`.
fn preview_hash(w: usize, rgba: &[u8]) -> u64 {
    let scale = l2_view::detail::SCALE;
    let mut h: u64 = 0xcbf29ce484222325;
    for y in (26 * scale..190 * scale).step_by(3) {
        for x in (257 * scale..421 * scale).step_by(3) {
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

    // Native Skirmish opens directly into the single unified army+map editor screen.
    assert!(screen.skirmish().custom, "native Skirmish opens directly in unified editor mode");

    // Verify visual left-to-right button order: [<<] [-]  [+] [>>]
    assert!(COUNT_X[ALL_FEWER] < COUNT_X[ONE_FEWER]);
    assert!(COUNT_X[ONE_FEWER] < COUNT_X[ONE_MORE]);
    assert!(COUNT_X[ONE_MORE] < COUNT_X[ALL_MORE]);

    let dump_dir = std::env::var("L2_DUMP_SKIRMISH").ok();

    // 1. Field battle unified screen + 1:1 square live preview
    let (w, h, field0) = render_rgba(&mut screen, &mut game, &assets);
    if let Some(dir) = &dump_dir {
        dump_rgba_ppm(w, h, &field0, dir, "skirmish_field");
    }
    let h_field0 = preview_hash(w, &field0);

    // Pick another field battle row and verify the square live preview updates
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
    for i in 0..castle_hashes.len() {
        for j in (i + 1)..castle_hashes.len() {
            assert_ne!(
                castle_hashes[i], castle_hashes[j],
                "castle tiers {i} and {j} must have distinct previews"
            );
        }
    }

    // Verify castle siege attacker multiplier: Royal Castle (row 4) starts with attacker ~2.3x
    // defender points to offset the fortress advantage, giving a balanced "Fair" difficulty rating!
    {
        let (mine, theirs) = screen.skirmish().fill_armies(screen.troops());
        let (att_pts, def_pts) = if screen.skirmish().local_defends {
            (theirs.strength, mine.strength)
        } else {
            (mine.strength, theirs.strength)
        };
        assert!(
            att_pts * 100 >= def_pts * 200,
            "Royal Castle attacker ({att_pts} pts) must have >= 2.0x defender ({def_pts} pts)!"
        );
        let rating = screen.skirmish().difficulty_rating(screen.troops());
        assert_eq!(rating.label, "Fair", "default Royal Castle siege should start Fair, got {rating:?}");
    }

    // 3. Test inline Defender <-> Attacker swap button on player's tile (x=360, y=260) on Stone Castle
    press_and_release(&mut screen, &mut game, &assets, 520, 185 + 3 * 16 + 7);
    assert!(screen.skirmish().local_defends, "starts as Defender");
    let (w, _, before_buf) = render_rgba(&mut screen, &mut game, &assets);
    let before_swap = preview_hash(w, &before_buf);
    press_and_release(&mut screen, &mut game, &assets, 360, 260);
    assert!(!screen.skirmish().local_defends, "swapped to Attacker via inline role button");
    // 3b. Click Skirmish AI Skill toggle button (464..618, 138..162) to verify cycling
    //     Standard -> Hard -> Expert -> Easy -> Standard -> Expert and propagation into BattleRunner!
    assert_eq!(screen.skirmish().ai_difficulty, l2_sim::AiDifficulty::Standard);
    press_and_release(&mut screen, &mut game, &assets, 540, 149);
    assert_eq!(screen.skirmish().ai_difficulty, l2_sim::AiDifficulty::Hard);
    press_and_release(&mut screen, &mut game, &assets, 540, 149);
    assert_eq!(screen.skirmish().ai_difficulty, l2_sim::AiDifficulty::Expert);
    press_and_release(&mut screen, &mut game, &assets, 540, 149);
    assert_eq!(screen.skirmish().ai_difficulty, l2_sim::AiDifficulty::Easy);
    press_and_release(&mut screen, &mut game, &assets, 540, 149);
    assert_eq!(screen.skirmish().ai_difficulty, l2_sim::AiDifficulty::Standard);
    press_and_release(&mut screen, &mut game, &assets, 540, 149);
    press_and_release(&mut screen, &mut game, &assets, 540, 149);
    assert_eq!(screen.skirmish().ai_difficulty, l2_sim::AiDifficulty::Expert);

    let (w, h, after_swap_canvas) = render_rgba(&mut screen, &mut game, &assets);
    assert_ne!(
        before_swap,
        preview_hash(w, &after_swap_canvas),
        "swapping Defender/Attacker must update deployment markers in preview"
    );
    if let Some(dir) = &dump_dir {
        dump_rgba_ppm(w, h, &after_swap_canvas, dir, "skirmish_siege_3_castle_atk");
    }

    // Verify Fight button (x=500, y=442) launches a siege battle with the player attacking (SIDE_B)
    // AND carries the chosen AI Skill (`Expert`) into `BattleRunner`!
    let t = press_and_release(&mut screen, &mut game, &assets, 500, 442);
    assert_eq!(t, Transition::Push(ScreenId::Battlefield));
    let b = game.battle.as_ref().expect("siege battle launched");
    assert_eq!(b.castle_level, Some(3));
    assert_eq!(
        b.runner.ai_difficulty(),
        l2_sim::AiDifficulty::Expert,
        "launched Skirmish battle must use the chosen AI difficulty tier"
    );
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

    // 4. Exercise EVERY single [<<] [-] [+] [>>] button across all 11 siege rows (44 widgets!)
    // + inline swap + tier cycle buttons to verify zero panic or freeze.
    for row in 0..11usize {
        let y = COUNT_Y0 + row as i32 * COUNT_PITCH + 8;
        for col in [ALL_FEWER, ONE_FEWER, ONE_MORE, ALL_MORE] {
            let x = COUNT_X[col] + 8;
            press_and_release(&mut screen, &mut game, &assets, x, y);
        }
    }
    // Swap back to Defender via the opponent's inline role button (x=360, y=385)
    press_and_release(&mut screen, &mut game, &assets, 360, 385);
    assert!(screen.skirmish().local_defends, "swapped back to Defender");
    // Exercise per-player Points controls ([<<] [-] [+] [>>]) & live Calculated Difficulty Rating!
    let base_my_pts = screen.skirmish().budget_for(screen.troops(), 0);
    let base_foe_pts = screen.skirmish().budget_for(screen.troops(), 1);
    let base_odds = screen.skirmish().difficulty_rating(screen.troops()).odds_pct;
    // Boost Player 1 by +500 pts (x=412, y=315) -> odds rise!
    press_and_release(&mut screen, &mut game, &assets, 412, 315);
    let higher_my_pts = screen.skirmish().budget_for(screen.troops(), 0);
    assert!(higher_my_pts > base_my_pts, "Player 1 +500 button must raise points budget");
    assert!(
        screen.skirmish().difficulty_rating(screen.troops()).odds_pct > base_odds,
        "raising player points must increase calculated effective odds"
    );
    // Boost Player 2 (Baron) by +500 pts twice (x=412, y=440) -> Baron points rise & odds drop!
    let odds_before_foe_boost = screen.skirmish().difficulty_rating(screen.troops()).odds_pct;
    press_and_release(&mut screen, &mut game, &assets, 412, 440);
    press_and_release(&mut screen, &mut game, &assets, 412, 440);
    assert!(
        screen.skirmish().budget_for(screen.troops(), 1) > base_foe_pts,
        "Opponent +500 button must raise opponent points budget"
    );
    assert!(
        screen.skirmish().difficulty_rating(screen.troops()).odds_pct < odds_before_foe_boost,
        "raising opponent points must reduce player effective odds"
    );
    // Lower Player 2 by -100 pts (x=289, y=440)
    let foe_before_dec = screen.skirmish().budget_for(screen.troops(), 1);
    press_and_release(&mut screen, &mut game, &assets, 289, 440);
    assert!(screen.skirmish().budget_for(screen.troops(), 1) < foe_before_dec);
    // Sell one knight (row 6, [-]) so spare points > 0 shows cleanly
    press_and_release(
        &mut screen,
        &mut game,
        &assets,
        COUNT_X[ONE_FEWER] + 8,
        COUNT_Y0 + 6 * COUNT_PITCH + 8,
    );
    assert!(screen.skirmish().spare_strength(screen.troops()) > 0);
    if let Some(dir) = &dump_dir {
        let (w, h, c) = render_rgba(&mut screen, &mut game, &assets);
        dump_rgba_ppm(w, h, &c, dir, "skirmish_siege_3_castle_def_edited");
    }

    // 5. Verify Back button (x=590, y=442) cleanly returns to the Title starting menu screen!
    press_and_release(&mut screen, &mut game, &assets, 590, 442);
    assert_eq!(screen.page(), SetupPage::Title, "Back must return to starting menu screen");
}

#[test]
fn all_five_lords2_castles_render_live_on_battlefield() {
    let platform = Platform::builder().build().unwrap();
    let assets = Assets::load_original(&platform.vfs).unwrap();
    let dump_dir = std::env::var("L2_DUMP_CASTLES").ok();

    for level in 0..=4u8 {
        let mut game = Game::new(1);
        let mut screen = SetupScreen::new(SetupPage::Skirmish);
        {
            let mut ctx = Ctx { game: &mut game, assets: &assets };
            screen.update(&mut ctx);
        }
        // Pick Sieges (x=540, y=305) -> row `level` -> Attacker (so siege engines deploy!) -> Fight
        press_and_release(&mut screen, &mut game, &assets, 540, 305);
        press_and_release(&mut screen, &mut game, &assets, 520, 185 + level as i32 * 16 + 7);
        press_and_release(&mut screen, &mut game, &assets, 360, 260);
        let t = press_and_release(&mut screen, &mut game, &assets, 500, 442);
        assert_eq!(t, Transition::Push(ScreenId::Battlefield));

        // Centre camera on the castle & its south gate/inner rings and render the live battlefield!
        if let Some(battle) = game.battle.as_mut() {
            battle.cam = (33, 20);
        }
        let mut bf = l2_game::screens::battlefield::BattlefieldScreen::new();
        let mut canvas = Canvas::new(640, 480);
        canvas.enable_sharp();
        canvas.enable_detail();
        {
            let ctx = Ctx { game: &mut game, assets: &assets };
            bf.draw(&ctx, &mut canvas);
        }
        let scale = l2_view::detail::SCALE;
        let w = 640 * scale;
        let h = 480 * scale;
        let mut rgba = vec![0u8; w * h * 4];
        canvas.to_rgba_at(&assets.palette, scale, &mut rgba);
        if let Some(dir) = &dump_dir {
            dump_rgba_ppm(w, h, &rgba, dir, &format!("live_castle_tier_{level}"));
        }
    }
}

#[test]
fn battlefield_double_click_enemy_inspect_and_stance_controls() {
    use l2_game::battlefield::{STANCE_DEF_RECT, STANCE_OFF_RECT, TILE, VIEW};
    use l2_game::game::BattleControls;

    let platform = Platform::builder().build().unwrap();
    let assets = Assets::load_original(&platform.vfs).unwrap();
    let dump_dir = std::env::var("L2_DUMP_HUD").ok();

    let mut game = Game::new(1);
    let mut setup = SetupScreen::new(SetupPage::Skirmish);
    {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        setup.update(&mut ctx);
    }
    // Launch field skirmish!
    let t = press_and_release(&mut setup, &mut game, &assets, 500, 442);
    assert_eq!(t, Transition::Push(ScreenId::Battlefield));

    let owner = game.battle.as_ref().unwrap().owner;
    // Use the real live deployed skirmish fighters! Center camera on a friendly troop cluster
    // that has >= 2 soldiers of the same troop type inside the viewport, plus find a live enemy!
    let (same_troop, visible_same, other_troop_vis, enemy_fig, enemy_cam) = {
        let live = game.battle.as_mut().unwrap();
        let my_figs: Vec<usize> = (0..live.runner.fighters.len())
            .filter(|&i| {
                let sim = &live.runner.sim.figures[live.runner.fighters[i].sim];
                sim.is_alive() && sim.owner == owner
            })
            .collect();
        let anchor = my_figs[0];
        let ax = live.runner.fighters[anchor].x as i32;
        let ay = live.runner.fighters[anchor].y as i32;
        live.cam = ((ax - 7).clamp(0, 65), (ay - 7).clamp(0, 66));
        let cam = live.cam;
        let troop = live.runner.fighters[anchor].troop;
        let vis_same: Vec<usize> = my_figs
            .iter()
            .copied()
            .filter(|&i| {
                let m = &live.runner.fighters[i];
                m.troop == troop
                    && (cam.0..cam.0 + 15).contains(&(m.x as i32))
                    && (cam.1..cam.1 + 14).contains(&(m.y as i32))
            })
            .collect();
        let other_vis = my_figs.iter().copied().find(|&i| {
            let m = &live.runner.fighters[i];
            m.troop != troop
                && (cam.0..cam.0 + 15).contains(&(m.x as i32))
                && (cam.1..cam.1 + 14).contains(&(m.y as i32))
        });
        let ef = (0..live.runner.fighters.len())
            .find(|&i| {
                let sim = &live.runner.sim.figures[live.runner.fighters[i].sim];
                sim.is_alive() && sim.owner != owner
            })
            .expect("live enemy fighter");
        // Wound the enemy to ~62% health so the health bar shows partial health!
        let esim = live.runner.fighters[ef].sim;
        let full = live.runner.sim.figures[esim].full_men.max(2);
        live.runner.sim.figures[esim].men = (full * 2 / 3).max(1);
        live.runner.sim.figures[esim].hits = 40;
        let ex = live.runner.fighters[ef].x as i32;
        let ey = live.runner.fighters[ef].y as i32;
        let ecam = ((ex - 7).clamp(0, 65), (ey - 7).clamp(0, 66));
        (troop, vis_same, other_vis, ef, ecam)
    };
    assert!(visible_same.len() >= 2, "expected >= 2 visible friendly {:?} figures", same_troop);

    let mut bf = l2_game::screens::battlefield::BattlefieldScreen::new();
    let render_and_dump = |bf: &mut l2_game::screens::battlefield::BattlefieldScreen,
                           game: &mut Game,
                           name: &str| {
        let mut canvas = Canvas::new(640, 480);
        canvas.enable_sharp();
        canvas.enable_detail();
        {
            let ctx = Ctx { game, assets: &assets };
            bf.draw(&ctx, &mut canvas);
        }
        if let Some(dir) = &dump_dir {
            let scale = l2_view::detail::SCALE;
            let w = 640 * scale;
            let h = 480 * scale;
            let mut rgba = vec![0u8; w * h * 4];
            canvas.to_rgba_at(&assets.palette, scale, &mut rgba);
            dump_rgba_ppm(w, h, &rgba, dir, name);
        }
    };

    let fig_px = |game: &Game, fi: usize| {
        let live = game.battle.as_ref().unwrap();
        let f = &live.runner.fighters[fi];
        (
            VIEW.x + (f.x as i32 - live.cam.0) * TILE + 16,
            VIEW.y + (f.y as i32 - live.cam.1) * TILE + 16,
        )
    };

    // 1. Classic mode: double-click first visible soldier selects ALL visible soldiers of `same_troop`!
    game.prefs.battle_controls = BattleControls::Classic;
    {
        let (x, y) = fig_px(&game, visible_same[0]);
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        bf.handle(Event::DoubleClick { x, y }, &mut ctx);
    }
    {
        let live = game.battle.as_ref().unwrap();
        let picked = live.picked_fighters();
        for &fi in &visible_same {
            assert!(picked.contains(&fi), "double-click must select all visible {:?}: {picked:?}", same_troop);
        }
        if let Some(other) = other_troop_vis {
            assert!(!picked.contains(&other), "double-click must NOT select a different troop type");
        }
    }

    // 2. Per-soldier stance toggle & mixed-selection indicator:
    //    Set first soldier = Defensive, second soldier = Offensive -> selection_stance() MUST return (true, true)!
    {
        let live = game.battle.as_mut().unwrap();
        live.runner.set_fighters_stance(owner, &[visible_same[0]], l2_sim::Stance::Defensive);
        live.runner.set_fighters_stance(owner, &[visible_same[1]], l2_sim::Stance::Offensive);
        assert_eq!(live.selection_stance(), (true, true), "mixed group must light BOTH stance buttons");
    }
    render_and_dump(&mut bf, &mut game, "hud_stance_mixed");

    // Click Offensive button -> switches ALL selected soldiers to Offensive -> (false, true)!
    {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        bf.handle(
            Event::Click {
                x: STANCE_OFF_RECT.x + STANCE_OFF_RECT.w / 2,
                y: STANCE_OFF_RECT.y + STANCE_OFF_RECT.h / 2,
            },
            &mut ctx,
        );
    }
    assert_eq!(
        game.battle.as_ref().unwrap().selection_stance(),
        (false, true),
        "clicking Offensive must switch all selected troops to Offensive"
    );
    render_and_dump(&mut bf, &mut game, "hud_stance_offensive");

    // Click Defensive button -> switches ALL selected soldiers back to Defensive -> (true, false)!
    {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        bf.handle(
            Event::Click {
                x: STANCE_DEF_RECT.x + STANCE_DEF_RECT.w / 2,
                y: STANCE_DEF_RECT.y + STANCE_DEF_RECT.h / 2,
            },
            &mut ctx,
        );
    }
    assert_eq!(
        game.battle.as_ref().unwrap().selection_stance(),
        (true, false),
        "clicking Defensive must switch all selected troops to Defensive"
    );

    // 3. Right-click deselects friendly troops, pan to enemy, click enemy -> inspects health status!
    {
        game.battle.as_mut().unwrap().cam = enemy_cam;
        let (ex, ey) = fig_px(&game, enemy_fig);
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        bf.handle(Event::RightClick { x: 100, y: 100 }, &mut ctx);
        bf.handle(Event::Click { x: ex, y: ey }, &mut ctx);
        bf.handle(Event::Release { x: ex, y: ey }, &mut ctx);
    }
    assert_eq!(
        game.battle.as_ref().unwrap().live_inspected_enemy(),
        Some(enemy_fig),
        "clicking an enemy must open its health status inspection"
    );
    render_and_dump(&mut bf, &mut game, "hud_enemy_inspect");

    // 4. Verify Modern mode double-click & enemy inspection too!
    {
        let live = game.battle.as_mut().unwrap();
        let f0 = &live.runner.fighters[visible_same[0]];
        live.cam = ((f0.x as i32 - 7).clamp(0, 65), (f0.y as i32 - 7).clamp(0, 66));
        live.controls = BattleControls::Modern;
        live.latched = true;
        live.sel.clear();
        live.inspected_enemy = None;
    }
    {
        let (x, y) = fig_px(&game, visible_same[0]);
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        bf.handle(Event::DoubleClick { x, y }, &mut ctx);
    }
    {
        let picked = game.battle.as_ref().unwrap().picked_fighters();
        assert!(picked.contains(&visible_same[0]) && picked.contains(&visible_same[1]), "Modern double-click must select all visible troops of same type");
    }
    {
        game.battle.as_mut().unwrap().cam = enemy_cam;
        let (ex, ey) = fig_px(&game, enemy_fig);
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        bf.handle(Event::Click { x: ex, y: ey }, &mut ctx);
        bf.handle(Event::Release { x: ex, y: ey }, &mut ctx);
    }
    assert_eq!(
        game.battle.as_ref().unwrap().live_inspected_enemy(),
        Some(enemy_fig),
        "Modern left-click on enemy must inspect its health status"
    );
}

#[test]
fn skirmish_siege_balance_outcome_banner_and_clickable_cinematics() {
    use l2_game::movie::{Film, BATTLE_FILMS};
    use l2_game::screens::battlefield::BattlefieldScreen;
    use l2_game::screens::movie::MovieScreen;

    let platform = Platform::builder().build().unwrap();
    let assets = Assets::load_original(&platform.vfs).unwrap();
    let dump_dir = std::env::var("L2_DUMP_CINE").ok();

    let mut game = Game::new(1);
    let mut setup = SetupScreen::new(SetupPage::Skirmish);
    {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        setup.update(&mut ctx);
    }
    // Select Sieges -> Royal Castle (row 4) with player as Defender!
    press_and_release(&mut setup, &mut game, &assets, 540, 305);
    press_and_release(&mut setup, &mut game, &assets, 520, 185 + 4 * 16 + 7);
    let (mine, theirs) = setup.skirmish().fill_armies(setup.troops());
    let att_engines: i16 = theirs.counts[7..10].iter().sum();
    let att_engine_pts: i32 = theirs.counts[7..10].iter().map(|&c| c as i32 * 100).sum();
    assert!(
        att_engines <= 5 && theirs.counts[7] <= 3 && theirs.counts[8] <= 1 && theirs.counts[9] <= 2,
        "attacking AI must not spam siege engines on Royal Castle (counts={:?})",
        theirs.counts
    );
    assert!(
        att_engine_pts * 100 <= theirs.strength * 20,
        "at least 80% of attacking AI budget must buy fighting men (engine_pts={att_engine_pts}, total={})",
        theirs.strength
    );
    assert!(mine.men > 0 && theirs.men > 100, "attacking AI must field a strong infantry army (men={})", theirs.men);

    // Launch Royal Castle siege!
    let t = press_and_release(&mut setup, &mut game, &assets, 500, 442);
    assert_eq!(t, Transition::Push(ScreenId::Battlefield));

    // Destroy ALL attacking fighting men (SIDE_B) while leaving siege engines alive!
    {
        let live = game.battle.as_mut().unwrap();
        live.paused = false;
        for f in &mut live.runner.sim.figures {
            if f.side == l2_sim::SIDE_B && !f.troop.is_siege() {
                f.men = 0;
                f.state = l2_sim::State::Dead;
            }
        }
        assert_eq!(live.runner.men_of_side(l2_sim::SIDE_B), 0);
    }

    // Advance battlefield screen -> must conclude with Defender victory (Castle Held! -> sge_win*.smk)!
    let mut bf = BattlefieldScreen::new();
    let trans = {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        bf.update(&mut ctx)
    };
    let film = match trans {
        Transition::Push(ScreenId::Movie(f @ Film::Battle { file })) => {
            assert!(
                file.starts_with("sge_win"),
                "destroying attacking army as defender must trigger Castle Held (sge_win), got {file}"
            );
            f
        }
        other => panic!("expected Transition::Push(Movie(Battle)), got {other:?}"),
    };
    // Verify outcome text pair 4 says Castle Held!
    assert_eq!(assets.shell.text(82, 8), "Castle Held!");

    // Test MovieScreen animation + immediate click-to-skip!
    let mut mv = MovieScreen::new(film);
    let draw_scene = |bf: &mut BattlefieldScreen, mv: &mut MovieScreen, game: &mut Game| -> Vec<u8> {
        let mut canvas = Canvas::new(640, 480);
        canvas.enable_sharp();
        canvas.enable_detail();
        {
            let ctx = Ctx { game, assets: &assets };
            bf.draw(&ctx, &mut canvas);
            mv.draw(&ctx, &mut canvas);
        }
        let scale = l2_view::detail::SCALE;
        let mut rgba = vec![0u8; 640 * scale * 480 * scale * 4];
        canvas.to_rgba_at(&assets.palette, scale, &mut rgba);
        rgba
    };
    {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        mv.update(&mut ctx);
    }
    let f0 = draw_scene(&mut bf, &mut mv, &mut game);
    for _ in 0..45 {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        assert_eq!(mv.update(&mut ctx), Transition::Stay);
    }
    let f45 = draw_scene(&mut bf, &mut mv, &mut game);
    assert_ne!(f0, f45, "battle outcome cinematic must visibly animate across frames!");
    if let Some(dir) = &dump_dir {
        let scale = l2_view::detail::SCALE;
        dump_rgba_ppm(640 * scale, 480 * scale, &f45, dir, "cine_outcome_sge_win");
        // Also dump samples of Field Victory, Castle Assault Victory, and Siege Defense Defeat!
        for (tag, file) in [
            ("cine_outcome_bat_win", BATTLE_FILMS[0][0]),
            ("cine_outcome_bat_los", BATTLE_FILMS[1][0]),
            ("cine_outcome_cas_win", BATTLE_FILMS[2][0]),
            ("cine_outcome_cas_los", BATTLE_FILMS[3][0]),
            ("cine_outcome_sge_los", BATTLE_FILMS[5][0]),
        ] {
            let mut m = MovieScreen::new(Film::Battle { file });
            for _ in 0..50 {
                let mut ctx = Ctx { game: &mut game, assets: &assets };
                m.update(&mut ctx);
            }
            let px = draw_scene(&mut bf, &mut m, &mut game);
            dump_rgba_ppm(640 * scale, 480 * scale, &px, dir, tag);
        }
    }

    // Clicking anywhere during the cinematic MUST immediately stop it and return Transition::Pop!
    let skip_t = {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        mv.handle(Event::Click { x: 240, y: 180 }, &mut ctx)
    };
    assert_eq!(skip_t, Transition::Pop, "clicking during outcome cinematic must immediately stop and advance!");
    assert_eq!(game.films.finished, Some(film));
}

#[test]
fn skirmish_battle_ratings_displays_per_troop_kills_instead_of_enemy_lost() {
    use l2_game::screens::ratings::{Ending, RatingsScreen, GROUP, KILLS};

    let platform = Platform::builder().build().unwrap();
    let assets = Assets::load_original(&platform.vfs).unwrap();

    // Row 2 caption must read "Kills" rather than the redundant "Defeated".
    assert_eq!(assets.shell.text(GROUP, KILLS), "Kills");

    let mut game = Game::new(1);
    game.player_names[1] = l2_game::text::PlayerName::new("Sir Roland");
    game.player_names[2] = l2_game::text::PlayerName::new("Lord Malric");

    // Local army: 20 Archers (col 5) and 15 Knights (col 6).
    // Enemy army: 30 Peasants (col 0) and 20 Swordsmen (col 3).
    // Local Archers killed 18 enemies and Knights killed 14 enemies (total 32 = 22 peasants + 10 swordsmen).
    let mut mine_before = [0i16; 11];
    mine_before[5] = 20;
    mine_before[6] = 15;
    let mut theirs_before = [0i16; 11];
    theirs_before[0] = 30;
    theirs_before[3] = 20;

    let mut mine_after = [0u32; 11];
    mine_after[5] = 17;
    mine_after[6] = 11;
    let mut theirs_after = [0u32; 11];
    theirs_after[0] = 8;
    theirs_after[3] = 10;

    let mut mine_kills = [0u32; 11];
    mine_kills[5] = 18; // Archers scored 18 kills
    mine_kills[6] = 14; // Knights scored 14 kills
    let mut theirs_kills = [0u32; 11];
    theirs_kills[0] = 2; // Peasants killed 2
    theirs_kills[3] = 5; // Swordsmen killed 5

    game.battle_master.begin((1, 2), l2_sim::SIDE_A, mine_before, theirs_before);
    game.battle_master.finish_with_kills(
        mine_after,
        theirs_after,
        mine_kills,
        theirs_kills,
        Ending::Fought,
    );

    assert_eq!(
        game.battle_master.last.mine_kills,
        Some([0, 0, 0, 0, 0, 18, 14]),
        "local per-troop kills must be stored in BattleMaster::last"
    );
    assert_eq!(
        game.battle_master.last.theirs_kills,
        Some([2, 0, 0, 5, 0, 0, 0]),
        "enemy per-troop kills must be stored in BattleMaster::last"
    );

    let render = |g: &mut Game| -> Vec<u8> {
        let mut screen = RatingsScreen::new();
        let mut canvas = Canvas::new(640, 480);
        canvas.enable_sharp();
        canvas.enable_detail();
        let ctx = Ctx { game: g, assets: &assets };
        screen.draw(&ctx, &mut canvas);
        let scale = l2_view::detail::SCALE;
        let mut rgba = vec![0u8; 640 * scale * 480 * scale * 4];
        canvas.to_rgba_at(&assets.palette, scale, &mut rgba);
        rgba
    };

    let with_kills = render(&mut game);
    if let Ok(dir) = std::env::var("L2_DUMP_RATINGS") {
        let scale = l2_view::detail::SCALE;
        dump_rgba_ppm(640 * scale, 480 * scale, &with_kills, &dir, "ratings_kills");
    }

    // Compare against the legacy fallback (enemy lost) to prove the rendered Kills row actually changed!
    game.battle_master.finish(mine_after, theirs_after, Ending::Fought);
    let legacy_fallback = render(&mut game);
    assert_ne!(
        with_kills, legacy_fallback,
        "RatingsScreen must render actual per-troop kills rather than echoing the opposing army's Lost counts"
    );
}

#[test]
fn royal_castle_reduced_points_custom_archers_and_crossbowman_deploy_exact_troops() {
    let platform = Platform::builder().build().unwrap();
    let assets = Assets::load_original(&platform.vfs).unwrap();

    let mut game = Game::new(1);
    let mut setup = SetupScreen::new(SetupPage::Skirmish);
    {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        setup.update(&mut ctx);
    }
    // Select Sieges -> Royal Castle (row 4) with player as Defender
    press_and_release(&mut setup, &mut game, &assets, 540, 305);
    press_and_release(&mut setup, &mut game, &assets, 520, 185 + 4 * 16 + 7);

    // Reduce player's points all the way down to 200 pts via the [-500] button (x=265, y=315)
    for _ in 0..10 {
        press_and_release(&mut setup, &mut game, &assets, 265, 315);
    }
    let (mine_scaled, _) = setup.skirmish().fill_armies(setup.troops());
    assert_eq!(
        mine_scaled.counts[10], 0,
        "reducing Royal Castle defender points to 200 must NOT force a 150-pt Oil Pot (counts={:?})",
        mine_scaled.counts
    );

    // Clear all rows using [<<] (x=100, y=106+row*30) and buy 6 Archers (row 5) + 1 Crossbowman (row 1)
    for row in 0..11 {
        press_and_release(&mut setup, &mut game, &assets, 100, 106 + row * 30 + 8);
    }
    for _ in 0..6 {
        press_and_release(&mut setup, &mut game, &assets, 138, 106 + 5 * 30 + 8); // +1 Archer
    }
    press_and_release(&mut setup, &mut game, &assets, 138, 106 + 1 * 30 + 8); // +1 Crossbowman

    let (chosen, _) = setup.skirmish().fill_armies(setup.troops());
    assert_eq!(chosen.counts[5], 6, "setup screen must show 6 Archers");
    assert_eq!(chosen.counts[1], 1, "setup screen must show 1 Crossbowman");
    assert_eq!(chosen.counts[10], 0, "setup screen must show 0 Boil Oil");

    // Click Fight (x=500, y=442) and verify EXACT deployed battlefield troops!
    let t = press_and_release(&mut setup, &mut game, &assets, 500, 442);
    assert_eq!(t, Transition::Push(ScreenId::Battlefield));
    let live = game.battle.as_ref().expect("battle must start");
    let deployed = live.runner.survivors(l2_sim::SIDE_A);
    assert_eq!(deployed[l2_sim::Troop::Archers.index()], 6, "battlefield must start with exact 6 Archers");
    assert_eq!(
        deployed[l2_sim::Troop::Crossbowmen.index()],
        1,
        "battlefield must start with exact 1 Crossbowman (never dropped or replaced by oil)"
    );
    assert_eq!(deployed[l2_sim::Troop::Oil.index()], 0, "battlefield must have 0 Oil Pots");
    assert_eq!(live.runner.men_of_side(l2_sim::SIDE_A), 7, "exact total fighting men must match setup");
}

#[test]
fn ten_multishot_battle_cinematics_and_random_rotation() {
    use l2_game::movie::{standalone_battle_film, Film, Reel};
    use l2_game::screens::movie::MovieScreen;

    let platform = Platform::builder().build().unwrap();
    let assets = Assets::load_original(&platform.vfs).unwrap();
    let mut game = Game::new(7);
    let dump_dir = std::env::var("L2_DUMP_MULTISHOT").ok();

    // 1. Verify randomized 5-clip shuffled-bag rotation for both Victory and Defeat:
    //    - Each 5-draw cycle visits all 5 clips {0,1,2,3,4} exactly once
    //    - No back-to-back repeats across 25 draws (even across bag reshuffles)
    //    - Different entropy seeds yield different randomized orderings
    for won in [true, false] {
        let mut reel = Reel::default();
        let mut prev = None;
        for cycle in 0..5 {
            let mut seen = [false; 5];
            for step in 0..5 {
                let entropy = ((cycle * 13 + step * 7 + 1) as u64).wrapping_mul(0x517C_C1B7_2722_0A95);
                let clip = reel.next_random_battle_clip(won, entropy);
                assert!(clip < 5, "clip index out of range: {clip}");
                assert!(!seen[clip], "clip {clip} repeated inside 5-clip bag (won={won}, cycle={cycle})");
                if let Some(p) = prev {
                    assert_ne!(clip, p, "back-to-back repeat of clip {clip} (won={won})");
                }
                seen[clip] = true;
                prev = Some(clip);
            }
            assert!(seen.iter().all(|&s| s), "all 5 clips must play in each bag");
        }

        let mut r_a = Reel::default();
        let mut r_b = Reel::default();
        let seq_a: Vec<usize> = (0..5).map(|i| r_a.next_random_battle_clip(won, 0x1111 + i)).collect();
        let seq_b: Vec<usize> = (0..5).map(|i| r_b.next_random_battle_clip(won, 0x9999_BEEF + i)).collect();
        assert_ne!(seq_a, seq_b, "different seeds must produce distinct randomized clip orders");
    }

    // 2. Verify all 5 Victory and 5 Defeat multi-shot clips render cleanly across Shot A,
    //    the mid-clip crossfade dissolve, and Shot B, with visibly distinct frames!
    let render_at = |file: &'static str, frame_target: usize, game: &mut Game| -> Vec<u8> {
        let mut mv = MovieScreen::new(Film::Battle { file });
        for _ in 0..=frame_target {
            let mut ctx = Ctx { game, assets: &assets };
            assert_eq!(mv.update(&mut ctx), Transition::Stay);
        }
        let mut canvas = Canvas::new(640, 480);
        canvas.enable_sharp();
        canvas.enable_detail();
        {
            let ctx = Ctx { game, assets: &assets };
            mv.draw(&ctx, &mut canvas);
        }
        let scale = l2_view::detail::SCALE;
        let mut rgba = vec![0u8; 640 * scale * 480 * scale * 4];
        canvas.to_rgba_at(&assets.palette, scale, &mut rgba);
        rgba
    };

    let mut shot_a_hashes = Vec::new();
    let mut shot_b_hashes = Vec::new();
    for (won, banner, prefix) in [(true, 0usize, "win"), (false, 1usize, "los")] {
        for clip_idx in 0..5 {
            let file = standalone_battle_film(banner, clip_idx);
            let fa = render_at(file, 36, &mut game);
            let fm = render_at(file, 130, &mut game);
            let fb = render_at(file, 204, &mut game);
            assert_ne!(fa, fm, "{prefix}{} must transition into crossfade", clip_idx + 1);
            assert_ne!(fm, fb, "{prefix}{} must complete crossfade into Shot B", clip_idx + 1);
            assert_ne!(fa, fb, "{prefix}{} Shot A and Shot B must be visually distinct", clip_idx + 1);
            if won {
                shot_a_hashes.push(fa.clone());
                shot_b_hashes.push(fb.clone());
            }
            if let Some(dir) = &dump_dir {
                let scale = l2_view::detail::SCALE;
                dump_rgba_ppm(640 * scale, 480 * scale, &fa, dir, &format!("{prefix}{}_a", clip_idx + 1));
                dump_rgba_ppm(640 * scale, 480 * scale, &fb, dir, &format!("{prefix}{}_b", clip_idx + 1));
            }
        }
    }
    // All 5 Victory clips must be pairwise distinct in both Shot A and Shot B.
    for i in 0..5 {
        for j in (i + 1)..5 {
            assert_ne!(shot_a_hashes[i], shot_a_hashes[j], "Victory clip {} and {} Shot A collided", i + 1, j + 1);
            assert_ne!(shot_b_hashes[i], shot_b_hashes[j], "Victory clip {} and {} Shot B collided", i + 1, j + 1);
        }
    }
}

#[test]
fn campaign_fields_village_and_blacksmith_ui() {
    use l2_game::screens::info::{InfoScreen, Target};
    use l2_game::screens::job::{JobScreen, BLACKSMITH};
    use l2_game::screens::map::MapScreen;
    use l2_game::screens::village::VillageScreen;
    use l2_kingdom::field::terrain as ft;
    use l2_kingdom::map::flags;

    let platform = Platform::builder().build().unwrap();
    let assets = Assets::load_original(&platform.vfs).unwrap();
    let settings = l2_game::victory::Campaign::new(l2_game::victory::Track::First)
        .current()
        .unwrap()
        .settings(Default::default());
    let mut game = l2_game::scenario::new_game(
        &assets,
        0,
        &settings,
        1,
        1,
        0x51EED,
        l2_kingdom::tables::Tables::default(),
    )
    .unwrap();

    let county_id = game.selected;
    let dump_dir = std::env::var("L2_DUMP_CAMPAIGN_UI").ok();

    let render_screen = |scr: &mut dyn Screen, base_map: Option<&mut MapScreen>, game: &mut Game| -> Vec<u8> {
        let mut canvas = Canvas::new(640, 480);
        canvas.enable_sharp();
        canvas.enable_detail();
        {
            let ctx = Ctx { game, assets: &assets };
            if let Some(m) = base_map {
                m.draw(&ctx, &mut canvas);
            }
            scr.draw(&ctx, &mut canvas);
        }
        let scale = l2_view::detail::SCALE;
        let mut rgba = vec![0u8; 640 * scale * 480 * scale * 4];
        canvas.to_rgba_at(&assets.palette, scale, &mut rgba);
        rgba
    };

    // Find a farmland tile in the player's county and ensure we have visible Barren + Pasture + Fallow + Wheat tiles
    let mut map_scr = MapScreen::new();
    {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        map_scr.update(&mut ctx);
    }
    let player_fields: Vec<usize> = (0..game.kingdom.campaign.map.flags.len())
        .filter(|&i| {
            game.kingdom.campaign.map.county[i] == county_id
                && (game.kingdom.campaign.map.flags[i] & flags::FARMLAND != 0)
        })
        .collect();
    assert!(!player_fields.is_empty(), "player starting county must have farmland tiles");
    // Ensure visible fields in Dyfed include Barren (WASTE) right next to Pastures so we verify both on-screen!
    let fallow_tiles: Vec<usize> = player_fields
        .iter()
        .copied()
        .filter(|&i| game.kingdom.campaign.map.terrain[i] == ft::FALLOW)
        .take(3)
        .collect();
    let barren_tile = fallow_tiles.first().copied().unwrap_or(player_fields[0]);
    for &t in &fallow_tiles {
        game.kingdom.campaign.map.terrain[t] = ft::WASTE;
    }
    game.kingdom.campaign.map.terrain[barren_tile] = ft::WASTE;

    let scale = l2_view::detail::SCALE;
    let region_hash = |rgba: &[u8], x0: i32, y0: i32, w: i32, h: i32| -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let stride = 640 * scale;
        for py in (y0 as usize * scale)..((y0 + h) as usize * scale) {
            for px in (x0 as usize * scale)..((x0 + w) as usize * scale) {
                let o = (py * stride + px) * 4;
                for &b in &rgba[o..o + 3] {
                    hash ^= u64::from(b);
                    hash = hash.wrapping_mul(0x100_0000_01b3);
                }
            }
        }
        hash
    };

    let px_map = render_screen(&mut map_scr, None, &mut game);

    // 2. Barren field info panel: left "Reclaim" button and right "Barren" button MUST look completely different!
    let mut info_barren = InfoScreen::new(Target::Tile(barren_tile));
    let px_barren = render_screen(&mut info_barren, Some(&mut map_scr), &mut game);
    let reclaim_btn_hash = region_hash(&px_barren, 304, 371, 48, 48);
    let barren_btn_hash = region_hash(&px_barren, 368, 371, 48, 48);
    assert_ne!(
        reclaim_btn_hash, barren_btn_hash,
        "barren field Reclaim and Barren buttons must display distinct icons"
    );

    // 3. Village screen: top panorama must be rich painterly art (high color variance, not a flat stub)!
    let mut village = VillageScreen::new(county_id);
    let px_village = render_screen(&mut village, Some(&mut map_scr), &mut game);
    let mut unique_cols = std::collections::HashSet::new();
    let stride = 640 * scale;
    for py in ((105 * scale)..(180 * scale)).step_by(3) {
        for px in ((80 * scale)..(410 * scale)).step_by(3) {
            let o = (py * stride + px) * 4;
            unique_cols.insert((px_village[o] >> 3, px_village[o + 1] >> 3, px_village[o + 2] >> 3));
        }
    }
    assert!(
        unique_cols.len() > 80,
        "village panorama must render rich painterly terrain rather than a flat stub (unique quantized colors={})",
        unique_cols.len()
    );

    // 4. Blacksmith screen: all 6 stations must have pairwise-distinct icons and clicking each switches production!
    let mut smithy = JobScreen::new(county_id, BLACKSMITH);
    let px_smithy = render_screen(&mut smithy, Some(&mut map_scr), &mut game);
    let mut badge_hashes = Vec::new();
    for st in &l2_game::screens::job::STANDALONE_SMITHY_STATIONS {
        badge_hashes.push(region_hash(
            &px_smithy,
            st.badge.0 + 3,
            st.badge.1 + 3,
            l2_game::screens::job::SMITHY_BADGE_SZ - 6,
            l2_game::screens::job::SMITHY_BADGE_SZ - 6,
        ));
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        smithy.handle(
            Event::Click {
                x: st.badge.0 + l2_game::screens::job::SMITHY_BADGE_SZ / 2,
                y: st.badge.1 + l2_game::screens::job::SMITHY_BADGE_SZ / 2,
            },
            &mut ctx,
        );
        assert_eq!(
            ctx.game.kingdom.counties[county_id as usize].weapon_type,
            st.weapon,
            "clicking {} station must switch blacksmith production",
            st.label
        );
    }
    for i in 0..badge_hashes.len() {
        for j in (i + 1)..badge_hashes.len() {
            assert_ne!(
                badge_hashes[i], badge_hashes[j],
                "blacksmith weapon stations {i} and {j} must display distinct weapon/armour icons"
            );
        }
    }

    if let Some(dir) = &dump_dir {
        dump_rgba_ppm(640 * scale, 480 * scale, &px_map, dir, "01_campaign_map");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_barren, dir, "02_barren_field_info");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_village, dir, "03_village_screen");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_smithy, dir, "04_blacksmith_screen");
    }
}

#[test]
fn campaign_overhaul_maps_village_barracks_castles_ui() {
    use l2_game::screens::armoury::{
        ArmouryScreen, RackScreen, RACK_HOTSPOTS, STANDALONE_BARRACKS_STATIONS,
    };
    use l2_game::screens::castle::CastleScreen;
    use l2_game::screens::job::{JobScreen, BLACKSMITH};
    use l2_game::screens::map::MapScreen;
    use l2_game::screens::village::VillageScreen;
    use l2_kingdom::tables::JOB_CATTLE_FARMING;

    let platform = Platform::builder().build().unwrap();
    let assets = Assets::load_original(&platform.vfs).unwrap();
    let dump_dir = std::env::var("L2_DUMP_OVERHAUL").ok();
    let scale = l2_view::detail::SCALE;

    let render_screen = |scr: &mut dyn Screen, base_map: Option<&mut MapScreen>, game: &mut Game| -> Vec<u8> {
        let mut canvas = Canvas::new(640, 480);
        canvas.enable_sharp();
        canvas.enable_detail();
        {
            let ctx = Ctx { game, assets: &assets };
            if let Some(m) = base_map {
                m.draw(&ctx, &mut canvas);
            }
            scr.draw(&ctx, &mut canvas);
        }
        let mut rgba = vec![0u8; 640 * scale * 480 * scale * 4];
        let pal = scr
            .palette()
            .and_then(|name| assets.shell.palette(name))
            .unwrap_or(&assets.palette);
        canvas.to_rgba_at(pal, scale, &mut rgba);
        rgba
    };

    // 1. Campaign track selector (SetupPage::Campaign) & Custom Conquest map browser (SetupPage::Custom)
    let mut setup_game = Game::new(1);
    let mut camp_setup = SetupScreen::new(SetupPage::Campaign);
    {
        let mut ctx = Ctx { game: &mut setup_game, assets: &assets };
        camp_setup.update(&mut ctx);
    }
    let px_campaign_select = render_screen(&mut camp_setup, None, &mut setup_game);

    let mut custom_setup = SetupScreen::new(SetupPage::Custom);
    {
        let mut ctx = Ctx { game: &mut setup_game, assets: &assets };
        custom_setup.update(&mut ctx);
    }
    let px_custom_maps = render_screen(&mut custom_setup, None, &mut setup_game);

    // Verify all 44 original maps are imported and selectable in Custom Conquest!
    assert_eq!(assets.scenario_slots().len(), 44, "all 44 original campaign maps must be bundled");

    // Verify clicking "Additional Maps" on SetupPage::Campaign opens the enlarged SetupPage::Custom!
    {
        let mut ctx = Ctx { game: &mut setup_game, assets: &assets };
        camp_setup.handle(Event::Click { x: 390, y: 392 }, &mut ctx);
    }
    assert_eq!(camp_setup.page(), SetupPage::Custom, "Additional Maps button must open setup screen");

    // Verify ESC steps back to previous menu (Custom -> Campaign -> Options -> Title -> Quit Confirm)!
    {
        let mut ctx = Ctx { game: &mut setup_game, assets: &assets };
        let t1 = camp_setup.handle(Event::KeyDown(l2_game::Key::Escape), &mut ctx);
        assert_eq!(t1, Transition::Stay);
        assert_eq!(camp_setup.page(), SetupPage::Campaign, "ESC from Custom must go back to Campaign (not Title!)");

        // Clicking Classic Campaign (left button on Campaign page) must ALSO open SetupPage::Custom!
        camp_setup.handle(Event::Click { x: 0x6E + 40, y: 0x74 + 10 }, &mut ctx);
        assert_eq!(camp_setup.page(), SetupPage::Custom, "Selecting a campaign track must open the setup menu to adjust settings");
    }
    let px_campaign_setup = render_screen(&mut camp_setup, None, &mut setup_game);
    {
        let mut ctx = Ctx { game: &mut setup_game, assets: &assets };
        // Verify 2-option toggle (option 0 = Advanced Farming) alternates immediately without opening Dropdown!
        let before_af = camp_setup.options().get(0);
        let (ox, oy, _) = l2_game::screens::setup::OPTION_CELLS[0];
        camp_setup.handle(Event::Click { x: ox + 20, y: oy + 20 }, &mut ctx);
        assert_eq!(camp_setup.page(), SetupPage::Custom, "2-option setting must NOT open dropdown menu");
        assert_eq!(camp_setup.options().get(0), 1 - before_af, "clicking 2-option setting must alternate value");

        // Verify >2-option setting (option 4 = Difficulty) DOES open Dropdown, and ESC closes it cleanly!
        let (dx, dy, _) = l2_game::screens::setup::OPTION_CELLS[4];
        camp_setup.handle(Event::Click { x: dx + 20, y: dy + 20 }, &mut ctx);
        assert_eq!(camp_setup.page(), SetupPage::Dropdown, "4-option Difficulty must open dropdown");
        camp_setup.handle(Event::KeyDown(l2_game::Key::Escape), &mut ctx);
        assert_eq!(camp_setup.page(), SetupPage::Custom, "ESC from Dropdown must return to Custom");

        // Walk all the way back via ESC: Custom -> Campaign -> Options -> Title -> Quit Confirm!
        camp_setup.handle(Event::KeyDown(l2_game::Key::Escape), &mut ctx);
        assert_eq!(camp_setup.page(), SetupPage::Campaign);
        camp_setup.handle(Event::KeyDown(l2_game::Key::Escape), &mut ctx);
        assert_eq!(camp_setup.page(), SetupPage::Options);
        camp_setup.handle(Event::KeyDown(l2_game::Key::Escape), &mut ctx);
        assert_eq!(camp_setup.page(), SetupPage::Title);
        let t_quit = camp_setup.handle(Event::KeyDown(l2_game::Key::Escape), &mut ctx);
        assert_eq!(
            t_quit,
            Transition::Push(ScreenId::Confirm(l2_game::screens::confirm::Ask::Quit)),
            "ESC on Title/home screen must offer option to quit"
        );
    }

    // Verify scrolling down via the enlarged 8-row list [v] button (614, 170) & track (614, 130) advances through all 44 maps!
    let mut custom_scroll = SetupScreen::new(SetupPage::Custom);
    {
        let mut ctx = Ctx { game: &mut setup_game, assets: &assets };
        custom_scroll.update(&mut ctx);
    }
    let before_scroll = render_screen(&mut custom_scroll, None, &mut setup_game);
    {
        let mut ctx = Ctx { game: &mut setup_game, assets: &assets };
        custom_scroll.handle(Event::Click { x: 614, y: 170 }, &mut ctx);
        custom_scroll.handle(Event::Release { x: 614, y: 170 }, &mut ctx);
        custom_scroll.handle(Event::Click { x: 614, y: 130 }, &mut ctx);
        custom_scroll.handle(Event::Release { x: 614, y: 130 }, &mut ctx);
    }
    let after_scroll = render_screen(&mut custom_scroll, None, &mut setup_game);
    assert_ne!(before_scroll, after_scroll, "scrolling Additional Maps list must reveal more maps & update enlarged minimap");

    // 2. Live Campaign Map (verify facility occlusion fix + productivity sidebar + crisp bottom icons)
    let settings = l2_game::victory::Campaign::new(l2_game::victory::Track::First)
        .current()
        .unwrap()
        .settings(Default::default());
    let mut game = l2_game::scenario::new_game(
        &assets,
        0,
        &settings,
        1,
        1,
        0x51EED,
        l2_kingdom::tables::Tables::DEFAULT,
    )
    .unwrap();
    game.last_report = Some(game.kingdom.start_new_game());
    let county_id = game.selected;
    let mut map_scr = MapScreen::new();
    {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        map_scr.update(&mut ctx);
    }
    let px_map = render_screen(&mut map_scr, None, &mut game);

    // 3. Blacksmith screen (enlarged 56x56 icons)
    let mut smithy = JobScreen::new(county_id, BLACKSMITH);
    let px_smithy = render_screen(&mut smithy, Some(&mut map_scr), &mut game);

    // 4. Village screen: verify clean panorama, productivity cards, direct [-]/[+] buttons & Auto-Balance!
    let mut village = VillageScreen::new(county_id);
    let px_village = render_screen(&mut village, Some(&mut map_scr), &mut game);
    // Test clicking [+] on Cattle (cluster 2 -> col 1, row 0 -> x=136..234, y=240..313; plus at x=218, y=299, minus at x=151, y=299)
    let cattle_before = game.kingdom.counties[county_id as usize].labour[JOB_CATTLE_FARMING];
    {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        village.handle(Event::Click { x: 218, y: 299 }, &mut ctx);
        village.handle(Event::Release { x: 218, y: 299 }, &mut ctx);
    }
    let cattle_after_plus = game.kingdom.counties[county_id as usize].labour[JOB_CATTLE_FARMING];
    assert!(
        cattle_after_plus > cattle_before,
        "clicking [+] on Cattle card must add workers (before={cattle_before}, after={cattle_after_plus})"
    );
    // Test clicking [-] on Cattle
    {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        village.handle(Event::Click { x: 151, y: 299 }, &mut ctx);
        village.handle(Event::Release { x: 151, y: 299 }, &mut ctx);
    }
    assert_eq!(
        game.kingdom.counties[county_id as usize].labour[JOB_CATTLE_FARMING], cattle_before,
        "clicking [-] on Cattle card must remove workers back to baseline"
    );
    // Test clicking Auto-Balance button (Rect::new(266, 56, 102, 26))
    {
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        village.handle(Event::Click { x: 315, y: 69 }, &mut ctx);
        village.handle(Event::Release { x: 315, y: 69 }, &mut ctx);
    }

    // 5. Army Selection / Barracks screen: stock weapons, verify clicking BOTH on-screen wall
    //    stations AND bottom rack cards opens RackScreen and allocates weapons!
    {
        let realm = &mut game.kingdom.realms[game.player as usize];
        realm.weapons = [18, 12, 24, 20, 30, 10]; // Crossbows, Maces, Swords, Pikes, Bows, Armour
        let mut basket = l2_kingdom::levy::LevyBasket::seed(
            &game.kingdom.realms[game.player as usize],
            40,
        );
        basket.equip(l2_kingdom::unit::TroopType::Archer, 12);
        basket.equip(l2_kingdom::unit::TroopType::Swordsman, 10);
        basket.equip(l2_kingdom::unit::TroopType::Knight, 6);
        game.levy.county = county_id;
        game.levy.basket = basket;
    }
    // 5a. RaiseArmyScreen (aligned personnel slider at 50% + 6 unique weapon stock icons!)
    game.set_levy_percent(50);
    let mut raise_scr = l2_game::screens::army::RaiseArmyScreen::new(county_id);
    let px_raise_army = render_screen(&mut raise_scr, None, &mut game);

    let mut armoury = ArmouryScreen::new(county_id);
    let px_barracks = render_screen(&mut armoury, None, &mut game);

    // Click EVERY ONE of the 6 on-screen wall weapon stations AND EVERY ONE of the 6 bottom rack cards!
    for st in &STANDALONE_BARRACKS_STATIONS {
        let t_wall = {
            let mut ctx = Ctx { game: &mut game, assets: &assets };
            armoury.handle(
                Event::Click {
                    x: st.rect.x + st.rect.w / 2,
                    y: st.rect.y + st.rect.h / 2,
                },
                &mut ctx,
            )
        };
        assert_eq!(
            t_wall,
            Transition::Push(ScreenId::Rack(county_id, st.troop)),
            "clicking on-screen {} Barracks station must open troop {} rack",
            st.label,
            st.troop
        );
    }
    for &(x0, y0, x1, y1, troop) in &RACK_HOTSPOTS {
        let t_bottom = {
            let mut ctx = Ctx { game: &mut game, assets: &assets };
            armoury.handle(
                Event::Click {
                    x: (x0 + x1) / 2,
                    y: (y0 + y1) / 2,
                },
                &mut ctx,
            )
        };
        assert_eq!(
            t_bottom,
            Transition::Push(ScreenId::Rack(county_id, troop)),
            "clicking bottom rack icon for troop {troop} must open its rack"
        );
    }

    // Render Barracks with RackScreen open for Knights (troop 6)
    let mut rack = RackScreen::new(county_id, 6);
    let mut canvas = Canvas::new(640, 480);
    canvas.enable_sharp();
    canvas.enable_detail();
    {
        let ctx = Ctx { game: &mut game, assets: &assets };
        armoury.draw(&ctx, &mut canvas);
        rack.draw(&ctx, &mut canvas);
    }
    let mut px_barracks_rack = vec![0u8; 640 * scale * 480 * scale * 4];
    let pal = armoury
        .palette()
        .and_then(|name| assets.shell.palette(name))
        .unwrap_or(&assets.palette);
    canvas.to_rgba_at(pal, scale, &mut px_barracks_rack);

    // 6. Castle Building screen: realistic battle-accurate portraits for all 5 imported castles!
    let mut castle = CastleScreen::new(county_id);
    castle.select(0);
    let px_castle_palisade = render_screen(&mut castle, None, &mut game);
    castle.select(1);
    let px_castle_motte = render_screen(&mut castle, None, &mut game);
    castle.select(2);
    let px_castle_keep = render_screen(&mut castle, None, &mut game);
    castle.select(3);
    let px_castle_stone = render_screen(&mut castle, None, &mut game);
    castle.select(4);
    let px_castle_royal = render_screen(&mut castle, None, &mut game);
    assert_ne!(
        px_castle_royal, px_castle_motte,
        "selecting different castles must update the castle portrait"
    );

    // 6b. Merchant screen: photorealistic merchant camp with all 12 clickable wares aligned!
    let mut merchant = l2_game::screens::merchant::MerchantScreen::new(0);
    let px_merchant = render_screen(&mut merchant, None, &mut game);

    // 7. Quaintville (Campaign Map 1, slot 17) + Spawn 3 stationary foot-soldier armies (Small/Med/Large, NO horses!)
    //    to verify 1/2/3 foot soldiers, zero idle animation when stationary, zero blacksmith/pasture overlap, and mine-in-mountain!
    let mut q_game = l2_game::scenario::new_game(
        &assets,
        17,
        &settings,
        1,
        1,
        0x51EED,
        l2_kingdom::tables::Tables::DEFAULT,
    )
    .unwrap();
    q_game.last_report = Some(q_game.kingdom.start_new_game());
    let mut q_map = MapScreen::new();
    {
        let mut ctx = Ctx { game: &mut q_game, assets: &assets };
        q_map.update(&mut ctx);
    }
    let px_quaintville = render_screen(&mut q_map, None, &mut q_game);

    // Spawn 3 stationary infantry armies covering all 3 size classes (1, 2, and 3 foot soldiers, NO horses!)
    // on clean open tiles near Raw Sienna (excluding town, facilities, mountains, and farmland).
    let q_county = q_game.selected;
    let q_anchor = (q_game.anchor_x[q_county as usize], q_game.anchor_y[q_county as usize]);
    let mut open_spots = Vec::new();
    for dy in -4..=4i32 {
        for dx in -4..=4i32 {
            let nx = q_anchor.0 as i32 + dx;
            let ny = q_anchor.1 as i32 + dy;
            if nx > 2 && ny > 2 && nx < 60 && ny < 60 {
                let ni = ny as usize * 64 + nx as usize;
                let fl = q_game.kingdom.campaign.map.flags[ni];
                if q_game.kingdom.campaign.map.county[ni] == q_county
                    && (fl & (l2_kingdom::map::flags::SETTLEMENT
                        | l2_kingdom::map::flags::CASTLE
                        | l2_kingdom::map::flags::PLOT
                        | l2_kingdom::map::flags::FARMLAND
                        | l2_kingdom::map::flags::ROUGH
                        | l2_kingdom::map::flags::NO_COUNTY)) == 0
                {
                    let far_enough = open_spots
                        .iter()
                        .all(|&(ox, oy): &(u8, u8)| (ox as i32 - nx).abs() + (oy as i32 - ny).abs() >= 3);
                    if far_enough {
                        open_spots.push((nx as u8, ny as u8));
                    }
                }
            }
        }
    }
    assert!(open_spots.len() >= 3, "expected at least 3 well-spaced open tiles in Raw Sienna");
    let shield = q_game.kingdom.realms[q_game.player as usize].shield_index;
    let specs: [([i32; 7], i32); 3] = [
        ([0, 0, 0, 0, 0, 80, 0], 80),           // Small (size_class 0 -> 1 Archer, NO horse!)
        ([0, 0, 0, 240, 180, 0, 0], 420),       // Medium (size_class 1 -> 2 Swordsman+Pikeman, NO horse!)
        ([0, 160, 240, 360, 0, 0, 0], 760),     // Large (size_class 2 -> 3 foot soldiers, NO horse!)
    ];
    let mut spawned_ids = Vec::new();
    for (idx, (troops, men)) in specs.into_iter().enumerate() {
        let (ux, uy) = open_spots[idx];
        let mut u = l2_kingdom::Unit::new(l2_kingdom::UnitKind::Army, q_game.player, ux, uy);
        u.owner_is_human = true;
        u.shield = shield;
        u.facing = 3;
        u.county = q_county;
        u.home_county = q_county;
        u.men = men;
        u.troops = troops;
        u.moving = false;
        u.sub_tile = 0;
        assert_eq!(u.size_class(), idx, "expected size_class {idx} for {men} men");
        spawned_ids.push(q_game.kingdom.campaign.units.spawn(u));
    }
    let px_quaintville_armies = render_screen(&mut q_map, None, &mut q_game);

    // Verify stationary armies render identically when unit.moving == false across phases,
    // while switching an army to moving (sub_tile = 6) animates its marching stride!
    let px_stationary_again = render_screen(&mut q_map, None, &mut q_game);
    assert_eq!(px_quaintville_armies, px_stationary_again, "stationary armies must remain completely still");
    if let Some(id) = spawned_ids[0] {
        if let Some(u) = q_game.kingdom.campaign.units.get_mut(id) {
            u.moving = true;
            u.sub_tile = 6;
        }
    }
    let px_moving_army = render_screen(&mut q_map, None, &mut q_game);
    assert_ne!(px_quaintville_armies, px_moving_army, "moving army must animate marching stride");

    // 8. Verify right-click Army info panel (3 distinct action icons + Disband confirmation!)
    //    AND Divide Army screen (+ adds to divided army, - removes, <</>> remove/add all!)
    let army_id = spawned_ids[1].expect("medium army spawned");
    let mut army_info = l2_game::screens::info::InfoScreen::new(l2_game::screens::info::Target::Unit(army_id));
    let px_army_info = render_screen(&mut army_info, Some(&mut q_map), &mut q_game);
    // Verify the 3 army action icons (Move, Disband, Split) are pairwise visually distinct!
    {
        let bx = l2_game::screens::info::BUTTON_X;
        let by = 2 * 16 + l2_game::screens::info::BUTTON_DY;
        let region_hash = |rgba: &[u8], x0: i32, y0: i32, w: i32, h: i32| -> u64 {
            let stride = 640 * scale * 4;
            let mut acc: u64 = 0xcbf29ce484222325;
            for dy in 0..(h as usize * scale) {
                let py = y0 as usize * scale + dy;
                let row = py * stride;
                for dx in 0..(w as usize * scale) {
                    let off = row + (x0 as usize * scale + dx) * 4;
                    for &b in &rgba[off..off + 4] {
                        acc ^= b as u64;
                        acc = acc.wrapping_mul(0x100000001b3);
                    }
                }
            }
            acc
        };
        let h0 = region_hash(&px_army_info, bx[0], by, 36, 36);
        let h1 = region_hash(&px_army_info, bx[1], by, 36, 36);
        let h2 = region_hash(&px_army_info, bx[2], by, 36, 36);
        assert_ne!(h0, h1, "Move and Disband army icons must be distinct");
        assert_ne!(h1, h2, "Disband and Split army icons must be distinct");
        assert_ne!(h0, h2, "Move and Split army icons must be distinct");

        // Clicking Disband button MUST open Confirm(Ask::DisbandArmy(army_id)) instead of immediately deleting!
        let t_disband = {
            let mut ctx = Ctx { game: &mut q_game, assets: &assets };
            army_info.handle(Event::Click { x: bx[1] + 18, y: by + 18 }, &mut ctx)
        };
        assert_eq!(
            t_disband,
            Transition::Push(ScreenId::Confirm(l2_game::screens::confirm::Ask::DisbandArmy(army_id))),
            "clicking Disband must ask for confirmation before disbanding the army"
        );
        assert!(q_game.kingdom.campaign.units.get(army_id).is_some(), "army must still exist before confirming disband");
    }

    // Divide Army screen: verify + adds to divided army, >> adds all, - removes 1, << removes all!
    let mut divide_scr = l2_game::screens::divide::DivideScreen::new(army_id);
    {
        let mut ctx = Ctx { game: &mut q_game, assets: &assets };
        divide_scr.update(&mut ctx);
        // Medium army has 240 Swordsmen (row 3) and 180 Pikemen (row 4).
        let plus_r3 = l2_game::screens::divide::native_row_button(3, 2);
        let add_all_r4 = l2_game::screens::divide::native_row_button(4, 3);
        let minus_r3 = l2_game::screens::divide::native_row_button(3, 1);
        let rem_all_r4 = l2_game::screens::divide::native_row_button(4, 0);

        // Clicking + on row 3 (Swordsmen) must ADD 1 to daughter (divided army)!
        divide_scr.handle(Event::Click { x: plus_r3.x + 10, y: plus_r3.y + 10 }, &mut ctx);
        divide_scr.handle(Event::Release { x: plus_r3.x + 10, y: plus_r3.y + 10 }, &mut ctx);
        assert_eq!(divide_scr.basket().daughter[3], 1, "clicking + must add troops to the divided army");
        assert_eq!(divide_scr.basket().parent[3], 239);

        // Clicking >> on row 4 (Pikemen) must move ALL 180 Pikemen to daughter!
        divide_scr.handle(Event::Click { x: add_all_r4.x + 10, y: add_all_r4.y + 10 }, &mut ctx);
        divide_scr.handle(Event::Release { x: add_all_r4.x + 10, y: add_all_r4.y + 10 }, &mut ctx);
        assert_eq!(divide_scr.basket().daughter[4], 180, "clicking >> must add all troops of that type to divided army");
        assert_eq!(divide_scr.basket().parent[4], 0);

        // Clicking - on row 3 removes 1 back to original!
        divide_scr.handle(Event::Click { x: minus_r3.x + 10, y: minus_r3.y + 10 }, &mut ctx);
        divide_scr.handle(Event::Release { x: minus_r3.x + 10, y: minus_r3.y + 10 }, &mut ctx);
        assert_eq!(divide_scr.basket().daughter[3], 0, "clicking - must remove 1 back to original");

        // Clicking << on row 4 removes all back to original, then re-split half so screenshot looks great!
        divide_scr.handle(Event::Click { x: rem_all_r4.x + 10, y: rem_all_r4.y + 10 }, &mut ctx);
        divide_scr.handle(Event::Release { x: rem_all_r4.x + 10, y: rem_all_r4.y + 10 }, &mut ctx);
        assert_eq!(divide_scr.basket().daughter[4], 0, "clicking << must remove all back to original");

        // Add all Pikemen to divided army for the visual screenshot
        divide_scr.handle(Event::Click { x: add_all_r4.x + 10, y: add_all_r4.y + 10 }, &mut ctx);
        divide_scr.handle(Event::Release { x: add_all_r4.x + 10, y: add_all_r4.y + 10 }, &mut ctx);
    }
    let px_divide_army = render_screen(&mut divide_scr, Some(&mut q_map), &mut q_game);

    // 9. Place a Royal Castle (tier 5) on Raw Sienna's castle plot to visually verify photorealistic campaign castle!
    if let Some(plot) = l2_kingdom::map::castle_tile(&q_game.kingdom.campaign.map, q_county) {
        let px_c = plot % l2_kingdom::map::MAP_DIM;
        let py_c = plot / l2_kingdom::map::MAP_DIM;
        for dy in 0..2usize {
            for dx in 0..2usize {
                let ti = (py_c + dy) * l2_kingdom::map::MAP_DIM + (px_c + dx);
                q_game.kingdom.campaign.map.terrain[ti] = 0x19; // Tier 5 Royal Castle
                q_game.kingdom.campaign.map.flags[ti] |= l2_kingdom::map::flags::SETTLEMENT;
            }
        }
        q_game.kingdom.counties[q_county as usize].castle_type = 5;
        q_game.kingdom.counties[q_county as usize].castle_degraded = 0;
    }
    let px_campaign_castle = render_screen(&mut q_map, None, &mut q_game);

    // 10. Test Castle Upgrade Pending (Stone -> Royal without materials), clickable cancel badge,
    //     Under-Construction sprite, and Battle-Damaged sprite!
    let px_castle_pending;
    let px_castle_building;
    let px_castle_damaged;
    {
        // Start with a completed Stone Castle (tier 4) and insufficient stone/wood
        l2_kingdom::map::stamp_castle_terrain(&mut q_game.kingdom.campaign.map, q_county, 4);
        {
            let c = &mut q_game.kingdom.counties[q_county as usize];
            c.castle_type = 4;
            c.castle_building = 0;
            c.castle_degraded = 0;
            c.castle_percent = 100;
            let owner = c.owner as usize;
            q_game.kingdom.realms[owner].wood = 100;
            q_game.kingdom.realms[owner].stone = 100;
        }
        let px_stone_before = render_screen(&mut q_map, None, &mut q_game);

        // Order upgrade Stone Castle (4) -> Royal Castle (5) with insufficient materials!
        {
            let mut ctx = Ctx { game: &mut q_game, assets: &assets };
            let res = ctx.issue(l2_game::command::OrderCastle { county: q_county, castle: 5 });
            assert_eq!(res, l2_game::command::Castled::Ordered);
        }
        px_castle_pending = render_screen(&mut q_map, None, &mut q_game);
        assert_ne!(
            px_stone_before, px_castle_pending,
            "pending castle upgrade must display the Materials Needed badge over the standing castle"
        );
        // Clicking the pending badge must open Confirm(Ask::CancelCastleUpgrade(q_county))!
        let badge_rect = {
            let ctx = Ctx { game: &mut q_game, assets: &assets };
            l2_game::screens::map::castle_pending_badge(&q_map, &ctx, q_county)
                .expect("pending upgrade badge must be visible")
                .0
        };
        let t_cancel = {
            let mut ctx = Ctx { game: &mut q_game, assets: &assets };
            q_map.handle(
                Event::Click {
                    x: badge_rect.x + badge_rect.w / 2,
                    y: badge_rect.y + badge_rect.h / 2,
                },
                &mut ctx,
            )
        };
        assert_eq!(
            t_cancel,
            Transition::Push(ScreenId::Confirm(
                l2_game::screens::confirm::Ask::CancelCastleUpgrade(q_county)
            )),
            "clicking the pending castle materials badge must ask to cancel the upgrade"
        );
        // Issuing CancelCastleOrder must restore Stone Castle (4) and refund delivered materials!
        {
            let mut ctx = Ctx { game: &mut q_game, assets: &assets };
            assert!(ctx.issue(l2_game::command::CancelCastleOrder { county: q_county }));
            assert_eq!(ctx.game.kingdom.counties[q_county as usize].castle_type, 4);
            assert_eq!(ctx.game.kingdom.counties[q_county as usize].castle_degraded, 0);
            let owner = ctx.game.kingdom.counties[q_county as usize].owner as usize;
            assert_eq!(ctx.game.kingdom.realms[owner].wood, 100, "wood refunded cleanly");
            assert_eq!(ctx.game.kingdom.realms[owner].stone, 100, "stone refunded cleanly");
        }

        // Now simulate Royal Castle actively under construction (materials arrived, 40% built)
        l2_kingdom::map::stamp_castle_terrain(&mut q_game.kingdom.campaign.map, q_county, 5);
        {
            let c = &mut q_game.kingdom.counties[q_county as usize];
            c.castle_type = 5;
            c.castle_building = 4;
            c.castle_degraded = l2_kingdom::siege::CASTLE_DEGRADED_BUILDING;
            c.castle_wood_owed = 0;
            c.castle_stone_owed = 0;
            c.castle_work_total = 1000;
            c.castle_work_left = 600;
            c.castle_percent = 40;
        }
        px_castle_building = render_screen(&mut q_map, None, &mut q_game);
        assert_ne!(px_campaign_castle, px_castle_building, "under-construction castle must render scaffolding sprite");

        // Now simulate Royal Castle battle-damaged after siege!
        {
            let c = &mut q_game.kingdom.counties[q_county as usize];
            c.castle_type = 5;
            c.castle_building = 0;
            c.castle_degraded = l2_kingdom::siege::CASTLE_DEGRADED_DAMAGED;
            c.castle_percent = 50;
        }
        px_castle_damaged = render_screen(&mut q_map, None, &mut q_game);
        assert_ne!(px_campaign_castle, px_castle_damaged, "damaged castle must render battle-damaged sprite");
        assert_ne!(px_castle_building, px_castle_damaged, "damaged and under-construction sprites must differ");
    }

    // 11. Barren field menu showing realistic Barren & Reclaim icons!
    let barren_tile = (0..l2_kingdom::map::MAP_TILES)
        .find(|&t| {
            q_game.kingdom.campaign.map.county[t] == q_county
                && q_game.kingdom.campaign.map.flags[t] & l2_kingdom::map::flags::FARMLAND != 0
        })
        .expect("farmland tile in county");
    q_game.kingdom.campaign.map.terrain[barren_tile] = 0x00; // Waste / Barren field
    let mut barren_info = l2_game::screens::info::InfoScreen::new(
        l2_game::screens::info::Target::Tile(barren_tile),
    );
    let px_barren_menu = render_screen(&mut barren_info, Some(&mut q_map), &mut q_game);

    // 12. Lords (Diplomacy) menu "Compare Lords" button -> Standings (Nobles) comparison screen!
    let mut diplo_scr = l2_game::screens::diplomacy::DiplomacyScreen::new();
    let px_diplo = render_screen(&mut diplo_scr, Some(&mut q_map), &mut q_game);
    let t_nobles = {
        let mut ctx = Ctx { game: &mut q_game, assets: &assets };
        let b = l2_game::screens::diplomacy::COMPARE_LORDS_BUTTON;
        diplo_scr.handle(Event::Click { x: b.x + b.w / 2, y: b.y + b.h / 2 }, &mut ctx)
    };
    assert_eq!(
        t_nobles,
        Transition::Push(ScreenId::Nobles),
        "clicking Compare Lords on the Lords/Diplomacy menu must open the Nobles comparison screen"
    );
    let mut nobles_scr = l2_game::screens::nobles::NoblesScreen::new();
    let px_nobles = render_screen(&mut nobles_scr, None, &mut q_game);

    if let Some(dir) = &dump_dir {
        dump_rgba_ppm(640 * scale, 480 * scale, &px_map, dir, "01_campaign_map");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_campaign_select, dir, "02_campaign_select");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_custom_maps, dir, "03_custom_maps");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_smithy, dir, "04_blacksmith_screen");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_village, dir, "05_village_screen");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_barracks, dir, "06_barracks_armoury");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_barracks_rack, dir, "07_barracks_rack_open");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_castle_royal, dir, "08_castle_builder_royal");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_castle_motte, dir, "09_castle_builder_motte");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_raise_army, dir, "10_raise_army_screen");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_quaintville, dir, "11_quaintville_map");
        dump_rgba_ppm(640 * scale, 480 * scale, &after_scroll, dir, "12_custom_maps_scrolled");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_merchant, dir, "13_merchant_screen");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_castle_palisade, dir, "14_castle_builder_palisade");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_castle_keep, dir, "15_castle_builder_keep");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_castle_stone, dir, "16_castle_builder_stone");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_quaintville_armies, dir, "17_map_armies_and_mine");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_campaign_setup, dir, "18_campaign_setup_menu");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_army_info, dir, "19_army_info_menu");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_divide_army, dir, "20_divide_army_screen");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_campaign_castle, dir, "21_campaign_map_castle");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_barren_menu, dir, "22_barren_field_menu");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_castle_pending, dir, "24_castle_upgrade_pending");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_castle_building, dir, "25_castle_under_construction");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_castle_damaged, dir, "26_castle_damaged");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_diplo, dir, "28_diplomacy_compare_lords");
        dump_rgba_ppm(640 * scale, 480 * scale, &px_nobles, dir, "29_nobles_standings");
    }
}
