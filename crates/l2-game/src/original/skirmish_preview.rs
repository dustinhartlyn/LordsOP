//! Cached 3x painterly miniature battlefield & siege castle preview renderer
//! for the Skirmish selection menu and Armies editor.

use std::cell::RefCell;

use l2_sim::{
    siege,
    terrain::{Battlefield, DIM, flag, id},
};
use l2_view::{Canvas, Clip, detail::SCALE};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use super::art_pack::{self, RawImage};
use super::ui_chrome::{self, Border, Surface};

#[derive(Clone, PartialEq, Eq)]
struct PreviewKey {
    kind: usize,
    row: usize,
    castle_level: Option<u8>,
    local_defends: bool,
    player_shield: usize,
    file: Option<String>,
    w: i32,
    h: i32,
}

struct PreviewCache {
    key: PreviewKey,
    pix: Pixmap,
}

thread_local! {
    static CACHE: RefCell<Option<PreviewCache>> = const { RefCell::new(None) };
}

/// Draw a live, framed 3x overhead map preview inside `(x, y, w, h)` logical pixels.
/// `build_field` is called lazily only on cache miss.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_skirmish_preview<F: FnOnce() -> Battlefield>(
    canvas: &mut Canvas,
    build_field: F,
    kind: usize,
    row: usize,
    castle_level: Option<u8>,
    local_defends: bool,
    player_shield: usize,
    file: Option<&str>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) {
    if !canvas.has_detail() || w <= 12 || h <= 12 {
        return;
    }

    // Carved dark-oak & riveted-gold map bezel around the preview
    ui_chrome::shadow(canvas, x, y, w, h);
    ui_chrome::panel(canvas, x, y, w, h, Surface::DarkOak, Border::RivetedGold);

    let ix = x + 4;
    let iy = y + 4;
    let iw = w - 8;
    let ih = h - 8;
    let pw = (iw as usize * SCALE) as u32;
    let ph = (ih as usize * SCALE) as u32;

    let key = PreviewKey {
        kind,
        row,
        castle_level,
        local_defends,
        player_shield,
        file: file.map(str::to_string),
        w: iw,
        h: ih,
    };

    CACHE.with(|slot| {
        let mut guard = slot.borrow_mut();
        let hit = guard.as_ref().is_some_and(|c| c.key == key);
        if !hit {
            let field = build_field();
            let mut pix = Pixmap::new(pw, ph).unwrap();
            if let Some(level) = castle_level {
                render_siege_preview(&mut pix, &field, level, local_defends, player_shield);
            } else {
                render_field_preview(&mut pix, &field, local_defends, player_shield);
            }
            *guard = Some(PreviewCache { key, pix });
        }
        if let Some(cache) = guard.as_ref() {
            let clip = Clip { x0: ix, y0: iy, x1: ix + iw, y1: iy + ih };
            canvas.blit_detail_opaque(cache.pix.data(), pw as usize, ix, iy, clip);
        }
    });
}

#[inline]
fn is_bridge_gfx(gfx: u8) -> bool {
    (0x8c..=0x9f).contains(&gfx)
}

#[inline]
fn is_rock_cell(terrain: u8, gfx: u8) -> bool {
    terrain == id::ROCKS
        || terrain == id::UNUSED6
        || (terrain == 0 && ((0x20..=0x3f).contains(&gfx) || (0x7c..=0x83).contains(&gfx)))
}

fn shield_banner_rgb(shield: usize) -> [u8; 3] {
    match shield % 5 {
        0 => [198, 46, 42],  // Crimson
        1 => [222, 178, 44], // Gold
        2 => [168, 174, 184], // Iron / Silver
        3 => [146, 68, 186], // Purple
        _ => [52, 114, 212], // Cobalt
    }
}

