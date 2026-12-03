//! Phase 2: Painterly 3x Siege Castles, Moats & Destructible Fortifications.
//!
//! Renders all 5 medieval castle tiers matching the campaign map architecture:
//! - Level 0: Wooden Palisade (sharpened lashed-log walls, timber watchtowers,
//!   textured timber gatehouse, packed-earth bailey, thatched great hall keep).
//! - Level 1: Motte & Bailey (sculpted earthen motte embankment & dug dry ditch,
//!   palisade walls, stone-base conical watchtowers, central grey stone keep).
//! - Level 2: Stone Keep (water moat with stone coping, cool limestone walls,
//!   square crenellated corner towers, blended cobblestone bailey, tall square keep).
//! - Level 3: Stone Castle (water moat, warm sandstone walls, round bastion corner
//!   towers, twin-tower stone gatehouse & working drawbridge, paved courtyard).
//! - Level 4: Royal Castle (water moat, golden royal sandstone walls, corner &
//!   mid-wall round bastions, grand twin-tower gatehouse & working drawbridge,
//!   inlaid royal courtyard, towering turreted Royal Keep with heraldic pennants).
//!
//! Dynamically reflects every live siege state from `Battlefield` & `SiegeState`:
//! - Progressive moat shoveling (`terrain` 11..=15 -> organic earthen causeway).
//! - Working drawbridge (raised with taut chains, lowered textured oak deck, or smashed).
//! - Progressive catapult & ram damage (`terrain > id::OPEN` fractures, chipped merlons, splinters).
//! - Blended multi-cell rubble wall breaches (`SURFACE_COLLAPSED` and smashed ramparts).
//! - Docked siege tower assault ramps (`DOCK_FRAMES`).
//! - Charred smoldering timber/ground with animated glowing flames & smoke.
//! - Silhouette-projected NW->SE grounded shadows & shift-panning `Pixmap` cache.

use std::cell::RefCell;

use l2_sim::{
    fire,
    siege::{self, SiegeState},
    terrain::{Battlefield, CELLS, DIM, id},
};
use l2_view::{Canvas, detail::SCALE, figures::Colour, scene::*};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use super::art_pack::{self, RawImage};

const CELL_PX: usize = TILE as usize * SCALE; // 32 * 3 = 96 physical px per cell
const VIEW_PW: usize = VIEW_COLS * CELL_PX; // 15 * 96 = 1440
const VIEW_PH: usize = VIEW_ROWS * CELL_PX; // 14 * 96 = 1344

#[derive(Clone, Copy, PartialEq, Eq)]
enum GateState {
    None,
    IntactNoBridge,
    DrawbridgeRaised,
    DrawbridgeLowered,
    Breached,
}

struct SiegeAnalysis {
    level: u8,
    stone: bool,
    water_raw: Vec<bool>,
    moat_fill_frac: Vec<f32>,
    is_filled_moat: Vec<bool>,
    apron: Vec<f32>,
    bailey: Vec<f32>,
    motte_ring: Vec<f32>,
    intact_wall: Vec<bool>,
    breached_wall: Vec<bool>,
    rampart_walk: Vec<bool>,
    stair_cell: Vec<bool>,
    burning: Vec<bool>,
    dock_ramp: Vec<bool>,
    /// Multi-ring bastion tower flags per cell: 0 = none, 1 = primary outer corner,
    /// 2 = inner ring corner / junction / inner-gate bastion, 3 = mid-wall turret.
    tower_cells: Vec<u8>,
    /// Castle outer wall bounding box `(x0, y0, x1, y1)` inclusive, if any wall exists.
    wall_bbox: Option<(usize, usize, usize, usize)>,
    keep_pos: Option<(usize, usize)>,
    /// South gatehouse start column, column span, and south wall row `(gate_x0, gate_cols, gate_y)`.
    gate_rect: Option<(usize, usize, usize)>,
    gate_state: GateState,
    has_any_fire: bool,
}

struct SiegeCache {
    fingerprint: u64,
    cam_x: usize,
    cam_y: usize,
    analysis: SiegeAnalysis,
    pix: Pixmap,
    overlay: Pixmap,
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
                siege,
                &analysis,
                cam,
                defender_team,
                (0, 0, VIEW_PW as i32, VIEW_PH as i32),
            );
            let overlay = Pixmap::new(VIEW_PW as u32, VIEW_PH as u32).unwrap();
            *guard = Some(SiegeCache {
                fingerprint: fp,
                cam_x: cam.x,
                cam_y: cam.y,
                analysis,
                pix,
                overlay,
            });
        } else if let Some(cache) = guard.as_mut() {
            if cache.cam_x != cam.x || cache.cam_y != cam.y {
                let dx_cells = cam.x as isize - cache.cam_x as isize;
                let dy_cells = cam.y as isize - cache.cam_y as isize;
                let dx_px = dx_cells * CELL_PX as isize;
                let dy_px = dy_cells * CELL_PX as isize;
                let margin = (CELL_PX * 3) as i32;
                let w = VIEW_PW as i32;
                let h = VIEW_PH as i32;

                if dx_px.abs() < (VIEW_PW as isize - margin as isize)
                    && dy_px.abs() < (VIEW_PH as isize - margin as isize)
                {
                    shift_pixmap(&mut cache.pix, -dx_px as i32, -dy_px as i32);
                    if dx_px > 0 {
                        let rx0 = (w - dx_px as i32 - margin).max(0);
                        render_siege_rect(&mut cache.pix, field, siege, &cache.analysis, cam, defender_team, (rx0, 0, w, h));
                    } else if dx_px < 0 {
                        let rx1 = (-dx_px as i32 + margin).min(w);
                        render_siege_rect(&mut cache.pix, field, siege, &cache.analysis, cam, defender_team, (0, 0, rx1, h));
                    }
                    if dy_px > 0 {
                        let ry0 = (h - dy_px as i32 - margin).max(0);
                        render_siege_rect(&mut cache.pix, field, siege, &cache.analysis, cam, defender_team, (0, ry0, w, h));
                    } else if dy_px < 0 {
                        let ry1 = (-dy_px as i32 + margin).min(h);
                        render_siege_rect(&mut cache.pix, field, siege, &cache.analysis, cam, defender_team, (0, 0, w, ry1));
                    }
                } else {
                    render_siege_rect(&mut cache.pix, field, siege, &cache.analysis, cam, defender_team, (0, 0, w, h));
                }
                cache.cam_x = cam.x;
                cache.cam_y = cam.y;
            }
        }

        if let Some(cache) = guard.as_mut() {
            let need_dynamic = cache.analysis.has_any_fire || cache.analysis.keep_pos.is_some();
            if need_dynamic {
                cache.overlay.data_mut().copy_from_slice(cache.pix.data());
                render_dynamic_overlays(
                    &mut cache.overlay,
                    &cache.analysis,
                    cam,
                    defender_team,
                    tick,
                );
                canvas.blit_detail_opaque(cache.overlay.data(), VIEW_PW, ORIGIN_X, ORIGIN_Y, FIELD_CLIP);
            } else {
                canvas.blit_detail_opaque(cache.pix.data(), VIEW_PW, ORIGIN_X, ORIGIN_Y, FIELD_CLIP);
            }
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
    let mut intact_wall = vec![false; CELLS];
    let mut breached_wall = vec![false; CELLS];
    let mut rampart_walk = vec![false; CELLS];
    let mut stair_cell = vec![false; CELLS];
    let mut burning = vec![false; CELLS];
    let mut dock_ramp = vec![false; CELLS];
    let mut water_raw = vec![false; CELLS];
    let mut moat_fill_frac = vec![0.0f32; CELLS];
    let mut is_filled_moat = vec![false; CELLS];
    let mut apron_raw = vec![0.0f32; CELLS];
    let mut bailey_raw = vec![0.0f32; CELLS];
    let mut keep_pos = None;
    let mut has_any_fire = false;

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
                has_any_fire = true;
            }
            if c.flags & 1 != 0 && (64..=109).contains(&c.gfx) {
                dock_ramp[i] = true;
            }
            if c.flags & siege::FLAG_KEEP != 0 || c.surface == siege::SURFACE_KEEP {
                keep_pos = Some((x, y));
                bailey_raw[i] = 1.0;
            }
            if c.flags & siege::FLAG_DRAWBRIDGE != 0 || c.surface == siege::SURFACE_DRAWBRIDGE {
                any_drawbridge_flag = true;
                db_x0 = db_x0.min(x);
                db_x1 = db_x1.max(x);
                db_y0 = db_y0.min(y);
            }

            let is_wall_cell = (c.flags & siege::FLAG_WALL != 0 || c.surface == siege::SURFACE_WALL)
                && c.surface != siege::SURFACE_COLLAPSED
                && !is_fire;
            let is_stair_cell = !is_wall_cell
                && !is_fire
                && !dock_ramp[i]
                && c.surface != siege::SURFACE_COLLAPSED
                && c.elevation == 1
                && (c.gfx == 176 || c.gfx == 37);
            let is_breach_cell = c.surface == siege::SURFACE_COLLAPSED
                || (c.surface == siege::SURFACE_BAILEY && c.elevation >= 1 && !dock_ramp[i] && !is_stair_cell);

            if is_wall_cell {
                intact_wall[i] = true;
                wx0 = wx0.min(x);
                wy0 = wy0.min(y);
                wx1 = wx1.max(x);
                wy1 = wy1.max(y);
            } else if is_stair_cell {
                stair_cell[i] = true;
                bailey_raw[i] = 1.0;
            } else if is_breach_cell {
                breached_wall[i] = true;
                wx0 = wx0.min(x);
                wy0 = wy0.min(y);
                wx1 = wx1.max(x);
                wy1 = wy1.max(y);
                bailey_raw[i] = 0.72;
            } else if c.surface == siege::SURFACE_RAMPART_WALK {
                rampart_walk[i] = true;
                bailey_raw[i] = 1.0;
            } else if c.surface == siege::SURFACE_BAILEY {
                bailey_raw[i] = 1.0;
            } else if c.surface == siege::SURFACE_WATER || c.terrain == id::WATER {
                water_raw[i] = true;
                if c.terrain > id::WATER {
                    let loads = (c.terrain - id::WATER).min(4) as f32;
                    moat_fill_frac[i] = (loads / 4.0).clamp(0.0, 0.90);
                }
            } else if c.surface == siege::SURFACE_GROUND {
                apron_raw[i] = 1.0;
            }
        }
    }

    if any_drawbridge_flag && wx0 <= wx1 {
        wy1 = wy1.max(db_y0);
    }
    let wall_bbox = (wx0 <= wx1 && wy0 <= wy1).then_some((wx0, wy0, wx1, wy1));

    // Detect filled moat cells (`surface == SURFACE_FILLED == 1`) sitting on the moat ring
    if let Some((bx0, by0, bx1, by1)) = wall_bbox {
        let mx0 = bx0.saturating_sub(1);
        let my0 = by0.saturating_sub(1);
        let mx1 = (bx1 + 1).min(DIM - 1);
        let my1 = (by1 + 1).min(DIM - 1);
        for y in my0..=my1 {
            for x in mx0..=mx1 {
                let on_moat_ring = x == mx0 || x == mx1 || y == my0 || y == my1;
                if !on_moat_ring {
                    continue;
                }
                let i = y * DIM + x;
                let c = field.cells[i];
                if level >= 2 && c.surface == siege::SURFACE_FILLED && c.terrain == id::OPEN {
                    is_filled_moat[i] = true;
                    moat_fill_frac[i] = 1.0;
                    water_raw[i] = true; // Keep water channel continuity under the earthen causeway edges!
                    apron_raw[i] = 0.65;
                }
            }
        }
    }

    // Determine gatehouse placement & drawbridge state
    let mut gate_rect = None;
    let mut gate_state = GateState::None;
    if let Some((bx0, _by0, bx1, by1)) = wall_bbox {
        if level >= 3 {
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

            if matches!(gate_state, GateState::DrawbridgeRaised | GateState::DrawbridgeLowered)
                && gy + 1 < DIM
            {
                for dx in 0..gcols {
                    let cx = gx0 + dx;
                    if cx < DIM {
                        water_raw[(gy + 1) * DIM + cx] = true;
                    }
                }
            }
            if gy + 2 < DIM {
                for dx in 0..gcols {
                    let cx = gx0 + dx;
                    if cx < DIM {
                        apron_raw[(gy + 2) * DIM + cx] = 1.0;
                    }
                }
            }
        } else {
            let cx = (bx0 + bx1) / 2;
            let gx0 = cx.saturating_sub(1);
            gate_rect = Some((gx0, 2, by1));
            let center_intact = intact_wall[by1 * DIM + cx] || intact_wall[by1 * DIM + gx0];
            gate_state = if center_intact && !siege.gate_breached {
                GateState::IntactNoBridge
            } else {
                GateState::Breached
            };
        }

        // Worn dirt siege approach road leading south from the gatehouse into the meadow
        if let Some((gx0, gcols, gy)) = gate_rect {
            let gcx = gx0 as f32 + gcols as f32 * 0.5 - 0.5;
            let start_y = gy + if level >= 2 { 2 } else { 1 };
            for step in 0..18usize {
                let ry = start_y + step;
                if ry >= DIM - 1 {
                    break;
                }
                let sway = (step as f32 * 0.22).sin() * 1.1;
                let rx = gcx + sway;
                let fade = (1.0 - step as f32 / 18.0).clamp(0.0, 1.0);
                for dx in -2..=2isize {
                    let tx = (rx.round() as isize + dx).clamp(1, (DIM - 2) as isize) as usize;
                    let i = ry * DIM + tx;
                    if !water_raw[i] && bailey_raw[i] < 0.5 {
                        let dist = ((tx as f32 - rx).abs() / 2.2).clamp(0.0, 1.0);
                        let w = (1.0 - dist * dist) * fade * 0.80;
                        if w > apron_raw[i] {
                            apron_raw[i] = w;
                        }
                    }
                }
            }
        }
    }

    // Ensure full solid courtyard ground underneath wall footprints
    if let Some((bx0, by0, bx1, by1)) = wall_bbox {
        for y in by0..=by1 {
            for x in bx0..=bx1 {
                let i = y * DIM + x;
                if bailey_raw[i] < 0.90 {
                    bailey_raw[i] = 0.90;
                }
            }
        }
    }

    // Motte & Bailey (Level 1): raised grassy-earth motte mound spanning the inner motte ring!
    let mut motte_raw = vec![0.0f32; CELLS];
    if level == 1 {
        if let Some((kx, ky)) = keep_pos {
            for y in ky.saturating_sub(6)..=(ky + 6).min(DIM - 1) {
                for x in kx.saturating_sub(7)..=(kx + 7).min(DIM - 1) {
                    let dx = (x as f32 - kx as f32) / 6.8;
                    let dy = (y as f32 - ky as f32) / 5.6;
                    let d = dx.hypot(dy).clamp(0.0, 1.0);
                    let m = (1.0 - d * d).powf(0.85);
                    motte_raw[y * DIM + x] = motte_raw[y * DIM + x].max(m);
                }
            }
        }
    }

    // Automatically detect ALL outer & inner concentric bastion towers:
    //   1 = primary outer corners
    //   2 = inner ring corners, T-junctions, and inner-gateway flanking bastions
    //   3 = outer mid-wall flanking bastions (Levels 3 & 4)
    let mut tower_cells = vec![0u8; CELLS];
    if let Some((bx0, by0, bx1, by1)) = wall_bbox {
        let mid_x = (bx0 + bx1) / 2;
        let mid_y = (by0 + by1) / 2;
        let is_wl = |x: isize, y: isize| -> bool {
            if x < 0 || y < 0 || x >= DIM as isize || y >= DIM as isize {
                return false;
            }
            let idx = y as usize * DIM + x as usize;
            intact_wall[idx] || breached_wall[idx]
        };
        for y in by0..=by1 {
            for x in bx0..=bx1 {
                let i = y * DIM + x;
                if !intact_wall[i] {
                    continue;
                }
                let on_outer = x == bx0 || x == bx1 || y == by0 || y == by1;
                let in_south_gate = gate_rect.is_some_and(|(gx0, gcols, gy)| {
                    y == gy && x >= gx0 && x < gx0 + gcols
                });
                if in_south_gate {
                    continue;
                }
                let has_w = is_wl(x as isize - 1, y as isize);
                let has_e = is_wl(x as isize + 1, y as isize);
                let has_n = is_wl(x as isize, y as isize - 1);
                let has_s = is_wl(x as isize, y as isize + 1);
                let deg = u8::from(has_w) + u8::from(has_e) + u8::from(has_n) + u8::from(has_s);

                if (x == bx0 || x == bx1) && (y == by0 || y == by1) {
                    tower_cells[i] = 1;
                } else if !on_outer
                    && (((has_w ^ has_e) && (has_n ^ has_s))
                        || deg >= 3
                        || ((has_w ^ has_e) && !has_n && !has_s))
                {
                    tower_cells[i] = 2;
                } else if level >= 3
                    && ((y == mid_y && (x == bx0 || x == bx1))
                        || (level >= 4 && y == by0 && x == mid_x))
                {
                    tower_cells[i] = 3;
                }
            }
        }
    }

    let apron = blur_grid(&apron_raw, 2);
    let bailey = blur_grid(&bailey_raw, 1);
    let motte_ring = blur_grid(&motte_raw, 1);

    SiegeAnalysis {
        level,
        stone,
        water_raw,
        moat_fill_frac,
        is_filled_moat,
        apron,
        bailey,
        motte_ring,
        intact_wall,
        breached_wall,
        rampart_walk,
        stair_cell,
        burning,
        dock_ramp,
        tower_cells,
        wall_bbox,
        keep_pos,
        gate_rect,
        gate_state,
        has_any_fire,
    }
}

