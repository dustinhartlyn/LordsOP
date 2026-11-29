//! Concept-matched high-resolution AoE2/EE painterly campaign map renderer.
//!
//! Renders continuous, seamlessly blended world-space terrain at full 3x native
//! detail resolution (`1440x1368` physical pixels for the campaign viewport):
//! - Organic domain-warped coastlines with cobalt-teal ocean, turquoise shoals,
//!   white lapping surf foam, golden sandy beaches, and sunlit coastal boulders
//! - Warm golden-hour sunlit meadow grass (`tex-grass`) with dappled sunlight,
//!   wildflower speckles, NW directional hill relief, and seamless seasonal
//!   transitions including crisp winter snowdrifts (`tex-snow`)
//! - Smooth curved sandy-ochre dirt roads with wheel ruts & grassy verges
//! - Dry-stone walled farmland plots (diagonal plowed fallow furrows, golden
//!   wheat waves, and sunlit enclosed cattle pastures)
//! - Blended earthen courtyards beneath every town, castle, and industry site
//! - Strict back-to-front depth-sorted painted isometric props (dense conifer &
//!   oak forests, sculpted limestone mountains, multi-building medieval towns,
//!   all 5 castle tiers, stone quarries, iron mines, lumber sawmills, smithies,
//!   and ruined dwellings) with soft directional SE ground shadows.

use l2_formats::maps::MapSlot;
use l2_kingdom::industry::{self, MapToggle};
use l2_kingdom::map::{self, flags, terrain, CampaignMap, SiteState, MAP_DIM, MAP_TILES};
use l2_kingdom::tables::Commodity;
use l2_view::campaign::{self, Fog, Lattice, Overrides, Viewport, Zoom};
use l2_view::detail::SCALE;
use l2_view::Canvas;
use tiny_skia::{Color, FillRule, GradientStop, Paint, PathBuilder, Pixmap, Point, RadialGradient, SpreadMode, Transform};

use crate::original::art_pack::{self, RawImage};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Key {
    pub slot: usize,
    pub zoom: u8,
    pub view: Viewport,
    pub turn: u32,
    pub season: u8,
    pub fields: u64,
    pub castles: u64,
    pub sites: u64,
    pub fog: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FieldKey {
    slot: usize,
    turn: u32,
    fields: u64,
    castles: u64,
    sites: u64,
    fog: u64,
}

struct WorldFields {
    key: FieldKey,
    land: [f32; MAP_TILES],
    elev: [f32; MAP_TILES],
    wood: [f32; MAP_TILES],
    mtn: [f32; MAP_TILES],
    pad: [f32; MAP_TILES],
    fog_g: [f32; MAP_TILES],
    farm_kind: [u8; MAP_TILES], // 0=none, 1=fallow/plowed, 2=wheat, 3=pasture
    farm_stage: [u8; MAP_TILES],
    road_segs: Vec<(f32, f32, f32, f32)>,
}

pub(super) struct Cache {
    fields: WorldFields,
}

#[derive(Clone, Copy)]
enum PropAtlas {
    Forest,
    Mountains,
    Towns,
    Livestock,
    Castles,
    CastleKeep,
    WorldProps,
}

struct Prop {
    atlas: PropAtlas,
    cell: usize,
    cx: f32,
    foot_y: f32,
    w: f32,
    h: f32,
    tint: [f32; 3],
    snow: f32,
    flip_x: bool,
    shadow_rx: f32,
    shadow_ry: f32,
    shadow_dx: f32,
    shadow_dy: f32,
    shadow_alpha: u8,
}

#[inline]
fn hash2(x: i32, y: i32, seed: u32) -> u32 {
    let mut n = (x as u32).wrapping_mul(0x9e37_79b1)
        ^ (y as u32).wrapping_mul(0x85eb_ca6b)
        ^ seed.wrapping_mul(0xc2b2_ae35);
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846c_a68b);
    n ^ (n >> 16)
}

#[inline]
fn hash_f(x: i32, y: i32, seed: u32) -> f32 {
    (hash2(x, y, seed) & 0xFFFF) as f32 * (1.0 / 65535.0)
}

#[inline]
fn smooth_noise(x: f32, y: f32, seed: u32) -> f32 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - ix as f32;
    let fy = y - iy as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash_f(ix, iy, seed);
    let b = hash_f(ix + 1, iy, seed);
    let c = hash_f(ix, iy + 1, seed);
    let d = hash_f(ix + 1, iy + 1, seed);
    (a + (b - a) * ux) * (1.0 - uy) + (c + (d - c) * ux) * uy
}

#[inline]
fn fbm2(x: f32, y: f32, seed: u32) -> f32 {
    smooth_noise(x, y, seed) * 0.67 + smooth_noise(x * 2.13 + 11.7, y * 2.13 - 5.3, seed ^ 0x55a1) * 0.33
}

#[inline]
fn bilerp_grid(grid: &[f32; MAP_TILES], fx: f32, fy: f32) -> f32 {
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let u = fx - x0 as f32;
    let v = fy - y0 as f32;
    let at = |x: i32, y: i32| -> f32 {
        if (0..MAP_DIM as i32).contains(&x) && (0..MAP_DIM as i32).contains(&y) {
            grid[y as usize * MAP_DIM + x as usize]
        } else {
            0.0
        }
    };
    let a = at(x0, y0);
    let b = at(x0 + 1, y0);
    let c = at(x0, y0 + 1);
    let d = at(x0 + 1, y0 + 1);
    (a + (b - a) * u) * (1.0 - v) + (c + (d - c) * u) * v
}

#[inline]
fn is_water(map: &CampaignMap, idx: usize) -> bool {
    map.county[idx] == 0 || map.flags[idx] & flags::NO_COUNTY != 0
}

#[inline]
fn is_mountain(map: &CampaignMap, idx: usize) -> bool {
    map.flags[idx] & flags::ROUGH != 0 && (map.bank[idx] & map::BANK_SELECTOR) == map::BANK_MOUNTAIN
}

#[inline]
fn is_woodland(map: &CampaignMap, idx: usize) -> bool {
    map.flags[idx] & flags::ROUGH != 0 && (map.bank[idx] & map::BANK_SELECTOR) != map::BANK_MOUNTAIN
}

