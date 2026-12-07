//! High-resolution 3x top-down orthographic Siege Castle renderer.
//!
//! Styled directly after the classic top-down NW->SE lit architecture of Lords of the Realm II:
//! - Established sunlit painterly meadow grass outside the fortress (`art_pack::grass` + `wheat`)
//! - Silky-smooth domain-warped organic water moats with muddy earth shorelines (zero tile clipping
//!   or stray isolated moat artifacts) and progressive shoveled earthen causeways
//! - Heavy 3D beveled stone outer crenellated rampart walls (`W` / `R`) with bold corner capstones,
//!   pyramidal stair piers, and inner parapet drop faces clearly framing the 2-tile-deep ashlar
//!   walkable ramparts (`w`) and elevated Keep / filled round bastion decks (`H`)
//! - Uniform 360-degree 12-rafter conical tower dome roofs centered inside round corner & barbican bastions
//! - Passable-gradient auto-oriented bright stone staircases & wooden tower step-ladders
//! - Axe-hewn 6-facet pointed palisade log ends with rough bark collars, dark timber plank walkways,
//!   feathered earthen embankments, honey-oak watchtowers, and cohesive round/pitched thatched cottages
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
    cx: f32,
    cy: f32,
    radius_cells: f32,
}

struct SiegeAnalysis {
    stone: bool,
    water_raw: Vec<bool>,
    /// Two-pass smoothed organic moat mask (filtered of stray 1-tile isolated dots).
    water_smooth: Vec<f32>,
    /// Smoothed earthen embankment field on wooden castles so dirt slopes feather into bailey grass.
    earth_slope_smooth: Vec<f32>,
    moat_fill_frac: Vec<f32>,
    is_filled_moat: Vec<bool>,
    burning: Vec<bool>,
    dock_ramp: Vec<bool>,
    /// Visual structural height (0..=5) for crisp directional NW->SE cast shadows & bevels.
    height: Vec<u8>,
    /// True for `e=4, impassable` tiles belonging to a 2x2 conical tower dome center.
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
                let margin = (CELL_PX * 2) as i32;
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

fn blur_scalar_field(src: &[f32]) -> Vec<f32> {
    let mut dst = vec![0.0f32; CELLS];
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
                    sum += src[ny * DIM + nx] * w;
                    wt += w;
                }
            }
            dst[y * DIM + x] = sum / wt;
        }
    }
    dst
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
            if c.surface != siege::SURFACE_WATER
                && c.terrain != id::WATER
                && c.elevation >= 1
                && c.flags & 1 != 0
                && (64..=109).contains(&c.gfx)
            {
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

    // Filter stray isolated 1-tile moat noise (from original Stnfield edge scatter) so the visual
    // moat forms clean, unbroken curved waterways with zero disconnected glitch tiles.
    let mut water_vis = vec![0.0f32; CELLS];
    for y in 0..DIM {
        for x in 0..DIM {
            let i = y * DIM + x;
            if !water_raw[i] {
                continue;
            }
            let mut card = 0u8;
            if x > 0 && water_raw[i - 1] { card += 1; }
            if x + 1 < DIM && water_raw[i + 1] { card += 1; }
            if y > 0 && water_raw[i - DIM] { card += 1; }
            if y + 1 < DIM && water_raw[i + DIM] { card += 1; }
            if card >= 1 {
                water_vis[i] = 1.0;
            }
        }
    }
    // Two-pass smooth blur blended with raw core for silky-smooth organic moat shorelines!
    let pass1 = blur_scalar_field(&water_vis);
    let pass2 = blur_scalar_field(&pass1);
    let mut water_smooth = vec![0.0f32; CELLS];
    for i in 0..CELLS {
        water_smooth[i] = (water_vis[i] * 0.56 + pass1[i] * 0.28 + pass2[i] * 0.16).clamp(0.0, 1.0);
    }

    // Smooth earthen embankment mask on wooden castles so dirt slopes blend smoothly into bailey grass
    let mut earth_raw = vec![0.0f32; CELLS];
    if !stone {
        for y in 0..DIM {
            for x in 0..DIM {
                let i = y * DIM + x;
                let c = field.cells[i];
                if c.elevation == 1 && !is_wood_tower_stair(field, x, y) {
                    earth_raw[i] = 1.0;
                }
            }
        }
    }
    let earth_slope_smooth = blur_scalar_field(&earth_raw);

    let wall_bbox = (wx0 <= wx1 && wy0 <= wy1).then_some((wx0, wy0, wx1, wy1));

    // Detect filled moat causeway cells (`SURFACE_FILLED`) ONLY once troops have actually shoveled
    // earth into the moat (`siege.moat_filled > 0`); otherwise concave grass coves along curved
    // moats (`SURFACE_FIELD == SURFACE_FILLED == 1`) would falsely appear as square dirt blocks!
    if siege.moat_filled > 0 {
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
                        if (water_adj >= 1 && adj_struct) || water_adj >= 3 {
                            is_filled_moat[i] = true;
                            moat_fill_frac[i] = 1.0;
                        }
                    }
                }
            }
        }
    }

    // Detect interior 2x2 conical tower roofs (`e=4, impassable` enclosed by `e=4, passable` bastion deck)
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
                            radius_cells: 1.24,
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
        earth_slope_smooth,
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

/// True when an `e=1` cell on a wooden castle is a real wooden stair (flanked by tower/pier walls
/// like `RsR`, `WsW`, or entering a Keep/tower) rather than the continuous inner earthen berm.
fn is_wood_tower_stair(field: &Battlefield, cx: usize, cy: usize) -> bool {
    let at = |dx: i32, dy: i32| {
        let nx = cx as i32 + dx;
        let ny = cy as i32 + dy;
        if (0..DIM as i32).contains(&nx) && (0..DIM as i32).contains(&ny) {
            Some(field.cells[ny as usize * DIM + nx as usize])
        } else {
            None
        }
    };
    let is_imp_wall = |dx: i32, dy: i32| {
        at(dx, dy).is_some_and(|c| c.elevation >= 2 && c.flags & flag::IMPASSABLE != 0)
    };
    let is_tower_or_keep = |dx: i32, dy: i32| {
        at(dx, dy).is_some_and(|c| c.elevation >= 3 || c.flags & siege::FLAG_KEEP != 0)
    };
    // Flanked on both opposite sides by impassable timber piers (`RsR` or `WsW`), or directly abutting a tower/keep!
    (is_imp_wall(-1, 0) && is_imp_wall(1, 0))
        || (is_imp_wall(0, -1) && is_imp_wall(0, 1))
        || is_tower_or_keep(0, -1)
        || is_tower_or_keep(0, 1)
        || is_tower_or_keep(-1, 0)
        || is_tower_or_keep(1, 0)
}

