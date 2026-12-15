#![allow(unused_imports)]
use super::*;
use super::helpers::*;
use super::*;
use super::ui::*;
use super::*;

pub(crate) fn draw_units(screen: &MapScreen, canvas: &mut Canvas, ctx: &Ctx, clip: Clip) {
    let ink = &ctx.assets.ink;
    for id in units_in_paint_order(ctx.game) {
        let Some(unit) = ctx.game.kingdom.campaign.units.get(id) else { continue };
        if ctx.game.hides_tile(l2_kingdom::map::index(unit.x, unit.y)) {
            continue;
        }
        let Some((cx, cy)) =
            campaign::tile_centre(screen.view, &screen.zoom, unit.x as usize, unit.y as usize)
        else {
            continue;
        };
        let h = unit_marker_half(&screen.zoom, unit);
        let debug = ctx.game.prefs.debug_overlay;
        let sprite = unit_sprite(&screen.zoom, ctx.game, id, unit);
        let tile = (unit.x as usize, unit.y as usize);
        let drawn = if unit.is_garrisoned() {
            false
        } else if canvas.has_detail()
            && screen.zoom.set == 0
            && matches!(unit.kind, l2_kingdom::UnitKind::Merchant | l2_kingdom::UnitKind::Transport)
        {
            let (ax, ay) = campaign::unit_anchor(screen.view, &screen.zoom, tile);
            let centre = (ax + sprite.walk.0 + sprite.nudge.0, ay + sprite.walk.1 + sprite.nudge.1);
            let walk_phase = if unit.sub_tile > 0 {
                ((unit.sub_tile as usize) / 2) & 3
            } else if unit.moving {
                sprite.frame & 3
            } else {
                0
            };
            super::detail::cart(canvas, centre, unit.facing, walk_phase, clip);
            true
        } else if canvas.has_detail()
            && screen.zoom.set == 0
            && matches!(unit.kind, l2_kingdom::UnitKind::Army | l2_kingdom::UnitKind::PeasantMob)
        {
            let (ax, ay) = campaign::unit_anchor(screen.view, &screen.zoom, tile);
            let centre = (ax + sprite.walk.0 + sprite.nudge.0, ay + sprite.walk.1 + sprite.nudge.1);
            let moving = unit.moving || unit.sub_tile > 0;
            let walk_phase = if unit.sub_tile > 0 {
                ((unit.sub_tile as usize) / 2) as u8
            } else if unit.moving {
                (sprite.frame & 7) as u8
            } else {
                0
            };
            super::detail::army(canvas, centre, unit, moving, walk_phase, clip);
            true
        } else if canvas.has_detail() && screen.zoom.set != 0 {
            if matches!(unit.kind, l2_kingdom::UnitKind::Merchant | l2_kingdom::UnitKind::Transport) {
                super::detail::cart_mini(canvas, (cx, cy), unit.facing, clip);
            } else {
                crate::original::ui_chrome::mini_shield(
                    canvas,
                    cx - 5,
                    cy - 6,
                    10,
                    12,
                    usize::from(unit.shield.saturating_sub(1)),
                );
            }
            true
        } else {
            campaign::draw_unit(canvas, &ctx.assets.map, screen.view, &screen.zoom, tile, sprite, clip)
        };
        // `Map_DrawArmies` (`0x00408438`): the banner follows the figure's blit.
        let banner = match unit.kind {
            l2_kingdom::UnitKind::Army => campaign::flag_frame(unit.shield, screen.flag_phase)
                .map(|f| (f, campaign::ARMY_BANNER_AT)),
            l2_kingdom::UnitKind::PeasantMob => Some((
                campaign::MOB_BANNER_FIRST_FRAME + (screen.flag_phase % campaign::FLAG_PHASES) as usize,
                campaign::MOB_BANNER_AT,
            )),
            _ => None,
        };
        if let (true, Some((frame, at))) = (drawn, banner) {
            if canvas.has_detail() && screen.zoom.set == 0 {
                let (ax, ay) = campaign::unit_anchor(screen.view, &screen.zoom, tile);
                let bx = ax + sprite.walk.0 + sprite.nudge.0 + 5;
                let by = ay + sprite.walk.1 + sprite.nudge.1 - 24;
                let f = if unit.kind == l2_kingdom::UnitKind::Army {
                    frame
                } else {
                    (screen.flag_phase % 8) as usize
                };
                super::detail::flag(canvas, (bx, by), f, clip);
            } else if !canvas.has_detail() {
                campaign::draw_unit_banner(
                    canvas, &ctx.assets.map, screen.view, &screen.zoom, tile, sprite, frame, at, clip,
                );
            }
        }
        if !drawn && (debug || !unit.is_garrisoned()) {
            let colour = ink.realm.get(unit.owner as usize).copied().unwrap_or(ink.dim);
            fill_clipped(canvas, cx - h - 1, cy - h - 1, h * 2 + 3, ink.background, clip);
            fill_clipped(canvas, cx - h, cy - h, h * 2 + 1, colour, clip);
            if unit.is_garrisoned() {
                fill_clipped(
                    canvas,
                    cx - h + 1,
                    cy - h + 1,
                    (h * 2 - 1).max(1),
                    ink.background,
                    clip,
                );
            }
        }
        if debug && screen.selected_unit == Some(id) {
            let r = h + 3;
            widget::frame(canvas, Rect::new(cx - r, cy - r, r * 2 + 1, r * 2 + 1), ink.highlight);
        }
        // is gone. The original marks a siege over the *castle*, not over the
        // army: `Flags1a.pl8` frame `0x82` with the seasons left under it,
        // `FUN_00407F82` called from `Sprite_TopIt`'s castle arm. It is built,
        // in [`draw_flags`], on the tile the original puts it on.
    }
}