fn build_fields(key: FieldKey, map: &CampaignMap, fog: Fog<'_>) -> WorldFields {
    let mut land = [0.0f32; MAP_TILES];
    let mut elev_raw = [0.0f32; MAP_TILES];
    let mut wood = [0.0f32; MAP_TILES];
    let mut mtn = [0.0f32; MAP_TILES];
    let mut pad = [0.0f32; MAP_TILES];
    let mut fog_g = [0.0f32; MAP_TILES];
    let mut farm_kind = [0u8; MAP_TILES];
    let mut farm_stage = [0u8; MAP_TILES];

    for y in 0..MAP_DIM {
        for x in 0..MAP_DIM {
            let idx = y * MAP_DIM + x;
            if fog.is_some_and(|f| f(x, y)) {
                fog_g[idx] = 1.0;
            }
            if is_water(map, idx) {
                elev_raw[idx] = -0.35;
                continue;
            }
            land[idx] = 1.0;
            let f = map.flags[idx];
            if is_mountain(map, idx) {
                mtn[idx] = 1.0;
                elev_raw[idx] = 1.0;
            } else if is_woodland(map, idx) {
                wood[idx] = 1.0;
                elev_raw[idx] = 0.28;
            } else {
                elev_raw[idx] = 0.14;
            }
            if f & (flags::CASTLE | flags::SETTLEMENT | flags::PLOT) != 0 {
                pad[idx] = 1.0;
            }
            if f & flags::FARMLAND != 0 {
                let t = map.terrain[idx];
                if (0x0f..=0x16).contains(&t) {
                    farm_kind[idx] = 3; // Pasture
                } else if (0x02..=0x0e).contains(&t) {
                    farm_kind[idx] = 2; // Growing / mature wheat
                    farm_stage[idx] = t - 0x02;
                } else {
                    farm_kind[idx] = 1; // Plowed / fallow / reclaiming / harvested
                }
            }
        }
    }

    // One-pass Gaussian-like blur on elevation for smooth natural hill shading
    let mut elev = [0.0f32; MAP_TILES];
    for y in 0..MAP_DIM {
        for x in 0..MAP_DIM {
            let mut sum = 0.0;
            let mut wt = 0.0;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if (0..MAP_DIM as i32).contains(&nx) && (0..MAP_DIM as i32).contains(&ny) {
                        let w = if dx == 0 && dy == 0 { 4.0 } else if dx == 0 || dy == 0 { 2.0 } else { 1.0 };
                        sum += elev_raw[ny as usize * MAP_DIM + nx as usize] * w;
                        wt += w;
                    }
                }
            }
            elev[y * MAP_DIM + x] = sum / wt;
        }
    }

    // Build smooth organically curved road segments using Chaikin corner rounding
    // so Bresenham stair-step roads sweep gracefully like medieval country lanes!
    let is_road_node = |x: i32, y: i32| -> bool {
        if !(0..MAP_DIM as i32).contains(&x) || !(0..MAP_DIM as i32).contains(&y) {
            return false;
        }
        let i = y as usize * MAP_DIM + x as usize;
        !is_water(map, i) && map.flags[i] & flags::ROAD != 0
    };
    let is_hub = |x: i32, y: i32| -> bool {
        if !(0..MAP_DIM as i32).contains(&x) || !(0..MAP_DIM as i32).contains(&y) {
            return false;
        }
        let i = y as usize * MAP_DIM + x as usize;
        !is_water(map, i) && map.flags[i] & (flags::CASTLE | flags::SETTLEMENT) != 0
    };

    // Build adjacency list per tile for road smoothing
    let mut adj: Vec<Vec<(f32, f32)>> = vec![Vec::new(); MAP_TILES];
    for y in 0..MAP_DIM as i32 {
        for x in 0..MAP_DIM as i32 {
            if !is_road_node(x, y) {
                continue;
            }
            let idx = y as usize * MAP_DIM + x as usize;
            for &(dx, dy) in &[(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if is_road_node(x + dx, y + dy) {
                    adj[idx].push(((x + dx) as f32, (y + dy) as f32));
                } else if is_hub(x + dx, y + dy) {
                    adj[idx].push((x as f32 + dx as f32 * 0.78, y as f32 + dy as f32 * 0.78));
                }
            }
            // Also accept diagonal road neighbors only if no orthogonal link shares them
            for &(dx, dy) in &[(1, 1), (-1, 1), (1, -1), (-1, -1)] {
                if is_road_node(x + dx, y + dy)
                    && !is_road_node(x + dx, y)
                    && !is_road_node(x, y + dy)
                {
                    adj[idx].push(((x + dx) as f32, (y + dy) as f32));
                }
            }
        }
    }

    let mut road_segs = Vec::with_capacity(768);
    for y in 0..MAP_DIM as i32 {
        for x in 0..MAP_DIM as i32 {
            let idx = y as usize * MAP_DIM + x as usize;
            if adj[idx].is_empty() {
                if is_road_node(x, y) {
                    road_segs.push((x as f32 - 0.15, y as f32, x as f32 + 0.15, y as f32));
                }
                continue;
            }
            let (fx, fy) = (x as f32, y as f32);
            if adj[idx].len() == 2 {
                // Smooth quadratic Bezier approximation through midpoint -> corner -> midpoint!
                let (ax, ay) = adj[idx][0];
                let (bx, by) = adj[idx][1];
                let m0 = (0.5 * (fx + ax), 0.5 * (fy + ay));
                let m1 = (0.5 * (fx + bx), 0.5 * (fy + by));
                let c0 = (0.25 * m0.0 + 0.50 * fx + 0.25 * m1.0, 0.25 * m0.1 + 0.50 * fy + 0.25 * m1.1);
                let q1 = (0.5625 * m0.0 + 0.375 * fx + 0.0625 * m1.0, 0.5625 * m0.1 + 0.375 * fy + 0.0625 * m1.1);
                let q2 = (0.0625 * m0.0 + 0.375 * fx + 0.5625 * m1.0, 0.0625 * m0.1 + 0.375 * fy + 0.5625 * m1.1);
                road_segs.push((m0.0, m0.1, q1.0, q1.1));
                road_segs.push((q1.0, q1.1, c0.0, c0.1));
                road_segs.push((c0.0, c0.1, q2.0, q2.1));
                road_segs.push((q2.0, q2.1, m1.0, m1.1));
            } else {
                // Junction or endpoint: connect center smoothly to each neighbor midpoint
                for &(nx, ny) in &adj[idx] {
                    road_segs.push((fx, fy, 0.5 * (fx + nx), 0.5 * (fy + ny)));
                }
            }
        }
    }

    WorldFields { key, land, elev, wood, mtn, pad, fog_g, farm_kind, farm_stage, road_segs }
}

