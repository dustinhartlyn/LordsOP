//! High-resolution 3x top-down orthographic Siege Castle renderer.
//!
//! Styled after the classic top-down architectural language of Lords of the Realm II:
//! - Established sunlit painterly meadow grass outside the fortress (`art_pack::grass` + `wheat`)
//! - Organic curved water moats with muddy earth banks and progressive shoveled causeways
//! - Seamless 3x ashlar granite flagstones on 2-tile ramparts and elevated Keep / round bastions
//! - Directional NW-to-SE beveled crenellated battlements, corner merlons, and long SE cast shadows
//! - Conical radial-rafter tower roofs centered inside round corner bastions & barbican towers
//! - Auto-oriented stone staircases, vaulted barbican archways, iron-strapped gates & oak drawbridges
//! - Sharpened top-down palisade log rings, timber plank walkways, earthen embankments,
//!   honey-oak wooden watchtowers, and cohesive round/pitched golden thatched courtyard cottages
//! - Shift-panning `Pixmap` cache so stationary battle frames blit in < 0.5 ms.

use std::cell::RefCell;

use l2_sim::{
    fire,
    siege::{self, SiegeState},
    terrain::{Battlefield, CELLS, DIM, flag, id},
};
use l2_view::{Canvas, detail::SCALE, figures::Colour, scene::*};
use tiny_skia::{Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use super::art_pack;

const CELL_PX: usize = TILE as usize * SCALE; // 32 * 3 = 96 physical px per cell
const VIEW_PW: usize = VIEW_COLS * CELL_PX; // 15 * 96 = 1440
const VIEW_PH: usize = VIEW_ROWS * CELL_PX; // 14 * 96 = 1344

#[derive(Clone, Copy, PartialEq, Eq)]
enum GateState {
    None,
    DrawbridgeRaised,
    DrawbridgeLowered,
    Breached,
}

#[derive(Clone, Copy)]
struct CottageBlob {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

#[derive(Clone, Copy)]
struct TowerDome {
    /// Center in world cell coordinates (e.g. `x + 1.0` for a 2x2 dome).
    cx: f32,
    cy: f32,
    radius_cells: f32,
}

struct SiegeAnalysis {
    stone: bool,
    water_raw: Vec<bool>,
    water_smooth: Vec<f32>,
    moat_fill_frac: Vec<f32>,
    is_filled_moat: Vec<bool>,
    burning: Vec<bool>,
    dock_ramp: Vec<bool>,
    /// Visual structural height (0..=5) for crisp directional NW->SE cast shadows & bevels.
    height: Vec<u8>,
    /// True for `e=4, impassable` tiles that belong to a conical tower dome center.
    dome_mask: Vec<bool>,
    tower_domes: Vec<TowerDome>,
    cottages: Vec<CottageBlob>,
    gate_rect: Option<(usize, usize, usize)>,
    gate_state: GateState,
}

struct SiegeCache {
    fingerprint: u64,
    cam_x: usize,
    cam_y: usize,
    analysis: SiegeAnalysis,
    pix: Pixmap,
}

thread_local! {
    static CACHE: RefCell<Option<SiegeCache>> = const { RefCell::new(None) };
}

pub(crate) fn draw_siege_detail(
    canvas: &mut Canvas,
    field: &Battlefield,
    siege: &SiegeState,
    cam: Camera,
    ground: Ground,
    defender_team: Colour,
    _tick: u32,
) {
    let stone = ground == Ground::Stone || siege.castle_level >= 2;
    let fp = fingerprint_siege(field, siege, stone, defender_team);

    CACHE.with(|slot| {
        let mut guard = slot.borrow_mut();
        let needs_rebuild = match guard.as_ref() {
            Some(c) => c.fingerprint != fp,
            None => true,
        };

        if needs_rebuild {
            let analysis = analyze_siege(field, siege, stone);
            let mut pix = Pixmap::new(VIEW_PW as u32, VIEW_PH as u32).unwrap();
            render_siege_rect(
                &mut pix,
                field,
                &analysis,
                cam,
                defender_team,
                (0, 0, VIEW_PW as i32, VIEW_PH as i32),
            );
            *guard = Some(SiegeCache {
                fingerprint: fp,
                cam_x: cam.x,
                cam_y: cam.y,
                analysis,
                pix,
            });
        } else if let Some(cache) = guard.as_mut() {
            if cache.cam_x != cam.x || cache.cam_y != cam.y {
                let dx_cells = cam.x as isize - cache.cam_x as isize;
                let dy_cells = cam.y as isize - cache.cam_y as isize;
                let dx_px = dx_cells * CELL_PX as isize;
                let dy_px = dy_cells * CELL_PX as isize;
                let margin = (CELL_PX * 2) as i32; // gutter for SE shadows, domes & cottages
                let w = VIEW_PW as i32;
                let h = VIEW_PH as i32;

                if dx_px.abs() < (VIEW_PW as isize - margin as isize)
                    && dy_px.abs() < (VIEW_PH as isize - margin as isize)
                {
                    shift_pixmap(&mut cache.pix, -dx_px as i32, -dy_px as i32);
                    if dx_px > 0 {
                        let rx0 = (w - dx_px as i32 - margin).max(0);
                        render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (rx0, 0, w, h));
                    } else if dx_px < 0 {
                        let rx1 = (-dx_px as i32 + margin).min(w);
                        render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (0, 0, rx1, h));
                    }
                    if dy_px > 0 {
                        let ry0 = (h - dy_px as i32 - margin).max(0);
                        render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (0, ry0, w, h));
                    } else if dy_px < 0 {
                        let ry1 = (-dy_px as i32 + margin).min(h);
                        render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (0, 0, w, ry1));
                    }
                } else {
                    render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (0, 0, w, h));
                }
                cache.cam_x = cam.x;
                cache.cam_y = cam.y;
            }
        }

        if let Some(cache) = guard.as_ref() {
            canvas.blit_detail_opaque(cache.pix.data(), VIEW_PW, ORIGIN_X, ORIGIN_Y, FIELD_CLIP);
        }
    });
}

fn fingerprint_siege(field: &Battlefield, siege: &SiegeState, stone: bool, defender_team: Colour) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x0100_0000_01b3);
    };
    mix(&mut h, siege.castle_level as u64);
    mix(&mut h, stone as u64);
    mix(&mut h, siege.drawbridge_down as u64);
    mix(&mut h, siege.gate_breached as u64);
    mix(&mut h, (siege.gate_hits / 1500) as u64);
    mix(&mut h, (siege.rampart_hits / 500) as u64);
    mix(&mut h, siege.wall_damage as u64);
    mix(&mut h, siege.moat_filled as u64);
    mix(&mut h, defender_team as u64);
    for (i, c) in field.cells.iter().enumerate() {
        if c.surface != siege::SURFACE_FIELD || c.terrain != id::OPEN || c.flags != 0 || c.elevation != 0 {
            let v = (c.terrain as u64)
                | ((c.surface as u64) << 8)
                | ((c.flags as u64) << 16)
                | ((c.elevation as u64) << 24)
                | ((c.gfx as u64) << 32);
            mix(&mut h, v.wrapping_add(i as u64));
        }
    }
    h
}