/// **`FUN_004071A0`'s two flags** — the county town's owner-coloured banner and
/// the castle's garrison banner, both waving.
///
/// A player who has played the original: *"each county's town square would have
/// a coloured flag waving on it, and castles with armies in them have a flag."*
/// Both are in `FUN_004071A0` (`0x004071A0`), the pass `Map_DrawFrame` runs
/// between the terrain
/// **bank bit `0x80`** — which `County_FindTownTile` and `County_FindCastleTile`
/// set on their anchor quadrants. The branch inside then splits on plane 0:
///
/// **`docs/screens.md` §5 attributed all of this to `FUN_004081A6`, which is
/// not the flag at all** — it is the gold path-preview ball, and its `bank`
/// bit `0x40` is the path mark `Path_MarkPreviewTiles` sets. C49.
pub(crate) fn draw_flags(screen: &MapScreen, canvas: &mut Canvas, ctx: &Ctx, clip: Clip) {
    let k = &ctx.game.kingdom;
    let phase = screen.flag_phase;
    fn flag(screen: &MapScreen, canvas: &mut Canvas, ctx: &Ctx, clip: Clip, tile: usize, frame: usize) {
        let (x, y) = l2_kingdom::map::coords(tile);
        if canvas.has_detail() && screen.zoom.set == 0 {
            let (row, col) = campaign::tile_to_cell(x as usize, y as usize);
            let (sx, sy) = campaign::cell_to_screen(screen.view, &screen.zoom, row, col);
            let (dx, dy) = screen.zoom.flag_at;
            if super::detail::flag(canvas, (sx + dx - 2, sy + dy), frame, clip) {
                return;
            }
        }
        campaign::draw_flag(
            canvas,
            &ctx.assets.map,
            screen.view,
            &screen.zoom,
            (x as usize, y as usize),
            frame,
            clip,
        );
    }
    let lit = |tile: &usize| !ctx.game.hides_tile(*tile) && in_view(screen, *tile);
    for id in k.county_ids() {
        let county = &k.counties[id];
        let shield = k.realms.get(county.owner as usize).map_or(0, |r| r.shield_index);
        if let (Some(nw), Some(frame)) = (
            MapScreen::town_quadrant(ctx, id as u8, 0).filter(lit),
            campaign::flag_frame(shield, phase),
        ) {
            flag(screen, canvas, ctx, clip, nw, frame);
        }
        // **It goes through its own painter**, because its offset is not the
        // banner's: `(+0x10, −0x12)` at the near zoom against the banner's
        // `(+0x1A, −0x1C)`. Sharing [`campaign::draw_flag`] is how it came to be
        // ten pixels out.
        if county.mercenary_offer != 0 {
            if let Some(tile) = MapScreen::town_quadrant(ctx, id as u8, 2).filter(lit) {
                let (x, y) = l2_kingdom::map::coords(tile);
                if canvas.has_detail() {
                    if let Some((cx, cy)) = campaign::tile_centre(screen.view, &screen.zoom, x as usize, y as usize) {
                        let s = if screen.zoom.set == 0 { 18 } else { 10 };
                        crate::original::ui_chrome::icon_badge(canvas, cx - s / 2, cy - s - 2, s, s, 7);
                    }
                } else {
                    campaign::draw_mercenary_marker(
                        canvas,
                        &ctx.assets.map,
                        screen.view,
                        &screen.zoom,
                        (x as usize, y as usize),
                        clip,
                    );
                }
            }
        }
        // Clickable "Materials Needed / Upgrade Pending" badge over castles waiting to start
        // construction (drawn even without a garrison so the player can always see & cancel it).
        if canvas.has_detail() {
            if let Some((badge, needs_materials)) =
                castle_pending_badge(screen, ctx, id as u8)
            {
                if clip.contains(badge.x + badge.w / 2, badge.y + badge.h / 2) {
                    crate::original::ui_chrome::castle_materials_badge(
                        canvas,
                        badge.x,
                        badge.y,
                        badge.w,
                        badge.h,
                        needs_materials,
                    );
                }
            }
        }
        if county.castle_type == 0 || county.garrison_unit == 0 {
            continue;
        }
        let castle = MapScreen::settlements(ctx, id as u8)
            .into_iter()
            .find(|&t| industry::map_toggle_for_graphic(k.campaign.map.terrain[t])
                == Some(industry::MapToggle::Castle));
        let Some(tile) = castle.filter(lit) else { continue };
        // **The besieger's mark goes first, under the garrison's banner** —
        // `Sprite_TopIt` calls `FUN_00407F82` before it sets the banner's frame,
        // and it reads the *besieging* unit through the garrison:
        //
        // ```c
        // besieger = g_units[county.garrisonUnit].besiegedBy;
        // if (besieger != 0 && g_mapZoom == 0)
        //     FUN_00407f82(g_units[besieger].siegeSeasonsLeft, 8, -0x38);
        // ```
        let besieger = k.campaign.units.get(county.garrison_unit).map_or(0, |u| u.besieged_by);
        if besieger != 0 {
            let seasons =
                k.campaign.units.get(besieger as usize).map_or(0, |u| u.siege_seasons_left);
            draw_besieger_mark(screen, canvas, ctx, clip, tile, i32::from(seasons));
        }
        let garrison_shield =
            k.campaign.units.get(county.garrison_unit).map_or(0, |u| u.shield);
        let Some(frame) = campaign::flag_frame(garrison_shield, phase) else { continue };
        flag(screen, canvas, ctx, clip, tile, frame);
    }
}