#[inline]
fn dist_sq_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let apx = px - ax;
    let apy = py - ay;
    let len2 = abx * abx + aby * aby;
    let t = if len2 > 1e-6 { ((apx * abx + apy * aby) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let dx = px - (ax + abx * t);
    let dy = py - (ay + aby * t);
    dx * dx + dy * dy
}

#[inline]
fn tile_to_screen_f(tx: f32, ty: f32, view: Viewport, zoom: &Zoom) -> (f32, f32) {
    let cx = zoom.view_x as f32
        + (32.0 - view.col as f32) * zoom.pitch as f32
        + (tx - ty) * zoom.half_pitch as f32;
    let cy = zoom.view_y as f32
        + (2.0 - view.row as f32) * zoom.row_step as f32
        + (tx + ty) * zoom.row_step as f32;
    (cx, cy)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    cache: &mut Option<Cache>,
    canvas: &mut Canvas,
    key: Key,
    zoom: &Zoom,
    _slot: &MapSlot<'_>,
    _lattice: &Lattice,
    map: &CampaignMap,
    _graphics: &Overrides,
    fog: Fog<'_>,
) {
    canvas.enable_detail();

    let fkey = FieldKey {
        slot: key.slot,
        turn: key.turn,
        fields: key.fields,
        castles: key.castles,
        sites: key.sites,
        fog: key.fog,
    };
    let rebuild_fields = cache.as_ref().is_none_or(|c| c.fields.key != fkey);
    if rebuild_fields {
        *cache = Some(Cache { fields: build_fields(fkey, map, fog) });
    }
    let wf = &cache.as_ref().unwrap().fields;

    let clip = zoom.clip();
    let lw = (clip.x1 - clip.x0).max(1) as usize;
    let lh = (clip.y1 - clip.y0).max(1) as usize;
    let pw = lw * SCALE;
    let ph = lh * SCALE;
    let mut pix = Pixmap::new(pw as u32, ph as u32).unwrap();

    let season = campaign::season_slot(key.season); // 0=Spring, 1=Summer, 2=Autumn, 3=Winter
    let far = zoom.id == campaign::FAR.id;
    let snow_amt = if season == 3 { 1.0_f32 } else { 0.0 };

    // Continuous affine inverse coefficients: (lx, ly) -> (tx, ty)
    let origin_cx = zoom.view_x as f32 + (32.0 - key.view.col as f32) * zoom.pitch as f32;
    let origin_cy = zoom.view_y as f32 + (2.0 - key.view.row as f32) * zoom.row_step as f32;
    let inv_hp = 1.0 / zoom.half_pitch as f32;
    let inv_rs = 1.0 / zoom.row_step as f32;
    let inv_scale = 1.0 / SCALE as f32;

    // Visible tile bounds (for fast road-segment culling)
    let corner_t = |lx: f32, ly: f32| -> (f32, f32) {
        let u = (lx - origin_cx) * inv_hp;
        let v = (ly - origin_cy) * inv_rs;
        (0.5 * (u + v), 0.5 * (v - u))
    };
    let c0 = corner_t(clip.x0 as f32, clip.y0 as f32);
    let c1 = corner_t(clip.x1 as f32, clip.y0 as f32);
    let c2 = corner_t(clip.x0 as f32, clip.y1 as f32);
    let c3 = corner_t(clip.x1 as f32, clip.y1 as f32);
    let tx_min = c0.0.min(c1.0).min(c2.0).min(c3.0) - 2.5;
    let tx_max = c0.0.max(c1.0).max(c2.0).max(c3.0) + 2.5;
    let ty_min = c0.1.min(c1.1).min(c2.1).min(c3.1) - 2.5;
    let ty_max = c0.1.max(c1.1).max(c2.1).max(c3.1) + 2.5;

    // Filter road segments strictly to those overlapping the visible viewport
    let vis_roads: Vec<(f32, f32, f32, f32)> = wf
        .road_segs
        .iter()
        .copied()
        .filter(|&(ax, ay, bx, by)| {
            ax.max(bx) >= tx_min && ax.min(bx) <= tx_max && ay.max(by) >= ty_min && ay.min(by) <= ty_max
        })
        .collect();

    // Spatial tile-grid acceleration for road lookup (fast O(1) per pixel!)
    let mut road_bucket = vec![Vec::<u16>::new(); MAP_TILES];
    for (si, &(ax, ay, bx, by)) in vis_roads.iter().enumerate() {
        let x0 = (ax.min(bx).floor() as i32 - 1).clamp(0, MAP_DIM as i32 - 1);
        let x1 = (ax.max(bx).ceil() as i32 + 1).clamp(0, MAP_DIM as i32 - 1);
        let y0 = (ay.min(by).floor() as i32 - 1).clamp(0, MAP_DIM as i32 - 1);
        let y1 = (ay.max(by).ceil() as i32 + 1).clamp(0, MAP_DIM as i32 - 1);
        for ry in y0..=y1 {
            for rx in x0..=x1 {
                road_bucket[ry as usize * MAP_DIM + rx as usize].push(si as u16);
            }
        }
    }

    let grass_tex = art_pack::grass();
    let water_tex = art_pack::water();
    let earth_tex = art_pack::earth();
    let wheat_tex = art_pack::wheat();
    let snow_tex = art_pack::snow();
    let tex_world_scale = if far { 16.0_f32 } else { 58.0_f32 };

    // -----------------------------------------------------------------------
    // PASS 1: Continuous World-Space Painterly Ground, Coast, Roads & Farms
    // -----------------------------------------------------------------------
    let data = pix.data_mut();
    for py in 0..ph {
        let ly = clip.y0 as f32 + (py as f32 + 0.5) * inv_scale;
        let v = (ly - origin_cy) * inv_rs;
        let row_off = py * pw;
        for px in 0..pw {
            let lx = clip.x0 as f32 + (px as f32 + 0.5) * inv_scale;
            let u = (lx - origin_cx) * inv_hp;
            let tx = 0.5 * (u + v);
            let ty = 0.5 * (v - u);

            // World-space texture coords (locked to world so scrolling never swims!)
            let wu = (u * tex_world_scale) as i32;
            let wv = (v * tex_world_scale) as i32;

            // Organic domain warp for coastlines, woodland floors & pads (zero boxy diamonds!)
            let warp_x = (fbm2(tx * 1.15, ty * 1.15, 0x11) - 0.5) * 0.28;
            let warp_y = (fbm2(tx * 1.15 + 19.3, ty * 1.15 - 7.1, 0x29) - 0.5) * 0.28;
            let wtx = tx + warp_x;
            let wty = ty + warp_y;

            let land_v = bilerp_grid(&wf.land, wtx, wty);

            // Base ocean -> turquoise coastal shoals -> lapping white surf -> sandy beach
            let [mut r, mut g, mut b] = if land_v < 0.50 {
                let wt = water_tex.sample_u8(wu, wv);
                let wt2 = water_tex.sample_u8(wu / 2 + 73, wv / 2 - 41);
                let wr = f32::from(wt[0]) * 0.65 + f32::from(wt2[0]) * 0.35;
                let wg = f32::from(wt[1]) * 0.65 + f32::from(wt2[1]) * 0.35;
                let wb = f32::from(wt[2]) * 0.65 + f32::from(wt2[2]) * 0.35;
                let shoal = ((land_v - 0.16) / 0.34).clamp(0.0, 1.0);
                // Deep AoE2 sunlit cobalt-teal water shifting to bright turquoise shoals
                let mut cr = wr * (0.42 + shoal * 0.42) + 8.0 + shoal * 24.0;
                let mut cg = wg * (0.64 + shoal * 0.38) + 18.0 + shoal * 34.0;
                let mut cb = wb * (0.86 + shoal * 0.20) + 28.0 + shoal * 18.0;
                if season == 3 {
                    cr += 10.0;
                    cg += 14.0;
                    cb += 22.0;
                }
                // Crisp organic white shoreline wave foam right along the beach edge!
                let foam_band = 1.0 - ((land_v - 0.445).abs() / 0.055).min(1.0);
                let wave_ripple = fbm2(tx * 4.2, ty * 4.2, 0x77);
                let foam = (foam_band * (0.48 + 0.72 * wave_ripple)).clamp(0.0, 0.88);
                // Secondary fainter offshore breaker ripple
                let foam2_band = 1.0 - ((land_v - 0.355).abs() / 0.028).min(1.0);
                let foam2 = (foam2_band * (wave_ripple - 0.42).max(0.0) * 1.1).clamp(0.0, 0.45);
                let f_tot = foam.max(foam2);
                cr += (242.0 - cr) * f_tot;
                cg += (248.0 - cg) * f_tot;
                cb += (246.0 - cb) * f_tot;
                [cr, cg, cb]
            } else {
                // Continuous sunlit land!
                let gt = grass_tex.sample_u8(wu, wv);
                let et = earth_tex.sample_u8(wu, wv);
                let gd0 = (f32::from(gt[0]) - grass_tex.mean[0]) * 0.62;
                let gd1 = (f32::from(gt[1]) - grass_tex.mean[1]) * 0.68;
                let gd2 = (f32::from(gt[2]) - grass_tex.mean[2]) * 0.52;
                let ed = (f32::from(et[0]) - earth_tex.mean[0]) * 0.45;

                // Broad sunlit golden-hour meadow dapple (matches concept_map_aoe2_1795839959187.jpg!)
                let dapple = fbm2(tx * 0.55, ty * 0.55, 0x33);
                let micro = smooth_noise(tx * 3.1, ty * 3.1, 0x45);

                // NW directional hillslope sunlight shading
                let ex = bilerp_grid(&wf.elev, tx + 0.35, ty) - bilerp_grid(&wf.elev, tx - 0.35, ty);
                let ey = bilerp_grid(&wf.elev, tx, ty + 0.35) - bilerp_grid(&wf.elev, tx, ty - 0.35);
                let slope = (-ex * 34.0 - ey * 38.0).clamp(-32.0, 34.0);

                // Seasonal base meadow palette
                let (mut cr, mut cg, mut cb) = match season {
                    0 => {
                        // Spring: vibrant sunlit AoE2 emerald-olive meadow
                        let s = dapple * 0.75 + micro * 0.25;
                        (
                            110.0 + s * 46.0 + gd0 + slope * 0.85,
                            140.0 + s * 36.0 + gd1 + slope * 0.90,
                            54.0 + s * 20.0 + gd2 + slope * 0.45,
                        )
                    }
                    1 => {
                        // Summer: warm golden-hour olive-emerald meadow (exact concept art!)
                        let s = dapple * 0.78 + micro * 0.22;
                        (
                            126.0 + s * 48.0 + gd0 + slope * 0.90,
                            144.0 + s * 32.0 + gd1 + slope * 0.88,
                            56.0 + s * 18.0 + gd2 + slope * 0.42,
                        )
                    }
                    2 => {
                        // Autumn: rich warm golden-ochre & olive harvest meadow
                        let s = dapple * 0.75 + micro * 0.25;
                        (
                            146.0 + s * 44.0 + gd0 + slope * 0.88,
                            132.0 + s * 28.0 + gd1 + slope * 0.78,
                            58.0 + s * 16.0 + gd2 + slope * 0.40,
                        )
                    }
                    _ => {
                        // Winter: crisp sunlit painted snowdrifts (`tex-snow.qoi`) with soft blue drift shadows!
                        let st = snow_tex.sample_u8(wu, wv);
                        let st2 = snow_tex.sample_u8(wu / 2 + 120, wv / 2 + 40);
                        let sr = f32::from(st[0]) * 0.72 + f32::from(st2[0]) * 0.28;
                        let sg = f32::from(st[1]) * 0.72 + f32::from(st2[1]) * 0.28;
                        let sb = f32::from(st[2]) * 0.72 + f32::from(st2[2]) * 0.28;
                        (
                            sr + slope * 0.62 - (1.0 - dapple) * 14.0,
                            sg + slope * 0.66 - (1.0 - dapple) * 10.0,
                            sb + slope * 0.72 - (1.0 - dapple) * 4.0,
                        )
                    }
                };

                // Delicate sunlit tiny wildflowers in Spring/Summer meadows (near zoom)
                if !far && season <= 1 {
                    let fl = hash2((u * 9.0).floor() as i32, (v * 9.0).floor() as i32, 0x91);
                    if fl & 0x7F == 0 {
                        let fx = (u * 9.0).fract() - 0.5;
                        let fy = (v * 9.0).fract() - 0.5;
                        if fx * fx + fy * fy < 0.045 {
                            if fl & 0x80 != 0 {
                                cr = 248.0; cg = 244.0; cb = 216.0;
                            } else {
                                cr = 246.0; cg = 216.0; cb = 92.0;
                            }
                        }
                    }
                }

                // Woodland mossy shaded forest floor (blends trees seamlessly into the earth!)
                let wd = bilerp_grid(&wf.wood, wtx, wty);
                if wd > 0.04 {
                    let k = ((wd - 0.04) / 0.58).clamp(0.0, 0.82);
                    let (fr, fg, fb) = if season == 3 {
                        (134.0 + gd0 * 0.4, 154.0 + gd1 * 0.4, 162.0 + gd2 * 0.4)
                    } else {
                        (66.0 + gd0 * 0.55, 92.0 + gd1 * 0.60, 42.0 + gd2 * 0.45)
                    };
                    cr += (fr - cr) * k;
                    cg += (fg - cg) * k;
                    cb += (fb - cb) * k;
                }

                // Rocky highland scree beneath mountain formations
                let mt = bilerp_grid(&wf.mtn, wtx, wty);
                if mt > 0.05 {
                    let k = ((mt - 0.05) / 0.55).clamp(0.0, 0.85);
                    let (mr, mg, mb) = if season == 3 {
                        (158.0 + ed + slope, 164.0 + ed + slope, 170.0 + ed + slope)
                    } else {
                        (142.0 + ed + slope, 130.0 + ed * 0.9 + slope * 0.9, 102.0 + ed * 0.7 + slope * 0.7)
                    };
                    cr += (mr - cr) * k;
                    cg += (mg - cg) * k;
                    cb += (mb - cb) * k;
                }

                // Warm golden sandy beach smoothly feathering into coastal grass
                if land_v < 0.74 {
                    let sand_k = ((0.74 - land_v) / 0.24).clamp(0.0, 1.0);
                    let smooth_s = sand_k * sand_k * (3.0 - 2.0 * sand_k);
                    let (sr, sg, sb) = if season == 3 {
                        (196.0 + ed * 0.5, 194.0 + ed * 0.5, 184.0 + ed * 0.5)
                    } else {
                        (226.0 + ed * 0.55, 198.0 + ed * 0.48, 144.0 + ed * 0.38)
                    };
                    cr += (sr - cr) * smooth_s;
                    cg += (sg - cg) * smooth_s;
                    cb += (sb - cb) * smooth_s;
                }

                // Blended sunlit earthen courtyard pads beneath towns, castles & industry sites!
                let pd = bilerp_grid(&wf.pad, wtx, wty);
                if pd > 0.14 {
                    let k = ((pd - 0.14) / 0.56).clamp(0.0, 0.72);
                    let (pr, pg, pb) = if season == 3 {
                        (178.0 + ed * 0.6, 172.0 + ed * 0.5, 160.0 + ed * 0.5)
                    } else {
                        (196.0 + ed * 0.75, 162.0 + ed * 0.65, 114.0 + ed * 0.50)
                    };
                    cr += (pr - cr) * k;
                    cg += (pg - cg) * k;
                    cb += (pb - cb) * k;
                }

                // Exact integer tile lookup for farmland plots, dry-stone walls, roads, and borders
                let itx = tx.round() as i32;
                let ity = ty.round() as i32;
                if (0..MAP_DIM as i32).contains(&itx) && (0..MAP_DIM as i32).contains(&ity) {
                    let tidx = ity as usize * MAP_DIM + itx as usize;

                    // 1) Winding sunlit sandy-ochre dirt roads (matches concept art!)
                    let bucket = &road_bucket[tidx];
                    if !bucket.is_empty() {
                        let rw_x = (fbm2(tx * 2.4, ty * 2.4, 0xA3) - 0.5) * 0.13;
                        let rw_y = (fbm2(tx * 2.4 + 7.2, ty * 2.4 - 4.9, 0xB7) - 0.5) * 0.13;
                        let rpx = tx + rw_x;
                        let rpy = ty + rw_y;
                        let mut min_d2 = 9.0_f32;
                        for &si in bucket {
                            let (ax, ay, bx, by) = vis_roads[si as usize];
                            let d2 = dist_sq_seg(rpx, rpy, ax, ay, bx, by);
                            if d2 < min_d2 {
                                min_d2 = d2;
                            }
                        }
                        let d = min_d2.sqrt();
                        let road_half = if far { 0.24 } else { 0.20 };
                        if d < road_half + 0.14 {
                            let core = (1.0 - ((d - road_half * 0.55).max(0.0) / (road_half * 0.45 + 0.14))).clamp(0.0, 1.0);
                            let k = core * core * (3.0 - 2.0 * core);
                            // Subtle darker wheel ruts near center-sides
                            let rut = (1.0 - ((d - road_half * 0.36).abs() / 0.055).min(1.0)) * 0.14;
                            let (rr, rg, rb) = if season == 3 {
                                (168.0 + ed * 0.65, 152.0 + ed * 0.55, 132.0 + ed * 0.45)
                            } else {
                                (214.0 + ed * 0.72, 174.0 + ed * 0.62, 118.0 + ed * 0.48)
                            };
                            let shade = 1.0 - rut;
                            cr += (rr * shade - cr) * k * 0.92;
                            cg += (rg * shade - cg) * k * 0.92;
                            cb += (rb * shade - cb) * k * 0.92;
                        }
                    }

                    // 2) Concept-matched Dry-Stone Walled Farmland Plots (Plowed Fallow, Wheat, Pasture!)
                    let fk = wf.farm_kind[tidx];
                    if fk != 0 {
                        let lx_t = tx - itx as f32; // -0.5 .. +0.5
                        let ly_t = ty - ity as f32;
                        let same = |dx: i32, dy: i32| -> bool {
                            let (nx, ny) = (itx + dx, ity + dy);
                            (0..MAP_DIM as i32).contains(&nx)
                                && (0..MAP_DIM as i32).contains(&ny)
                                && wf.farm_kind[ny as usize * MAP_DIM + nx as usize] == fk
                        };
                        let w_n = !same(0, -1);
                        let w_s = !same(0, 1);
                        let w_w = !same(-1, 0);
                        let w_e = !same(1, 0);
                        let wall_th = if far { 0.11 } else { 0.075 };
                        let on_wall = (w_n && ly_t < -0.5 + wall_th)
                            || (w_s && ly_t > 0.5 - wall_th)
                            || (w_w && lx_t < -0.5 + wall_th)
                            || (w_e && lx_t > 0.5 - wall_th);
                        let inside_margin = 0.02;
                        let inside = (!w_n || ly_t >= -0.5 + inside_margin)
                            && (!w_s || ly_t <= 0.5 - inside_margin)
                            && (!w_w || lx_t >= -0.5 + inside_margin)
                            && (!w_e || lx_t <= 0.5 - inside_margin);

                        if on_wall {
                            // Low sunlit medieval dry-stone field wall (matches concept_map_aoe2_1795839959187.jpg!)
                            let st_n = smooth_noise(tx * 14.0, ty * 14.0, 0xD1);
                            let sunlit_edge = (w_n && ly_t < -0.5 + wall_th * 0.55)
                                || (w_w && lx_t < -0.5 + wall_th * 0.55);
                            let boost = if sunlit_edge { 1.12 } else { 0.84 };
                            let base_s = 136.0 + st_n * 42.0;
                            if season == 3 {
                                cr = base_s * boost * 0.98 + 38.0;
                                cg = base_s * boost * 1.00 + 42.0;
                                cb = base_s * boost * 1.02 + 48.0;
                            } else {
                                cr = base_s * boost * 1.04;
                                cg = base_s * boost * 1.00;
                                cb = base_s * boost * 0.88;
                            }
                        } else if inside {
                            match fk {
                                1 => {
                                    // Plowed Fallow / Reclaiming: crisp diagonal brown soil furrows!
                                    let furrow = (tx * 9.0 * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                                    let ridge = 0.82 + furrow * 0.34;
                                    let (fr, fg, fb) = if season == 3 {
                                        (168.0 + ed * 0.45, 166.0 + ed * 0.45, 164.0 + ed * 0.45)
                                    } else {
                                        (146.0 + ed * 0.7, 108.0 + ed * 0.6, 70.0 + ed * 0.45)
                                    };
                                    cr = fr * ridge;
                                    cg = fg * ridge;
                                    cb = fb * ridge;
                                }
                                2 => {
                                    // Growing -> Ripe Golden Wheat Waves!
                                    let wt = wheat_tex.sample_u8(wu, wv);
                                    let maturity = (f32::from(wf.farm_stage[tidx]) / 10.0).clamp(0.15, 1.0);
                                    let row_wave = ((ty * 8.5 * std::f32::consts::TAU).sin() * 0.08) + 0.96;
                                    let young_r = 128.0 + gd0 * 0.5;
                                    let young_g = 160.0 + gd1 * 0.5;
                                    let young_b = 60.0 + gd2 * 0.4;
                                    let gold_r = f32::from(wt[0]) * 1.06 + 10.0;
                                    let gold_g = f32::from(wt[1]) * 1.02 + 6.0;
                                    let gold_b = f32::from(wt[2]) * 0.85;
                                    cr = (young_r + (gold_r - young_r) * maturity) * row_wave;
                                    cg = (young_g + (gold_g - young_g) * maturity) * row_wave;
                                    cb = (young_b + (gold_b - young_b) * maturity) * row_wave;
                                    if season == 3 {
                                        cr = cr * 0.38 + 220.0 * 0.62;
                                        cg = cg * 0.38 + 228.0 * 0.62;
                                        cb = cb * 0.38 + 234.0 * 0.62;
                                    }
                                }
                                _ => {
                                    // Lush sunlit enclosed cattle pasture grass!
                                    if season != 3 {
                                        cr = (132.0 + dapple * 28.0 + gd0 * 0.72).clamp(0.0, 255.0);
                                        cg = (158.0 + dapple * 24.0 + gd1 * 0.76).clamp(0.0, 255.0);
                                        cb = (58.0 + dapple * 12.0 + gd2 * 0.55).clamp(0.0, 255.0);
                                    }
                                }
                            }
                            // Soft interior cast shadow right below N/W dry-stone walls
                            let in_wall_shadow = (w_n && ly_t < -0.5 + wall_th + 0.045)
                                || (w_w && lx_t < -0.5 + wall_th + 0.045);
                            if in_wall_shadow {
                                cr *= 0.84;
                                cg *= 0.84;
                                cb *= 0.84;
                            }
                        }
                    }

                    // 3) Subtle, understated dashed cartographic county border (blends softly into terrain!)
                    let my_c = map.county[tidx];
                    if my_c != 0 {
                        let lx_t = tx - itx as f32;
                        let ly_t = ty - ity as f32;
                        let diff_c = |dx: i32, dy: i32| -> bool {
                            let (nx, ny) = (itx + dx, ity + dy);
                            if (0..MAP_DIM as i32).contains(&nx) && (0..MAP_DIM as i32).contains(&ny) {
                                let oc = map.county[ny as usize * MAP_DIM + nx as usize];
                                oc != 0 && oc != my_c
                            } else {
                                false
                            }
                        };
                        let bth = if far { 0.095 } else { 0.032 };
                        let (on_h, on_v) = (
                            (ly_t < -0.5 + bth && diff_c(0, -1)) || (ly_t > 0.5 - bth && diff_c(0, 1)),
                            (lx_t < -0.5 + bth && diff_c(-1, 0)) || (lx_t > 0.5 - bth && diff_c(1, 0)),
                        );
                        if on_h || on_v {
                            let along = if on_h { tx } else { ty };
                            let dash = far || ((along * 3.5).rem_euclid(1.0) < 0.62);
                            if dash {
                                let alpha = if far { 0.36 } else { 0.25 };
                                let (br, bg, bb) = if season == 3 {
                                    (96.0, 108.0, 122.0)
                                } else {
                                    (58.0, 48.0, 30.0)
                                };
                                cr = cr * (1.0 - alpha) + br * alpha;
                                cg = cg * (1.0 - alpha) + bg * alpha;
                                cb = cb * (1.0 - alpha) + bb * alpha;
                            }
                        }
                    }
                }

                [cr, cg, cb]
            };

            // Fog of war smooth feathered veil
            let fg_v = bilerp_grid(&wf.fog_g, wtx, wty);
            if fg_v > 0.02 {
                let k = (fg_v * 1.15).clamp(0.0, 0.94);
                r = r * (1.0 - k) + 22.0 * k;
                g = g * (1.0 - k) + 20.0 * k;
                b = b * (1.0 - k) + 18.0 * k;
            }

            let di = (row_off + px) * 4;
            data[di] = r.clamp(0.0, 255.0) as u8;
            data[di + 1] = g.clamp(0.0, 255.0) as u8;
            data[di + 2] = b.clamp(0.0, 255.0) as u8;
            data[di + 3] = 255;
        }
    }

    // -----------------------------------------------------------------------
    // PASS 2: Collect & Depth-Sort All High-Res Painted Isometric Props
    // -----------------------------------------------------------------------
    let s = SCALE as f32;
    let zoom_s = if far { zoom.pitch as f32 / campaign::NEAR.pitch as f32 } else { 1.0 };
    let mut props: Vec<Prop> = Vec::with_capacity(512);

    let x_lo = (tx_min.floor() as i32 - 1).clamp(0, MAP_DIM as i32 - 1) as usize;
    let x_hi = (tx_max.ceil() as i32 + 2).clamp(0, MAP_DIM as i32 - 1) as usize;
    let y_lo = (ty_min.floor() as i32 - 1).clamp(0, MAP_DIM as i32 - 1) as usize;
    let y_hi = (ty_max.ceil() as i32 + 2).clamp(0, MAP_DIM as i32 - 1) as usize;

    let to_pix = |tx: f32, ty: f32| -> (f32, f32) {
        let (sx, sy) = tile_to_screen_f(tx, ty, key.view, zoom);
        ((sx - clip.x0 as f32) * s, (sy - clip.y0 as f32) * s)
    };

    for ty in y_lo..=y_hi {
        for tx in x_lo..=x_hi {
            let idx = ty * MAP_DIM + tx;
            if fog.is_some_and(|f| f(tx, ty)) {
                continue;
            }
            if is_water(map, idx) {
                continue;
            }
            let f = map.flags[idx];
            let h = hash2(tx as i32, ty as i32, key.slot as u32 ^ 0x51a7);

            // 1. Coastal boulders along rugged beach shorelines (near zoom)
            if !far && f == 0 {
                let adj_water = [(1i32, 0), (-1, 0), (0, 1), (0, -1)].iter().find(|&&(dx, dy)| {
                    let (nx, ny) = (tx as i32 + dx, ty as i32 + dy);
                    (0..MAP_DIM as i32).contains(&nx)
                        && (0..MAP_DIM as i32).contains(&ny)
                        && is_water(map, ny as usize * MAP_DIM + nx as usize)
                });
                if let Some(&(wdx, wdy)) = adj_water {
                    if h % 5 == 0 {
                        let (cx, cy) = to_pix(
                            tx as f32 + wdx as f32 * 0.36 + ((h >> 4) % 10) as f32 * 0.02 - 0.10,
                            ty as f32 + wdy as f32 * 0.36 + ((h >> 8) % 10) as f32 * 0.02 - 0.10,
                        );
                        let sz = (24.0 + (h % 12) as f32) * s;
                        props.push(Prop {
                            atlas: PropAtlas::Mountains,
                            cell: 3,
                            cx,
                            foot_y: cy + 5.0 * s,
                            w: sz * 1.25,
                            h: sz,
                            tint: [1.0, 0.99, 0.96],
                            snow: snow_amt * 0.72,
                            flip_x: (h & 1) != 0,
                            shadow_rx: sz * 0.45,
                            shadow_ry: sz * 0.18,
                            shadow_dx: 3.5 * s,
                            shadow_dy: 1.5 * s,
                            shadow_alpha: 95,
                        });
                    }
                }
            }

            // 2. Sculpted Limestone Mountain Ridges & Crags
            if is_mountain(map, idx) {
                let (cx, cy) = to_pix(tx as f32, ty as f32);
                let sz = (if far { 28.0 } else { 66.0 + (h % 14) as f32 }) * zoom_s * s;
                let (atlas, cell) = match h % 5 {
                    0 => (PropAtlas::Mountains, 0),
                    1 => (PropAtlas::Mountains, 1),
                    2 => (PropAtlas::Mountains, 2),
                    3 => (PropAtlas::WorldProps, 2),
                    _ => (PropAtlas::WorldProps, 3),
                };
                let w_mult = if matches!(atlas, PropAtlas::Mountains) { 1.25 } else { 1.05 };
                props.push(Prop {
                    atlas,
                    cell,
                    cx,
                    foot_y: cy + 12.0 * zoom_s * s,
                    w: sz * w_mult,
                    h: sz,
                    tint: if season == 2 { [1.03, 0.98, 0.92] } else { [1.0, 1.0, 1.0] },
                    snow: snow_amt * 0.85,
                    flip_x: (h & 8) != 0,
                    shadow_rx: sz * 0.46,
                    shadow_ry: sz * 0.19,
                    shadow_dx: 7.0 * zoom_s * s,
                    shadow_dy: 2.0 * zoom_s * s,
                    shadow_alpha: 110,
                });
                // Small pine tree tucked on lower mountain flank (matches concept art!)
                if !far && h % 2 == 0 {
                    let (px, py) = to_pix(tx as f32 - 0.28, ty as f32 + 0.24);
                    let tsz = (28.0 + (h % 8) as f32) * s;
                    props.push(Prop {
                        atlas: PropAtlas::Forest,
                        cell: if h & 16 != 0 { 0 } else { 1 },
                        cx: px,
                        foot_y: py + 6.0 * s,
                        w: tsz,
                        h: tsz,
                        tint: [0.96, 1.0, 0.96],
                        snow: snow_amt * 0.78,
                        flip_x: (h & 4) != 0,
                        shadow_rx: tsz * 0.28,
                        shadow_ry: tsz * 0.12,
                        shadow_dx: 4.0 * s,
                        shadow_dy: 1.0 * s,
                        shadow_alpha: 90,
                    });
                }
                continue;
            }

            // 3. Dense Lush Conifer & Oak Forests (overlapping depth-sorted canopies!)
            if is_woodland(map, idx) {
                let count = if far { 1 } else { 3 + (h % 2) as usize };
                for k in 0..count {
                    let hk = hash2(tx as i32 * 5 + k as i32, ty as i32 * 7 + k as i32, key.slot as u32 ^ 0x3b1);
                    let ox = if far { 0.0 } else { ((hk & 0xFF) as f32 / 255.0 - 0.5) * 0.78 };
                    let oy = if far { 0.0 } else { (((hk >> 8) & 0xFF) as f32 / 255.0 - 0.5) * 0.78 };
                    let (cx, cy) = to_pix(tx as f32 + ox, ty as f32 + oy);
                    let cell = match season {
                        2 => {
                            // Autumn: dark evergreens + golden beech + rich russet-amber autumn oak!
                            [0, 1, 2, 5, 6, 7, 7][(hk as usize >> 16) % 7]
                        }
                        3 => {
                            // Winter: lush spruce/pine evergreens + frosted oak clumps
                            [0, 1, 2, 2, 3, 4][(hk as usize >> 16) % 6]
                        }
                        _ => {
                            // Spring/Summer: rich AoE2 mix of spruce clumps & sunlit oaks/beeches!
                            [0, 1, 2, 2, 4, 5, 6][(hk as usize >> 16) % 7]
                        }
                    };
                    let base_sz = if far {
                        22.0 + (hk % 6) as f32
                    } else if matches!(cell, 1 | 2 | 6) {
                        44.0 + (hk % 14) as f32 // multi-tree clumps slightly fuller
                    } else {
                        36.0 + (hk % 12) as f32
                    };
                    let sz = base_sz * zoom_s * s;
                    let shade = 0.92 + ((hk >> 20) & 0xF) as f32 * 0.011;
                    let tint = match season {
                        0 => [shade * 0.96, shade * 1.04, shade * 0.95],
                        1 => [shade * 1.02, shade * 1.01, shade * 0.93],
                        2 => [shade * 1.06, shade * 0.96, shade * 0.88],
                        _ => [shade * 0.92, shade * 0.98, shade * 1.04],
                    };
                    props.push(Prop {
                        atlas: PropAtlas::Forest,
                        cell,
                        cx,
                        foot_y: cy + 7.0 * zoom_s * s,
                        w: sz,
                        h: sz,
                        tint,
                        snow: snow_amt * 0.96,
                        flip_x: (hk & 1) != 0,
                        shadow_rx: sz * 0.34,
                        shadow_ry: sz * 0.14,
                        shadow_dx: 5.5 * zoom_s * s,
                        shadow_dy: 1.5 * zoom_s * s,
                        shadow_alpha: 105,
                    });
                }
                continue;
            }

            // 4. 2x2 Medieval Town Cluster (`flags::CASTLE` = county town!)
            if f & flags::CASTLE != 0 {
                let is_nw = (tx == 0 || map.flags[idx - 1] & flags::CASTLE == 0)
                    && (ty == 0 || map.flags[idx - MAP_DIM] & flags::CASTLE == 0);
                if is_nw {
                    if far {
                        let (cx, cy) = to_pix(tx as f32 + 0.5, ty as f32 + 0.5);
                        let sz = 52.0 * zoom_s * s;
                        props.push(Prop {
                            atlas: PropAtlas::Towns,
                            cell: 0,
                            cx,
                            foot_y: cy + 12.0 * zoom_s * s,
                            w: sz,
                            h: sz,
                            tint: [1.02, 1.0, 0.96],
                            snow: snow_amt * 0.72,
                            flip_x: false,
                            shadow_rx: sz * 0.44,
                            shadow_ry: sz * 0.18,
                            shadow_dx: 5.0 * zoom_s * s,
                            shadow_dy: 2.0 * zoom_s * s,
                            shadow_alpha: 115,
                        });
                    } else {
                        // Cohesive medieval village around a central stone well (exact concept art composition!)
                        // Offsets relative to the 2x2 town center (tx+0.5, ty+0.5)
                        let layout: [(f32, f32, PropAtlas, usize, f32, bool); 7] = [
                            // Manor house / Guildhall anchored north-west
                            (0.08, 0.05, PropAtlas::Towns, 0, 56.0, false),
                            // Yeoman thatched farmhouse north-east
                            (1.02, 0.14, PropAtlas::Towns, 1, 48.0, false),
                            // Barn & granary west
                            (-0.18, 0.76, PropAtlas::Towns, 5, 44.0, false),
                            // Central stone village well right in the sunlit town square!
                            (0.56, 0.58, PropAtlas::Towns, 4, 24.0, false),
                            // Red-tile village cottage south
                            (0.40, 1.12, PropAtlas::Towns, 2, 46.0, false),
                            // Thatched peasant cottage south-east
                            (1.12, 0.96, PropAtlas::Towns, 3, 44.0, true),
                            // Wooden grain supply cart beside the town square!
                            (0.84, 0.72, PropAtlas::Livestock, 5, 22.0, false),
                        ];
                        for &(dx, dy, atlas, cell, sz_log, flip) in &layout {
                            let (cx, cy) = to_pix(tx as f32 + dx, ty as f32 + dy);
                            let sz = sz_log * s;
                            props.push(Prop {
                                atlas,
                                cell,
                                cx,
                                foot_y: cy + 8.0 * s,
                                w: sz,
                                h: sz,
                                tint: [1.02, 1.0, 0.96],
                                snow: snow_amt * 0.74,
                                flip_x: flip,
                                shadow_rx: sz * 0.42,
                                shadow_ry: sz * 0.17,
                                shadow_dx: 5.5 * s,
                                shadow_dy: 2.0 * s,
                                shadow_alpha: 112,
                            });
                        }
                    }
                }
                continue;
            }

            // 5. Standalone Dwelling Plots (`flags::PLOT`) — cottage or charred ruin
            if f & flags::PLOT != 0 {
                let (cx, cy) = to_pix(tx as f32, ty as f32);
                let burnt = map.terrain[idx] == terrain::DWELLING_BURNT;
                let sz = (if far { 26.0 } else { 36.0 }) * zoom_s * s;
                props.push(Prop {
                    atlas: if burnt { PropAtlas::Livestock } else { PropAtlas::Towns },
                    cell: if burnt { 7 } else if h & 1 == 0 { 3 } else { 2 },
                    cx,
                    foot_y: cy + 7.0 * zoom_s * s,
                    w: sz,
                    h: sz,
                    tint: if burnt { [0.92, 0.88, 0.84] } else { [1.0, 1.0, 0.97] },
                    snow: snow_amt * 0.72,
                    flip_x: (h & 2) != 0,
                    shadow_rx: sz * 0.38,
                    shadow_ry: sz * 0.16,
                    shadow_dx: 4.5 * zoom_s * s,
                    shadow_dy: 1.5 * zoom_s * s,
                    shadow_alpha: 100,
                });
                continue;
            }

            // 6. Castles & Industry Sites (`flags::SETTLEMENT`)
            if f & flags::SETTLEMENT != 0 {
                let terr = map.terrain[idx];
                if let Some(level) = terrain::castle_type(terr) {
                    let is_nw = (tx == 0
                        || map.flags[idx - 1] & flags::SETTLEMENT == 0
                        || terrain::castle_type(map.terrain[idx - 1]).is_none())
                        && (ty == 0
                            || map.flags[idx - MAP_DIM] & flags::SETTLEMENT == 0
                            || terrain::castle_type(map.terrain[idx - MAP_DIM]).is_none());
                    if is_nw {
                        let (cx, cy) = to_pix(tx as f32 + 0.5, ty as f32 + 0.5);
                        let sz = (if far { 68.0 } else { 104.0 }) * zoom_s * s;
                        let (atlas, cell) = match level {
                            1 => (PropAtlas::Castles, 0),    // Palisade / Motte & Bailey
                            2 => (PropAtlas::Castles, 1),    // Timber & Stone Keep
                            3 => (PropAtlas::CastleKeep, 0), // Stone Keep
                            4 => (PropAtlas::Castles, 2),    // Stone Castle
                            _ => (PropAtlas::Castles, 3),    // Royal Castle
                        };
                        props.push(Prop {
                            atlas,
                            cell,
                            cx,
                            foot_y: cy + 20.0 * zoom_s * s,
                            w: sz,
                            h: sz,
                            tint: [1.03, 1.01, 0.97],
                            snow: snow_amt * 0.68,
                            flip_x: false,
                            shadow_rx: sz * 0.44,
                            shadow_ry: sz * 0.19,
                            shadow_dx: 9.0 * zoom_s * s,
                            shadow_dy: 3.0 * zoom_s * s,
                            shadow_alpha: 132,
                        });
                    }
                    continue;
                }

                // Industry site (Quarry, Iron Mine, Lumber Camp, Blacksmith/Smithy)
                if let Some(MapToggle::Industry(comm)) = industry::map_toggle_for_graphic(terr) {
                    let wrecked = matches!(map::industry_state(terr), Some((_, SiteState::Wrecked)));
                    let (cx, cy) = to_pix(tx as f32, ty as f32);
                    let (atlas, cell, sz_log) = if wrecked {
                        (PropAtlas::Livestock, 7, 46.0)
                    } else {
                        match comm {
                            Commodity::Stone => (PropAtlas::WorldProps, 0, 56.0),
                            Commodity::Iron => (PropAtlas::WorldProps, 1, 52.0),
                            Commodity::Wood => (PropAtlas::Towns, 7, 50.0),
                            Commodity::Weapons => (PropAtlas::Towns, 6, 48.0),
                        }
                    };
                    let sz = (if far { 34.0 } else { sz_log }) * zoom_s * s;
                    props.push(Prop {
                        atlas,
                        cell,
                        cx,
                        foot_y: cy + 10.0 * zoom_s * s,
                        w: sz,
                        h: sz,
                        tint: if wrecked { [0.82, 0.78, 0.74] } else { [1.02, 1.0, 0.96] },
                        snow: snow_amt * 0.68,
                        flip_x: false,
                        shadow_rx: sz * 0.42,
                        shadow_ry: sz * 0.17,
                        shadow_dx: 5.5 * zoom_s * s,
                        shadow_dy: 2.0 * zoom_s * s,
                        shadow_alpha: if matches!(comm, Commodity::Stone) && !wrecked { 70 } else { 112 },
                    });
                }
            }
        }
    }

    // Strict isometric painter's depth order (back-to-front by foot_y)
    props.sort_by(|a, b| a.foot_y.total_cmp(&b.foot_y));

    for prop in &props {
        // 1. Directional SE contact & cast shadow grounded onto the terrain
        draw_cast_shadow(
            &mut pix,
            prop.cx + prop.shadow_dx,
            prop.foot_y - 3.0 * zoom_s * s + prop.shadow_dy,
            prop.shadow_rx,
            prop.shadow_ry,
            prop.shadow_alpha,
        );
        // 2. High-res bilinear painted prop sprite
        let (img, cell_w): (&RawImage, usize) = match prop.atlas {
            PropAtlas::Forest => (art_pack::prop_camp_forest(), 256),
            PropAtlas::Mountains => (art_pack::prop_camp_mountains(), 320),
            PropAtlas::Towns => (art_pack::prop_camp_towns(), 256),
            PropAtlas::Livestock => (art_pack::prop_camp_livestock(), 256),
            PropAtlas::Castles => (art_pack::prop_castles(), 256),
            PropAtlas::CastleKeep => (art_pack::prop_castle_keep(), 256),
            PropAtlas::WorldProps => (art_pack::prop_world_props(), 256),
        };
        art_pack::stamp_atlas_cell(
            &mut pix,
            img,
            prop.cell * cell_w,
            cell_w,
            prop.cx,
            prop.foot_y,
            prop.w,
            prop.h,
            prop.tint,
            prop.snow,
            prop.flip_x,
        );
    }

    canvas.blit_detail_opaque(pix.data(), pw, clip.x0, clip.y0, clip);
}

fn draw_cast_shadow(pix: &mut Pixmap, cx: f32, cy: f32, rx: f32, ry: f32, alpha: u8) {
    if rx < 1.5 || ry < 1.0 || alpha == 0 {
        return;
    }
    let Some(path) = PathBuilder::from_circle(0.0, 0.0, 1.0) else { return };
    let origin = Point::zero();
    let paint = Paint {
        shader: RadialGradient::new(
            origin,
            origin,
            1.0,
            vec![
                GradientStop::new(0.0, Color::from_rgba8(22, 28, 16, alpha)),
                GradientStop::new(0.55, Color::from_rgba8(22, 28, 16, alpha / 2)),
                GradientStop::new(1.0, Color::from_rgba8(22, 28, 16, 0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap(),
        ..Paint::default()
    };
    let transform = Transform::from_row(rx, 0.0, 0.0, ry, cx, cy);
    pix.fill_path(&path, &paint, FillRule::Winding, transform, None);
}