/// Determine whether a staircase at `(cx, cy)` climbs East-West (`true` = vertical step lines)
/// or North-South (`false` = horizontal step lines) strictly by checking **passable** neighbors,
/// so flanking impassable stone piers (`WsW`) or tower walls (`RsR`) never flip stair direction!
fn stair_climbs_ew(field: &Battlefield, cx: usize, cy: usize) -> bool {
    let self_e = field.cells[cy * DIM + cx].elevation as i32;
    let pass_e = |dx: i32, dy: i32| -> Option<i32> {
        let nx = cx as i32 + dx;
        let ny = cy as i32 + dy;
        if !(0..DIM as i32).contains(&nx) || !(0..DIM as i32).contains(&ny) {
            return None;
        }
        let nc = field.cells[ny as usize * DIM + nx as usize];
        // Ignore impassable walls/piers (`W`, `R`, `B`, cottages `surface=7`); include passable floors & gates
        if (nc.flags & flag::IMPASSABLE != 0 && nc.flags & siege::FLAG_WALL == 0) || nc.surface == 7 {
            return None;
        }
        let e = if nc.flags & siege::FLAG_KEEP != 0 {
            self_e + 1
        } else {
            nc.elevation as i32
        };
        Some(e)
    };

    let n = pass_e(0, -1);
    let s = pass_e(0, 1);
    let w = pass_e(-1, 0);
    let e = pass_e(1, 0);

    let grad_ns = match (n, s) {
        (Some(a), Some(b)) => (a - b).abs() * 2 + i32::from(a != self_e || b != self_e),
        (Some(a), None) => (a - self_e).abs(),
        (None, Some(b)) => (b - self_e).abs(),
        (None, None) => 0,
    };
    let grad_ew = match (w, e) {
        (Some(a), Some(b)) => (a - b).abs() * 2 + i32::from(a != self_e || b != self_e),
        (Some(a), None) => (a - self_e).abs(),
        (None, Some(b)) => (b - self_e).abs(),
        (None, None) => 0,
    };

    if grad_ew != grad_ns {
        return grad_ew > grad_ns;
    }
    // Tie-breaker: if flanked N & S by impassable piers, climb E-W; if flanked E & W, climb N-S.
    let imp_ew = w.is_none() && e.is_none();
    let imp_ns = n.is_none() && s.is_none();
    imp_ns && !imp_ew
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

    let course_h = 16i32;
    let block_w = 32i32;
    let row = ty.div_euclid(course_h);
    let shift = (row & 1) * (block_w / 2);
    let bx = (tx + shift).div_euclid(block_w);
    let lx = (tx + shift).rem_euclid(block_w);
    let ly = ty.rem_euclid(course_h);

    let block_var = 0.88 + 0.24 * hash_f32(bx, row, 409);
    let mortar = lx <= 1 || ly <= 1;
    let bevel_hi = !mortar && (lx == 2 || ly == 2);
    let bevel_lo = !mortar && (lx == block_w - 1 || ly == course_h - 1);

    let grain = (f32::from(rk[0]) * 0.65 + f32::from(rk2[0]) * 0.35) / 145.0;
    let base_l = if bright_keep { 142.0 } else { 116.0 };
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

/// Dressed lighter stone slab for raised battlement parapets, merlons & corner capstones.
#[inline]
fn sample_dressed_parapet_stone(tx: i32, ty: i32) -> [f32; 3] {
    let rock = art_pack::rock();
    let rk = rock.sample_u8(tx, ty);
    let grain = (f32::from(rk[0]) * 0.7 + 44.0) / 150.0;
    let l = 178.0 * (0.80 + 0.24 * grain);
    [l * 0.99, l * 1.00, l * 1.02]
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
        [194.0, 158.0, 102.0]
    } else {
        [98.0, 56.0, 28.0]
    };
    let k = var * (0.72 + 0.30 * g_lum) * if seam { 0.40 } else if hi { 1.12 } else { 1.0 };
    rgb[0] *= k;
    rgb[1] *= k;
    rgb[2] *= k;
    rgb
}