fn render_siege_rect(
    pix: &mut Pixmap,
    field: &Battlefield,
    siege: &SiegeState,
    a: &SiegeAnalysis,
    cam: Camera,
    defender_team: Colour,
    clip: (i32, i32, i32, i32),
) {
    let clip = (
        clip.0.max(0),
        clip.1.max(0),
        clip.2.min(VIEW_PW as i32),
        clip.3.min(VIEW_PH as i32),
    );
    if clip.0 >= clip.2 || clip.1 >= clip.3 {
        return;
    }

    // PASS 1: Continuous seamless siege meadow, outer glacis/ditch, crisp deep water moat,
    // organic progressive moat earth fill, stone moat coping, and seamless courtyard paving.
    render_siege_ground(pix, a, cam, clip);

    // PASS 1.5: Living medieval courtyard roads, keep plinth, courtyard buildings/wells,
    // and surrounding countryside trees along the outer flanks.
    render_courtyard_and_countryside(pix, a, cam, clip);

    // PASS 2: Lowered drawbridge deck (over moat water), smashed bridge planks, and docked siege ramps.
    render_bridges_and_ramps(pix, field, siege, a, cam, clip);

    // PASS 3: Inner elevated rampart walkway (`SURFACE_RAMPART_WALK`) with 3D parapet lip & cast shadow.
    render_rampart_walks(pix, field, a, cam, clip);

    // PASS 4: Grounded directional NW->SE cast shadows (walls + silhouette shadows for towers/keep/gate).
    render_structure_shadows(pix, a, cam, clip);

    // PASS 5: Row-by-row back-to-front (North -> South) walls, breaches, towers, gatehouse, and central keep.
    render_fortifications(pix, field, siege, a, cam, defender_team, clip);
}

// ---------------------------------------------------------------------------
// PASS 1: Continuous Blended Ground, Deep Moat, Progressive Fill & Courtyard
// ---------------------------------------------------------------------------

#[inline]
fn is_water_at(a: &SiegeAnalysis, x: isize, y: isize) -> bool {
    if x < 0 || y < 0 || x >= DIM as isize || y >= DIM as isize {
        return false;
    }
    a.water_raw[y as usize * DIM + x as usize]
}

fn render_siege_ground(
    pix: &mut Pixmap,
    a: &SiegeAnalysis,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    let grass = art_pack::grass();
    let earth = art_pack::earth();
    let wheat = art_pack::wheat();
    let cobble = art_pack::cobble();
    let water_tex = art_pack::water();
    let rock_tex = art_pack::rock();

    let inv_cell = 1.0 / CELL_PX as f32;
    let cam_wx = cam.x as f32;
    let cam_wy = cam.y as f32;
    let base_tx = (cam.x * CELL_PX) as i32;
    let base_ty = (cam.y * CELL_PX) as i32;
    let pitch = VIEW_PW;
    let data = pix.data_mut();

    let (bx0, by0, bx1, by1) = a.wall_bbox.unwrap_or((DIM, DIM, 0, 0));
    let has_castle = bx0 <= bx1 && by0 <= by1;

    for py in clip.1..clip.3 {
        let wy = cam_wy + (py as f32 + 0.5) * inv_cell;
        let ty = base_ty + py;
        let row_off = py as usize * pitch;
        let cy = (wy.floor() as isize).clamp(0, (DIM - 1) as isize) as usize;
        let fy = wy - cy as f32; // 0..1 within cell

        for px in clip.0..clip.2 {
            let wx = cam_wx + (px as f32 + 0.5) * inv_cell;
            let tx = base_tx + px;
            let cx = (wx.floor() as isize).clamp(0, (DIM - 1) as isize) as usize;
            let fx = wx - cx as f32; // 0..1 within cell
            let ci = cy * DIM + cx;

            let n_macro = fbm2(wx * 0.28, wy * 0.28, 11);
            let n_med = fbm2(wx * 0.92 + 13.7, wy * 0.92 - 9.2, 29);
            let n_fine = fbm2(wx * 2.4 - 3.1, wy * 2.4 + 5.7, 73);
            let warp_x = (n_med - 0.5) * 0.24;
            let warp_y = (fbm2(wx * 0.92 - 5.4, wy * 0.92 + 11.3, 47) - 0.5) * 0.24;

            // 1) Uniform continuous seamless meadow grass (matching Phase 1 exactly!)
            let g0 = grass.sample_u8(tx, ty);
            let g_macro = grass.sample_u8((tx >> 1) + 73, (ty >> 1) + 119);
            let wh = wheat.sample_u8(tx + 19, ty + 37);
            let ea = earth.sample_u8(tx, ty);
            let ea1 = earth.sample_u8(ty + 71, -tx + 139);

            let mut r = f32::from(g0[0]) * 0.78 + f32::from(g_macro[0]) * 0.22;
            let mut g = f32::from(g0[1]) * 0.78 + f32::from(g_macro[1]) * 0.22;
            let mut b = f32::from(g0[2]) * 0.78 + f32::from(g_macro[2]) * 0.22;

            let ea_r = f32::from(ea[0]) * 0.55 + f32::from(ea1[0]) * 0.45;
            let ea_g = f32::from(ea[1]) * 0.55 + f32::from(ea1[1]) * 0.45;
            let ea_b = f32::from(ea[2]) * 0.55 + f32::from(ea1[2]) * 0.45;

            let warm_meadow = smoothstep(0.38, 0.84, n_macro) * 0.22;
            r += (f32::from(wh[0]) * 0.82 - r) * warm_meadow;
            g += (f32::from(wh[1]) * 0.90 - g) * warm_meadow;
            b += (f32::from(wh[2]) * 0.72 - b) * warm_meadow;

            let undul = 0.94 + 0.12 * n_macro + 0.04 * (n_med - 0.5);
            r *= undul;
            g *= undul;
            b *= undul * 0.98;

            // 2) Outer siege glacis / dug earth apron & dirt approach road
            let ap_val = sample_grid(&a.apron, wx + warp_x * 0.8, wy + warp_y * 0.8);
            if ap_val > 0.05 {
                let dirt_t = smoothstep(0.08, 0.72, ap_val) * 0.84;
                let ditch_shade = if a.level == 1 && has_castle {
                    let dx = if wx < bx0 as f32 { bx0 as f32 - wx } else if wx > (bx1 + 1) as f32 { wx - (bx1 + 1) as f32 } else { 0.0 };
                    let dy = if wy < by0 as f32 { by0 as f32 - wy } else if wy > (by1 + 1) as f32 { wy - (by1 + 1) as f32 } else { 0.0 };
                    let outer_d = dx.max(dy);
                    if (0.05..1.35).contains(&outer_d) {
                        let rim = ((outer_d - 0.65).abs() / 0.65).clamp(0.0, 1.0);
                        0.72 + 0.28 * rim
                    } else {
                        1.0
                    }
                } else {
                    1.0
                };
                r += (ea_r * 0.96 * ditch_shade - r) * dirt_t;
                g += (ea_g * 0.93 * ditch_shade - g) * dirt_t;
                b += (ea_b * 0.86 * ditch_shade - b) * dirt_t;
            }

            // 3) Inner bailey courtyard (packed earth for Wood; seamless non-repeating paved stone/cobble for Stone!)
            let bai_val = sample_grid(&a.bailey, wx + warp_x * 0.24, wy + warp_y * 0.24);
            if bai_val > 0.12 {
                let bt = smoothstep(0.18, 0.72, bai_val);
                if a.stone {
                    // Dual-phase orthogonal de-tiled cobble + sandstone slab blend (ZERO 256px checkerboard!)
                    let cb0 = cobble.sample_u8(tx, ty);
                    let cb1 = cobble.sample_u8(ty + 113, -tx + 67);
                    let rk0 = rock_tex.sample_u8(tx, ty);
                    let mix_w = smoothstep(0.22, 0.78, n_macro);
                    let cb_r = f32::from(cb0[0]) * (1.0 - mix_w) + f32::from(cb1[0]) * mix_w;
                    let cb_g = f32::from(cb0[1]) * (1.0 - mix_w) + f32::from(cb1[1]) * mix_w;
                    let cb_b = f32::from(cb0[2]) * (1.0 - mix_w) + f32::from(cb1[2]) * mix_w;

                    // Soften high-contrast dirt blotches with warm dressed-stone flagstone base
                    let slab_r = f32::from(rk0[0]) * 0.40 + 168.0 * 0.60;
                    let slab_g = f32::from(rk0[1]) * 0.40 + 154.0 * 0.60;
                    let slab_b = f32::from(rk0[2]) * 0.40 + 128.0 * 0.60;

                    let cobble_amt = match a.level {
                        2 => 0.44, // Stone Keep: rustic worn cobble + gravel yard
                        3 => 0.34, // Stone Castle: warm courtyard flagstones with cobble wear
                        _ => 0.24, // Royal Castle: grand dressed royal paving slabs
                    };
                    let mut cr = slab_r * (1.0 - cobble_amt) + cb_r * cobble_amt;
                    let mut cg = slab_g * (1.0 - cobble_amt) + cb_g * cobble_amt;
                    let mut cb_out = slab_b * (1.0 - cobble_amt) + cb_b * cobble_amt;

                    // Subtle organic mortar/earth patina patches across the yard
                    let patina = smoothstep(0.45, 0.88, n_med) * 0.18;
                    cr += (ea_r * 1.08 - cr) * patina;
                    cg += (ea_g * 1.04 - cg) * patina;
                    cb_out += (ea_b * 0.96 - cb_out) * patina;

                    // Tier palette harmonization
                    let (tr, tg, tb) = match a.level {
                        2 => (0.91, 0.94, 0.98), // Cool limestone yard
                        3 => (1.02, 0.99, 0.93), // Warm sandstone yard
                        _ => (1.07, 1.02, 0.91), // Golden royal limestone yard
                    };
                    cr *= tr;
                    cg *= tg;
                    cb_out *= tb;

                    // Dressed flagstone coursing on Stone Castle (subtle) & Royal Castle (grand inlaid!)
                    if a.level >= 3 {
                        let step = if a.level >= 4 { 48 } else { 36 };
                        let row_id = ty.div_euclid(step);
                        let sx_off = if (row_id & 1) != 0 { step / 2 } else { 0 };
                        let gx = (tx + sx_off).rem_euclid(step);
                        let gy = ty.rem_euclid(step);
                        let seam_strength = if a.level >= 4 { 0.86 } else { 0.92 };
                        if gx < 2 || gy < 2 {
                            cr *= seam_strength;
                            cg *= seam_strength;
                            cb_out *= seam_strength;
                        } else if gx == 2 || gy == 2 {
                            // Subtle NW stone chamfer highlight
                            cr *= 1.03;
                            cg *= 1.03;
                            cb_out *= 1.02;
                        } else if a.level >= 4 && (((tx + sx_off).div_euclid(step) + row_id) & 1) == 0 {
                            cr *= 1.035;
                            cg *= 1.025;
                            cb_out *= 1.00;
                        }
                    }

                    // Soft ambient occlusion inside the inner foot of the castle walls
                    if has_castle {
                        let in_l = (wx - (bx0 + 1) as f32).clamp(0.0, 1.1);
                        let in_t = (wy - (by0 + 1) as f32).clamp(0.0, 1.1);
                        let ao = (0.76 + 0.24 * (in_l.min(in_t) / 1.1)).clamp(0.76, 1.0);
                        cr *= ao;
                        cg *= ao;
                        cb_out *= ao;
                    }

                    r += (cr - r) * bt;
                    g += (cg - g) * bt;
                    b += (cb_out - b) * bt;
                } else {
                    // Wood tiers (Levels 0-1): beaten earth courtyard with subtle grassy patches
                    let trampled = 0.74 + 0.20 * smoothstep(0.25, 0.85, n_med);
                    let mut er = ea_r * 1.04 * trampled + r * (1.0 - trampled) * 0.35;
                    let mut eg = ea_g * 0.98 * trampled + g * (1.0 - trampled) * 0.35;
                    let mut eb = ea_b * 0.86 * trampled + b * (1.0 - trampled) * 0.35;

                    // Motte & Bailey (Level 1): raised grassy-earth motte mound under the stone keep!
                    let motte = sample_grid(&a.motte_ring, wx, wy);
                    if motte > 0.05 {
                        let mt = smoothstep(0.08, 0.85, motte);
                        let grad_x = sample_grid(&a.motte_ring, wx + 0.15, wy)
                            - sample_grid(&a.motte_ring, wx - 0.15, wy);
                        let grad_y = sample_grid(&a.motte_ring, wx, wy + 0.15)
                            - sample_grid(&a.motte_ring, wx, wy - 0.15);
                        let slope_lit = (1.0 + (grad_x * 0.7 + grad_y * 0.7) * 0.92).clamp(0.72, 1.24);
                        let mr = (r * 0.62 + ea_r * 0.38) * slope_lit;
                        let mg = (g * 0.66 + ea_g * 0.34) * slope_lit;
                        let mb = (b * 0.56 + ea_b * 0.44) * slope_lit;
                        er += (mr - er) * mt;
                        eg += (mg - eg) * mt;
                        eb += (mb - eb) * mt;
                    }

                    // Faint worn cobble footpath from south gate up to the keep
                    if let Some((kx, ky)) = a.keep_pos {
                        let path_dx = (wx - (kx as f32 + 0.5)).abs();
                        if path_dx < 1.05 && wy > ky as f32 + 0.3 && wy < by1 as f32 {
                            let cb0 = cobble.sample_u8(tx, ty);
                            let pt = (1.0 - path_dx / 1.05).powi(2) * 0.48;
                            er += (f32::from(cb0[0]) * 0.92 - er) * pt;
                            eg += (f32::from(cb0[1]) * 0.88 - eg) * pt;
                            eb += (f32::from(cb0[2]) * 0.80 - eb) * pt;
                        }
                    }

                    r += (er - r) * bt;
                    g += (eg - g) * bt;
                    b += (eb - b) * bt;
                }
            }

            // 4) Crisp, Deep Architectural Water Moat + Stone Coping + Progressive Organic Earth Fill!
            if a.water_raw[ci] {
                let w_n = is_water_at(a, cx as isize, cy as isize - 1);
                let w_s = is_water_at(a, cx as isize, cy as isize + 1);
                let w_w = is_water_at(a, cx as isize - 1, cy as isize);
                let w_e = is_water_at(a, cx as isize + 1, cy as isize);

                // Exact distance to the nearest non-water edge of this moat cell (0.0 at bank, 0.5 at centerline!)
                let mut edge_d = 0.55f32;
                let mut near_inner_bank = false;
                let mut near_outer_bank = false;

                // Inner castle edge is whichever non-water side borders the castle bbox
                let on_castle_n = has_castle && cy == by1 + 1 && cx >= bx0 && cx <= bx1;
                let on_castle_s = has_castle && cy + 1 == by0 && cx >= bx0 && cx <= bx1;
                let on_castle_w = has_castle && cx == bx1 + 1 && cy >= by0 && cy <= by1;
                let on_castle_e = has_castle && cx + 1 == bx0 && cy >= by0 && cy <= by1;

                if !w_n {
                    if fy < edge_d {
                        edge_d = fy;
                        near_inner_bank = on_castle_n;
                        near_outer_bank = !on_castle_n;
                    }
                }
                if !w_s {
                    let d = 1.0 - fy;
                    if d < edge_d {
                        edge_d = d;
                        near_inner_bank = on_castle_s;
                        near_outer_bank = !on_castle_s;
                    }
                }
                if !w_w {
                    if fx < edge_d {
                        edge_d = fx;
                        near_inner_bank = on_castle_w;
                        near_outer_bank = !on_castle_w;
                    }
                }
                if !w_e {
                    let d = 1.0 - fx;
                    if d < edge_d {
                        edge_d = d;
                        near_inner_bank = on_castle_e;
                        near_outer_bank = !on_castle_e;
                    }
                }

                // Slight organic jitter on the outer grassy shore ONLY (inner stone wall edge stays architectural!)
                let bank_jitter = if near_outer_bank { (n_fine - 0.5) * 0.08 } else { 0.0 };
                let d_eff = (edge_d + bank_jitter).clamp(0.0, 0.60);

                if a.stone && near_inner_bank && d_eff < 0.12 {
                    // Crisp dressed stone moat coping & vertical masonry revetment wall hugging the castle!
                    let rk = rock_tex.sample_u8(tx, ty);
                    let lip_lit = if d_eff < 0.06 { 1.04 } else { 0.68 };
                    r = (f32::from(rk[0]) * 0.35 + 162.0 * 0.65) * lip_lit;
                    g = (f32::from(rk[1]) * 0.35 + 150.0 * 0.65) * lip_lit;
                    b = (f32::from(rk[2]) * 0.35 + 128.0 * 0.65) * lip_lit;
                } else if near_outer_bank && d_eff < 0.13 {
                    // Crisp stone outer moat curb for Royal/Stone Castle or damp grassy slope for Stone Keep
                    if a.level >= 3 && d_eff > 0.05 {
                        let rk = rock_tex.sample_u8(tx, ty);
                        let curb_lit = if d_eff < 0.09 { 1.08 } else { 0.76 };
                        r = (f32::from(rk[0]) * 0.35 + 174.0 * 0.65) * curb_lit;
                        g = (f32::from(rk[1]) * 0.35 + 158.0 * 0.65) * curb_lit;
                        b = (f32::from(rk[2]) * 0.35 + 126.0 * 0.65) * curb_lit;
                    } else {
                        let bank_t = smoothstep(0.0, 0.13, d_eff);
                        r += (ea_r * 0.64 - r) * bank_t;
                        g += (ea_g * 0.62 - g) * bank_t;
                        b += (ea_b * 0.54 - b) * bank_t;
                    }
                } else {
                    // Deep, gleaming teal-blue medieval moat water (matching prop-castles!)
                    let wt0 = water_tex.sample_u8(tx, ty);
                    let wt1 = water_tex.sample_u8(tx + 97, ty + 41);
                    let rip = (f32::from(wt0[0]) + f32::from(wt1[0])) * 0.5 - 122.0;
                    let depth = smoothstep(0.11, 0.38, d_eff);

                    let mut wr = 32.0 + (1.0 - depth) * 34.0 + rip * 0.20;
                    let mut wg = 104.0 + (1.0 - depth) * 38.0 + rip * 0.28;
                    let mut wb = 128.0 + (1.0 - depth) * 30.0 + rip * 0.32;

                    // Subtle specular wave glints across open moat water
                    let glint = smoothstep(0.68, 0.92, fbm2(wx * 3.8 + 2.1, wy * 3.8 - 1.4, 151));
                    wr += glint * 28.0;
                    wg += glint * 34.0;
                    wb += glint * 32.0;

                    // Architectural NW->SE cast shadow of the castle walls onto the south & east moat!
                    if on_castle_n || on_castle_w {
                        let d_wall = if on_castle_n { fy } else { fx };
                        let sh = (1.0 - smoothstep(0.10, 0.56, d_wall)) * 0.44;
                        wr *= 1.0 - sh;
                        wg *= 1.0 - sh * 0.90;
                        wb *= 1.0 - sh * 0.78;
                    }

                    // Soft edge blend at the waterline
                    let water_blend = smoothstep(0.10, 0.18, d_eff);
                    r += (wr - r) * water_blend;
                    g += (wg - g) * water_blend;
                    b += (wb - b) * water_blend;
                }

                // Progressive moat earth shoveling (`fill_cell` in 0.25..1.0) & organic earthen causeway!
                let fill_cell = a.moat_fill_frac[ci];
                if fill_cell > 0.05 {
                    let lx = fx - 0.5;
                    let ly = fy - 0.5;
                    let mound_t = if a.is_filled_moat[ci] {
                        // Solid sloped earthen causeway spanning cleanly across the moat channel,
                        // with organic rounded banks where it meets unfilled water on the left/right!
                        let fill_w = cx > 0 && a.is_filled_moat[cy * DIM + (cx - 1)];
                        let fill_e = cx + 1 < DIM && a.is_filled_moat[cy * DIM + (cx + 1)];
                        let fill_n = cy > 0 && a.is_filled_moat[(cy - 1) * DIM + cx];
                        let fill_s = cy + 1 < DIM && a.is_filled_moat[(cy + 1) * DIM + cx];
                        let side_x = if !fill_w && fx < 0.22 {
                            smoothstep(0.04, 0.24, fx + (n_fine - 0.5) * 0.10)
                        } else if !fill_e && fx > 0.78 {
                            smoothstep(0.04, 0.24, (1.0 - fx) + (n_fine - 0.5) * 0.10)
                        } else {
                            1.0
                        };
                        let side_y = if !fill_n && fy < 0.14 && is_water_at(a, cx as isize, cy as isize - 1) {
                            smoothstep(0.02, 0.16, fy + (n_fine - 0.5) * 0.08)
                        } else if !fill_s && fy > 0.86 && is_water_at(a, cx as isize, cy as isize + 1) {
                            smoothstep(0.02, 0.16, (1.0 - fy) + (n_fine - 0.5) * 0.08)
                        } else {
                            1.0
                        };
                        (side_x * side_y).clamp(0.0, 1.0)
                    } else {
                        // Partial shovel mound rising organically out of the moat water
                        let radial = (lx * lx + ly * ly).sqrt();
                        let lump = (n_fine - 0.5) * 0.16;
                        let radius = 0.24 + fill_cell * 0.34;
                        1.0 - smoothstep(radius - 0.14, radius + 0.06, radial + lump)
                    };

                    if mound_t > 0.02 {
                        let rk = rock_tex.sample_u8(tx, ty);
                        let gravel = smoothstep(0.42, 0.84, n_fine) * 0.38;
                        let damp = if a.is_filled_moat[ci] { 0.86 + mound_t * 0.12 } else { 0.74 };
                        let mut mr = (ea_r * (1.0 - gravel) + f32::from(rk[0]) * gravel) * damp;
                        let mut mg = (ea_g * (1.0 - gravel) + f32::from(rk[1]) * gravel) * damp;
                        let mut mb = (ea_b * (1.0 - gravel) + f32::from(rk[2]) * gravel) * damp * 0.92;
                        // Subtle fascine branches / packed gravel contour across filled causeway
                        if a.is_filled_moat[ci] {
                            let ridge = 0.93 + 0.10 * n_fine;
                            mr *= ridge;
                            mg *= ridge;
                            mb *= ridge;
                        }
                        r += (mr - r) * mound_t;
                        g += (mg - g) * mound_t;
                        b += (mb - b) * mound_t;
                    }
                }
            }

            // 5) Scorched blackened ground + warm glowing ember halo around burning cells!
            if a.burning[ci] {
                let lx = fx - 0.5;
                let ly = fy - 0.5;
                let dist = (lx * lx + ly * ly).sqrt();
                let char_t = (1.0 - smoothstep(0.16, 0.56, dist + (n_fine - 0.5) * 0.16)).clamp(0.0, 1.0);
                let ember = smoothstep(0.54, 0.86, fbm2(wx * 6.5, wy * 6.5, 701)) * char_t;
                r = r * (1.0 - char_t * 0.84) + 24.0 * char_t * 0.84 + ember * 215.0;
                g = g * (1.0 - char_t * 0.88) + 18.0 * char_t * 0.88 + ember * 86.0;
                b = b * (1.0 - char_t * 0.90) + 14.0 * char_t * 0.90 + ember * 16.0;
            }

            // 6) Rubble dust & broken stone apron on breached/collapsed wall cells
            if a.breached_wall[ci] {
                let rk = rock_tex.sample_u8(tx + 31, ty + 17);
                let dust_t = 0.65 + 0.25 * n_med;
                if a.stone {
                    let dr = f32::from(rk[0]) * 0.55 + ea_r * 0.45 + 16.0;
                    let dg = f32::from(rk[1]) * 0.55 + ea_g * 0.45 + 12.0;
                    let db = f32::from(rk[2]) * 0.55 + ea_b * 0.45 + 4.0;
                    r += (dr - r) * dust_t;
                    g += (dg - g) * dust_t;
                    b += (db - b) * dust_t;
                } else {
                    r += (ea_r * 0.72 - r) * dust_t;
                    g += (ea_g * 0.66 - g) * dust_t;
                    b += (ea_b * 0.56 - b) * dust_t;
                }
            }

            let idx = (row_off + px as usize) * 4;
            data[idx] = r.clamp(0.0, 255.0) as u8;
            data[idx + 1] = g.clamp(0.0, 255.0) as u8;
            data[idx + 2] = b.clamp(0.0, 255.0) as u8;
            data[idx + 3] = 255;
        }
    }
}