/// Screen rectangle and material-shortage state for the clickable "Materials Needed / Pending
/// Upgrade" badge over a player-owned castle whose build/upgrade has not begun construction yet.
pub fn castle_pending_badge(
    screen: &MapScreen,
    ctx: &Ctx,
    county_id: u8,
) -> Option<(Rect, bool)> {
    let k = &ctx.game.kingdom;
    let c = k.counties.get(county_id as usize)?;
    if c.owner != ctx.game.player
        || c.castle_type == 0
        || c.castle_degraded != l2_kingdom::siege::CASTLE_DEGRADED_BUILDING
    {
        return None;
    }
    let needs_materials = industry::castle_materials_percent(c) < 100;
    let not_started = needs_materials
        || (c.castle_percent == 0 && c.castle_work_left == c.castle_work_total);
    if !not_started {
        return None;
    }
    let tile = l2_kingdom::map::castle_tile(&k.campaign.map, county_id)?;
    if ctx.game.hides_tile(tile) {
        return None;
    }
    let (tx, ty) = l2_kingdom::map::coords(tile);
    let (cx, cy) = campaign::tile_centre(screen.view, &screen.zoom, tx as usize, ty as usize)?;
    let (w, h, dx, dy) = if screen.zoom.set == 0 {
        (28, 28, 12, -36)
    } else {
        (18, 18, 4, -18)
    };
    Some((Rect::new(cx + dx, cy + dy, w, h), needs_materials))
}

