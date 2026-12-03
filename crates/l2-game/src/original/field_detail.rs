//! Phase 1: Painterly 3x blended open-field battle terrain & natural obstacles.
//!
//! Replaces flat tile blocks with:
//! - Seamless 3x blended pastoral meadows (`tex-grass`, `tex-wheat`, `tex-earth`)
//!   with rolling undulation shading and subtle wildflower dabs.
//! - Smooth 3D directional-lit grassy hill ridges & limestone cliff escarpments
//!   (`id::OBSTACLE`) blended smoothly into the plains.
//! - Organic winding rivers, streams, and lakes (`id::WATER`) with damp earth banks,
//!   shallow translucent wading edges, depth-shaded painted water (`tex-water`),
//!   and clearly readable sandy/pebble river fords.
//! - Cohesive multi-cell painted timber-and-stone bridges (`prop-battle-props` cell 0)
//!   with water shadows and worn dirt approach roads blending into the meadow.
//! - Depth-sorted woodland groves (`prop-camp-forest`), mossy boulder crags
//!   (`prop-world-props`), and hedgerows/split-rail fences (`prop-battle-props`)
//!   with silhouette-projected grounded shadows.
//! - Shift-panning `Pixmap` cache so stationary battle frames blit in < 0.5 ms.

use std::cell::RefCell;

use l2_sim::terrain::{Battlefield, CELLS, DIM, id};
use l2_view::{Canvas, detail::SCALE, scene::*};
use tiny_skia::Pixmap;

use super::art_pack::{
    self, RawImage, ShadowSpec, stamp_atlas_cell_band_rgba, stamp_atlas_shadow_band_rgba,
};

const CELL_PX: usize = TILE as usize * SCALE; // 32 * 3 = 96 physical px per tile
const VIEW_PW: usize = VIEW_COLS * CELL_PX; // 15 * 96 = 1440
const VIEW_PH: usize = VIEW_ROWS * CELL_PX; // 14 * 96 = 1344 (or exact VIEW_ROWS * 96)

const PROP_SHADOW: ShadowSpec = ShadowSpec {
    shear_x: 0.34,
    squash_y: 0.26,
    iso_slope: 0.06,
    alpha: 98,
    contact_alpha: 118,
    contact_px: 7.0,
    rgb: [24, 28, 18],
};

#[derive(Clone, Copy)]
struct BridgeSpan {
    x0: usize,
    y0: usize,
    rows: usize,
}

struct FieldAnalysis {
    water: Vec<f32>,
    wood: Vec<f32>,
    wood_canopy: Vec<f32>,
    hill: Vec<f32>,
    rock_massif: Vec<f32>,
    road: Vec<f32>,
    ford: Vec<f32>,
    rock_collar: Vec<f32>,
    bridges: Vec<BridgeSpan>,
    bridge_mask: Vec<bool>,
}

struct FieldCache {
    fingerprint: u64,
    cam_x: usize,
    cam_y: usize,
    analysis: FieldAnalysis,
    pix: Pixmap,
}

thread_local! {
    static CACHE: RefCell<Option<FieldCache>> = const { RefCell::new(None) };
}