fn analyze_siege(field: &Battlefield, siege: &SiegeState, stone: bool) -> SiegeAnalysis {
    let level = siege.castle_level.min(4);
    let mut burning = vec![false; CELLS];
    let mut dock_ramp = vec![false; CELLS];
    let mut water_raw = vec![false; CELLS];
    let mut moat_fill_frac = vec![0.0f32; CELLS];
    let mut is_filled_moat = vec![false; CELLS];
    let mut structure_cell = vec![false; CELLS];
    let mut height = vec![0u8; CELLS];

    let mut wx0 = DIM;
    let mut wy0 = DIM;
    let mut wx1 = 0usize;
    let mut wy1 = 0usize;
    let mut db_x0 = DIM;
    let mut db_x1 = 0usize;
    let mut db_y0 = DIM;
    let mut any_drawbridge_flag = false;

    for y in 0..DIM {
        for x in 0..DIM {
            let i = y * DIM + x;
            let c = field.cells[i];
            let impassable = c.flags & flag::IMPASSABLE != 0;
            let is_fire = c.surface == fire::SURFACE_BURNING || c.surface == fire::SURFACE_WOOD_BURNING;
            if is_fire {
                burning[i] = true;
            }
            if c.flags & 1 != 0 && (64..=109).contains(&c.gfx) {
                dock_ramp[i] = true;
            }
            if c.flags & siege::FLAG_DRAWBRIDGE != 0 || c.surface == siege::SURFACE_DRAWBRIDGE {
                any_drawbridge_flag = true;
                db_x0 = db_x0.min(x);
                db_x1 = db_x1.max(x);
                db_y0 = db_y0.min(y);
            }

            let is_struct = c.elevation > 0
                || c.flags & (siege::FLAG_WALL | siege::FLAG_DRAWBRIDGE | siege::FLAG_KEEP) != 0
                || c.surface == siege::SURFACE_WALL
                || c.surface == siege::SURFACE_RAMPART_WALK
                || c.surface == siege::SURFACE_COLLAPSED;

            if is_struct {
                structure_cell[i] = true;
                wx0 = wx0.min(x);
                wy0 = wy0.min(y);
                wx1 = wx1.max(x);
                wy1 = wy1.max(y);
            } else if c.surface == siege::SURFACE_WATER || c.terrain == id::WATER {
                water_raw[i] = true;
                if c.terrain > id::WATER {
                    let loads = (c.terrain - id::WATER).min(4) as f32;
                    moat_fill_frac[i] = (loads / 4.0).clamp(0.0, 0.90);
                }
            }

            // Structural height for directional shadows & elevation bevels
            height[i] = if c.surface == siege::SURFACE_COLLAPSED {
                0
            } else if c.surface == 7 {
                2
            } else if c.elevation == 11 {
                4
            } else if c.elevation == 4 {
                if impassable { 5 } else { 4 }
            } else if c.elevation == 3 {
                3
            } else if c.elevation == 2 {
                if impassable { 3 } else { 2 }
            } else if c.flags & siege::FLAG_WALL != 0 || c.surface == siege::SURFACE_WALL {
                2
            } else if c.elevation == 1 {
                1
            } else {
                0
            };
        }
    }

    // Smooth water field for organic muddy moat banks
    let mut water_smooth = vec![0.0f32; CELLS];
    for y in 0..DIM {
        for x in 0..DIM {
            let mut sum = 0.0f32;
            let mut wt = 0.0f32;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let nx = (x as i32 + dx).clamp(0, DIM as i32 - 1) as usize;
                    let ny = (y as i32 + dy).clamp(0, DIM as i32 - 1) as usize;
                    let w = match (dx.abs(), dy.abs()) {
                        (0, 0) => 4.0,
                        (1, 0) | (0, 1) => 2.0,
                        _ => 1.0,
                    };
                    if water_raw[ny * DIM + nx] {
                        sum += w;
                    }
                    wt += w;
                }
            }
            water_smooth[y * DIM + x] = sum / wt;
        }
    }

    let wall_bbox = (wx0 <= wx1 && wy0 <= wy1).then_some((wx0, wy0, wx1, wy1));

    // Detect filled moat causeway cells (`SURFACE_FILLED`) adjacent to water
    if let Some((bx0, by0, bx1, by1)) = wall_bbox {
        let mx0 = bx0.saturating_sub(10);
        let my0 = by0.saturating_sub(10);
        let mx1 = (bx1 + 10).min(DIM - 1);
        let my1 = (by1 + 10).min(DIM - 1);
        for y in my0..=my1 {
            for x in mx0..=mx1 {
                let i = y * DIM + x;
                let c = field.cells[i];
                if c.surface == siege::SURFACE_FILLED
                    && c.terrain == id::OPEN
                    && !water_raw[i]
                    && !structure_cell[i]
                {
                    let mut water_adj = 0u8;
                    if x > 0 && water_raw[i - 1] { water_adj += 1; }
                    if x + 1 < DIM && water_raw[i + 1] { water_adj += 1; }
                    if y > 0 && water_raw[i - DIM] { water_adj += 1; }
                    if y + 1 < DIM && water_raw[i + DIM] { water_adj += 1; }
                    let adj_struct = (x > 0 && structure_cell[i - 1])
                        || (x + 1 < DIM && structure_cell[i + 1])
                        || (y > 0 && structure_cell[i - DIM])
                        || (y + 1 < DIM && structure_cell[i + DIM]);
                    if (water_adj >= 1 && adj_struct) || water_adj >= 2 {
                        is_filled_moat[i] = true;
                        moat_fill_frac[i] = 1.0;
                    }
                }
            }
        }
    }

    // Detect interior 2x2 conical tower roofs (`e=4, impassable` completely enclosed by `e=4, passable` bastion deck)
    let mut dome_mask = vec![false; CELLS];
    let mut tower_domes = Vec::new();
    if stone {
        let is_r = |x: usize, y: usize| -> bool {
            let c = field.cells[y * DIM + x];
            c.elevation == 4 && c.flags & flag::IMPASSABLE != 0 && c.surface != siege::SURFACE_COLLAPSED
        };
        let is_h = |x: usize, y: usize| -> bool {
            let c = field.cells[y * DIM + x];
            c.elevation == 4 && c.flags & flag::IMPASSABLE == 0
        };
        for y in 2..DIM - 3 {
            for x in 2..DIM - 3 {
                if dome_mask[y * DIM + x] {
                    continue;
                }
                if is_r(x, y) && is_r(x + 1, y) && is_r(x, y + 1) && is_r(x + 1, y + 1) {
                    // Check ring around the 2x2 block: almost all neighbors are high bastion deck (`H`)
                    let mut ring_h = 0usize;
                    let mut ring_tot = 0usize;
                    for ry in y - 1..=y + 2 {
                        for rx in x - 1..=x + 2 {
                            if (x..=x + 1).contains(&rx) && (y..=y + 1).contains(&ry) {
                                continue;
                            }
                            ring_tot += 1;
                            if is_h(rx, ry) {
                                ring_h += 1;
                            }
                        }
                    }
                    if ring_h * 4 >= ring_tot * 3 {
                        for dy in 0..2 {
                            for dx in 0..2 {
                                dome_mask[(y + dy) * DIM + (x + dx)] = true;
                            }
                        }
                        tower_domes.push(TowerDome {
                            cx: x as f32 + 1.0,
                            cy: y as f32 + 1.0,
                            radius_cells: 1.28,
                        });
                    }
                }
            }
        }
    }

    // Group connected `surface == 7` courtyard cottage cells into cohesive building footprints
    let mut cottages = Vec::new();
    let mut seen_cot = vec![false; CELLS];
    for y in 0..DIM {
        for x in 0..DIM {
            let i = y * DIM + x;
            if field.cells[i].surface == 7 && !seen_cot[i] {
                let mut stack = vec![(x, y)];
                seen_cot[i] = true;
                let (mut bx0, mut by0, mut bx1, mut by1) = (x, y, x, y);
                while let Some((cx, cy)) = stack.pop() {
                    bx0 = bx0.min(cx);
                    by0 = by0.min(cy);
                    bx1 = bx1.max(cx);
                    by1 = by1.max(cy);
                    for (dx, dy) in [(-1i32, 0), (1, 0), (0, -1), (0, 1)] {
                        let nx = cx as i32 + dx;
                        let ny = cy as i32 + dy;
                        if (0..DIM as i32).contains(&nx) && (0..DIM as i32).contains(&ny) {
                            let ni = ny as usize * DIM + nx as usize;
                            if field.cells[ni].surface == 7 && !seen_cot[ni] {
                                seen_cot[ni] = true;
                                stack.push((nx as usize, ny as usize));
                            }
                        }
                    }
                }
                cottages.push(CottageBlob { x0: bx0, y0: by0, x1: bx1, y1: by1 });
            }
        }
    }

    let mut gate_rect = None;
    let mut gate_state = GateState::None;
    if let Some((bx0, _by0, bx1, by1)) = wall_bbox {
        if any_drawbridge_flag || (level >= 3 && siege.gate_breached && stone) {
            let gx0 = if any_drawbridge_flag {
                db_x0
            } else {
                ((bx0 + bx1) / 2).saturating_sub(2)
            };
            let gcols = if any_drawbridge_flag {
                (db_x1 - db_x0 + 1).clamp(2, 4)
            } else {
                siege::DRAWBRIDGE_COLS
            };
            let gy = if any_drawbridge_flag { db_y0 } else { by1 };
            gate_rect = Some((gx0, gcols, gy));
            gate_state = if siege.drawbridge_down {
                GateState::DrawbridgeLowered
            } else if any_drawbridge_flag {
                GateState::DrawbridgeRaised
            } else {
                GateState::Breached
            };
        }
    }

    SiegeAnalysis {
        stone,
        water_raw,
        water_smooth,
        moat_fill_frac,
        is_filled_moat,
        burning,
        dock_ramp,
        height,
        dome_mask,
        tower_domes,
        cottages,
        gate_rect,
        gate_state,
    }
}

fn team_rgb(team: Colour) -> [u8; 3] {
    match team {
        Colour::Red => [206, 48, 44],
        Colour::Blue => [54, 118, 214],
        Colour::Yellow => [226, 184, 46],
        Colour::Purple => [152, 74, 194],
        Colour::White => [216, 220, 226],
        Colour::Black => [52, 54, 58],
    }
}

#[inline]
fn hash_u32(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1)
        ^ (y as u32).wrapping_mul(0x85eb_ca77)
        ^ seed.wrapping_mul(0xc2b2_ae3d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h
}

#[inline]
fn hash_f32(x: i32, y: i32, seed: u32) -> f32 {
    (hash_u32(x, y, seed) & 0xffff) as f32 * (1.0 / 65535.0)
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let fx = x - xi as f32;
    let fy = y - yi as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash_f32(xi, yi, seed);
    let b = hash_f32(xi + 1, yi, seed);
    let c = hash_f32(xi, yi + 1, seed);
    let d = hash_f32(xi + 1, yi + 1, seed);
    let top = a + (b - a) * ux;
    let bot = c + (d - c) * ux;
    top + (bot - top) * uy
}

#[inline]
fn fbm2(x: f32, y: f32, seed: u32) -> f32 {
    value_noise(x, y, seed) * 0.66 + value_noise(x * 2.13 + 7.3, y * 2.13 - 4.1, seed + 17) * 0.34
}