// ---------------------------------------------------------------------------
// PASS 2: Lowered Drawbridge Deck, Smashed Bridge & Docked Siege Tower Ramps
// ---------------------------------------------------------------------------

fn render_bridges_and_ramps(
    pix: &mut Pixmap,
    field: &Battlefield,
    _siege: &SiegeState,
    a: &SiegeAnalysis,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    if a.level >= 3 {
        if let Some((gx0, gcols, gy)) = a.gate_rect {
            let center_x = ((gx0 as f32 + gcols as f32 * 0.5) - cam.x as f32) * CELL_PX as f32;
            let gate_y = (gy as f32 - cam.y as f32) * CELL_PX as f32;
            let deck_w = CELL_PX as f32 * 1.88;
            let deck_x = center_x - deck_w * 0.5;
            let deck_y = gate_y + CELL_PX as f32 * 0.55;
            let deck_h = CELL_PX as f32 * 1.82;

            if deck_x + deck_w + 32.0 >= clip.0 as f32
                && deck_x - 32.0 <= clip.2 as f32
                && deck_y + deck_h + 32.0 >= clip.1 as f32
                && deck_y - 32.0 <= clip.3 as f32
            {
                match a.gate_state {
                    GateState::DrawbridgeLowered => {
                        draw_lowered_drawbridge(pix, deck_x, deck_y, deck_w, deck_h, cam, clip);
                    }
                    GateState::Breached => {
                        draw_smashed_drawbridge(pix, deck_x, deck_y, deck_w, deck_h);
                    }
                    _ => {}
                }
            }
        }
    }

    let y0 = cam.y.saturating_sub(1);
    let y1 = (cam.y + VIEW_ROWS + 1).min(DIM);
    let x0 = cam.x.saturating_sub(1);
    let x1 = (cam.x + VIEW_COLS + 1).min(DIM);
    for my in y0..y1 {
        for mx in x0..x1 {
            let i = my * DIM + mx;
            if !a.dock_ramp[i] {
                continue;
            }
            let sx = (mx as i32 - cam.x as i32) * CELL_PX as i32;
            let sy = (my as i32 - cam.y as i32) * CELL_PX as i32;
            if sx + CELL_PX as i32 <= clip.0
                || sx >= clip.2
                || sy + CELL_PX as i32 <= clip.1
                || sy >= clip.3
            {
                continue;
            }
            draw_timber_ramp_cell(pix, sx as f32, sy as f32, field.cells[i].elevation);
        }
    }
}