pub(crate) fn draw_field_detail(canvas: &mut Canvas, field: &Battlefield, cam: Camera) {
    let fp = fingerprint_field(field);
    CACHE.with(|slot| {
        let mut guard = slot.borrow_mut();
        let needs_rebuild = match guard.as_ref() {
            Some(c) => c.fingerprint != fp,
            None => true,
        };
        if needs_rebuild {
            let analysis = analyze_field(field);
            let mut pix = Pixmap::new(VIEW_PW as u32, VIEW_PH as u32).unwrap();
            render_rect(&mut pix, field, &analysis, cam, (0, 0, VIEW_PW as i32, VIEW_PH as i32));
            *guard = Some(FieldCache {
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
                let margin = (CELL_PX * 2) as i32; // gutter for tall overhanging canopies/shadows
                let w = VIEW_PW as i32;
                let h = VIEW_PH as i32;

                if dx_px.abs() < (VIEW_PW as isize - margin as isize)
                    && dy_px.abs() < (VIEW_PH as isize - margin as isize)
                {
                    shift_pixmap(&mut cache.pix, -dx_px as i32, -dy_px as i32);
                    // Re-render newly exposed horizontal & vertical bands plus overlap gutter
                    if dx_px > 0 {
                        let rx0 = (w - dx_px as i32 - margin).max(0);
                        render_rect(&mut cache.pix, field, &cache.analysis, cam, (rx0, 0, w, h));
                    } else if dx_px < 0 {
                        let rx1 = (-dx_px as i32 + margin).min(w);
                        render_rect(&mut cache.pix, field, &cache.analysis, cam, (0, 0, rx1, h));
                    }
                    if dy_px > 0 {
                        let ry0 = (h - dy_px as i32 - margin).max(0);
                        render_rect(&mut cache.pix, field, &cache.analysis, cam, (0, ry0, w, h));
                    } else if dy_px < 0 {
                        let ry1 = (-dy_px as i32 + margin).min(h);
                        render_rect(&mut cache.pix, field, &cache.analysis, cam, (0, 0, w, ry1));
                    }
                } else {
                    render_rect(&mut cache.pix, field, &cache.analysis, cam, (0, 0, w, h));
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

fn fingerprint_field(field: &Battlefield) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (i, c) in field.cells.iter().enumerate() {
        if (i & 3) == 0 || c.terrain != id::OPEN || c.gfx >= 0x70 {
            let v = (c.terrain as u64) | ((c.gfx as u64) << 8) | ((c.flags as u64) << 16);
            h ^= v.wrapping_add(i as u64);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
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

/// Analyze the 80×80 battlefield ONCE into smooth continuous scalar fields & bridge spans.
fn analyze_field(field: &Battlefield) -> FieldAnalysis {
    let mut water_raw = vec![0.0f32; CELLS];
    let mut wood_raw = vec![0.0f32; CELLS];
    let mut hill_raw = vec![0.0f32; CELLS];
    let mut rock_raw = vec![0.0f32; CELLS];
    let mut bridge_mask = vec![false; CELLS];
    let mut bridges = Vec::new();

    // 1) Identify every 4-wide multi-row bridge block starting at gfx == 0x8C
    for y in 0..DIM {
        for x in 0..DIM {
            let i = y * DIM + x;
            let c = field.cells[i];
            if is_bridge_gfx(c.gfx) {
                bridge_mask[i] = true;
            }
            if c.gfx == 0x8c && x + 3 < DIM {
                let mut rows = 2usize;
                while y + rows < DIM && is_bridge_gfx(field.cells[(y + rows) * DIM + x].gfx) {
                    rows += 1;
                }
                bridges.push(BridgeSpan { x0: x, y0: y, rows });
            }
        }
    }

    // 2) Seed raw terrain occupancy fields
    for y in 0..DIM {
        for x in 0..DIM {
            let i = y * DIM + x;
            let c = field.cells[i];
            // Water flows underneath the central rows of a bridge!
            let under_bridge_water = bridge_mask[i]
                && (0x90..=0x9b).contains(&c.gfx);
            if c.terrain == id::WATER || under_bridge_water {
                water_raw[i] = 1.0;
            }
            if c.terrain == id::WOODLAND {
                wood_raw[i] = 1.0;
            }
            if c.terrain == id::OBSTACLE {
                hill_raw[i] = 1.0;
            }
            if is_rock_cell(c.terrain, c.gfx) || c.terrain == id::LINE {
                rock_raw[i] = 1.0;
            }
        }
    }

    // 3) Smooth scalar fields for organic continuous terrain transitions
    let water = blur_grid(&water_raw, 1);
    let wood = blur_grid(&wood_raw, 1);
    let wood_canopy: Vec<f32> = wood_raw
        .iter()
        .zip(wood.iter())
        .map(|(&raw, &b)| (raw * 0.64 + b * 0.36).max(b))
        .collect();
    // Keep hill escarpments crisp & steep (blend raw + 1-pass blur) so impassable
    // rocky ridges read unmistakably with bold 3D sunlit/shadowed cliff faces!
    let hill_b = blur_grid(&hill_raw, 1);
    let hill: Vec<f32> = hill_raw
        .iter()
        .zip(hill_b.iter())
        .map(|(&raw, &b)| raw * 0.42 + b * 0.58)
        .collect();
    // Combined continuous rock massif field covering BOTH highland ridges (`id::OBSTACLE`)
    // and scattered granite outcrops (`id::ROCKS` / `id::UNUSED6`) — zero stamped boulder sprites!
    let mut massif_raw = vec![0.0f32; CELLS];
    for y in 0..DIM {
        for x in 0..DIM {
            let i = y * DIM + x;
            let c = field.cells[i];
            if !bridge_mask[i] && (c.terrain == id::OBSTACLE || is_rock_cell(c.terrain, c.gfx)) {
                massif_raw[i] = 1.0;
            }
        }
    }
    let massif_b = blur_grid(&massif_raw, 1);
    let rock_massif: Vec<f32> = massif_raw
        .iter()
        .zip(massif_b.iter())
        .map(|(&raw, &b)| (raw * 0.62 + b * 0.38).max(b))
        .collect();
    let rock_collar = blur_grid(&rock_raw, 1);

    // 4) Detect natural river fords (walkable open gaps pinched between water banks!)
    let mut ford_raw = vec![0.0f32; CELLS];
    for y in 2..DIM - 2 {
        for x in 2..DIM - 2 {
            let i = y * DIM + x;
            if field.cells[i].terrain != id::OPEN || bridge_mask[i] {
                continue;
            }
            // Check if water sits on both West and East within 1..=5 cells (river break/ford)
            let mut w_dist = 99usize;
            let mut e_dist = 99usize;
            for d in 1..=6 {
                if x >= d && field.cells[y * DIM + (x - d)].terrain == id::WATER {
                    w_dist = w_dist.min(d);
                }
                if x + d < DIM && field.cells[y * DIM + (x + d)].terrain == id::WATER {
                    e_dist = e_dist.min(d);
                }
            }
            if w_dist <= 5 && e_dist <= 5 && w_dist + e_dist <= 9 {
                ford_raw[i] = 1.0;
            } else {
                // Also check North-South river breaks
                let mut n_dist = 99usize;
                let mut s_dist = 99usize;
                for d in 1..=5 {
                    if y >= d && field.cells[(y - d) * DIM + x].terrain == id::WATER {
                        n_dist = n_dist.min(d);
                    }
                    if y + d < DIM && field.cells[(y + d) * DIM + x].terrain == id::WATER {
                        s_dist = s_dist.min(d);
                    }
                }
                if n_dist <= 4 && s_dist <= 4 && n_dist + s_dist <= 7 {
                    ford_raw[i] = 1.0;
                }
            }
        }
    }
    let ford = blur_grid(&ford_raw, 1);

    // 5) Paint gently winding dirt approach roads extending north & south from every bridge
    //    and through detected river fords, blending cleanly into open meadow!
    let mut road_raw = vec![0.0f32; CELLS];
    for br in &bridges {
        let cx = br.x0 as f32 + 1.5;
        // North approach track
        for step in 0..16 {
            let ty = br.y0 as isize - step;
            if ty < 1 {
                break;
            }
            let sway = (step as f32 * 0.24).sin() * 1.4;
            let rx = cx + sway;
            let fade = (1.0 - step as f32 / 16.0).clamp(0.0, 1.0);
            paint_road_dot(&mut road_raw, field, &bridge_mask, rx, ty as f32, 1.35, fade);
        }
        // South approach track
        let sy0 = (br.y0 + br.rows) as isize - 1;
        for step in 0..16 {
            let ty = sy0 + step;
            if ty >= (DIM - 1) as isize {
                break;
            }
            let sway = -(step as f32 * 0.22).sin() * 1.5;
            let rx = cx + sway;
            let fade = (1.0 - step as f32 / 16.0).clamp(0.0, 1.0);
            paint_road_dot(&mut road_raw, field, &bridge_mask, rx, ty as f32, 1.35, fade);
        }
    }
    // Also add worn muddy approach trails just north & south of natural river fords
    for y in 4..DIM - 4 {
        for x in 2..DIM - 2 {
            let i = y * DIM + x;
            if ford_raw[i] > 0.5 {
                road_raw[i] = road_raw[i].max(0.75);
                for dy in -4..=4isize {
                    let ny = (y as isize + dy) as usize;
                    let ni = ny * DIM + x;
                    if field.cells[ni].terrain == id::OPEN && !bridge_mask[ni] {
                        let w = (1.0 - dy.abs() as f32 / 5.0) * 0.65;
                        road_raw[ni] = road_raw[ni].max(w);
                    }
                }
            }
        }
    }
    let road = blur_grid(&road_raw, 1);

    FieldAnalysis {
        water,
        wood,
        wood_canopy,
        hill,
        rock_massif,
        road,
        ford,
        rock_collar,
        bridges,
        bridge_mask,
    }
}

fn paint_road_dot(
    road: &mut [f32],
    field: &Battlefield,
    bridge_mask: &[bool],
    cx: f32,
    cy: f32,
    radius: f32,
    strength: f32,
) {
    let x0 = (cx - radius - 1.0).floor().max(0.0) as usize;
    let x1 = (cx + radius + 1.0).ceil().min((DIM - 1) as f32) as usize;
    let y0 = (cy - radius - 1.0).floor().max(0.0) as usize;
    let y1 = (cy + radius + 1.0).ceil().min((DIM - 1) as f32) as usize;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let i = y * DIM + x;
            let c = field.cells[i];
            if c.terrain != id::OPEN && !bridge_mask[i] {
                continue;
            }
            let d = ((x as f32 - cx).hypot(y as f32 - cy) / radius).clamp(0.0, 1.0);
            let w = (1.0 - d * d) * strength;
            if w > road[i] {
                road[i] = w;
            }
        }
    }
}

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
    // Cell center is at (x + 0.5, y + 0.5)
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

/// Render both the continuous blended ground pass AND all depth-sorted props/bridges
/// inside `clip = (x0, y0, x1, y1)` physical pixels of `pix`.
fn render_rect(
    pix: &mut Pixmap,
    field: &Battlefield,
    a: &FieldAnalysis,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    let (cx0, cy0, cx1, cy1) = (
        clip.0.max(0),
        clip.1.max(0),
        clip.2.min(VIEW_PW as i32),
        clip.3.min(VIEW_PH as i32),
    );
    if cx0 >= cx1 || cy0 >= cy1 {
        return;
    }

    // --- PASS 1: Continuous 3x Blended Pastoral Terrain ---
    render_ground(pix, a, cam, (cx0, cy0, cx1, cy1));

    // --- PASS 2: Bridges & Water Reflections (drawn over water, under units/trees) ---
    render_bridges(pix, a, cam, (cx0, cy0, cx1, cy1));

    // --- PASS 3: Depth-Sorted Natural Obstacles (Woodland Groves, Crags, Hedges/Fences) ---
    render_obstacles(pix, field, a, cam, (cx0, cy0, cx1, cy1));
}

fn render_ground(
    pix: &mut Pixmap,
    a: &FieldAnalysis,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    let grass = art_pack::grass();
    let earth = art_pack::earth();
    let wheat = art_pack::wheat();
    let water_tex = art_pack::water();

    let inv_cell = 1.0 / CELL_PX as f32;
    let cam_wx = cam.x as f32;
    let cam_wy = cam.y as f32;
    let base_tx = (cam.x * CELL_PX) as i32;
    let base_ty = (cam.y * CELL_PX) as i32;
    let pitch = VIEW_PW;
    let data = pix.data_mut();

    for py in clip.1..clip.3 {
        let wy = cam_wy + (py as f32 + 0.5) * inv_cell;
        let ty = base_ty + py;
        let row_off = py as usize * pitch;

        for px in clip.0..clip.2 {
            let wx = cam_wx + (px as f32 + 0.5) * inv_cell;
            let tx = base_tx + px;

            // Organic multi-scale noise warp so coastlines, woods, roads & hills never look boxy
            let n_macro = fbm2(wx * 0.28, wy * 0.28, 11);
            let n_med = fbm2(wx * 0.92 + 13.7, wy * 0.92 - 9.2, 29);
            let warp_x = (n_med - 0.5) * 0.42;
            let warp_y = (fbm2(wx * 0.92 - 5.4, wy * 0.92 + 11.3, 47) - 0.5) * 0.42;
            let swx = wx + warp_x;
            let swy = wy + warp_y;

            let w_val = sample_grid(&a.water, swx, swy);
            let f_val = sample_grid(&a.ford, swx, swy);
            let h_val = sample_grid(&a.hill, wx + warp_x * 0.55, wy + warp_y * 0.55);
            let wd_val = sample_grid(&a.wood, swx, swy);
            let rd_val = sample_grid(&a.road, wx + warp_x * 0.65, wy + warp_y * 0.65);
            let rk_val = sample_grid(&a.rock_collar, swx, swy);

            // Uniform continuous seamless meadow grass base layer (zero block seams!)
            // tex-grass.qoi is mathematically C1-seamless; blend subtle multi-scale
            // rolling pasture warmth without switching between mismatched texture blocks.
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

            // Very smooth, gentle rolling sunlit meadow hue variation (never patchy blocks)
            let warm_meadow = smoothstep(0.38, 0.84, n_macro) * 0.22;
            r += (f32::from(wh[0]) * 0.82 - r) * warm_meadow;
            g += (f32::from(wh[1]) * 0.90 - g) * warm_meadow;
            b += (f32::from(wh[2]) * 0.72 - b) * warm_meadow;

            // Gentle sunlit rolling undulation across open plains (sun from upper-left)
            let undul = 0.94 + 0.12 * n_macro + 0.04 * (n_med - 0.5);
            r *= undul;
            g *= undul;
            b *= undul * 0.98;

            // Subtle meadow wildflower specks (buttercups & white daisies on sunny open grass)
            if w_val < 0.20 && h_val < 0.20 && wd_val < 0.22 && rd_val < 0.20 {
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

            // Deep shaded woodland understory + soft cast forest-edge shadow falling SE onto meadow
            let wd_nw = sample_grid(&a.wood, swx - 0.42, swy - 0.48);
            if wd_nw > 0.28 && wd_val < 0.38 {
                let fsh = smoothstep(0.28, 0.74, wd_nw) * (1.0 - smoothstep(0.10, 0.38, wd_val)) * 0.36;
                r *= 1.0 - fsh;
                g *= 1.0 - fsh;
                b *= 1.0 - fsh * 0.85;
            }
            if wd_val > 0.04 {
                let wt = smoothstep(0.06, 0.58, wd_val);
                let floor_r = ea_r * 0.32 + r * 0.24;
                let floor_g = ea_g * 0.34 + g * 0.34;
                let floor_b = ea_b * 0.26 + b * 0.24;
                r += (floor_r - r) * (wt * 0.88);
                g += (floor_g - g) * (wt * 0.88);
                b += (floor_b - b) * (wt * 0.88);
            }

            // Grounded earth/gravel collar beneath boulders & hedges
            if rk_val > 0.08 {
                let rt = smoothstep(0.12, 0.65, rk_val) * 0.58;
                r += (f32::from(ea[0]) * 0.88 - r) * rt;
                g += (f32::from(ea[1]) * 0.88 - g) * rt;
                b += (f32::from(ea[2]) * 0.84 - b) * rt;
            }

            // Worn country dirt roads & bridge approaches (with grassy center/shoulders)
            if rd_val > 0.08 {
                let rt = smoothstep(0.16, 0.62, rd_val);
                let road_r = f32::from(ea[0]) * 1.06 + 8.0;
                let road_g = f32::from(ea[1]) * 1.00 + 4.0;
                let road_b = f32::from(ea[2]) * 0.90;
                let track_blend = rt * (0.76 + 0.16 * (n_med - 0.5));
                r += (road_r - r) * track_blend;
                g += (road_g - g) * track_blend;
                b += (road_b - b) * track_blend;
            }

            // Elevated 3D-shaded hills & rocky cliff ridges (`id::OBSTACLE`)
            // Also check NW sample for soft cast shadow falling SE off the ridge onto flat plains!
            let h_nw = sample_grid(&a.hill, wx + warp_x * 0.45 - 0.55, wy + warp_y * 0.45 - 0.55);
            if h_nw > 0.35 && h_val < 0.35 {
                let cast = smoothstep(0.35, 0.78, h_nw) * (1.0 - smoothstep(0.08, 0.35, h_val)) * 0.28;
                r *= 1.0 - cast;
                g *= 1.0 - cast;
                b *= 1.0 - cast * 0.82;
            }
            if h_val > 0.03 {
                // Analytical slope gradient for crisp directional sunlight (upper-left sun!)
                let eps = 0.26;
                let hwx = wx + warp_x * 0.45;
                let hwy = wy + warp_y * 0.45;
                let hx_p = sample_grid(&a.hill, hwx + eps, hwy);
                let hx_m = sample_grid(&a.hill, hwx - eps, hwy);
                let hy_p = sample_grid(&a.hill, hwx, hwy + eps);
                let hy_m = sample_grid(&a.hill, hwx, hwy - eps);
                let gx = (hx_p - hx_m) * (0.5 / eps);
                let gy = (hy_p - hy_m) * (0.5 / eps);
                let slope = gx.hypot(gy);

                // Subtle mossy rocky scree apron around base of ridge (blends smoothly into meadow, not bright sand!)
                let base_apron = smoothstep(0.06, 0.28, h_val) * (1.0 - smoothstep(0.40, 0.66, h_val));
                let scree_r = ea_r * 0.72 + 12.0;
                let scree_g = ea_g * 0.78 + 16.0;
                let scree_b = ea_b * 0.68 + 8.0;
                r += (scree_r - r) * (base_apron * 0.36);
                g += (scree_g - g) * (base_apron * 0.36);
                b += (scree_b - b) * (base_apron * 0.36);

                // Exposed natural limestone/shale scree along ridge slopes (organic earth + fine noise, zero brick joints!)
                let scree_n = fbm2(wx * 3.8 + 4.1, wy * 3.8 - 2.7, 131);
                let sr = ea_r * 0.68 + 64.0 * (0.75 + 0.45 * scree_n);
                let sg = ea_g * 0.68 + 62.0 * (0.75 + 0.45 * scree_n);
                let sb = ea_b * 0.66 + 54.0 * (0.75 + 0.45 * scree_n);

                let cliff = smoothstep(0.14, 0.44, slope) * smoothstep(0.10, 0.30, h_val);
                let plateau_rock = smoothstep(0.42, 0.84, h_val) * (0.44 + 0.32 * n_med);
                let rock_blend = (cliff * 0.88).max(plateau_rock).min(0.90);
                if rock_blend > 0.01 {
                    r += (sr - r) * rock_blend;
                    g += (sg - g) * rock_blend;
                    b += (sb - b) * rock_blend;
                }

                // Sunlit highland heather & mossy turf clinging to the ridge crown
                let crown_moss = smoothstep(0.58, 0.90, h_val) * smoothstep(0.36, 0.72, n_macro) * 0.56;
                r += (f32::from(g0[0]) * 1.06 + 8.0 - r) * crown_moss;
                g += (f32::from(g0[1]) * 1.06 + 4.0 - g) * crown_moss;
                b += (f32::from(g0[2]) * 0.86 - b) * crown_moss;

                // Bold 3D directional sunlight relief (bright sunlit NW rim, deep shadowed SE cliff face!)
                let nx = -gx * 3.4;
                let ny = -gy * 3.4;
                let inv_n = 1.0 / (nx * nx + ny * ny + 1.0).sqrt();
                let ndotl = ((-0.62 * nx - 0.68 * ny + 0.38) * inv_n).clamp(-0.65, 1.0);
                let light = 0.50 + 0.74 * ((ndotl + 0.65) / 1.65);
                let shade_mask = smoothstep(0.05, 0.22, h_val);
                let lum_mod = 1.0 + (light - 1.0) * shade_mask;
                r *= lum_mod;
                g *= lum_mod;
                b *= lum_mod * (1.0 + 0.10 * (1.0 - light).max(0.0) * shade_mask);
            }

            // Shallow sandy/pebble river fords (walkable crossing!)
            if f_val > 0.10 && w_val < 0.52 {
                let ft = smoothstep(0.16, 0.64, f_val);
                let sand_r = f32::from(ea[0]) * 1.18 + 18.0;
                let sand_g = f32::from(ea[1]) * 1.14 + 14.0;
                let sand_b = f32::from(ea[2]) * 1.04 + 12.0;
                r += (sand_r - r) * (ft * 0.68);
                g += (sand_g - g) * (ft * 0.68);
                b += (sand_b - b) * (ft * 0.68);
                // Subtle sparkling shallow wading rivulets over the ford pebbles
                let w_s = water_tex.sample_u8(tx, ty);
                let wet = ft * (0.28 + 0.16 * smoothstep(0.45, 0.78, n_med));
                r += (f32::from(w_s[0]) * 0.85 + 32.0 - r) * wet;
                g += (f32::from(w_s[1]) * 0.92 + 34.0 - g) * wet;
                b += (f32::from(w_s[2]) * 0.95 + 30.0 - b) * wet;
            }

            // Organic rivers, streams & lakes (`id::WATER`) with muddy/reedy banks, shallows & deep channel
            if w_val > 0.24 {
                // Damp dark-earth & mossy shoreline bank
                let bank = smoothstep(0.24, 0.42, w_val) * (1.0 - smoothstep(0.42, 0.54, w_val));
                if bank > 0.01 {
                    let br = f32::from(ea[0]) * 0.68;
                    let bg = f32::from(ea[1]) * 0.66;
                    let bb = f32::from(ea[2]) * 0.58;
                    r += (br - r) * (bank * 0.78);
                    g += (bg - g) * (bank * 0.78);
                    b += (bb - b) * (bank * 0.78);
                }

                // Water surface (translucent olive-teal shallows -> rich painted deep channel)
                if w_val > 0.41 {
                    let wt = smoothstep(0.41, 0.52, w_val);
                    let depth = smoothstep(0.48, 0.86, w_val);
                    let ws = water_tex.sample_u8(tx + (n_med * 8.0) as i32, ty);

                    // Shallow sandy-teal edge vs deep cool river blue-teal
                    let shal_r = f32::from(ws[0]) * 0.72 + 24.0;
                    let shal_g = f32::from(ws[1]) * 0.92 + 26.0;
                    let shal_b = f32::from(ws[2]) * 0.84 + 14.0;

                    let deep_r = f32::from(ws[0]) * 0.58 + 4.0;
                    let deep_g = f32::from(ws[1]) * 0.78 + 8.0;
                    let deep_b = f32::from(ws[2]) * 0.96 + 16.0;

                    let mut wr = shal_r + (deep_r - shal_r) * depth;
                    let mut wg = shal_g + (deep_g - shal_g) * depth;
                    let mut wb = shal_b + (deep_b - shal_b) * depth;

                    // Soft sunlit ripple glint & shoreline foam line
                    let foam = smoothstep(0.42, 0.48, w_val) * (1.0 - smoothstep(0.48, 0.57, w_val));
                    let glint = smoothstep(0.68, 0.88, n_med) * (0.28 + 0.40 * depth);
                    wr += foam * 36.0 + glint * 34.0;
                    wg += foam * 38.0 + glint * 38.0;
                    wb += foam * 32.0 + glint * 32.0;

                    // Subtle north-bank overhang reflection shadow
                    let w_north = sample_grid(&a.water, swx, swy - 0.35);
                    if w_north < 0.45 {
                        let ref_sh = (0.45 - w_north) * 0.65;
                        wr *= 1.0 - ref_sh;
                        wg *= 1.0 - ref_sh;
                        wb *= 1.0 - ref_sh * 0.85;
                    }

                    r += (wr - r) * wt;
                    g += (wg - g) * wt;
                    b += (wb - b) * wt;
                }
            }

            let di = (row_off + px as usize) * 4;
            data[di] = r.clamp(0.0, 255.0) as u8;
            data[di + 1] = g.clamp(0.0, 255.0) as u8;
            data[di + 2] = b.clamp(0.0, 255.0) as u8;
            data[di + 3] = 255;
        }
    }
}

/// Stamp cohesive multi-cell painted timber-and-stone bridges (`prop-battle-props` cell 0)
/// with realistic water reflection shadow underneath.
fn render_bridges(
    pix: &mut Pixmap,
    a: &FieldAnalysis,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    if a.bridges.is_empty() {
        return;
    }
    let props = art_pack::prop_battle_props();
    let cell_w = props.width / 4; // cell 0 = bridge (256x256)
    let pitch = VIEW_PW;
    let data = pix.data_mut();

    for br in &a.bridges {
        let bx0 = (br.x0 as isize - cam.x as isize) as f32 * CELL_PX as f32;
        let by0 = (br.y0 as isize - cam.y as isize) as f32 * CELL_PX as f32;
        let bw = 4.0 * CELL_PX as f32;
        let bh = br.rows as f32 * CELL_PX as f32;

        if bx0 + bw + 40.0 < clip.0 as f32
            || bx0 - 40.0 > clip.2 as f32
            || by0 + bh + 40.0 < clip.1 as f32
            || by0 - 40.0 > clip.3 as f32
        {
            continue;
        }

        // Cast a realistic dark shadow from the bridge piers & span onto the river water to the east/south-east
        let sx0 = (bx0 + bw * 0.16).floor() as i32;
        let sx1 = (bx0 + bw * 0.96).ceil() as i32;
        let sy0 = (by0 + bh * 0.18).floor() as i32;
        let sy1 = (by0 + bh * 0.86).ceil() as i32;
        for py in sy0.max(clip.1)..sy1.min(clip.3) {
            let row = py as usize * pitch;
            for px in sx0.max(clip.0)..sx1.min(clip.2) {
                let u = (px as f32 - bx0) / bw;
                let edge_fade = smoothstep(0.16, 0.28, u) * (1.0 - smoothstep(0.84, 0.96, u));
                let sh = (edge_fade * 0.36).clamp(0.0, 0.42);
                if sh > 0.01 {
                    let di = (row + px as usize) * 4;
                    let keep = 1.0 - sh;
                    data[di] = (f32::from(data[di]) * keep) as u8;
                    data[di + 1] = (f32::from(data[di + 1]) * keep) as u8;
                    data[di + 2] = (f32::from(data[di + 2]) * (keep + sh * 0.18)) as u8;
                }
            }
        }

        // Stamp the painted bridge seamlessly across the 4-wide x N-row span!
        let cx = bx0 + bw * 0.5;
        let foot_y = by0 + bh + 4.0;
        stamp_atlas_cell_band_rgba(
            data,
            pitch,
            0,
            VIEW_PH as i32,
            props,
            0,
            cell_w,
            cx,
            foot_y,
            bw * 1.04,
            bh + 8.0,
            [1.0, 0.99, 0.96],
            0.0,
            false,
            clip,
        );
    }
}

struct PropDraw<'a> {
    src: &'a RawImage,
    cell_x: usize,
    cell_w: usize,
    cx: f32,
    foot_y: f32,
    dest_w: f32,
    dest_h: f32,
    tint: [f32; 3],
    flip_x: bool,
    shadow: ShadowSpec,
}

/// Collect and render hedgerows/fences, continuous 3D-lit rock formations (`tex-rock.qoi`),
/// southern woodland edge trunks, and the continuous seamless aerial forest canopy (`tex-canopy.qoi`).
fn render_obstacles(
    pix: &mut Pixmap,
    field: &Battlefield,
    a: &FieldAnalysis,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    let battle_props = art_pack::prop_battle_props();
    let battle_cw = battle_props.width / 4;

    // Expand tile scan window slightly around `clip` so edge props & trunks never pop at edges
    let min_col = ((clip.0 / CELL_PX as i32) - 2).max(-(cam.x as i32));
    let max_col = ((clip.2 / CELL_PX as i32) + 2).min((DIM - 1) as i32 - cam.x as i32);
    let min_row = ((clip.1 / CELL_PX as i32) - 2).max(-(cam.y as i32));
    let max_row = ((clip.3 / CELL_PX as i32) + 3).min((DIM - 1) as i32 - cam.y as i32);

    let mut items: Vec<PropDraw<'_>> = Vec::with_capacity(96);
    let mut edge_trunks: Vec<(f32, f32, f32, f32, u32)> = Vec::with_capacity(96);

    for rel_y in min_row..=max_row {
        let my = (cam.y as i32 + rel_y) as usize;
        for rel_x in min_col..=max_col {
            let mx = (cam.x as i32 + rel_x) as usize;
            let idx = my * DIM + mx;
            let c = field.cells[idx];
            if a.bridge_mask[idx] {
                continue;
            }

            let tile_x = rel_x as f32 * CELL_PX as f32;
            let tile_y = rel_y as f32 * CELL_PX as f32;
            let h0 = hash_u32(mx as i32, my as i32, 701);

            if c.terrain == id::WOODLAND {
                let s_wood = my + 1 < DIM && field.cells[(my + 1) * DIM + mx].terrain == id::WOODLAND;
                // Along the southern forest edge (facing the viewer!), tuck 1–2 subtle shaded oak
                // trunks emerging cleanly from the dark forest shadow right beneath the eaves!
                if !s_wood {
                    let count = if (h0 & 3) == 0 { 2 } else { 1 };
                    for k in 0..count {
                        let hk = hash_u32(mx as i32 * 3 + k, my as i32 * 5 + 11, 881);
                        let frac = if count == 1 {
                            0.28 + ((hk & 0xff) as f32 / 255.0) * 0.44
                        } else {
                            0.20 + k as f32 * 0.44 + ((hk & 0xff) as f32 / 255.0) * 0.16
                        };
                        let tx = tile_x + frac * CELL_PX as f32;
                        let ty = tile_y + CELL_PX as f32 * (0.94 + (((hk >> 8) & 0x3f) as f32 / 63.0) * 0.12);
                        let tw = 7.0 + (((hk >> 14) & 0x1f) as f32 / 31.0) * 4.5;
                        let th = 19.0 + (((hk >> 19) & 0x1f) as f32 / 31.0) * 9.0;
                        edge_trunks.push((tx, ty, tw, th, hk));
                    }
                }
            } else if c.terrain == id::LINE {
                // Hedgerows & split-rail wooden fences (`prop-battle-props` cells 1 & 2)
                let use_fence = (c.gfx & 1) == 1;
                let slot = if use_fence { 2 } else { 1 };
                let w = CELL_PX as f32 * 1.18;
                let h = CELL_PX as f32 * 1.05;
                items.push(PropDraw {
                    src: battle_props,
                    cell_x: slot * battle_cw,
                    cell_w: battle_cw,
                    cx: tile_x + CELL_PX as f32 * 0.5,
                    foot_y: tile_y + CELL_PX as f32 * 0.90,
                    dest_w: w,
                    dest_h: h,
                    tint: [1.0, 1.0, 0.96],
                    flip_x: (h0 & 1) != 0,
                    shadow: PROP_SHADOW,
                });
            }
        }
    }

    // Strict back-to-front painter's order by ground contact row (`foot_y`)
    items.sort_by(|a, b| a.foot_y.total_cmp(&b.foot_y));

    let pitch = VIEW_PW;
    let data = pix.data_mut();

    // Pass 3a: Continuous seamless 3D-lit fractured limestone/granite rock massifs & outcrops
    // (`tex-rock.qoi`) — replaces all stamped boulder sprites with cohesive geological ridges!
    render_rock_formations(data, a, cam, clip);

    // Pass 3b: Project shadows and stamp linear hedgerows / split-rail fences
    for it in &items {
        stamp_atlas_shadow_band_rgba(
            data,
            pitch,
            0,
            VIEW_PH as i32,
            it.src,
            it.cell_x,
            it.cell_w,
            it.cx,
            it.foot_y,
            it.dest_w,
            it.dest_h,
            it.flip_x,
            it.shadow,
            clip,
            true,
        );
    }
    for it in &items {
        stamp_atlas_cell_band_rgba(
            data,
            pitch,
            0,
            VIEW_PH as i32,
            it.src,
            it.cell_x,
            it.cell_w,
            it.cx,
            it.foot_y,
            it.dest_w,
            it.dest_h,
            it.tint,
            0.0,
            it.flip_x,
            clip,
        );
    }

    // Pass 3c: Continuous seamless aerial forest canopy (`tex-canopy.qoi`) with organic
    // multi-scale tree-crown scalloping, grounded SE cast shadow, subtle southern-edge
    // gnarled oak trunks tucked beneath the eaves, and 3D volumetric edge rim lighting!
    render_forest_canopy(data, a, cam, clip, &edge_trunks);
}

/// Render battlefield rock ridges (`id::OBSTACLE`) and granite outcrops (`id::ROCKS`) as
/// continuous, cohesive 3D-lit geological formations (`tex-rock.qoi`) with fractured angular
/// cliff edges, dramatic NW sunlit / SE shadowed escarpments, grounded scree collars, and
/// crisp SE cast shadows — zero repetitive stamped boulder sprites!
fn render_rock_formations(
    data: &mut [u8],
    a: &FieldAnalysis,
    cam: Camera,
    clip: (i32, i32, i32, i32),
) {
    let rock_tex = art_pack::rock();
    let pitch = VIEW_PW;
    let inv_cell = 1.0 / CELL_PX as f32;
    let world_ox = cam.x as f32 * CELL_PX as f32;
    let world_oy = cam.y as f32 * CELL_PX as f32;

    // Helper: evaluate angular fractured geological cliff contour at world cell coordinates (wx, wy).
    // Uses ridged angular noise (`1 - |2n - 1|`) + stone facet brightness so edges fracture into
    // sharp natural crags & talus shelves rather than smooth round blobs!
    let eval_rock_field = |wx: f32, wy: f32, tex_lum: f32| -> f32 {
        let base = sample_grid(&a.rock_massif, wx, wy);
        if base <= 0.01 {
            return 0.0;
        }
        let r1 = 1.0 - (2.0 * value_noise(wx * 1.35, wy * 1.35, 1301) - 1.0).abs();
        let r2 = 1.0 - (2.0 * value_noise(wx * 3.40, wy * 3.40, 1427) - 1.0).abs();
        let tex_ledge = (tex_lum - 0.42) * 0.24;
        base + (r1 - 0.52) * 0.28 + (r2 - 0.52) * 0.14 + tex_ledge
    };

    // Pass 1: Grounded SE cast cliff shadow onto the surrounding meadow & scree apron
    for py in clip.1..clip.3 {
        let wy = cam.y as f32 + (py as f32 + 0.5) * inv_cell;
        let swy = wy - 0.26;
        let wpy = world_oy + py as f32;
        let row_off = py as usize * pitch;
        for px in clip.0..clip.2 {
            let wx = cam.x as f32 + (px as f32 + 0.5) * inv_cell;
            let swx = wx - 0.24;
            let sh_base = sample_grid(&a.rock_massif, swx, swy);
            if sh_base < 0.16 {
                continue;
            }
            let here_base = sample_grid(&a.rock_massif, wx, wy);
            if here_base > 0.80 {
                continue;
            }
            let wpx = world_ox + px as f32;
            let sc = rock_tex.sample_u8(((wpx - 23.0) * 0.92) as i32, ((wpy - 25.0) * 0.92) as i32);
            let slum = (f32::from(sc[0]) * 0.299 + f32::from(sc[1]) * 0.587 + f32::from(sc[2]) * 0.114)
                * (1.0 / 255.0);
            let sf = eval_rock_field(swx, swy, slum);
            let sh_t = smoothstep(0.36, 0.56, sf);
            if sh_t > 0.005 {
                let dim = sh_t * 0.42;
                let di = (row_off + px as usize) * 4;
                let keep = 1.0 - dim;
                data[di] = (f32::from(data[di]) * keep) as u8;
                data[di + 1] = (f32::from(data[di + 1]) * keep) as u8;
                data[di + 2] = (f32::from(data[di + 2]) * (keep + dim * 0.10)) as u8;
            }
        }
    }

    // Pass 2: Continuous 3D fractured limestone/granite massif with steep NW/SE cliff relief
    for py in clip.1..clip.3 {
        let wy = cam.y as f32 + (py as f32 + 0.5) * inv_cell;
        let wpy = world_oy + py as f32;
        let row_off = py as usize * pitch;
        for px in clip.0..clip.2 {
            let wx = cam.x as f32 + (px as f32 + 0.5) * inv_cell;
            let base = sample_grid(&a.rock_massif, wx, wy);
            if base < 0.16 {
                continue;
            }
            let wpx = world_ox + px as f32;
            let tx = (wpx * 0.92).floor() as i32;
            let ty = (wpy * 0.92).floor() as i32;
            let c0 = rock_tex.sample_u8(tx, ty);
            let lum = (f32::from(c0[0]) * 0.299 + f32::from(c0[1]) * 0.587 + f32::from(c0[2]) * 0.114)
                * (1.0 / 255.0);

            let rf = eval_rock_field(wx, wy, lum);
            // Crisp jagged rock-edge alpha cutoff (breaks cleanly along limestone ledges!)
            let alpha = smoothstep(0.45, 0.52, rf);
            if alpha <= 0.004 {
                continue;
            }

            // Large-scale natural mineral tone variation across huge highland ridges
            let macro_light = value_noise(wx * 0.22, wy * 0.22, 1511);
            let macro_warm = value_noise(wx * 0.28 + 11.4, wy * 0.28 - 7.2, 1609);
            let sun_mod = 0.92 + 0.18 * macro_light;
            let warm_shift = (macro_warm - 0.5) * 0.14;

            // Dramatic 3D volumetric highland ridge & cliff escarpment shading:
            // Sample a wide NW-SE elevation slope so the entire massif rises organically toward its
            // sunlit crest while the SE cliff faces plunge into cool deep slate shadow!
            let r_nw = sample_grid(&a.rock_massif, wx - 0.55, wy - 0.55);
            let r_se = sample_grid(&a.rock_massif, wx + 0.55, wy + 0.55);
            let slope = (r_se - r_nw).clamp(-1.0, 1.0);
            let edge_w = (1.0 - smoothstep(0.50, 0.99, base)).clamp(0.0, 1.0);
            // Subtle elevation lift toward the massif's interior ridge crest
            let crest_lift = smoothstep(0.55, 0.98, base) * 0.14;
            let mut rim = 0.94 + crest_lift + slope * (0.18 + edge_w * 0.30);
            let cool_shadow = if slope < 0.0 { (-slope) * (8.0 + edge_w * 14.0) } else { 0.0 };
            // Grounded dark rock-to-earth basal crease right along the outer 3px skirt
            let basal = 1.0 - smoothstep(0.45, 0.62, rf);
            rim *= 1.0 - basal * 0.26;

            let mul = sun_mod * rim;
            let mut rr = f32::from(c0[0]) * mul * (1.0 + warm_shift);
            let mut rg = f32::from(c0[1]) * mul * (1.0 + warm_shift * 0.55);
            let mut rb = f32::from(c0[2]) * mul * (1.0 - warm_shift * 0.45) + cool_shadow;

            // Subtle weathered highland moss clinging along the lower basal edge where stone meets meadow
            let basal_moss = (1.0 - smoothstep(0.48, 0.72, rf))
                * smoothstep(0.48, 0.80, value_noise(wx * 2.4, wy * 2.4, 1723))
                * 0.38;
            if basal_moss > 0.01 {
                rr = rr * (1.0 - basal_moss) + 64.0 * basal_moss;
                rg = rg * (1.0 - basal_moss) + 88.0 * basal_moss;
                rb = rb * (1.0 - basal_moss) + 34.0 * basal_moss;
            }

            let di = (row_off + px as usize) * 4;
            let cr = rr.clamp(0.0, 255.0);
            let cg = rg.clamp(0.0, 255.0);
            let cb = rb.clamp(0.0, 255.0);
            if alpha >= 0.996 {
                data[di] = cr as u8;
                data[di + 1] = cg as u8;
                data[di + 2] = cb as u8;
                data[di + 3] = 255;
            } else {
                let inv = 1.0 - alpha;
                data[di] = (f32::from(data[di]) * inv + cr * alpha) as u8;
                data[di + 1] = (f32::from(data[di + 1]) * inv + cg * alpha) as u8;
                data[di + 2] = (f32::from(data[di + 2]) * inv + cb * alpha) as u8;
                data[di + 3] = 255;
            }
        }
    }
}

/// Draw subtle grounded dark-bark oak trunks & flared roots tucked cleanly underneath the
/// southern overhanging forest eaves (never poking bush foliage out onto the open meadow).
fn draw_edge_trunks(
    data: &mut [u8],
    pitch: usize,
    clip: (i32, i32, i32, i32),
    trunks: &[(f32, f32, f32, f32, u32)],
) {
    for &(tx, ty, tw, th, hk) in trunks {
        let lean = (((hk >> 24) & 0x1f) as f32 / 31.0 - 0.5) * 4.5;
        let x0 = (tx - tw * 1.4 - 6.0).floor() as i32;
        let x1 = (tx + tw * 1.6 + 10.0).ceil() as i32;
        let y0 = (ty - th - 4.0).floor() as i32;
        let y1 = (ty + 7.0).ceil() as i32;

        for py in y0.max(clip.1)..y1.min(clip.3) {
            let dy = py as f32 - ty; // <= 0 along trunk up to -th, > 0 at root flare
            let row_off = py as usize * pitch;
            for px in x0.max(clip.0)..x1.min(clip.2) {
                let dx = px as f32 - tx;

                // Soft grounded root shadow extending slightly SE onto the meadow grass
                if dy >= -4.0 && dy <= 6.5 {
                    let sdx = (dx - 4.0) / (tw * 1.25);
                    let sdy = (dy - 1.5) / 5.2;
                    let sd2 = sdx * sdx + sdy * sdy;
                    if sd2 < 1.0 {
                        let sh = (1.0 - sd2) * 0.44;
                        let di = (row_off + px as usize) * 4;
                        let keep = 1.0 - sh;
                        data[di] = (f32::from(data[di]) * keep) as u8;
                        data[di + 1] = (f32::from(data[di + 1]) * keep) as u8;
                        data[di + 2] = (f32::from(data[di + 2]) * keep) as u8;
                    }
                }

                // Shaded gnarled bark trunk rising into the overhanging southern canopy
                if dy >= -th && dy <= 2.5 {
                    let t = ((-dy) / th).clamp(0.0, 1.0); // 0 at ground roots, 1 under eaves
                    let cx_at_y = lean * t;
                    // Flared buttress roots at ground, tapering cleanly upward
                    let root_flare = (1.0 - t * 3.5).max(0.0);
                    let half_w = tw * (0.46 - 0.10 * t + 0.34 * root_flare * root_flare);
                    let dist = dx - cx_at_y;
                    let ad = dist.abs();
                    if ad <= half_w + 1.0 {
                        let aa = (half_w + 1.0 - ad).clamp(0.0, 1.0);
                        // Cylindrical bark shading: subtle warm lit left edge -> deep dark bark right edge,
                        // darkening smoothly upward under the overhanging forest eaves!
                        let u = (dist / half_w.max(1.0)).clamp(-1.0, 1.0); // -1 left, +1 right
                        let ridge = ((px as f32 * 0.55 + py as f32 * 0.14).sin() * 0.5 + 0.5) * 0.18;
                        let shade_y = 0.54 + 0.46 * (1.0 - t * 0.72); // darker up under the eaves
                        let lit = ((0.64 - 0.38 * u) + ridge) * shade_y;
                        let br = (62.0 * lit).clamp(12.0, 96.0);
                        let bg = (46.0 * lit).clamp(10.0, 74.0);
                        let bb = (30.0 * lit).clamp(8.0, 52.0);
                        let di = (row_off + px as usize) * 4;
                        data[di] = (f32::from(data[di]) * (1.0 - aa) + br * aa) as u8;
                        data[di + 1] = (f32::from(data[di + 1]) * (1.0 - aa) + bg * aa) as u8;
                        data[di + 2] = (f32::from(data[di + 2]) * (1.0 - aa) + bb * aa) as u8;
                    }
                }
            }
        }
    }
}

/// Render dense aerial top-down woodland forests as a continuous seamless high-resolution
/// botanical canopy (`tex-canopy.qoi`) with organic irregular tree-crown edge scalloping,
/// texture-driven leafy silhouettes, grounded SE ground shadows, and 3D edge volume shading.
fn render_forest_canopy(
    data: &mut [u8],
    a: &FieldAnalysis,
    cam: Camera,
    clip: (i32, i32, i32, i32),
    edge_trunks: &[(f32, f32, f32, f32, u32)],
) {
    let canopy_tex = art_pack::canopy();
    let pitch = VIEW_PW;
    let inv_cell = 1.0 / CELL_PX as f32;
    let world_ox = cam.x as f32 * CELL_PX as f32;
    let world_oy = cam.y as f32 * CELL_PX as f32;

    // Helper: evaluate scalloped organic woodland canopy field at world cell coordinates (wx, wy).
    // Combines the blurred woodland grid with multi-scale tree-crown billows so forest edges
    // bulge naturally into irregular interlocking treetops — zero grid edges, zero pom-pom stamps!
    let eval_crown_field = |wx: f32, wy: f32, tex_lum: f32| -> f32 {
        let base = sample_grid(&a.wood_canopy, wx, wy);
        if base <= 0.01 {
            return 0.0;
        }
        // Large tree-crown lobes (~1.1 cells wide) + medium bough billows (~0.4 cells wide)
        let n_crown = value_noise(wx * 1.45, wy * 1.45, 521) - 0.5;
        let n_bough = value_noise(wx * 3.80, wy * 3.80, 617) - 0.5;
        // Let bright sunlit leaf clusters in tex-canopy.qoi protrude outward while dark crevices indent!
        let tex_edge = (tex_lum - 0.28) * 0.24;
        base + n_crown * 0.28 + n_bough * 0.12 + tex_edge
    };

    // Pass 1: Cast soft dark-olive canopy shadow onto the meadow/riverbanks SE of every forest edge
    for py in clip.1..clip.3 {
        let wy = cam.y as f32 + (py as f32 + 0.5) * inv_cell;
        let swy = wy - 0.28; // Look NW toward overhanging trees casting shadow SE
        let row_off = py as usize * pitch;
        let wpy = world_oy + py as f32;
        for px in clip.0..clip.2 {
            let wx = cam.x as f32 + (px as f32 + 0.5) * inv_cell;
            let swx = wx - 0.22;
            let sh_base = sample_grid(&a.wood_canopy, swx, swy);
            if sh_base < 0.14 {
                continue;
            }
            // Skip shadow pass deep inside solid forest interior (will be fully covered by canopy)
            let here_base = sample_grid(&a.wood_canopy, wx, wy);
            if here_base > 0.78 {
                continue;
            }
            let wpx = world_ox + px as f32;
            let sc = canopy_tex.sample_u8(((wpx - 21.0) * 0.92) as i32, ((wpy - 27.0) * 0.92) as i32);
            let slum = (f32::from(sc[0]) * 0.299 + f32::from(sc[1]) * 0.587 + f32::from(sc[2]) * 0.114)
                * (1.0 / 255.0);
            let sf = eval_crown_field(swx, swy, slum);
            let sh_t = smoothstep(0.32, 0.52, sf);
            if sh_t > 0.005 {
                let dim = sh_t * 0.44;
                let di = (row_off + px as usize) * 4;
                let keep = 1.0 - dim;
                data[di] = (f32::from(data[di]) * keep) as u8;
                data[di + 1] = (f32::from(data[di + 1]) * (keep + dim * 0.06)) as u8;
                data[di + 2] = (f32::from(data[di + 2]) * (keep + dim * 0.04)) as u8;
            }
        }
    }

    // Pass 2: Subtle shaded oak trunks emerging into the southern forest shadow right beneath eaves
    if !edge_trunks.is_empty() {
        draw_edge_trunks(data, pitch, clip, edge_trunks);
    }

    // Pass 3: Continuous dense overhead aerial forest canopy with crisp leafy edge & 3D depth rim
    for py in clip.1..clip.3 {
        let wy = cam.y as f32 + (py as f32 + 0.5) * inv_cell;
        // Slight northward canopy lift along southern edges so trunks peek naturally from beneath!
        let wpy = world_oy + py as f32;
        let row_off = py as usize * pitch;
        for px in clip.0..clip.2 {
            let wx = cam.x as f32 + (px as f32 + 0.5) * inv_cell;
            let base = sample_grid(&a.wood_canopy, wx, wy);
            if base < 0.16 {
                continue;
            }
            let wpx = world_ox + px as f32;
            // Sample seamless 512x512 aerial botanical canopy at crisp 0.92x world scale (~5.8 cells repeat)
            let tx = (wpx * 0.92).floor() as i32;
            let ty = (wpy * 0.92).floor() as i32;
            let c0 = canopy_tex.sample_u8(tx, ty);
            let lum = (f32::from(c0[0]) * 0.299 + f32::from(c0[1]) * 0.587 + f32::from(c0[2]) * 0.114)
                * (1.0 / 255.0);

            let cf = eval_crown_field(wx, wy, lum);
            // Crisp antialiased leafy edge transition (individual leaf tufts cleanly break the edge!)
            let alpha = smoothstep(0.42, 0.50, cf);
            if alpha <= 0.004 {
                continue;
            }

            // Large-scale natural world-space sunlight/cloud dapple & subtle woodland hue drift
            // so even a 20-tile contiguous forest has zero detectable texture repeat!
            let macro_sun = value_noise(wx * 0.24, wy * 0.24, 911);
            let macro_warm = value_noise(wx * 0.31 + 17.3, wy * 0.31 - 9.7, 977);
            let sun_mod = 0.91 + 0.20 * macro_sun;
            let warm_shift = (macro_warm - 0.5) * 0.14;

            // 3D volumetric forest perimeter shading:
            // Sunlit NW rim rises warmly into sunlight; shaded SE outer eaves drop into rich shadow!
            let mut rim = 1.0f32;
            if base < 0.92 {
                let w_nw = sample_grid(&a.wood_canopy, wx - 0.28, wy - 0.28);
                let w_se = sample_grid(&a.wood_canopy, wx + 0.28, wy + 0.28);
                // Positive when pixel sits on the NW sunlit facing slope of the forest wall
                let slope = (w_se - w_nw).clamp(-1.0, 1.0);
                let edge_weight = (1.0 - smoothstep(0.45, 0.92, base)).clamp(0.0, 1.0);
                rim = 1.0 + slope * edge_weight * 0.24;
                // Slight dark leafy AO along the very outermost 3px overhang lip
                let outer_lip = 1.0 - smoothstep(0.42, 0.58, cf);
                rim *= 1.0 - outer_lip * 0.16;
            }

            let mul = sun_mod * rim;
            let cr = (f32::from(c0[0]) * mul * (1.0 + warm_shift)).clamp(0.0, 255.0);
            let cg = (f32::from(c0[1]) * mul * (1.0 + warm_shift * 0.35)).clamp(0.0, 255.0);
            let cb = (f32::from(c0[2]) * mul * (1.0 - warm_shift * 0.45)).clamp(0.0, 255.0);

            let di = (row_off + px as usize) * 4;
            if alpha >= 0.996 {
                data[di] = cr as u8;
                data[di + 1] = cg as u8;
                data[di + 2] = cb as u8;
                data[di + 3] = 255;
            } else {
                let inv = 1.0 - alpha;
                data[di] = (f32::from(data[di]) * inv + cr * alpha) as u8;
                data[di + 1] = (f32::from(data[di + 1]) * inv + cg * alpha) as u8;
                data[di + 2] = (f32::from(data[di + 2]) * inv + cb * alpha) as u8;
                data[di + 3] = 255;
            }
        }
    }
}