/// **`FUN_00407F82`'s two draws** — the mark, then the count under it.
///
/// `&g_fontBody`, colour `0xF9`, and **flat** — `DAT_005AEA40 = 1` is set for
/// the `Ui_DrawNumberRight` and cleared after it, which is the emboss kill, so
/// this is not the map's ordinary shadowed body text.
pub(super) fn draw_besieger_mark(
    screen: &MapScreen,
    canvas: &mut Canvas,
    ctx: &Ctx,
    clip: Clip,
    tile: usize,
    seasons: i32,
) {
    let (x, y) = l2_kingdom::map::coords(tile);
    let pen = Pen {
        assets: &ctx.assets.shell,
        ink: &ctx.assets.ink,
        chrome: ctx.assets.chrome.as_ref(),
        shadow: None,
        caps: None,
    };
    if canvas.has_detail() {
        if screen.zoom.id != campaign::NEAR.id {
            return;
        }
        let (row, col) = campaign::tile_to_cell(x as usize, y as usize);
        let (sx, sy) = campaign::cell_to_screen(screen.view, &screen.zoom, row, col);
        let (bx, by) = (sx + screen.zoom.besieger_at.0, sy + screen.zoom.besieger_at.1);
        if clip.contains(bx + 12, by + 12) {
            crate::original::ui_chrome::panel(
                canvas,
                bx,
                by,
                24,
                24,
                crate::original::ui_chrome::Surface::DarkOak,
                crate::original::ui_chrome::Border::Gold,
            );
            pen.number_centred(canvas, bx, by + 6, 24, seasons, ' ', " ", font::HIGHLIGHT);
        }
        return;
    }
    let Some((nx, ny, w)) = campaign::besieger_marker(
        canvas,
        &ctx.assets.map,
        screen.view,
        &screen.zoom,
        (x as usize, y as usize),
        clip,
    ) else {
        return;
    };
    // `Ui_DrawNumberRight(seasons, ' ', " ", …)`, and both of those are the
    // call site's: `DAT_004D2094` is a single space.
    pen.number_centred(canvas, nx, ny, w, seasons, ' ', " ", campaign::BESIEGER_COUNT_INK);
}

/// Sprite_TopIt 0x004071A0 runs per tile Map_RenderIso 0x0040526E draws: rows
/// `view.row ..= +rows`, `cols` (+1 on an odd row) from `view.col`, as `campaign::draw`.
pub(crate) fn in_view(screen: &MapScreen, tile: usize) -> bool {
    let (x, y) = l2_kingdom::map::coords(tile);
    let (row, col) = campaign::tile_to_cell(x as usize, y as usize);
    let (v, z) = (screen.view, &screen.zoom);
    let span = if row & 1 == 1 { z.cols + 1 } else { z.cols };
    (v.row..=v.row + z.rows).contains(&row) && (v.col..v.col + span).contains(&col)
}

/// **`FUN_004071A0`'s farm arm — the cattle in the pastures.**
pub(crate) fn draw_herds(screen: &MapScreen, canvas: &mut Canvas, ctx: &Ctx, clip: Clip) {
    let map = &ctx.game.kingdom.campaign.map;
    if canvas.has_detail() {
        if screen.zoom.id == campaign::FAR.id { return; }
        let mut herds = screen.herds.borrow_mut();
        herds.sync(map);
        crate::screens::map::livestock::draw_all(
            &herds, canvas, ctx, screen.view, &screen.zoom, clip,
        );
        return;
    }
    for tile in 0..map.terrain.len() {
        if map.flags[tile] & l2_kingdom::map::flags::FARMLAND == 0 {
            continue;
        }
        if ctx.game.hides_tile(tile) || !in_view(screen, tile) {
            continue;
        }
        let (x, y) = l2_kingdom::map::coords(tile);
        campaign::draw_herd(
            canvas,
            &ctx.assets.map,
            screen.view,
            &screen.zoom,
            (x as usize, y as usize),
            map.terrain[tile],
            screen.herd_phase,
            clip,
        );
    }
}

