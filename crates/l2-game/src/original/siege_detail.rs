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
    #[allow(dead_code)]
    is_filled_moat: Vec<bool>,
    /// Breached/destroyed gate cells that show splintered wooden gate wreckage instead of vanishing.
    smashed_gate: Vec<bool>,
    #[allow(dead_code)]
    burning: Vec<bool>,
    /// Continuous two-pass smoothed burning-oil sheet field (zero boxy tile edges!).
    burn_smooth: Vec<f32>,
    has_burning: bool,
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
    /// cell that began the battle as moat water or a breakable gate!
    castle_sig: u64,
    initial_water: Vec<bool>,
    initial_gates: Vec<bool>,
    /// Previous dynamic cell state `[surface, terrain, flags, elevation]` for dirty-rect updates!
    prev_cells: Vec<[u8; 4]>,
    prev_gate_state: GateState,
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
    tick: u32,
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
            // Fast path: same castle & same camera viewport -> diff changed cells and re-render
            // ONLY the tiny dirty bounding box (padded by ±2 tiles for water/mud/shadow blending)!
            // Eliminates the 1.94-million-pixel full-viewport stall every time troops shovel dirt!
            let can_incremental = guard.as_ref().is_some_and(|prev| {
                prev.castle_sig == sig && prev.cam_x == cam.x && prev.cam_y == cam.y
            });

            if can_incremental {
                let cache = guard.as_mut().unwrap();
                let mut min_cx = DIM;
                let mut min_cy = DIM;
                let mut max_cx = 0usize;
                let mut max_cy = 0usize;
                let mut any_cell_changed = false;
                for (i, c) in field.cells.iter().enumerate() {
                    let cur = [c.surface, c.terrain, c.flags, c.elevation];
                    if cache.prev_cells[i] != cur {
                        cache.prev_cells[i] = cur;
                        let x = i % DIM;
                        let y = i / DIM;
                        min_cx = min_cx.min(x);
                        min_cy = min_cy.min(y);
                        max_cx = max_cx.max(x);
                        max_cy = max_cy.max(y);
                        any_cell_changed = true;
                    }
                    if c.surface == siege::SURFACE_WATER || c.terrain == id::WATER {
                        cache.initial_water[i] = true;
                    }
                    if c.flags & (siege::FLAG_WALL | siege::FLAG_DRAWBRIDGE) != 0
                        || c.surface == siege::SURFACE_WALL
                        || c.surface == siege::SURFACE_DRAWBRIDGE
                    {
                        cache.initial_gates[i] = true;
                    }
                }
                let analysis = analyze_siege(
                    field,
                    siege,
                    stone,
                    &cache.initial_water,
                    &cache.initial_gates,
                );
                let gate_changed = analysis.gate_state != cache.prev_gate_state;
                cache.prev_gate_state = analysis.gate_state;
                cache.analysis = analysis;
                cache.fingerprint = fp;

                if gate_changed {
                    render_siege_rect(
                        &mut cache.pix,
                        field,
                        &cache.analysis,
                        cam,
                        defender_team,
                        (0, 0, VIEW_PW as i32, VIEW_PH as i32),
                    );
                } else if any_cell_changed {
                    let pad = 2i32;
                    let rx0 = ((min_cx as i32 - pad - cam.x as i32) * CELL_PX as i32)
                        .clamp(0, VIEW_PW as i32);
                    let ry0 = ((min_cy as i32 - pad - cam.y as i32) * CELL_PX as i32)
                        .clamp(0, VIEW_PH as i32);
                    let rx1 = ((max_cx as i32 + 1 + pad - cam.x as i32) * CELL_PX as i32)
                        .clamp(0, VIEW_PW as i32);
                    let ry1 = ((max_cy as i32 + 1 + pad - cam.y as i32) * CELL_PX as i32)
                        .clamp(0, VIEW_PH as i32);
                    if rx1 > rx0 && ry1 > ry0 {
                        render_siege_rect(
                            &mut cache.pix,
                            field,
                            &cache.analysis,
                            cam,
                            defender_team,
                            (rx0, ry0, rx1, ry1),
                        );
                    }
                }
            } else {
                let (mut initial_water, mut initial_gates, mut pix) = match guard.take() {
                    Some(prev) if prev.castle_sig == sig => {
                        (prev.initial_water, prev.initial_gates, prev.pix)
                    }
                    Some(prev) => (vec![false; CELLS], vec![false; CELLS], prev.pix),
                    None => (
                        vec![false; CELLS],
                        vec![false; CELLS],
                        Pixmap::new(VIEW_PW as u32, VIEW_PH as u32).unwrap(),
                    ),
                };
                let mut prev_cells = Vec::with_capacity(CELLS);
                for (i, c) in field.cells.iter().enumerate() {
                    prev_cells.push([c.surface, c.terrain, c.flags, c.elevation]);
                    if c.surface == siege::SURFACE_WATER || c.terrain == id::WATER {
                        initial_water[i] = true;
                    }
                    if c.flags & (siege::FLAG_WALL | siege::FLAG_DRAWBRIDGE) != 0
                        || c.surface == siege::SURFACE_WALL
                        || c.surface == siege::SURFACE_DRAWBRIDGE
                    {
                        initial_gates[i] = true;
                    }
                }
                let analysis = analyze_siege(field, siege, stone, &initial_water, &initial_gates);
                let prev_gate_state = analysis.gate_state;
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
                    initial_gates,
                    prev_cells,
                    prev_gate_state,
                    cam_x: cam.x,
                    cam_y: cam.y,
                    analysis,
                    pix,
                });
            }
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
            if cache.analysis.has_burning {
                draw_burning_oil_overlay(canvas, &cache.analysis, cam, tick);
            }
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
    initial_gates: &[bool],
) -> SiegeAnalysis {
    let level = siege.castle_level.min(4);
    let mut burning = vec![false; CELLS];
    let mut has_burning = false;
    let mut dock_ramp = vec![false; CELLS];
    let mut water_raw = vec![false; CELLS];
    let mut moat_fill_frac = vec![0.0f32; CELLS];
    let mut moat_fill_dir = vec![0u8; CELLS];
    let mut is_filled_moat = vec![false; CELLS];
    let mut smashed_gate = vec![false; CELLS];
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
                has_burning = true;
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

    // Two-pass organic Gaussian smoothing of filled moat cells so wet mud feathers seamlessly
    // across every border into surrounding meadow grass AND adjacent moat water — zero square boxes!
    let mut filled_raw = vec![0.0f32; CELLS];
    for i in 0..CELLS {
        if is_filled_moat[i] {
            filled_raw[i] = 1.0;
        }
    }
    let filled_b1 = blur_scalar_field(&filled_raw);
    let filled_b2 = blur_scalar_field(&filled_b1);
    let mut filled_smooth = vec![0.0f32; CELLS];
    for i in 0..CELLS {
        filled_smooth[i] = (filled_raw[i] * 0.24 + filled_b1[i] * 0.48 + filled_b2[i] * 0.28).clamp(0.0, 1.0);
    }

    // Two-pass smoothed burning oil sheet field so poured oil forms a continuous flame carpet
    let burn_smooth = if has_burning {
        let b_raw: Vec<f32> = burning.iter().map(|&b| if b { 1.0 } else { 0.0 }).collect();
        let b1 = blur_scalar_field(&b_raw);
        let b2 = blur_scalar_field(&b1);
        let mut out = vec![0.0f32; CELLS];
        for i in 0..CELLS {
            out[i] = (b_raw[i] * 0.34 + b1[i] * 0.42 + b2[i] * 0.24).clamp(0.0, 1.0);
        }
        out
    } else {
        vec![0.0f32; CELLS]
    };

    // Detect destroyed/smashed gates so broken oak timbers & twisted iron hinges remain in the doorway!
    let lowered_db = siege.drawbridge_down;
    for i in 0..CELLS {
        let c = field.cells[i];
        let still_standing = c.flags & (siege::FLAG_WALL | siege::FLAG_DRAWBRIDGE) != 0
            || c.surface == siege::SURFACE_WALL
            || c.surface == siege::SURFACE_DRAWBRIDGE;
        if initial_gates[i] && !still_standing && !lowered_db && c.surface != siege::SURFACE_COLLAPSED {
            smashed_gate[i] = true;
        } else if !still_standing
            && !lowered_db
            && siege.gate_breached
            && c.surface == siege::SURFACE_BAILEY
            && (c.gfx == 118 || c.gfx == 172 || (204..=207).contains(&c.gfx))
        {
            // Fallback for mid-battle loads / tests where `smash_walls` ran before cache initialized
            smashed_gate[i] = true;
        }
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
        smashed_gate,
        burning,
        burn_smooth,
        has_burning,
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

/// Progressive realistic catapult bombardment damage on masonry & timber walls (`terrain = 1..=15`).
/// Scales visibly from light pitted impact scars (hits 1-4) -> deep jagged branching fracture webs
/// & spalled limestone pits (hits 5-10) -> crumbling darkened breach craters & rubble (hits 11-15)!
#[inline]
fn apply_damage(mut rgb: [f32; 3], terrain: u8, tx: i32, ty: i32) -> [f32; 3] {
    if terrain <= id::OPEN {
        return rgb;
    }
    let hits = (terrain - id::OPEN).min(15) as f32;
    let dmg = hits / 15.0; // 0.067 .. 1.0

    let wx = tx as f32 * (1.0 / CELL_PX as f32);
    let wy = ty as f32 * (1.0 / CELL_PX as f32);
    let cell_x = tx.div_euclid(CELL_PX as i32);
    let cell_y = ty.div_euclid(CELL_PX as i32);
    let lx = tx.rem_euclid(CELL_PX as i32) as f32 / CELL_PX as f32;
    let ly = ty.rem_euclid(CELL_PX as i32) as f32 / CELL_PX as f32;

    // Deterministic impact crater center inside the damaged cell
    let cx = 0.28 + hash_f32(cell_x, cell_y, 709) * 0.44;
    let cy = 0.28 + hash_f32(cell_x + 19, cell_y + 7, 719) * 0.44;
    let dx = lx - cx;
    let dy = ly - cy;
    let warp = (fbm2(wx * 5.8, wy * 5.8, 727) - 0.5) * 0.22;
    let dist = (dx * dx + dy * dy).sqrt() + warp;
    let ang = dy.atan2(dx);

    // 1. Primary & secondary jagged fracture cracks radiating from the impact crater
    let crack_n1 = fbm2(wx * 4.2 + 1.3, wy * 4.2 - 2.1, 701);
    let crack_n2 = fbm2(wx * 8.5 - 3.7, wy * 8.5 + 4.9, 733);
    let spoke_wave = ((ang * 5.0 + hash_f32(cell_x, cell_y, 739) * 6.28 + (crack_n1 - 0.5) * 2.2).sin()).abs();
    let radial_crack = (spoke_wave < 0.08 + dmg * 0.14 && dist < 0.24 + dmg * 0.52) as u8 as f32;
    let web_crack = ((crack_n1 - 0.5).abs() < 0.018 + dmg * 0.055) as u8 as f32;
    let fine_crack = if dmg > 0.35 {
        ((crack_n2 - 0.5).abs() < 0.014 + (dmg - 0.35) * 0.055) as u8 as f32
    } else {
        0.0
    };
    let crack = (radial_crack * 0.95).max(web_crack * (0.45 + dmg * 0.55)).max(fine_crack * 0.72);

    // 2. Spalled impact crater pit exposing darker crushed interior mortar/rubble
    let crater_r = 0.09 + dmg * 0.34;
    let in_crater = smoothstep(crater_r + 0.07, crater_r - 0.05, dist);
    // Sunlit pale pulverized limestone rim around the crater
    let dust_rim = smoothstep(crater_r + 0.19, crater_r + 0.02, dist) * (1.0 - in_crater);

    // 3. Crumbling dark rubble cavities at heavy damage (hits >= 8)
    let rubble_n = fbm2(wx * 9.5 + 7.1, wy * 9.5 - 5.3, 743);
    let spall_pit = if dmg > 0.45 {
        smoothstep(0.68 - (dmg - 0.45) * 0.45, 0.80 - (dmg - 0.45) * 0.40, rubble_n)
    } else {
        0.0
    };

    // Apply pulverized pale limestone dust halo around impact scar
    let dust = dust_rim * (0.14 + dmg * 0.24);
    rgb[0] = rgb[0] * (1.0 - dust) + 178.0 * dust;
    rgb[1] = rgb[1] * (1.0 - dust) + 172.0 * dust;
    rgb[2] = rgb[2] * (1.0 - dust) + 158.0 * dust;

    // Deepen crater interior with exposed gritty broken limestone mortar & directional NW->SE bevel
    if in_crater > 0.02 {
        let crater_slope = ((dx + dy) * 2.2).clamp(-0.30, 0.30);
        let rk = art_pack::rock().sample_u8(tx * 2, ty * 2);
        let core_k = (0.64 - dmg * 0.14 + crater_slope * 0.34).clamp(0.38, 0.88);
        let core = [
            (f32::from(rk[0]) * 0.86 + 22.0) * core_k,
            (f32::from(rk[1]) * 0.84 + 20.0) * core_k,
            (f32::from(rk[2]) * 0.80 + 18.0) * core_k,
        ];
        rgb = lerp_rgb(rgb, core, in_crater * (0.60 + dmg * 0.35));
    }

    // Apply dark fracture cracks & exposed spalled stone cavities (never crushing to pitch black!)
    let dark = ((1.0 - dmg * 0.16)
        * (1.0 - crack * (0.42 + dmg * 0.24))
        * (1.0 - spall_pit * (0.28 + dmg * 0.18)))
    .clamp(0.34, 1.0);
    rgb[0] *= dark;
    rgb[1] *= dark * 0.99;
    rgb[2] *= dark * 0.97;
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

/// Photorealistic weathered top-down ashlar limestone & granite castle flagstones (`tx, ty` in world physical px).
/// Driven by our seamless weathered medieval flagstone texture (`art_pack::castle_stone`) blended with
/// multi-scale natural rock grain (`rock`), texture-gradient NW->SE relief, and subtle moss/soot weathering!
#[inline]
fn sample_ashlar_stone(tx: i32, ty: i32, bright_keep: bool) -> [f32; 3] {
    let cs = art_pack::castle_stone();
    let rk = art_pack::rock();

    // Scale 256px flagstone sheet so each stone course is ~24px tall (~4 courses per tile)
    let sx = (tx * 3) >> 2;
    let sy = (ty * 3) >> 2;
    let c0 = cs.sample_u8(sx, sy);
    let c_r = cs.sample_u8(sx + 1, sy);
    let c_d = cs.sample_u8(sx, sy + 1);
    let rk_fine = rk.sample_u8(tx + 37, ty + 61);
    let rk_macro = rk.sample_u8((tx >> 1) + 73, (ty >> 1) + 109);

    let wx = tx as f32 * (1.0 / CELL_PX as f32);
    let wy = ty as f32 * (1.0 / CELL_PX as f32);
    let macro_n = fbm2(wx * 0.65, wy * 0.65, 419);
    let stain_n = fbm2(wx * 1.45 + 9.1, wy * 1.45 - 4.7, 439);

    // Real texture-gradient NW->SE chiseled stone surface normal relief
    let lum0 = f32::from(c0[0]) * 0.30 + f32::from(c0[1]) * 0.59 + f32::from(c0[2]) * 0.11;
    let lum_r = f32::from(c_r[0]) * 0.30 + f32::from(c_r[1]) * 0.59 + f32::from(c_r[2]) * 0.11;
    let lum_d = f32::from(c_d[0]) * 0.30 + f32::from(c_d[1]) * 0.59 + f32::from(c_d[2]) * 0.11;
    let relief = (1.0 - ((lum_r - lum0) + (lum_d - lum0)) * 0.0042).clamp(0.84, 1.18);

    // Combine real chiseled flagstones (76%) with multi-scale natural rock mineral grain (24%)
    let mut r = f32::from(c0[0]) * 0.76 + f32::from(rk_fine[0]) * 0.15 + f32::from(rk_macro[0]) * 0.09;
    let mut g = f32::from(c0[1]) * 0.76 + f32::from(rk_fine[1]) * 0.15 + f32::from(rk_macro[1]) * 0.09;
    let mut b = f32::from(c0[2]) * 0.76 + f32::from(rk_fine[2]) * 0.15 + f32::from(rk_macro[2]) * 0.09;

    // Subtle macro tonal variation across broad castle courtyards so large decks never look tiled
    let tone = (if bright_keep { 1.07 } else { 0.94 }) * (0.88 + 0.24 * macro_n) * relief;
    r *= tone;
    g *= tone;
    b *= tone;

    // Subtle olive-grey weathered moss & damp grime in rare sheltered patches
    if stain_n < 0.28 {
        let moss = smoothstep(0.28, 0.08, stain_n) * 0.20;
        r = r * (1.0 - moss) + 66.0 * moss;
        g = g * (1.0 - moss) + 76.0 * moss;
        b = b * (1.0 - moss) + 56.0 * moss;
    }

    if bright_keep {
        [r * 1.00, g * 1.00, b * 1.01]
    } else {
        [r * 1.01, g * 1.00, b * 0.97]
    }
}

/// Realistic weathered dressed granite coping slab for raised battlement parapets, merlons & corner capstones.
/// Uses gradient normal-mapped natural rock & chiseled castle stone so battlements look like heavy cut stone.
#[inline]
fn sample_dressed_parapet_stone(tx: i32, ty: i32) -> [f32; 3] {
    let cs = art_pack::castle_stone();
    let rk = art_pack::rock();
    let ust = art_pack::ui_stone();

    let sx = (tx * 3) >> 2;
    let sy = (ty * 3) >> 2;
    let c0 = cs.sample_u8(sx + 47, sy + 29);
    let r0 = rk.sample_u8(tx, ty);
    let r_r = rk.sample_u8(tx + 1, ty);
    let r_d = rk.sample_u8(tx, ty + 1);
    let st = ust.sample_u8(tx + 53, ty + 19);

    let wx = tx as f32 * (1.0 / CELL_PX as f32);
    let wy = ty as f32 * (1.0 / CELL_PX as f32);
    let m = fbm2(wx * 1.05, wy * 1.05, 463);
    let pit = value_noise(wx * 8.2, wy * 8.2, 479);

    let lum0 = f32::from(r0[0]) * 0.30 + f32::from(r0[1]) * 0.59 + f32::from(r0[2]) * 0.11;
    let lum_r = f32::from(r_r[0]) * 0.30 + f32::from(r_r[1]) * 0.59 + f32::from(r_r[2]) * 0.11;
    let lum_d = f32::from(r_d[0]) * 0.30 + f32::from(r_d[1]) * 0.59 + f32::from(r_d[2]) * 0.11;
    let relief = (1.0 - ((lum_r - lum0) + (lum_d - lum0)) * 0.0052).clamp(0.80, 1.22);

    let r = f32::from(c0[0]) * 0.44 + f32::from(r0[0]) * 0.38 + f32::from(st[0]) * 0.18;
    let g = f32::from(c0[1]) * 0.44 + f32::from(r0[1]) * 0.38 + f32::from(st[1]) * 0.18;
    let b = f32::from(c0[2]) * 0.44 + f32::from(r0[2]) * 0.38 + f32::from(st[2]) * 0.18;

    let lum = (r * 0.30 + g * 0.59 + b * 0.11).max(1.0);
    let target = 152.0 * (0.86 + 0.24 * m) * (0.92 + 0.16 * pit) * relief;
    let s = target / lum;
    [r * s * 1.01, g * s * 1.00, b * s * 0.98]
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

/// Dark, rich, water-soaked wet mud & packed dark earth for moat-filling causeways (NEVER light dry squares!).
#[inline]
fn sample_muddy_fill_dirt(wx: f32, wy: f32, tx: i32, ty: i32, damp: f32) -> [f32; 3] {
    let ea = art_pack::earth().sample_u8(tx, ty);
    let ea2 = art_pack::earth().sample_u8((tx >> 1) + 59, (ty >> 1) + 103);
    let rk = art_pack::rock().sample_u8(tx * 2, ty * 2);
    let clump = fbm2(wx * 4.6, wy * 4.6, 673);
    let grit = value_noise(wx * 12.0 + 5.3, wy * 12.0 - 2.9, 683);

    // Subtle NW->SE clod relief across heaped wet mud
    let mound_dx = value_noise(wx * 4.6 + 0.07, wy * 4.6, 673) - clump;
    let mound_dy = value_noise(wx * 4.6, wy * 4.6 + 0.07, 673) - clump;
    let bump = (1.0 - (mound_dx + mound_dy) * 1.75).clamp(0.70, 1.30);

    let r0 = f32::from(ea[0]) * 0.62 + f32::from(ea2[0]) * 0.26 + f32::from(rk[0]) * 0.12;
    let g0 = f32::from(ea[1]) * 0.62 + f32::from(ea2[1]) * 0.26 + f32::from(rk[1]) * 0.12;
    let b0 = f32::from(ea[2]) * 0.62 + f32::from(ea2[2]) * 0.26 + f32::from(rk[2]) * 0.12;

    // Deep dark wet soaked mud/peat (40-55% darker than dry soil because it is dumped into a water moat!)
    let d = damp.clamp(0.0, 1.0);
    let wet_k = 0.62 - d * 0.24; // 0.62 in packed center -> 0.38 soaked dark mud along water!
    let k = bump * (0.82 + 0.28 * clump) * (0.90 + 0.18 * grit) * wet_k;
    let mut r = r0 * 0.94 * k;
    let mut g = g0 * 0.80 * k;
    let mut b = b0 * 0.64 * k;

    // Subtle cool wet-mud puddle sheen on sunlit clod crests right near the water line
    if d > 0.35 && bump > 1.08 && clump > 0.56 {
        let sheen = (bump - 1.08) * d * 0.65;
        r += 24.0 * sheen;
        g += 28.0 * sheen;
        b += 32.0 * sheen;
    }
    [r, g, b]
}

/// Evaluate seamless continuous wet-moat-dirt coverage across ALL tile borders (both completed
/// filled moat causeways AND active directional digging mounds), eliminating any square tile edges!
#[inline]
fn sample_moat_dirt_coverage(a: &SiegeAnalysis, cx: usize, cy: usize, wx: f32, wy: f32, warp_x: f32, warp_y: f32) -> f32 {
    // 1. Continuous two-pass smoothed filled-moat causeway field (domain-warped for organic shorelines)
    let f_base = sample_grid_f32(&a.filled_smooth, wx + warp_x * 0.58, wy + warp_y * 0.58);
    let edge_n = (fbm2(wx * 4.4 + 3.1, wy * 4.4 - 2.3, 661) - 0.5) * 0.22;
    let mut cov = smoothstep(0.14, 0.56, f_base + edge_n);

    // 2. Smooth directional wet-mud mound lobes from any actively-dug water cells in the 3x3 neighborhood
    //    so in-progress dirt spills organically away from the diggers across tile seams!
    let x0 = cx.saturating_sub(1);
    let x1 = (cx + 1).min(DIM - 1);
    let y0 = cy.saturating_sub(1);
    let y1 = (cy + 1).min(DIM - 1);
    for ny in y0..=y1 {
        for nx in x0..=x1 {
            let ni = ny * DIM + nx;
            let frac = a.moat_fill_frac[ni];
            if !a.water_raw[ni] || frac <= 0.01 {
                continue;
            }
            // Local coordinates relative to digging cell `(nx, ny)` in world cells (can extend outside [0,1]!)
            let rx = (wx + warp_x * 0.28) - nx as f32;
            let ry = (wy + warp_y * 0.28) - ny as f32;
            let (along, across) = match a.moat_fill_dir[ni] {
                0 => (1.0 - ry, rx - 0.5), // digger on South -> dirt grows Northward
                1 => (ry, rx - 0.5),       // digger on North -> dirt grows Southward
                2 => (1.0 - rx, ry - 0.5), // digger on East  -> dirt grows Westward
                _ => (rx, ry - 0.5),       // digger on West  -> dirt grows Eastward
            };
            // Smooth rounded teardrop heap anchored on the digger bank (`along = -0.15`) extending to `reach`
            let reach = 0.14 + frac * 0.94;
            let half_w = 0.44 + frac * 0.20;
            let crown = (1.0 - (across / half_w).powi(2)).max(0.0);
            if along > -0.35 && along < reach + 0.32 && across.abs() < half_w + 0.30 {
                // Soft elliptical SDF around the advancing dirt tongue
                let along_in = smoothstep(-0.32, 0.04, along)
                    * smoothstep(reach + 0.16 * crown + 0.18, reach - 0.16 + 0.12 * crown, along);
                let side_in = smoothstep(half_w + 0.24, half_w - 0.14, across.abs());
                let lobe = (along_in * side_in * (0.88 + 0.24 * edge_n)).clamp(0.0, 1.0);
                if lobe > cov {
                    cov = lobe;
                }
            }
        }
    }
    cov
}

/// Photorealistic shattered wooden castle gate wreckage pile (`art_pack::prop_gate_wreckage`),
/// varied per gate cell by deterministic mirror/rotation over a trampled threshold bed so destroyed
/// wooden doors look like an authentic pile of splintered oak timbers and snapped iron hinges!
fn sample_smashed_gate(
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
    // Ground beneath the shattered wood pile: ashlar/mud threshold on stone castles, trodden earth/grass on wood
    let mut base = if a.stone {
        let st = sample_ashlar_stone(tx, ty, false);
        let mud = sample_muddy_fill_dirt(wx, wy, tx, ty, 0.25);
        let m = smoothstep(0.24, 0.72, fbm2(wx * 3.6, wy * 3.6, 881));
        lerp_rgb(st, mud, 0.30 + m * 0.34)
    } else {
        let g = sample_field_grass_f32(wx, wy, tx, ty, true);
        let mud = sample_muddy_fill_dirt(wx, wy, tx, ty, 0.22);
        let lip = smoothstep(0.0, 14.0, ly as f32) * smoothstep(CELL_PX as f32, (CELL_PX - 14) as f32, ly as f32);
        lerp_rgb(g, mud, (0.38 + lip * 0.44).clamp(0.25, 0.84))
    };

    // Sample the photorealistic 128x128 shattered wooden gate wreckage sprite with per-cell
    // horizontal/vertical flip variation so adjacent broken gate tiles never look copy-pasted!
    let img = art_pack::prop_gate_wreckage();
    let h = hash_u32(cx as i32, cy as i32, 919);
    let flip_x = (h & 1) != 0;
    let flip_y = (h & 2) != 0;
    let rot90 = (h & 4) != 0;

    let sample_wreck = |fx: f32, fy: f32| -> [f32; 4] {
        // Map cell local [0..96] -> sprite [0..128] with slight overlap to fill doorway solidly
        let mut u = (fx / CELL_PX as f32).clamp(0.0, 0.999);
        let mut v = (fy / CELL_PX as f32).clamp(0.0, 0.999);
        if rot90 {
            std::mem::swap(&mut u, &mut v);
        }
        if flip_x {
            u = 0.999 - u;
        }
        if flip_y {
            v = 0.999 - v;
        }
        let sx = u * (img.width - 1) as f32;
        let sy = v * (img.height - 1) as f32;
        let x0 = sx.floor() as usize;
        let y0 = sy.floor() as usize;
        let x1 = (x0 + 1).min(img.width - 1);
        let y1 = (y0 + 1).min(img.height - 1);
        let tx_f = sx - x0 as f32;
        let ty_f = sy - y0 as f32;
        let at = |x: usize, y: usize| -> [f32; 4] {
            let i = (y * img.width + x) * 4;
            let al = f32::from(img.rgba[i + 3]) * (1.0 / 255.0);
            [
                f32::from(img.rgba[i]) * al,
                f32::from(img.rgba[i + 1]) * al,
                f32::from(img.rgba[i + 2]) * al,
                al,
            ]
        };
        let p00 = at(x0, y0);
        let p10 = at(x1, y0);
        let p01 = at(x0, y1);
        let p11 = at(x1, y1);
        let mut pm = [0.0f32; 4];
        for ch in 0..4 {
            let top = p00[ch] + (p10[ch] - p00[ch]) * tx_f;
            let bot = p01[ch] + (p11[ch] - p01[ch]) * tx_f;
            pm[ch] = top + (bot - top) * ty_f;
        }
        if pm[3] <= 0.01 {
            return [0.0; 4];
        }
        let inv = 1.0 / pm[3];
        [pm[0] * inv, pm[1] * inv, pm[2] * inv, pm[3].clamp(0.0, 1.0)]
    };

    // Grounded SE cast shadow beneath the shattered wood pile
    let sh_s = sample_wreck(lx as f32 - 5.0, ly as f32 - 5.0)[3];
    if sh_s > 0.05 {
        let k = 1.0 - sh_s * 0.42;
        base[0] *= k; base[1] *= k; base[2] *= k;
    }

    let fg = sample_wreck(lx as f32, ly as f32);
    if fg[3] > 0.01 {
        base = lerp_rgb(base, [fg[0], fg[1], fg[2]], fg[3]);
    }

    let sh = cast_shadow_at(a, wx, wy, 0);
    if sh > 0.01 {
        let k = 1.0 - sh;
        base[0] *= k; base[1] *= k; base[2] *= k;
    }
    base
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

    // 1. Destroyed / breached wooden or stone gate wreckage (splintered timbers & broken hinges!)
    if a.smashed_gate[i] {
        return sample_smashed_gate(a, cx, cy, lx, ly, wx, wy, tx, ty);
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
            // Wooden gatehouse towers & keep decks: draw outer timber parapet rail + round sharpened
            // corner posts ONLY along outer edges where `nh < h_self`, keeping the full 3x3 tower deck
            // open and passable right up to every edge!
            return apply_damage(sample_wood_tower_rim(tx, ty, lx, ly, nh, h_self), c.terrain, tx, ty);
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

    // 13. Unified Seamless Organic Water Moat + Dark Wet Shoveled Moat Mud (ZERO square dirt blocks!)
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
        let bank_rgb = [f32::from(ea[0]) * 0.70, f32::from(ea[1]) * 0.62, f32::from(ea[2]) * 0.48];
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

    // Continuous dark wet moat-fill mud blending seamlessly over BOTH banks and moat water!
    let dirt_cov = sample_moat_dirt_coverage(a, cx, cy, wx, wy, warp_x, warp_y);
    if dirt_cov > 0.015 {
        let damp = (smoothstep(0.16, 0.66, wf) * 0.75 + (1.0 - dirt_cov) * 0.50).clamp(0.0, 1.0);
        let mud = sample_muddy_fill_dirt(wx, wy, tx, ty, damp);
        if wf > 0.38 {
            // Murky brown silt plume diffusing into water right around the advancing dark wet mud!
            let silt = [48.0, 56.0, 52.0];
            let silt_t = smoothstep(0.015, 0.32, dirt_cov) * 0.72;
            let mud_t = smoothstep(0.22, 0.68, dirt_cov);
            let with_silt = lerp_rgb(rgb, silt, silt_t);
            rgb = lerp_rgb(with_silt, mud, mud_t);
        } else {
            // Soft organic muddy earth blending cleanly into dry bank grass
            let mud_t = smoothstep(0.05, 0.66, dirt_cov);
            rgb = lerp_rgb(rgb, mud, mud_t);
        }
    }

    let sh = cast_shadow_at(a, wx, wy, 0);
    if sh > 0.01 {
        let k = 1.0 - sh * if wf > 0.50 && dirt_cov < 0.45 { 0.65 } else { 1.0 };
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
    let is_collapsed_nb = |dx: i32, dy: i32| -> bool {
        let nx = cx as i32 + dx;
        let ny = cy as i32 + dy;
        if !(0..DIM as i32).contains(&nx) || !(0..DIM as i32).contains(&ny) {
            return false;
        }
        field.cells[ny as usize * DIM + nx as usize].surface == siege::SURFACE_COLLAPSED
    };

    let is_imp_same = |dx: i32, dy: i32| -> bool {
        let nx = cx as i32 + dx;
        let ny = cy as i32 + dy;
        if !(0..DIM as i32).contains(&nx) || !(0..DIM as i32).contains(&ny) {
            return false;
        }
        let nc = field.cells[ny as usize * DIM + nx as usize];
        // A neighbor that collapsed into rubble was originally part of this wall — keep wall identity!
        nc.surface == siege::SURFACE_COLLAPSED
            || (nc.elevation == field.cells[cy * DIM + cx].elevation && nc.flags & flag::IMPASSABLE != 0)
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
    // Never treat a catapult-collapsed breach neighbor as an original exterior drop-off,
    // preventing surviving straight wall segments from morphing into fake corner pieces!
    let ext_thresh = h_self.saturating_sub(1);
    let drop_n = nh(0, -1) < ext_thresh && !is_collapsed_nb(0, -1);
    let drop_s = nh(0, 1) < ext_thresh && !is_collapsed_nb(0, 1);
    let drop_w = nh(-1, 0) < ext_thresh && !is_collapsed_nb(-1, 0);
    let drop_e = nh(1, 0) < ext_thresh && !is_collapsed_nb(1, 0);

    // Jagged torn fracture face right along any edge adjoining a catapult breach!
    let breach_n = is_collapsed_nb(0, -1);
    let breach_s = is_collapsed_nb(0, 1);
    let breach_w = is_collapsed_nb(-1, 0);
    let breach_e = is_collapsed_nb(1, 0);
    if breach_n || breach_s || breach_w || breach_e {
        let wx = tx as f32 * (1.0 / CELL_PX as f32);
        let wy = ty as f32 * (1.0 / CELL_PX as f32);
        let jag = (fbm2(wx * 11.0, wy * 11.0, 863) * 14.0) as usize;
        let on_torn_edge = (breach_n && ly < 4 + jag)
            || (breach_s && ly >= CELL_PX.saturating_sub(4 + jag))
            || (breach_w && lx < 4 + jag)
            || (breach_e && lx >= CELL_PX.saturating_sub(4 + jag));
        if on_torn_edge {
            let mut rub = sample_rubble(tx, ty, wx, wy);
            rub[0] *= 0.86; rub[1] *= 0.86; rub[2] *= 0.85;
            return rub;
        }
    }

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

/// Disorganized, haphazardly stacked pile of shattered square & rectangular dressed ashlar castle
/// masonry blocks lying at chaotic angles over crushed limestone mortar & dark shadowed crevices!
#[inline]
fn sample_rubble(tx: i32, ty: i32, wx: f32, wy: f32) -> [f32; 3] {
    let rk = art_pack::rock().sample_u8(tx, ty);
    let ea = art_pack::earth().sample_u8(tx + 23, ty + 41);
    let grit = value_noise(wx * 18.0 + 2.3, wy * 18.0 - 4.1, 853);
    let fine = value_noise(wx * 36.0 - 1.1, wy * 36.0 + 3.7, 863);

    // Base bed: dark shadowed rubble voids, pulverized pale lime mortar dust & tiny stone chips
    let bed_l = (0.44 + 0.36 * grit + 0.14 * fine).clamp(0.32, 0.96);
    let mut rgb = [
        (f32::from(rk[0]) * 0.42 + f32::from(ea[0]) * 0.28 + 26.0) * bed_l,
        (f32::from(rk[1]) * 0.42 + f32::from(ea[1]) * 0.26 + 24.0) * bed_l,
        (f32::from(rk[2]) * 0.40 + f32::from(ea[2]) * 0.22 + 21.0) * bed_l,
    ];

    // 3 overlapping layers of haphazardly tumbled broken square/rectangular ashlar blocks
    // (bottom buried slabs -> middle stacked broken stones -> top tilted chunks casting shadows!)
    for layer in 0..3i32 {
        let (scale, seed_base, l_mul, sh_off) = match layer {
            0 => (3.15f32, 907u32, 0.78f32, 0.08f32),
            1 => (3.85f32, 941u32, 0.96f32, 0.11f32),
            _ => (4.90f32, 977u32, 1.12f32, 0.14f32),
        };
        let sx = wx * scale + layer as f32 * 1.73;
        let sy = wy * scale - layer as f32 * 2.41;
        let gx = sx.floor() as i32;
        let gy = sy.floor() as i32;

        let mut hit_shadow = false;
        let mut best_block: Option<(u32, [f32; 3])> = None;

        for dy in -1..=1 {
            for dx in -1..=1 {
                let cx = gx + dx;
                let cy = gy + dy;
                let h = hash_u32(cx, cy, seed_base);
                // Sparse higher layers so blocks pile haphazardly with dark gaps & overlapping stacks!
                let present = match layer {
                    0 => (h & 7) != 0,
                    1 => (h & 3) != 0,
                    _ => (h & 7) < 4,
                };
                if !present {
                    continue;
                }
                let px = cx as f32 + 0.12 + hash_f32(cx, cy, seed_base + 1) * 0.76;
                let py = cy as f32 + 0.12 + hash_f32(cx + 11, cy + 5, seed_base + 2) * 0.76;
                let ang = hash_f32(cx + 3, cy + 17, seed_base + 3) * std::f32::consts::TAU;
                let (sa, ca) = ang.sin_cos();

                // Dressed ashlar stone block proportions: rectangular & square blocks, some snapped in half!
                let hw = 0.24 + hash_f32(cx + 7, cy + 19, seed_base + 4) * 0.26;
                let hh = 0.20 + hash_f32(cx + 13, cy + 29, seed_base + 5) * 0.20;
                // Jagged broken-corner shear plane on one end of each stone block
                let shear_on = (h >> 4) & 3;
                let shear_amt = 0.14 + hash_f32(cx + 23, cy + 31, seed_base + 6) * 0.24;

                let test_block = |qx: f32, qy: f32| -> Option<(f32, f32, f32)> {
                    let rx = qx - px;
                    let ry = qy - py;
                    let lx = rx * ca + ry * sa;
                    let ly = -rx * sa + ry * ca;
                    // Subtle rough chisel irregularity along the broken block face
                    let chip = (value_noise(lx * 14.0 + cx as f32, ly * 14.0 + cy as f32, seed_base + 9) - 0.5) * 0.045;
                    let dx_e = hw + chip - lx.abs();
                    let dy_e = hh + chip - ly.abs();
                    if dx_e <= 0.0 || dy_e <= 0.0 {
                        return None;
                    }
                    // Jagged diagonal crack shearing off a broken corner/half of the square block
                    let diag = match shear_on {
                        0 => (hw + hh - shear_amt) - (lx + ly),
                        1 => (hw + hh - shear_amt) - (-lx + ly),
                        2 => (hw + hh - shear_amt) - (lx - ly),
                        _ => 1.0,
                    };
                    if diag <= 0.0 {
                        return None;
                    }
                    let edge = dx_e.min(dy_e).min(diag);
                    Some((lx / hw, ly / hh, edge))
                };

                // Check SE drop shadow cast by this stacked block onto lower blocks/bed
                if test_block(sx - sh_off, sy - sh_off).is_some() {
                    hit_shadow = true;
                }

                if let Some((ux, uy, edge)) = test_block(sx, sy) {
                    // 3D tilted flat-top ashlar stone shading + crisp sunlit NW bevel / dark SE side face!
                    let tilt_x = (hash_f32(cx + 2, cy + 4, seed_base + 11) - 0.5) * 0.45;
                    let tilt_y = (hash_f32(cx + 6, cy + 8, seed_base + 12) - 0.5) * 0.45;
                    let world_nx = (ux * ca - uy * sa) * 0.35 + tilt_x;
                    let world_ny = (ux * sa + uy * ca) * 0.35 + tilt_y;
                    let mut bevel = (0.96 - (world_nx + world_ny) * 0.55).clamp(0.56, 1.28);
                    // Crisp dark chiseled shadow edge along the broken perimeter
                    if edge < 0.045 {
                        bevel *= 0.62 + 0.38 * (edge / 0.045);
                    }
                    // Subtle internal hairline fracture crack across some broken blocks
                    let crack = ((ux * 2.7 + uy * 1.9 + tilt_x * 4.0).abs() - 0.35).abs();
                    if (h & 16) != 0 && crack < 0.04 {
                        bevel *= 0.68;
                    }

                    let tone = 0.78 + 0.34 * ((h >> 8 & 255) as f32 / 255.0);
                    let warm = (((h >> 16 & 255) as f32 / 255.0) - 0.5) * 16.0;
                    let stone_l = (f32::from(rk[0]) * 0.36 + f32::from(rk[1]) * 0.48 + f32::from(rk[2]) * 0.16)
                        * (0.76 + 0.30 * grit + 0.10 * fine);
                    let col = [
                        (stone_l * 1.03 + 26.0 + warm) * tone * bevel * l_mul,
                        (stone_l * 1.00 + 24.0 + warm * 0.65) * tone * bevel * l_mul,
                        (stone_l * 0.96 + 20.0 - warm * 0.35) * tone * bevel * l_mul,
                    ];
                    if best_block.is_none_or(|(bh, _)| h > bh) {
                        best_block = Some((h, col));
                    }
                }
            }
        }

        if let Some((_, col)) = best_block {
            rgb = col;
        } else if hit_shadow {
            rgb[0] *= 0.52;
            rgb[1] *= 0.52;
            rgb[2] *= 0.54;
        }
    }

    rgb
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

/// Fast, zero-lag 90° top-down burning oil overlay with a glossy black spilled-oil pool perimeter!
/// Evaluated at 1x logical resolution (`32px/cell`, 9x fewer pixels -> <0.25 ms/frame) and expanded
/// smoothly to 3x detail. Flames churn & bloom strictly overhead toward the viewer (NO sideways drift).
fn draw_burning_oil_overlay(
    canvas: &mut Canvas,
    a: &SiegeAnalysis,
    cam: Camera,
    tick: u32,
) {
    let x_min = cam.x;
    let x_max = (cam.x + VIEW_COLS).min(DIM);
    let y_min = cam.y;
    let y_max = (cam.y + VIEW_ROWS).min(DIM);

    let mut bx0 = x_max;
    let mut bx1 = x_min;
    let mut by0 = y_max;
    let mut by1 = y_min;
    for cy in y_min..y_max {
        for cx in x_min..x_max {
            if a.burn_smooth[cy * DIM + cx] > 0.04 {
                bx0 = bx0.min(cx);
                bx1 = bx1.max(cx + 1);
                by0 = by0.min(cy);
                by1 = by1.max(cy + 1);
            }
        }
    }
    if bx0 >= bx1 || by0 >= by1 {
        return;
    }

    let gx0 = bx0.saturating_sub(1).max(x_min);
    let gx1 = (bx1 + 1).min(x_max);
    let gy0 = by0.saturating_sub(1).max(y_min);
    let gy1 = (by1 + 1).min(y_max);

    // Evaluate at 1x logical resolution (`TILE = 32 px/cell`), 9x faster than 3x physical!
    let lw = (gx1 - gx0) * TILE as usize;
    let lh = (gy1 - gy0) * TILE as usize;
    let pw = lw * SCALE;
    let ph = lh * SCALE;
    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };

    let inv_tile = 1.0 / TILE as f32;
    let t = tick as f32 * 0.14;
    let (st1, ct1) = t.sin_cos();
    let (st2, ct2) = (t * 1.7 + 1.3).sin_cos();

    let mut lo = vec![[0u8; 4]; lw * lh];
    for ly in 0..lh {
        let wy = gy0 as f32 + (ly as f32 + 0.5) * inv_tile;
        let lrow = ly * lw;
        for lx in 0..lw {
            let wx = gx0 as f32 + (lx as f32 + 0.5) * inv_tile;

            // Organic spilled-oil pool boundary (static irregular splatter shape, zero sideways drift!)
            let shape_n = (value_noise(wx * 2.6 + 3.1, wy * 2.6 - 4.7, 953) - 0.5) * 0.34;
            let cov = sample_grid_f32(&a.burn_smooth, wx, wy) + shape_n * 0.35;
            if cov < 0.06 {
                continue;
            }

            // 1. Glossy BLACK spilled-oil pool perimeter extending cleanly beyond the flames!
            let oil_pool = smoothstep(0.06, 0.24, cov);
            let oil_sheen = value_noise(wx * 5.0 + ct1 * 0.18, wy * 5.0 + st1 * 0.18, 967);
            let oil_a = oil_pool * (0.68 + 0.14 * oil_sheen);
            let mut r = (10.0 + 14.0 * oil_sheen) * oil_a;
            let mut g = (8.0 + 10.0 * oil_sheen) * oil_a;
            let mut b = (10.0 + 10.0 * oil_sheen) * oil_a;
            let mut a_tot = oil_a;

            // 2. Pure 90° top-down overhead churning oil flames (inside the black spilled-oil rim!)
            //    Swirls & pulses in-place radially toward the viewer instead of drifting north!
            let flame_zone = smoothstep(0.22, 0.52, cov);
            if flame_zone > 0.01 {
                let n1 = value_noise(wx * 3.8 + ct1 * 0.45, wy * 3.8 + st1 * 0.45, 977);
                let n2 = value_noise(wx * 7.2 - ct2 * 0.55, wy * 7.2 + st2 * 0.55, 983);
                let pulse = 0.5 + 0.5 * ((wx * 4.5 + wy * 3.7).sin() * ct2 + (wx * 3.1 - wy * 5.2).cos() * st1);
                let turb = (n1 * 0.48 + n2 * 0.34 + pulse * 0.18).clamp(0.0, 1.0);
                let flame = (turb * 1.24 * flame_zone - 0.16).clamp(0.0, 1.0);

                if flame > 0.04 {
                    let (fr, fg, fb, fa) = if flame > 0.64 {
                        let u = ((flame - 0.64) / 0.36).clamp(0.0, 1.0);
                        (255.0, 186.0 + 60.0 * u, 54.0 + 116.0 * u, (0.64 + 0.22 * u) * flame_zone)
                    } else if flame > 0.28 {
                        let u = ((flame - 0.28) / 0.36).clamp(0.0, 1.0);
                        (212.0 + 42.0 * u, 62.0 + 118.0 * u, 10.0 + 38.0 * u, (0.36 + 0.30 * u) * flame_zone)
                    } else {
                        let u = (flame / 0.28).clamp(0.0, 1.0);
                        (142.0 * u + 36.0, 26.0 * u + 10.0, 8.0, (0.14 + 0.22 * u) * flame_zone)
                    };
                    let inv_f = 1.0 - fa;
                    r = fr * fa + r * inv_f;
                    g = fg * fa + g * inv_f;
                    b = fb * fa + b * inv_f;
                    a_tot = (fa + a_tot * inv_f).clamp(0.0, 0.88);
                }
            }

            lo[lrow + lx] = [
                r.clamp(0.0, 255.0) as u8,
                g.clamp(0.0, 255.0) as u8,
                b.clamp(0.0, 255.0) as u8,
                (a_tot * 255.0).clamp(0.0, 255.0) as u8,
            ];
        }
    }

    // Fast 3x bilinear expansion into the physical detail pixmap (smooth anti-aliased edges, <0.1 ms!)
    let data = pix.data_mut();
    for ly in 0..lh {
        let ly1 = (ly + 1).min(lh - 1);
        for sy in 0..SCALE {
            let fy = sy as u16; // 0, 1, 2 out of 3
            let ify = 3 - fy;
            let dst_row = (ly * SCALE + sy) * pw;
            for lx in 0..lw {
                let c00 = lo[ly * lw + lx];
                let c10 = lo[ly * lw + (lx + 1).min(lw - 1)];
                let c01 = lo[ly1 * lw + lx];
                let c11 = lo[ly1 * lw + (lx + 1).min(lw - 1)];
                if (c00[3] | c10[3] | c01[3] | c11[3]) == 0 {
                    continue;
                }
                for sx in 0..SCALE {
                    let fx = sx as u16;
                    let ifx = 3 - fx;
                    let w00 = ifx * ify;
                    let w10 = fx * ify;
                    let w01 = ifx * fy;
                    let w11 = fx * fy;
                    let idx = (dst_row + lx * SCALE + sx) * 4;
                    for ch in 0..4 {
                        let v = (u16::from(c00[ch]) * w00
                            + u16::from(c10[ch]) * w10
                            + u16::from(c01[ch]) * w01
                            + u16::from(c11[ch]) * w11)
                            / 9;
                        data[idx + ch] = v as u8;
                    }
                }
            }
        }
    }

    let ox = ORIGIN_X + ((gx0 - cam.x) as i32) * TILE;
    let oy = ORIGIN_Y + ((gy0 - cam.y) as i32) * TILE;
    canvas.blit_detail(pix.data(), pw, ox, oy, FIELD_CLIP);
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
                (4, 12, 9, "closeup_4_royal_nw_dome_moat_rampart"),
                (4, 32, 20, "closeup_4_royal_inner_citadel_north_door"),
                (4, 32, 43, "closeup_4_royal_barbican_domes_drawbridge"),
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
            // Closeup 5: Royal Castle haphazard broken ashlar block rubble, flush moat & wet mud,
            // black-rimmed top-down burning oil pool, and progressive wall damage!
            {
                let sheet = sheets.get(4).unwrap();
                let mut fld = l2_sim::castle::build(4, sheet);
                let mut st = SiegeState::default();
                st.is_siege = true;
                st.castle_level = 4;
                CACHE.with(|slot| *slot.borrow_mut() = None);
                let cam = Camera::clamped(23, 43);
                let _ = render_to_buf(&fld, &st, cam, Ground::Stone, Colour::Red, 1);

                // Seamless wet moat fill + progressive directional digging mounds on the flush moat (`y = 48..=53`)
                for y in 48..=53usize {
                    for x in 24..=30usize {
                        let idx = y * DIM + x;
                        if fld.cells[idx].surface == siege::SURFACE_WATER {
                            if x <= 26 && y >= 50 {
                                siege::fill_moat_cell(&mut fld, &mut st, idx);
                            } else if y == 49 && x <= 26 {
                                fld.cells[idx].terrain = id::WATER + 6;
                            } else if x == 27 && y >= 50 {
                                fld.cells[idx].terrain = id::WATER + 8;
                            }
                        }
                    }
                }
                // Progressive catapult damage + 2x2 collapsed haphazard ashlar block rubble breach along south wall
                for (dx, dmg) in [(0usize, 4u8), (1, 10), (2, 14)] {
                    for ry in 45..=47usize {
                        let idx = ry * DIM + (24 + dx);
                        if fld.cells[idx].elevation >= 2 {
                            fld.cells[idx].terrain = id::OPEN + dmg;
                        }
                    }
                }
                for ry in 46..=47usize {
                    for rx in 27..=28usize {
                        siege::collapse_wall(&mut fld, &mut st, ry * DIM + rx);
                    }
                }

                // Top-down burning oil pool with black spilled-oil perimeter over grass & courtyard!
                for &(bx, by) in &[(25usize, 54usize), (26, 54), (27, 54), (25, 55), (26, 55), (27, 55)] {
                    fld.cells[by * DIM + bx].surface = fire::SURFACE_BURNING;
                }

                let rgb = render_to_buf(&fld, &st, cam, Ground::Stone, Colour::Red, 18);
                let mut out = format!("P6\n{VIEW_PW} {VIEW_PH}\n255\n").into_bytes();
                out.extend_from_slice(&rgb);
                std::fs::write(std::path::PathBuf::from(&dir).join("closeup_5_royal_moat_damage_oil.ppm"), out).unwrap();
            }
            // Closeup 6: Motte & Bailey open 3x3 gatehouse towers + full-tile uniform gate wreckage!
            {
                let sheet = sheets.get(1).unwrap();
                let mut fld = l2_sim::castle::build(1, sheet);
                let mut st = SiegeState::default();
                st.is_siege = true;
                st.castle_level = 1;
                CACHE.with(|slot| *slot.borrow_mut() = None);
                let cam = Camera::clamped(30, 50);
                let _ = render_to_buf(&fld, &st, cam, Ground::Wood, Colour::Blue, 1);
                siege::smash_walls(&mut fld, 37, 59, 4);
                st.gate_breached = true;
                let rgb = render_to_buf(&fld, &st, cam, Ground::Wood, Colour::Blue, 12);
                let mut out = format!("P6\n{VIEW_PW} {VIEW_PH}\n255\n").into_bytes();
                out.extend_from_slice(&rgb);
                std::fs::write(std::path::PathBuf::from(&dir).join("closeup_6_motte_towers_gate_wreckage.ppm"), out).unwrap();
            }
            // Closeup 7: Dying fall-over & lie-flat sequence + centered catapult debris explosion!
            {
                use l2_sim::Troop;
                let mut canvas = Canvas::new(640, 480);
                canvas.enable_detail();
                let pal = l2_formats::Palette::from_bytes(&[0u8; 768]).unwrap();
                let grass_rgb = [76u8, 108, 52];
                let w = 640 * SCALE;
                let h = 480 * SCALE;
                let mut bg = vec![0u8; w * h * 4];
                for px in bg.chunks_exact_mut(4) {
                    px[0] = grass_rgb[0]; px[1] = grass_rgb[1]; px[2] = grass_rgb[2]; px[3] = 255;
                }
                let full_clip = l2_view::Clip { x0: 0, y0: 0, x1: 640, y1: 480 };
                canvas.blit_detail_opaque(&bg, w, 0, 0, full_clip);
                let troops = [
                    Troop::Peasants, Troop::Archers, Troop::Crossbowmen,
                    Troop::Pikemen, Troop::Macemen, Troop::Swordsmen,
                ];
                for (r, &tr) in troops.iter().enumerate() {
                    for phase in 0..6u8 {
                        crate::original::figures_detail::draw_dying_preview(
                            &mut canvas,
                            tr,
                            Colour::Red,
                            2,
                            phase,
                            (64 + phase as i32 * 76, 60 + r as i32 * 70),
                            full_clip,
                        );
                    }
                }
                // Right column: Instant stone & wood shattering shrapnel bursts (DEBRIS_TTL=120 -> elapsed 4, 18)
                for (idx, (ttl, is_wood)) in [(116i16, false), (102, false), (116, true), (102, true)].into_iter().enumerate() {
                    let pic = crate::original::missiles_detail::render_debris_preview(ttl, 42 + idx as i32 * 7, is_wood);
                    canvas.blit_detail(
                        pic.data(),
                        pic.width() as usize,
                        540,
                        48 + idx as i32 * 96,
                        full_clip,
                    );
                }
                let mut rgba = vec![0u8; w * h * 4];
                canvas.to_rgba_at(&pal, SCALE, &mut rgba);
                let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
                out.reserve(w * h * 3);
                for px in rgba.chunks_exact(4) {
                    out.extend_from_slice(&px[..3]);
                }
                std::fs::write(std::path::PathBuf::from(&dir).join("closeup_7_dying_and_debris.ppm"), out).unwrap();
            }
            // Closeup 8: Upright cheek-drawn archers (N/E/S/W + draw phases), melee soldiers with fixed elbows
            // & zero directional brightness pop, animated trebuchet throw + pointed iron ram + rolling boulder!
            {
                use l2_sim::Troop;
                let mut canvas = Canvas::new(640, 480);
                canvas.enable_detail();
                let pal = l2_formats::Palette::from_bytes(&[0u8; 768]).unwrap();
                let w = 640 * SCALE;
                let h = 480 * SCALE;
                let mut bg = vec![0u8; w * h * 4];
                for px in bg.chunks_exact_mut(4) {
                    px[0] = 74; px[1] = 104; px[2] = 52; px[3] = 255;
                }
                let full_clip = l2_view::Clip { x0: 0, y0: 0, x1: 640, y1: 480 };
                canvas.blit_detail_opaque(&bg, w, 0, 0, full_clip);

                // Row 0: Archer shooting upright drawn to cheek across 6 phases (facing East) + N/S/W full draw
                for phase in 0..6u8 {
                    crate::original::figures_detail::draw_action_preview(
                        &mut canvas, Troop::Archers, Colour::Red, 2, 3, phase,
                        (48 + phase as i32 * 64, 62), full_clip,
                    );
                }
                for (j, &f) in [0u8, 4, 6].iter().enumerate() {
                    crate::original::figures_detail::draw_action_preview(
                        &mut canvas, Troop::Archers, Colour::Blue, f, 3, 3,
                        (446 + j as i32 * 64, 62), full_clip,
                    );
                }
                // Row 1: Swordsmen, Macemen, Pikemen, Crossbowmen, Knights fighting N/E/S/W (no backwards elbows, no dark/light pop!)
                let melee_row: &[(Troop, u8, u8, u8)] = &[
                    (Troop::Swordsmen, 0, 2, 1),
                    (Troop::Swordsmen, 2, 2, 3),
                    (Troop::Swordsmen, 4, 2, 3),
                    (Troop::Macemen, 0, 2, 2),
                    (Troop::Macemen, 2, 2, 3),
                    (Troop::Pikemen, 4, 2, 3),
                    (Troop::Crossbowmen, 4, 3, 3),
                    (Troop::Knights, 2, 2, 3),
                    (Troop::Peasants, 0, 2, 3),
                ];
                for (j, &(tr, f, m, s)) in melee_row.iter().enumerate() {
                    crate::original::figures_detail::draw_action_preview(
                        &mut canvas, tr, if j % 2 == 0 { Colour::Red } else { Colour::Blue }, f, m, s,
                        (48 + j as i32 * 66, 146), full_clip,
                    );
                }
                // Row 2: Animated Counterweight Trebuchet throwing sequence (all 6 firing phases!)
                for phase in 0..6u8 {
                    crate::original::figures_detail::draw_action_preview(
                        &mut canvas, Troop::Catapults, Colour::Red, 0, 3, phase,
                        (64 + phase as i32 * 96, 266), full_clip,
                    );
                }
                // Row 3: Pointed iron-tipped sliding Battering Ram (pull back -> slam forward) + rolling granite boulder frames!
                for phase in 0..4u8 {
                    crate::original::figures_detail::draw_action_preview(
                        &mut canvas, Troop::BatteringRams, Colour::Blue, 0, 2, phase,
                        (64 + phase as i32 * 96, 404), full_clip,
                    );
                }
                for j in 0..4i16 {
                    let bpic = crate::original::missiles_detail::render_boulder_preview(
                        [0.15, 0.72, 1.0, 0.45][j as usize],
                        j * 5,
                    );
                    canvas.blit_detail(
                        bpic.data(),
                        bpic.width() as usize,
                        428 + j as i32 * 48,
                        364,
                        full_clip,
                    );
                }
                let mut rgba = vec![0u8; w * h * 4];
                canvas.to_rgba_at(&pal, SCALE, &mut rgba);
                let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
                out.reserve(w * h * 3);
                for px in rgba.chunks_exact(4) {
                    out.extend_from_slice(&px[..3]);
                }
                std::fs::write(std::path::PathBuf::from(&dir).join("closeup_8_soldiers_trebuchet_ram_boulder.ppm"), out).unwrap();
            }
        }
    }

    #[test]
    fn royal_castle_gate_blocks_foot_attackers_and_has_intact_barbican_columns() {
        let bytes = crate::original::data_sheets::asset("stnfield.pl8").unwrap();
        let sheets = l2_sim::CastleSheets::parse(&bytes).unwrap();
        let sheet = sheets.get(4).unwrap();
        let fld = l2_sim::castle::build(4, sheet);

        // Verify the previously-missing right barbican stone column (x0=11+32=43, y0=5+48=53) is solid!
        let col_cell = fld.at(43, 53);
        assert_eq!(col_cell.elevation, 4, "right barbican column must be elevated masonry");
        assert!(col_cell.impassable(), "right barbican column must close the wall gap");

        // Verify Royal Castle drawbridge gate is horizontally centered at x=38..=41 (mean 39.5)
        let db_xs: Vec<usize> = fld
            .cells
            .iter()
            .enumerate()
            .filter(|(_, c)| c.flags & siege::FLAG_DRAWBRIDGE != 0)
            .map(|(i, _)| i % DIM)
            .collect();
        assert_eq!(db_xs, vec![38, 39, 40, 41], "Royal Castle gate should be centered on map");

        // Verify an attacking swordsman ordered straight through the raised drawbridge is BLOCKED!
        let mut runner = l2_sim::BattleRunner::deploy_siege(
            fld,
            7,
            l2_sim::Muster { troops: &[(l2_sim::Troop::Swordsmen, 1)], owner: 1, human: false, mercenaries: None },
            l2_sim::Muster { troops: &[(l2_sim::Troop::Swordsmen, 1)], owner: 2, human: true, mercenaries: None },
            4,
        );
        let atk = runner.fighters.iter().position(|f| f.side == l2_sim::SIDE_B).unwrap();
        // Place attacker directly south of the raised drawbridge (`y = 52`, gate at `y = 51`)
        runner.fighters[atk].x = 39;
        runner.fighters[atk].y = 52;
        runner.fighters[atk].target = (39, 49);
        for _ in 0..80 {
            runner.step();
        }
        assert!(
            runner.fighters[atk].y >= 52,
            "foot attacker walked through intact Royal Castle drawbridge to y={}!",
            runner.fighters[atk].y
        );
    }

    #[test]
    fn motte_and_bailey_gatehouse_towers_are_passable_to_outer_edges() {
        let bytes = crate::original::data_sheets::asset("stnfield.pl8").unwrap();
        let sheets = l2_sim::CastleSheets::parse(&bytes).unwrap();
        let fld = l2_sim::castle::build(1, sheets.get(1).unwrap());
        // Motte & Bailey outer flanking gatehouse towers (each 3x3 at x=33..=35 and x=40..=42, y=59..=61)
        for &(tx0, ty0) in &[(33usize, 59usize), (40usize, 59usize)] {
            for dy in 0..3 {
                for dx in 0..3 {
                    let c = fld.at(tx0 + dx, ty0 + dy);
                    assert_eq!(c.elevation, 4, "tower cell ({},{}) should be high deck", tx0 + dx, ty0 + dy);
                    assert!(!c.impassable(), "tower cell ({},{}) must be passable so defenders reach the edge", tx0 + dx, ty0 + dy);
                }
            }
        }
    }

    #[test]
    fn royal_castle_attackers_deploy_along_bottom_edge_out_of_archer_range() {
        let bytes = crate::original::data_sheets::asset("stnfield.pl8").unwrap();
        let sheets = l2_sim::CastleSheets::parse(&bytes).unwrap();
        let fld = l2_sim::castle::build(4, sheet_4(&sheets));
        for (slot, &(x, y)) in fld.deploy_side4.iter().enumerate() {
            assert!(
                y >= 74,
                "Royal Castle attacker deploy slot {slot} at ({x},{y}) must start along the bottom edge (y >= 74)"
            );
        }
    }

    fn sheet_4(sheets: &l2_sim::CastleSheets) -> &l2_sim::CastleSheet {
        sheets.get(4).unwrap()
    }

    #[test]
    fn royal_castle_tactical_ai_avoids_tall_towers_clears_ram_from_gate_and_pushes_archers_in() {
        let bytes = crate::original::data_sheets::asset("stnfield.pl8").unwrap();
        let sheets = l2_sim::CastleSheets::parse(&bytes).unwrap();
        let fld = l2_sim::castle::build(4, sheets.get(4).unwrap());

        // Verify Royal Castle architectural layout invariants:
        // 1) No stairs directly inside the outer barbican gatehouse (`y = 48, x = 36..=43`):
        //    only solid flanking masonry (`impassable()`) and flat bailey floor (`elevation == 0`).
        for x in 36..=43usize {
            let c = fld.at(x, 48);
            assert!(
                c.impassable() || c.elevation == 0,
                "Royal Castle outer barbican gatehouse ({x}, 48) must NOT have stairs (elev={}, impassable={})!",
                c.elevation,
                c.impassable()
            );
        }
        // 2) Moat is 100% FLUSH against the outer south curtain wall (`y = 48` right below `y = 47` wall).
        for x in 24..=29usize {
            assert_eq!(
                fld.at(x, 48).surface,
                l2_sim::siege::SURFACE_WATER,
                "Royal Castle moat must sit flush against south outer wall at ({x}, 48)!"
            );
        }
        // 3) Inner citadel door (`y = 21`) & stairs (`y = 22`) are on the NORTH side opposite the
        //    SOUTH Keep flag (`y = 33`), while the south inner citadel wall (`y = 34`) is sealed solid!
        let keep_idx = fld
            .cells
            .iter()
            .position(|c| c.flags & l2_sim::siege::FLAG_KEEP != 0)
            .expect("Keep flag");
        let keep_y = keep_idx / DIM;
        assert_eq!(keep_y, 33, "Royal Castle Keep flag should be on the south side of inner citadel");
        assert!(
            (38..=41).all(|x| !fld.at(x, 22).impassable() && fld.at(x, 22).elevation > 0),
            "Royal Castle inner citadel north stairs (`y = 22`) must be passable elevated stairs"
        );
        assert!(
            (38..=41).all(|x| fld.at(x, 34).impassable()),
            "Royal Castle inner citadel south wall (`y = 34`) must be sealed solid opposite the north door"
        );

        let att = l2_sim::Muster {
            troops: &[
                (l2_sim::Troop::Peasants, 32),
                (l2_sim::Troop::Swordsmen, 40),
                (l2_sim::Troop::Archers, 32),
                (l2_sim::Troop::Knights, 16),
                (l2_sim::Troop::Catapults, 4),
                (l2_sim::Troop::BatteringRams, 2),
            ],
            owner: 1,
            human: false,
            mercenaries: None,
        };
        let def = l2_sim::Muster {
            troops: &[
                (l2_sim::Troop::Archers, 24),
                (l2_sim::Troop::Swordsmen, 24),
            ],
            owner: 2,
            human: true,
            mercenaries: None,
        };
        let mut r = l2_sim::BattleRunner::deploy_in_session(
            fld,
            None,
            42,
            att,
            def,
            Some(4),
            l2_sim::Session::default(),
        );
        assert!(r.tactical_ai, "deploy_in_session must enable tactical AI");

        // Phase A: Run 1200 ticks on intact Royal Castle and verify ZERO trebuchet rocks hit tall `elevation >= 4` towers!
        let mut tall_tower_hits = 0usize;
        let mut low_wall_hits = 0usize;
        for _ in 0..1200 {
            r.step();
            for slot in 1..=l2_sim::missile::MAX_MISSILES {
                let m = r.missiles.get(slot);
                if m.is_live() && m.class == l2_sim::missile::CLASS_DEBRIS && m.ttl == l2_sim::missile::DEBRIS_TTL - 1 {
                    let cx = (m.cell_x as usize).min(DIM - 1);
                    let cy = (m.cell_y as usize).min(DIM - 1);
                    let elev = r.field.at(cx, cy).elevation;
                    if elev >= 4 {
                        tall_tower_hits += 1;
                    } else {
                        low_wall_hits += 1;
                    }
                }
            }
        }
        eprintln!(
            "[ROYAL CASTLE PHASE A] tall_tower_hits={tall_tower_hits}, low_wall_hits={low_wall_hits}, moat_filled={}",
            r.siege.moat_filled
        );
        assert_eq!(
            tall_tower_hits, 0,
            "AI trebuchets must NEVER waste rocks shooting unbreakable tall elevation>=4 barbican/corner towers!"
        );

        // Phase B: Simulate dry causeway + smashed Royal Castle gate (`y = 51, x = 38..=41`) with a Ram
        // sitting right inside the gatehouse (`(39, 51)`), and verify:
        //   1) The Battering Ram IMMEDIATELY pulls BACK out of the doorway (`y >= 54`) instead of corking it!
        //   2) Attacking Archers & Infantry march THROUGH the open gate into the courtyard (`y <= 50`)!
        for y in 52..=60usize {
            for x in 36..=43usize {
                if r.field.cells[y * DIM + x].surface == l2_sim::siege::SURFACE_WATER {
                    l2_sim::siege::fill_moat_cell(&mut r.field, &mut r.siege, y * DIM + x);
                }
            }
        }
        l2_sim::siege::smash_walls(&mut r.field, 39, 51, 3);
        r.siege.gate_breached = true;
        // Position the Battering Ram right in the broken gate and archers/infantry just outside
        for f in &mut r.fighters {
            if f.side == l2_sim::SIDE_B && f.troop == l2_sim::Troop::BatteringRams {
                f.x = 39;
                f.y = 51;
            }
        }
        // Rebuild runner occupancy & blocked grids via a quick reload or step
        // (Use lower_drawbridge/step sync: sync all touched cells via step!)
        for y in 48..=61usize {
            for x in 35..=44usize {
                let c = r.field.cells[y * DIM + x];
                if !c.impassable() {
                    r.ai_field.surface[y * DIM + x] = c.surface;
                }
            }
        }
        let mut archers_pushed_in = false;
        let mut infantry_pushed_in = false;
        // Re-deploy a clean runner with pre-smashed gate & dry crossing so `blocked` & `occupant` are 100% consistent
        let mut fld2 = l2_sim::castle::build(4, sheets.get(4).unwrap());
        let mut st2 = l2_sim::siege::SiegeState::castle(4);
        for y in 52..=62usize {
            for x in 36..=43usize {
                if fld2.cells[y * DIM + x].surface == l2_sim::siege::SURFACE_WATER {
                    l2_sim::siege::fill_moat_cell(&mut fld2, &mut st2, y * DIM + x);
                }
            }
        }
        // Pre-smash BOTH outer drawbridge (`39, 51`) AND inner north door (`39, 21`) so ZERO intact
        // breakable gates remain: Battering Rams must stay pulled back at their starting position!
        l2_sim::siege::smash_walls(&mut fld2, 39, 51, 3);
        l2_sim::siege::smash_walls(&mut fld2, 39, 21, 3);
        let mut r2 = l2_sim::BattleRunner::deploy_in_session(
            fld2,
            None,
            43,
            att,
            def,
            Some(4),
            l2_sim::Session::default(),
        );
        r2.siege.gate_breached = true;
        let mut breached_wall_hits = 0usize;
        for _ in 0..1200 {
            r2.step();
            for slot in 1..=l2_sim::missile::MAX_MISSILES {
                let m = r2.missiles.get(slot);
                if m.is_live() && m.class == l2_sim::missile::CLASS_DEBRIS && m.ttl == l2_sim::missile::DEBRIS_TTL - 1 {
                    breached_wall_hits += 1;
                }
            }
            for f in &r2.fighters {
                if f.side == l2_sim::SIDE_B && r2.sim.figures[f.sim].is_alive() {
                    if f.troop == l2_sim::Troop::Archers && f.y <= 53 {
                        archers_pushed_in = true;
                    }
                    if matches!(f.troop, l2_sim::Troop::Swordsmen | l2_sim::Troop::Peasants) && f.y <= 51 {
                        infantry_pushed_in = true;
                    }
                }
            }
        }
        let ram_min_y_after = r2
            .fighters
            .iter()
            .filter(|f| f.side == l2_sim::SIDE_B && f.troop == l2_sim::Troop::BatteringRams && r2.sim.figures[f.sim].is_alive())
            .map(|f| f.y)
            .min()
            .unwrap_or(99);
        eprintln!(
            "[ROYAL CASTLE PHASE B] ram_min_y={ram_min_y_after} (must stay > 53 clear of gate!), archers_pushed_in={archers_pushed_in}, infantry_pushed_in={infantry_pushed_in}, breached_wall_hits={breached_wall_hits}"
        );
        assert_eq!(
            breached_wall_hits, 0,
            "Trebuchets must cease demolishing walls once the castle already has an open dry breach!"
        );
        assert!(
            ram_min_y_after > 53,
            "Battering ram must NEVER drive into a smashed Royal Castle gatehouse and block troops (ram_min_y={ram_min_y_after})"
        );
        assert!(
            infantry_pushed_in,
            "Infantry must push through the broken Royal Castle gate into the castle!"
        );
        assert!(
            archers_pushed_in,
            "Archers must advance to/through the broken Royal Castle gate to cover melee troops!"
        );
    }

    #[test]
    fn royal_castle_diggers_complete_moat_causeway_all_the_way_to_breached_wall() {
        let bytes = crate::original::data_sheets::asset("stnfield.pl8").unwrap();
        let sheets = l2_sim::CastleSheets::parse(&bytes).unwrap();
        let mut fld = l2_sim::castle::build(4, sheets.get(4).unwrap());
        // Pre-breach two cells of Royal Castle's south curtain wall (`x = 26..=27, y = 46..=47`)
        // while keeping the ENTIRE 6-row flush moat (`y = 48..=53`) untouched water!
        let mut st = l2_sim::siege::SiegeState::castle(4);
        for ry in 46..=47usize {
            for rx in 26..=27usize {
                l2_sim::siege::collapse_wall(&mut fld, &mut st, ry * DIM + rx);
            }
        }
        let att = l2_sim::Muster {
            troops: &[
                (l2_sim::Troop::Peasants, 80),
                (l2_sim::Troop::Swordsmen, 60),
            ],
            owner: 1,
            human: false,
            mercenaries: None,
        };
        let def = l2_sim::Muster {
            troops: &[(l2_sim::Troop::Swordsmen, 16)],
            owner: 2,
            human: true,
            mercenaries: None,
        };
        let mut r = l2_sim::BattleRunner::deploy_in_session(
            fld,
            None,
            77,
            att,
            def,
            Some(4),
            l2_sim::Session::default(),
        );
        let mut reached_breach_wall = false;
        let mut entered_courtyard = false;
        for tick in 0..9000 {
            r.step();
            if (24..=29).any(|x| r.field.at(x, 48).surface != l2_sim::siege::SURFACE_WATER) {
                reached_breach_wall = true;
            }
            if r.fighters.iter().any(|f| {
                f.side == l2_sim::SIDE_B && r.sim.figures[f.sim].is_alive() && f.y <= 46
            }) {
                entered_courtyard = true;
                eprintln!("[ROYAL MOAT DIG] entered courtyard at tick {tick}!");
                break;
            }
        }
        eprintln!(
            "[ROYAL MOAT DIG] moat_filled={}, reached_breach_wall={reached_breach_wall}, entered_courtyard={entered_courtyard}",
            r.siege.moat_filled
        );
        assert!(
            reached_breach_wall,
            "Royal Castle diggers stopped partway across the moat instead of filling all the way to y=48 (moat_filled={})!",
            r.siege.moat_filled
        );
        assert!(
            entered_courtyard,
            "Attackers must cross their completed causeway and surge into the castle courtyard!"
        );
    }

    #[test]
    fn motte_and_bailey_ram_rushes_second_door_then_retreats_to_start() {
        let bytes = crate::original::data_sheets::asset("stnfield.pl8").unwrap();
        let sheets = l2_sim::CastleSheets::parse(&bytes).unwrap();
        let mut fld = l2_sim::castle::build(1, sheets.get(1).unwrap());
        // Smash ONLY the first outer gate (`y = 59, x = 36..=39`) while leaving the second inner
        // motte gate (`y = 27, x = 33..=36`) intact with a clear walkable bailey path!
        l2_sim::siege::smash_walls(&mut fld, 37, 59, 4);

        let att = l2_sim::Muster {
            troops: &[
                (l2_sim::Troop::BatteringRams, 1),
                (l2_sim::Troop::Swordsmen, 16),
            ],
            owner: 1,
            human: false,
            mercenaries: None,
        };
        let def = l2_sim::Muster {
            troops: &[(l2_sim::Troop::Swordsmen, 8)],
            owner: 2,
            human: true,
            mercenaries: None,
        };
        let mut r = l2_sim::BattleRunner::deploy_in_session(
            fld,
            None,
            88,
            att,
            def,
            Some(1),
            l2_sim::Session::default(),
        );
        r.siege.gate_breached = true;

        // Track Battering Ram advancing through the broken 1st gate toward the intact 2nd gate (`y = 27`)
        let mut ram_min_y = 99u8;
        let mut second_gate_broken = false;
        for _ in 0..2900 {
            r.step();
            for f in &r.fighters {
                if f.side == l2_sim::SIDE_B
                    && f.troop == l2_sim::Troop::BatteringRams
                    && r.sim.figures[f.sim].is_alive()
                {
                    ram_min_y = ram_min_y.min(f.y);
                }
            }
            let inner_intact = (33..=36).any(|x| {
                r.field.at(x, 27).flags & l2_sim::siege::FLAG_WALL != 0
            });
            if !inner_intact {
                second_gate_broken = true;
                break;
            }
        }
        // Now verify once ALL doors are broken (no valid target remains), the ram retreats back toward start!
        let mut ram_retreat_max_y = 0u8;
        for _ in 0..1400 {
            r.step();
            for f in &r.fighters {
                if f.side == l2_sim::SIDE_B
                    && f.troop == l2_sim::Troop::BatteringRams
                    && r.sim.figures[f.sim].is_alive()
                {
                    ram_retreat_max_y = ram_retreat_max_y.max(f.y);
                }
            }
        }
        eprintln!(
            "[MOTTE RAM] ram_min_y={ram_min_y}, second_gate_broken={second_gate_broken}, ram_retreat_max_y={ram_retreat_max_y}"
        );
        assert!(
            ram_min_y <= 34,
            "Motte & Bailey ram must rush forward through open 1st gate toward intact 2nd gate (got min_y={ram_min_y})!"
        );
        assert!(
            ram_retreat_max_y >= 50,
            "Once all gates are broken and no reachable target remains, ram must pull back toward starting position (got max_y={ram_retreat_max_y})!"
        );
    }

    #[test]
    fn small_defender_garrison_gets_all_15_archers_and_shortest_path_reaches_tower_and_bridge() {
        let bytes = crate::original::data_sheets::asset("stnfield.pl8").unwrap();
        let sheets = l2_sim::CastleSheets::parse(&bytes).unwrap();
        let fld = l2_sim::castle::build(4, sheets.get(4).unwrap());

        // 1. Troop allotment: 15 defender archers vs 500 attackers on Royal Castle must spawn
        //    ALL 15 individual archers (mpf = 1), NOT shrink to 4 figures!
        let att = l2_sim::Muster {
            troops: &[(l2_sim::Troop::Peasants, 250), (l2_sim::Troop::Swordsmen, 250)],
            owner: 1,
            human: false,
            mercenaries: None,
        };
        let def = l2_sim::Muster {
            troops: &[(l2_sim::Troop::Archers, 15)],
            owner: 2,
            human: true,
            mercenaries: None,
        };
        let r = l2_sim::BattleRunner::deploy_in_session(
            fld.clone(),
            Some(&l2_sim::castle::tables(sheets.get(4).unwrap())),
            101,
            att,
            def,
            Some(4),
            l2_sim::Session::default(),
        );
        let def_figs: Vec<usize> = r
            .fighters
            .iter()
            .enumerate()
            .filter(|(_, f)| f.side == l2_sim::SIDE_A && r.sim.figures[f.sim].is_alive())
            .map(|(i, _)| i)
            .collect();
        let def_men: u32 = def_figs.iter().map(|&i| r.sim.figures[r.fighters[i].sim].men as u32).sum();
        assert_eq!(def_figs.len(), 15, "15 bought archers must spawn 15 visible archers (not 4!)");
        assert_eq!(def_men, 15, "total defender men must remain exactly 15");

        // 2. Castle tower shortest-path routing: order a single archer standing in Royal Castle's
        //    low bailey courtyard (`elevation == 0`) directly onto a high barbican/corner tower
        //    deck (`elevation == 4`). It must automatically plot through the stairs and reach the tower!
        let solo_def = l2_sim::Muster {
            troops: &[(l2_sim::Troop::Archers, 1)],
            owner: 2,
            human: true,
            mercenaries: None,
        };
        let solo_att = l2_sim::Muster {
            troops: &[(l2_sim::Troop::Peasants, 1)],
            owner: 1,
            human: false,
            mercenaries: None,
        };
        let mut fld_tower = fld;
        // Deploy the solo defender archer cleanly on flat bailey floor `(39, 44)` (`elevation == 0`)
        fld_tower.deploy_side0[1] = (39, 44);
        let mut r_tower = l2_sim::BattleRunner::deploy_in_session(
            fld_tower,
            None,
            102,
            solo_att,
            solo_def,
            Some(4),
            l2_sim::Session::default(),
        );
        let arch_i = r_tower
            .fighters
            .iter()
            .position(|f| f.side == l2_sim::SIDE_A)
            .unwrap();
        let arch_unit = r_tower.sim.figures[r_tower.fighters[arch_i].sim].unit as usize;
        assert_eq!(
            r_tower.field.at(r_tower.fighters[arch_i].x as usize, r_tower.fighters[arch_i].y as usize).elevation,
            0,
            "archer starts on flat bailey ground"
        );

        // Pick a passable high tower deck (`elevation == 4`) on the west/SW outer bastion `(17, 45)`
        let tower_cell = (14..36usize)
            .find_map(|x| {
                (40..52usize).find_map(|y| {
                    let c = r_tower.field.at(x, y);
                    (c.elevation == 4 && !c.impassable()).then_some((x as u8, y as u8))
                })
            })
            .expect("Royal Castle has passable elevation=4 tower deck");
        r_tower.order_unit(arch_unit, tower_cell.0, tower_cell.1);
        assert!(
            !r_tower.fighters[arch_i].path.is_empty(),
            "ordering archer up to a castle tower must immediately plot a valid shortest stair path!"
        );
        for _ in 0..900 {
            r_tower.step();
            let fx = r_tower.fighters[arch_i].x as usize;
            let fy = r_tower.fighters[arch_i].y as usize;
            if r_tower.field.at(fx, fy).elevation >= 4 {
                break;
            }
        }
        let fx = r_tower.fighters[arch_i].x as usize;
        let fy = r_tower.fighters[arch_i].y as usize;
        assert!(
            r_tower.field.at(fx, fy).elevation >= 4,
            "archer must climb stairs and reach elevation=4 tower without getting stuck in a pocket (ended at ({fx},{fy}) elev={})!",
            r_tower.field.at(fx, fy).elevation
        );

        // 3. Incremental dirty-rect moat-dig update must match a full fresh render pixel-for-pixel!
        let mut fld_dig = l2_sim::castle::build(4, sheets.get(4).unwrap());
        let mut st_dig = SiegeState::default();
        st_dig.is_siege = true;
        st_dig.castle_level = 4;
        let cam = Camera::clamped(23, 43);
        CACHE.with(|slot| *slot.borrow_mut() = None);
        let _ = render_to_buf(&fld_dig, &st_dig, cam, Ground::Stone, Colour::Red, 1);
        // Simulate 1 shovel load of dirt on moat cell `(26, 51)`
        fld_dig.cells[51 * DIM + 26].terrain = id::WATER + 4;
        let incremental = render_to_buf(&fld_dig, &st_dig, cam, Ground::Stone, Colour::Red, 2);
        CACHE.with(|slot| *slot.borrow_mut() = None);
        let fresh = render_to_buf(&fld_dig, &st_dig, cam, Ground::Stone, Colour::Red, 2);
        assert_eq!(
            diff_bytes(&incremental, &fresh),
            0,
            "dirty-rect incremental moat-dig render must be pixel-identical to a fresh full render!"
        );
    }
}