#[inline]
fn sample_grid_f32(grid: &[f32], wx: f32, wy: f32) -> f32 {
    let fx = (wx - 0.5).clamp(0.0, (DIM - 1) as f32);
    let fy = (wy - 0.5).clamp(0.0, (DIM - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(DIM - 1);
    let y1 = (y0 + 1).min(DIM - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let a = grid[y0 * DIM + x0];
    let b = grid[y0 * DIM + x1];
    let c = grid[y1 * DIM + x0];
    let d = grid[y1 * DIM + x1];
    (a + (b - a) * tx) * (1.0 - ty) + (c + (d - c) * tx) * ty
}

#[inline]
fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn apply_damage(mut rgb: [f32; 3], terrain: u8, tx: i32, ty: i32) -> [f32; 3] {
    if terrain > id::OPEN {
        let dmg = ((terrain - id::OPEN).min(16) as f32) / 16.0;
        let crack = value_noise(tx as f32 * 0.14, ty as f32 * 0.14, 701);
        let crack_line = ((crack - 0.5).abs() < 0.045 + dmg * 0.05) as u8 as f32;
        let k = (1.0 - dmg * 0.42) * (1.0 - crack_line * (0.35 + dmg * 0.35));
        rgb[0] *= k;
        rgb[1] *= k * 0.98;
        rgb[2] *= k * 0.96;
    }
    rgb
}

/// Established painterly sunlit field grass matching `field_detail.rs`.
#[inline]
fn sample_field_grass_f32(wx: f32, wy: f32, tx: i32, ty: i32, bailey: bool) -> [f32; 3] {
    let grass = art_pack::grass();
    let wheat = art_pack::wheat();
    let n_macro = fbm2(wx * 0.28, wy * 0.28, 11);
    let n_med = fbm2(wx * 0.92 + 13.7, wy * 0.92 - 9.2, 29);

    let g0 = grass.sample_u8(tx, ty);
    let g_macro = grass.sample_u8((tx >> 1) + 73, (ty >> 1) + 119);
    let wh = wheat.sample_u8(tx + 19, ty + 37);

    let mut r = f32::from(g0[0]) * 0.78 + f32::from(g_macro[0]) * 0.22;
    let mut g = f32::from(g0[1]) * 0.78 + f32::from(g_macro[1]) * 0.22;
    let mut b = f32::from(g0[2]) * 0.78 + f32::from(g_macro[2]) * 0.22;

    if bailey {
        // Trimmed inner bailey courtyard lawn: slightly deeper, lush courtyard green
        let undul = 0.88 + 0.08 * n_macro + 0.03 * (n_med - 0.5);
        r *= undul * 0.90;
        g *= undul * 0.95;
        b *= undul * 0.88;
    } else {
        let warm_meadow = smoothstep(0.38, 0.84, n_macro) * 0.22;
        r += (f32::from(wh[0]) * 0.82 - r) * warm_meadow;
        g += (f32::from(wh[1]) * 0.90 - g) * warm_meadow;
        b += (f32::from(wh[2]) * 0.72 - b) * warm_meadow;

        let undul = 0.94 + 0.12 * n_macro + 0.04 * (n_med - 0.5);
        r *= undul;
        g *= undul;
        b *= undul * 0.98;

        let fh = hash_u32(tx >> 2, ty >> 2, 913);
        if (fh & 0x3ff) == 0 && (tx & 3) < 2 && (ty & 3) < 2 {
            let is_gold = (fh & 0x400) != 0;
            let fr = if is_gold { 236.0 } else { 242.0 };
            let fg = if is_gold { 206.0 } else { 238.0 };
            let fb = if is_gold { 86.0 } else { 218.0 };
            r = r * 0.45 + fr * 0.55;
            g = g * 0.45 + fg * 0.55;
            b = b * 0.45 + fb * 0.55;
        }
    }
    [r, g, b]
}

/// Seamless running-bond top-down ashlar granite flagstones (`tx, ty` in world physical px).
#[inline]
fn sample_ashlar_stone(tx: i32, ty: i32, bright_keep: bool) -> [f32; 3] {
    let rock = art_pack::rock();
    let rk = rock.sample_u8(tx, ty);
    let rk2 = rock.sample_u8((tx >> 1) + 41, (ty >> 1) + 89);

    // Running-bond stone courses: 16px tall x 32px wide blocks at 3x scale
    let course_h = 16i32;
    let block_w = 32i32;
    let row = ty.div_euclid(course_h);
    let shift = (row & 1) * (block_w / 2);
    let bx = (tx + shift).div_euclid(block_w);
    let lx = (tx + shift).rem_euclid(block_w);
    let ly = ty.rem_euclid(course_h);

    let block_var = 0.88 + 0.24 * hash_f32(bx, row, 409);
    // Crisp dark mortar line on bottom/right + subtle sunlit stone edge on top/left
    let mortar = lx <= 1 || ly <= 1;
    let bevel_hi = !mortar && (lx == 2 || ly == 2);
    let bevel_lo = !mortar && (lx == block_w - 1 || ly == course_h - 1);

    // Neutral-cool granite base modulated by real painted rock grain
    let grain = (f32::from(rk[0]) * 0.65 + f32::from(rk2[0]) * 0.35) / 145.0;
    let base_l = if bright_keep { 156.0 } else { 132.0 };
    let mut l = base_l * block_var * (0.72 + 0.28 * grain);
    if mortar {
        l *= 0.44;
    } else if bevel_hi {
        l *= 1.16;
    } else if bevel_lo {
        l *= 0.84;
    }

    if bright_keep {
        [l * 0.98, l * 1.00, l * 1.04]
    } else {
        [l * 1.00, l * 0.99, l * 0.96]
    }
}

/// Seamless top-down dark stained timber planks (`horizontal` = planks run E-W, else N-S).
#[inline]
fn sample_wood_planks(tx: i32, ty: i32, horizontal: bool, pale_tower: bool) -> [f32; 3] {
    let oak = art_pack::ui_oak();
    let (u, v) = if horizontal { (tx, ty) } else { (ty, tx) };
    let plank_w = 14i32;
    let plank_id = v.div_euclid(plank_w);
    let pv = v.rem_euclid(plank_w);
    let pu = (u + plank_id * 37).rem_euclid(72);

    let grain = oak.sample_u8(u, v + plank_id * 19);
    let g_lum = (f32::from(grain[0]) * 0.5 + f32::from(grain[1]) * 0.35 + f32::from(grain[2]) * 0.15) / 110.0;
    let var = 0.88 + 0.22 * hash_f32(plank_id, u.div_euclid(72), 617);
    let seam = pv == 0 || pu == 0;
    let hi = pv == 1;

    let mut rgb = if pale_tower {
        [192.0, 154.0, 96.0]
    } else {
        [108.0, 62.0, 32.0]
    };
    let k = var * (0.72 + 0.30 * g_lum) * if seam { 0.42 } else if hi { 1.12 } else { 1.0 };
    rgb[0] *= k;
    rgb[1] *= k;
    rgb[2] *= k;
    rgb
}

/// Directional NW->SE cast shadow factor (`0.0` = full sun, up to `0.52` = deep cast shadow).
#[inline]
fn cast_shadow_at(a: &SiegeAnalysis, wx: f32, wy: f32, self_h: u8) -> f32 {
    let mut best = 0.0f32;
    // March NW along sun ray (-dx, -dy) up to 1.25 cells
    for step in 1..=5 {
        let d = step as f32 * 0.24;
        let sx = (wx - d).floor() as i32;
        let sy = (wy - d).floor() as i32;
        if sx < 0 || sy < 0 || sx >= DIM as i32 || sy >= DIM as i32 {
            break;
        }
        let sh = a.height[sy as usize * DIM + sx as usize];
        if sh > self_h {
            let dh = (sh - self_h) as f32;
            let reach = (0.34 + dh * 0.22).min(1.22);
            if d <= reach {
                let fade = 1.0 - (d / reach) * 0.25;
                let s = (0.36 + dh * 0.05).min(0.50) * fade;
                if s > best {
                    best = s;
                }
            }
        }
    }
    best
}

/// Compute top-down architectural pixel RGB for any terrain or castle cell.
#[allow(clippy::too_many_arguments)]
fn sample_siege_pixel(
    field: &Battlefield,
    a: &SiegeAnalysis,
    cx: usize,
    cy: usize,
    lx: usize,
    ly: usize,
    wx: f32,
    wy: f32,
    tx: i32,
    ty: i32,
) -> [f32; 3] {
    let i = cy * DIM + cx;
    let c = field.cells[i];
    let impassable = c.flags & flag::IMPASSABLE != 0;
    let h_self = a.height[i];

    // Helper: check neighbor structural height safely
    let nh = |dx: i32, dy: i32| -> u8 {
        let nx = cx as i32 + dx;
        let ny = cy as i32 + dy;
        if (0..DIM as i32).contains(&nx) && (0..DIM as i32).contains(&ny) {
            a.height[ny as usize * DIM + nx as usize]
        } else {
            0
        }
    };

    // 1. Burning cell (roaring orange-gold embers & flame core over charred stone/wood)
    if a.burning[i] {
        let n = fbm2(wx * 4.5, wy * 4.5, 991);
        let dx = (lx as f32 / CELL_PX as f32 - 0.5) * 2.0;
        let dy = (ly as f32 / CELL_PX as f32 - 0.5) * 2.0;
        let r = (dx * dx + dy * dy).sqrt();
        let flame = (1.0 - r * 0.85 + (n - 0.5) * 0.55).clamp(0.0, 1.0);
        return if flame > 0.65 {
            [252.0, 214.0, 82.0]
        } else if flame > 0.35 {
            [236.0, 108.0, 28.0]
        } else {
            [92.0, 36.0, 18.0]
        };
    }

    // 2. Docked siege tower assault ramp
    if a.dock_ramp[i] {
        let mut rgb = sample_wood_planks(tx, ty, true, true);
        let iron = lx < 8 || lx >= CELL_PX - 8;
        if iron {
            rgb = [72.0, 74.0, 78.0];
        }
        return rgb;
    }

    // 3. Lowered oak drawbridge spanning over the moat channel (`cy == gy + 1`)
    if let Some((gx0, gcols, gy)) = a.gate_rect {
        if cx >= gx0 && cx < gx0 + gcols && cy == gy + 1 && a.gate_state == GateState::DrawbridgeLowered {
            let mut rgb = sample_wood_planks(tx, ty, true, true);
            // Iron side rails & chains on outer edges of the bridge span
            let on_left = cx == gx0 && lx < 12;
            let on_right = cx + 1 == gx0 + gcols && lx >= CELL_PX - 12;
            if on_left || on_right {
                rgb = [64.0, 62.0, 66.0];
            }
            return rgb;
        }
    }

    // 4. Drawbridge tile (`FLAG_DRAWBRIDGE` / `SURFACE_DRAWBRIDGE`)
    if c.flags & siege::FLAG_DRAWBRIDGE != 0 || c.surface == siege::SURFACE_DRAWBRIDGE {
        if a.gate_state == GateState::DrawbridgeLowered {
            let mut rgb = sample_wood_planks(tx, ty, true, true);
            if ly < 10 {
                rgb = [rgb[0] * 0.65, rgb[1] * 0.65, rgb[2] * 0.65];
            }
            return rgb;
        }
        if a.gate_state == GateState::Breached {
            return sample_rubble(tx, ty, wx, wy);
        }
        // Raised drawbridge: thick oak gate retracted upright under iron-barred stone arch + twin chains
        let arch = ly < 22;
        if arch {
            let mut st = sample_ashlar_stone(tx, ty, false);
            let bev = if ly < 6 { 1.18 } else if ly >= 18 { 0.58 } else { 0.92 };
            st[0] *= bev; st[1] *= bev; st[2] *= bev;
            return st;
        }
        let mut wood = sample_wood_planks(tx, ty, false, true);
        // Dark portcullis shadow strip along top + vertical iron reinforcement bars
        if ly < 32 {
            wood[0] *= 0.48; wood[1] *= 0.48; wood[2] *= 0.48;
        } else if ly >= CELL_PX - 14 {
            // Stone sill lip at bottom edge
            let st = sample_ashlar_stone(tx, ty, false);
            return [st[0] * 0.86, st[1] * 0.86, st[2] * 0.86];
        }
        if (lx % 24) < 5 {
            wood = [52.0, 50.0, 54.0];
        }
        return wood;
    }

    // 5. Breached Wall / Rubble (`SURFACE_COLLAPSED`)
    if c.surface == siege::SURFACE_COLLAPSED {
        return sample_rubble(tx, ty, wx, wy);
    }

    // 6. Breakable Doors & Gates (`FLAG_WALL` / `SURFACE_WALL`)
    if c.flags & siege::FLAG_WALL != 0 || c.surface == siege::SURFACE_WALL {
        // Worn earth threshold at bottom edge + heavy recessed iron-banded timber gate
        if ly >= CELL_PX - 16 {
            let ea = art_pack::earth().sample_u8(tx, ty);
            let g = sample_field_grass_f32(wx, wy, tx, ty, false);
            let t = ((ly - (CELL_PX - 16)) as f32 / 16.0).clamp(0.0, 1.0);
            let earth_rgb = [f32::from(ea[0]) * 1.05, f32::from(ea[1]) * 0.96, f32::from(ea[2]) * 0.82];
            return lerp_rgb(earth_rgb, g, t * 0.55);
        }
        if a.stone && ly < 18 {
            // Stone gate lintel arch above the recessed door
            let mut st = sample_ashlar_stone(tx, ty, false);
            let k = if ly < 5 { 1.18 } else if ly >= 14 { 0.55 } else { 0.94 };
            st[0] *= k; st[1] *= k; st[2] *= k;
            return apply_damage(st, c.terrain, tx, ty);
        }
        let mut gate = sample_wood_planks(tx, ty, false, false);
        // Dark iron cross-bands and vertical iron hinge straps
        let strap_h = (ly >= 26 && ly <= 34) || (ly >= 60 && ly <= 68);
        let stud = strap_h && (lx % 16 == 8);
        if stud {
            gate = [148.0, 146.0, 152.0];
        } else if strap_h || lx < 5 || lx >= CELL_PX - 5 {
            gate = [46.0, 44.0, 48.0];
        }
        return apply_damage(gate, c.terrain, tx, ty);
    }

    // 7. Barbican solid masonry (`e = 11`, impassable)
    if c.elevation == 11 {
        let mut st = sample_ashlar_stone(tx, ty, true);
        // Deep crenellated machicolation slots along the center of the barbican
        let slot = (ly >= 34 && ly <= 60) && ((lx + 12) % 32 < 14);
        if slot {
            st = [34.0, 34.0, 38.0];
        } else if ly < 10 || lx < 8 {
            st[0] *= 1.20; st[1] *= 1.20; st[2] *= 1.20;
        } else if ly >= CELL_PX - 10 || lx >= CELL_PX - 8 {
            st[0] *= 0.62; st[1] *= 0.62; st[2] *= 0.62;
        }
        return apply_damage(st, c.terrain, tx, ty);
    }

    // 8. High elevation (`e = 4`): Stone Keep / Filled Bastions OR Wooden Watchtowers
    if c.elevation == 4 {
        if a.stone {
            // Dome center tiles get base bastion stone here; the conical dome overlay draws over them in Pass 2!
            if impassable && !a.dome_mask[i] {
                let rgb = sample_stone_parapet(tx, ty, lx, ly, nh, h_self, true);
                return apply_damage(rgb, c.terrain, tx, ty);
            }
            let mut rgb = sample_ashlar_stone(tx, ty, true);
            // Subtle inner shadow cast by taller perimeter parapet (`R`, height 5) on NW side
            let sh = cast_shadow_at(a, wx, wy, h_self);
            if sh > 0.01 {
                let k = 1.0 - sh * 0.72;
                rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
            }
            return apply_damage(rgb, c.terrain, tx, ty);
        } else {
            // Wooden gate towers & central wooden Keep (honey-oak deck + log rail parapet)
            if impassable {
                return apply_damage(sample_wood_tower_rim(tx, ty, lx, ly, nh, h_self), c.terrain, tx, ty);
            }
            return apply_damage(sample_wood_planks(tx, ty, true, true), c.terrain, tx, ty);
        }
    }

    // 9. Raised tower walk (`e = 3`, `RAISED_3`)
    if c.elevation == 3 {
        if a.stone {
            return apply_damage(sample_stone_stairs(tx, ty, lx, ly, nh, h_self, true), c.terrain, tx, ty);
        } else {
            return apply_damage(sample_wood_stairs(tx, ty, lx, ly, nh, h_self), c.terrain, tx, ty);
        }
    }

    // 10. Curtain wall level (`e = 2`): outer battlement/palisade face (`impassable`) vs 2-tile rampart (`passable`)
    if c.elevation == 2 {
        // Courtyard cottages (`surface == 7`) render grass underneath here; Pass 2 paints the cohesive roof + shadow!
        if c.surface == 7 {
            return sample_field_grass_f32(wx, wy, tx, ty, true);
        }
        if a.stone {
            if impassable {
                let rgb = sample_stone_parapet(tx, ty, lx, ly, nh, h_self, false);
                return apply_damage(rgb, c.terrain, tx, ty);
            }
            if c.gfx == 224 {
                return apply_damage(sample_stone_stairs(tx, ty, lx, ly, nh, h_self, true), c.terrain, tx, ty);
            }
            let mut rgb = sample_ashlar_stone(tx, ty, false);
            let sh = cast_shadow_at(a, wx, wy, h_self);
            if sh > 0.01 {
                let k = 1.0 - sh * 0.80;
                rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
            }
            return apply_damage(rgb, c.terrain, tx, ty);
        } else {
            if impassable {
                return apply_damage(sample_palisade_logs(tx, ty, lx, ly, wx, wy, nh), c.terrain, tx, ty);
            }
            // Walkable dark timber rampart catwalk oriented along the wall run
            let horiz = nh(0, -1) >= 3 || nh(0, 1) >= 3;
            let mut rgb = sample_wood_planks(tx, ty, horiz, false);
            let sh = cast_shadow_at(a, wx, wy, h_self);
            if sh > 0.01 {
                let k = 1.0 - sh * 0.72;
                rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
            }
            return apply_damage(rgb, c.terrain, tx, ty);
        }
    }

    // 11. Stairs / sloped earthen embankments (`e = 1`)
    if c.elevation == 1 {
        if a.stone {
            let mut rgb = sample_stone_stairs(tx, ty, lx, ly, nh, h_self, false);
            let sh = cast_shadow_at(a, wx, wy, h_self);
            if sh > 0.01 {
                let k = 1.0 - sh * 0.85;
                rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
            }
            return rgb;
        } else {
            // Check if adjacent to a wooden tower/keep (`h >= 4`): render wooden step-ladder!
            let adj_tower = nh(0, -1) >= 4 || nh(0, 1) >= 4 || nh(-1, 0) >= 4 || nh(1, 0) >= 4;
            if adj_tower {
                return sample_wood_stairs(tx, ty, lx, ly, nh, h_self);
            }
            // Otherwise: packed dirt earthen embankment sloping from timber rampart into bailey grass
            let ea = art_pack::earth().sample_u8(tx, ty);
            let gr = sample_field_grass_f32(wx, wy, tx, ty, true);
            let earth_rgb = [f32::from(ea[0]) * 1.08, f32::from(ea[1]) * 0.96, f32::from(ea[2]) * 0.78];
            let n = fbm2(wx * 2.4, wy * 2.4, 313);
            let mut rgb = lerp_rgb(earth_rgb, gr, (0.22 + (n - 0.5) * 0.30).clamp(0.0, 0.55));
            let sh = cast_shadow_at(a, wx, wy, h_self);
            if sh > 0.01 {
                let k = 1.0 - sh * 0.88;
                rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
            }
            return rgb;
        }
    }

    // 12. Gatehouse / Keep Archway passage (`gfx == 226`)
    if c.gfx == 226 {
        let mut st = sample_ashlar_stone(tx, ty, false);
        // Dark vaulted archway floor with darker tunnel mouth shading
        let k = if ly < 16 || ly >= CELL_PX - 16 { 0.42 } else { 0.62 };
        st[0] *= k; st[1] *= k; st[2] *= k;
        return st;
    }

    // 13. Filled Moat Causeway (packed earthen embankment with fascine timber logs)
    if a.is_filled_moat[i] {
        let ea = art_pack::earth().sample_u8(tx, ty);
        let mut rgb = [f32::from(ea[0]) * 1.12, f32::from(ea[1]) * 1.00, f32::from(ea[2]) * 0.80];
        if (ly % 16) < 2 {
            rgb[0] *= 0.82; rgb[1] *= 0.80; rgb[2] *= 0.78;
        }
        return rgb;
    }

    // 14. Organic Water Moat (with muddy shoreline banks & progressive shovel fill bar!)
    let w_val = sample_grid_f32(&a.water_smooth, wx, wy);
    if a.water_raw[i] || w_val > 0.24 {
        let frac = a.moat_fill_frac[i];
        if a.water_raw[i] && frac > 0.01 {
            let fill_h = (frac * CELL_PX as f32) as usize;
            if ly >= CELL_PX.saturating_sub(fill_h) {
                let ea = art_pack::earth().sample_u8(tx, ty);
                return [f32::from(ea[0]) * 1.12, f32::from(ea[1]) * 1.00, f32::from(ea[2]) * 0.80];
            }
        }
        let warp = (fbm2(wx * 1.6, wy * 1.6, 541) - 0.5) * 0.22;
        let wf = (w_val + warp).clamp(0.0, 1.0);
        let grass_rgb = sample_field_grass_f32(wx, wy, tx, ty, c.surface == siege::SURFACE_BAILEY);
        let ea = art_pack::earth().sample_u8(tx, ty);
        let bank_rgb = [f32::from(ea[0]) * 0.82, f32::from(ea[1]) * 0.74, f32::from(ea[2]) * 0.58];
        let wt = art_pack::water().sample_u8(tx, ty);
        let rip = (f32::from(wt[0]) - 118.0) * 0.28;
        let shallow = [42.0 + rip, 94.0 + rip, 108.0 + rip];
        let deep = [18.0 + rip * 0.7, 56.0 + rip * 0.7, 82.0 + rip * 0.7];

        let mut rgb = if wf < 0.28 {
            grass_rgb
        } else if wf < 0.44 {
            let t = smoothstep(0.28, 0.44, wf);
            lerp_rgb(grass_rgb, bank_rgb, t)
        } else if wf < 0.58 {
            let t = smoothstep(0.44, 0.58, wf);
            lerp_rgb(bank_rgb, shallow, t)
        } else {
            let t = smoothstep(0.58, 0.85, wf);
            lerp_rgb(shallow, deep, t)
        };
        let sh = cast_shadow_at(a, wx, wy, 0);
        if sh > 0.01 {
            let k = 1.0 - sh * 0.70;
            rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
        }
        return rgb;
    }

    // 15. Bailey Courtyard or Open Meadow Field with real NW->SE cast shadows!
    let mut rgb = sample_field_grass_f32(wx, wy, tx, ty, c.surface == siege::SURFACE_BAILEY);
    let sh = cast_shadow_at(a, wx, wy, 0);
    if sh > 0.01 {
        let k = 1.0 - sh;
        rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
    }
    rgb
}

/// Top-down beveled crenellated stone parapet/battlement matching `orig_castle_2..4.png`.
fn sample_stone_parapet<F: Fn(i32, i32) -> u8>(
    tx: i32,
    ty: i32,
    lx: usize,
    ly: usize,
    nh: F,
    h_self: u8,
    is_keep_rim: bool,
) -> [f32; 3] {
    let mut base = sample_ashlar_stone(tx, ty, is_keep_rim);
    // Exterior drop (facing open grass, bailey, moat, or much lower wall) gets full crenellated battlements!
    let ext_thresh = h_self.saturating_sub(1);
    let drop_n = nh(0, -1) < ext_thresh;
    let drop_s = nh(0, 1) < ext_thresh;
    let drop_w = nh(-1, 0) < ext_thresh;
    let drop_e = nh(1, 0) < ext_thresh;

    // Inner curb facing the walkable rampart/keep deck (`nh == h_self - 1`) gets a clean solid stone curb edge
    let inner_n = !drop_n && nh(0, -1) < h_self;
    let inner_s = !drop_s && nh(0, 1) < h_self;
    let inner_w = !drop_w && nh(-1, 0) < h_self;
    let inner_e = !drop_e && nh(1, 0) < h_self;

    // Raised stone battlement coping & merlons along exterior faces ONLY
    let bw = 24usize;
    let in_n = drop_n && ly < bw;
    let in_s = drop_s && ly >= CELL_PX - bw;
    let in_w = drop_w && lx < bw;
    let in_e = drop_e && lx >= CELL_PX - bw;

    let merlon_x = (lx % 48) < 30;
    let merlon_y = (ly % 48) < 30;
    let corner_cap = (in_n || in_s) && (in_w || in_e);
    let raised_coping = corner_cap
        || (in_n && merlon_x)
        || (in_s && merlon_x)
        || (in_w && merlon_y)
        || (in_e && merlon_y);

    if raised_coping {
        let mut cap = [base[0] * 1.24 + 14.0, base[1] * 1.24 + 14.0, base[2] * 1.24 + 16.0];
        let edge_nw = (in_n && ly < 6) || (in_w && lx < 6) || (in_s && ly == CELL_PX - bw) || (in_e && lx == CELL_PX - bw);
        let edge_se = (in_s && ly >= CELL_PX - 7) || (in_e && lx >= CELL_PX - 7) || (in_n && ly >= bw - 6) || (in_w && lx >= bw - 6);
        if edge_nw {
            cap[0] *= 1.18; cap[1] *= 1.18; cap[2] *= 1.18;
        } else if edge_se {
            cap[0] *= 0.56; cap[1] *= 0.56; cap[2] *= 0.56;
        }
        return cap;
    }

    // Subtle stone coping bevel along the inner parapet rim facing the walkable deck
    if (inner_n && ly < 8) || (inner_w && lx < 8) {
        base[0] *= 1.10; base[1] *= 1.10; base[2] *= 1.10;
        return base;
    }
    if (inner_s && ly >= CELL_PX - 10) || (inner_e && lx >= CELL_PX - 10) {
        base[0] *= 0.66; base[1] *= 0.66; base[2] *= 0.68;
        return base;
    }

    let outer_edge = (drop_n && ly < 10) || (drop_w && lx < 10);
    let shadow_edge = (drop_s && ly >= CELL_PX - 12) || (drop_e && lx >= CELL_PX - 12);
    if outer_edge {
        base[0] *= 1.12; base[1] *= 1.12; base[2] *= 1.12;
    } else if shadow_edge {
        base[0] *= 0.54; base[1] *= 0.54; base[2] *= 0.54;
    } else {
        base[0] *= 0.86; base[1] *= 0.86; base[2] *= 0.88;
    }
    base
}

/// Top-down stone staircase auto-oriented toward the higher adjacent wall/keep.
fn sample_stone_stairs<F: Fn(i32, i32) -> u8>(
    tx: i32,
    ty: i32,
    lx: usize,
    ly: usize,
    nh: F,
    h_self: u8,
    high: bool,
) -> [f32; 3] {
    let climb_ns = nh(0, -1) > h_self || nh(0, 1) > h_self;
    let climb_ew = nh(-1, 0) > h_self || nh(1, 0) > h_self;
    let vertical_steps = climb_ew && !climb_ns;

    let (along, across) = if vertical_steps { (lx, ly) } else { (ly, lx) };
    // Raised stone side stringers on edges
    if across < 10 || across >= CELL_PX - 10 {
        let s = sample_ashlar_stone(tx, ty, high);
        let k = if across < 10 { 1.18 } else { 0.66 };
        return [s[0] * k, s[1] * k, s[2] * k];
    }

    // 6 crisp stone stair treads per 96px cell (16px each)
    let step_pos = along % 16;
    let mut s = sample_ashlar_stone(tx, ty, true);
    let k = if step_pos < 3 {
        0.46 // sharp riser shadow line
    } else if step_pos < 7 {
        1.22 // bright sunlit nosing edge
    } else {
        0.96 // stone tread
    };
    s[0] *= k; s[1] *= k; s[2] *= k;
    s
}

/// Top-down sharpened upright wooden palisade log wall matching `orig_castle_0.png` & `orig_castle_1.png`.
fn sample_palisade_logs<F: Fn(i32, i32) -> u8>(
    tx: i32,
    ty: i32,
    lx: usize,
    ly: usize,
    wx: f32,
    wy: f32,
    nh: F,
) -> [f32; 3] {
    let grass_bg = sample_field_grass_f32(wx, wy, tx, ty, false);
    // Determine whether palisade log line runs horizontally (N/S outer edge) or vertically (E/W outer edge)
    let wall_e = nh(1, 0) >= 2;
    let wall_w = nh(-1, 0) >= 2;
    let wall_n = nh(0, -1) >= 2;
    let wall_s = nh(0, 1) >= 2;

    // Place 2 thick circular sharpened palisade log tips per tile along its run
    let (centers, r_log): (&[(f32, f32)], f32) = if (wall_e || wall_w) && !(wall_n && wall_s) {
        (&[(24.0, 48.0), (72.0, 48.0)], 25.0)
    } else if (wall_n || wall_s) && !(wall_e && wall_w) {
        (&[(48.0, 24.0), (48.0, 72.0)], 25.0)
    } else {
        // Corner / diagonal palisade bend
        (&[(30.0, 30.0), (66.0, 66.0), (30.0, 66.0)], 24.0)
    };

    let fx = lx as f32;
    let fy = ly as f32;
    let mut best_d = 999.0f32;
    let mut best_dx = 0.0f32;
    let mut best_dy = 0.0f32;
    for &(cx, cy) in centers {
        let dx = fx - cx;
        let dy = fy - cy;
        let d = (dx * dx + dy * dy).sqrt();
        if d < best_d {
            best_d = d;
            best_dx = dx;
            best_dy = dy;
        }
    }

    if best_d <= r_log {
        let nr = best_d / r_log;
        // Directional NW->SE cone lighting on sharpened stake tip!
        let dir = (-best_dx - best_dy) / (best_d.max(1.0) * 1.414);
        let facet = 0.84 + 0.34 * dir;
        if nr > 0.80 {
            // Dark rough bark collar ring
            let bark = [66.0 * facet, 42.0 * facet, 24.0 * facet];
            return bark;
        }
        // Pale freshly-hewed tan heartwood cone tapering to bright point at center
        let tip = 1.0 + (1.0 - nr) * 0.28;
        return [
            (168.0 * facet * tip).min(238.0),
            (142.0 * facet * tip).min(214.0),
            (100.0 * facet * tip).min(168.0),
        ];
    }

    // Dark timber backing beam & shadow behind the palisade logs
    if best_d <= r_log + 11.0 {
        return [58.0, 34.0, 18.0];
    }
    [grass_bg[0] * 0.62, grass_bg[1] * 0.62, grass_bg[2] * 0.62]
}

/// Top-down wooden watchtower / keep perimeter rail & corner posts (`R` on wooden castles).
fn sample_wood_tower_rim<F: Fn(i32, i32) -> u8>(
    tx: i32,
    ty: i32,
    lx: usize,
    ly: usize,
    nh: F,
    h_self: u8,
) -> [f32; 3] {
    let mut deck = sample_wood_planks(tx, ty, true, true);
    let drop_n = nh(0, -1) < h_self;
    let drop_s = nh(0, 1) < h_self;
    let drop_w = nh(-1, 0) < h_self;
    let drop_e = nh(1, 0) < h_self;

    let rail = (drop_n && ly < 22)
        || (drop_s && ly >= CELL_PX - 22)
        || (drop_w && lx < 22)
        || (drop_e && lx >= CELL_PX - 22);
    if rail {
        let mut beam = sample_wood_planks(tx, ty, drop_n || drop_s, false);
        let hi = (drop_n && ly < 6) || (drop_w && lx < 6);
        let lo = (drop_s && ly >= CELL_PX - 6) || (drop_e && lx >= CELL_PX - 6);
        let k = if hi { 1.35 } else if lo { 0.62 } else { 1.05 };
        beam[0] *= k; beam[1] *= k; beam[2] *= k;
        return beam;
    }
    deck[0] *= 0.92; deck[1] *= 0.92; deck[2] *= 0.92;
    deck
}

/// Top-down wooden step-ladder ascending into a wooden gate tower or Keep.
fn sample_wood_stairs<F: Fn(i32, i32) -> u8>(
    tx: i32,
    ty: i32,
    lx: usize,
    ly: usize,
    nh: F,
    h_self: u8,
) -> [f32; 3] {
    let climb_ew = (nh(-1, 0) > h_self || nh(1, 0) > h_self) && !(nh(0, -1) > h_self || nh(0, 1) > h_self);
    let (along, across) = if climb_ew { (lx, ly) } else { (ly, lx) };
    if across < 14 || across >= CELL_PX - 14 {
        return sample_wood_planks(tx, ty, !climb_ew, false);
    }
    let step = along % 16;
    let mut w = sample_wood_planks(tx, ty, !climb_ew, true);
    let k = if step < 3 { 0.45 } else if step < 7 { 1.18 } else { 0.94 };
    w[0] *= k; w[1] *= k; w[2] *= k;
    w
}

/// Shattered stone & timber rubble on a breached wall cell.
#[inline]
fn sample_rubble(tx: i32, ty: i32, wx: f32, wy: f32) -> [f32; 3] {
    let ea = art_pack::earth().sample_u8(tx, ty);
    let rk = art_pack::rock().sample_u8(tx, ty);
    let n = fbm2(wx * 5.2, wy * 5.2, 823);
    let chunk = smoothstep(0.42, 0.56, n);
    let dirt = [f32::from(ea[0]) * 0.78, f32::from(ea[1]) * 0.70, f32::from(ea[2]) * 0.58];
    let stone = [f32::from(rk[0]) * 0.95, f32::from(rk[1]) * 0.94, f32::from(rk[2]) * 0.92];
    lerp_rgb(dirt, stone, chunk)
}

fn render_siege_rect(
    pix: &mut Pixmap,
    field: &Battlefield,
    a: &SiegeAnalysis,
    cam: Camera,
    defender_team: Colour,
    clip: (i32, i32, i32, i32),
) {
    let x0 = clip.0.max(0) as usize;
    let y0 = clip.1.max(0) as usize;
    let x1 = clip.2.min(VIEW_PW as i32).max(0) as usize;
    let y1 = clip.3.min(VIEW_PH as i32).max(0) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let inv_cell = 1.0 / CELL_PX as f32;
    let cam_wx = cam.x as f32;
    let cam_wy = cam.y as f32;
    let base_tx = (cam.x * CELL_PX) as i32;
    let base_ty = (cam.y * CELL_PX) as i32;

    // --- PASS 1: Continuous Top-Down Terrain, Moats, Masonry, Palisades, Stairs & Cast Shadows ---
    let data = pix.data_mut();
    for py in y0..y1 {
        let cy = (cam.y + py / CELL_PX).min(DIM - 1);
        let ly = py % CELL_PX;
        let wy = cam_wy + (py as f32 + 0.5) * inv_cell;
        let ty = base_ty + py as i32;
        let row_off = py * VIEW_PW;
        for px in x0..x1 {
            let cx = (cam.x + px / CELL_PX).min(DIM - 1);
            let lx = px % CELL_PX;
            let wx = cam_wx + (px as f32 + 0.5) * inv_cell;
            let tx = base_tx + px as i32;
            let rgb = sample_siege_pixel(field, a, cx, cy, lx, ly, wx, wy, tx, ty);
            let idx = (row_off + px) * 4;
            data[idx] = rgb[0].clamp(0.0, 255.0) as u8;
            data[idx + 1] = rgb[1].clamp(0.0, 255.0) as u8;
            data[idx + 2] = rgb[2].clamp(0.0, 255.0) as u8;
            data[idx + 3] = 255;
        }
    }

    // --- PASS 2: Cohesive Multi-Cell Top-Down Architectural Overlays ---
    // (Round/pitched thatched cottages, conical round-bastion dome roofs, Keep heraldic flag)
    let clip_rect = (x0 as f32, y0 as f32, x1 as f32, y1 as f32);
    for cot in &a.cottages {
        draw_cottage_overlay(pix, cot, a.stone, cam, clip_rect);
    }
    for dome in &a.tower_domes {
        draw_tower_dome_overlay(pix, dome, cam, clip_rect);
    }
    // Draw fluttering Keep pennant flag on every `FLAG_KEEP` cell in view
    let cy0 = cam.y.saturating_sub(1);
    let cy1 = (cam.y + VIEW_ROWS + 1).min(DIM - 1);
    let cx0 = cam.x.saturating_sub(1);
    let cx1 = (cam.x + VIEW_COLS + 1).min(DIM - 1);
    for cy in cy0..=cy1 {
        for cx in cx0..=cx1 {
            if field.cells[cy * DIM + cx].flags & siege::FLAG_KEEP != 0 {
                draw_keep_flag_overlay(pix, cx, cy, cam, defender_team, clip_rect);
            }
        }
    }
}

/// Cohesive multi-cell golden thatched cottage (conical round hut on wood castles, pitched hall roof on stone castles).
fn draw_cottage_overlay(
    pix: &mut Pixmap,
    cot: &CottageBlob,
    stone: bool,
    cam: Camera,
    clip: (f32, f32, f32, f32),
) {
    let sx0 = (cot.x0 as f32 - cam.x as f32) * CELL_PX as f32;
    let sy0 = (cot.y0 as f32 - cam.y as f32) * CELL_PX as f32;
    let sx1 = ((cot.x1 + 1) as f32 - cam.x as f32) * CELL_PX as f32;
    let sy1 = ((cot.y1 + 1) as f32 - cam.y as f32) * CELL_PX as f32;
    let pad = CELL_PX as f32 * 0.6;
    if sx1 + pad < clip.0 || sx0 - pad > clip.2 || sy1 + pad < clip.1 || sy0 - pad > clip.3 {
        return;
    }

    let cx = (sx0 + sx1) * 0.5;
    let cy = (sy0 + sy1) * 0.5;
    let rw = (sx1 - sx0) * 0.5;
    let rh = (sy1 - sy0) * 0.5;
    let wheat = art_pack::wheat();
    let data = pix.data_mut();

    let rx0 = (sx0 - 4.0).max(clip.0).max(0.0) as usize;
    let ry0 = (sy0 - 4.0).max(clip.1).max(0.0) as usize;
    let rx1 = (sx1 + 38.0).min(clip.2).min(VIEW_PW as f32) as usize;
    let ry1 = (sy1 + 38.0).min(clip.3).min(VIEW_PH as f32) as usize;

    if !stone {
        // Round conical golden thatched hut (like orig_castle_0.png & orig_castle_1.png!)
        let rad = rw.min(rh) * 0.92;
        for py in ry0..ry1 {
            let row = py * VIEW_PW;
            for px in rx0..rx1 {
                let dx = px as f32 - cx;
                let dy = py as f32 - cy;
                let d = (dx * dx + dy * dy).sqrt();
                let idx = (row + px) * 4;
                if d <= rad {
                    let nr = d / rad;
                    let ang = dy.atan2(dx);
                    // Radial straw ribs & NW sunlight -> SE warm shade
                    let straw = ((ang * 26.0).sin() * 0.5 + 0.5) * 0.16;
                    let light = 0.84 + 0.34 * ((-dx - dy) / (d.max(1.0) * 1.414));
                    let wh = wheat.sample_u8(px as i32 + (cam.x * CELL_PX) as i32, py as i32 + (cam.y * CELL_PX) as i32);
                    let mut r = (f32::from(wh[0]) * 0.60 + 132.0) * (light + straw);
                    let mut g = (f32::from(wh[1]) * 0.55 + 94.0) * (light + straw);
                    let mut b = (f32::from(wh[2]) * 0.45 + 32.0) * (light + straw);
                    if nr < 0.08 {
                        // Central wooden cap finial
                        r = 128.0; g = 86.0; b = 42.0;
                    } else if nr > 0.92 {
                        r *= 0.62; g *= 0.62; b *= 0.62;
                    }
                    data[idx] = r.clamp(0.0, 255.0) as u8;
                    data[idx + 1] = g.clamp(0.0, 255.0) as u8;
                    data[idx + 2] = b.clamp(0.0, 255.0) as u8;
                } else {
                    // Crisp circular SE ground shadow
                    let sdx = px as f32 - (cx + 22.0);
                    let sdy = py as f32 - (cy + 22.0);
                    if sdx * sdx + sdy * sdy <= rad * rad {
                        data[idx] = (data[idx] as u16 * 56 / 100) as u8;
                        data[idx + 1] = (data[idx + 1] as u16 * 56 / 100) as u8;
                        data[idx + 2] = (data[idx + 2] as u16 * 56 / 100) as u8;
                    }
                }
            }
        }
    } else {
        // Pitched / hipped golden thatched medieval hall roof (like orig_castle_3.png & orig_castle_4.png!)
        let pad_in = 8.0f32;
        let x0 = sx0 + pad_in;
        let y0 = sy0 + pad_in;
        let x1 = sx1 - pad_in;
        let y1 = sy1 - pad_in;
        let w = (x1 - x0).max(1.0);
        let h = (y1 - y0).max(1.0);
        for py in ry0..ry1 {
            let row = py * VIEW_PW;
            for px in rx0..rx1 {
                let fx = px as f32;
                let fy = py as f32;
                let idx = (row + px) * 4;
                if fx >= x0 && fx <= x1 && fy >= y0 && fy <= y1 {
                    let dl = fx - x0;
                    let dr = x1 - fx;
                    let dt = fy - y0;
                    let db = y1 - fy;
                    // Four hipped roof facets: N (brightest), W (bright), E (mid-dark), S (shaded)
                    let min_x = dl.min(dr);
                    let min_y = dt.min(db);
                    let (slope_light, rib) = if min_y < min_x {
                        let r = (((fx as i32) % 9) == 0) as u8 as f32 * -0.10;
                        if dt < db { (1.20, r) } else { (0.68, r) }
                    } else {
                        let r = (((fy as i32) % 9) == 0) as u8 as f32 * -0.10;
                        if dl < dr { (1.06, r) } else { (0.76, r) }
                    };
                    let ridge = (min_x - min_y).abs() < 4.0 || (w > h && (dt - db).abs() < 4.0 && min_x >= min_y) || (h >= w && (dl - dr).abs() < 4.0 && min_y >= min_x);
                    let eaves = dl < 5.0 || dr < 5.0 || dt < 5.0 || db < 5.0;
                    let wh = wheat.sample_u8(px as i32 + (cam.x * CELL_PX) as i32, py as i32 + (cam.y * CELL_PX) as i32);
                    let k = (slope_light + rib) * if eaves { 0.56 } else if ridge { 1.15 } else { 1.0 };
                    let r = (f32::from(wh[0]) * 0.55 + 130.0) * k;
                    let g = (f32::from(wh[1]) * 0.52 + 88.0) * k;
                    let b = (f32::from(wh[2]) * 0.42 + 28.0) * k;
                    data[idx] = r.clamp(0.0, 255.0) as u8;
                    data[idx + 1] = g.clamp(0.0, 255.0) as u8;
                    data[idx + 2] = b.clamp(0.0, 255.0) as u8;
                } else if fx >= x0 + 18.0 && fx <= x1 + 22.0 && fy >= y0 + 18.0 && fy <= y1 + 22.0 {
                    // Crisp SE drop shadow cast onto bailey lawn
                    data[idx] = (data[idx] as u16 * 54 / 100) as u8;
                    data[idx + 1] = (data[idx + 1] as u16 * 54 / 100) as u8;
                    data[idx + 2] = (data[idx + 2] as u16 * 54 / 100) as u8;
                }
            }
        }
    }
}

/// Conical radial-rafter tower roof centered inside Royal Castle & Stone Castle round corner bastions!
fn draw_tower_dome_overlay(
    pix: &mut Pixmap,
    dome: &TowerDome,
    cam: Camera,
    clip: (f32, f32, f32, f32),
) {
    let cx = (dome.cx - cam.x as f32) * CELL_PX as f32;
    let cy = (dome.cy - cam.y as f32) * CELL_PX as f32;
    let rad = dome.radius_cells * CELL_PX as f32;
    if cx + rad + 26.0 < clip.0 || cx - rad > clip.2 || cy + rad + 26.0 < clip.1 || cy - rad > clip.3 {
        return;
    }

    let oak = art_pack::ui_oak();
    let rx0 = (cx - rad - 4.0).max(clip.0).max(0.0) as usize;
    let ry0 = (cy - rad - 4.0).max(clip.1).max(0.0) as usize;
    let rx1 = (cx + rad + 28.0).min(clip.2).min(VIEW_PW as f32) as usize;
    let ry1 = (cy + rad + 28.0).min(clip.3).min(VIEW_PH as f32) as usize;
    let data = pix.data_mut();

    for py in ry0..ry1 {
        let row = py * VIEW_PW;
        for px in rx0..rx1 {
            let dx = px as f32 - cx;
            let dy = py as f32 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            let idx = (row + px) * 4;
            if d <= rad {
                let nr = d / rad;
                let ang = dy.atan2(dx);
                // 12 radial timber roof rafters + concentric shingle rings (like orig_castle_4.png!)
                let spoke = ((ang * 6.0 / std::f32::consts::PI).fract() - 0.5).abs() < 0.09;
                let ring = ((nr * 8.0).fract()) < 0.13;
                let dir = (-dx - dy) / (d.max(1.0) * 1.414);
                let light = 0.80 + 0.42 * dir;
                let tex = oak.sample_u8(px as i32 + (cam.x * CELL_PX) as i32, py as i32 + (cam.y * CELL_PX) as i32);
                let mut r = (f32::from(tex[0]) * 0.55 + 88.0) * light;
                let mut g = (f32::from(tex[1]) * 0.52 + 56.0) * light;
                let mut b = (f32::from(tex[2]) * 0.48 + 38.0) * light;
                if spoke {
                    r *= 0.62; g *= 0.58; b *= 0.56;
                } else if ring {
                    r *= 0.78; g *= 0.76; b *= 0.74;
                }
                if nr > 0.91 {
                    // Dark iron/timber eaves collar
                    r *= 0.48; g *= 0.48; b *= 0.50;
                } else if nr < 0.11 {
                    // Sunlit iron-and-copper apex finial cap
                    r = 198.0 * light; g = 178.0 * light; b = 136.0 * light;
                }
                data[idx] = r.clamp(0.0, 255.0) as u8;
                data[idx + 1] = g.clamp(0.0, 255.0) as u8;
                data[idx + 2] = b.clamp(0.0, 255.0) as u8;
            } else {
                // Soft SE cast shadow of conical roof onto surrounding bastion stone deck
                let sdx = px as f32 - (cx + 16.0);
                let sdy = py as f32 - (cy + 16.0);
                if sdx * sdx + sdy * sdy <= rad * rad {
                    data[idx] = (data[idx] as u16 * 62 / 100) as u8;
                    data[idx + 1] = (data[idx + 1] as u16 * 62 / 100) as u8;
                    data[idx + 2] = (data[idx + 2] as u16 * 62 / 100) as u8;
                }
            }
        }
    }
}

/// Carved stone plinth + fluttering heraldic defender banner on the Keep objective tile (`FLAG_KEEP`).
fn draw_keep_flag_overlay(
    pix: &mut Pixmap,
    cx_cell: usize,
    cy_cell: usize,
    cam: Camera,
    defender_team: Colour,
    clip: (f32, f32, f32, f32),
) {
    let cx = (cx_cell as f32 - cam.x as f32 + 0.5) * CELL_PX as f32;
    let cy = (cy_cell as f32 - cam.y as f32 + 0.5) * CELL_PX as f32;
    if cx + 64.0 < clip.0 || cx - 48.0 > clip.2 || cy + 64.0 < clip.1 || cy - 64.0 > clip.3 {
        return;
    }

    let mut paint = Paint { anti_alias: true, ..Default::default() };
    let team = team_rgb(defender_team);

    // Shadow of pole & waving pennant onto the Keep deck
    if let Some(p) = PathBuilder::from_circle(cx + 8.0, cy + 8.0, 18.0) {
        paint.set_color(Color::from_rgba8(16, 16, 18, 105));
        pix.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }

    // Carved circular stone base plinth with gold trim ring
    if let Some(p) = PathBuilder::from_circle(cx, cy, 17.0) {
        paint.set_color(Color::from_rgba8(182, 178, 170, 255));
        pix.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        let st = Stroke { width: 3.0, ..Default::default() };
        paint.set_color(Color::from_rgba8(216, 174, 62, 255));
        pix.stroke_path(&p, &paint, &st, Transform::identity(), None);
    }

    // Swallowtail heraldic banner streaming toward SE/E
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy - 36.0);
    pb.cubic_to(cx + 16.0, cy - 42.0, cx + 28.0, cy - 30.0, cx + 44.0, cy - 35.0);
    pb.line_to(cx + 35.0, cy - 24.0);
    pb.line_to(cx + 44.0, cy - 13.0);
    pb.cubic_to(cx + 28.0, cy - 10.0, cx + 16.0, cy - 18.0, cx, cy - 12.0);
    pb.close();
    if let Some(flag_path) = pb.finish() {
        paint.set_color(Color::from_rgba8(team[0], team[1], team[2], 255));
        pix.fill_path(&flag_path, &paint, FillRule::Winding, Transform::identity(), None);
        let st = Stroke { width: 2.2, ..Default::default() };
        paint.set_color(Color::from_rgba8(236, 198, 86, 255));
        pix.stroke_path(&flag_path, &paint, &st, Transform::identity(), None);
    }

    // Upright iron-and-gold flagpole with finial sphere
    if let Some(r) = Rect::from_xywh(cx - 2.5, cy - 40.0, 5.0, 42.0) {
        paint.set_color(Color::from_rgba8(74, 54, 34, 255));
        pix.fill_rect(r, &paint, Transform::identity(), None);
    }
    if let Some(p) = PathBuilder::from_circle(cx, cy - 41.0, 5.5) {
        paint.set_color(Color::from_rgba8(244, 204, 78, 255));
        pix.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
    let _ = LineCap::Round;
}

fn shift_pixmap(pix: &mut Pixmap, dx: i32, dy: i32) {
    let w = pix.width() as i32;
    let h = pix.height() as i32;
    if dx == 0 && dy == 0 {
        return;
    }
    let data = pix.data_mut();
    let stride = w as usize * 4;
    if dy > 0 {
        for y in (dy..h).rev() {
            let src_y = (y - dy) as usize;
            let dst_y = y as usize;
            shift_row(data, src_y * stride, dst_y * stride, w, dx);
        }
    } else {
        for y in 0..(h + dy).max(0) {
            let src_y = (y - dy) as usize;
            let dst_y = y as usize;
            shift_row(data, src_y * stride, dst_y * stride, w, dx);
        }
    }
}

fn shift_row(data: &mut [u8], src_off: usize, dst_off: usize, w: i32, dx: i32) {
    let copy_w = (w - dx.abs()).max(0) as usize;
    if copy_w == 0 {
        return;
    }
    let bytes = copy_w * 4;
    let (s, d) = if dx >= 0 {
        (src_off, dst_off + dx as usize * 4)
    } else {
        (src_off + (-dx) as usize * 4, dst_off)
    };
    data.copy_within(s..s + bytes, d);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_to_buf(
        field: &Battlefield,
        siege: &SiegeState,
        cam: Camera,
        ground: Ground,
        team: Colour,
        tick: u32,
    ) -> Vec<u8> {
        let mut canvas = Canvas::new(640, 480);
        canvas.enable_detail();
        draw_siege_detail(&mut canvas, field, siege, cam, ground, team, tick);
        let w = 640 * SCALE;
        let h = 480 * SCALE;
        let pal = l2_formats::Palette::from_bytes(&[0u8; 768]).unwrap();
        let mut rgba = vec![0u8; w * h * 4];
        canvas.to_rgba_at(&pal, SCALE, &mut rgba);
        let mut rgb = Vec::with_capacity(VIEW_PW * VIEW_PH * 3);
        let ox = ORIGIN_X as usize * SCALE;
        let oy = ORIGIN_Y as usize * SCALE;
        for y in oy..oy + VIEW_PH {
            let row = y * w;
            for x in ox..ox + VIEW_PW {
                let i = (row + x) * 4;
                rgb.push(rgba[i]);
                rgb.push(rgba[i + 1]);
                rgb.push(rgba[i + 2]);
            }
        }
        rgb
    }

    fn diff_bytes(a: &[u8], b: &[u8]) -> usize {
        a.chunks_exact(3)
            .zip(b.chunks_exact(3))
            .filter(|(p, q)| p[0].abs_diff(q[0]) > 4 || p[1].abs_diff(q[1]) > 4 || p[2].abs_diff(q[2]) > 4)
            .count()
    }

    #[test]
    fn all_five_castle_tiers_and_dynamic_siege_states_render_distinctly() {
        let mut tier_frames = Vec::new();
        for level in 0..=4u8 {
            let field = siege::our_castle(level);
            let mut s = SiegeState::default();
            s.is_siege = true;
            s.castle_level = level;
            let ground = if level >= 2 { Ground::Stone } else { Ground::Wood };
            let half = 6 + level as i32 * 2;
            let cam = Camera::clamped(40 - 7, 24 + half - 10);
            let team = match level {
                0 => Colour::Red,
                1 => Colour::Blue,
                2 => Colour::Yellow,
                3 => Colour::Purple,
                _ => Colour::Red,
            };
            let rgb = render_to_buf(&field, &s, cam, ground, team, 12);
            tier_frames.push(rgb);
        }

        for w in tier_frames.windows(2) {
            let changed = diff_bytes(&w[0], &w[1]);
            assert!(changed > 50_000, "adjacent castle tiers too similar: {changed}");
        }

        let mut field = siege::our_castle(3);
        let mut s = SiegeState::default();
        s.is_siege = true;
        s.castle_level = 3;
        let cam = Camera::clamped(40 - 7, 24 + 12 - 10);
        let before = render_to_buf(&field, &s, cam, Ground::Stone, Colour::Blue, 10);

        assert!(siege::lower_drawbridge(&mut field, &mut s).is_some());
        let moat_y = 24 + 12 + 1;
        field.cells[moat_y * DIM + 33].terrain = id::WATER + 2;
        field.cells[moat_y * DIM + 34].terrain = id::WATER + 3;
        siege::fill_moat_cell(&mut field, &mut s, moat_y * DIM + 35);
        siege::fill_moat_cell(&mut field, &mut s, moat_y * DIM + 36);
        let wall_y = 24 + 12;
        field.cells[wall_y * DIM + 43].terrain = id::OPEN + 6;
        field.cells[wall_y * DIM + 44].terrain = id::OPEN + 12;
        siege::collapse_wall(&mut field, &mut s, wall_y * DIM + 45);
        siege::collapse_wall(&mut field, &mut s, wall_y * DIM + 46);
        field.cells[(wall_y + 2) * DIM + 45].surface = fire::SURFACE_BURNING;
        field.cells[(wall_y - 1) * DIM + 46].surface = fire::SURFACE_BURNING;

        let after = render_to_buf(&field, &s, cam, Ground::Stone, Colour::Blue, 24);
        assert!(
            diff_bytes(&before, &after) > 40_000,
            "dynamic siege state changes must visibly update terrain & fortifications"
        );

        let cam_corner = Camera::clamped(40 - 14, 24 + 12 - 10);
        let scrolled = render_to_buf(&field, &s, cam_corner, Ground::Stone, Colour::Blue, 24);
        CACHE.with(|slot| *slot.borrow_mut() = None);
        let fresh = render_to_buf(&field, &s, cam_corner, Ground::Stone, Colour::Blue, 24);
        let scroll_diff = diff_bytes(&scrolled, &fresh);
        assert!(
            scroll_diff < 128,
            "shift-panning scroll cache diverged by {scroll_diff} pixels from a fresh render"
        );
    }
}