/// **`Sprite_TopIt` (`0x004071A0`) arms 3 and 5c** — the tiles that carry the
/// damage animation. Plane 0 is tested `0x40` first, so a town tile never
/// reaches arm 3; arm 5c reads `(int)(char)industry[k].disabledSeasons`.
pub(crate) fn damage_tiles(screen: &MapScreen, ctx: &Ctx) -> Vec<usize> {
    use l2_kingdom::map::{flags, industry_state, SiteState};
    let k = &ctx.game.kingdom;
    let map = &k.campaign.map;
    let mut out: Vec<usize> = (0..map.terrain.len())
        .filter(|&t| map.flags[t] & (flags::CASTLE | flags::PLOT) == flags::PLOT)
        .filter(|&t| map.terrain[t] == BURNT_DWELLING)
        .collect();
    for site in &screen.industry_sites {
        let terrain = map.terrain.get(site.tile).copied().unwrap_or(0);
        if !matches!(industry_state(terrain), Some((_, SiteState::Wrecked))) {
            continue;
        }
        let shut = k.counties.get(site.county as usize)
            .map_or(0, |c| c.industry[site.commodity].disabled_seasons as i8);
        if shut >= 3 {
            out.push(site.tile);
        }
    }
    // Sprite_TopIt 0x004071A0 (00400000.c:4009): `g_optExploration == 1 && (bank & 0x20) == 0` hides it.
    out.retain(|&t| !ctx.game.hides_tile(t));
    out
}

/// `if (bVar2 != 0x13) return` in arm 3; `Unit_BurnDwelling` (`0x00468AE2`) writes it.
const BURNT_DWELLING: u8 = l2_kingdom::map::terrain::DWELLING_BURNT;

pub(crate) fn draw_damage(screen: &MapScreen, canvas: &mut Canvas, ctx: &Ctx, clip: Clip) {
    for tile in damage_tiles(screen, ctx) {
        let (x, y) = l2_kingdom::map::coords(tile);
        if canvas.has_detail() {
            if let Some((cx, cy)) = campaign::tile_centre(screen.view, &screen.zoom, x as usize, y as usize) {
                crate::original::ui_chrome::map_fire_plume(
                    canvas,
                    cx,
                    cy,
                    (screen.damage_counter as u32).wrapping_add(x as u32 * 7),
                    clip,
                );
            }
            continue;
        }
        campaign::draw_damage(
            canvas,
            &ctx.assets.map,
            screen.view,
            &screen.zoom,
            (x as usize, y as usize),
            screen.damage_counter,
            clip,
        );
    }
}

