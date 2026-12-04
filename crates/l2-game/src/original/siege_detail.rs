//! Clean color-block 3x Siege Castle renderer over established sunlit field grass.
//!
//! Open meadow ground (`SURFACE_FIELD` / `SURFACE_GROUND`) uses the established
//! painterly sunlit meadow grass from `art_pack`, while every castle fortification
//! and structure cell renders as a crisp, unambiguous color block with a subtle
//! 1px cell grid matching exact Lords of the Realm II topology:
//! - Outer solid wall faces (`e=2, impassable`) vs 2-tile-deep rampart walks (`e=2, passable`)
//! - Filled-in round & square corner bastions (`e=4, passable`) + corner/keep roofs (`e=4, impassable`)
//! - Breakable wooden & stone doors/gates (`FLAG_WALL`) & working drawbridges (`FLAG_DRAWBRIDGE`)
//! - Courtyard stairs/ramps (`e=1` / `RAISED_2`), raised tower walks (`e=3`), cottages (`surface=7`),
//!   archways (`gfx=226`), barbican masonry (`e=11`), moats, breaches, and central Keep flags.

use std::cell::RefCell;

use l2_sim::{
    fire,
    siege::{self, SiegeState},
    terrain::{Battlefield, CELLS, DIM, flag, id},
};
use l2_view::{Canvas, detail::SCALE, figures::Colour, scene::*};
use tiny_skia::Pixmap;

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

struct SiegeAnalysis {
    stone: bool,
    water_raw: Vec<bool>,
    moat_fill_frac: Vec<f32>,
    is_filled_moat: Vec<bool>,
    burning: Vec<bool>,
    dock_ramp: Vec<bool>,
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
                let w = VIEW_PW as i32;
                let h = VIEW_PH as i32;

