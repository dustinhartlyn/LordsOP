#![allow(unused_imports)]
use super::*;
use super::units::*;
use super::*;

/// What a settlement click switched, in words. **Ours** — the original enqueues
/// one of `L2.eng`'s "mining stopped / started" messages instead.
pub(crate) fn toggle_name(what: industry::MapToggle) -> &'static str {
    match what {
        industry::MapToggle::Industry(c) => match c {
            l2_kingdom::Commodity::Wood => "WOOD CUTTING",
            l2_kingdom::Commodity::Iron => "IRON MINING",
            l2_kingdom::Commodity::Weapons => "THE SMITHY",
            l2_kingdom::Commodity::Stone => "STONE QUARRYING",
        },
        industry::MapToggle::Castle => "CASTLE BUILDING",
    }
}

pub(crate) fn field_colour(ink: &Ink, kind: FieldType) -> u8 {
    match kind {
        FieldType::Grain => ink.good,
        FieldType::Pasture => ink.highlight,
        FieldType::Fallow => ink.dim,
        FieldType::Reclaiming => ink.panel,
        FieldType::Waste => ink.bad,
    }
}

/// Screen_DrawEndTurn 0x0041A734: `Ui_DrawCentred(…, &g_fontSmall, 0x16)` [V].
pub(crate) const END_TURN_INK: u8 = 0x16;

pub(crate) fn fill_clipped(canvas: &mut Canvas, x: i32, y: i32, side: i32, colour: u8, clip: Clip) {
    for yy in y..y + side {
        for xx in x..x + side {
            if clip.contains(xx, yy) {
                canvas.set(xx as usize, yy as usize, colour);
            }
        }
    }
}

/// **The File / Options / Help titles are drawn now**, out of `L2.eng` groups
/// 1, 2 and 3 index 0, measured the way `Ui_DrawMenuTitles` (`0x0040C5B0`)
/// measures them — see [`menubar`](crate::screens::menubar). This comment used
/// to say they were not, which was true and was nineteen input arms.
///
/// * **the treasury is a count, not a caption**: `Ui_DrawCount(gold, 0, …)`
///   draws the number and then `L2.eng` group 8's *"Crown."* / *"Crowns."*. We
///   drew the word `GOLD`, which is not in `L2.eng` at all.
///
/// `docs/symbols.md` `0x005AF8F0`,
///   gives `fntl2_14.pl8` a buffer of `0x36B0` bytes, which is exactly
///   `g_fontHeading - g_fontBody`.
///
/// `Screen_DrawMenuBar` is **not the campaign map's painter**. Its guard is a
/// list of screen ids it *refuses* — `0x08 … 0x0D`, `0x17`, `0x1B … 0x20`,
/// `0x22`, `0x2C … 0x2F` — and `0x29`, `0x2A` and `0x2B`, the three battle
/// screens, are in none of them. **[V]** So the bar is up through a battle, and
/// the function carries the difference itself:
pub(crate) fn draw_menu_bar(canvas: &mut Canvas, ctx: &Ctx, battle: bool) {
    let ink = &ctx.assets.ink;
    let game = &ctx.game;
    let k = &game.kingdom;

    if ctx.assets.is_original() && canvas.has_detail() {
        crate::original::ui_chrome::bar_chrome(canvas, canvas.width as i32, TOP_BAR);
        let mut slot = 0;
        for id in 1..k.realms.len() {
            if battle {
                break;
            }
            if turn::realm_turn_ended(game, id) {
                continue;
            }
            let raw = game.realm_colour.get(id).copied().unwrap_or(0);
            let colour = chrome::realm_colour(raw);
            crate::original::ui_chrome::mini_shield(
                canvas,
                270 + 16 * slot as i32,
                3,
                15,
                17,
                usize::from(colour.saturating_sub(1)),
            );
            slot += 1;
        }
    } else {
        match &ctx.assets.chrome {
            Some(c) => {
                c.draw_menu_bar_background(canvas);
                crate::screens::siege::bevel_rect(canvas, 0, 0, 0x280, 0x18);
                let mut slot = 0;
                for id in 1..k.realms.len() {
                    if battle {
                        break;
                    }
                    if turn::realm_turn_ended(game, id) {
                        continue;
                    }
                    let raw = game.realm_colour.get(id).copied().unwrap_or(0);
                    let colour = chrome::realm_colour(raw);
                    c.draw_banner(canvas, slot, colour);
                    slot += 1;
                }
            }
            None => widget::panel(canvas, ink, Rect::new(0, 0, canvas.width as i32, TOP_BAR)),
        }
    }

    // `Screen_DrawMenuBar` touches neither `DAT_005AEA40` nor `DAT_0058FE2C`
    // around these three, so it is the ordinary embossed body pen — the same
    // one `menubar::draw_titles` uses two lines below.
    let pen = crate::shell::Pen {
        assets: &ctx.assets.shell,
        ink,
        chrome: ctx.assets.chrome.as_ref(),
        shadow: Some(font::SHADOW),
        caps: None,
    };

    if !battle {
        // `Ui_DrawYear(g_year, 0x168, 6, 3)` — style 3 is
        // `Ui_DrawNumber(year, ' ', &DAT_004D41F0, x, y, &g_fontBody, 0x3F)`,
        // the bare number with a leading and a trailing space and no BC/AD.
        let after_year = pen.year(canvas, CLOCK_X, CLOCK_Y, k.year, 3, font::TEXT);
        // **`g_penAdvance` is a width and `Pen::year` returns an absolute x** —
        // the confusion `docs/decisions.md` C61 records four agents making seven
// times. The subtraction is written out.
        let advance = after_year - CLOCK_X;
        let season = season_text(ctx.assets, k.season);
        pen.body(canvas, SEASON_X + advance, CLOCK_Y, &season, font::TEXT);
    }
    // `Ui_DrawCount(g_realms[g_localPlayer].gold, 0, 500, 6, &g_fontBody, 0x3F)`
    // — the number, then group 8 index 0 or 1, *"Crown."* or *"Crowns."*.
    pen.count(canvas, GOLD_X, CLOCK_Y, game.gold(), GOLD_NOUN, font::TEXT);

    menubar::draw_titles(ctx, canvas, None);

    if game.prefs.debug_overlay {
        text::draw(canvas, 6, 28, &format!("TURN {}", k.turn_count), ink.dim);
        let held = format!("COUNTIES {}/{}", game.owned_by(game.player), k.county_count);
        text::draw(canvas, 6, 38, &held, ink.dim);
    }
}

