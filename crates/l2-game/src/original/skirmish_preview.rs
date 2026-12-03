//! Cached 3x painterly miniature battlefield & siege castle preview renderer
//! for the Skirmish selection menu and Armies editor.

use std::cell::RefCell;

use l2_sim::{
    siege,
    terrain::{Battlefield, DIM, id},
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
                render_siege_preview(&mut pix, &field, level.min(4), local_defends, player_shield);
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

/// Overhead painterly preview of a Siege Castle map (distinctly showing all 5 castle tiers!).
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

    // Locate castle wall bounding box & keep so the fortress is framed grandly!
    let mut bx0 = DIM;
    let mut by0 = DIM;
    let mut bx1 = 0usize;
    let mut by1 = 0usize;
    let mut keep_pos = (40usize, 24usize);

    for y in 0..DIM {
        for x in 0..DIM {
            let c = field.at(x, y);
            if c.flags & siege::FLAG_KEEP != 0 || c.surface == siege::SURFACE_KEEP {
                keep_pos = (x, y);
            }
            if c.flags & siege::FLAG_WALL != 0
                || c.surface == siege::SURFACE_WALL
                || c.flags & siege::FLAG_DRAWBRIDGE != 0
                || c.surface == siege::SURFACE_DRAWBRIDGE
            {
                bx0 = bx0.min(x);
                by0 = by0.min(y);
                bx1 = bx1.max(x);
                by1 = by1.max(y);
            }
        }
    }
    if bx0 > bx1 {
        (bx0, by0, bx1, by1) = (32, 16, 48, 32);
    }

    // Frame symmetrically around the castle plus south siege approach with true 1:1 tile proportions
    let cx_mid = (bx0 + bx1) as f32 * 0.5 + 0.5;
    let cy_mid = (by0 + by1) as f32 * 0.5 + 3.5;
    let aspect = pw as f32 / ph as f32;
    let needed_w = (bx1 - bx0) as f32 + 14.0;
    let needed_h = (by1 - by0) as f32 + 18.0;
    let span_y = needed_h.max(needed_w / aspect).clamp(36.0, 62.0);
    let span_x = (span_y * aspect).min(78.0);
    let vx0 = (cx_mid - span_x * 0.5).clamp(0.0, DIM as f32 - span_x);
    let vy0 = (cy_mid - span_y * 0.5).clamp(0.0, DIM as f32 - span_y);
    let vx1 = vx0 + span_x;
    let vy1 = vy0 + span_y;

    let grass = art_pack::grass();
    let earth = art_pack::earth();
    let water = art_pack::water();
    let cobble = art_pack::cobble();
    let rock = art_pack::rock();
    let data = pix.data_mut();

    let wall_rgb: [f32; 3] = match level {
        0 => [146.0, 102.0, 58.0],  // Timber Palisade
        1 => [138.0, 96.0, 54.0],   // Motte & Bailey timber
        2 => [168.0, 170.0, 174.0], // Stone Keep cool limestone
        3 => [206.0, 184.0, 144.0], // Stone Castle warm sandstone
        _ => [222.0, 194.0, 134.0], // Royal Castle golden limestone
    };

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
            let ea = earth.sample_u8(tx, ty);
            let mut r = f32::from(g0[0]) * 0.96;
            let mut g = f32::from(g0[1]) * 1.00;
            let mut b = f32::from(g0[2]) * 0.94;

            let inside_box = cx >= bx0 && cx <= bx1 && cy >= by0 && cy <= by1;

            if c.surface == siege::SURFACE_WATER || c.terrain == id::WATER {
                let wt = water.sample_u8(tx, ty);
                let rip = (f32::from(wt[0]) - 120.0) * 0.22;
                r = 34.0 + rip;
                g = 112.0 + rip;
                b = 142.0 + rip;
            } else if c.flags & siege::FLAG_DRAWBRIDGE != 0 || c.surface == siege::SURFACE_DRAWBRIDGE {
                // Drawbridge over moat channel
                if cy == by1 {
                    r = wall_rgb[0] * 0.92;
                    g = wall_rgb[1] * 0.92;
                    b = wall_rgb[2] * 0.92;
                } else {
                    // Oak drawbridge planks over blue moat
                    r = 148.0;
                    g = 104.0;
                    b = 58.0;
                }
            } else if c.flags & siege::FLAG_WALL != 0 || c.surface == siege::SURFACE_WALL {
                let rk = rock.sample_u8(tx, ty);
                let tex_mod = 0.85 + (f32::from(rk[0]) / 255.0) * 0.28;
                let merlon = if ((px + py) & 3) < 2 { 1.08 } else { 0.86 };
                r = wall_rgb[0] * tex_mod * merlon;
                g = wall_rgb[1] * tex_mod * merlon;
                b = wall_rgb[2] * tex_mod * merlon;
            } else if c.surface == siege::SURFACE_RAMPART_WALK {
                if stone {
                    r = wall_rgb[0] * 0.78;
                    g = wall_rgb[1] * 0.78;
                    b = wall_rgb[2] * 0.78;
                } else {
                    r = 128.0;
                    g = 86.0;
                    b = 48.0;
                }
            } else if inside_box || c.surface == siege::SURFACE_KEEP {
                if stone {
                    let cb = cobble.sample_u8(tx, ty);
                    let rk = rock.sample_u8(tx, ty);
                    r = (f32::from(cb[0]) * 0.45 + f32::from(rk[0]) * 0.55) * (if level >= 4 { 1.14 } else { 1.02 });
                    g = (f32::from(cb[1]) * 0.45 + f32::from(rk[1]) * 0.55) * (if level >= 4 { 1.08 } else { 0.99 });
                    b = (f32::from(cb[2]) * 0.45 + f32::from(rk[2]) * 0.55) * (if level >= 4 { 0.94 } else { 0.93 });
                } else {
                    r = f32::from(ea[0]) * 1.06;
                    g = f32::from(ea[1]) * 0.98;
                    b = f32::from(ea[2]) * 0.84;
                    // Raised green motte mound under central keep on Level 1
                    if level == 1 {
                        let d = ((wx - keep_pos.0 as f32).hypot(wy - keep_pos.1 as f32) / 4.2).clamp(0.0, 1.0);
                        let mt = (1.0 - d * d) * 0.65;
                        r += (f32::from(g0[0]) * 0.95 - r) * mt;
                        g += (f32::from(g0[1]) * 1.02 - g) * mt;
                        b += (f32::from(g0[2]) * 0.88 - b) * mt;
                    }
                }
            } else if c.surface == siege::SURFACE_GROUND {
                let shade = if level == 1 { 0.80 } else { 0.95 };
                r = f32::from(ea[0]) * shade;
                g = f32::from(ea[1]) * shade;
                b = f32::from(ea[2]) * shade * 0.92;
            } else {
                // South siege approach dirt road leading toward gate
                let road_dx = (wx - cx_mid).abs();
                if wy > by1 as f32 + 1.5 && road_dx < 2.2 {
                    let rt = (1.0 - road_dx / 2.2).powi(2) * 0.72;
                    r += (f32::from(ea[0]) - r) * rt;
                    g += (f32::from(ea[1]) - g) * rt;
                    b += (f32::from(ea[2]) - b) * rt;
                }
            }

            // SE wall shadow cast onto moat / courtyard
            if cx > 0 && cy > 0 {
                let nw = field.at(cx - 1, cy - 1);
                if (nw.flags & siege::FLAG_WALL != 0 || nw.surface == siege::SURFACE_WALL)
                    && !(c.flags & siege::FLAG_WALL != 0 || c.surface == siege::SURFACE_WALL)
                {
                    r *= 0.66;
                    g *= 0.68;
                    b *= 0.70;
                }
            }

            // Soft dark edge vignette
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

    let to_px = |gx: f32, gy: f32| -> (f32, f32) {
        (
            ((gx - vx0) / (vx1 - vx0)) * pw as f32,
            ((gy - vy0) / (vy1 - vy0)) * ph as f32,
        )
    };
    let cell_w = pw as f32 / (vx1 - vx0);
    let parts = art_pack::prop_siege_parts();
    let wood = art_pack::prop_siege_wood();
    let stone_sheet = art_pack::prop_siege_stone();

    // Stamp ALL outer corner towers, inner concentric ring / inner-gate towers, and mid-wall bastions!
    let is_wall_cell = |x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || x >= DIM as isize || y >= DIM as isize {
            return false;
        }
        let c = field.at(x as usize, y as usize);
        c.flags & siege::FLAG_WALL != 0 || c.surface == siege::SURFACE_WALL
    };
    let mid_x = (bx0 + bx1) / 2;
    let mid_y = (by0 + by1) / 2;
    let mut towers: Vec<(usize, usize, f32)> = Vec::new();
    for ty in by0..=by1 {
        for tx in bx0..=bx1 {
            if !is_wall_cell(tx as isize, ty as isize) {
                continue;
            }
            let on_outer = tx == bx0 || tx == bx1 || ty == by0 || ty == by1;
            let has_w = is_wall_cell(tx as isize - 1, ty as isize);
            let has_e = is_wall_cell(tx as isize + 1, ty as isize);
            let has_n = is_wall_cell(tx as isize, ty as isize - 1);
            let has_s = is_wall_cell(tx as isize, ty as isize + 1);
            let deg = u8::from(has_w) + u8::from(has_e) + u8::from(has_n) + u8::from(has_s);

            if (tx == bx0 || tx == bx1) && (ty == by0 || ty == by1) {
                towers.push((tx, ty, 2.5));
            } else if !on_outer
                && (((has_w ^ has_e) && (has_n ^ has_s))
                    || deg >= 3
                    || ((has_w ^ has_e) && !has_n && !has_s))
            {
                towers.push((tx, ty, 2.0));
            } else if level >= 3
                && ((ty == mid_y && (tx == bx0 || tx == bx1))
                    || (level >= 4 && ty == by0 && tx == mid_x))
            {
                towers.push((tx, ty, 2.15));
            }
        }
    }
    for (tx, ty, mult) in towers {
        let (cx, cy) = to_px(tx as f32 + 0.5, ty as f32 + 0.5);
        let tw = (cell_w * mult).max(18.0) as i32;
        let th = (tw as f32 * 1.18) as i32;
        match level {
            0 => blit_mini(pix, parts, 2 * 160, 0, 160, 192, cx as i32 - tw / 2, cy as i32 - th + tw / 3, tw, th),
            1 => blit_mini(pix, wood, 3 * 256 + 44, 0, 168, 256, cx as i32 - tw / 2, cy as i32 - th + tw / 3, tw, th),
            2 => blit_mini(pix, parts, 160, 0, 160, 192, cx as i32 - tw / 2, cy as i32 - th + tw / 3, tw, th),
            _ => blit_mini(pix, parts, 0, 0, 160, 192, cx as i32 - tw / 2, cy as i32 - th + tw / 3, tw, th),
        }
    }

    // Stamp miniature central Keep sprite right at `keep_pos`!
    {
        let (kx, ky) = to_px(keep_pos.0 as f32 + 0.5, keep_pos.1 as f32 + 0.5);
        let kw = (cell_w * (3.4 + level as f32 * 0.25)).max(34.0) as i32;
        let kh = (kw as f32 * 1.16) as i32;
        match level {
            0 => blit_mini(pix, parts, 3 * 160, 28, 160, 164, kx as i32 - kw / 2, ky as i32 - kh / 2, kw, kh),
            4 => {
                let sw = (kw as f32 * 0.52) as i32;
                let sh = (sw as f32 * 1.2) as i32;
                blit_mini(pix, parts, 0, 0, 160, 192, kx as i32 - kw / 2 - sw / 4, ky as i32 - sh / 2 + 4, sw, sh);
                blit_mini(pix, parts, 0, 0, 160, 192, kx as i32 + kw / 2 - (sw * 3) / 4, ky as i32 - sh / 2 + 4, sw, sh);
                blit_mini(pix, parts, 160, 0, 160, 192, kx as i32 - kw / 2, ky as i32 - (kh * 2) / 3, kw, kh);
            }
            _ => blit_mini(pix, parts, 160, 0, 160, 192, kx as i32 - kw / 2, ky as i32 - (kh * 3) / 5, kw, kh),
        }
    }

    // Stamp miniature twin-tower stone gatehouse on south wall for Stone Castle & Royal Castle!
    if level >= 3 {
        let (gx, gy) = to_px(cx_mid, by1 as f32 + 0.6);
        let gw = (cell_w * 4.4).max(46.0) as i32;
        let gh = (gw as f32 * 0.85) as i32;
        blit_mini(pix, stone_sheet, 2 * 256, 0, 256, 256, gx as i32 - gw / 2, gy as i32 - (gh * 3) / 4, gw, gh);
    }

    // Draw clear Defender (inside castle) vs Attacker (south siege camp) deployment markers!
    let (def_x, def_y) = to_px(cx_mid, by1 as f32 - 3.0);
    let (att_x, att_y) = to_px(cx_mid, (by1 as f32 + 8.5).min(vy1 - 2.5));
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

#[allow(clippy::too_many_arguments)]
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