/// Overhead painterly preview of an open-field or grand-battle map.
fn render_field_preview(
    pix: &mut Pixmap,
    field: &Battlefield,
    local_defends: bool,
    player_shield: usize,
) {
    let pw = pix.width() as usize;
    let ph = pix.height() as usize;
    let grass = art_pack::grass();
    let water = art_pack::water();
    let canopy = art_pack::canopy();
    let rock = art_pack::rock();
    let earth = art_pack::earth();

    // Crop slight playable margin so terrain features fill the wide preview cleanly
    let (vx0, vy0, vx1, vy1) = (3.0f32, 4.0f32, 77.0f32, 76.0f32);
    let data = pix.data_mut();

    for py in 0..ph {
        let wy = vy0 + (py as f32 + 0.5) / ph as f32 * (vy1 - vy0);
        let cy = (wy as usize).min(DIM - 1);
        let row_off = py * pw;
        for px in 0..pw {
            let wx = vx0 + (px as f32 + 0.5) / pw as f32 * (vx1 - vx0);
            let cx = (wx as usize).min(DIM - 1);
            let c = field.at(cx, cy);

            let tx = px as i32 * 2;
            let ty = py as i32 * 2;

            let g0 = grass.sample_u8(tx, ty);
            let mut r = f32::from(g0[0]) * 0.96;
            let mut g = f32::from(g0[1]) * 1.00;
            let mut b = f32::from(g0[2]) * 0.94;

            // Gentle rolling elevation / sunlit pasture gradient
            let grad = 0.92 + 0.14 * (1.0 - (px as f32 / pw as f32 * 0.5 + py as f32 / ph as f32 * 0.5));
            r *= grad;
            g *= grad;
            b *= grad;

            // Check NW neighbor for subtle cast shadow from woods or highland rocks
            let nw_wood = cx > 0 && cy > 0 && field.at(cx - 1, cy - 1).terrain == id::WOODLAND;
            let nw_rock = cx > 0
                && cy > 0
                && (field.at(cx - 1, cy - 1).terrain == id::OBSTACLE
                    || is_rock_cell(field.at(cx - 1, cy - 1).terrain, field.at(cx - 1, cy - 1).gfx));

            if is_bridge_gfx(c.gfx) {
                let ea = earth.sample_u8(tx, ty);
                r = f32::from(ea[0]) * 1.18 + 24.0;
                g = f32::from(ea[1]) * 1.08 + 14.0;
                b = f32::from(ea[2]) * 0.92 + 4.0;
                // Bridge cross-plank ribs
                if (py % 5) == 0 {
                    r *= 0.72;
                    g *= 0.70;
                    b *= 0.68;
                }
            } else if c.terrain == id::WATER {
                let wt = water.sample_u8(tx, ty);
                // Check if shoreline (adjacent to non-water) for turquoise shallows
                let edge = (cx > 0 && field.at(cx - 1, cy).terrain != id::WATER)
                    || (cx + 1 < DIM && field.at(cx + 1, cy).terrain != id::WATER)
                    || (cy > 0 && field.at(cx, cy - 1).terrain != id::WATER)
                    || (cy + 1 < DIM && field.at(cx, cy + 1).terrain != id::WATER);
                let rip = (f32::from(wt[0]) - 120.0) * 0.22;
                if edge {
                    r = 66.0 + rip;
                    g = 128.0 + rip;
                    b = 148.0 + rip;
                } else {
                    r = 34.0 + rip;
                    g = 96.0 + rip;
                    b = 128.0 + rip;
                }
            } else if c.terrain == id::WOODLAND {
                let cp = canopy.sample_u8(tx, ty);
                r = f32::from(cp[0]) * 0.96;
                g = f32::from(cp[1]) * 1.04;
                b = f32::from(cp[2]) * 0.90;
            } else if c.terrain == id::OBSTACLE || is_rock_cell(c.terrain, c.gfx) {
                let rk = rock.sample_u8(tx, ty);
                r = f32::from(rk[0]) * 1.04 + 12.0;
                g = f32::from(rk[1]) * 1.02 + 10.0;
                b = f32::from(rk[2]) * 0.98 + 8.0;
            } else if c.terrain == id::LINE {
                let ea = earth.sample_u8(tx, ty);
                r = f32::from(ea[0]) * 1.06;
                g = f32::from(ea[1]) * 1.00;
                b = f32::from(ea[2]) * 0.88;
            } else if nw_wood || nw_rock {
                r *= 0.72;
                g *= 0.74;
                b *= 0.74;
            }

            // Soft darkened edge vignette framing the miniature map
            let vx = (px as f32 / pw as f32 - 0.5).abs() * 2.0;
            let vy = (py as f32 / ph as f32 - 0.5).abs() * 2.0;
            let vig = 1.0 - (vx.max(vy) - 0.86).max(0.0) * 1.6;
            r *= vig;
            g *= vig;
            b *= vig;

            let idx = (row_off + px) * 4;
            data[idx] = r.clamp(0.0, 255.0) as u8;
            data[idx + 1] = g.clamp(0.0, 255.0) as u8;
            data[idx + 2] = b.clamp(0.0, 255.0) as u8;
            data[idx + 3] = 255;
        }
    }

    // Draw clear deployment position markers (Defender = side0, Attacker = side4)
    let to_px = |gx: u8, gy: u8| -> (f32, f32) {
        let px = ((gx as f32 + 0.5 - vx0) / (vx1 - vx0)) * pw as f32;
        let py = ((gy as f32 + 0.5 - vy0) / (vy1 - vy0)) * ph as f32;
        (px.clamp(24.0, pw as f32 - 24.0), py.clamp(24.0, ph as f32 - 24.0))
    };
    let (def_x, def_y) = to_px(field.home_side0.0, field.home_side0.1);
    let (att_x, att_y) = to_px(field.home_side4.0, field.home_side4.1);
    let enemy_shield = if player_shield == 4 { 0 } else { 4 };
    let (def_rgb, att_rgb) = if local_defends {
        (shield_banner_rgb(player_shield), shield_banner_rgb(enemy_shield))
    } else {
        (shield_banner_rgb(enemy_shield), shield_banner_rgb(player_shield))
    };
    draw_deploy_marker(pix, def_x, def_y, def_rgb, local_defends, true);
    draw_deploy_marker(pix, att_x, att_y, att_rgb, !local_defends, false);
}