/// **`Path_MarkPreviewTiles` (`0x004A91BA`) and `Map_DrawPathMarker`** — the
/// gold balls along an ordered path.
///
/// The small dot is the fallback for an install with no `Flags1a.pl8`, and for
/// the placeholder assets the tests use — bright while the army can still reach
/// the tile this season, dim beyond that, greying at exactly the step the
/// original greys at. `docs/decisions.md` C21.
///
/// *"There is no red X when I click to tell an army to move."* `Screen_DrawWidgets`
/// (`0x004BA26E`) `0x10` arm is one statement, `Map_HoverUnitTarget()`. That calls
/// `Path_MarkPreviewTiles` (`0x004A91BA`), the binary's only writer of tile bank bit
/// `0x40`, and `Map_DrawPathMarker` (`0x004081A6`) clears the bit as it draws
/// (`bank = bank & 0xbf`), so the trail is one frame and only on screen `0x10`.
///
/// Every `g_flagsSheet` frame the binary names: `shield * 8 - 8 + phase` (`0x00 … 0x27`,
/// `Map_DrawArmies` `0x00408438`), `0x38 + cost` and `0x4E` (`Map_DrawPathMarker`),
/// `DAT_0057D390 + 0x79` (the peasant mob, `Map_DrawArmies`, C88), `0x81`
/// (`Pl8_DrawFrameClipped(g_flagsSheet, 0x81, …)`), `0x82` (`FUN_00407F82`). `FUN_00407E38`
/// takes a frame parameter and has 0 callers. No cross, no destination marker, and
/// `g_cursorByScreen[0x10]` (`0x004E3098`) is kind 14, `g_cursorScythe` (`0x004EABE4`) —
/// not `g_cursorCross` (`0x004E659C`). **[V]**, rule 5: we could not find it.
pub(crate) fn draw_path_preview(screen: &MapScreen, canvas: &mut Canvas, ctx: &Ctx, clip: Clip) {
    let ink = &ctx.assets.ink;
    let Some(sel) = screen.move_order.as_ref() else { return };
    let Some(unit) = ctx.game.kingdom.campaign.units.get(sel.unit) else { return };
    let left_at_start = unit.moves_left();
    for &(x, y) in &sel.path {
        let spent = sel.field.cost_to(x, y).unwrap_or(0);
        let in_range = spent <= left_at_start;
        let action = path_marker_is_action(&ctx.game.kingdom.campaign.map, x, y);
        if canvas.has_detail() {
            if let Some((cx, cy)) = campaign::tile_centre(screen.view, &screen.zoom, x as usize, y as usize) {
                let rgba = if action {
                    [236, 68, 52, 250]
                } else if in_range {
                    [246, 206, 82, 250]
                } else {
                    [156, 152, 142, 215]
                };
                crate::original::ui_chrome::path_orb(canvas, cx, cy, rgba, action, clip);
            }
            continue;
        }
        let drawn = campaign::draw_path_marker(
            canvas,
            &ctx.assets.map,
            screen.view,
            &screen.zoom,
            (x as usize, y as usize),
            campaign::path_marker_frame(spent, in_range, action),
            clip,
        );
        if drawn {
            continue;
        }
        let Some((cx, cy)) = campaign::tile_centre(screen.view, &screen.zoom, x as usize, y as usize)
        else {
            continue;
        };
        let colour = if in_range { ink.highlight } else { ink.dim };
        fill_clipped(canvas, cx - 1, cy - 1, 3, colour, clip);
    }
}

/// The original's army panel is `UnitPanel_Draw` (`0x0041B19D`) with `L2.eng`
/// group 31's own field labels beside the record's offsets — *Wages*, *Formed*,
/// *Morale*, *N moves left.*, the supply line
/// `0x04`, it is a **shell**, and a right-click is how the original opens it —
/// which is a different gesture on a different screen from this one.
pub(crate) fn draw_unit_banner(screen: &MapScreen, canvas: &mut Canvas, ctx: &Ctx) {
    if !ctx.game.prefs.debug_overlay {
        return;
    }
    let Some(id) = screen.selected_unit else { return };
    let Some(unit) = ctx.game.kingdom.campaign.units.get(id) else { return };
    let ink = &ctx.assets.ink;
    let bar = Rect::new(0, NEAR.bottom() - 26, PANEL_X, 26);
    widget::panel(canvas, ink, bar);
    // `L2.eng` 31/22 prints `moveAllowance - movesUsed` as "moves left."
    let home = unit.home_county;
    text::draw(
        canvas,
        4,
        bar.y + 4,
        &format!(
            "#{id} {} - {} MEN, {} MOVES LEFT, MORALE {}",
            unit.kind.name().to_uppercase(),
            unit.men,
            unit.moves_left(),
            unit.morale,
        ),
        ink.text,
    );
    let where_to = if unit.besieging_county != 0 {
        format!("BESIEGING COUNTY {}", unit.besieging_county)
    } else if unit.garrison_county != 0 {
        format!("GARRISONING COUNTY {}", unit.garrison_county)
    } else if !unit.path.is_empty() {
        format!("{} STEPS TO GO", unit.path.len())
    } else {
        "IDLE - CLICK A TILE TO MARCH, A FOR ORDERS".into()
    };
    text::draw(canvas, 4, bar.y + 14, &format!("FROM COUNTY {home}. {where_to}"), ink.dim);
}


