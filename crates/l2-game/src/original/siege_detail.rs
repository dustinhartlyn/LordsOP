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
    /// Smoothed filled-moat dirt mask so shoveled causeways feather organically into banks & water.
    filled_smooth: Vec<f32>,
    /// Smoothed earthen embankment field on wooden castles so dirt slopes feather into bailey grass.
    earth_slope_smooth: Vec<f32>,
    moat_fill_frac: Vec<f32>,
    /// Direction dirt grows across a partially filled water cell (away from nearest dry bank):
    /// `0` = from South toward North, `1` = from North toward South,
    /// `2` = from East toward West, `3` = from West toward East.
    moat_fill_dir: Vec<u8>,
    is_filled_moat: Vec<bool>,
    burning: Vec<bool>,
    dock_ramp: Vec<bool>,
    /// Visual structural height (0..=5) for wall adjacency & bevels.
    height: Vec<u8>,
    /// Smooth continuous wall/tower height field (excluding cottages & gentle earthen berms)
    /// used for soft, grounded NW->SE cast shadows with zero detached artifacts.
    shadow_h: Vec<f32>,
    /// True for `e=4, impassable` tiles belonging to a 2x2 conical tower dome center.
    dome_mask: Vec<bool>,
    tower_domes: Vec<TowerDome>,
    cottages: Vec<CottageBlob>,
    gate_rect: Option<(usize, usize, usize)>,
    gate_state: GateState,
}

struct SiegeCache {
    fingerprint: u64,
    /// Immutable castle layout signature (ignores moat fill / fire / damage) so we remember every
    /// cell that began the battle as moat water and keep filled moat cells permanently dirt!
    castle_sig: u64,
    initial_water: Vec<bool>,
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
    let sig = castle_layout_sig(field, siege, stone);