/// Overhead top-down architectural preview of a Siege Castle map over established painterly meadow grass
/// (matches the live 3x top-down Lords of the Realm II castle aesthetic).
fn render_siege_preview(
    pix: &mut Pixmap,
    field: &Battlefield,
    level: u8,
    local_defends: bool,
    player_shield: usize,
) {
    let pw = pix.width() as usize;
    let ph = pix.height() as usize;
    let stone = level >= 2;
    let grass = art_pack::grass();
    let rock = art_pack::rock();
    let water = art_pack::water();
    let earth = art_pack::earth();
    let oak = art_pack::ui_oak();
    let wheat = art_pack::wheat();

    // Locate full castle structure bounding box & build structural height map for SE cast shadows
    let mut bx0 = DIM;
    let mut by0 = DIM;
    let mut bx1 = 0usize;
    let mut by1 = 0usize;
    let mut heights = vec![0u8; DIM * DIM];

    for y in 0..DIM {
        for x in 0..DIM {
            let c = field.at(x, y);
            let imp = c.flags & flag::IMPASSABLE != 0;
            let is_struct = c.elevation > 0
                || c.flags & (siege::FLAG_WALL | siege::FLAG_DRAWBRIDGE | siege::FLAG_KEEP) != 0
                || c.surface == siege::SURFACE_WALL
                || c.surface == siege::SURFACE_RAMPART_WALK;
            if is_struct {
                bx0 = bx0.min(x);
                by0 = by0.min(y);
                bx1 = bx1.max(x);
                by1 = by1.max(y);
            }
            heights[y * DIM + x] = if c.surface == 7 {
                2
            } else if c.elevation == 11 {
                4
            } else if c.elevation == 4 {
                if imp { 5 } else { 4 }
            } else if c.elevation == 3 {
                3
            } else if c.elevation == 2 {
                if imp { 3 } else { 2 }
            } else if c.flags & siege::FLAG_WALL != 0 || c.surface == siege::SURFACE_WALL {
                2
            } else if c.elevation == 1 {
                1
            } else {
                0
            };
        }
    }
    if bx0 > bx1 {
        (bx0, by0, bx1, by1) = (32, 16, 48, 32);
    }

    // Detect 2x2 interior conical dome centers on stone castles
    let mut dome_mask = vec![false; DIM * DIM];
    if stone {
        let is_r = |x: usize, y: usize| {
            let c = field.at(x, y);
            c.elevation == 4 && c.flags & flag::IMPASSABLE != 0
        };
        let is_h = |x: usize, y: usize| {
            let c = field.at(x, y);
            c.elevation == 4 && c.flags & flag::IMPASSABLE == 0
        };
        for y in 2..DIM - 3 {
            for x in 2..DIM - 3 {
                if !dome_mask[y * DIM + x] && is_r(x, y) && is_r(x + 1, y) && is_r(x, y + 1) && is_r(x + 1, y + 1) {
                    let mut rh = 0;
                    for ry in y - 1..=y + 2 {
                        for rx in x - 1..=x + 2 {
                            if !((x..=x + 1).contains(&rx) && (y..=y + 1).contains(&ry)) && is_h(rx, ry) {
                                rh += 1;
                            }
                        }
                    }
                    if rh >= 9 {
                        for dy in 0..2 {
                            for dx in 0..2 {
                                dome_mask[(y + dy) * DIM + (x + dx)] = true;
                            }
                        }
                    }
                }
            }
        }
    }

    // Frame symmetrically around the castle plus south siege approach with true 1:1 tile proportions
    let cx_mid = (bx0 + bx1) as f32 * 0.5 + 0.5;
    let cy_mid = (by0 + by1) as f32 * 0.5 + 2.5;
    let aspect = pw as f32 / ph as f32;
    let needed_w = (bx1 - bx0) as f32 + 16.0;
    let needed_h = (by1 - by0) as f32 + 20.0;
    let span_y = needed_h.max(needed_w / aspect).clamp(32.0, 74.0);
    let span_x = (span_y * aspect).min(78.0);
    let vx0 = (cx_mid - span_x * 0.5).clamp(0.0, DIM as f32 - span_x);
    let vy0 = (cy_mid - span_y * 0.5).clamp(0.0, DIM as f32 - span_y);
    let vx1 = vx0 + span_x;
    let vy1 = vy0 + span_y;

    let data = pix.data_mut();
    for py in 0..ph {
        let wy = vy0 + (py as f32 + 0.5) / ph as f32 * (vy1 - vy0);
        let cy = (wy as usize).min(DIM - 1);
        let row_off = py * pw;
        for px in 0..pw {
            let wx = vx0 + (px as f32 + 0.5) / pw as f32 * (vx1 - vx0);
            let cx = (wx as usize).min(DIM - 1);
            let c = field.at(cx, cy);
            let impassable = c.flags & flag::IMPASSABLE != 0;
            let self_h = heights[cy * DIM + cx];
            let tx = px as i32 * 2;
            let ty = py as i32 * 2;

            let mut rgb: [f32; 3] = if c.flags & siege::FLAG_KEEP != 0 {
                [236.0, 194.0, 56.0] // Keep flag plinth (royal gold)
            } else if c.flags & siege::FLAG_DRAWBRIDGE != 0 || c.surface == siege::SURFACE_DRAWBRIDGE {
                let wd = oak.sample_u8(tx, ty);
                [f32::from(wd[0]) * 1.15 + 32.0, f32::from(wd[1]) * 0.92 + 12.0, f32::from(wd[2]) * 0.65]
            } else if c.flags & siege::FLAG_WALL != 0 || c.surface == siege::SURFACE_WALL {
                let wd = oak.sample_u8(tx, ty);
                [f32::from(wd[0]) * 0.72 + 18.0, f32::from(wd[1]) * 0.44 + 8.0, f32::from(wd[2]) * 0.30]
            } else if c.surface == 7 {
                // Golden thatched courtyard cottage
                let wh = wheat.sample_u8(tx, ty);
                [f32::from(wh[0]) * 0.65 + 118.0, f32::from(wh[1]) * 0.58 + 78.0, f32::from(wh[2]) * 0.42 + 18.0]
            } else if c.elevation == 11 {
                let rk = rock.sample_u8(tx, ty);
                [f32::from(rk[0]) * 0.72, f32::from(rk[1]) * 0.72, f32::from(rk[2]) * 0.76]
            } else if c.elevation == 4 {
                if stone {
                    if dome_mask[cy * DIM + cx] {
                        // Conical timber-and-slate dome roof inside round corner / barbican bastions
                        let wd = oak.sample_u8(tx, ty);
                        [f32::from(wd[0]) * 0.65 + 78.0, f32::from(wd[1]) * 0.56 + 44.0, f32::from(wd[2]) * 0.48 + 28.0]
                    } else if impassable {
                        // Bright dressed stone parapet / battlement coping
                        let rk = rock.sample_u8(tx, ty);
                        [f32::from(rk[0]) * 1.24 + 26.0, f32::from(rk[1]) * 1.24 + 26.0, f32::from(rk[2]) * 1.28 + 28.0]
                    } else {
                        // High walkable Keep & round bastion flagstones
                        let rk = rock.sample_u8(tx, ty);
                        [f32::from(rk[0]) * 1.06 + 14.0, f32::from(rk[1]) * 1.06 + 15.0, f32::from(rk[2]) * 1.10 + 18.0]
                    }
                } else if impassable {
                    // Wooden watchtower perimeter log rail
                    let wd = oak.sample_u8(tx, ty);
                    [f32::from(wd[0]) * 0.78 + 16.0, f32::from(wd[1]) * 0.52 + 8.0, f32::from(wd[2]) * 0.34]
                } else {
                    // Honey-oak wooden watchtower deck
                    let wd = oak.sample_u8(tx, ty);
                    [f32::from(wd[0]) * 1.10 + 68.0, f32::from(wd[1]) * 0.94 + 44.0, f32::from(wd[2]) * 0.68 + 16.0]
                }
            } else if c.elevation == 3 {
                if stone {
                    [156.0, 158.0, 162.0]
                } else {
                    [168.0, 134.0, 84.0]
                }
            } else if c.elevation == 2 {
                if stone {
                    let rk = rock.sample_u8(tx, ty);
                    if impassable {
                        // Outer crenellated stone battlement
                        [f32::from(rk[0]) * 1.18 + 22.0, f32::from(rk[1]) * 1.18 + 22.0, f32::from(rk[2]) * 1.20 + 22.0]
                    } else {
                        // 2-tile walkable stone rampart flagstones
                        [f32::from(rk[0]) * 0.92 + 8.0, f32::from(rk[1]) * 0.92 + 8.0, f32::from(rk[2]) * 0.94 + 8.0]
                    }
                } else if impassable {
                    // Sharpened upright wooden palisade log ring
                    let fx = wx.fract() - 0.5;
                    let fy = wy.fract() - 0.5;
                    let tip = (1.0 - (fx * fx + fy * fy).sqrt() * 2.0).clamp(0.0, 1.0);
                    [92.0 + tip * 96.0, 62.0 + tip * 82.0, 34.0 + tip * 56.0]
                } else {
                    // Dark timber rampart plank walkway
                    let wd = oak.sample_u8(tx, ty);
                    [f32::from(wd[0]) * 0.80 + 18.0, f32::from(wd[1]) * 0.54 + 8.0, f32::from(wd[2]) * 0.34]
                }
            } else if c.elevation == 1 {
                if stone {
                    let stripe = ((wx * 4.0 + wy * 4.0) as i32 & 1) == 0;
                    if stripe { [176.0, 176.0, 178.0] } else { [112.0, 112.0, 116.0] }
                } else {
                    let ea = earth.sample_u8(tx, ty);
                    [f32::from(ea[0]) * 1.04, f32::from(ea[1]) * 0.94, f32::from(ea[2]) * 0.74]
                }
            } else if c.surface == siege::SURFACE_WATER || c.terrain == id::WATER {
                // Filter out stray isolated 1-tile moat scatter dots so moat channels stay smooth
                let mut card_w = 0u8;
                if cx > 0 && (field.at(cx - 1, cy).surface == siege::SURFACE_WATER || field.at(cx - 1, cy).terrain == id::WATER) { card_w += 1; }
                if cx + 1 < DIM && (field.at(cx + 1, cy).surface == siege::SURFACE_WATER || field.at(cx + 1, cy).terrain == id::WATER) { card_w += 1; }
                if cy > 0 && (field.at(cx, cy - 1).surface == siege::SURFACE_WATER || field.at(cx, cy - 1).terrain == id::WATER) { card_w += 1; }
                if cy + 1 < DIM && (field.at(cx, cy + 1).surface == siege::SURFACE_WATER || field.at(cx, cy + 1).terrain == id::WATER) { card_w += 1; }
                if card_w == 0 {
                    let g0 = grass.sample_u8(tx, ty);
                    let grad = 0.92 + 0.14 * (1.0 - (px as f32 / pw as f32 * 0.5 + py as f32 / ph as f32 * 0.5));
                    [
                        f32::from(g0[0]) * 0.96 * grad,
                        f32::from(g0[1]) * 1.00 * grad,
                        f32::from(g0[2]) * 0.94 * grad,
                    ]
                } else {
                    let wt = water.sample_u8(tx, ty);
                    let edge = card_w < 4;
                    let rip = (f32::from(wt[0]) - 120.0) * 0.22;
                    if edge {
                        [44.0 + rip, 96.0 + rip, 110.0 + rip]
                    } else {
                        [20.0 + rip, 62.0 + rip, 90.0 + rip]
                    }
                }
            } else if c.gfx == 226 {
                [84.0, 86.0, 90.0] // Shadowed barbican archway
            } else {
                // Established sunlit painterly field grass (slightly trimmed inside bailey)
                let g0 = grass.sample_u8(tx, ty);
                let grad = 0.92 + 0.14 * (1.0 - (px as f32 / pw as f32 * 0.5 + py as f32 / ph as f32 * 0.5));
                let k = if c.surface == siege::SURFACE_BAILEY { 0.88 } else { 1.0 };
                [
                    f32::from(g0[0]) * 0.96 * grad * k,
                    f32::from(g0[1]) * 1.00 * grad * k,
                    f32::from(g0[2]) * 0.94 * grad * k,
                ]
            };

            // Directional NW->SE cast shadow from taller walls/towers onto lower grass/ramparts
            if self_h < 4 && cx > 0 && cy > 0 {
                let nw_h = heights[(cy - 1) * DIM + (cx - 1)];
                let nw2_h = if cx > 1 && cy > 1 { heights[(cy - 2) * DIM + (cx - 2)] } else { 0 };
                if nw_h > self_h || (nw2_h >= 4 && self_h == 0) {
                    rgb[0] *= 0.62;
                    rgb[1] *= 0.62;
                    rgb[2] *= 0.64;
                }
            }

            let idx = (row_off + px) * 4;
            data[idx] = rgb[0].clamp(0.0, 255.0) as u8;
            data[idx + 1] = rgb[1].clamp(0.0, 255.0) as u8;
            data[idx + 2] = rgb[2].clamp(0.0, 255.0) as u8;
            data[idx + 3] = 255;
        }
    }

    let to_px = |gx: f32, gy: f32| -> (f32, f32) {
        (
            (((gx - vx0) / (vx1 - vx0)) * pw as f32).clamp(24.0, pw as f32 - 24.0),
            (((gy - vy0) / (vy1 - vy0)) * ph as f32).clamp(24.0, ph as f32 - 24.0),
        )
    };

    // Draw clear Defender (inside castle) vs Attacker (south siege camp) deployment markers
    let (def_x, def_y) = to_px(field.home_side0.0 as f32 + 0.5, field.home_side0.1 as f32 + 0.5);
    let (att_x, att_y) = to_px(field.home_side4.0 as f32 + 0.5, field.home_side4.1 as f32 + 0.5);
    let enemy_shield = if player_shield == 4 { 0 } else { 4 };
    let (def_rgb, att_rgb) = if local_defends {
        (shield_banner_rgb(player_shield), shield_banner_rgb(enemy_shield))
    } else {
        (shield_banner_rgb(enemy_shield), shield_banner_rgb(player_shield))
    };
    draw_deploy_marker(pix, def_x, def_y, def_rgb, local_defends, true);
    draw_deploy_marker(pix, att_x, att_y, att_rgb, !local_defends, false);
}