pub(crate) fn draw_right_panel(screen: &MapScreen, canvas: &mut Canvas, ctx: &Ctx) {
    if ctx.assets.is_original() {
        super::sidebar::draw(screen, canvas, ctx);
        return;
    }

    let ink = &ctx.assets.ink;
    let game = &ctx.game;
    let k = &game.kingdom;
    let own = game.selected != 0
        && (game.selected as usize) < k.counties.len()
        && k.counties[game.selected as usize].owner == game.player;

    match &ctx.assets.chrome {
        Some(c) => {
            c.draw_right_panel(canvas, own);
        }
        None => widget::panel(canvas, ink, PANEL),
    }

    if let Some(m) = &screen.minimap {
        let owner = |county: u8| -> u8 {
            let id = county as usize;
            if id == 0 || id >= k.counties.len() {
                return 0;
            }
            match k.counties[id].owner as usize {
                0 => 0,
                realm => chrome::realm_colour(game.realm_colour.get(realm).copied().unwrap_or(0)),
            }
        };
        let band = |county: u8| -> Option<u8> {
            let id = county as usize;
            let c = k.counties.get(id)?;
            if id == 0 || c.owner != game.player {
                return None;
            }
            let bands = c.minimap_bands_with(game.debug_keys.food_bands);
            Some(match screen.minimap_mode {
                MinimapMode::Labour => bands.labour,
                MinimapMode::Food => bands.food,
                MinimapMode::Happiness => bands.happiness,
                MinimapMode::Owner => return None,
            })
        };
        let tint = match screen.minimap_mode {
            MinimapMode::Owner => MinimapTint::Owner(&owner),
            _ => MinimapTint::Rating(&band),
        };
        chrome::draw_minimap(canvas, m, game.selected, &tint);
        if let Some(c) = &ctx.assets.chrome {
            c.draw_minimap_side(canvas, screen.minimap_mode);
            c.draw_minimap_badge(canvas, screen.minimap_mode);
        }
    } else {
        text::draw_centred(canvas, PANEL_X + PANEL_W / 2, 84, "NO MINIMAP", ink.dim);
    }

    // **The county strip, at the original's own coordinates.** `Misc_cty` frame
    // 55 is the 162 x 94 plate at (478, 156) and `CountyStrip_Draw`
    // (`0x0040F7D3`) fills it: the county's name, its population and happiness,
    // the tax rate, the achieved ration — red when it is not the wanted one —
    if game.selected != 0 {
        county::draw_strip(ctx, canvas, game.selected, None);
    } else if game.prefs.debug_overlay {
        text::draw_centred(canvas, PANEL_X + 80, 200, "NO COUNTY SELECTED", ink.dim);
    }

    // **Ours, and it should look it.** `0x00438E3B` turns the 162 x 128 plate
    // at y = 302 into two columns of job rows — farm jobs left of x = 560,
    // industry right of it — and a click opens the job popup for that job
    // (`docs/screens-county.md` §2.4). We do not lay those rows out yet, so the
    // plate carries a dark box of ours with the county's stores in it
    // one status line this interface has. A stub that says so beats one that
    // looks finished.
    let x = PANEL_X + 8;
    if game.prefs.debug_overlay {
        text::draw(canvas, x, chrome::PANEL_OWN_C_Y + 110, &screen.status, ink.dim);
    }

    // The original's words for these buttons are the tooltip layer's
    // (`FUN_00476E95`, group 220), which is not built.
    if let (Focus::Sidebar(i), true) = (screen.focus, game.prefs.debug_overlay) {
        let r = SIDEBAR_BUTTONS[i].rect();
        widget::frame(canvas, r, ink.highlight);
        text::draw_centred(canvas, r.centre_x(), r.y - 10, SIDEBAR_BUTTONS[i].name, ink.highlight);
    }

    // `Screen_DrawEndTurn` (`0x0041A734`):
    //
    // `Ui_DrawCentred(4, 0, 0x1DE, 0x1CE, 0xA2, &g_fontSmall, 0x16)` — `L2.eng`
    // group 4, centred in 162 pixels at (478, 462), in the strip's own 9-pixel
    // font. We had it two lines lower and in words of ours.
    //
    // **The flag is `aiStep`, and it is a per-realm turn program counter rather
    // than a boolean.** `Turn_BeginPlayersTurn` sets every living realm's to 0
    // and a dead one's to 999; `AI_RunTurnStep` walks it up and parks it at 999
    // when that realm is finished; `Turn_End` (`0x0043AC23`) sets the local
    // player's to 999 the instant this button is clicked. So **999 means "this
    // realm's turn is over"**
    // the click
    //
    // **Two other things read the same flag.** `Screen_DrawMenuBar`'s banner
    // loop is `strength != 0 && aiStep < 999`, so each realm's banner vanishes
    // from the menu bar as that realm finishes its turn
    // the new one begins — reproduced in `draw_menu_bar`, through
    // `turn::realm_turn_ended`. And `FUN_0041A639`'s turn timer reads it too —
    // as one half of `DAT_0055403C < 1 || aiStep == 999`, which keeps the
    // timer up through the person's own turn *and* after he ends it. That one
    // is drawn by `Machine::draw`, not here, because the original calls it from
// the frame loop. See
    // `crate::turn_clock`. This paragraph used to say we had no turn timer, and
    // before that that we reproduced neither of the other two, and both times it
    // sat twenty lines from the draw it described as missing.
    //
    // `docs/draws-map.md` §5.11, `docs/decisions.md`
    // C152 and C158.
    // Screen_DrawEndTurn 0x0041A734 00410000.c:3856 `if (g_realms[g_localPlayer].aiStep < 999)` [V]
    if !turn::turn_in_flight(&ctx.game) {
        let end = if screen.focus == Focus::EndTurn && game.prefs.debug_overlay {
            ink.highlight
        } else {
            END_TURN_INK
        };
        let label = ctx.assets.shell.text(4, 0);
        let label = if label.is_empty() { "END TURN" } else { label };
        match ctx.assets.shell.small.as_ref() {
            // Ui_DrawCentred(4, 0, 0x1DE, 0x1CE, 0xA2, &g_fontSmall, 0x16), DAT_005AEA40 clear:
            // Ui_DrawText 0x00402637 embosses it (00400000.c:1136-1144) [V].
            Some(f) => {
                let x = PANEL_X + ((PANEL_W - f.width(label)) / 2).max(0);
                f.draw(canvas, x, 462, label, &font::Style::new(end));
            }
            None => county::strip_centred_at(ctx, canvas, PANEL_X, 462, PANEL_W, label, end),
        }
    }
}