    CACHE.with(|slot| {
        let mut guard = slot.borrow_mut();
        let needs_rebuild = match guard.as_ref() {
            Some(c) => c.fingerprint != fp,
            None => true,
        };

        if needs_rebuild {
            let mut initial_water = match guard.as_ref() {
                Some(prev) if prev.castle_sig == sig => prev.initial_water.clone(),
                _ => vec![false; CELLS],
            };
            for (i, c) in field.cells.iter().enumerate() {
                if c.surface == siege::SURFACE_WATER || c.terrain == id::WATER {
                    initial_water[i] = true;
                }
            }
            let analysis = analyze_siege(field, siege, stone, &initial_water);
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
                castle_sig: sig,
                initial_water,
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

fn castle_layout_sig(field: &Battlefield, siege: &SiegeState, stone: bool) -> u64 {
    let mut h: u64 = 0x517c_c1b7_2722_0a95;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x0100_0000_01b3);
    };
    mix(&mut h, siege.castle_level as u64);
    mix(&mut h, stone as u64);
    for (i, c) in field.cells.iter().enumerate() {
        if c.flags & siege::FLAG_KEEP != 0 {
            mix(&mut h, (i as u64) | 0x1_0000);
        }
    }
    h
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

fn analyze_siege(
    field: &Battlefield,
    siege: &SiegeState,
    stone: bool,
    initial_water: &[bool],
) -> SiegeAnalysis {
    let level = siege.castle_level.min(4);
    let mut burning = vec![false; CELLS];
    let mut dock_ramp = vec![false; CELLS];
    let mut water_raw = vec![false; CELLS];
    let mut moat_fill_frac = vec![0.0f32; CELLS];
    let mut moat_fill_dir = vec![0u8; CELLS];
    let mut is_filled_moat = vec![false; CELLS];
    let mut structure_cell = vec![false; CELLS];
    let mut height = vec![0u8; CELLS];
    let mut shadow_raw = vec![0.0f32; CELLS];
    let max_loads = siege::MOAT_FILL_STEPS.saturating_sub(id::WATER).max(1) as f32;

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
                    let loads = (c.terrain - id::WATER) as f32;
                    moat_fill_frac[i] = (loads / max_loads).clamp(0.0, 0.94);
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

            // Shadow-casting elevation excludes cottages (`surface == 7`, which cast their own
            // exact roof shadows in pass 2) and gentle wooden earthen embankments (`e == 1`),
            // preventing detached rectangular shadow chunks floating inside wooden baileys!
            let is_earthen_berm = !stone && c.elevation == 1 && !is_wood_tower_stair(field, x, y);
            shadow_raw[i] = if c.surface == 7 || is_earthen_berm {
                0.0
            } else {
                height[i] as f32
            };
        }
    }
    let shadow_blur = blur_scalar_field(&shadow_raw);
    let mut shadow_h = vec![0.0f32; CELLS];
    for i in 0..CELLS {
        shadow_h[i] = shadow_raw[i] * 0.78 + shadow_blur[i] * 0.22;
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

    // Permanently preserve packed-dirt texture on every cell that started as moat water and has
    // been filled in (`initial_water[i]`), plus handle mid-battle loads/tests when `moat_filled > 0`.
    for i in 0..CELLS {
        let c = field.cells[i];
        if initial_water[i] && !water_raw[i] && !structure_cell[i] && c.surface == siege::SURFACE_FILLED {
            is_filled_moat[i] = true;
            moat_fill_frac[i] = 1.0;
        }
    }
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
                    if !is_filled_moat[i]
                        && c.surface == siege::SURFACE_FILLED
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

    // Smoothed filled-moat dirt mask: strong solid core (0.72) + soft organic halo (0.28)
    // so every filled moat cell stays 100% solid dirt while feathering organically into water & banks!
    let mut filled_raw = vec![0.0f32; CELLS];
    for i in 0..CELLS {
        if is_filled_moat[i] {
            filled_raw[i] = 1.0;
        }
    }
    let filled_blur = blur_scalar_field(&filled_raw);
    let mut filled_smooth = vec![0.0f32; CELLS];
    for i in 0..CELLS {
        filled_smooth[i] = (filled_raw[i] * 0.72 + filled_blur[i] * 0.28).clamp(0.0, 1.0);
    }

    // Orient in-progress moat digging mounds AWAY from the adjacent dry bank / digging troop:
    // check which cardinal neighbor is dry passable ground (preferring filled causeway / open field
    // over castle walls so dirt pushes outward from the diggers across the water!).
    let castle_cx = wall_bbox.map_or(DIM as i32 / 2, |(x0, _, x1, _)| (x0 + x1) as i32 / 2);
    let castle_cy = wall_bbox.map_or(DIM as i32 / 2, |(_, y0, _, y1)| (y0 + y1) as i32 / 2);
    for y in 0..DIM {
        for x in 0..DIM {
            let i = y * DIM + x;
            if !water_raw[i] || moat_fill_frac[i] <= 0.0 {
                continue;
            }
            // Score each cardinal side (0=S, 1=N, 2=E, 3=W) as the digger's standing bank
            let dirs: [(i32, i32, u8); 4] = [(0, 1, 0), (0, -1, 1), (1, 0, 2), (-1, 0, 3)];
            let mut best = (0i32, 0u8);
            for (dx, dy, code) in dirs {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if !(0..DIM as i32).contains(&nx) || !(0..DIM as i32).contains(&ny) {
                    continue;
                }
                let ni = ny as usize * DIM + nx as usize;
                if water_raw[ni] || structure_cell[ni] {
                    continue;
                }
                let nc = field.cells[ni];
                if nc.flags & flag::IMPASSABLE != 0 {
                    continue;
                }
                let mut score = if is_filled_moat[ni] {
                    30
                } else if nc.surface == siege::SURFACE_FIELD {
                    24
                } else {
                    12
                };
                // Prefer the outer (away-from-castle-center) bank when multiple dry sides touch
                let outer_dot = dx * (x as i32 - castle_cx) + dy * (y as i32 - castle_cy);
                if outer_dot > 0 {
                    score += 6;
                }
                if score > best.0 {
                    best = (score, code);
                }
            }
            if best.0 > 0 {
                moat_fill_dir[i] = best.1;
            } else {
                // Fallback: grow toward the castle center from the outer edge
                let ox = x as i32 - castle_cx;
                let oy = y as i32 - castle_cy;
                moat_fill_dir[i] = if oy.abs() >= ox.abs() {
                    if oy >= 0 { 0 } else { 1 }
                } else if ox >= 0 {
                    2
                } else {
                    3
                };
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
        filled_smooth,
        earth_slope_smooth,
        moat_fill_frac,
        moat_fill_dir,
        is_filled_moat,
        burning,
        dock_ramp,
        height,
        shadow_h,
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

/// Realistic weathered top-down ashlar granite & limestone flagstones (`tx, ty` in world physical px).
/// Uses full RGB painterly stone textures (`rock` + `ui_stone` + `cobble`) with soft hand-dressed
/// joints and macro geological weathering so ramparts and keeps look like authentic medieval stonework.
#[inline]
fn sample_ashlar_stone(tx: i32, ty: i32, bright_keep: bool) -> [f32; 3] {
    let rock = art_pack::rock();
    let ust = art_pack::ui_stone();
    let cob = art_pack::cobble();

    let rk = rock.sample_u8(tx, ty);
    let rk_m = rock.sample_u8((tx >> 1) + 41, (ty >> 1) + 89);
    let st = ust.sample_u8(tx + 17, ty + 31);
    let cb = cob.sample_u8((tx * 3) >> 2, (ty * 3) >> 2);

    // Subtle multi-scale geological mineral variation & lichen weathering
    let wx = tx as f32 * (1.0 / CELL_PX as f32);
    let wy = ty as f32 * (1.0 / CELL_PX as f32);
    let macro_n = fbm2(wx * 0.85, wy * 0.85, 419);
    let fine_n = value_noise(wx * 5.4 + 3.1, wy * 5.4 - 1.7, 431);

    // Staggered medieval ashlar courses with subtly varied stone block lengths
    let course_h = 18i32;
    let row = ty.div_euclid(course_h);
    let ly = ty.rem_euclid(course_h);
    let block_w = 28 + ((hash_u32(row, 13, 401) & 3) as i32) * 4; // 28..40px varied course width
    let shift = (row * 17) & 31;
    let bx = (tx + shift).div_euclid(block_w);
    let lx = (tx + shift).rem_euclid(block_w);

    // Softly chipped organic mortar groove (not a harsh black cartoon outline!)
    let wobble = ((fine_n - 0.5) * 1.4).round() as i32;
    let jx = (lx + wobble).clamp(0, block_w - 1);
    let jy = (ly + wobble).clamp(0, course_h - 1);
    let mortar_h = jy == 0;
    let mortar_v = jx == 0;
    let near_mortar = jy == 1 || jx == 1;
    let bevel_hi = !mortar_h && !mortar_v && (jy == 2 || jx == 2);
    let bevel_lo = !mortar_h && !mortar_v && (jy == course_h - 1 || jx == block_w - 1);

    // Per-block subtle warm/cool mineral tint
    let h1 = hash_f32(bx, row, 409);
    let h2 = hash_f32(bx + 31, row + 17, 421);
    let block_var = 0.90 + 0.18 * h1;
    let warm_shift = (h2 - 0.5) * 12.0;

    // Combine full RGB painterly textures
    let mut r = f32::from(rk[0]) * 0.40 + f32::from(rk_m[0]) * 0.22 + f32::from(st[0]) * 0.26 + f32::from(cb[0]) * 0.12;
    let mut g = f32::from(rk[1]) * 0.40 + f32::from(rk_m[1]) * 0.22 + f32::from(st[1]) * 0.26 + f32::from(cb[1]) * 0.12;
    let mut b = f32::from(rk[2]) * 0.40 + f32::from(rk_m[2]) * 0.22 + f32::from(st[2]) * 0.26 + f32::from(cb[2]) * 0.12;

    // Normalize into realistic weathered medieval limestone/granite tonal range
    let lum = (r * 0.30 + g * 0.59 + b * 0.11).max(1.0);
    let target_l = (if bright_keep { 140.0 } else { 118.0 }) * block_var * (0.88 + 0.22 * macro_n);
    let scale = target_l / lum;
    r = r * scale + warm_shift;
    g = g * scale + warm_shift * 0.65;
    b = b * scale - warm_shift * 0.45;

    // Subtle olive-grey weathered moss/damp staining in rare patches
    if macro_n < 0.30 {
        let moss = smoothstep(0.30, 0.10, macro_n) * 0.16;
        r = r * (1.0 - moss) + 74.0 * moss;
        g = g * (1.0 - moss) + 84.0 * moss;
        b = b * (1.0 - moss) + 64.0 * moss;
    }

    let shade = if mortar_h || mortar_v {
        0.64
    } else if near_mortar {
        0.84
    } else if bevel_hi {
        1.07
    } else if bevel_lo {
        0.91
    } else {
        0.96 + 0.08 * fine_n
    };
    r *= shade;
    g *= shade;
    b *= shade;

    if bright_keep {
        [r * 0.99, g * 1.00, b * 1.02]
    } else {
        [r * 1.01, g * 1.00, b * 0.97]
    }
}

/// Weathered dressed granite coping slab for raised battlement parapets, merlons & corner capstones.
#[inline]
fn sample_dressed_parapet_stone(tx: i32, ty: i32) -> [f32; 3] {
    let rock = art_pack::rock();
    let ust = art_pack::ui_stone();
    let rk = rock.sample_u8(tx, ty);
    let rk2 = rock.sample_u8((tx >> 1) + 71, (ty >> 1) + 29);
    let st = ust.sample_u8(tx + 53, ty + 19);

    let wx = tx as f32 * (1.0 / CELL_PX as f32);
    let wy = ty as f32 * (1.0 / CELL_PX as f32);
    let m = fbm2(wx * 1.15, wy * 1.15, 463);
    let pit = value_noise(wx * 7.5, wy * 7.5, 479);

    let r = f32::from(rk[0]) * 0.42 + f32::from(rk2[0]) * 0.24 + f32::from(st[0]) * 0.34;
    let g = f32::from(rk[1]) * 0.42 + f32::from(rk2[1]) * 0.24 + f32::from(st[1]) * 0.34;
    let b = f32::from(rk[2]) * 0.42 + f32::from(rk2[2]) * 0.24 + f32::from(st[2]) * 0.34;
    let lum = (r * 0.30 + g * 0.59 + b * 0.11).max(1.0);
    let target = 158.0 * (0.86 + 0.22 * m) * (0.94 + 0.12 * pit);
    let s = target / lum;
    [r * s * 1.00, g * s * 1.00, b * s * 0.99]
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

/// Smooth continuous NW->SE directional cast shadow factor (`0.0` = full sun, up to `0.46` = soft shadow).
/// Marches finely over the bilinearly interpolated `shadow_h` field so shadows smoothly hug wall
/// contours with zero detached rectangular blocks inside wooden baileys!
#[inline]
fn cast_shadow_at(a: &SiegeAnalysis, wx: f32, wy: f32, self_h: u8) -> f32 {
    let sh_self = self_h as f32 + 0.35;
    let mut best = 0.0f32;
    for step in 1..=9 {
        let d = step as f32 * 0.11;
        let sx = wx - d * 0.88;
        let sy = wy - d * 0.88;
        if sx < 0.0 || sy < 0.0 || sx >= DIM as f32 || sy >= DIM as f32 {
            break;
        }
        let sh = sample_grid_f32(&a.shadow_h, sx, sy);
        if sh > sh_self {
            let dh = sh - sh_self;
            let reach = (0.28 + dh * 0.20).min(0.96);
            if d < reach {
                let penumbra = smoothstep(reach, reach * 0.35, d);
                let occ = smoothstep(0.0, 0.75, dh);
                let s = (0.30 + dh.min(3.5) * 0.045).min(0.45) * penumbra * occ;
                if s > best {
                    best = s;
                }
            }
        }
    }
    best
}

/// Rich, bumpy, organic packed muddy soil & gravel for shoveled moat dirt causeways (NEVER planks!).
#[inline]
fn sample_muddy_fill_dirt(wx: f32, wy: f32, tx: i32, ty: i32, damp: f32) -> [f32; 3] {
    let ea = art_pack::earth().sample_u8(tx, ty);
    let ea2 = art_pack::earth().sample_u8((tx >> 1) + 59, (ty >> 1) + 103);
    let rk = art_pack::rock().sample_u8(tx * 2, ty * 2);
    let clump = fbm2(wx * 4.4, wy * 4.4, 673);
    let grit = value_noise(wx * 11.0 + 5.3, wy * 11.0 - 2.9, 683);

    // Subtle NW->SE mound shading across shoveled earth clods
    let mound_dx = value_noise(wx * 4.4 + 0.08, wy * 4.4, 673) - clump;
    let mound_dy = value_noise(wx * 4.4, wy * 4.4 + 0.08, 673) - clump;
    let bump = (1.0 - (mound_dx + mound_dy) * 1.4).clamp(0.76, 1.24);

    let mut r = f32::from(ea[0]) * 0.62 + f32::from(ea2[0]) * 0.26 + f32::from(rk[0]) * 0.12;
    let mut g = f32::from(ea[1]) * 0.62 + f32::from(ea2[1]) * 0.26 + f32::from(rk[1]) * 0.12;
    let mut b = f32::from(ea[2]) * 0.62 + f32::from(ea2[2]) * 0.26 + f32::from(rk[2]) * 0.12;

    // Warm packed soil tone darkened & slightly cooler where wet along the water edge
    let wet_k = 1.0 - damp.clamp(0.0, 1.0) * 0.34;
    let k = bump * (0.86 + 0.24 * clump) * (0.93 + 0.14 * grit) * wet_k;
    r = r * 1.08 * k;
    g = g * 0.94 * k;
    b = b * 0.74 * k;
    [r, g, b]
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
                return apply_damage(sample_palisade_logs(field, cx, cy, tx, ty, lx, ly, wx, wy), c.terrain, tx, ty);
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

    // 13. Permanently Filled Moat Dirt Causeway (packed muddy soil & gravel — NEVER wooden planks!)
    // Solid dirt inside every filled moat cell, feathering organically along its edges!
    let warp_x = (fbm2(wx * 0.95 + 13.7, wy * 0.95 - 9.2, 541) - 0.5) * 0.36;
    let warp_y = (fbm2(wx * 0.95 - 5.4, wy * 0.95 + 11.3, 577) - 0.5) * 0.36;
    let filled_f = sample_grid_f32(&a.filled_smooth, wx + warp_x * 0.45, wy + warp_y * 0.45);
    let filled_n = (fbm2(wx * 4.2 + 3.1, wy * 4.2 - 2.3, 661) - 0.5) * 0.18;
    let dirt_cov = if a.is_filled_moat[i] {
        smoothstep(0.24, 0.54, filled_f + filled_n).max(0.88)
    } else {
        smoothstep(0.32, 0.62, filled_f + filled_n)
    };
    if dirt_cov > 0.02 && !a.water_raw[i] {
        let wf_edge = sample_grid_f32(&a.water_smooth, wx, wy);
        let damp = smoothstep(0.08, 0.55, wf_edge) * 0.85 + (1.0 - dirt_cov) * 0.35;
        let mut rgb = sample_muddy_fill_dirt(wx, wy, tx, ty, damp);
        if dirt_cov < 0.99 {
            let bg = sample_field_grass_f32(wx, wy, tx, ty, c.surface == siege::SURFACE_BAILEY);
            rgb = lerp_rgb(bg, rgb, dirt_cov);
        }
        let sh = cast_shadow_at(a, wx, wy, 0);
        if sh > 0.01 {
            let k = 1.0 - sh;
            rgb[0] *= k; rgb[1] *= k; rgb[2] *= k;
        }
        return rgb;
    }

    // 14. Directional In-Progress Moat Digging Mound (pushes organic packed dirt AWAY from diggers!)
    if a.water_raw[i] && a.moat_fill_frac[i] > 0.01 {
        let frac = a.moat_fill_frac[i];
        // Coordinate `u` in [0, 1] measuring distance AWAY from the digger's standing bank:
        // 0.0 = edge right in front of the digger, 1.0 = far water edge.
        let fx = (lx as f32 + 0.5) / CELL_PX as f32;
        let fy = (ly as f32 + 0.5) / CELL_PX as f32;
        let (along, across) = match a.moat_fill_dir[i] {
            0 => (1.0 - fy, fx), // digger on South -> dirt grows Northward (away from S)
            1 => (fy, fx),       // digger on North -> dirt grows Southward (away from N)
            2 => (1.0 - fx, fy), // digger on East  -> dirt grows Westward (away from E)
            _ => (fx, fy),       // digger on West  -> dirt grows Eastward (away from W)
        };
        // Organic heaped dirt lobe (slightly fuller in center + irregular clod shoreline)
        let crown = (1.0 - ((across - 0.5) * 2.0).powi(2)) * 0.14;
        let edge_n = (fbm2(wx * 4.8 + 2.7, wy * 4.8 - 1.9, 691) - 0.5) * 0.18;
        let reach = (frac * 0.96 + 0.08 + crown + edge_n).clamp(0.0, 1.05);
        if along < reach {
            let dist_to_front = (reach - along).clamp(0.0, 0.24) / 0.24;
            let damp = 1.0 - smoothstep(0.0, 1.0, dist_to_front);
            let mut dirt = sample_muddy_fill_dirt(wx, wy, tx, ty, damp * 0.95);
            let sh = cast_shadow_at(a, wx, wy, 0);
            if sh > 0.01 {
                let k = 1.0 - sh;
                dirt[0] *= k; dirt[1] *= k; dirt[2] *= k;
            }
            return dirt;
        }
    }

    // 15. Continuous Domain-Warped Organic Water Moat (ZERO cell-boundary square glitches!)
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

/// Realistic 3D chamfered stone outer crenellated parapet wall & pyramidal stair piers.
/// The inner portion behind the battlement blends seamlessly into the adjacent rampart/keep
/// ashlar floor with only a soft contact ambient-occlusion shadow — zero fake inner ledge lines!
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
    //    render as a realistic weathered pyramidal chamfered stone turret cap.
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

    // Raised stone battlement band (`50px` deep along outer face)
    let band = 50usize;
    let in_n = drop_n && ly < band;
    let in_s = drop_s && ly >= CELL_PX - band;
    let in_w = drop_w && lx < band;
    let in_e = drop_e && lx >= CELL_PX - band;

    let merlon_x = (lx % 48) < 34;
    let merlon_y = (ly % 48) < 34;
    let corner_cap = (in_n || in_s) && (in_w || in_e);
    let in_merlon = corner_cap
        || (in_n && (merlon_x || ly >= 24))
        || (in_s && (merlon_x || ly < CELL_PX - 24))
        || (in_w && (merlon_y || lx >= 24))
        || (in_e && (merlon_y || lx < CELL_PX - 24));

    let in_embrasure = (in_n && !merlon_x && ly < 24 && !corner_cap)
        || (in_s && !merlon_x && ly >= CELL_PX - 24 && !corner_cap)
        || (in_w && !merlon_y && lx < 24 && !corner_cap)
        || (in_e && !merlon_y && lx >= CELL_PX - 24 && !corner_cap);

    if in_embrasure {
        let mut emb = sample_ashlar_stone(tx, ty, false);
        // Deep recessed stone arrow-embrasure sill with soft wall shadow
        let depth = if in_n {
            (24 - ly) as f32 / 24.0
        } else if in_s {
            (ly - (CELL_PX - 24)) as f32 / 24.0
        } else if in_w {
            (24 - lx) as f32 / 24.0
        } else {
            (lx - (CELL_PX - 24)) as f32 / 24.0
        };
        let k = 0.56 + 0.14 * (1.0 - depth);
        emb[0] *= k; emb[1] *= k; emb[2] *= k * 1.02;
        return emb;
    }

    if in_merlon {
        let mut cap = sample_dressed_parapet_stone(tx, ty);
        // Smooth multi-pixel 3D chamfered granite slopes (NW sunlit, SE shadowed, zero cartoon stripes!)
        let mut light = 1.0f32;
        if drop_n && ly < 12 {
            light *= 1.0 + 0.20 * (1.0 - ly as f32 / 12.0);
        }
        if drop_w && lx < 12 {
            light *= 1.0 + 0.14 * (1.0 - lx as f32 / 12.0);
        }
        if drop_s && ly >= CELL_PX - 13 {
            let t = (ly - (CELL_PX - 13)) as f32 / 13.0;
            light *= 1.0 - 0.44 * t * t;
        }
        if drop_e && lx >= CELL_PX - 13 {
            let t = (lx - (CELL_PX - 13)) as f32 / 13.0;
            light *= 1.0 - 0.36 * t * t;
        }
        // Inner vertical drop face of the battlement parapet down onto the walkway
        let d_inner = {
            let mut d = 99usize;
            if in_n && !drop_s { d = d.min(band - 1 - ly); }
            if in_w && !drop_e { d = d.min(band - 1 - lx); }
            if in_s && !drop_n { d = d.min(ly - (CELL_PX - band)); }
            if in_e && !drop_w { d = d.min(lx - (CELL_PX - band)); }
            d
        };
        if d_inner < 10 {
            let t = 1.0 - d_inner as f32 / 10.0;
            // N/W inner drop faces face SE (dark shadowed); S/E inner drop faces face NW (softly lit)
            let faces_se = (in_n && band - 1 - ly == d_inner) || (in_w && band - 1 - lx == d_inner);
            light *= if faces_se {
                1.0 - 0.42 * t
            } else {
                0.86 + 0.16 * (1.0 - t)
            };
        }
        // Subtle merlon side bevels along embrasure flanks
        if (in_n || in_s) && !corner_cap {
            let mx = lx % 48;
            if mx < 5 {
                light *= 1.0 + 0.12 * (1.0 - mx as f32 / 5.0);
            } else if (29..34).contains(&mx) {
                light *= 1.0 - 0.24 * ((mx - 29) as f32 / 5.0);
            }
        }
        if (in_w || in_e) && !corner_cap {
            let my = ly % 48;
            if my < 5 {
                light *= 1.0 + 0.10 * (1.0 - my as f32 / 5.0);
            } else if (29..34).contains(&my) {
                light *= 1.0 - 0.22 * ((my - 29) as f32 / 5.0);
            }
        }
        // Soft weathered stone coping-block seam every 48px
        if (lx % 48) <= 1 || (ly % 48) <= 1 {
            light *= 0.78;
        }
        cap[0] *= light;
        cap[1] *= light;
        cap[2] *= light * if light < 0.85 { 1.02 } else { 1.0 };
        return cap;
    }

    // Inner rampart floor behind the battlement: EXACT same continuous ashlar stone floor as
    // adjacent `w`/`H` tiles (ZERO fake tile-edge ledge line!), with only a soft feathered
    // ambient-occlusion contact shadow hugging the base of the raised battlement wall itself!
    let mut base = sample_ashlar_stone(tx, ty, is_keep_rim);
    let mut ao = 1.0f32;
    if drop_n && ly >= band {
        let d = (ly - band) as f32;
        if d < 20.0 {
            ao = ao.min(0.68 + 0.32 * smoothstep(0.0, 20.0, d));
        }
    }
    if drop_w && lx >= band {
        let d = (lx - band) as f32;
        if d < 18.0 {
            ao = ao.min(0.72 + 0.28 * smoothstep(0.0, 18.0, d));
        }
    }
    if drop_s && ly < CELL_PX - band {
        let d = (CELL_PX - band - 1 - ly) as f32;
        if d < 10.0 {
            ao = ao.min(0.84 + 0.16 * smoothstep(0.0, 10.0, d));
        }
    }
    if drop_e && lx < CELL_PX - band {
        let d = (CELL_PX - band - 1 - lx) as f32;
        if d < 10.0 {
            ao = ao.min(0.84 + 0.16 * smoothstep(0.0, 10.0, d));
        }
    }
    base[0] *= ao;
    base[1] *= ao;
    base[2] *= ao * if ao < 0.90 { 1.02 } else { 1.0 };
    base
}

/// Realistic weathered pyramidal chamfered stone turret pier cap (flanking stone staircases `WsW`).
fn sample_pyramidal_stone_pier(tx: i32, ty: i32, lx: usize, ly: usize) -> [f32; 3] {
    let mut st = sample_dressed_parapet_stone(tx, ty);
    let dx = lx as f32 - (CELL_PX as f32 * 0.5);
    let dy = ly as f32 - (CELL_PX as f32 * 0.5);
    let edge = dx.abs().max(dy.abs());
    if edge >= 43.0 {
        let t = ((edge - 43.0) / 5.0).clamp(0.0, 1.0);
        let k = 0.62 - 0.16 * t;
        return [st[0] * k, st[1] * k, st[2] * k * 1.02];
    }
    if edge <= 14.0 {
        st[0] *= 1.12; st[1] *= 1.12; st[2] *= 1.11;
        return st;
    }
    // Smoothly blended 4-facet pyramidal bevel normal (NW bright, SE cool shadow)
    let slope = (edge - 14.0) / 29.0;
    let k = if dy.abs() > dx.abs() {
        if dy < 0.0 { 1.16 - 0.06 * slope } else { 0.66 - 0.10 * slope }
    } else if dx < 0.0 {
        1.06 - 0.04 * slope
    } else {
        0.74 - 0.08 * slope
    };
    st[0] *= k; st[1] *= k; st[2] *= k * if k < 0.85 { 1.02 } else { 1.0 };
    st
}

/// Realistic weathered medieval limestone staircase blended organically into surrounding stonework.
fn sample_stone_stairs(tx: i32, ty: i32, lx: usize, ly: usize, vertical_steps: bool) -> [f32; 3] {
    let (along, across) = if vertical_steps { (lx, ly) } else { (ly, lx) };
    // Start from the exact weathered castle ashlar stone palette so stairs never glare white!
    let base_ashlar = sample_ashlar_stone(tx, ty, false);
    let dressed = sample_dressed_parapet_stone(tx, ty);
    let mut st = lerp_rgb(base_ashlar, dressed, 0.36);

    // Subtle weathered stone side curb/stringer blended softly at outer 9px
    if across < 9 || across >= CELL_PX - 9 {
        let edge_d = if across < 9 { across as f32 } else { (CELL_PX - 1 - across) as f32 };
        let k = if across < 9 {
            1.02 + 0.08 * (edge_d / 9.0)
        } else {
            0.74 + 0.14 * (edge_d / 9.0)
        };
        return [st[0] * k, st[1] * k, st[2] * k];
    }

    // 5 substantial hand-dressed stone steps per 96px cell (~19.2px each)
    let step_f = (along as f32) * (5.0 / CELL_PX as f32);
    let step_idx = step_f.floor() as i32;
    let frac = step_f.fract();

    // Softly worn riser shadow -> rounded sunlit tread lip -> gently sloped stone tread
    let profile = if frac < 0.18 {
        // Recessed riser crease under previous step
        0.60 + 0.22 * (frac / 0.18)
    } else if frac < 0.36 {
        // Worn sunlit nosing highlight
        1.08 - 0.08 * ((frac - 0.18) / 0.18)
    } else {
        // Gently shaded tread back
        1.00 - 0.12 * ((frac - 0.36) / 0.64)
    };

    // Individual stone slab joints breaking each tread into 2-3 real masonry blocks
    let slab_shift = ((step_idx * 29) & 31) as usize;
    let slab_pos = (across + slab_shift) % 34;
    let joint = if slab_pos == 0 { 0.78 } else if slab_pos == 1 { 0.90 } else { 1.0 };

    // Subtle worn dusty center path where boots have polished the limestone
    let center_d = ((across as f32 / CELL_PX as f32) - 0.5).abs() * 2.0;
    let wear = 1.03 - 0.08 * center_d * center_d;
    let step_var = 0.96 + 0.08 * hash_f32(step_idx, tx >> 5, 509);
    let k = profile * joint * wear * step_var;

    st[0] *= k;
    st[1] *= k;
    st[2] *= k * if profile < 0.80 { 1.02 } else { 0.99 };
    st
}

/// Realistic round sharpened upright timber palisade log tip seen straight from above:
/// full round tapered oak log with thin ragged textured bark rim (`~9%`), realistic woodgrain,
/// annual growth rings, darker heartwood core, and subtle radial drying cracks (ZERO octagons!).
#[inline]
fn shade_pointed_log(
    dx: f32,
    dy: f32,
    d: f32,
    r_post: f32,
    tx: i32,
    ty: i32,
    seed_x: i32,
    seed_y: i32,
) -> Option<[f32; 3]> {
    let theta = dy.atan2(dx).rem_euclid(std::f32::consts::TAU);
    let rot = hash_f32(seed_x, seed_y, 251) * std::f32::consts::TAU;
    // Fine organic bark unevenness (±2.8% around a true circular cross-section)
    let bark_rough = 1.0
        + 0.020 * (theta * 7.0 + rot).sin()
        + 0.014 * (theta * 15.0 - rot * 1.7).cos();
    let nr = d / (r_post * bark_rough);
    if nr > 1.0 {
        return None;
    }

    let oak = art_pack::ui_oak();
    // Sample real oak grain stretched radially along the tapered pointed cut
    let g_u = (theta * 24.0 + rot * 11.0) as i32 + seed_x * 13;
    let g_v = (d * 2.2) as i32 + seed_y * 19;
    let grain_rgb = oak.sample_u8(g_u, g_v);
    let world_rgb = oak.sample_u8(tx + seed_x * 7, ty + seed_y * 11);
    let grain_lum = (f32::from(grain_rgb[0]) * 0.45
        + f32::from(grain_rgb[1]) * 0.35
        + f32::from(grain_rgb[2]) * 0.20)
        / 112.0;
    let world_lum = (f32::from(world_rgb[0]) * 0.50
        + f32::from(world_rgb[1]) * 0.35
        + f32::from(world_rgb[2]) * 0.15)
        / 112.0;
    let tone = 0.88 + 0.22 * hash_f32(seed_x + 19, seed_y + 7, 271);

    // Smooth 3D conical surface normal dotted with crisp NW sunlight (-0.64, -0.64, 0.42)
    let inv_d = 1.0 / d.max(0.75);
    let nx = dx * inv_d * 0.80;
    let ny = dy * inv_d * 0.80;
    let nz = 0.60;
    let ndotl = (-0.64 * nx - 0.64 * ny + 0.42 * nz).clamp(-0.35, 1.0);
    let light = 0.62 + 0.56 * (ndotl * 0.5 + 0.5);

    // Thin, ragged, textured dark bark collar (`nr > 0.90`, ~9-10% thickness — NOT a thick flat ring!)
    let bark_thresh = 0.905 + 0.018 * (theta * 11.0 + rot * 2.3).sin();
    if nr > bark_thresh {
        let fissure = 0.72 + 0.38 * ((theta * 22.0 + rot).sin() * 0.5 + 0.5);
        let bark_tex = art_pack::earth().sample_u8(tx + seed_x * 5, ty + seed_y * 9);
        let bt = (f32::from(bark_tex[0]) * 0.5 + f32::from(bark_tex[1]) * 0.35 + f32::from(bark_tex[2]) * 0.15) / 96.0;
        let k = light * fissure * (0.68 + 0.36 * bt) * (0.85 + 0.18 * world_lum);
        return Some([
            (74.0 * k).clamp(18.0, 140.0),
            (50.0 * k).clamp(12.0, 102.0),
            (32.0 * k).clamp(8.0, 68.0),
        ]);
    }

    // Sharpened round timber cone (`nr <= 0.905`): realistic annual growth rings, darker heartwood,
    // fibrous radial cut texture, and 2-3 fine dark radial drying checks!
    let ring_phase = nr * 22.0 + (theta * 3.0 + rot).sin() * 0.45;
    let rings = 0.92 + 0.10 * ring_phase.sin();
    let radial_fibers = 0.93 + 0.14 * ((theta * 32.0 + rot * 3.0).sin() * 0.5 + 0.5);
    // Subtle darker heartwood pith at center + pale sapwood near bark edge
    let sap_to_heart = smoothstep(0.18, 0.78, nr);
    let base_r = 152.0 + 30.0 * sap_to_heart;
    let base_g = 114.0 + 30.0 * sap_to_heart;
    let base_b = 72.0 + 24.0 * sap_to_heart;

    // 2 hair-thin natural radial seasoning splits
    let mut split = 1.0f32;
    for s_idx in 0..2 {
        let sa = (rot + s_idx as f32 * 2.4 + hash_f32(seed_x, seed_y + s_idx, 293) * 1.1)
            .rem_euclid(std::f32::consts::TAU);
        let mut da = (theta - sa).abs();
        if da > std::f32::consts::PI {
            da = std::f32::consts::TAU - da;
        }
        if da < 0.045 && nr > 0.10 && nr < 0.76 {
            split *= 0.58 + 0.42 * (da / 0.045);
        }
    }

    // Subtle sunlit bevel right along the freshly cut bark-to-wood lip + pointed apex glint
    let lip_ao = smoothstep(bark_thresh, bark_thresh - 0.08, nr);
    let tip_hi = if nr < 0.12 { 1.0 + 0.12 * (1.0 - nr / 0.12) } else { 1.0 };
    let k = light * rings * radial_fibers * split * tip_hi * tone * (0.76 + 0.24 * grain_lum) * (0.86 + 0.14 * world_lum) * (0.86 + 0.14 * lip_ao);

    Some([
        (base_r * k).clamp(24.0, 236.0),
        (base_g * k).clamp(18.0, 202.0),
        (base_b * k).clamp(12.0, 152.0),
    ])
}

/// Gapless top-down wooden palisade stockade wall: connects cleanly across all straight runs,
/// 90-degree corners, and curved diagonal turns by inspecting ONLY true palisade/gate neighbors.
#[allow(clippy::too_many_arguments)]
fn sample_palisade_logs(
    field: &Battlefield,
    cx: usize,
    cy: usize,
    tx: i32,
    ty: i32,
    lx: usize,
    ly: usize,
    wx: f32,
    wy: f32,
) -> [f32; 3] {
    let is_palisade = |dx: i32, dy: i32| -> bool {
        let nx = cx as i32 + dx;
        let ny = cy as i32 + dy;
        if !(0..DIM as i32).contains(&nx) || !(0..DIM as i32).contains(&ny) {
            return false;
        }
        let nc = field.cells[ny as usize * DIM + nx as usize];
        let is_wall = (nc.elevation >= 2 && nc.flags & flag::IMPASSABLE != 0 && nc.surface != 7)
            || nc.flags & siege::FLAG_WALL != 0
            || nc.surface == siege::SURFACE_WALL;
        is_wall
    };

    let n = is_palisade(0, -1);
    let s = is_palisade(0, 1);
    let e = is_palisade(1, 0);
    let w = is_palisade(-1, 0);
    let ne = is_palisade(1, -1);
    let nw = is_palisade(-1, -1);
    let se = is_palisade(1, 1);
    let sw = is_palisade(-1, 1);

    // Collect tightly packed round log centers spanning every connected wall edge & corner arc!
    let mut posts = [(0.0f32, 0.0f32, 0i32); 6];
    let mut count = 0usize;
    let mut push_post = |px: f32, py: f32, pid: i32| {
        if count < posts.len() {
            posts[count] = (px, py, pid);
            count += 1;
        }
    };

    let straight_ew = (e || w) && !n && !s && !(ne && !e) && !(nw && !w) && !(se && !e) && !(sw && !w);
    let straight_ns = (n || s) && !e && !w && !(ne && !n) && !(nw && !n) && !(se && !s) && !(sw && !s);

    if straight_ew {
        // Straight East-West palisade: 2 full-width interlocking logs touching across cell edges
        push_post(24.0, 48.0, 0);
        push_post(72.0, 48.0, 1);
    } else if straight_ns {
        // Straight North-South palisade: 2 full-width interlocking logs touching across cell edges
        push_post(48.0, 24.0, 0);
        push_post(48.0, 72.0, 1);
    } else {
        // Corner, T-junction, or diagonal curved turn: solid center anchor log + connecting
        // boundary logs toward EVERY adjacent palisade neighbor so ZERO gaps can ever appear!
        push_post(48.0, 48.0, 0);
        if n { push_post(48.0, 16.0, 1); }
        if s { push_post(48.0, 80.0, 2); }
        if w { push_post(16.0, 48.0, 3); }
        if e { push_post(80.0, 48.0, 4); }
        // Diagonal-only connectors (where curved Motte & Bailey / Palisade walls step diagonally!)
        // Positioned at 24/72px so logs stay round without clipping flat at cell borders while still interlocking!
        if nw && !n && !w { push_post(24.0, 24.0, 5); }
        if ne && !n && !e { push_post(72.0, 24.0, 6); }
        if sw && !s && !w { push_post(24.0, 72.0, 7); }
        if se && !s && !e { push_post(72.0, 72.0, 8); }
    }

    let fx = lx as f32;
    let fy = ly as f32;
    let mut best_d = 999.0f32;
    let mut best_dx = 0.0f32;
    let mut best_dy = 0.0f32;
    let mut best_r = 28.0f32;
    let mut best_id = 0i32;

    for &(px, py, pid) in &posts[..count] {
        let jx = (hash_f32(cx as i32 * 3 + pid, cy as i32, 211) - 0.5) * 3.0;
        let jy = (hash_f32(cx as i32, cy as i32 * 3 + pid, 223) - 0.5) * 3.0;
        // Full 28px radius (56px diameter) fills tile tightly with interlocking round logs!
        let r_post = 27.5 + (hash_f32(cx as i32 + pid * 7, cy as i32, 229) - 0.5) * 2.6;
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

    if let Some(rgb) = shade_pointed_log(
        best_dx,
        best_dy,
        best_d,
        best_r,
        tx,
        ty,
        cx as i32 * 5 + best_id,
        cy as i32 * 7 + best_id,
    ) {
        return rgb;
    }

    // Textured dark timber tie-beam & soft shadow tucked closely around the log bases
    let grass_bg = sample_field_grass_f32(wx, wy, tx, ty, false);
    if best_d <= best_r + 11.0 {
        let oak = art_pack::ui_oak().sample_u8(tx, ty);
        let t = ((best_d - best_r) / 11.0).clamp(0.0, 1.0);
        let beam = [
            f32::from(oak[0]) * 0.42,
            f32::from(oak[1]) * 0.36,
            f32::from(oak[2]) * 0.28,
        ];
        return lerp_rgb(beam, [grass_bg[0] * 0.56, grass_bg[1] * 0.56, grass_bg[2] * 0.56], t * 0.65);
    }
    [grass_bg[0] * 0.62, grass_bg[1] * 0.62, grass_bg[2] * 0.62]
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

    // Realistic round sharpened timber corner post where two outer tower faces meet
    if (drop_n || drop_s) && (drop_w || drop_e) {
        let px = if drop_w { 18.0 } else { (CELL_PX - 18) as f32 };
        let py = if drop_n { 18.0 } else { (CELL_PX - 18) as f32 };
        let dx = lx as f32 - px;
        let dy = ly as f32 - py;
        let d = (dx * dx + dy * dy).sqrt();
        if let Some(rgb) = shade_pointed_log(dx, dy, d, 17.5, tx, ty, tx >> 5, ty >> 5) {
            return rgb;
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
        let k = if hi { 1.24 } else if lo { 0.64 } else { 1.02 };
        beam[0] *= k; beam[1] *= k; beam[2] *= k;
        return beam;
    }
    deck[0] *= 0.94; deck[1] *= 0.94; deck[2] *= 0.94;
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

/// Realistic per-pixel shaded carved limestone plinth, turned oak flagpole, tarnished brass
/// spearhead finial, and fluttering woven medieval linen heraldic pennant (`FLAG_KEEP`).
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
    if cx + 76.0 < clip.0 || cx - 44.0 > clip.2 || cy + 48.0 < clip.1 || cy - 68.0 > clip.3 {
        return;
    }

    let rx0 = (cx - 34.0).max(clip.0).max(0.0) as usize;
    let ry0 = (cy - 58.0).max(clip.1).max(0.0) as usize;
    let rx1 = (cx + 72.0).min(clip.2).min(VIEW_PW as f32) as usize;
    let ry1 = (cy + 36.0).min(clip.3).min(VIEW_PH as f32) as usize;

    let rock = art_pack::rock();
    let oak = art_pack::ui_oak();
    let parch = art_pack::ui_parchment();
    // Muted, historically grounded medieval heraldic textile dye (never neon primary paint!)
    let raw_t = team_rgb(defender_team);
    let dye = [
        f32::from(raw_t[0]) * 0.78 + 22.0,
        f32::from(raw_t[1]) * 0.76 + 18.0,
        f32::from(raw_t[2]) * 0.76 + 16.0,
    ];
    let data = pix.data_mut();

    let blend_px = |data: &mut [u8], idx: usize, rgb: [f32; 3], a: f32| {
        let a = a.clamp(0.0, 1.0);
        let inv = 1.0 - a;
        data[idx] = (f32::from(data[idx]) * inv + rgb[0].clamp(0.0, 255.0) * a) as u8;
        data[idx + 1] = (f32::from(data[idx + 1]) * inv + rgb[1].clamp(0.0, 255.0) * a) as u8;
        data[idx + 2] = (f32::from(data[idx + 2]) * inv + rgb[2].clamp(0.0, 255.0) * a) as u8;
    };

    // Flag cloth geometry helper: returns `(inside_alpha, u, v, wave_slope_x, wave_slope_y)`
    let eval_flag = |lx: f32, ly: f32| -> Option<(f32, f32, f32, f32, f32)> {
        let len = 46.0f32;
        if lx < -1.0 || lx > len + 2.0 {
            return None;
        }
        let u = (lx / len).clamp(0.0, 1.0);
        // Wind-fluttering upper & lower cloth edges
        let wave = (u * 7.2).sin() * 2.4 * u + (u * 3.4 - 0.5).cos() * 1.4 * u;
        let y_top = -42.0 + wave + u * 2.0;
        let y_bot = -14.0 + wave * 0.85 - u * 4.5;
        let h = (y_bot - y_top).max(1.0);
        let v = (ly - y_top) / h;
        if v < -0.06 || v > 1.06 {
            return None;
        }
        // Swallowtail V-notch cut at the fly end (u > 0.78)
        let notch = 1.0 - 0.22 * (1.0 - ((v - 0.5).abs() * 2.0).clamp(0.0, 1.0));
        if u > notch + 0.03 {
            return None;
        }
        let edge_u = smoothstep(notch + 0.025, notch - 0.025, u) * smoothstep(-0.02, 0.03, u);
        let edge_v = smoothstep(-0.05, 0.04, v) * smoothstep(1.05, 0.96, v);
        let alpha = (edge_u * edge_v).clamp(0.0, 1.0);
        if alpha <= 0.01 {
            return None;
        }
        // Analytical 3D cloth wave slopes for realistic sunlit ridges & deep shaded folds
        let phase = u * 11.2 - v * 2.4;
        let amp = 0.25 + 0.75 * u;
        let dz_dx = phase.cos() * 1.45 * amp;
        let dz_dy = -phase.cos() * 0.45 * amp + (v - 0.5) * 0.35;
        Some((alpha, u, v, dz_dx, dz_dy))
    };

    for py in ry0..ry1 {
        let row = py * VIEW_PW;
        let ly = py as f32 - cy;
        for px in rx0..rx1 {
            let idx = (row + px) * 4;
            let lx = px as f32 - cx;

            // 1. Soft directional SE cast shadow from plinth, pole, and fluttering cloth
            let sd_plinth = ((lx - 8.5).powi(2) + (ly - 8.5).powi(2)).sqrt();
            let sh_plinth = smoothstep(20.0, 12.0, sd_plinth) * 0.42;
            // Pole shadow stretching diagonally SE
            let pole_proj = ((lx - 1.5) * 0.72 + (ly - 1.5) * 0.69).clamp(0.0, 38.0);
            let pole_perp = ((lx - 1.5) * -0.69 + (ly - 1.5) * 0.72).abs();
            let sh_pole = smoothstep(3.8, 1.4, pole_perp) * smoothstep(39.0, 32.0, pole_proj) * 0.34;
            // Fluttering flag shadow offset SE onto the stone courtyard
            let sh_flag = if let Some((fa, _, _, _, _)) = eval_flag(lx - 14.0, ly - 24.0) {
                fa * 0.32
            } else {
                0.0
            };
            let sh = sh_plinth.max(sh_pole).max(sh_flag);
            if sh > 0.01 {
                let k = 1.0 - sh;
                data[idx] = (f32::from(data[idx]) * k) as u8;
                data[idx + 1] = (f32::from(data[idx + 1]) * k) as u8;
                data[idx + 2] = (f32::from(data[idx + 2]) * k) as u8;
            }

            // 2. Carved weathered octagonal limestone plinth + wrought-iron collar socket
            let oct_r = lx.abs().max(ly.abs()).max((lx.abs() + ly.abs()) * 0.7071);
            if oct_r <= 17.2 {
                let a = smoothstep(17.2, 16.0, oct_r);
                let rk = rock.sample_u8(px as i32, py as i32);
                let base_l = (f32::from(rk[0]) * 0.35 + f32::from(rk[1]) * 0.45 + f32::from(rk[2]) * 0.20) / 120.0;
                let dir = (-lx - ly) / (oct_r.max(1.0) * 1.414);
                let mut col = if oct_r <= 6.2 {
                    // Dark forged wrought-iron mounting socket around flagpole base
                    let iron_l = 0.58 + 0.50 * (dir * 0.5 + 0.5);
                    [62.0 * iron_l, 64.0 * iron_l, 68.0 * iron_l]
                } else if oct_r <= 11.8 {
                    // Upper carved stone step
                    let l = 152.0 * (0.86 + 0.22 * dir) * (0.78 + 0.26 * base_l);
                    [l * 0.99, l * 0.98, l * 0.94]
                } else {
                    // Lower beveled stone plinth rim
                    let bevel = 0.76 + 0.34 * dir;
                    let l = 136.0 * bevel * (0.78 + 0.26 * base_l);
                    [l * 0.98, l * 0.97, l * 0.93]
                };
                if (oct_r - 11.8).abs() < 0.9 {
                    col[0] *= 0.72; col[1] *= 0.72; col[2] *= 0.74;
                }
                blend_px(data, idx, col, a);
            }

            // 3. Fluttering 3D-shaded woven medieval linen pennant
            if let Some((alpha, u, v, dz_dx, dz_dy)) = eval_flag(lx, ly) {
                let inv_n = 1.0 / (dz_dx * dz_dx + dz_dy * dz_dy + 1.0).sqrt();
                let nx = -dz_dx * inv_n;
                let ny = -dz_dy * inv_n;
                let nz = inv_n;
                let ndotl = (-0.58 * nx - 0.58 * ny + 0.57 * nz).clamp(0.0, 1.0);
                // Crisp fold shading + subtle woven cloth fiber texture
                let cloth_tex = parch.sample_u8(px as i32 * 2, py as i32 * 2);
                let tex_l = (f32::from(cloth_tex[0]) * 0.5 + f32::from(cloth_tex[1]) * 0.35 + f32::from(cloth_tex[2]) * 0.15) / 185.0;
                let weave = 0.94 + 0.08 * ((((px as i32) & 1) ^ ((py as i32) & 1)) as f32);
                let light = (0.48 + 0.76 * ndotl) * (0.84 + 0.20 * tex_l) * weave;

                // Subtle antique tarnished-gold stitched border & central cross motif (never bright yellow!)
                let hem = v < 0.11 || v > 0.89 || u < 0.06;
                let cross = (u > 0.22 && u < 0.34 && v > 0.20 && v < 0.80)
                    || (v > 0.43 && v < 0.57 && u > 0.12 && u < 0.56);
                let mut col = if hem {
                    [172.0 * light, 144.0 * light, 74.0 * light]
                } else if cross {
                    // Subtle light-cream heraldic trim
                    let cr = (dye[0] * 0.35 + 148.0) * light;
                    let cg = (dye[1] * 0.35 + 138.0) * light;
                    let cb = (dye[2] * 0.35 + 114.0) * light;
                    [cr, cg, cb]
                } else {
                    [dye[0] * light, dye[1] * light, dye[2] * light]
                };
                // Darken slightly where cloth wraps around the pole
                if u < 0.09 {
                    let ao = 0.68 + 0.32 * (u / 0.09);
                    col[0] *= ao; col[1] *= ao; col[2] *= ao;
                }
                blend_px(data, idx, col, alpha);
            }

            // 4. Turned oiled oak flagpole + slender forged tarnished-brass spearhead finial
            if ly >= -46.0 && ly <= 2.0 && lx.abs() <= 2.8 {
                let a = smoothstep(2.8, 1.9, lx.abs());
                let cyl = (1.0 - (lx / 2.6).powi(2)).max(0.0).sqrt();
                let lit = 0.52 + 0.68 * (-lx / 2.6 * 0.6 + cyl * 0.7).clamp(0.0, 1.0);
                let o = oak.sample_u8(px as i32, py as i32);
                let ol = (f32::from(o[0]) * 0.5 + f32::from(o[1]) * 0.35 + f32::from(o[2]) * 0.15) / 110.0;
                let col = [98.0 * lit * (0.82 + 0.22 * ol), 70.0 * lit * (0.82 + 0.22 * ol), 44.0 * lit * (0.82 + 0.22 * ol)];
                blend_px(data, idx, col, a);
            }
            if ly >= -54.0 && ly <= -44.0 {
                // Slender leaf-shaped brass finial spearhead
                let t = (ly + 54.0) / 10.0; // 0 at tip, 1 at collar
                let half_w = if t < 0.65 { t * 4.2 } else { (1.0 - t) * 7.8 }.max(0.4);
                if lx.abs() <= half_w + 0.7 {
                    let a = smoothstep(half_w + 0.7, half_w - 0.3, lx.abs());
                    let side = if lx < 0.0 { 1.18 } else { 0.68 };
                    let col = [194.0 * side, 162.0 * side, 86.0 * side];
                    blend_px(data, idx, col, a);
                }
            }
        }
    }
    let _ = (Color::WHITE, FillRule::Winding, LineCap::Round, Paint::default, PathBuilder::new, Rect::from_xywh, Stroke::default, Transform::identity);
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
                (0, 26, 26, "closeup_0_palisade_nw_corner"),
                (0, 30, 38, "closeup_0_palisade_gate_and_hut"),
                (1, 24, 24, "closeup_1_motte_bailey_shadows"),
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
            // Also dump a live Royal Castle moat-digging closeup (showing both directional
            // progressive dirt mounds pushing away from diggers AND permanent filled dirt causeway!)
            {
                let sheet = sheets.get(4).unwrap();
                let mut fld = l2_sim::castle::build(4, sheet);
                let mut st = SiegeState::default();
                st.is_siege = true;
                st.castle_level = 4;
                // First render seeds `initial_water` in cache just like a live battle!
                CACHE.with(|slot| *slot.borrow_mut() = None);
                let cam = Camera::clamped(26, 48);
                let _ = render_to_buf(&fld, &st, cam, Ground::Stone, Colour::Red, 1);
                // Now fill a 2x3 swath of southern moat cells + partially dig adjacent water cells
                let mut filled_any = 0usize;
                for y in 57..=60usize {
                    for x in 31..=35usize {
                        let idx = y * DIM + x;
                        if fld.cells[idx].surface == siege::SURFACE_WATER {
                            if x <= 33 && y >= 58 {
                                siege::fill_moat_cell(&mut fld, &mut st, idx);
                                filled_any += 1;
                            } else if y == 57 && x <= 33 {
                                fld.cells[idx].terrain = id::WATER + 6; // half-dug northward from filled dirt!
                            } else if x == 34 && y >= 58 {
                                fld.cells[idx].terrain = id::WATER + 8; // 2/3 dug eastward from filled dirt!
                            }
                        }
                    }
                }
                if filled_any > 0 {
                    let rgb = render_to_buf(&fld, &st, cam, Ground::Stone, Colour::Red, 2);
                    let mut out = format!("P6\n{VIEW_PW} {VIEW_PH}\n255\n").into_bytes();
                    out.extend_from_slice(&rgb);
                    std::fs::write(std::path::PathBuf::from(&dir).join("closeup_5_royal_moat_digging_dirt.ppm"), out).unwrap();
                }
            }
        }
    }
}