/// Directional NW->SE cast shadow factor (`0.0` = full sun, up to `0.50` = deep cast shadow).
#[inline]
fn cast_shadow_at(a: &SiegeAnalysis, wx: f32, wy: f32, self_h: u8) -> f32 {
    let mut best = 0.0f32;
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
                let s = (0.36 + dh * 0.05).min(0.48) * fade;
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

    let nh = |dx: i32, dy: i32| -> u8 {
        let nx = cx as i32 + dx;
        let ny = cy as i32 + dy;
        if (0..DIM as i32).contains(&nx) && (0..DIM as i32).contains(&ny) {
            a.height[ny as usize * DIM + nx as usize]
        } else {
            0
        }
    };

    // 1. Burning cell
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
        if lx < 8 || lx >= CELL_PX - 8 {
            rgb = [72.0, 74.0, 78.0];
        }
        return rgb;
    }

    // 3. Lowered oak drawbridge spanning over the moat channel (`cy == gy + 1`)
    if let Some((gx0, gcols, gy)) = a.gate_rect {
        if cx >= gx0 && cx < gx0 + gcols && cy == gy + 1 && a.gate_state == GateState::DrawbridgeLowered {
            let mut rgb = sample_wood_planks(tx, ty, true, true);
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
        if ly < 22 {
            let mut st = sample_ashlar_stone(tx, ty, false);
            let bev = if ly < 6 { 1.18 } else if ly >= 18 { 0.58 } else { 0.92 };
            st[0] *= bev; st[1] *= bev; st[2] *= bev;
            return st;
        }
        let mut wood = sample_wood_planks(tx, ty, false, true);
        if ly < 32 {
            wood[0] *= 0.48; wood[1] *= 0.48; wood[2] *= 0.48;
        } else if ly >= CELL_PX - 14 {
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
        if ly >= CELL_PX - 16 {
            let ea = art_pack::earth().sample_u8(tx, ty);
            let g = sample_field_grass_f32(wx, wy, tx, ty, false);
            let t = ((ly - (CELL_PX - 16)) as f32 / 16.0).clamp(0.0, 1.0);
            let earth_rgb = [f32::from(ea[0]) * 1.05, f32::from(ea[1]) * 0.96, f32::from(ea[2]) * 0.82];
            return lerp_rgb(earth_rgb, g, t * 0.55);
        }
        if a.stone && ly < 18 {
            let mut st = sample_ashlar_stone(tx, ty, false);
            let k = if ly < 5 { 1.18 } else if ly >= 14 { 0.55 } else { 0.94 };
            st[0] *= k; st[1] *= k; st[2] *= k;
            return apply_damage(st, c.terrain, tx, ty);
        }
        let mut gate = sample_wood_planks(tx, ty, false, false);
        let strap_h = (ly >= 26 && ly <= 34) || (ly >= 60 && ly <= 68);
        let stud = strap_h && (lx % 16 == 8);
        if stud {
            gate = [148.0, 146.0, 152.0];
        } else if strap_h || lx < 5 || lx >= CELL_PX - 5 {
            gate = [46.0, 44.0, 48.0];
        }
        return apply_damage(gate, c.terrain, tx, ty);
    }

    // 7. Barbican solid masonry bridge / murder-hole arch span (`gfx == 220` or `e == 11`)
    if c.elevation == 11 || (a.stone && c.gfx == 220) {
        let mut st = sample_ashlar_stone(tx, ty, true);
        // Heavy crenellated stone bridge span with dark murder-hole slots along top/bottom parapet
        if ly < 14 {
            let mut cap = sample_dressed_parapet_stone(tx, ty);
            cap[0] *= 1.12; cap[1] *= 1.12; cap[2] *= 1.12;
            return apply_damage(cap, c.terrain, tx, ty);
        } else if ly >= CELL_PX - 14 {
            let mut cap = sample_dressed_parapet_stone(tx, ty);
            cap[0] *= 0.58; cap[1] *= 0.58; cap[2] *= 0.60;
            return apply_damage(cap, c.terrain, tx, ty);
        }
        let slot = (ly >= 38 && ly <= 58) && ((lx + 16) % 32 < 12);
        if slot {
            st = [30.0, 30.0, 34.0];
        }
        return apply_damage(st, c.terrain, tx, ty);
    }

    // 8. High elevation (`e = 4`): Stone Keep / Filled Bastions OR Wooden Watchtowers
    if c.elevation == 4 {
        if a.stone {
            if impassable && !a.dome_mask[i] {
                let rgb = sample_stone_parapet(field, cx, cy, tx, ty, lx, ly, nh, h_self, true);
                return apply_damage(rgb, c.terrain, tx, ty);
            }
            let mut rgb = sample_ashlar_stone(tx, ty, true);
            let sh = cast_shadow_at(a, wx, wy, h_self);
            if sh > 0.01 {
                let k = 1.0 - sh * 0.65;
                rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
            }
            return apply_damage(rgb, c.terrain, tx, ty);
        } else {
            if impassable {
                return apply_damage(sample_wood_tower_rim(tx, ty, lx, ly, nh, h_self), c.terrain, tx, ty);
            }
            return apply_damage(sample_wood_planks(tx, ty, true, true), c.terrain, tx, ty);
        }
    }

    // 9. Raised tower stairs / steps (`e = 3`, `RAISED_3`)
    if c.elevation == 3 {
        let climbs_ew = stair_climbs_ew(field, cx, cy);
        if a.stone {
            return apply_damage(sample_stone_stairs(tx, ty, lx, ly, climbs_ew), c.terrain, tx, ty);
        } else {
            return apply_damage(sample_wood_stairs(tx, ty, lx, ly, climbs_ew), c.terrain, tx, ty);
        }
    }

    // 10. Curtain wall level (`e = 2`)
    if c.elevation == 2 {
        if c.surface == 7 {
            return sample_field_grass_f32(wx, wy, tx, ty, true);
        }
        if a.stone {
            if impassable {
                let rgb = sample_stone_parapet(field, cx, cy, tx, ty, lx, ly, nh, h_self, false);
                return apply_damage(rgb, c.terrain, tx, ty);
            }
            if c.gfx == 224 {
                let climbs_ew = stair_climbs_ew(field, cx, cy);
                return apply_damage(sample_stone_stairs(tx, ty, lx, ly, climbs_ew), c.terrain, tx, ty);
            }
            let mut rgb = sample_ashlar_stone(tx, ty, false);
            // Crisp drop-off curb along inner bailey courtyard edge so the 2-tile rampart stands out cleanly!
            let drop_n = nh(0, -1) == 0 && ly < 8;
            let drop_s = nh(0, 1) == 0 && ly >= CELL_PX - 10;
            let drop_w = nh(-1, 0) == 0 && lx < 8;
            let drop_e = nh(1, 0) == 0 && lx >= CELL_PX - 10;
            if drop_s || drop_e {
                rgb[0] *= 0.60; rgb[1] *= 0.60; rgb[2] *= 0.62;
            } else if drop_n || drop_w {
                rgb[0] *= 1.14; rgb[1] *= 1.14; rgb[2] *= 1.14;
            }
            let sh = cast_shadow_at(a, wx, wy, h_self);
            if sh > 0.01 {
                let k = 1.0 - sh * 0.72;
                rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
            }
            return apply_damage(rgb, c.terrain, tx, ty);
        } else {
            if impassable {
                return apply_damage(sample_palisade_logs(cx, cy, tx, ty, lx, ly, wx, wy, nh), c.terrain, tx, ty);
            }
            let horiz = nh(0, -1) >= 3 || nh(0, 1) >= 3;
            let mut rgb = sample_wood_planks(tx, ty, horiz, false);
            let sh = cast_shadow_at(a, wx, wy, h_self);
            if sh > 0.01 {
                let k = 1.0 - sh * 0.68;
                rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
            }
            return apply_damage(rgb, c.terrain, tx, ty);
        }
    }

    // 11. Stairs / sloped earthen embankments (`e = 1`)
    if c.elevation == 1 {
        if a.stone {
            let climbs_ew = stair_climbs_ew(field, cx, cy);
            return sample_stone_stairs(tx, ty, lx, ly, climbs_ew);
        } else if is_wood_tower_stair(field, cx, cy) {
            let climbs_ew = stair_climbs_ew(field, cx, cy);
            return sample_wood_stairs(tx, ty, lx, ly, climbs_ew);
        } else {
            // Smooth feathered earthen embankment sloping down from wooden rampart into bailey grass
            let ea = art_pack::earth().sample_u8(tx, ty);
            let gr = sample_field_grass_f32(wx, wy, tx, ty, true);
            let earth_rgb = [f32::from(ea[0]) * 1.04, f32::from(ea[1]) * 0.92, f32::from(ea[2]) * 0.72];
            let es = sample_grid_f32(&a.earth_slope_smooth, wx, wy);
            let n = (fbm2(wx * 2.2, wy * 2.2, 313) - 0.5) * 0.22;
            let t = smoothstep(0.18, 0.72, es + n);
            let mut rgb = lerp_rgb(gr, earth_rgb, t * 0.82);
            let sh = cast_shadow_at(a, wx, wy, h_self);
            if sh > 0.01 {
                let k = 1.0 - sh * 0.78;
                rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
            }
            return rgb;
        }
    }

    // 12. Gatehouse / Keep Archway passage (`gfx == 226`)
    if c.gfx == 226 {
        let mut st = sample_ashlar_stone(tx, ty, false);
        let k = if ly < 16 || ly >= CELL_PX - 16 { 0.42 } else { 0.62 };
        st[0] *= k; st[1] *= k; st[2] *= k;
        return st;
    }

    // 13. Filled Moat Causeway
    if a.is_filled_moat[i] {
        let ea = art_pack::earth().sample_u8(tx, ty);
        let mut rgb = [f32::from(ea[0]) * 1.12, f32::from(ea[1]) * 1.00, f32::from(ea[2]) * 0.80];
        if (ly % 16) < 2 {
            rgb[0] *= 0.82; rgb[1] *= 0.80; rgb[2] *= 0.78;
        }
        return rgb;
    }

    // 14. Progressive shovel fill bar on partially filled water cells
    if a.water_raw[i] && a.moat_fill_frac[i] > 0.01 {
        let fill_h = (a.moat_fill_frac[i] * CELL_PX as f32) as usize;
        if ly >= CELL_PX.saturating_sub(fill_h) {
            let ea = art_pack::earth().sample_u8(tx, ty);
            return [f32::from(ea[0]) * 1.12, f32::from(ea[1]) * 1.00, f32::from(ea[2]) * 0.80];
        }
    }

    // 15. Continuous Domain-Warped Organic Water Moat (ZERO cell-boundary square glitches!)
    let warp_x = (fbm2(wx * 0.95 + 13.7, wy * 0.95 - 9.2, 541) - 0.5) * 0.36;
    let warp_y = (fbm2(wx * 0.95 - 5.4, wy * 0.95 + 11.3, 577) - 0.5) * 0.36;
    let wf = sample_grid_f32(&a.water_smooth, wx + warp_x, wy + warp_y);

    let mut rgb = sample_field_grass_f32(wx, wy, tx, ty, c.surface == siege::SURFACE_BAILEY);
    // Feathered earthen embankment apron spilling gently into adjacent bailey grass on wooden castles
    if !a.stone && c.surface == siege::SURFACE_BAILEY {
        let es = sample_grid_f32(&a.earth_slope_smooth, wx + warp_x * 0.4, wy + warp_y * 0.4);
        if es > 0.16 {
            let ea = art_pack::earth().sample_u8(tx, ty);
            let earth_rgb = [f32::from(ea[0]) * 1.02, f32::from(ea[1]) * 0.90, f32::from(ea[2]) * 0.70];
            rgb = lerp_rgb(rgb, earth_rgb, smoothstep(0.16, 0.58, es) * 0.65);
        }
    }

    if wf > 0.20 {
        let ea = art_pack::earth().sample_u8(tx, ty);
        let bank_rgb = [f32::from(ea[0]) * 0.82, f32::from(ea[1]) * 0.74, f32::from(ea[2]) * 0.58];
        let wt = art_pack::water().sample_u8(tx, ty);
        let rip = (f32::from(wt[0]) - 118.0) * 0.28;
        let shallow = [40.0 + rip, 94.0 + rip, 108.0 + rip];
        let deep = [18.0 + rip * 0.7, 56.0 + rip * 0.7, 84.0 + rip * 0.7];

        rgb = if wf < 0.38 {
            lerp_rgb(rgb, bank_rgb, smoothstep(0.20, 0.38, wf))
        } else if wf < 0.54 {
            lerp_rgb(bank_rgb, shallow, smoothstep(0.38, 0.54, wf))
        } else {
            lerp_rgb(shallow, deep, smoothstep(0.54, 0.82, wf))
        };
    }

    let sh = cast_shadow_at(a, wx, wy, 0);
    if sh > 0.01 {
        let k = 1.0 - sh * if wf > 0.50 { 0.65 } else { 1.0 };
        rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
    }
    rgb
}

/// Bold, heavy 3D beveled stone outer crenellated parapet wall & pyramidal stair piers
/// matching `orig_castle_2..4.png`!
#[allow(clippy::too_many_arguments)]
fn sample_stone_parapet<F: Fn(i32, i32) -> u8>(
    field: &Battlefield,
    cx: usize,
    cy: usize,
    tx: i32,
    ty: i32,
    lx: usize,
    ly: usize,
    nh: F,
    h_self: u8,
    is_keep_rim: bool,
) -> [f32; 3] {
    let is_imp_same = |dx: i32, dy: i32| -> bool {
        let nx = cx as i32 + dx;
        let ny = cy as i32 + dy;
        if !(0..DIM as i32).contains(&nx) || !(0..DIM as i32).contains(&ny) {
            return false;
        }
        let nc = field.cells[ny as usize * DIM + nx as usize];
        nc.elevation == field.cells[cy * DIM + cx].elevation && nc.flags & flag::IMPASSABLE != 0
    };

    // 1) Isolated inner stair pier (`W` flanked by stairs/bailey, zero cardinal `W` neighbors):
    //    render as a crisp 3D pyramidal chamfered stone turret cap (just like orig_castle_3.png)!
    let same_n = is_imp_same(0, -1);
    let same_s = is_imp_same(0, 1);
    let same_w = is_imp_same(-1, 0);
    let same_e = is_imp_same(1, 0);
    if !same_n && !same_s && !same_w && !same_e {
        return sample_pyramidal_stone_pier(tx, ty, lx, ly);
    }

    // 2) Continuous outer stone battlement rampart wall!
    let ext_thresh = h_self.saturating_sub(1);
    let drop_n = nh(0, -1) < ext_thresh;
    let drop_s = nh(0, 1) < ext_thresh;
    let drop_w = nh(-1, 0) < ext_thresh;
    let drop_e = nh(1, 0) < ext_thresh;

    // Inner step down onto walkable rampart/keep deck (`nh == h_self - 1`)
    let inner_n = !drop_n && nh(0, -1) < h_self;
    let inner_s = !drop_s && nh(0, 1) < h_self;
    let inner_w = !drop_w && nh(-1, 0) < h_self;
    let inner_e = !drop_e && nh(1, 0) < h_self;

    // Thick, substantial raised stone parapet band (`56px` deep out of 96px!) with crisp inner drop face
    let band = 56usize;
    let in_n = drop_n && ly < band;
    let in_s = drop_s && ly >= CELL_PX - band;
    let in_w = drop_w && lx < band;
    let in_e = drop_e && lx >= CELL_PX - band;

    // Wide solid stone merlons (34px) separated by crisp dark recessed embrasure notches (14px)
    let merlon_x = (lx % 48) < 34;
    let merlon_y = (ly % 48) < 34;
    let corner_cap = (in_n || in_s) && (in_w || in_e);
    let in_merlon = corner_cap
        || (in_n && (merlon_x || ly >= 26))
        || (in_s && (merlon_x || ly < CELL_PX - 26))
        || (in_w && (merlon_y || lx >= 26))
        || (in_e && (merlon_y || lx < CELL_PX - 26));

    // Embrasure notch along very outer 26px of straight battlement wall
    let in_embrasure = (in_n && !merlon_x && ly < 26 && !corner_cap)
        || (in_s && !merlon_x && ly >= CELL_PX - 26 && !corner_cap)
        || (in_w && !merlon_y && lx < 26 && !corner_cap)
        || (in_e && !merlon_y && lx >= CELL_PX - 26 && !corner_cap);

    if in_embrasure {
        let mut emb = sample_ashlar_stone(tx, ty, false);
        emb[0] *= 0.56; emb[1] *= 0.56; emb[2] *= 0.58;
        return emb;
    }

    if in_merlon {
        let mut cap = sample_dressed_parapet_stone(tx, ty);
        // Crisp 3D chamfered bevel edges on the outer parapet wall!
        let outer_hi = (drop_n && ly < 10) || (drop_w && lx < 10);
        let outer_lo = (drop_s && ly >= CELL_PX - 11) || (drop_e && lx >= CELL_PX - 11);
        let inner_drop = (in_n && ly >= band - 11)
            || (in_w && lx >= band - 11)
            || (in_s && ly < CELL_PX - band + 11)
            || (in_e && lx < CELL_PX - band + 11);
        let merlon_side_hi = ((in_n || in_s) && !corner_cap && (lx % 48) < 5)
            || ((in_w || in_e) && !corner_cap && (ly % 48) < 5);
        let merlon_side_lo = ((in_n || in_s) && !corner_cap && (lx % 48) >= 30 && (lx % 48) < 34)
            || ((in_w || in_e) && !corner_cap && (ly % 48) >= 30 && (ly % 48) < 34);

        if outer_hi || merlon_side_hi {
            cap[0] *= 1.18; cap[1] *= 1.18; cap[2] *= 1.18;
        } else if outer_lo || inner_drop {
            cap[0] *= 0.52; cap[1] *= 0.52; cap[2] *= 0.54;
        } else if merlon_side_lo {
            cap[0] *= 0.72; cap[1] *= 0.72; cap[2] *= 0.74;
        } else {
            // Recessed stone joint lines along the parapet wall top
            if (lx % 48 == 0) || (ly % 48 == 0) {
                cap[0] *= 0.78; cap[1] *= 0.78; cap[2] *= 0.80;
            }
        }
        return cap;
    }

    // Remainder of parapet tile (between raised battlement wall and walkable rampart/keep):
    // clean recessed stone shelf with bold shadowed curb where it steps down to `w`/`H`
    let mut base = sample_ashlar_stone(tx, ty, is_keep_rim);
    if (inner_s && ly >= CELL_PX - 12) || (inner_e && lx >= CELL_PX - 12) {
        base[0] *= 0.54; base[1] *= 0.54; base[2] *= 0.56;
    } else if (inner_n && ly < 10) || (inner_w && lx < 10) {
        base[0] *= 1.14; base[1] *= 1.14; base[2] *= 1.14;
    } else {
        base[0] *= 0.84; base[1] *= 0.84; base[2] *= 0.86;
    }
    base
}

/// 3D chamfered pyramidal stone turret pier cap (flanking stone staircases `WsW`, like `orig_castle_3.png`).
fn sample_pyramidal_stone_pier(tx: i32, ty: i32, lx: usize, ly: usize) -> [f32; 3] {
    let mut st = sample_dressed_parapet_stone(tx, ty);
    let dx = lx as f32 - (CELL_PX as f32 * 0.5);
    let dy = ly as f32 - (CELL_PX as f32 * 0.5);
    let edge = dx.abs().max(dy.abs());
    if edge >= 41.0 {
        st[0] *= 0.42; st[1] *= 0.42; st[2] *= 0.44;
        return st;
    }
    if edge <= 14.0 {
        // Flat sunlit apex capstone
        st[0] *= 1.16; st[1] *= 1.16; st[2] *= 1.16;
        return st;
    }
    // 4 crisp diagonal bevel facets (N bright, W mid-bright, E shaded, S dark)
    let k = if dy.abs() > dx.abs() {
        if dy < 0.0 { 1.22 } else { 0.56 }
    } else if dx < 0.0 {
        1.06
    } else {
        0.68
    };
    st[0] *= k; st[1] *= k; st[2] *= k;
    st
}

/// Crisp, bright top-down dressed limestone staircase matching `orig_castle_2..4.png`.
fn sample_stone_stairs(tx: i32, ty: i32, lx: usize, ly: usize, vertical_steps: bool) -> [f32; 3] {
    let (along, across) = if vertical_steps { (lx, ly) } else { (ly, lx) };
    // Raised beveled stone side stringers
    if across < 10 || across >= CELL_PX - 10 {
        let st = sample_dressed_parapet_stone(tx, ty);
        let k = if across < 10 { 1.10 } else { 0.64 };
        return [st[0] * k, st[1] * k, st[2] * k];
    }
    // 6 clean pale-grey dressed limestone steps per 96px cell (16px each)
    let step_pos = along % 16;
    let st = sample_dressed_parapet_stone(tx, ty);
    let k = if step_pos < 3 {
        0.58 // crisp step riser shadow
    } else if step_pos < 8 {
        1.14 // bright sunlit stone tread nosing
    } else {
        0.92 // smooth light stone tread
    };
    [st[0] * k, st[1] * k, st[2] * k]
}

/// Axe-hewn 6-facet sharpened upright wooden palisade log tips seen straight from above!
#[allow(clippy::too_many_arguments)]
fn sample_palisade_logs<F: Fn(i32, i32) -> u8>(
    cx: usize,
    cy: usize,
    tx: i32,
    ty: i32,
    lx: usize,
    ly: usize,
    wx: f32,
    wy: f32,
    nh: F,
) -> [f32; 3] {
    let grass_bg = sample_field_grass_f32(wx, wy, tx, ty, false);
    let wall_e = nh(1, 0) >= 2;
    let wall_w = nh(-1, 0) >= 2;
    let wall_n = nh(0, -1) >= 2;
    let wall_s = nh(0, 1) >= 2;

    // 2 interlocking sturdy log stakes per straight tile, or 3 around curved corners
    let posts: &[(f32, f32, i32)] = if (wall_e || wall_w) && !(wall_n && wall_s) {
        &[(24.0, 48.0, 0), (72.0, 48.0, 1)]
    } else if (wall_n || wall_s) && !(wall_e && wall_w) {
        &[(48.0, 24.0, 0), (48.0, 72.0, 1)]
    } else {
        &[(28.0, 28.0, 0), (68.0, 68.0, 1), (28.0, 68.0, 2)]
    };

    let fx = lx as f32;
    let fy = ly as f32;
    let mut best_d = 999.0f32;
    let mut best_dx = 0.0f32;
    let mut best_dy = 0.0f32;
    let mut best_r = 25.0f32;
    let mut best_id = 0i32;

    for &(px, py, pid) in posts {
        let jx = (hash_f32(cx as i32 * 3 + pid, cy as i32, 211) - 0.5) * 4.5;
        let jy = (hash_f32(cx as i32, cy as i32 * 3 + pid, 223) - 0.5) * 4.5;
        let r_post = 24.5 + (hash_f32(cx as i32 + pid * 7, cy as i32, 229) - 0.5) * 3.0;
        let dx = fx - (px + jx);
        let dy = fy - (py + jy);
        let d = (dx * dx + dy * dy).sqrt();
        if d < best_d {
            best_d = d;
            best_dx = dx;
            best_dy = dy;
            best_r = r_post;
            best_id = pid;
        }
    }

    if best_d <= best_r {
        // Slightly irregular bark circumference (hand-felled log, not a machined cylinder!)
        let theta = best_dy.atan2(best_dx);
        let rot = hash_f32(cx as i32 * 5 + best_id, cy as i32 * 7, 251) * std::f32::consts::TAU;
        let wobble = 1.0 + 0.06 * ((theta * 5.0 + rot).sin());
        let nr = best_d / (best_r * wobble);

        if nr <= 1.0 {
            let oak = art_pack::ui_oak().sample_u8(tx + best_id * 17, ty);
            let oak_var = (f32::from(oak[0]) * 0.5 + f32::from(oak[1]) * 0.35 + f32::from(oak[2]) * 0.15) / 110.0;
            let tone = 0.90 + 0.20 * hash_f32(cx as i32 + best_id, cy as i32, 271);

            if nr > 0.78 {
                // Thick rough dark-brown bark collar with vertical bark ridges
                let bark_dir = (-best_dx - best_dy) / (best_d.max(1.0) * 1.414);
                let ridge = 0.80 + 0.28 * ((theta * 14.0 + rot).sin());
                let k = (0.76 + 0.34 * bark_dir) * ridge * (0.80 + 0.22 * oak_var);
                return [62.0 * k, 38.0 * k, 22.0 * k];
            }

            // 6 FLAT AXE-HEWN CHISEL FACETS meeting at the sharpened wooden tip!
            let wedge_angle = std::f32::consts::PI / 3.0; // 60 deg per axe cut
            let shifted = (theta + rot).rem_euclid(std::f32::consts::TAU);
            let facet_f = shifted / wedge_angle;
            let facet_idx = facet_f.floor();
            let facet_edge = (facet_f.fract() - 0.5).abs();
            // Flat facet surface normal direction dotted with NW sunlight (-0.707, -0.707)
            let mid_ang = (facet_idx + 0.5) * wedge_angle - rot;
            let ndotl = (-mid_ang.cos() - mid_ang.sin()) * 0.7071;
            // Hard crisp plane contrast between sunlit NW cuts and shaded SE cuts!
            let facet_light = 0.80 + 0.46 * ndotl;
            // Subtle radial wood-grain fibers & faint dark axe-ridge seam between adjacent planes
            let fiber = 0.94 + 0.12 * ((nr * 14.0).sin());
            let crease = if facet_edge > 0.44 { 0.80 } else { 1.0 };
            let tip_peak = if nr < 0.14 { 1.14 } else { 1.0 };
            let k = facet_light * fiber * crease * tip_peak * tone * (0.82 + 0.22 * oak_var);
            return [
                (176.0 * k).min(236.0),
                (144.0 * k).min(204.0),
                (96.0 * k).min(152.0),
            ];
        }
    }

    // Dark timber tie-beam & crisp SE drop shadow tucked behind the sharpened logs
    if best_d <= best_r + 12.0 {
        return [54.0, 32.0, 18.0];
    }
    [grass_bg[0] * 0.58, grass_bg[1] * 0.58, grass_bg[2] * 0.58]
}

/// Top-down wooden watchtower / keep perimeter log rail & corner posts (`R` on wooden castles).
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

    // Prominent axe-hewn 6-facet corner log post where two outer faces meet
    if (drop_n || drop_s) && (drop_w || drop_e) {
        let px = if drop_w { 18.0 } else { (CELL_PX - 18) as f32 };
        let py = if drop_n { 18.0 } else { (CELL_PX - 18) as f32 };
        let dx = lx as f32 - px;
        let dy = ly as f32 - py;
        let d = (dx * dx + dy * dy).sqrt();
        if d <= 16.5 {
            let nr = d / 16.5;
            let theta = dy.atan2(dx).rem_euclid(std::f32::consts::TAU);
            if nr > 0.78 {
                let dir = (-dx - dy) / (d.max(1.0) * 1.414);
                let k = 0.78 + 0.32 * dir;
                return [58.0 * k, 36.0 * k, 20.0 * k];
            }
            let wedge = std::f32::consts::PI / 3.0;
            let f_idx = (theta / wedge).floor();
            let mid = (f_idx + 0.5) * wedge;
            let ndotl = (-mid.cos() - mid.sin()) * 0.7071;
            let k = (0.80 + 0.44 * ndotl) * if nr < 0.16 { 1.14 } else { 1.0 };
            return [(178.0 * k).min(234.0), (146.0 * k).min(202.0), (96.0 * k).min(150.0)];
        }
    }

    let rail = (drop_n && ly < 22)
        || (drop_s && ly >= CELL_PX - 22)
        || (drop_w && lx < 22)
        || (drop_e && lx >= CELL_PX - 22);
    if rail {
        let mut beam = sample_wood_planks(tx, ty, drop_n || drop_s, false);
        let hi = (drop_n && ly < 6) || (drop_w && lx < 6);
        let lo = (drop_s && ly >= CELL_PX - 6) || (drop_e && lx >= CELL_PX - 6);
        let k = if hi { 1.35 } else if lo { 0.60 } else { 1.05 };
        beam[0] *= k; beam[1] *= k; beam[2] *= k;
        return beam;
    }
    deck[0] *= 0.92; deck[1] *= 0.92; deck[2] *= 0.92;
    deck
}