/// Brief, stationary, non-blocking floating notification for workshop toggles
/// (mine, quarry, smithy, lumber camp, castle). Anchored above the clicked site
/// and fades out cleanly on its own without following the mouse or eating clicks.
pub(crate) fn draw_map_toast(screen: &MapScreen, canvas: &mut Canvas, ctx: &Ctx) {
    let Some(toast) = &screen.toast else { return };
    if toast.ticks_left == 0 {
        return;
    }
    let fade = if toast.ticks_left < 24 {
        f32::from(toast.ticks_left) / 24.0
    } else {
        1.0
    };
    let pen = crate::shell::Pen {
        assets: &ctx.assets.shell,
        ink: &ctx.assets.ink,
        chrome: ctx.assets.chrome.as_ref(),
        shadow: Some(font::SHADOW),
        caps: None,
    };
    let text_w = ctx
        .assets
        .shell
        .body
        .as_ref()
        .map_or_else(|| text::width(&toast.text), |f| f.width(&toast.text));
    let w = (text_w + 34).max(132).min(MAP_AREA.w - 16);
    let h = 26;
    // Slight gentle upward float during the final fade-out.
    let drift_y = ((1.0 - fade) * 6.0).round() as i32;
    let x = (toast.anchor.0 - w / 2).clamp(MAP_AREA.x + 8, MAP_AREA.x + MAP_AREA.w - w - 8);
    let y = (toast.anchor.1 - 38 - drift_y).clamp(MAP_AREA.y + 8, MAP_AREA.y + MAP_AREA.h - h - 8);

    if canvas.has_detail() {
        let a_bg = (228.0 * fade).round() as u8;
        let a_shd = (115.0 * fade).round() as u8;
        let a_gold = (224.0 * fade).round() as u8;
        let a_dark = (235.0 * fade).round() as u8;
        let a_dot = (245.0 * fade).round() as u8;
        // Soft ground shadow
        crate::original::ui_chrome::rule(canvas, x + 2, y + 3, w, h, [12, 9, 6, a_shd]);
        // Dark-oak plaque body
        crate::original::ui_chrome::rule(canvas, x, y, w, h, [34, 25, 17, a_bg]);
        // Subtle warm top highlight strip
        crate::original::ui_chrome::rule(canvas, x + 2, y + 2, w - 4, 2, [68, 52, 34, (140.0 * fade).round() as u8]);
        // Outer dark border & inner gilded gold bevel
        crate::original::ui_chrome::rule(canvas, x, y, w, 1, [16, 11, 7, a_dark]);
        crate::original::ui_chrome::rule(canvas, x, y + h - 1, w, 1, [16, 11, 7, a_dark]);
        crate::original::ui_chrome::rule(canvas, x, y, 1, h, [16, 11, 7, a_dark]);
        crate::original::ui_chrome::rule(canvas, x + w - 1, y, 1, h, [16, 11, 7, a_dark]);
        crate::original::ui_chrome::rule(canvas, x + 1, y + 1, w - 2, 1, [206, 166, 92, a_gold]);
        crate::original::ui_chrome::rule(canvas, x + 1, y + h - 2, w - 2, 1, [140, 108, 56, a_gold]);
        crate::original::ui_chrome::rule(canvas, x + 1, y + 1, 1, h - 2, [190, 152, 82, a_gold]);
        crate::original::ui_chrome::rule(canvas, x + w - 2, y + 1, 1, h - 2, [140, 108, 56, a_gold]);
        // Crisp status gem (emerald = enabled, warm amber = paused)
        let dot_rgb = if toast.enabled { [108, 212, 104] } else { [224, 148, 72] };
        let dx = x + 10;
        let dy = y + h / 2 - 3;
        crate::original::ui_chrome::rule(canvas, dx - 1, dy - 1, 8, 8, [18, 12, 8, a_dark]);
        crate::original::ui_chrome::rule(canvas, dx, dy, 6, 6, [dot_rgb[0], dot_rgb[1], dot_rgb[2], a_dot]);
        crate::original::ui_chrome::rule(canvas, dx + 1, dy + 1, 2, 2, [252, 250, 232, (200.0 * fade).round() as u8]);
        // Crisp high-res 3x TrueType text (only while readable during fade)
        if fade > 0.25 {
            let tx = x + 23;
            let ty = y + 6;
            pen.body(canvas, tx, ty, &toast.text, font::TEXT);
        }
    } else {
        let r = Rect::new(x, y, w, h);
        canvas.fill_rect(r.x, r.y, r.w, r.h, ctx.assets.ink.panel);
        widget::frame(canvas, r, ctx.assets.ink.highlight);
        text::draw_centred(canvas, r.centre_x(), r.y + 8, &toast.text, ctx.assets.ink.highlight);
    }
}