fn draw_lowered_drawbridge(
    pix: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    let mut paint = Paint { anti_alias: true, ..Default::default() };

    // Grounded SE shadow onto the moat water below
    paint.set_color(Color::from_rgba8(10, 22, 30, 138));
    clipped_fill_rect(pix, x + 14.0, y + 8.0, w + 4.0, h - 8.0, &paint, clip);

    // Textured oak plank deck sampled from `ui_oak()` in world coordinates (scroll-invariant!)
    let oak = art_pack::ui_oak();
    let base_tx = (cam.x * CELL_PX) as i32;
    let base_ty = (cam.y * CELL_PX) as i32;
    let x0 = (x.floor() as i32).max(clip.0);
    let y0 = (y.floor() as i32).max(clip.1);
    let x1 = ((x + w).ceil() as i32).min(clip.2);
    let y1 = ((y + h).ceil() as i32).min(clip.3);
    let pitch = pix.width() as usize;
    let data = pix.data_mut();

    for py in y0..y1 {
        let ly = py as f32 - y;
        let plank_id = (ly / 14.0).floor() as i32;
        let plank_y = ly - plank_id as f32 * 14.0;
        let plank_var = match (plank_id * 11 + 5) % 4 {
            0 => 1.04f32,
            1 => 0.94,
            2 => 1.08,
            _ => 0.90,
        };
        let seam = if plank_y >= 12.2 { 0.44 } else if plank_y < 1.8 { 1.14 } else { 1.0 };
        let row_off = py as usize * pitch;
        let wty = base_ty + py;
        for px in x0..x1 {
            let lx = px as f32 - x;
            let curb = lx < 11.0 || lx > w - 11.0;
            let wtx = base_tx + px;
            let o = oak.sample_u8(wtx + plank_id * 37, wty + plank_id * 19);
            let mut r = (f32::from(o[0]) * 1.48 + 26.0) * plank_var;
            let mut g = (f32::from(o[1]) * 1.38 + 18.0) * plank_var;
            let mut b = (f32::from(o[2]) * 1.24 + 8.0) * plank_var;
            if curb {
                let c_lit = if lx < 5.0 || (lx > w - 11.0 && lx < w - 6.0) { 0.92 } else { 0.72 };
                r *= c_lit;
                g *= c_lit;
                b *= c_lit;
            } else {
                r *= seam;
                g *= seam;
                b *= seam;
            }
            let di = (row_off + px as usize) * 4;
            data[di] = r.clamp(0.0, 255.0) as u8;
            data[di + 1] = g.clamp(0.0, 255.0) as u8;
            data[di + 2] = b.clamp(0.0, 255.0) as u8;
            data[di + 3] = 255;
        }
    }

    // Wrought-iron straps with forged bolt heads
    paint.set_color(Color::from_rgba8(44, 42, 46, 235));
    for &rx in &[x + 19.0, x + w - 25.0] {
        if let Some(r) = Rect::from_xywh(rx, y + 6.0, 6.0, h - 14.0) {
            pix.fill_rect(r, &paint, Transform::identity(), None);
        }
        for k in 0..8 {
            let by = y + 14.0 + k as f32 * ((h - 28.0) / 7.0);
            fill_ellipse(pix, rx + 3.0, by, 2.2, 2.2, Color::from_rgba8(110, 108, 114, 235));
        }
    }

    // Slackened heavy iron lift chains
    let mut stroke = Stroke::default();
    stroke.width = 4.2;
    paint.set_color(Color::from_rgba8(40, 38, 44, 240));
    for &(sx, ex) in &[(x + 6.0, x + 3.0), (x + w - 6.0, x + w - 3.0)] {
        let mut pb = PathBuilder::new();
        pb.move_to(sx, y - 22.0);
        pb.quad_to((sx + ex) * 0.5, y + h * 0.55, ex, y + h - 16.0);
        if let Some(path) = pb.finish() {
            pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
}

fn draw_smashed_drawbridge(pix: &mut Pixmap, x: f32, y: f32, w: f32, h: f32) {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    for k in 0..10 {
        let py = y + k as f32 * (h / 10.5);
        let jitter = ((k * 37) % 19) as f32 - 9.0;
        let pw = w * (0.58 + ((k * 13) % 30) as f32 * 0.012);
        let px = x + (w - pw) * 0.5 + jitter;
        paint.set_color(Color::from_rgba8(42, 28, 16, 175));
        if let Some(r) = Rect::from_xywh(px + 4.0, py + 4.0, pw, 11.0) {
            pix.fill_rect(r, &paint, Transform::identity(), None);
        }
        let col = if k % 2 == 0 { [118, 84, 48] } else { [96, 68, 38] };
        paint.set_color(Color::from_rgba8(col[0], col[1], col[2], 255));
        if let Some(r) = Rect::from_xywh(px, py, pw, 10.0) {
            pix.fill_rect(r, &paint, Transform::identity(), None);
        }
    }
}

fn draw_timber_ramp_cell(pix: &mut Pixmap, x: f32, y: f32, elevation: u8) {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    let lit = if elevation >= 2 { 1.12 } else { 0.96 };
    paint.set_color(Color::from_rgba8(
        (124.0 * lit) as u8,
        (88.0 * lit) as u8,
        (50.0 * lit) as u8,
        245,
    ));
    if let Some(r) = Rect::from_xywh(x + 4.0, y + 4.0, CELL_PX as f32 - 8.0, CELL_PX as f32 - 8.0) {
        pix.fill_rect(r, &paint, Transform::identity(), None);
    }
    paint.set_color(Color::from_rgba8(62, 42, 22, 210));
    for k in 1..6 {
        let py = y + 4.0 + k as f32 * 14.5;
        if let Some(r) = Rect::from_xywh(x + 4.0, py, CELL_PX as f32 - 8.0, 2.0) {
            pix.fill_rect(r, &paint, Transform::identity(), None);
        }
    }
}

// ---------------------------------------------------------------------------
// PASS 3: Inner Raised Rampart Walkways (`SURFACE_RAMPART_WALK`)
// ---------------------------------------------------------------------------

fn render_rampart_walks(
    pix: &mut Pixmap,
    field: &Battlefield,
    a: &SiegeAnalysis,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    let y0 = cam.y.saturating_sub(1);
    let y1 = (cam.y + VIEW_ROWS + 1).min(DIM);
    let x0 = cam.x.saturating_sub(1);
    let x1 = (cam.x + VIEW_COLS + 1).min(DIM);
    let mut paint = Paint { anti_alias: true, ..Default::default() };

    let is_walk = |x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || x >= DIM as isize || y >= DIM as isize {
            return false;
        }
        a.rampart_walk[y as usize * DIM + x as usize]
    };

    // Pass 3a: Grounded SE drop shadows of elevated fighting galleries onto the bailey
    paint.set_color(Color::from_rgba8(18, 20, 16, 98));
    for my in y0..y1 {
        for mx in x0..x1 {
            if !a.rampart_walk[my * DIM + mx] {
                continue;
            }
            let sx = (mx as i32 - cam.x as i32) * CELL_PX as i32;
            let sy = (my as i32 - cam.y as i32) * CELL_PX as i32;
            if sx + CELL_PX as i32 + 20 < clip.0
                || sx - 8 > clip.2
                || sy + CELL_PX as i32 + 20 < clip.1
                || sy - 8 > clip.3
            {
                continue;
            }
            if !is_walk(mx as isize, my as isize + 1) {
                clipped_fill_rect(
                    pix,
                    sx as f32 + 6.0,
                    (sy + CELL_PX as i32) as f32,
                    CELL_PX as f32 + 6.0,
                    15.0,
                    &paint,
                    clip,
                );
            }
            if !is_walk(mx as isize + 1, my as isize) {
                clipped_fill_rect(
                    pix,
                    (sx + CELL_PX as i32) as f32,
                    sy as f32 + 6.0,
                    13.0,
                    CELL_PX as f32,
                    &paint,
                    clip,
                );
            }
        }
    }

    // Pass 3b: Raised stone flagstone gallery or timber fighting catwalk deck
    let rock = art_pack::rock();
    let oak = art_pack::ui_oak();
    let pitch = VIEW_PW;
    let base_tx = (cam.x * CELL_PX) as i32;
    let base_ty = (cam.y * CELL_PX) as i32;

    for my in y0..y1 {
        for mx in x0..x1 {
            let ci = my * DIM + mx;
            if !a.rampart_walk[ci] {
                continue;
            }
            let sx = (mx as i32 - cam.x as i32) * CELL_PX as i32;
            let sy = (my as i32 - cam.y as i32) * CELL_PX as i32;
            let rx0 = sx.max(clip.0);
            let ry0 = sy.max(clip.1);
            let rx1 = (sx + CELL_PX as i32).min(clip.2);
            let ry1 = (sy + CELL_PX as i32).min(clip.3);
            if rx0 >= rx1 || ry0 >= ry1 {
                continue;
            }

            let open_n = !is_walk(mx as isize, my as isize - 1);
            let open_s = !is_walk(mx as isize, my as isize + 1);
            let open_w = !is_walk(mx as isize - 1, my as isize);
            let open_e = !is_walk(mx as isize + 1, my as isize);
            // Catapult damage starts above `id::OPEN` (1)!
            let dmg_steps = field.cells[ci].terrain.saturating_sub(id::OPEN);

            {
                let data = pix.data_mut();
                for py in ry0..ry1 {
                    let ly = py - sy;
                    let ty = base_ty + py;
                    let row_off = py as usize * pitch;
                    for px in rx0..rx1 {
                        let lx = px - sx;
                        let tx = base_tx + px;

                        let (mut r, mut g, mut b) = if a.stone {
                            let c = rock.sample_u8(tx, ty);
                            let (tr, tg, tb) = match a.level {
                                2 => (0.98, 1.00, 1.04),
                                3 => (1.10, 1.05, 0.95),
                                _ => (1.15, 1.09, 0.94),
                            };
                            let mut sr = (f32::from(c[0]) * 0.34 + 136.0 * 0.66) * tr;
                            let mut sg = (f32::from(c[1]) * 0.34 + 128.0 * 0.66) * tg;
                            let mut sb = (f32::from(c[2]) * 0.34 + 112.0 * 0.66) * tb;
                            // Dressed stone walkway flagstone seams (staggered ashlar courses)
                            let row_id = ty.div_euclid(32);
                            let x_off = if (row_id & 1) != 0 { 16 } else { 0 };
                            if (tx + x_off).rem_euclid(32) < 2 || ty.rem_euclid(32) < 2 {
                                sr *= 0.80;
                                sg *= 0.80;
                                sb *= 0.80;
                            }
                            (sr, sg, sb)
                        } else {
                            // Timber-planked fighting catwalk deck with oak support beams
                            let o = oak.sample_u8(tx, ty);
                            let mut wr = f32::from(o[0]) * 1.24 + 28.0;
                            let mut wg = f32::from(o[1]) * 1.16 + 18.0;
                            let mut wb = f32::from(o[2]) * 1.04 + 10.0;
                            let horizontal_run = !open_w || !open_e;
                            let seam = if horizontal_run {
                                tx.rem_euclid(16) < 2
                            } else {
                                ty.rem_euclid(16) < 2
                            };
                            if seam {
                                wr *= 0.62;
                                wg *= 0.60;
                                wb *= 0.58;
                            }
                            (wr, wg, wb)
                        };

                        // 3D raised terrace retaining wall & sunlit NW parapet coping
                        if open_s && ly >= CELL_PX as i32 - 16 {
                            if a.stone {
                                let is_lip = ly < CELL_PX as i32 - 12;
                                let course = ((lx + (ly / 6) * 14).rem_euclid(24) < 2) as i32;
                                let shade = if is_lip { 0.88 } else if course != 0 { 0.48 } else { 0.62 };
                                r *= shade;
                                g *= shade;
                                b *= shade * 0.96;
                            } else {
                                // Timber catwalk south skirt + dark support post ends
                                let post = lx.rem_euclid(32) < 8;
                                let shade = if ly < CELL_PX as i32 - 12 { 0.78 } else if post { 0.44 } else { 0.58 };
                                r *= shade;
                                g *= shade;
                                b *= shade;
                            }
                        } else if open_e && lx >= CELL_PX as i32 - 10 {
                            r *= 0.70;
                            g *= 0.70;
                            b *= 0.72;
                        } else if (open_n && ly < 8) || (open_w && lx < 8) {
                            r *= 1.14;
                            g *= 1.12;
                            b *= 1.08;
                        }

                        if dmg_steps > 0 {
                            let f = (dmg_steps as f32 / 14.0).clamp(0.0, 1.0);
                            r *= 1.0 - f * 0.24;
                            g *= 1.0 - f * 0.26;
                            b *= 1.0 - f * 0.26;
                        }

                        let idx = (row_off + px as usize) * 4;
                        data[idx] = r.clamp(0.0, 255.0) as u8;
                        data[idx + 1] = g.clamp(0.0, 255.0) as u8;
                        data[idx + 2] = b.clamp(0.0, 255.0) as u8;
                        data[idx + 3] = 255;
                    }
                }
            }

            if dmg_steps > 0 {
                draw_wall_cracks(pix, sx as f32, sy as f32, CELL_PX as f32, CELL_PX as f32, dmg_steps, a.stone, mx, my);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// PASS 4: Grounded Directional NW -> SE Shadows (Walls + Silhouette Projections)
// ---------------------------------------------------------------------------

fn render_structure_shadows(
    pix: &mut Pixmap,
    a: &SiegeAnalysis,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    let mut paint = Paint { anti_alias: true, ..Default::default() };

    let y0 = cam.y.saturating_sub(2);
    let y1 = (cam.y + VIEW_ROWS + 2).min(DIM);
    let x0 = cam.x.saturating_sub(2);
    let x1 = (cam.x + VIEW_COLS + 2).min(DIM);

    // Intact outer curtain wall cast shadows falling SE (+22px X, +20px Y)
    paint.set_color(Color::from_rgba8(14, 18, 16, 94));
    for my in y0..y1 {
        for mx in x0..x1 {
            let i = my * DIM + mx;
            if !a.intact_wall[i] {
                continue;
            }
            let sx = (mx as i32 - cam.x as i32) * CELL_PX as i32;
            let sy = (my as i32 - cam.y as i32) * CELL_PX as i32;
            if sx + CELL_PX as i32 + 36 < clip.0
                || sx - 8 > clip.2
                || sy + CELL_PX as i32 + 36 < clip.1
                || sy - 8 > clip.3
            {
                continue;
            }
            clipped_fill_rect(
                pix,
                sx as f32 + 18.0,
                sy as f32 + 18.0,
                CELL_PX as f32 + 10.0,
                CELL_PX as f32 + 10.0,
                &paint,
                clip,
            );
        }
    }

    let parts = art_pack::prop_siege_parts();
    let wood = art_pack::prop_siege_wood();
    let stone_sheet = art_pack::prop_siege_stone();

    // Exact silhouette-projected NW->SE cast shadows for the Central Keep!
    if let Some((kx, ky)) = a.keep_pos {
        let sx = (kx as i32 - cam.x as i32) * CELL_PX as i32 + CELL_PX as i32 / 2;
        let foot_y = (ky as i32 - cam.y as i32) * CELL_PX as i32 + CELL_PX as i32 + 18;
        match a.level {
            0 => blit_silhouette_shadow(pix, parts, 3 * 160, 28, 160, 164, sx - 112, foot_y - 212, 224, 212, foot_y - 12, clip),
            1 => blit_silhouette_shadow(pix, parts, 160, 0, 160, 192, sx - 96, foot_y - 232, 192, 232, foot_y - 10, clip),
            2 => blit_silhouette_shadow(pix, parts, 160, 0, 160, 192, sx - 107, foot_y - 258, 214, 258, foot_y - 10, clip),
            3 => blit_silhouette_shadow(pix, parts, 160, 0, 160, 192, sx - 114, foot_y - 274, 228, 274, foot_y - 10, clip),
            _ => {
                blit_silhouette_shadow(pix, parts, 0, 0, 160, 192, sx - 122, foot_y - 180, 112, 148, foot_y - 24, clip);
                blit_silhouette_shadow(pix, parts, 0, 0, 160, 192, sx + 10, foot_y - 180, 112, 148, foot_y - 24, clip);
                blit_silhouette_shadow(pix, parts, 160, 0, 160, 192, sx - 124, foot_y - 300, 248, 306, foot_y - 6, clip);
                blit_silhouette_shadow(pix, parts, 0, 0, 160, 192, sx - 118, foot_y - 114, 94, 128, foot_y + 4, clip);
                blit_silhouette_shadow(pix, parts, 0, 0, 160, 192, sx + 24, foot_y - 114, 94, 128, foot_y + 4, clip);
            }
        }
    }

    // Exact silhouette-projected shadows for ALL Outer, Inner, and Mid-Wall Bastion Towers + Gatehouse!
    if let Some((_bx0, _by0, _bx1, _by1)) = a.wall_bbox {
        for ty in y0..y1 {
            for tx in x0..x1 {
                let tk = a.tower_cells[ty * DIM + tx];
                if tk == 0 {
                    continue;
                }
                let cx = (tx as i32 - cam.x as i32) * CELL_PX as i32 + CELL_PX as i32 / 2;
                let foot_y = (ty as i32 - cam.y as i32) * CELL_PX as i32 + CELL_PX as i32 + 12;
                let sc = match tk {
                    1 => if a.level >= 4 { 1.06 } else { 1.0 },
                    2 => 0.88,
                    _ => 0.90,
                };
                match a.level {
                    0 => {
                        let (w, h) = ((148.0 * sc) as i32, (178.0 * sc) as i32);
                        blit_silhouette_shadow(pix, parts, 2 * 160, 0, 160, 192, cx - w / 2, foot_y - h, w, h, foot_y - 8, clip);
                    }
                    1 => {
                        let (w, h) = ((158.0 * sc) as i32, (192.0 * sc) as i32);
                        blit_silhouette_shadow(pix, wood, 3 * 256 + 44, 0, 168, 256, cx - w / 2, foot_y - h + 2, w, h, foot_y - 8, clip);
                    }
                    2 => {
                        let (w, h) = ((156.0 * sc) as i32, (188.0 * sc) as i32);
                        blit_silhouette_shadow(pix, parts, 160, 0, 160, 192, cx - w / 2, foot_y - h, w, h, foot_y - 8, clip);
                    }
                    _ => {
                        let (w, h) = ((162.0 * sc) as i32, (194.0 * sc) as i32);
                        blit_silhouette_shadow(pix, parts, 0, 0, 160, 192, cx - w / 2, foot_y - h, w, h, foot_y - 8, clip);
                    }
                }
            }
        }

        if let Some((gx0, gcols, gy)) = a.gate_rect {
            let sx = (gx0 as i32 - cam.x as i32) * CELL_PX as i32;
            let sy = (gy as i32 - cam.y as i32) * CELL_PX as i32;
            let center_x = sx + (gcols * CELL_PX) as i32 / 2;
            if a.stone {
                let gw = if a.level >= 3 { (gcols * CELL_PX) as i32 + 20 } else { (CELL_PX as f32 * 2.55) as i32 };
                let gh = (gw as f32 * 0.78) as i32;
                let foot_y = sy + CELL_PX as i32 + 14;
                blit_silhouette_shadow(pix, stone_sheet, 2 * 256, 0, 256, 212, center_x - gw / 2, foot_y - gh, gw, gh, foot_y - 8, clip);
            } else {
                let gw = CELL_PX as f32 * 2.28;
                paint.set_color(Color::from_rgba8(16, 20, 16, 102));
                clipped_fill_rect(
                    pix,
                    center_x as f32 - gw * 0.5 + 20.0,
                    sy as f32 + 16.0,
                    gw + 14.0,
                    CELL_PX as f32 + 16.0,
                    &paint,
                    clip,
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// PASS 5: Row-by-Row Depth-Sorted Walls, Breaches, Towers, Gatehouse & Keep
// ---------------------------------------------------------------------------

fn render_fortifications(
    pix: &mut Pixmap,
    field: &Battlefield,
    siege: &SiegeState,
    a: &SiegeAnalysis,
    cam: Camera,
    defender_team: Colour,
    clip: (i32, i32, i32, i32),
) {
    let stone_sheet = art_pack::prop_siege_stone();
    let wood_sheet = art_pack::prop_siege_wood();
    let parts_sheet = art_pack::prop_siege_parts();

    let wall_tint: [f32; 3] = match a.level {
        0 => [1.00, 0.98, 0.94],
        1 => [0.98, 0.96, 0.92],
        2 => [0.91, 0.94, 0.99],
        3 => [1.00, 0.99, 0.96],
        _ => [1.05, 1.01, 0.91],
    };
    let tower_tint: [f32; 3] = match a.level {
        0 => [1.00, 0.98, 0.94],
        1 => [0.98, 0.98, 0.98],
        2 => [0.96, 0.98, 1.02],
        3 => [1.06, 1.01, 0.92],
        _ => [1.11, 1.04, 0.89],
    };

    let (bx0, by0, bx1, by1) = a.wall_bbox.unwrap_or((DIM, DIM, 0, 0));
    let has_castle = bx0 <= bx1 && by0 <= by1;
    let mid_x = (bx0 + bx1) / 2;

    let y_start = cam.y.saturating_sub(2);
    let y_end = (cam.y + VIEW_ROWS + 3).min(DIM);
    let x_start = cam.x.saturating_sub(2);
    let x_end = (cam.x + VIEW_COLS + 3).min(DIM);

    let is_wall_like = |x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || x >= DIM as isize || y >= DIM as isize {
            return false;
        }
        let idx = y as usize * DIM + x as usize;
        a.intact_wall[idx] || a.breached_wall[idx]
    };

    for my in y_start..y_end {
        // 1) Render wall cells & breach ruins along row `my`
        for mx in x_start..x_end {
            let i = my * DIM + mx;
            let sx = (mx as i32 - cam.x as i32) * CELL_PX as i32;
            let sy = (my as i32 - cam.y as i32) * CELL_PX as i32;

            // On Levels 3-4, let the south wall run right into the outer edges of the flanking
            // gatehouse towers (skip ONLY the inner archway columns `gx0 + 1 .. gx0 + gcols - 1`)!
            let in_gate_flank = a.gate_rect.is_some_and(|(gx0, gcols, gy)| {
                a.level >= 3 && my == gy && (mx == gx0 || mx == gx0 + gcols - 1)
            });
            if let Some((gx0, gcols, gy)) = a.gate_rect {
                if a.level >= 3 && my == gy && mx > gx0 && mx + 1 < gx0 + gcols {
                    continue;
                }
            }

            if a.intact_wall[i] || in_gate_flank {
                let has_w = is_wall_like(mx as isize - 1, my as isize);
                let has_e = is_wall_like(mx as isize + 1, my as isize);
                let has_n = is_wall_like(mx as isize, my as isize - 1);
                let has_s = is_wall_like(mx as isize, my as isize + 1);
                let vertical = !in_gate_flank && (has_n || has_s) && !(has_w && has_e);
                let east_side = has_castle && mx > mid_x;

                if vertical {
                    if a.stone {
                        // Seamless interior band `y = 24..248` (224px) of `prop-siege-stone` cell 1 -> ZERO gaps!
                        blit_tiled_wall_vertical(
                            pix,
                            stone_sheet,
                            1,
                            82,
                            174,
                            24,
                            248,
                            sx,
                            sy,
                            CELL_PX as i32,
                            CELL_PX as i32,
                            (my * CELL_PX) as i32,
                            false,
                            wall_tint,
                            clip,
                        );
                    } else {
                        // Seamless interior band `y = 32..244` (212px) of `prop-siege-wood` cell 1 -> ZERO gaps!
                        blit_tiled_wall_vertical(
                            pix,
                            wood_sheet,
                            1,
                            93,
                            162,
                            32,
                            244,
                            sx + 5,
                            sy,
                            CELL_PX as i32 - 10,
                            CELL_PX as i32,
                            (my * CELL_PX) as i32,
                            east_side,
                            wall_tint,
                            clip,
                        );
                    }
                } else if a.stone {
                    blit_tiled_wall_horizontal(
                        pix,
                        stone_sheet,
                        0,
                        118,
                        256,
                        sx,
                        sy - 18,
                        CELL_PX as i32,
                        CELL_PX as i32 + 22,
                        (mx * CELL_PX) as i32,
                        wall_tint,
                        clip,
                    );
                } else {
                    blit_tiled_wall_horizontal(
                        pix,
                        wood_sheet,
                        0,
                        145,
                        256,
                        sx,
                        sy - 10,
                        CELL_PX as i32,
                        CELL_PX as i32 + 14,
                        (mx * CELL_PX) as i32,
                        wall_tint,
                        clip,
                    );
                }

                // Catapult damage cracks ONLY when `terrain > id::OPEN` (1)!
                let dmg_steps = field.cells[i].terrain.saturating_sub(id::OPEN);
                if dmg_steps > 0 && !in_gate_flank {
                    draw_wall_cracks(
                        pix,
                        sx as f32,
                        (sy - 14) as f32,
                        CELL_PX as f32,
                        (CELL_PX + 18) as f32,
                        dmg_steps,
                        a.stone,
                        mx,
                        my,
                    );
                }
            } else if a.breached_wall[i] {
                if a.stone {
                    let breach_w = mx > 0 && a.breached_wall[my * DIM + (mx - 1)];
                    let breach_e = mx + 1 < DIM && a.breached_wall[my * DIM + (mx + 1)];
                    // Crop left/right intact shoulder if adjacent cell is ALSO breached so multi-cell
                    // breaches merge into one wide, natural crumbled rubble opening!
                    let src_x0 = if breach_w { 68 } else { 0 };
                    let src_x1 = if breach_e { 188 } else { 256 };
                    let flip = ((mx + my) & 1) != 0 && !(breach_w ^ breach_e);
                    blit_sprite_tinted(
                        pix,
                        stone_sheet,
                        3 * 256 + src_x0,
                        68,
                        src_x1 - src_x0,
                        256 - 68,
                        sx - if breach_w { 6 } else { 10 },
                        sy - 12,
                        CELL_PX as i32 + if breach_w && breach_e { 12 } else { 18 },
                        CELL_PX as i32 + 18,
                        wall_tint,
                        flip,
                        clip,
                    );
                    draw_stone_rubble_scatter(pix, sx as f32, sy as f32, mx, my);
                } else {
                    draw_wood_breach_ruins(pix, sx as f32, sy as f32, mx, my);
                }
            }
        }

        // 2) ALL outer corners, inner concentric corners, inner gate flanking towers & mid-wall bastions on row `my`
        if has_castle {
            for mx in x_start..x_end {
                let tk = a.tower_cells[my * DIM + mx];
                if tk == 0 {
                    continue;
                }
                let sx = (mx as i32 - cam.x as i32) * CELL_PX as i32;
                let sy = (my as i32 - cam.y as i32) * CELL_PX as i32;
                let sc = match tk {
                    1 => if a.level >= 4 { 1.06 } else { 1.0 },
                    2 => 0.88,
                    _ => 0.90,
                };
                draw_scaled_tower(pix, parts_sheet, wood_sheet, a.level, sx, sy, sc, tower_tint, clip);
            }
        }

        // 3) Central Keep centered on `keep_pos`
        if let Some((kx, ky)) = a.keep_pos {
            if my == ky {
                let sx = (kx as i32 - cam.x as i32) * CELL_PX as i32;
                let sy = (ky as i32 - cam.y as i32) * CELL_PX as i32;
                draw_central_keep(pix, parts_sheet, a.level, sx, sy, tower_tint, defender_team, clip);
            }
        }

        // 4) South Gatehouse on row `gy`
        if let Some((gx0, gcols, gy)) = a.gate_rect {
            if my == gy {
                let sx = (gx0 as i32 - cam.x as i32) * CELL_PX as i32;
                let sy = (gy as i32 - cam.y as i32) * CELL_PX as i32;
                draw_gatehouse(pix, stone_sheet, siege, a, sx, sy, gcols, cam, wall_tint, clip);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_scaled_tower(
    pix: &mut Pixmap,
    parts: &RawImage,
    wood: &RawImage,
    level: u8,
    cell_x: i32,
    cell_y: i32,
    scale: f32,
    tint: [f32; 3],
    clip: (i32, i32, i32, i32),
) {
    match level {
        0 => {
            let w = (148.0 * scale) as i32;
            let h = (178.0 * scale) as i32;
            let dx = cell_x + CELL_PX as i32 / 2 - w / 2;
            let dy = cell_y + CELL_PX as i32 + 12 - h;
            blit_sprite_tinted(pix, parts, 2 * 160, 0, 160, 192, dx, dy, w, h, tint, false, clip);
        }
        1 => {
            let w = (158.0 * scale) as i32;
            let h = (192.0 * scale) as i32;
            let dx = cell_x + CELL_PX as i32 / 2 - w / 2;
            let dy = cell_y + CELL_PX as i32 + 14 - h;
            blit_sprite_tinted(pix, wood, 3 * 256 + 44, 0, 168, 256, dx, dy, w, h, tint, false, clip);
        }
        2 => {
            let w = (156.0 * scale) as i32;
            let h = (188.0 * scale) as i32;
            let dx = cell_x + CELL_PX as i32 / 2 - w / 2;
            let dy = cell_y + CELL_PX as i32 + 12 - h;
            blit_sprite_tinted(pix, parts, 160, 0, 160, 192, dx, dy, w, h, tint, false, clip);
        }
        _ => {
            draw_round_bastion(pix, parts, cell_x, cell_y, scale, tint, clip);
        }
    }
}

/// PASS 1.5: Textured stone/timber staircases (`stair_cell`), subtle feathered processional
/// courtyard path, and natural aerial countryside trees along the outer castle flanks.
fn render_courtyard_and_countryside(
    pix: &mut Pixmap,
    a: &SiegeAnalysis,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    let Some((bx0, by0, bx1, by1)) = a.wall_bbox else { return };
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    let rock = art_pack::rock();
    let oak = art_pack::ui_oak();
    let earth = art_pack::earth();
    let pitch = VIEW_PW;
    let base_tx = (cam.x * CELL_PX) as i32;
    let base_ty = (cam.y * CELL_PX) as i32;

    // 1) Subtle, feathered textured walkway connecting South Gate -> Inner Gate -> Central Keep
    if let (Some((_kx, ky)), Some((gx0, gcols, gy))) = (a.keep_pos, a.gate_rect) {
        let road_cx = (gx0 as f32 + gcols as f32 * 0.5) * CELL_PX as f32 - (cam.x * CELL_PX) as f32;
        let half_w = CELL_PX as f32 * 0.82;
        let sy0 = ((ky as i32 + 1) * CELL_PX as i32 - (cam.y * CELL_PX) as i32).max(clip.1);
        let sy1 = (gy as i32 * CELL_PX as i32 - (cam.y * CELL_PX) as i32).min(clip.3);
        let sx0 = ((road_cx - half_w) as i32).max(clip.0);
        let sx1 = ((road_cx + half_w) as i32).min(clip.2);
        if sy1 > sy0 && sx1 > sx0 {
            let data = pix.data_mut();
            for py in sy0..sy1 {
                let ty = base_ty + py;
                let row_off = py as usize * pitch;
                for px in sx0..sx1 {
                    let tx = base_tx + px;
                    let edge = (1.0 - ((px as f32 - road_cx).abs() / half_w)).clamp(0.0, 1.0);
                    let w = (edge * 3.0).clamp(0.0, 1.0) * 0.42;
                    let (tr, tg, tb) = if a.stone {
                        let rk = rock.sample_u8(tx, ty);
                        let joint = if ty.rem_euclid(32) < 2 || (tx + (ty / 32) * 14).rem_euclid(32) < 2 {
                            0.78
                        } else {
                            1.06
                        };
                        (f32::from(rk[0]) * joint, f32::from(rk[1]) * joint, f32::from(rk[2]) * joint * 0.96)
                    } else {
                        let ea = earth.sample_u8(tx, ty);
                        (f32::from(ea[0]) * 1.08, f32::from(ea[1]) * 1.02, f32::from(ea[2]) * 0.90)
                    };
                    let di = (row_off + px as usize) * 4;
                    let inv = 1.0 - w;
                    data[di] = (f32::from(data[di]) * inv + tr.clamp(0.0, 255.0) * w) as u8;
                    data[di + 1] = (f32::from(data[di + 1]) * inv + tg.clamp(0.0, 255.0) * w) as u8;
                    data[di + 2] = (f32::from(data[di + 2]) * inv + tb.clamp(0.0, 255.0) * w) as u8;
                    data[di + 3] = 255;
                }
            }
        }
    }

    // 2) Carved textured stone / timber courtyard staircases on `a.stair_cell` tiles
    let y0 = cam.y.saturating_sub(1);
    let y1 = (cam.y + VIEW_ROWS + 1).min(DIM);
    let x0 = cam.x.saturating_sub(1);
    let x1 = (cam.x + VIEW_COLS + 1).min(DIM);
    for my in y0..y1 {
        for mx in x0..x1 {
            if !a.stair_cell[my * DIM + mx] {
                continue;
            }
            let sx = (mx as i32 - cam.x as i32) * CELL_PX as i32;
            let sy = (my as i32 - cam.y as i32) * CELL_PX as i32;
            let rx0 = (sx + 6).max(clip.0);
            let ry0 = (sy + 6).max(clip.1);
            let rx1 = (sx + CELL_PX as i32 - 6).min(clip.2);
            let ry1 = (sy + CELL_PX as i32 - 6).min(clip.3);
            if rx0 >= rx1 || ry0 >= ry1 {
                continue;
            }
            let walk_w = mx > 0 && a.rampart_walk[my * DIM + mx - 1];
            let walk_e = mx + 1 < DIM && a.rampart_walk[my * DIM + mx + 1];
            let horiz = walk_w || walk_e;
            let data = pix.data_mut();
            for py in ry0..ry1 {
                let ly = py - sy;
                let ty = base_ty + py;
                let row_off = py as usize * pitch;
                for px in rx0..rx1 {
                    let lx = px - sx;
                    let tx = base_tx + px;
                    let step_pos = if horiz { lx } else { ly };
                    let tread = (step_pos % 16) as f32 / 16.0;
                    let shade = if tread < 0.16 { 0.56 } else if tread < 0.34 { 1.12 } else { 0.94 };
                    let (r, g, b) = if a.stone {
                        let c = rock.sample_u8(tx, ty);
                        (
                            (f32::from(c[0]) * 0.4 + 132.0 * 0.6) * shade,
                            (f32::from(c[1]) * 0.4 + 124.0 * 0.6) * shade,
                            (f32::from(c[2]) * 0.4 + 108.0 * 0.6) * shade,
                        )
                    } else {
                        let c = oak.sample_u8(tx, ty);
                        (
                            (f32::from(c[0]) * 1.18 + 20.0) * shade,
                            (f32::from(c[1]) * 1.10 + 14.0) * shade,
                            (f32::from(c[2]) * 0.98 + 8.0) * shade,
                        )
                    };
                    let di = (row_off + px as usize) * 4;
                    data[di] = r.clamp(0.0, 255.0) as u8;
                    data[di + 1] = g.clamp(0.0, 255.0) as u8;
                    data[di + 2] = b.clamp(0.0, 255.0) as u8;
                    data[di + 3] = 255;
                }
            }
        }
    }

    // 3) Natural surrounding siege countryside: lush aerial oak/pine canopy clusters along far outer flanks
    let canopy = art_pack::canopy();
    let mut tree_spots = Vec::new();
    let moat_pad = if a.level >= 2 { 5usize } else { 4usize };
    let west_x = bx0.saturating_sub(moat_pad);
    let east_x = (bx1 + moat_pad).min(DIM - 3);
    for (idx, dy) in [0usize, 4, 9, 14, 19].into_iter().enumerate() {
        let ty = (by0 + dy).min(by1 + 2);
        if west_x >= 3 {
            tree_spots.push((west_x - (idx % 3), ty, 1.0 + (idx % 2) as f32 * 0.22));
        }
        if east_x + 2 < DIM {
            tree_spots.push((east_x + ((idx + 1) % 3), ty, 1.0 + ((idx + 1) % 2) as f32 * 0.22));
        }
    }
    for (tcx, tcy, sc) in tree_spots {
        if a.water_raw[tcy * DIM + tcx] || a.bailey[tcy * DIM + tcx] > 0.2 {
            continue;
        }
        let sx = (tcx as i32 - cam.x as i32) * CELL_PX as i32 + CELL_PX as i32 / 2;
        let sy = (tcy as i32 - cam.y as i32) * CELL_PX as i32 + CELL_PX as i32 / 2;
        let rad = (54.0 * sc) as i32;
        if sx + rad + 20 < clip.0 || sx - rad > clip.2 || sy + rad + 20 < clip.1 || sy - rad > clip.3 {
            continue;
        }
        if let Some(p) = PathBuilder::from_circle(sx as f32 + 12.0, sy as f32 + 12.0, rad as f32 * 0.92) {
            paint.set_color(Color::from_rgba8(14, 24, 14, 96));
            pix.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
        let x0 = (sx - rad).max(clip.0);
        let y0 = (sy - rad).max(clip.1);
        let x1 = (sx + rad).min(clip.2);
        let y1 = (sy + rad).min(clip.3);
        let data = pix.data_mut();
        for py in y0..y1 {
            let dy = (py - sy) as f32 / rad as f32;
            let row = py as usize * pitch;
            for px in x0..x1 {
                let dx = (px - sx) as f32 / rad as f32;
                let ang = dy.atan2(dx);
                let edge_wobble = 0.88 + 0.12 * (ang * 5.0 + tcx as f32).sin();
                let dist = dx.hypot(dy) / edge_wobble;
                if dist > 1.0 {
                    continue;
                }
                let cp = canopy.sample_u8(px + tcx as i32 * 19, py + tcy as i32 * 23);
                let sun = (1.12 - (dx + dy) * 0.24 - dist * 0.16).clamp(0.62, 1.18);
                let a_edge = ((1.0 - dist) * 5.0).clamp(0.0, 1.0);
                let di = (row + px as usize) * 4;
                let inv = 1.0 - a_edge;
                data[di] = (f32::from(data[di]) * inv + (f32::from(cp[0]) * sun).clamp(0.0, 255.0) * a_edge) as u8;
                data[di + 1] = (f32::from(data[di + 1]) * inv + (f32::from(cp[1]) * sun).clamp(0.0, 255.0) * a_edge) as u8;
                data[di + 2] = (f32::from(data[di + 2]) * inv + (f32::from(cp[2]) * sun).clamp(0.0, 255.0) * a_edge) as u8;
                data[di + 3] = 255;
            }
        }
    }
}

fn draw_round_bastion(
    pix: &mut Pixmap,
    parts: &RawImage,
    cell_x: i32,
    cell_y: i32,
    scale: f32,
    tint: [f32; 3],
    clip: (i32, i32, i32, i32),
) {
    let w = (162.0 * scale) as i32;
    let h = (194.0 * scale) as i32;
    let dx = cell_x + CELL_PX as i32 / 2 - w / 2;
    let dy = cell_y + CELL_PX as i32 + 12 - h;
    blit_sprite_tinted(pix, parts, 0, 0, 160, 192, dx, dy, w, h, tint, false, clip);
}

fn draw_central_keep(
    pix: &mut Pixmap,
    parts: &RawImage,
    level: u8,
    cell_x: i32,
    cell_y: i32,
    tint: [f32; 3],
    _defender_team: Colour,
    clip: (i32, i32, i32, i32),
) {
    let cx = cell_x + CELL_PX as i32 / 2;
    let foot_y = cell_y + CELL_PX as i32 + 18;
    match level {
        0 => {
            let w = 224;
            let h = 212;
            blit_sprite_tinted(pix, parts, 3 * 160, 28, 160, 164, cx - w / 2, foot_y - h, w, h, tint, false, clip);
        }
        1 => {
            let w = 192;
            let h = 232;
            let keep_tint = [0.94, 0.96, 1.00];
            blit_sprite_tinted(pix, parts, 160, 0, 160, 192, cx - w / 2, foot_y - h, w, h, keep_tint, false, clip);
        }
        2 => {
            let w = 214;
            let h = 258;
            blit_sprite_tinted(pix, parts, 160, 0, 160, 192, cx - w / 2, foot_y - h, w, h, tint, false, clip);
        }
        3 => {
            let w = 228;
            let h = 274;
            blit_sprite_tinted(pix, parts, 160, 0, 160, 192, cx - w / 2, foot_y - h, w, h, tint, false, clip);
        }
        _ => {
            let wing_w = 112;
            let wing_h = 148;
            blit_sprite_tinted(pix, parts, 0, 0, 160, 192, cx - 122, foot_y - wing_h - 32, wing_w, wing_h, tint, false, clip);
            blit_sprite_tinted(pix, parts, 0, 0, 160, 192, cx + 10, foot_y - wing_h - 32, wing_w, wing_h, tint, false, clip);
            let w = 248;
            let h = 306;
            blit_sprite_tinted(pix, parts, 160, 0, 160, 192, cx - w / 2, foot_y - h + 6, w, h, tint, false, clip);
            let fw = 94;
            let fh = 128;
            blit_sprite_tinted(pix, parts, 0, 0, 160, 192, cx - 118, foot_y - fh + 14, fw, fh, tint, false, clip);
            blit_sprite_tinted(pix, parts, 0, 0, 160, 192, cx + 24, foot_y - fh + 14, fw, fh, tint, false, clip);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_gatehouse(
    pix: &mut Pixmap,
    stone_sheet: &RawImage,
    siege: &SiegeState,
    a: &SiegeAnalysis,
    sx: i32,
    sy: i32,
    gcols: usize,
    cam: Camera,
    tint: [f32; 3],
    clip: (i32, i32, i32, i32),
) {
    let span_w = (gcols * CELL_PX) as i32;
    let center_x = sx + span_w / 2;

    if a.stone {
        let gw = if a.level >= 3 {
            span_w + 20
        } else {
            (CELL_PX as f32 * 2.55) as i32
        };
        let gh = (gw as f32 * 0.78) as i32;
        let dx = center_x - gw / 2;
        let dy = sy + CELL_PX as i32 + 16 - gh;

        blit_stone_gatehouse_clean(pix, stone_sheet, dx, dy, gw, gh, tint, clip);

        let arch_x = dx as f32 + gw as f32 * 0.375;
        let arch_w = gw as f32 * 0.25;
        let arch_y = dy as f32 + gh as f32 * 0.48;
        let arch_h = gh as f32 * 0.42;

        let gate_dmg = (siege.gate_hits as f32 / siege::GATE_HITS as f32).clamp(0.0, 1.0);
        match a.gate_state {
            GateState::DrawbridgeRaised | GateState::IntactNoBridge => {
                // Textured oak gate leaf inside archway (world-locked coordinates)
                fill_textured_oak_rect(pix, arch_x, arch_y + 12.0, arch_w, arch_h - 14.0, true, cam, clip);
                let mut paint = Paint { anti_alias: true, ..Default::default() };
                paint.set_color(Color::from_rgba8(44, 44, 48, 240));
                for frac in [0.28f32, 0.56, 0.82] {
                    let by = arch_y + 12.0 + (arch_h - 14.0) * frac;
                    clipped_fill_rect(pix, arch_x + 2.0, by, arch_w - 4.0, 5.0, &paint, clip);
                }
                if a.gate_state == GateState::DrawbridgeRaised {
                    let mut stroke = Stroke::default();
                    stroke.width = 3.5;
                    paint.set_color(Color::from_rgba8(38, 38, 42, 245));
                    for &(x0, x1) in &[
                        (arch_x - 3.0, arch_x + 4.0),
                        (arch_x + arch_w + 3.0, arch_x + arch_w - 4.0),
                    ] {
                        let mut pb = PathBuilder::new();
                        pb.move_to(x0, arch_y - 12.0);
                        pb.line_to(x1, arch_y + arch_h - 8.0);
                        if let Some(p) = pb.finish() {
                            pix.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
                        }
                    }
                }
                if gate_dmg > 0.08 {
                    draw_gate_splinters(pix, arch_x, arch_y + 12.0, arch_w, arch_h - 14.0, gate_dmg);
                }
            }
            GateState::Breached => {
                let mut paint = Paint { anti_alias: true, ..Default::default() };
                paint.set_color(Color::from_rgba8(18, 16, 16, 215));
                clipped_fill_rect(pix, arch_x + 4.0, arch_y + 14.0, arch_w - 8.0, arch_h - 16.0, &paint, clip);
                draw_gate_splinters(pix, arch_x, arch_y + 12.0, arch_w, arch_h - 14.0, 1.0);
            }
            GateState::DrawbridgeLowered | GateState::None => {}
        }
    } else {
        // Textured timber-framed gatehouse aligned cleanly with the south wooden palisade!
        let gw = CELL_PX as f32 * 2.28;
        let gh = CELL_PX as f32 * 1.48;
        let gx = center_x as f32 - gw * 0.5;
        let gy = (sy + CELL_PX as i32 + 8) as f32 - gh;
        let gate_dmg = (siege.gate_hits as f32 / siege::GATE_HITS as f32).clamp(0.0, 1.0);
        draw_wooden_gatehouse(pix, gx, gy, gw, gh, a.gate_state == GateState::Breached, gate_dmg, cam, clip);
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_textured_oak_rect(
    pix: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    vertical_planks: bool,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    let oak = art_pack::ui_oak();
    let base_tx = (cam.x * CELL_PX) as i32;
    let base_ty = (cam.y * CELL_PX) as i32;
    let orig_x = x.floor() as i32;
    let orig_y = y.floor() as i32;
    let x0 = orig_x.max(clip.0);
    let y0 = orig_y.max(clip.1);
    let x1 = ((x + w).ceil() as i32).min(clip.2);
    let y1 = ((y + h).ceil() as i32).min(clip.3);
    let pitch = pix.width() as usize;
    let data = pix.data_mut();
    for py in y0..y1 {
        let row_off = py as usize * pitch;
        let wty = base_ty + py;
        for px in x0..x1 {
            let wtx = base_tx + px;
            let o = oak.sample_u8(wtx, wty);
            let seam = if vertical_planks {
                (px - orig_x).rem_euclid(14) < 2
            } else {
                (py - orig_y).rem_euclid(12) < 2
            };
            let s = if seam { 0.58 } else { 1.0 };
            let r = (f32::from(o[0]) * 1.35 + 22.0) * s;
            let g = (f32::from(o[1]) * 1.24 + 14.0) * s;
            let b = (f32::from(o[2]) * 1.12 + 6.0) * s;
            let di = (row_off + px as usize) * 4;
            data[di] = r.clamp(0.0, 255.0) as u8;
            data[di + 1] = g.clamp(0.0, 255.0) as u8;
            data[di + 2] = b.clamp(0.0, 255.0) as u8;
            data[di + 3] = 255;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_wooden_gatehouse(
    pix: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    breached: bool,
    gate_dmg: f32,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    let oak = art_pack::ui_oak();
    let base_tx = (cam.x * CELL_PX) as i32;
    let base_ty = (cam.y * CELL_PX) as i32;

    let pier_w = w * 0.25;
    for &px in &[x + 4.0, x + w - pier_w - 4.0] {
        fill_textured_oak_rect(pix, px, y + h * 0.28, pier_w, h * 0.72, true, cam, clip);
        paint.set_color(Color::from_rgba8(62, 42, 22, 240));
        for frac in [0.46f32, 0.84] {
            clipped_fill_rect(pix, px - 1.0, y + h * frac, pier_w + 2.0, 7.0, &paint, clip);
        }
        paint.set_color(Color::from_rgba8(24, 16, 10, 130));
        clipped_fill_rect(pix, px + pier_w - 5.0, y + h * 0.36, 5.0, h * 0.64, &paint, clip);
    }

    let door_x = x + pier_w + 4.0;
    let door_w = w - pier_w * 2.0 - 8.0;
    let door_y = y + h * 0.42;
    let door_h = h * 0.58;
    if breached {
        paint.set_color(Color::from_rgba8(24, 18, 14, 228));
        clipped_fill_rect(pix, door_x, door_y, door_w, door_h, &paint, clip);
        draw_gate_splinters(pix, door_x, door_y, door_w, door_h, 1.0);
    } else {
        fill_textured_oak_rect(pix, door_x, door_y, door_w, door_h, true, cam, clip);
        paint.set_color(Color::from_rgba8(22, 14, 10, 145));
        clipped_fill_rect(pix, door_x, door_y, door_w, 12.0, &paint, clip);
        paint.set_color(Color::from_rgba8(38, 24, 12, 240));
        clipped_fill_rect(pix, door_x + door_w * 0.5 - 2.0, door_y, 4.0, door_h, &paint, clip);
        paint.set_color(Color::from_rgba8(44, 42, 46, 240));
        for frac in [0.24f32, 0.72] {
            clipped_fill_rect(pix, door_x + 3.0, door_y + door_h * frac, door_w - 6.0, 5.5, &paint, clip);
        }
        let mut stroke = Stroke::default();
        stroke.width = 2.4;
        for &hx in &[door_x + door_w * 0.5 - 11.0, door_x + door_w * 0.5 + 11.0] {
            if let Some(r) = Rect::from_xywh(hx - 4.5, door_y + door_h * 0.48 - 4.5, 9.0, 9.0) {
                if let Some(p) = PathBuilder::from_oval(r) {
                    pix.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
                }
            }
        }
        if gate_dmg > 0.08 {
            draw_gate_splinters(pix, door_x, door_y, door_w, door_h, gate_dmg);
        }
    }

    let roof_h = h * 0.44;
    paint.set_color(Color::from_rgba8(32, 20, 12, 215));
    clipped_fill_rect(pix, x - 3.0, y + roof_h - 3.0, w + 6.0, 11.0, &paint, clip);

    let rx0 = (x.floor() as i32).max(clip.0);
    let ry0 = (y.floor() as i32).max(clip.1);
    let rx1 = ((x + w).ceil() as i32).min(clip.2);
    let ry1 = ((y + roof_h).ceil() as i32).min(clip.3);
    let pitch = pix.width() as usize;
    let data = pix.data_mut();
    let mid_ry = y + roof_h * 0.48;

    for py in ry0..ry1 {
        let ly = py as f32 - y;
        let is_north = (py as f32) < mid_ry;
        let course = (ly / 9.0).floor() as i32;
        let cy_in = ly - course as f32 * 9.0;
        let course_shade = if cy_in >= 7.5 { 0.54 } else if cy_in < 1.5 { 1.12 } else { 1.0 };
        let slope_lit = if is_north { 1.18 } else { 0.84 };
        let row_off = py as usize * pitch;
        let wty = base_ty + py;
        for px in rx0..rx1 {
            let wtx = base_tx + px;
            let sx_in = (wtx + (course & 1) * 7).rem_euclid(14);
            let shingle_var = 0.90 + ((hash_u32((wtx + (course & 1) * 7).div_euclid(14), course, 411) & 0x1f) as f32) * 0.006;
            let split = if sx_in == 0 { 0.68 } else { 1.0 };
            let o = oak.sample_u8(wtx * 2, wty * 2);
            let mut r = (f32::from(o[0]) * 1.44 + 28.0) * slope_lit * course_shade * shingle_var * split;
            let mut g = (f32::from(o[1]) * 1.32 + 20.0) * slope_lit * course_shade * shingle_var * split;
            let mut b = (f32::from(o[2]) * 1.16 + 10.0) * slope_lit * course_shade * shingle_var * split;
            if ((py as f32) - mid_ry).abs() < 3.0 {
                r = r * 0.35 + 186.0 * 0.65;
                g = g * 0.35 + 148.0 * 0.65;
                b = b * 0.35 + 98.0 * 0.65;
            }
            let di = (row_off + px as usize) * 4;
            data[di] = r.clamp(0.0, 255.0) as u8;
            data[di + 1] = g.clamp(0.0, 255.0) as u8;
            data[di + 2] = b.clamp(0.0, 255.0) as u8;
            data[di + 3] = 255;
        }
    }
}

// ---------------------------------------------------------------------------
// Progressive Wall Damage, Stone Rubble Scatter, Gate Splinters & Wood Breach
// ---------------------------------------------------------------------------

fn draw_wall_cracks(
    pix: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    dmg_steps: u8,
    stone: bool,
    mx: usize,
    my: usize,
) {
    let frac = (dmg_steps as f32 / 14.0).clamp(0.0, 1.0);
    let cracks = 2 + (frac * 5.0) as i32;
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    let mut stroke = Stroke::default();
    stroke.width = 2.0 + frac * 2.4;

    paint.set_color(Color::from_rgba8(26, 22, 20, (148.0 + frac * 100.0) as u8));
    for k in 0..cracks {
        let h0 = hash_f32(mx as i32 * 13 + k, my as i32 * 7, 501);
        let h1 = hash_f32(mx as i32 * 19 + k, my as i32 * 11, 509);
        let sx = x + w * (0.14 + h0 * 0.72);
        let sy = y + h * (0.16 + h1 * 0.28);
        let mut pb = PathBuilder::new();
        pb.move_to(sx, sy);
        let mx1 = sx + (h1 - 0.5) * 26.0;
        let my1 = sy + h * (0.20 + frac * 0.18);
        let ex = mx1 + (h0 - 0.5) * 28.0;
        let ey = (my1 + h * (0.18 + frac * 0.24)).min(y + h - 4.0);
        pb.line_to(mx1, my1);
        pb.line_to(ex, ey);
        if let Some(p) = pb.finish() {
            pix.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    }

    if frac > 0.35 {
        let count = ((frac - 0.30) * 16.0) as i32;
        for k in 0..count {
            let rx = x + hash_f32(mx as i32 * 31 + k, my as i32, 611) * (w - 10.0);
            let ry = y + h - 18.0 + hash_f32(mx as i32, my as i32 * 29 + k, 619) * 16.0;
            let sz = 5.0 + hash_f32(k, mx as i32 + my as i32, 631) * 7.5;
            if stone {
                paint.set_color(Color::from_rgba8(168, 152, 124, 240));
            } else {
                paint.set_color(Color::from_rgba8(82, 54, 30, 240));
            }
            if let Some(r) = Rect::from_xywh(rx, ry, sz, sz * 0.72) {
                pix.fill_rect(r, &paint, Transform::identity(), None);
            }
        }
    }
}

fn draw_stone_rubble_scatter(pix: &mut Pixmap, x: f32, y: f32, mx: usize, my: usize) {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    for k in 0..10 {
        let h0 = hash_f32(mx as i32 * 23 + k, my as i32 * 13, 661);
        let h1 = hash_f32(mx as i32 * 17 + k, my as i32 * 31, 673);
        let rx = x - 8.0 + h0 * (CELL_PX as f32 + 12.0);
        let ry = y + 48.0 + h1 * 56.0;
        let rw = 8.0 + hash_f32(k, mx as i32, 683) * 10.0;
        let rh = rw * 0.68;
        paint.set_color(Color::from_rgba8(24, 22, 18, 130));
        if let Some(r) = Rect::from_xywh(rx + 2.5, ry + 3.0, rw, rh) {
            pix.fill_rect(r, &paint, Transform::identity(), None);
        }
        let lit = if k % 2 == 0 { [186, 170, 140] } else { [148, 136, 114] };
        paint.set_color(Color::from_rgba8(lit[0], lit[1], lit[2], 245));
        if let Some(r) = Rect::from_xywh(rx, ry, rw, rh) {
            pix.fill_rect(r, &paint, Transform::identity(), None);
        }
    }
}

fn draw_gate_splinters(pix: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, severity: f32) {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    let mut stroke = Stroke::default();
    stroke.width = 2.6;
    let count = (3.0 + severity * 7.0) as i32;
    for k in 0..count {
        let a = hash_f32(k * 17, 13, 811);
        let b = hash_f32(k * 23, 29, 823);
        let sx = x + a * w * 0.75 + 4.0;
        let sy = y + b * h * 0.75 + 4.0;
        paint.set_color(Color::from_rgba8(158, 118, 72, 230));
        let mut pb = PathBuilder::new();
        pb.move_to(sx, sy);
        pb.line_to(sx + (b - 0.5) * 28.0, sy + (a - 0.5) * 22.0);
        if let Some(p) = pb.finish() {
            pix.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    }
}

fn draw_wood_breach_ruins(pix: &mut Pixmap, x: f32, y: f32, mx: usize, my: usize) {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    let mut stroke = Stroke::default();

    for k in 0..10 {
        let h0 = hash_f32(mx as i32 * 19 + k, my as i32 * 7, 731);
        let h1 = hash_f32(mx as i32 * 11 + k, my as i32 * 23, 739);
        let h2 = hash_f32(k * 7, mx as i32 ^ my as i32, 743);
        let sx = x + 6.0 + h0 * (CELL_PX as f32 - 20.0);
        let sy = y + 10.0 + h1 * (CELL_PX as f32 - 20.0);
        let ang = (h2 - 0.5) * 2.4;
        let len = 26.0 + h0 * 24.0;
        let ex = sx + ang.cos() * len;
        let ey = sy + ang.sin() * len;

        stroke.width = 7.5;
        paint.set_color(Color::from_rgba8(22, 18, 14, 130));
        let mut pb = PathBuilder::new();
        pb.move_to(sx + 3.0, sy + 4.0);
        pb.line_to(ex + 3.0, ey + 4.0);
        if let Some(p) = pb.finish() {
            pix.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }

        stroke.width = 6.0;
        let col = if k % 3 == 0 { [54, 38, 24] } else { [116, 80, 44] };
        paint.set_color(Color::from_rgba8(col[0], col[1], col[2], 255));
        let mut pb = PathBuilder::new();
        pb.move_to(sx, sy);
        pb.line_to(ex, ey);
        if let Some(p) = pb.finish() {
            pix.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    }

    for &(stx, sty) in &[(x + 5.0, y + 36.0), (x + CELL_PX as f32 - 14.0, y + 40.0)] {
        paint.set_color(Color::from_rgba8(96, 66, 36, 255));
        if let Some(r) = Rect::from_xywh(stx, sty, 9.0, 26.0) {
            pix.fill_rect(r, &paint, Transform::identity(), None);
        }
        paint.set_color(Color::from_rgba8(176, 138, 88, 255));
        if let Some(r) = Rect::from_xywh(stx + 1.0, sty, 7.0, 5.0) {
            pix.fill_rect(r, &paint, Transform::identity(), None);
        }
    }
}

// ---------------------------------------------------------------------------
// PASS 6: Dynamic Overlays (Animated Keep Banners & Organic Glowing Fire)
// ---------------------------------------------------------------------------

fn render_dynamic_overlays(
    pix: &mut Pixmap,
    a: &SiegeAnalysis,
    cam: Camera,
    defender_team: Colour,
    tick: u32,
) {
    if let Some((kx, ky)) = a.keep_pos {
        let sx = (kx as i32 - cam.x as i32) * CELL_PX as i32 + CELL_PX as i32 / 2;
        let sy = (ky as i32 - cam.y as i32) * CELL_PX as i32 + CELL_PX as i32;
        let top_y = match a.level {
            0 => sy - 165,
            1 => sy - 208,
            2 => sy - 234,
            3 => sy - 248,
            _ => sy - 278,
        };
        let team_rgb = team_banner_rgb(defender_team);
        draw_waving_banner(pix, sx as f32, top_y as f32, 34.0, 18.0, team_rgb, tick, 0);

        if a.level >= 4 {
            draw_waving_banner(pix, (sx - 68) as f32, (top_y + 38) as f32, 24.0, 13.0, team_rgb, tick, 5);
            draw_waving_banner(pix, (sx + 68) as f32, (top_y + 38) as f32, 24.0, 13.0, team_rgb, tick, 11);
        }
    }

    if a.has_any_fire {
        let y0 = cam.y;
        let y1 = (cam.y + VIEW_ROWS).min(DIM);
        let x0 = cam.x;
        let x1 = (cam.x + VIEW_COLS).min(DIM);
        for my in y0..y1 {
            for mx in x0..x1 {
                if !a.burning[my * DIM + mx] {
                    continue;
                }
                let cx = ((mx as i32 - cam.x as i32) * CELL_PX as i32 + CELL_PX as i32 / 2) as f32;
                let cy = ((my as i32 - cam.y as i32) * CELL_PX as i32 + CELL_PX as i32 / 2) as f32;
                draw_animated_fire(pix, cx, cy, mx, my, tick);
            }
        }
    }
}

fn team_banner_rgb(team: Colour) -> [u8; 3] {
    match team {
        Colour::Red => [198, 42, 42],
        Colour::Blue => [48, 108, 206],
        Colour::Yellow => [218, 174, 38],
        Colour::Purple => [138, 62, 178],
        Colour::White => [228, 224, 212],
        Colour::Black => [42, 44, 52],
    }
}

fn draw_waving_banner(
    pix: &mut Pixmap,
    pole_x: f32,
    pole_bottom_y: f32,
    flag_w: f32,
    flag_h: f32,
    rgb: [u8; 3],
    tick: u32,
    phase_off: u32,
) {
    if pole_x < -40.0 || pole_x > VIEW_PW as f32 + 40.0 || pole_bottom_y < -40.0 || pole_bottom_y > VIEW_PH as f32 + 40.0 {
        return;
    }
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    let pole_top_y = pole_bottom_y - flag_h * 1.9;

    paint.set_color(Color::from_rgba8(68, 48, 28, 255));
    if let Some(r) = Rect::from_xywh(pole_x - 2.0, pole_top_y, 4.0, pole_bottom_y - pole_top_y) {
        pix.fill_rect(r, &paint, Transform::identity(), None);
    }
    fill_ellipse(pix, pole_x, pole_top_y - 2.0, 4.0, 4.0, Color::from_rgba8(232, 194, 78, 255));

    let t = (tick + phase_off) as f32 * 0.16;
    let w1 = t.sin() * 3.5;
    let w2 = (t - 1.3).sin() * 5.0;
    let mut pb = PathBuilder::new();
    pb.move_to(pole_x + 2.0, pole_top_y + 2.0);
    pb.quad_to(pole_x + flag_w * 0.5, pole_top_y + 2.0 + w1, pole_x + flag_w, pole_top_y + 4.0 + w2);
    pb.line_to(pole_x + flag_w * 0.78, pole_top_y + flag_h * 0.5 + w2 * 0.85);
    pb.line_to(pole_x + flag_w, pole_top_y + flag_h - 2.0 + w2);
    pb.quad_to(pole_x + flag_w * 0.5, pole_top_y + flag_h + w1, pole_x + 2.0, pole_top_y + flag_h);
    pb.close();
    if let Some(path) = pb.finish() {
        paint.set_color(Color::from_rgba8(rgb[0], rgb[1], rgb[2], 245));
        pix.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        let mut stroke = Stroke::default();
        stroke.width = 1.6;
        paint.set_color(Color::from_rgba8(236, 198, 86, 220));
        pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_animated_fire(pix: &mut Pixmap, cx: f32, cy: f32, mx: usize, my: usize, tick: u32) {
    let t = tick as f32 * 0.22 + (mx * 7 + my * 13) as f32;

    // Soft warm orange firelight glow cast onto the surrounding ground/stones
    fill_ellipse(pix, cx, cy + 4.0, 48.0, 34.0, Color::from_rgba8(245, 112, 22, 42));
    fill_ellipse(pix, cx, cy + 2.0, 30.0, 22.0, Color::from_rgba8(255, 152, 34, 68));

    // Billowing translucent dark-grey smoke plumes rising NW->NE
    for s in 0..4 {
        let phase = (t * 0.32 + s as f32 * 1.57).rem_euclid(6.28);
        let rise = (phase / 6.28) * 52.0;
        let drift = (t * 0.22 + s as f32 * 1.3).sin() * 12.0 + rise * 0.24;
        let rad = 11.0 + rise * 0.34;
        let alpha = ((1.0 - rise / 56.0) * 78.0).clamp(0.0, 82.0) as u8;
        fill_ellipse(pix, cx + drift, cy - 12.0 - rise, rad, rad * 0.72, Color::from_rgba8(34, 28, 26, alpha));
    }

    // Layered flickering organic flame plumes + bright incandescent core + flying sparks
    for k in 0..7 {
        let ox = (hash_f32(mx as i32 * 11 + k, my as i32, 901) - 0.5) * 44.0;
        let oy = (hash_f32(mx as i32, my as i32 * 17 + k, 907) - 0.5) * 28.0;
        let sway = (t * 1.1 + k as f32 * 1.4).sin() * 7.5;
        let fh = 22.0 + ((t * 1.4 + k as f32 * 2.1).sin() * 0.5 + 0.5) * 20.0;
        let fw = 8.0 + (k % 3) as f32 * 2.4;
        draw_flame_tongue(pix, cx + ox, cy + oy + 8.0, fw * 1.12, fh, sway, Color::from_rgba8(216, 56, 12, 168));
        draw_flame_tongue(pix, cx + ox, cy + oy + 8.0, fw * 0.76, fh * 0.78, sway * 0.8, Color::from_rgba8(248, 134, 24, 210));
        draw_flame_tongue(pix, cx + ox, cy + oy + 7.0, fw * 0.42, fh * 0.50, sway * 0.5, Color::from_rgba8(255, 232, 112, 238));
    }

    // Rising glowing ember sparks
    for k in 0..5 {
        let sp = (t * 0.75 + k as f32 * 1.9).rem_euclid(6.28) / 6.28;
        let sx = cx + (hash_f32(k * 7, mx as i32, 929) - 0.5) * 38.0 + (t + k as f32).sin() * 8.0;
        let sy = cy - 6.0 - sp * 54.0;
        let a = ((1.0 - sp) * 235.0) as u8;
        fill_ellipse(pix, sx, sy, 2.2, 2.2, Color::from_rgba8(255, 218, 96, a));
    }
}

fn draw_flame_tongue(pix: &mut Pixmap, bx: f32, by: f32, w: f32, h: f32, sway: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(bx - w, by);
    pb.cubic_to(
        bx - w * 1.05,
        by - h * 0.35,
        bx - w * 0.25 + sway * 0.6,
        by - h * 0.72,
        bx + sway,
        by - h,
    );
    pb.cubic_to(
        bx + w * 0.45 + sway * 0.5,
        by - h * 0.68,
        bx + w * 1.05,
        by - h * 0.32,
        bx + w,
        by,
    );
    pb.quad_to(bx, by + w * 0.48, bx - w, by);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint { anti_alias: true, ..Default::default() };
        paint.set_color(col);
        pix.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

// ---------------------------------------------------------------------------
// Modular Tinted Sprite, Silhouette Shadow & Seamless Wall Tiling Blitters
// ---------------------------------------------------------------------------

/// Project a sprite's exact silhouette onto the ground toward SE (matching NW sunlight).
#[allow(clippy::too_many_arguments)]
fn blit_silhouette_shadow(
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
    foot_y: i32,
    clip: (i32, i32, i32, i32),
) {
    let pitch = pix.width() as usize;
    let dst = pix.data_mut();
    let shear_x = 0.42f32;
    let squash_y = 0.34f32;
    let max_alpha = 98.0f32;

    // Iterate over projected shadow screen bounding box and inverse-sample sprite alpha
    let top_height = (foot_y - dst_y).max(1) as f32;
    let sh_y0 = (foot_y as f32 - top_height * squash_y).floor() as i32;
    let sh_y1 = (foot_y + 18).min(clip.3);
    let sh_x0 = (dst_x - 8).max(clip.0);
    let sh_x1 = ((dst_x + dst_w) as f32 + top_height * shear_x + 12.0).ceil() as i32;
    let rx0 = sh_x0.max(clip.0);
    let ry0 = sh_y0.max(clip.1);
    let rx1 = sh_x1.min(clip.2);
    let ry1 = sh_y1.min(clip.3);
    if rx0 >= rx1 || ry0 >= ry1 {
        return;
    }

    for py in ry0..ry1 {
        // Inverse of: py = foot_y - h_above * squash_y  =>  h_above = (foot_y - py) / squash_y
        let h_above = (foot_y - py) as f32 / squash_y;
        let orig_y = foot_y as f32 - h_above;
        let v = (orig_y - dst_y as f32) / dst_h as f32;
        if !(0.0..1.0).contains(&v) {
            continue;
        }
        let sy = src_y + ((v * src_h as f32) as usize).min(src_h - 1);
        let row_src = sy * sheet.width;
        let row_dst = py as usize * pitch;
        let shift_x = h_above.max(0.0) * shear_x;

        for px in rx0..rx1 {
            let orig_x = px as f32 - shift_x;
            let u = (orig_x - dst_x as f32) / dst_w as f32;
            if !(0.0..1.0).contains(&u) {
                continue;
            }
            let sx = src_x + ((u * src_w as f32) as usize).min(src_w - 1);
            let sa = sheet.rgba[(row_src + sx) * 4 + 3];
            if sa < 36 {
                continue;
            }
            let a = (f32::from(sa) / 255.0) * (max_alpha / 255.0);
            let inv = 1.0 - a;
            let di = (row_dst + px as usize) * 4;
            dst[di] = (f32::from(dst[di]) * inv + 14.0 * a) as u8;
            dst[di + 1] = (f32::from(dst[di + 1]) * inv + 18.0 * a) as u8;
            dst[di + 2] = (f32::from(dst[di + 2]) * inv + 16.0 * a) as u8;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_tiled_wall_horizontal(
    pix: &mut Pixmap,
    sheet: &RawImage,
    cell: usize,
    src_y0: usize,
    src_y1: usize,
    dst_x: i32,
    dst_y: i32,
    dst_w: i32,
    dst_h: i32,
    world_x_px: i32,
    tint: [f32; 3],
    clip: (i32, i32, i32, i32),
) {
    let rx0 = dst_x.max(clip.0);
    let ry0 = dst_y.max(clip.1);
    let rx1 = (dst_x + dst_w).min(clip.2);
    let ry1 = (dst_y + dst_h).min(clip.3);
    if rx0 >= rx1 || ry0 >= ry1 {
        return;
    }
    let cell_x0 = cell * 256;
    let src_h = (src_y1 - src_y0) as f32;
    let pitch = pix.width() as usize;
    let dst = pix.data_mut();

    for py in ry0..ry1 {
        let v = (py - dst_y) as f32 / dst_h as f32;
        let sy = (src_y0 as f32 + v * src_h).clamp(src_y0 as f32, (src_y1 - 1) as f32) as usize;
        let row_dst = py as usize * pitch;
        let row_src = sy * sheet.width;
        for px in rx0..rx1 {
            let u = ((world_x_px + (px - dst_x)) * 256 / 240).rem_euclid(256) as usize;
            let si = (row_src + cell_x0 + u) * 4;
            let sa = sheet.rgba[si + 3];
            if sa < 12 {
                continue;
            }
            blend_tinted_pixel(dst, (row_dst + px as usize) * 4, &sheet.rgba[si..si + 4], tint);
        }
    }
}

/// Seamlessly tile a vertical wall atlas cell using ONLY its solid interior band `[src_y0..src_y1]`
/// so vertical stone & wooden palisade runs have ZERO gaps!
#[allow(clippy::too_many_arguments)]
fn blit_tiled_wall_vertical(
    pix: &mut Pixmap,
    sheet: &RawImage,
    cell: usize,
    src_x0: usize,
    src_x1: usize,
    src_y0: usize,
    src_y1: usize,
    dst_x: i32,
    dst_y: i32,
    dst_w: i32,
    dst_h: i32,
    world_y_px: i32,
    flip_x: bool,
    tint: [f32; 3],
    clip: (i32, i32, i32, i32),
) {
    let rx0 = dst_x.max(clip.0);
    let ry0 = dst_y.max(clip.1);
    let rx1 = (dst_x + dst_w).min(clip.2);
    let ry1 = (dst_y + dst_h).min(clip.3);
    if rx0 >= rx1 || ry0 >= ry1 {
        return;
    }
    let cell_x0 = cell * 256;
    let src_w = (src_x1 - src_x0) as f32;
    let band_h = (src_y1 - src_y0) as i32;
    let pitch = pix.width() as usize;
    let dst = pix.data_mut();

    for py in ry0..ry1 {
        let v_off = ((world_y_px + (py - dst_y)) * band_h / 216).rem_euclid(band_h) as usize;
        let sy = src_y0 + v_off;
        let row_dst = py as usize * pitch;
        let row_src = sy * sheet.width;
        for px in rx0..rx1 {
            let mut u = (px - dst_x) as f32 / dst_w as f32;
            if flip_x {
                u = 1.0 - u;
            }
            let sx = (src_x0 as f32 + u * src_w).clamp(src_x0 as f32, (src_x1 - 1) as f32) as usize;
            let si = (row_src + cell_x0 + sx) * 4;
            let sa = sheet.rgba[si + 3];
            if sa < 12 {
                continue;
            }
            blend_tinted_pixel(dst, (row_dst + px as usize) * 4, &sheet.rgba[si..si + 4], tint);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_stone_gatehouse_clean(
    pix: &mut Pixmap,
    sheet: &RawImage,
    dst_x: i32,
    dst_y: i32,
    dst_w: i32,
    dst_h: i32,
    tint: [f32; 3],
    clip: (i32, i32, i32, i32),
) {
    let rx0 = dst_x.max(clip.0);
    let ry0 = dst_y.max(clip.1);
    let rx1 = (dst_x + dst_w).min(clip.2);
    let ry1 = (dst_y + dst_h).min(clip.3);
    if rx0 >= rx1 || ry0 >= ry1 {
        return;
    }
    let cell_x0 = 2 * 256;
    let src_h = 216.0f32;
    let pitch = pix.width() as usize;
    let dst = pix.data_mut();

    for py in ry0..ry1 {
        let v = (py - dst_y) as f32 / dst_h as f32;
        let sy = (v * src_h).clamp(0.0, 215.0) as usize;
        let row_dst = py as usize * pitch;
        let row_src = sy * sheet.width;
        for px in rx0..rx1 {
            let u = (px - dst_x) as f32 / dst_w as f32;
            let sx = (u * 256.0).clamp(0.0, 255.0) as usize;
            if sy >= 192 && (88..=168).contains(&sx) {
                continue;
            }
            let si = (row_src + cell_x0 + sx) * 4;
            let sa = sheet.rgba[si + 3];
            if sa < 12 {
                continue;
            }
            blend_tinted_pixel(dst, (row_dst + px as usize) * 4, &sheet.rgba[si..si + 4], tint);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_sprite_tinted(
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
    tint: [f32; 3],
    flip_x: bool,
    clip: (i32, i32, i32, i32),
) {
    let rx0 = dst_x.max(clip.0);
    let ry0 = dst_y.max(clip.1);
    let rx1 = (dst_x + dst_w).min(clip.2);
    let ry1 = (dst_y + dst_h).min(clip.3);
    if rx0 >= rx1 || ry0 >= ry1 {
        return;
    }
    let pitch = pix.width() as usize;
    let dst = pix.data_mut();
    for py in ry0..ry1 {
        let v = (py - dst_y) as f32 / dst_h as f32;
        let sy = src_y + ((v * src_h as f32) as usize).min(src_h - 1);
        let row_dst = py as usize * pitch;
        let row_src = sy * sheet.width;
        for px in rx0..rx1 {
            let mut u = (px - dst_x) as f32 / dst_w as f32;
            if flip_x {
                u = 1.0 - u;
            }
            let sx = src_x + ((u * src_w as f32) as usize).min(src_w - 1);
            let si = (row_src + sx) * 4;
            let sa = sheet.rgba[si + 3];
            if sa < 12 {
                continue;
            }
            blend_tinted_pixel(dst, (row_dst + px as usize) * 4, &sheet.rgba[si..si + 4], tint);
        }
    }
}

#[inline]
fn blend_tinted_pixel(dst: &mut [u8], di: usize, src: &[u8], tint: [f32; 3]) {
    let a = f32::from(src[3]) * (1.0 / 255.0);
    let inv = 1.0 - a;
    let sr = (f32::from(src[0]) * tint[0]).clamp(0.0, 255.0);
    let sg = (f32::from(src[1]) * tint[1]).clamp(0.0, 255.0);
    let sb = (f32::from(src[2]) * tint[2]).clamp(0.0, 255.0);
    dst[di] = (f32::from(dst[di]) * inv + sr * a).clamp(0.0, 255.0) as u8;
    dst[di + 1] = (f32::from(dst[di + 1]) * inv + sg * a).clamp(0.0, 255.0) as u8;
    dst[di + 2] = (f32::from(dst[di + 2]) * inv + sb * a).clamp(0.0, 255.0) as u8;
    dst[di + 3] = 255;
}

fn clipped_fill_rect(
    pix: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    paint: &Paint,
    clip: (i32, i32, i32, i32),
) {
    let x0 = x.max(clip.0 as f32);
    let y0 = y.max(clip.1 as f32);
    let x1 = (x + w).min(clip.2 as f32);
    let y1 = (y + h).min(clip.3 as f32);
    if x1 > x0 && y1 > y0 {
        if let Some(r) = Rect::from_xywh(x0, y0, x1 - x0, y1 - y0) {
            pix.fill_rect(r, paint, Transform::identity(), None);
        }
    }
}

fn fill_ellipse(pix: &mut Pixmap, cx: f32, cy: f32, rx: f32, ry: f32, col: Color) {
    if let Some(r) = Rect::from_xywh(cx - rx, cy - ry, rx * 2.0, ry * 2.0) {
        if let Some(p) = PathBuilder::from_oval(r) {
            let mut paint = Paint { anti_alias: true, ..Default::default() };
            paint.set_color(col);
            pix.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }
}

// ---------------------------------------------------------------------------
// Scalar Field & Noise Helpers
// ---------------------------------------------------------------------------

fn blur_grid(src: &[f32], passes: usize) -> Vec<f32> {
    let mut cur = src.to_vec();
    let mut tmp = vec![0.0f32; CELLS];
    for _ in 0..passes {
        for y in 0..DIM {
            let ym = y.saturating_sub(1);
            let yp = (y + 1).min(DIM - 1);
            for x in 0..DIM {
                let xm = x.saturating_sub(1);
                let xp = (x + 1).min(DIM - 1);
                let c = cur[y * DIM + x] * 4.0
                    + (cur[ym * DIM + x] + cur[yp * DIM + x] + cur[y * DIM + xm] + cur[y * DIM + xp])
                        * 2.0
                    + (cur[ym * DIM + xm]
                        + cur[ym * DIM + xp]
                        + cur[yp * DIM + xm]
                        + cur[yp * DIM + xp]);
                tmp[y * DIM + x] = c * (1.0 / 16.0);
            }
        }
        std::mem::swap(&mut cur, &mut tmp);
    }
    cur
}

#[inline]
fn sample_grid(grid: &[f32], wx: f32, wy: f32) -> f32 {
    let gx = (wx - 0.5).clamp(0.0, (DIM - 1) as f32 - 0.001);
    let gy = (wy - 0.5).clamp(0.0, (DIM - 1) as f32 - 0.001);
    let x0 = gx as usize;
    let y0 = gy as usize;
    let x1 = (x0 + 1).min(DIM - 1);
    let y1 = (y0 + 1).min(DIM - 1);
    let fx = gx - x0 as f32;
    let fy = gy - y0 as f32;
    let r0 = y0 * DIM;
    let r1 = y1 * DIM;
    let top = grid[r0 + x0] + (grid[r0 + x1] - grid[r0 + x0]) * fx;
    let bot = grid[r1 + x0] + (grid[r1 + x1] - grid[r1 + x0]) * fx;
    top + (bot - top) * fy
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

fn shift_pixmap(pix: &mut Pixmap, dx: i32, dy: i32) {
    let w = pix.width() as i32;
    let h = pix.height() as i32;
    let copy_w = w - dx.abs();
    let copy_h = h - dy.abs();
    if copy_w <= 0 || copy_h <= 0 {
        return;
    }
    let src_x = (-dx).max(0) as usize;
    let dst_x = dx.max(0) as usize;
    let src_y = (-dy).max(0) as usize;
    let dst_y = dy.max(0) as usize;
    let row_bytes = copy_w as usize * 4;
    let stride = w as usize * 4;
    let data = pix.data_mut();
    if dy > 0 {
        for r in (0..copy_h as usize).rev() {
            let s = (src_y + r) * stride + src_x * 4;
            let d = (dst_y + r) * stride + dst_x * 4;
            data.copy_within(s..s + row_bytes, d);
        }
    } else if dy < 0 {
        for r in 0..copy_h as usize {
            let s = (src_y + r) * stride + src_x * 4;
            let d = (dst_y + r) * stride + dst_x * 4;
            data.copy_within(s..s + row_bytes, d);
        }
    } else {
        for r in 0..copy_h as usize {
            let s = r * stride + src_x * 4;
            let d = r * stride + dst_x * 4;
            data.copy_within(s..s + row_bytes, d);
        }
    }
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
        let mut canvas = Canvas::screen();
        canvas.enable_detail();
        draw_siege_detail(&mut canvas, field, siege, cam, ground, team, tick);
        CACHE.with(|slot| {
            let guard = slot.borrow();
            let cache = guard.as_ref().expect("siege cache populated");
            let src = if cache.analysis.has_any_fire || cache.analysis.keep_pos.is_some() {
                cache.overlay.data()
            } else {
                cache.pix.data()
            };
            let mut rgb = Vec::with_capacity(VIEW_PW * VIEW_PH * 3);
            for px in src.chunks_exact(4) {
                rgb.push(px[0]);
                rgb.push(px[1]);
                rgb.push(px[2]);
            }
            rgb
        })
    }

    fn maybe_dump(name: &str, rgb: &[u8]) {
        if let Ok(dir) = std::env::var("DUMP_SIEGE_DIR") {
            let p = std::path::PathBuf::from(dir).join(format!("{name}.ppm"));
            let mut out = format!("P6\n{VIEW_PW} {VIEW_PH}\n255\n").into_bytes();
            out.extend_from_slice(rgb);
            std::fs::write(p, out).expect("write siege ppm");
        }
    }

    fn diff_bytes(a: &[u8], b: &[u8]) -> usize {
        a.chunks_exact(3)
            .zip(b.chunks_exact(3))
            .filter(|(p, q)| p != q)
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
            maybe_dump(&format!("tier_{level}"), &rgb);
            tier_frames.push(rgb);

            if level >= 3 {
                let cam_keep = Camera::clamped(40 - 7, 24 - 6);
                let rgb_keep = render_to_buf(&field, &s, cam_keep, ground, team, 18);
                maybe_dump(&format!("tier_{level}_keep"), &rgb_keep);
            }
        }

        for w in tier_frames.windows(2) {
            let changed = diff_bytes(&w[0], &w[1]);
            assert!(changed > 50_000, "adjacent castle tiers too similar: {changed}");
        }

        // Dynamic siege battle scene on Level 3 Stone Castle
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
        maybe_dump("tier_3_siege_action", &after);
        assert!(
            diff_bytes(&before, &after) > 40_000,
            "dynamic siege state changes must visibly update terrain & fortifications"
        );

        // Panning to the SW corner exercises shift_pixmap + band redraw: must match a fresh render
        // with zero double-shadow seam artifacts!
        let cam_corner = Camera::clamped(40 - 14, 24 + 12 - 10);
        let scrolled = render_to_buf(&field, &s, cam_corner, Ground::Stone, Colour::Blue, 24);
        CACHE.with(|slot| *slot.borrow_mut() = None);
        let fresh = render_to_buf(&field, &s, cam_corner, Ground::Stone, Colour::Blue, 24);
        maybe_dump("tier_3_corner", &scrolled);
        let scroll_diff = diff_bytes(&scrolled, &fresh);
        assert!(
            scroll_diff < 128,
            "shift-panning scroll cache diverged by {scroll_diff} pixels from a fresh render"
        );

        // Level 0 Wooden Palisade with breached palisade + burning timber
        let mut wfield = siege::our_castle(0);
        let mut ws = SiegeState::default();
        ws.is_siege = true;
        ws.castle_level = 0;
        let wy = 24 + 6;
        wfield.cells[wy * DIM + 37].terrain = id::OPEN + 11;
        siege::collapse_wall(&mut wfield, &mut ws, wy * DIM + 42);
        siege::collapse_wall(&mut wfield, &mut ws, wy * DIM + 43);
        wfield.cells[wy * DIM + 44].surface = fire::SURFACE_WOOD_BURNING;
        let wcam = Camera::clamped(40 - 7, 24 + 6 - 10);
        let wrgb = render_to_buf(&wfield, &ws, wcam, Ground::Wood, Colour::Red, 20);
        maybe_dump("tier_0_siege_action", &wrgb);
    }
}