                if dx_px.abs() < VIEW_PW as isize && dy_px.abs() < VIEW_PH as isize {
                    shift_pixmap(&mut cache.pix, -dx_px as i32, -dy_px as i32);
                    if dx_px > 0 {
                        let rx0 = (w - dx_px as i32).max(0);
                        render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (rx0, 0, w, h));
                    } else if dx_px < 0 {
                        let rx1 = (-dx_px as i32).min(w);
                        render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (0, 0, rx1, h));
                    }
                    if dy_px > 0 {
                        let ry0 = (h - dy_px as i32).max(0);
                        render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (0, ry0, w, h));
                    } else if dy_px < 0 {
                        let ry1 = (-dy_px as i32).min(h);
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
        }
    }

    let wall_bbox = (wx0 <= wx1 && wy0 <= wy1).then_some((wx0, wy0, wx1, wy1));

    // Detect filled moat cells (`surface == SURFACE_FILLED == 1`) adjacent to water
    // within a moat ring around the castle (even when separated from the wall by a berm).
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
                    // A shoveled moat cell sits in a water channel (adjacent to water AND wall, or flanked by >=2 water cells)
                    if (water_adj >= 1 && adj_struct) || water_adj >= 2 {
                        is_filled_moat[i] = true;
                        moat_fill_frac[i] = 1.0;
                    }
                }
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
        moat_fill_frac,
        is_filled_moat,
        burning,
        dock_ramp,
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
fn darken_damage(base: [u8; 3], terrain: u8) -> [u8; 3] {
    if terrain > id::OPEN {
        let dmg = (terrain - id::OPEN).min(16) as u16;
        let k = 100u16.saturating_sub(dmg * 3);
        [
            (base[0] as u16 * k / 100) as u8,
            (base[1] as u16 * k / 100) as u8,
            (base[2] as u16 * k / 100) as u8,
        ]
    } else {
        base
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

/// Established painterly sunlit field grass matching `field_detail.rs`.
#[inline]
fn sample_field_grass(wx: f32, wy: f32, tx: i32, ty: i32) -> [u8; 3] {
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

    [
        r.clamp(0.0, 255.0) as u8,
        g.clamp(0.0, 255.0) as u8,
        b.clamp(0.0, 255.0) as u8,
    ]
}

/// Returns `Some(rgb)` for every castle/fortification color block, or `None` for open field meadow.
fn castle_block_rgb(
    field: &Battlefield,
    a: &SiegeAnalysis,
    cx: usize,
    cy: usize,
    lx: usize,
    ly: usize,
    defender_team: Colour,
) -> Option<[u8; 3]> {
    let i = cy * DIM + cx;
    let c = field.cells[i];
    let impassable = c.flags & flag::IMPASSABLE != 0;

    // Subtle 1px dark grid border on bottom & right edge of each 96x96 castle block
    let grid_edge = lx == CELL_PX - 1 || ly == CELL_PX - 1;
    let shade = |rgb: [u8; 3]| -> [u8; 3] {
        if grid_edge {
            [
                (rgb[0] as u16 * 84 / 100) as u8,
                (rgb[1] as u16 * 84 / 100) as u8,
                (rgb[2] as u16 * 84 / 100) as u8,
            ]
        } else {
            rgb
        }
    };

    // 1. Burning cell
    if a.burning[i] {
        let inner = (16..CELL_PX - 16).contains(&lx) && (16..CELL_PX - 16).contains(&ly);
        return Some(shade(if inner { [244, 168, 38] } else { [224, 62, 26] }));
    }

    // 2. Keep Flag (exact `FLAG_KEEP` tile: royal gold with defender banner stripe along top)
    if c.flags & siege::FLAG_KEEP != 0 {
        if ly < 14 && (10..CELL_PX - 10).contains(&lx) {
            return Some(shade(team_rgb(defender_team)));
        }
        let border = lx < 6 || lx >= CELL_PX - 6 || ly < 6 || ly >= CELL_PX - 6;
        return Some(shade(if border { [148, 112, 24] } else { [238, 194, 48] }));
    }

    // 3. Docked siege tower assault ramp
    if a.dock_ramp[i] {
        let stripe = (ly / 12) % 2 == 0;
        return Some(shade(if stripe { [232, 168, 48] } else { [186, 124, 34] }));
    }

    // 4. Lowered drawbridge oak plank span over the moat row directly south of the drawbridge
    if let Some((gx0, gcols, gy)) = a.gate_rect {
        if cx >= gx0 && cx < gx0 + gcols && cy == gy + 1 && a.gate_state == GateState::DrawbridgeLowered {
            let plank = (ly / 12) % 2 == 0;
            return Some(shade(if plank { [224, 164, 72] } else { [188, 130, 54] }));
        }
    }

    // 5. Drawbridge cell (`FLAG_DRAWBRIDGE` / `SURFACE_DRAWBRIDGE`)
    if c.flags & siege::FLAG_DRAWBRIDGE != 0 || c.surface == siege::SURFACE_DRAWBRIDGE {
        return Some(shade(match a.gate_state {
            GateState::DrawbridgeLowered => [224, 164, 72],
            GateState::Breached => [94, 82, 72],
            _ => [206, 62, 92],
        }));
    }

    // 6. Breached Wall / Rubble (`SURFACE_COLLAPSED`)
    if c.surface == siege::SURFACE_COLLAPSED {
        return Some(shade([94, 82, 72]));
    }

    // 7. Breakable Doors & Gates (`FLAG_WALL` / `SURFACE_WALL`)
    if c.flags & siege::FLAG_WALL != 0 || c.surface == siege::SURFACE_WALL {
        return Some(shade(darken_damage([208, 56, 48], c.terrain)));
    }

    // 8. Courtyard Cottages / Keep Doors (`surface == 7`)
    if c.surface == 7 {
        return Some(shade([224, 126, 42]));
    }

    // 9. Barbican solid masonry (`e = 11`, impassable)
    if c.elevation == 11 {
        return Some(shade(darken_damage([74, 72, 86], c.terrain)));
    }

    // 10. High elevation (`e = 4`): corner/keep roofs & parapets (`impassable`) vs filled bastion/keep deck (`passable`)
    if c.elevation == 4 {
        let base = if impassable {
            if a.stone { [116, 68, 64] } else { [92, 52, 24] }
        } else if a.stone {
            [196, 206, 222]
        } else {
            [194, 144, 86]
        };
        return Some(shade(darken_damage(base, c.terrain)));
    }

    // 11. Raised tower walk (`e = 3`, `RAISED_3`)
    if c.elevation == 3 {
        let base = if a.stone { [142, 164, 192] } else { [178, 126, 70] };
        return Some(shade(darken_damage(base, c.terrain)));
    }

    // 12. Curtain wall level (`e = 2`): outer solid wall face (`impassable`) vs inner ramp (`gfx=224`) vs 2-tile walkable rampart (`passable`)
    if c.elevation == 2 {
        let base = if impassable {
            if a.stone { [112, 110, 106] } else { [112, 68, 34] }
        } else if c.gfx == 224 {
            [142, 178, 214]
        } else if a.stone {
            [196, 190, 174]
        } else {
            [168, 118, 66]
        };
        return Some(shade(darken_damage(base, c.terrain)));
    }

    // 13. Courtyard stairs / sloped ramps (`e = 1`)
    if c.elevation == 1 {
        let step = (ly / 16) % 2 == 0;
        return Some(shade(if step { [72, 194, 206] } else { [52, 162, 176] }));
    }

    // 14. Filled Moat Causeway
    if a.is_filled_moat[i] {
        return Some(shade([172, 134, 82]));
    }

    // 15. Water Moat (with progressive fill bar from bottom when shoveled)
    if a.water_raw[i] {
        let frac = a.moat_fill_frac[i];
        if frac > 0.01 {
            let fill_h = (frac * CELL_PX as f32) as usize;
            if ly >= CELL_PX.saturating_sub(fill_h) {
                return Some(shade([172, 134, 82]));
            }
        }
        return Some(shade([42, 116, 172]));
    }

    // 16. Gatehouse / Keep Archway passage (`gfx == 226`)
    if c.gfx == 226 {
        return Some(shade([150, 184, 142]));
    }

    // 17. Bailey Courtyard (`SURFACE_BAILEY`)
    if c.surface == siege::SURFACE_BAILEY {
        return Some(shade([64, 114, 54]));
    }

    // 18. Open Field Meadow (`SURFACE_FIELD` / `SURFACE_GROUND`) -> use established painterly field grass
    None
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
            let rgb = match castle_block_rgb(field, a, cx, cy, lx, ly, defender_team) {
                Some(block) => block,
                None => {
                    let wx = cam_wx + (px as f32 + 0.5) * inv_cell;
                    let tx = base_tx + px as i32;
                    sample_field_grass(wx, wy, tx, ty)
                }
            };
            let idx = (row_off + px) * 4;
            data[idx] = rgb[0];
            data[idx + 1] = rgb[1];
            data[idx + 2] = rgb[2];
            data[idx + 3] = 255;
        }
    }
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