/// Top-down wooden step-ladder ascending into a wooden gate tower or Keep.
fn sample_wood_stairs(tx: i32, ty: i32, lx: usize, ly: usize, vertical_steps: bool) -> [f32; 3] {
    let (along, across) = if vertical_steps { (lx, ly) } else { (ly, lx) };
    if across < 14 || across >= CELL_PX - 14 {
        let mut rail = sample_wood_planks(tx, ty, !vertical_steps, false);
        let k = if across < 14 { 1.18 } else { 0.70 };
        rail[0] *= k; rail[1] *= k; rail[2] *= k;
        return rail;
    }
    let step = along % 16;
    let mut w = sample_wood_planks(tx, ty, !vertical_steps, true);
    let k = if step < 3 { 0.50 } else if step < 7 { 1.16 } else { 0.94 };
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

    // --- PASS 1: Continuous Top-Down Terrain, Organic Moats, Masonry, Palisades, Stairs & Cast Shadows ---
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
    let clip_rect = (x0 as f32, y0 as f32, x1 as f32, y1 as f32);
    for cot in &a.cottages {
        draw_cottage_overlay(pix, cot, a.stone, cam, clip_rect);
    }
    for dome in &a.tower_domes {
        draw_tower_dome_overlay(pix, dome, cam, clip_rect);
    }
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
                    let ang = dy.atan2(dx).rem_euclid(std::f32::consts::TAU);
                    let straw = ((ang * 26.0).sin() * 0.5 + 0.5) * 0.16;
                    let light = 0.84 + 0.34 * ((-dx - dy) / (d.max(1.0) * 1.414));
                    let wh = wheat.sample_u8(px as i32 + (cam.x * CELL_PX) as i32, py as i32 + (cam.y * CELL_PX) as i32);
                    let mut r = (f32::from(wh[0]) * 0.60 + 132.0) * (light + straw);
                    let mut g = (f32::from(wh[1]) * 0.55 + 94.0) * (light + straw);
                    let mut b = (f32::from(wh[2]) * 0.45 + 32.0) * (light + straw);
                    if nr < 0.08 {
                        r = 128.0; g = 86.0; b = 42.0;
                    } else if nr > 0.92 {
                        r *= 0.62; g *= 0.62; b *= 0.62;
                    }
                    data[idx] = r.clamp(0.0, 255.0) as u8;
                    data[idx + 1] = g.clamp(0.0, 255.0) as u8;
                    data[idx + 2] = b.clamp(0.0, 255.0) as u8;
                } else {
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
                    let min_x = dl.min(dr);
                    let min_y = dt.min(db);
                    let (slope_light, rib) = if min_y < min_x {
                        let r = (((fx as i32) % 9) == 0) as u8 as f32 * -0.10;
                        if dt < db { (1.20, r) } else { (0.68, r) }
                    } else {
                        let r = (((fy as i32) % 9) == 0) as u8 as f32 * -0.10;
                        if dl < dr { (1.06, r) } else { (0.76, r) }
                    };
                    let ridge = (min_x - min_y).abs() < 4.0
                        || (w > h && (dt - db).abs() < 4.0 && min_x >= min_y)
                        || (h >= w && (dl - dr).abs() < 4.0 && min_y >= min_x);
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
                    data[idx] = (data[idx] as u16 * 54 / 100) as u8;
                    data[idx + 1] = (data[idx + 1] as u16 * 54 / 100) as u8;
                    data[idx + 2] = (data[idx + 2] as u16 * 54 / 100) as u8;
                }
            }
        }
    }
}