fn draw_deploy_marker(
    pix: &mut Pixmap,
    cx: f32,
    cy: f32,
    rgb: [u8; 3],
    is_player: bool,
    is_defender: bool,
) {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    let rad = if is_player { 16.0 } else { 13.0 };

    // Drop shadow
    if let Some(r) = Rect::from_xywh(cx - rad + 2.0, cy - rad + 3.0, rad * 2.0, rad * 2.0) {
        if let Some(p) = PathBuilder::from_oval(r) {
            paint.set_color(Color::from_rgba8(10, 10, 10, 145));
            pix.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    // Colored team medallion with gold ring for player or iron ring for enemy
    if let Some(r) = Rect::from_xywh(cx - rad, cy - rad, rad * 2.0, rad * 2.0) {
        if let Some(p) = PathBuilder::from_oval(r) {
            paint.set_color(Color::from_rgba8(rgb[0], rgb[1], rgb[2], 238));
            pix.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
            let mut stroke = Stroke::default();
            stroke.width = if is_player { 3.5 } else { 2.4 };
            paint.set_color(if is_player {
                Color::from_rgba8(244, 208, 92, 255)
            } else {
                Color::from_rgba8(190, 186, 178, 225)
            });
            pix.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    }

    // Simple crisp glyph inside medallion: Shield for Defender, Crossed Swords for Attacker!
    let mut stroke = Stroke::default();
    stroke.width = 2.4;
    paint.set_color(Color::from_rgba8(252, 246, 224, 245));
    if is_defender {
        let mut pb = PathBuilder::new();
        pb.move_to(cx - 5.5, cy - 5.5);
        pb.line_to(cx + 5.5, cy - 5.5);
        pb.line_to(cx + 5.5, cy + 1.0);
        pb.line_to(cx, cy + 6.5);
        pb.line_to(cx - 5.5, cy + 1.0);
        pb.close();
        if let Some(p) = pb.finish() {
            pix.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    } else {
        for &(x0, y0, x1, y1) in &[
            (cx - 5.5, cy - 5.5, cx + 5.5, cy + 5.5),
            (cx + 5.5, cy - 5.5, cx - 5.5, cy + 5.5),
        ] {
            let mut pb = PathBuilder::new();
            pb.move_to(x0, y0);
            pb.line_to(x1, y1);
            if let Some(p) = pb.finish() {
                pix.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
            }
        }
    }
}

#[allow(dead_code, clippy::too_many_arguments)]
fn blit_mini(
    pix: &mut Pixmap,
    sheet: &RawImage,
    src_x: usize,
    src_y: usize,
    src_w: usize,
    src_h: usize,
    dst_x: i32,
    dst_y: i32,
    dst_w: i32,
    dst_h: i32,
) {
    let pw = pix.width() as i32;
    let ph = pix.height() as i32;
    let rx0 = dst_x.max(0);
    let ry0 = dst_y.max(0);
    let rx1 = (dst_x + dst_w).min(pw);
    let ry1 = (dst_y + dst_h).min(ph);
    if rx0 >= rx1 || ry0 >= ry1 {
        return;
    }
    let pitch = pw as usize;
    let dst = pix.data_mut();
    for py in ry0..ry1 {
        let v = (py - dst_y) as f32 / dst_h as f32;
        let sy = src_y + ((v * src_h as f32) as usize).min(src_h - 1);
        let row_dst = py as usize * pitch;
        let row_src = sy * sheet.width;
        for px in rx0..rx1 {
            let u = (px - dst_x) as f32 / dst_w as f32;
            let sx = src_x + ((u * src_w as f32) as usize).min(src_w - 1);
            let si = (row_src + sx) * 4;
            let sa = sheet.rgba[si + 3];
            if sa < 16 {
                continue;
            }
            let a = f32::from(sa) * (1.0 / 255.0);
            let inv = 1.0 - a;
            let di = (row_dst + px as usize) * 4;
            dst[di] = (f32::from(dst[di]) * inv + f32::from(sheet.rgba[si]) * a) as u8;
            dst[di + 1] = (f32::from(dst[di + 1]) * inv + f32::from(sheet.rgba[si + 1]) * a) as u8;
            dst[di + 2] = (f32::from(dst[di + 2]) * inv + f32::from(sheet.rgba[si + 2]) * a) as u8;
            dst[di + 3] = 255;
        }
    }
}

/// Draw a crisp 3x scroll arrow button (▲ or ▼) inside `(x, y, w, h)`.
pub(crate) fn draw_scroll_arrow(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32, up: bool) {
    if !canvas.has_detail() || w <= 4 || h <= 4 {
        return;
    }
    ui_chrome::panel(canvas, x, y, w, h, Surface::Bronze, Border::Gold);
    let pw = (w as usize * SCALE) as u32;
    let ph = (h as usize * SCALE) as u32;
    let Some(mut pix) = Pixmap::new(pw, ph) else { return };
    let cx = pw as f32 * 0.5;
    let cy = ph as f32 * 0.5;
    let hw = pw as f32 * 0.25;
    let hh = ph as f32 * 0.22;
    let mut pb = PathBuilder::new();
    if up {
        pb.move_to(cx, cy - hh);
        pb.line_to(cx + hw, cy + hh);
        pb.line_to(cx - hw, cy + hh);
    } else {
        pb.move_to(cx - hw, cy - hh);
        pb.line_to(cx + hw, cy - hh);
        pb.line_to(cx, cy + hh);
    }
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color_rgba8(248, 224, 152, 255);
        pix.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        let mut stroke_paint = Paint { anti_alias: true, ..Paint::default() };
        stroke_paint.set_color_rgba8(52, 34, 14, 220);
        let stroke = Stroke { width: 1.5, ..Stroke::default() };
        pix.stroke_path(&path, &stroke_paint, &stroke, Transform::identity(), None);
    }
    let clip = Clip { x0: x, y0: y, x1: x + w, y1: y + h };
    canvas.blit_detail(pix.data(), pw as usize, x, y, clip);
}

/// Draw a crisp 3x `+`, `-`, `++`, or `--` stepper button inside `(x, y, size, size)`.
pub(crate) fn draw_count_button(
    canvas: &mut Canvas,
    x: i32,
    y: i32,
    size: i32,
    col: usize,
    enabled: bool,
) {
    if !canvas.has_detail() || size <= 4 {
        return;
    }
    let is_add = col == 0 || col == 2;
    let is_all = col == 2 || col == 3;
    let surface = if !enabled {
        Surface::Stone
    } else if is_add {
        Surface::Bronze
    } else {
        Surface::DarkOak
    };
    let border = if !enabled { Border::Bevel } else { Border::Gold };
    ui_chrome::panel(canvas, x, y, size, size, surface, border);

    let pw = (size as usize * SCALE) as u32;
    let ph = (size as usize * SCALE) as u32;
    let Some(mut pix) = Pixmap::new(pw, ph) else { return };
    let mut paint = Paint { anti_alias: true, ..Paint::default() };
    if !enabled {
        paint.set_color_rgba8(120, 112, 98, 175);
    } else if is_add {
        paint.set_color_rgba8(255, 232, 158, 255);
    } else {
        paint.set_color_rgba8(232, 206, 162, 255);
    }

    let s = pw as f32;
    let cy = s * 0.5;
    let bar_t = (s * 0.11).max(3.0);

    let draw_plus = |pix: &mut Pixmap, cx: f32, half: f32| {
        if let Some(r) = Rect::from_xywh(cx - half, cy - bar_t * 0.5, half * 2.0, bar_t) {
            pix.fill_rect(r, &paint, Transform::identity(), None);
        }
        if let Some(r) = Rect::from_xywh(cx - bar_t * 0.5, cy - half, bar_t, half * 2.0) {
            pix.fill_rect(r, &paint, Transform::identity(), None);
        }
    };
    let draw_minus = |pix: &mut Pixmap, cx: f32, half: f32| {
        if let Some(r) = Rect::from_xywh(cx - half, cy - bar_t * 0.5, half * 2.0, bar_t) {
            pix.fill_rect(r, &paint, Transform::identity(), None);
        }
    };

    let draw_chevron = |pix: &mut Pixmap, tip_x: f32, right: bool| {
        let dir = if right { -1.0 } else { 1.0 };
        let dx = s * 0.17 * dir;
        let dy = s * 0.21;
        let mut pb = PathBuilder::new();
        pb.move_to(tip_x + dx, cy - dy);
        pb.line_to(tip_x, cy);
        pb.line_to(tip_x + dx, cy + dy);
        if let Some(path) = pb.finish() {
            let stroke = Stroke {
                width: (s * 0.095).max(2.6),
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..Stroke::default()
            };
            pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    };

    if !is_all {
        let half = s * 0.24;
        if is_add {
            draw_plus(&mut pix, s * 0.5, half);
        } else {
            draw_minus(&mut pix, s * 0.5, half);
        }
    } else if is_add {
        // >> (fill max)
        draw_chevron(&mut pix, s * 0.51, true);
        draw_chevron(&mut pix, s * 0.74, true);
    } else {
        // << (clear all)
        draw_chevron(&mut pix, s * 0.26, false);
        draw_chevron(&mut pix, s * 0.49, false);
    }

    let clip = Clip { x0: x, y0: y, x1: x + size, y1: y + size };
    canvas.blit_detail(pix.data(), pw as usize, x, y, clip);
}

/// Draw a crisp 3x opposing dual-arrow switch icon (`⇄`) inside `(x, y, size, size)`.
pub(crate) fn draw_swap_icon(canvas: &mut Canvas, x: i32, y: i32, size: i32, dark: bool) {
    if !canvas.has_detail() || size <= 4 {
        return;
    }
    let pw = (size as usize * SCALE) as u32;
    let ph = (size as usize * SCALE) as u32;
    let Some(mut pix) = Pixmap::new(pw, ph) else { return };
    let s = pw as f32;
    let mut paint = Paint { anti_alias: true, ..Paint::default() };
    if dark {
        paint.set_color_rgba8(44, 28, 12, 245);
    } else {
        paint.set_color_rgba8(252, 228, 154, 255);
    }
    let stroke = Stroke {
        width: (s * 0.095).max(2.4),
        line_cap: tiny_skia::LineCap::Round,
        line_join: tiny_skia::LineJoin::Round,
        ..Stroke::default()
    };

    // Top arrow pointing right (->)
    let mut top = PathBuilder::new();
    top.move_to(s * 0.16, s * 0.34);
    top.line_to(s * 0.80, s * 0.34);
    top.move_to(s * 0.62, s * 0.17);
    top.line_to(s * 0.82, s * 0.34);
    top.line_to(s * 0.62, s * 0.50);
    if let Some(path) = top.finish() {
        pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    // Bottom arrow pointing left (<-)
    let mut bot = PathBuilder::new();
    bot.move_to(s * 0.84, s * 0.68);
    bot.line_to(s * 0.20, s * 0.68);
    bot.move_to(s * 0.38, s * 0.51);
    bot.line_to(s * 0.18, s * 0.68);
    bot.line_to(s * 0.38, s * 0.85);
    if let Some(path) = bot.finish() {
        pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    let clip = Clip { x0: x, y0: y, x1: x + size, y1: y + size };
    canvas.blit_detail(pix.data(), pw as usize, x, y, clip);
}

/// Draw a crisp 3x siege engine medallion icon for the Armies customizer:
/// `0 = Catapult`, `1 = Siege Tower`, `2 = Battering Ram`, `3 = Boiling Oil`.
pub(crate) fn draw_siege_engine_badge(
    canvas: &mut Canvas,
    engine: usize,
    x: i32,
    y: i32,
    size: i32,
    enabled: bool,
) {
    if !canvas.has_detail() || size <= 4 {
        return;
    }
    ui_chrome::panel(
        canvas,
        x,
        y,
        size,
        size,
        if enabled { Surface::DarkOak } else { Surface::Stone },
        if enabled { Border::Gold } else { Border::Bevel },
    );

    let pw = (size as usize * SCALE) as u32;
    let ph = (size as usize * SCALE) as u32;
    let Some(mut pix) = Pixmap::new(pw, ph) else { return };
    let s = pw as f32;
    let alpha = if enabled { 255u8 } else { 115u8 };

    let fill = |r: f32, g: f32, b: f32, a: u8| {
        let mut p = Paint { anti_alias: true, ..Paint::default() };
        p.set_color_rgba8(r as u8, g as u8, b as u8, a);
        p
    };
    let wood = fill(172.0, 122.0, 68.0, alpha);
    let wood_dark = fill(96.0, 62.0, 32.0, alpha);
    let iron = fill(188.0, 196.0, 206.0, alpha);
    let gold = fill(238.0, 194.0, 84.0, alpha);
    let flame = fill(242.0, 118.0, 36.0, alpha);

    match engine {
        0 => {
            // Catapult: wheeled base, angled torsion arm, cup with stone
            if let Some(r) = Rect::from_xywh(s * 0.18, s * 0.64, s * 0.64, s * 0.11) {
                pix.fill_rect(r, &wood, Transform::identity(), None);
            }
            for wx in [0.27, 0.71] {
                if let Some(p) = PathBuilder::from_circle(s * wx, s * 0.77, s * 0.10) {
                    pix.fill_path(&p, &wood_dark, FillRule::Winding, Transform::identity(), None);
                }
            }
            let mut arm = PathBuilder::new();
            arm.move_to(s * 0.66, s * 0.64);
            arm.line_to(s * 0.28, s * 0.24);
            if let Some(path) = arm.finish() {
                let st = Stroke { width: s * 0.08, ..Stroke::default() };
                pix.stroke_path(&path, &wood, &st, Transform::identity(), None);
            }
            if let Some(p) = PathBuilder::from_circle(s * 0.26, s * 0.24, s * 0.10) {
                pix.fill_path(&p, &iron, FillRule::Winding, Transform::identity(), None);
            }
        }
        1 => {
            // Siege Tower: tall tapered timber tower with battlements & draw-ramp
            let mut pb = PathBuilder::new();
            pb.move_to(s * 0.26, s * 0.78);
            pb.line_to(s * 0.32, s * 0.20);
            pb.line_to(s * 0.68, s * 0.20);
            pb.line_to(s * 0.74, s * 0.78);
            pb.close();
            if let Some(path) = pb.finish() {
                pix.fill_path(&path, &wood, FillRule::Winding, Transform::identity(), None);
            }
            for mx in [0.30, 0.45, 0.60] {
                if let Some(r) = Rect::from_xywh(s * mx, s * 0.14, s * 0.10, s * 0.10) {
                    pix.fill_rect(r, &gold, Transform::identity(), None);
                }
            }
            for row in [0.38, 0.56] {
                if let Some(r) = Rect::from_xywh(s * 0.30, s * row, s * 0.40, s * 0.05) {
                    pix.fill_rect(r, &wood_dark, Transform::identity(), None);
                }
            }
            for wx in [0.32, 0.68] {
                if let Some(p) = PathBuilder::from_circle(s * wx, s * 0.80, s * 0.09) {
                    pix.fill_path(&p, &wood_dark, FillRule::Winding, Transform::identity(), None);
                }
            }
        }
        2 => {
            // Battering Ram: pitched roof shed + iron-capped ram beam
            let mut roof = PathBuilder::new();
            roof.move_to(s * 0.16, s * 0.52);
            roof.line_to(s * 0.50, s * 0.22);
            roof.line_to(s * 0.84, s * 0.52);
            roof.close();
            if let Some(path) = roof.finish() {
                pix.fill_path(&path, &wood, FillRule::Winding, Transform::identity(), None);
            }
            if let Some(r) = Rect::from_xywh(s * 0.16, s * 0.55, s * 0.52, s * 0.14) {
                pix.fill_rect(r, &wood_dark, Transform::identity(), None);
            }
            if let Some(r) = Rect::from_xywh(s * 0.64, s * 0.52, s * 0.22, s * 0.20) {
                pix.fill_rect(r, &iron, Transform::identity(), None);
            }
            for wx in [0.28, 0.66] {
                if let Some(p) = PathBuilder::from_circle(s * wx, s * 0.78, s * 0.09) {
                    pix.fill_path(&p, &wood_dark, FillRule::Winding, Transform::identity(), None);
                }
            }
        }
        _ => {
            // Boiling Oil: iron cauldron with bright molten glow and licking flames
            if let Some(p) = PathBuilder::from_circle(s * 0.50, s * 0.54, s * 0.26) {
                pix.fill_path(&p, &iron, FillRule::Winding, Transform::identity(), None);
            }
            if let Some(r) = Rect::from_xywh(s * 0.24, s * 0.34, s * 0.52, s * 0.10) {
                pix.fill_rect(r, &wood_dark, Transform::identity(), None);
            }
            for (fx, fy, fr) in [(0.38, 0.26, 0.09), (0.52, 0.21, 0.11), (0.64, 0.28, 0.08)] {
                if let Some(p) = PathBuilder::from_circle(s * fx, s * fy, s * fr) {
                    pix.fill_path(&p, &flame, FillRule::Winding, Transform::identity(), None);
                }
            }
            if let Some(p) = PathBuilder::from_circle(s * 0.50, s * 0.26, s * 0.06) {
                pix.fill_path(&p, &gold, FillRule::Winding, Transform::identity(), None);
            }
            if let Some(r) = Rect::from_xywh(s * 0.32, s * 0.77, s * 0.36, s * 0.08) {
                pix.fill_rect(r, &flame, Transform::identity(), None);
            }
        }
    }

    let clip = Clip { x0: x, y0: y, x1: x + size, y1: y + size };
    canvas.blit_detail(pix.data(), pw as usize, x, y, clip);
}