/// Uniform 360-degree 12-rafter conical tower roof centered inside round corner & barbican bastions!
fn draw_tower_dome_overlay(
    pix: &mut Pixmap,
    dome: &TowerDome,
    cam: Camera,
    clip: (f32, f32, f32, f32),
) {
    let cx = (dome.cx - cam.x as f32) * CELL_PX as f32;
    let cy = (dome.cy - cam.y as f32) * CELL_PX as f32;
    let rad = dome.radius_cells * CELL_PX as f32;
    if cx + rad + 28.0 < clip.0 || cx - rad > clip.2 || cy + rad + 28.0 < clip.1 || cy - rad > clip.3 {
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
                // Strictly positive [0, TAU) angle so ALL 12 radial rafters wrap uniformly 360 degrees!
                let ang = dy.atan2(dx).rem_euclid(std::f32::consts::TAU);
                let wedge = (ang * (12.0 / std::f32::consts::TAU)).rem_euclid(1.0);
                // Uniform dark timber rafters at every 30 degrees + concentric shingle courses
                let spoke = wedge < 0.075 || wedge > 0.925;
                let ring = (nr * 7.0).rem_euclid(1.0) < 0.14;
                let dir = (-dx - dy) / (d.max(1.0) * 1.414);
                let light = 0.82 + 0.40 * dir;
                let tex = oak.sample_u8(px as i32 + (cam.x * CELL_PX) as i32, py as i32 + (cam.y * CELL_PX) as i32);
                let mut r = (f32::from(tex[0]) * 0.50 + 94.0) * light;
                let mut g = (f32::from(tex[1]) * 0.48 + 60.0) * light;
                let mut b = (f32::from(tex[2]) * 0.44 + 40.0) * light;
                if spoke {
                    r *= 0.58; g *= 0.56; b *= 0.54;
                } else if ring {
                    r *= 0.78; g *= 0.76; b *= 0.74;
                }
                if nr > 0.90 {
                    r *= 0.46; g *= 0.46; b *= 0.48;
                } else if nr < 0.11 {
                    r = 204.0 * light; g = 182.0 * light; b = 138.0 * light;
                }
                data[idx] = r.clamp(0.0, 255.0) as u8;
                data[idx + 1] = g.clamp(0.0, 255.0) as u8;
                data[idx + 2] = b.clamp(0.0, 255.0) as u8;
            } else {
                let sdx = px as f32 - (cx + 16.0);
                let sdy = py as f32 - (cy + 16.0);
                if sdx * sdx + sdy * sdy <= rad * rad {
                    data[idx] = (data[idx] as u16 * 60 / 100) as u8;
                    data[idx + 1] = (data[idx + 1] as u16 * 60 / 100) as u8;
                    data[idx + 2] = (data[idx + 2] as u16 * 60 / 100) as u8;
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

    if let Some(p) = PathBuilder::from_circle(cx + 8.0, cy + 8.0, 18.0) {
        paint.set_color(Color::from_rgba8(16, 16, 18, 105));
        pix.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }

    if let Some(p) = PathBuilder::from_circle(cx, cy, 17.0) {
        paint.set_color(Color::from_rgba8(182, 178, 170, 255));
        pix.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        let st = Stroke { width: 3.0, ..Default::default() };
        paint.set_color(Color::from_rgba8(216, 174, 62, 255));
        pix.stroke_path(&p, &paint, &st, Transform::identity(), None);
    }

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

        // Optional closeup verification dumper for visual inspection of round corner domes, moats, stairs & palisades
        if let Ok(dir) = std::env::var("L2_DUMP_SIEGE_CLOSEUPS") {
            let bytes = crate::original::data_sheets::asset("stnfield.pl8").unwrap();
            let sheets = l2_sim::CastleSheets::parse(&bytes).unwrap();
            let cases: &[(u8, usize, usize, &str)] = &[
                (0, 30, 38, "closeup_0_palisade_gate_and_hut"),
                (1, 31, 18, "closeup_1_motte_keep_and_inner_gate"),
                (2, 31, 38, "closeup_2_keep_stairs_and_barbican"),
                (3, 19, 17, "closeup_3_stone_nw_dome_moat_stairs"),
                (4, 11, 12, "closeup_4_royal_nw_dome_moat_rampart"),
                (4, 30, 44, "closeup_4_royal_barbican_domes_drawbridge"),
            ];
            std::fs::create_dir_all(&dir).unwrap();
            for &(lvl, cam_x, cam_y, name) in cases {
                let sheet = sheets.get(lvl).unwrap();
                let fld = l2_sim::castle::build(lvl, sheet);
                let mut st = SiegeState::default();
                st.is_siege = true;
                st.castle_level = lvl;
                let gnd = if lvl >= 2 { Ground::Stone } else { Ground::Wood };
                CACHE.with(|slot| *slot.borrow_mut() = None);
                let rgb = render_to_buf(&fld, &st, Camera::clamped(cam_x as i32, cam_y as i32), gnd, Colour::Red, 10);
                let mut out = format!("P6\n{VIEW_PW} {VIEW_PH}\n255\n").into_bytes();
                out.extend_from_slice(&rgb);
                std::fs::write(std::path::PathBuf::from(&dir).join(format!("{name}.ppm")), out).unwrap();
            }
        }
    }
}
