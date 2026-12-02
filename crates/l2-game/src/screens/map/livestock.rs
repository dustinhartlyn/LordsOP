//! 3D isometric wooden post-and-rail cattle fences and realistically paced,
//! leg-animated wandering cattle (`prop-camp-cows.qoi` cells 0..8) inside active
//! campaign pastures.
//!
//! Follows the original crowding rules strictly:
//! - `0x0F` / `0x13` (`PASTURE`): 0 cows (empty pasture — no fence or herd)
//! - `0x10` / `0x14` (`PASTURE_LOW`): 1 cow per pasture tile
//! - `0x11` / `0x15` (`PASTURE_CROWDED`): 2 cows per pasture tile
//! - `0x12` / `0x16` (`PASTURE_PACKED`): 3 cows per pasture tile
//!
//! Realistic cattle behavior:
//! - Cows spend most of their time calmly grazing in place (long pauses).
//! - Most moves (~72%) are slow, short head-down grazing shuffles to fresh grass
//!   nearby, stepping hooves in sync with actual distance traveled.
//! - Occasionally (~28%) a cow lifts its head up and ambles slowly with an
//!   alternating walking leg cycle to a different part of the fenced pen before
//!   lowering its head to graze again.

use std::cell::RefCell;
use std::collections::VecDeque;

use l2_kingdom::map::{flags, terrain, CampaignMap, MAP_DIM, MAP_TILES};
use l2_view::campaign::{self, Viewport, Zoom};
use l2_view::detail::SCALE;
use l2_view::{Canvas, Clip};
use tiny_skia::Pixmap;

use crate::original::art_pack::{self, ShadowSpec};

const SPRITE_W: usize = 36;
const SPRITE_H: usize = 26;
const ANCHOR_X_PX: i32 = 13 * SCALE as i32;
const FOOT_OFFSET_Y_PX: i32 = (SPRITE_H as i32 - 3) * SCALE as i32;

/// Number of cows a pasture terrain byte represents (original crowding rules).
#[inline]
pub(super) fn cows_for_terrain(terrain: u8) -> usize {
    match terrain {
        0x10 | 0x14 => 1,
        0x11 | 0x15 => 2,
        0x12 | 0x16 => 3,
        _ => 0,
    }
}

#[inline]
fn is_cattle_tile(map: &CampaignMap, idx: usize) -> bool {
    map.flags[idx] & flags::FARMLAND != 0 && cows_for_terrain(map.terrain[idx]) > 0
}

#[inline]
fn tile_to_phys(tx: f32, ty: f32, view: Viewport, zoom: &Zoom) -> (f32, f32) {
    let s = SCALE as f32;
    let lx = zoom.view_x as f32
        + (32.0 - view.col as f32) * zoom.pitch as f32
        + (tx - ty) * zoom.half_pitch as f32;
    let ly = zoom.view_y as f32
        + (2.0 - view.row as f32) * zoom.row_step as f32
        + (tx + ty) * zoom.row_step as f32;
    (lx * s, ly * s)
}

#[inline]
fn xorshift32(state: &mut u32) -> u32 {
    let mut x = if *state == 0 { 0x6d2b_79f5 } else { *state };
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

#[inline]
fn rand_f32(state: &mut u32) -> f32 {
    (xorshift32(state) & 0xFFFF) as f32 * (1.0 / 65535.0)
}

#[inline]
fn is_tall_obstacle(map: &CampaignMap, tx: i32, ty: i32) -> bool {
    if (tx as u32) >= MAP_DIM as u32 || (ty as u32) >= MAP_DIM as u32 {
        return false;
    }
    let idx = ty as usize * MAP_DIM + tx as usize;
    let f = map.flags[idx];
    if f & (flags::CASTLE | flags::PLOT | flags::ROUGH) != 0 {
        return true;
    }
    if f & flags::SETTLEMENT != 0 && map.terrain[idx] != terrain::CASTLE_PLOT {
        return true;
    }
    false
}

#[derive(Clone, Copy)]
struct FenceSeg {
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    tile_idx: usize,
    /// True only for front-facing (+x / +y) rails with no foreground building/tree
    /// immediately in front of them (so redrawing them over cows never overlaps a
    /// blacksmith, town, cottage, castle, or tree!).
    front_clear: bool,
}

#[derive(Clone)]
struct PastureField {
    tiles: Vec<(u8, u8)>,
    target_cows: usize,
    fence: Vec<FenceSeg>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CowMode {
    /// Standing calmly with head down eating grass for a long realistic pause.
    GrazingStill,
    /// Slowly shuffling a short distance with head down to a nearby patch of grass.
    GrazingShuffle,
    /// Head raised up, walking slowly across to another part of the fenced pen.
    WalkingHeadUp,
}

#[derive(Clone)]
struct CowAgent {
    field_idx: usize,
    wx: f32,
    wy: f32,
    target_x: f32,
    target_y: f32,
    mode: CowMode,
    /// Remaining ticks in `GrazingStill` before picking the next gentle movement.
    pause_ticks: u16,
    /// Cumulative distance walked (in tiles) driving the 2-phase leg stride animation
    /// strictly in sync with actual ground movement (zero sliding!).
    stride_dist: f32,
    /// `true` = facing screen-right (natural sprite orientation), `false` = flipped left.
    facing_right: bool,
    /// `0` = brown-and-white spotted, `1` = warm chestnut, `2` = golden-tan/fawn.
    breed: u8,
    /// Visual logical size (14..=16 logical px) for natural herd variety.
    sz_log: u8,
    /// Base calm walking speed in tiles per tick.
    walk_speed: f32,
    rng: u32,
}

/// Persistent visual-only simulation of all fenced cattle pastures on the campaign map.
pub(super) struct HerdSim {
    signature: u64,
    tile_field: [u16; MAP_TILES],
    /// Bitmask per tile: bit 0 = tall building on (+1, 0) SE, bit 1 = tall building on (0, +1) SW.
    front_building_pad: [u8; MAP_TILES],
    fields: Vec<PastureField>,
    cows: Vec<CowAgent>,
}

impl HerdSim {
    pub(super) fn new() -> Self {
        Self {
            signature: u64::MAX,
            tile_field: [u16::MAX; MAP_TILES],
            front_building_pad: [0; MAP_TILES],
            fields: Vec::new(),
            cows: Vec::new(),
        }
    }

    fn compute_signature(map: &CampaignMap) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        for i in 0..MAP_TILES {
            let count = if map.flags[i] & flags::FARMLAND != 0 {
                cows_for_terrain(map.terrain[i]) as u64
            } else {
                0
            };
            if count > 0 {
                h ^= ((i as u64) << 12) | ((map.county[i] as u64) << 4) | count;
                h = h.wrapping_mul(0x1000_0000_01b3);
            }
        }
        h
    }

    /// Rebuilds connected fenced pastures and reconciles cow counts whenever
    /// cattle fields or crowding levels change (preserving existing cows smoothly).
    pub(super) fn sync(&mut self, map: &CampaignMap) {
        let sig = Self::compute_signature(map);
        if sig == self.signature {
            return;
        }
        self.signature = sig;

        let prev_cows = std::mem::take(&mut self.cows);
        self.tile_field.fill(u16::MAX);
        self.front_building_pad.fill(0);
        self.fields.clear();

        let mut visited = [false; MAP_TILES];
        let mut queue = VecDeque::new();

        for y in 0..MAP_DIM {
            for x in 0..MAP_DIM {
                let start = y * MAP_DIM + x;
                if visited[start] || !is_cattle_tile(map, start) {
                    continue;
                }
                let county = map.county[start];
                let f_id = self.fields.len() as u16;
                let mut tiles = Vec::new();
                let mut target_cows = 0usize;

                visited[start] = true;
                queue.push_back((x, y));
                while let Some((cx, cy)) = queue.pop_front() {
                    let ci = cy * MAP_DIM + cx;
                    self.tile_field[ci] = f_id;
                    tiles.push((cx as u8, cy as u8));
                    target_cows += cows_for_terrain(map.terrain[ci]);

                    for &(dx, dy) in &[(0i32, -1i32), (1, 0), (0, 1), (-1, 0)] {
                        let (nx, ny) = (cx as i32 + dx, cy as i32 + dy);
                        if (nx as u32) < MAP_DIM as u32 && (ny as u32) < MAP_DIM as u32 {
                            let ni = ny as usize * MAP_DIM + nx as usize;
                            if !visited[ni] && map.county[ni] == county && is_cattle_tile(map, ni) {
                                visited[ni] = true;
                                queue.push_back((nx as usize, ny as usize));
                            }
                        }
                    }
                }

                const EDGE: f32 = 0.455;
                let mut fence = Vec::new();
                for &(tx_u, ty_u) in &tiles {
                    let (tx, ty) = (tx_u as i32, ty_u as i32);
                    let ti = ty_u as usize * MAP_DIM + tx_u as usize;
                    let same = |dx: i32, dy: i32| -> bool {
                        let (nx, ny) = (tx + dx, ty + dy);
                        (nx as u32) < MAP_DIM as u32
                            && (ny as u32) < MAP_DIM as u32
                            && self.tile_field[ny as usize * MAP_DIM + nx as usize] == f_id
                    };
                    let fx = tx as f32;
                    let fy = ty as f32;
                    let x_lo = if same(-1, 0) { fx - 0.50 } else { fx - EDGE };
                    let x_hi = if same(1, 0) { fx + 0.50 } else { fx + EDGE };
                    let y_lo = if same(0, -1) { fy - 0.50 } else { fy - EDGE };
                    let y_hi = if same(0, 1) { fy + 0.50 } else { fy + EDGE };
                    // All four sides are already drawn depth-sorted with buildings inside `scape`.
                    // Here we only keep unobstructed front-facing rails (+y / +x) to draw in front
                    // of cows standing behind them without ever overlapping a foreground building!
                    if !same(0, -1) && is_tall_obstacle(map, tx, ty - 1) {
                        self.front_building_pad[ti] |= 8;
                    }
                    if !same(-1, 0) && is_tall_obstacle(map, tx - 1, ty) {
                        self.front_building_pad[ti] |= 4;
                    }
                    if !same(0, 1) {
                        let blocked = is_tall_obstacle(map, tx, ty + 1)
                            || is_tall_obstacle(map, tx + 1, ty + 1)
                            || is_tall_obstacle(map, tx - 1, ty + 1);
                        if blocked {
                            self.front_building_pad[ti] |= 2;
                        } else {
                            fence.push(FenceSeg {
                                ax: x_lo,
                                ay: fy + EDGE,
                                bx: x_hi,
                                by: fy + EDGE,
                                tile_idx: ti,
                                front_clear: true,
                            });
                        }
                    }
                    if !same(1, 0) {
                        let blocked = is_tall_obstacle(map, tx + 1, ty)
                            || is_tall_obstacle(map, tx + 1, ty + 1)
                            || is_tall_obstacle(map, tx + 1, ty - 1);
                        if blocked {
                            self.front_building_pad[ti] |= 1;
                        } else {
                            fence.push(FenceSeg {
                                ax: fx + EDGE,
                                ay: y_lo,
                                bx: fx + EDGE,
                                by: y_hi,
                                tile_idx: ti,
                                front_clear: true,
                            });
                        }
                    }
                }

                self.fields.push(PastureField { tiles, target_cows, fence });
            }
        }

        let mut counts = vec![0usize; self.fields.len()];
        for mut cow in prev_cows {
            let ix = cow.wx.round() as i32;
            let iy = cow.wy.round() as i32;
            if (ix as u32) < MAP_DIM as u32 && (iy as u32) < MAP_DIM as u32 {
                let fid = self.tile_field[iy as usize * MAP_DIM + ix as usize];
                if fid != u16::MAX {
                    let fidx = fid as usize;
                    if counts[fidx] < self.fields[fidx].target_cows {
                        cow.field_idx = fidx;
                        self.cows.push(cow);
                        counts[fidx] += 1;
                    }
                }
            }
        }

        for fidx in 0..self.fields.len() {
            let needed = self.fields[fidx].target_cows.saturating_sub(counts[fidx]);
            if needed == 0 {
                continue;
            }
            let tiles_len = self.fields[fidx].tiles.len();
            for k in 0..needed {
                let slot = counts[fidx] + k;
                let (tx, ty) = self.fields[fidx].tiles[slot % tiles_len];
                let mut rng = (tx as u32)
                    .wrapping_mul(0x9e37_79b1)
                    ^ (ty as u32).wrapping_mul(0x85eb_ca6b)
                    ^ (slot as u32).wrapping_mul(0xc2b2_ae35)
                    ^ 0x51a7_3c91;
                let (wx, wy) = self.random_point_in_tile(fidx, tx, ty, &mut rng);
                // Most cows start peacefully grazing; a few are mid-shuffle or taking a slow stroll.
                let roll = xorshift32(&mut rng) % 10;
                let (mode, target_x, target_y, pause_ticks) = if roll < 7 {
                    (CowMode::GrazingStill, wx, wy, 90 + (xorshift32(&mut rng) % 340) as u16)
                } else if roll < 9 {
                    let (gx, gy) = self.pick_waypoint(fidx, wx, wy, 0.16, 0.48, &mut rng);
                    (CowMode::GrazingShuffle, gx, gy, 0)
                } else {
                    let (gx, gy) = self.pick_waypoint(fidx, wx, wy, 0.65, 2.4, &mut rng);
                    (CowMode::WalkingHeadUp, gx, gy, 0)
                };
                let breed = (xorshift32(&mut rng) % 3) as u8;
                let sz_log = 14 + (xorshift32(&mut rng) % 3) as u8;
                // Slow, realistic heavy-cattle walking speed (~0.0022..0.0034 tiles/tick)
                let walk_speed = 0.0022 + rand_f32(&mut rng) * 0.0012;
                let facing_right = if (target_x - wx).abs() + (target_y - wy).abs() > 0.02 {
                    (target_x - wx) - (target_y - wy) >= 0.0
                } else {
                    (xorshift32(&mut rng) & 1) == 0
                };
                self.cows.push(CowAgent {
                    field_idx: fidx,
                    wx,
                    wy,
                    target_x,
                    target_y,
                    mode,
                    pause_ticks,
                    stride_dist: rand_f32(&mut rng) * 0.2,
                    facing_right,
                    breed,
                    sz_log,
                    walk_speed,
                    rng,
                });
            }
        }
    }

    fn point_inside_field(&self, field_idx: usize, wx: f32, wy: f32) -> bool {
        let ix = wx.round() as i32;
        let iy = wy.round() as i32;
        if (ix as u32) >= MAP_DIM as u32 || (iy as u32) >= MAP_DIM as u32 {
            return false;
        }
        let fid = field_idx as u16;
        let ti = iy as usize * MAP_DIM + ix as usize;
        if self.tile_field[ti] != fid {
            return false;
        }
        const MARGIN: f32 = 0.24;
        let pad = self.front_building_pad[ti];
        let margin_px = if pad & 1 != 0 { 0.36 } else { MARGIN };
        let margin_py = if pad & 2 != 0 { 0.36 } else { MARGIN };
        let margin_nx = if pad & 4 != 0 { 0.52 } else { MARGIN };
        let margin_ny = if pad & 8 != 0 { 0.54 } else { MARGIN };
        let lx = wx - ix as f32;
        let ly = wy - iy as f32;
        let same = |dx: i32, dy: i32| -> bool {
            let (nx, ny) = (ix + dx, iy + dy);
            (nx as u32) < MAP_DIM as u32
                && (ny as u32) < MAP_DIM as u32
                && self.tile_field[ny as usize * MAP_DIM + nx as usize] == fid
        };
        if lx < -0.5 + margin_nx && !same(-1, 0) {
            return false;
        }
        if lx > 0.5 - margin_px && !same(1, 0) {
            return false;
        }
        if ly < -0.5 + margin_ny && !same(0, -1) {
            return false;
        }
        if ly > 0.5 - margin_py && !same(0, 1) {
            return false;
        }
        true
    }

    fn random_point_in_tile(&self, field_idx: usize, tx: u8, ty: u8, rng: &mut u32) -> (f32, f32) {
        let fid = field_idx as u16;
        let (ix, iy) = (tx as i32, ty as i32);
        let ti = ty as usize * MAP_DIM + tx as usize;
        let pad = self.front_building_pad[ti];
        let same = |dx: i32, dy: i32| -> bool {
            let (nx, ny) = (ix + dx, iy + dy);
            (nx as u32) < MAP_DIM as u32
                && (ny as u32) < MAP_DIM as u32
                && self.tile_field[ny as usize * MAP_DIM + nx as usize] == fid
        };
        const MARGIN: f32 = 0.25;
        let lo_x = if same(-1, 0) { -0.44 } else { -0.5 + if pad & 4 != 0 { 0.52 } else { MARGIN } };
        let hi_x = if same(1, 0) { 0.44 } else { 0.5 - if pad & 1 != 0 { 0.36 } else { MARGIN } };
        let lo_y = if same(0, -1) { -0.44 } else { -0.5 + if pad & 8 != 0 { 0.54 } else { MARGIN } };
        let hi_y = if same(0, 1) { 0.44 } else { 0.5 - if pad & 2 != 0 { 0.36 } else { MARGIN } };
        let wx = ix as f32 + lo_x + rand_f32(rng) * (hi_x - lo_x);
        let wy = iy as f32 + lo_y + rand_f32(rng) * (hi_y - lo_y);
        (wx, wy)
    }

    fn pick_waypoint(
        &self,
        field_idx: usize,
        cur_x: f32,
        cur_y: f32,
        min_d: f32,
        max_d: f32,
        rng: &mut u32,
    ) -> (f32, f32) {
        let tiles = &self.fields[field_idx].tiles;
        if tiles.is_empty() {
            return (cur_x, cur_y);
        }
        // For short grazing shuffles, sample a nearby angle directly around current spot first!
        if max_d <= 0.60 {
            for _ in 0..8 {
                let ang = rand_f32(rng) * std::f32::consts::TAU;
                let r = min_d + rand_f32(rng) * (max_d - min_d);
                let gx = cur_x + ang.cos() * r;
                let gy = cur_y + ang.sin() * r;
                if self.point_inside_field(field_idx, gx, gy)
                    && self.point_inside_field(field_idx, 0.5 * (cur_x + gx), 0.5 * (cur_y + gy))
                {
                    return (gx, gy);
                }
            }
        }
        for _ in 0..10 {
            let (tx, ty) = tiles[(xorshift32(rng) as usize) % tiles.len()];
            let (gx, gy) = self.random_point_in_tile(field_idx, tx, ty, rng);
            let dist = (gx - cur_x).hypot(gy - cur_y);
            if !(min_d..=max_d).contains(&dist) {
                continue;
            }
            let steps = (dist * 5.0).ceil().clamp(2.0, 16.0) as usize;
            let clear = (1..=steps).all(|st| {
                let t = st as f32 / steps as f32;
                self.point_inside_field(field_idx, cur_x + (gx - cur_x) * t, cur_y + (gy - cur_y) * t)
            });
            if clear {
                return (gx, gy);
            }
        }
        let ix = cur_x.round().clamp(0.0, (MAP_DIM - 1) as f32) as u8;
        let iy = cur_y.round().clamp(0.0, (MAP_DIM - 1) as f32) as u8;
        self.random_point_in_tile(field_idx, ix, iy, rng)
    }

    /// Advance all cattle by one calm tick.
    pub(super) fn step(&mut self, map: &CampaignMap) {
        self.sync(map);
        let n = self.cows.len();
        for i in 0..n {
            if self.cows[i].mode == CowMode::GrazingStill {
                if self.cows[i].pause_ticks > 0 {
                    self.cows[i].pause_ticks -= 1;
                    continue;
                }
                let fidx = self.cows[i].field_idx;
                let (wx, wy) = (self.cows[i].wx, self.cows[i].wy);
                let mut rng = self.cows[i].rng;
                // 72% chance: short slow grazing shuffle with head down.
                // 28% chance: lift head up and walk calmly to a different part of the pen!
                let head_up = (xorshift32(&mut rng) % 100) < 28;
                let (tx, ty) = if head_up {
                    self.pick_waypoint(fidx, wx, wy, 0.70, 2.75, &mut rng)
                } else {
                    self.pick_waypoint(fidx, wx, wy, 0.16, 0.50, &mut rng)
                };
                let cow = &mut self.cows[i];
                cow.rng = rng;
                cow.target_x = tx;
                cow.target_y = ty;
                cow.mode = if head_up { CowMode::WalkingHeadUp } else { CowMode::GrazingShuffle };
                let screen_dx = (tx - wx) - (ty - wy);
                if screen_dx.abs() > 0.03 {
                    cow.facing_right = screen_dx > 0.0;
                }
                continue;
            }

            let fidx = self.cows[i].field_idx;
            let (wx, wy) = (self.cows[i].wx, self.cows[i].wy);
            let (tx, ty) = (self.cows[i].target_x, self.cows[i].target_y);
            let is_shuffle = self.cows[i].mode == CowMode::GrazingShuffle;
            let speed = if is_shuffle {
                self.cows[i].walk_speed * 0.56 // extra slow gentle shuffle while nibbling grass
            } else {
                self.cows[i].walk_speed
            };
            let dx = tx - wx;
            let dy = ty - wy;
            let dist = dx.hypot(dy);
            if dist <= speed * 1.5 {
                let cow = &mut self.cows[i];
                cow.wx = tx;
                cow.wy = ty;
                cow.mode = CowMode::GrazingStill;
                // Long realistic peaceful grazing pause (~6..16 seconds!)
                cow.pause_ticks = 210 + (xorshift32(&mut cow.rng) % 340) as u16;
                continue;
            }

            let mut vx = (dx / dist) * speed;
            let mut vy = (dy / dist) * speed;

            // Soft separation from close herd-mates
            for j in 0..n {
                if i == j || self.cows[j].field_idx != fidx {
                    continue;
                }
                let rx = wx - self.cows[j].wx;
                let ry = wy - self.cows[j].wy;
                let d2 = rx * rx + ry * ry;
                if d2 > 1e-5 && d2 < 0.085 {
                    let inv = 0.0007 / d2.sqrt();
                    vx += rx * inv;
                    vy += ry * inv;
                }
            }

            let nx = wx + vx;
            let ny = wy + vy;
            if self.point_inside_field(fidx, nx, ny) {
                let step_len = (nx - wx).hypot(ny - wy);
                let cow = &mut self.cows[i];
                cow.wx = nx;
                cow.wy = ny;
                cow.stride_dist += step_len;
                let screen_dx = vx - vy;
                if screen_dx.abs() > 0.0006 {
                    cow.facing_right = screen_dx > 0.0;
                }
            } else {
                let cow = &mut self.cows[i];
                cow.mode = CowMode::GrazingStill;
                cow.pause_ticks = 180 + (xorshift32(&mut cow.rng) % 280) as u16;
            }
        }
    }
}

type CowSpriteKey = (usize, u8, u8, bool, bool);

thread_local! {
    static COW_CACHE: RefCell<Vec<(CowSpriteKey, Pixmap)>> = const { RefCell::new(Vec::new()) };
}

fn render_cow(cell: usize, breed: u8, sz_log: f32, flip: bool, winter: bool) -> Pixmap {
    let pw = (SPRITE_W * SCALE) as u32;
    let ph = (SPRITE_H * SCALE) as u32;
    let mut pix = Pixmap::new(pw, ph).unwrap();
    let s = SCALE as f32;
    let img = art_pack::prop_camp_cows();
    let px = ANCHOR_X_PX as f32;
    let py = FOOT_OFFSET_Y_PX as f32;
    let sz = sz_log * s;
    let shadow_rgb = if winter { [54, 76, 110] } else { [24, 30, 16] };
    let tint = match breed {
        0 => [1.0, 1.0, 0.97],    // Brown-and-white spotted dairy cow
        1 => [0.95, 0.89, 0.84],  // Rich chestnut-brown cow
        _ => [1.14, 1.08, 0.88],  // Golden-tan / fawn cow
    };
    art_pack::stamp_atlas_shadow(
        &mut pix,
        img,
        cell * 256,
        256,
        px,
        py,
        sz,
        sz,
        flip,
        ShadowSpec {
            shear_x: 0.56,
            squash_y: 0.28,
            iso_slope: 0.10,
            alpha: if winter { 76 } else { 88 },
            contact_alpha: if winter { 58 } else { 70 },
            contact_px: 2.2,
            rgb: shadow_rgb,
        },
    );
    art_pack::stamp_atlas_cell(
        &mut pix,
        img,
        cell * 256,
        256,
        px,
        py,
        sz,
        sz,
        tint,
        0.0,
        flip,
    );
    pix
}

pub(super) fn visible<'a>(
    screen: &'a super::MapScreen,
    ctx: &'a crate::screen::Ctx,
) -> impl Iterator<Item = ((usize, usize), u8)> + 'a {
    let map = &ctx.game.kingdom.campaign.map;
    campaign::visible_cells(screen.view, &screen.zoom).filter_map(move |(row, col)| {
        let (x, y) = campaign::cell_to_tile(row, col)?;
        let i = l2_kingdom::map::index(x as u8, y as u8);
        let terrain = map.terrain[i];
        (is_cattle_tile(map, i) && !ctx.game.hides_tile(i)).then_some(((x, y), terrain))
    })
}

enum DrawItem {
    Fence {
        sort_y: f32,
        ax: f32,
        ay: f32,
        bx: f32,
        by: f32,
    },
    Cow {
        sort_y: f32,
        px: i32,
        py: i32,
        cell: usize,
        breed: u8,
        sz_log: u8,
        flip: bool,
    },
}

/// Draw all visible 3D wooden cattle fences and leg-animated wandering cows,
/// unified back-to-front by screen Y so front rails naturally occlude cows behind them.
pub(super) fn draw_all(
    sim: &HerdSim,
    canvas: &mut Canvas,
    ctx: &crate::screen::Ctx,
    view: Viewport,
    zoom: &Zoom,
    clip: Clip,
) {
    if !canvas.has_detail() || zoom.set != 0 || sim.fields.is_empty() {
        return;
    }
    let winter = campaign::season_slot(ctx.game.kingdom.season) == 3;
    let s = SCALE as f32;
    let cx0 = clip.x0 as f32 * s - 48.0;
    let cy0 = clip.y0 as f32 * s - 48.0;
    let cx1 = clip.x1 as f32 * s + 48.0;
    let cy1 = clip.y1 as f32 * s + 48.0;

    let mut items: Vec<DrawItem> = Vec::with_capacity(128);

    for field in &sim.fields {
        for seg in &field.fence {
            if !seg.front_clear || ctx.game.hides_tile(seg.tile_idx) {
                continue;
            }
            let (ax, ay) = tile_to_phys(seg.ax, seg.ay, view, zoom);
            let (bx, by) = tile_to_phys(seg.bx, seg.by, view, zoom);
            if ax.max(bx) < cx0 || ax.min(bx) > cx1 || ay.max(by) < cy0 || ay.min(by) > cy1 {
                continue;
            }
            items.push(DrawItem::Fence {
                sort_y: 0.5 * (ay + by),
                ax,
                ay,
                bx,
                by,
            });
        }
    }

    for cow in &sim.cows {
        let ix = cow.wx.round() as i32;
        let iy = cow.wy.round() as i32;
        if (ix as u32) < MAP_DIM as u32 && (iy as u32) < MAP_DIM as u32 {
            if ctx.game.hides_tile(iy as usize * MAP_DIM + ix as usize) {
                continue;
            }
        }
        let (px, py) = tile_to_phys(cow.wx, cow.wy, view, zoom);
        if px < cx0 || px > cx1 || py < cy0 || py > cy1 {
            continue;
        }
        let base = if cow.breed == 0 { 0usize } else { 4usize };
        // Distance-driven stride phase: alternates hooves strictly as the cow covers ground!
        let phase_bit = ((cow.stride_dist * 10.5) as usize) & 1;
        let (cell, bob_y) = match cow.mode {
            CowMode::WalkingHeadUp => (base + phase_bit, if phase_bit == 1 { -1 } else { 0 }),
            CowMode::GrazingShuffle => (base + 2 + phase_bit, 0),
            CowMode::GrazingStill => (base + 3, 0),
        };
        items.push(DrawItem::Cow {
            sort_y: py,
            px: px.round() as i32,
            py: py.round() as i32 + bob_y,
            cell,
            breed: cow.breed,
            sz_log: cow.sz_log,
            flip: !cow.facing_right,
        });
    }

    if items.is_empty() {
        return;
    }

    items.sort_by(|a, b| {
        let ya = match *a {
            DrawItem::Fence { sort_y, .. } | DrawItem::Cow { sort_y, .. } => sort_y,
        };
        let yb = match *b {
            DrawItem::Fence { sort_y, .. } | DrawItem::Cow { sort_y, .. } => sort_y,
        };
        ya.total_cmp(&yb)
    });

    let pw = SPRITE_W * SCALE;
    let phys_clip = (
        clip.x0.max(0) * SCALE as i32,
        clip.y0.max(0) * SCALE as i32,
        clip.x1 * SCALE as i32,
        clip.y1 * SCALE as i32,
    );

    COW_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        for item in items {
            match item {
                DrawItem::Fence { ax, ay, bx, by, .. } => {
                    draw_wooden_fence_seg(canvas, ax, ay, bx, by, winter, phys_clip);
                }
                DrawItem::Cow { px, py, cell, breed, sz_log, flip, .. } => {
                    let key: CowSpriteKey = (cell, breed, sz_log, flip, winter);
                    let idx = if let Some(pos) = cache.iter().position(|(k, _)| *k == key) {
                        pos
                    } else {
                        cache.push((key, render_cow(cell, breed, f32::from(sz_log), flip, winter)));
                        cache.len() - 1
                    };
                    canvas.blit_detail_phys(
                        cache[idx].1.data(),
                        pw,
                        px - ANCHOR_X_PX,
                        py - FOOT_OFFSET_Y_PX,
                        clip,
                    );
                }
            }
        }
    });
}

fn draw_wooden_fence_seg(
    canvas: &mut Canvas,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    winter: bool,
    clip: (i32, i32, i32, i32),
) {
    let put = |canvas: &mut Canvas, x: i32, y: i32, rgb: [u8; 3], a: u8| {
        if x >= clip.0 && x < clip.2 && y >= clip.1 && y < clip.3 {
            canvas.detail_sample(x, y, rgb, a);
        }
    };

    let rail_top = if winter { [214, 222, 232] } else { [178, 134, 84] };
    let rail_mid = [132, 92, 52];
    let rail_dark = [66, 44, 24];
    let post_lit = [164, 118, 70];
    let post_mid = [118, 80, 44];
    let post_shd = [58, 38, 20];
    let post_cap = if winter { [230, 238, 246] } else { [196, 152, 98] };

    let len = (bx - ax).hypot(by - ay);
    let steps = len.ceil().max(1.0) as i32;

    for rail_h in [5i32, 10i32] {
        for st in 0..=steps {
            let t = st as f32 / steps as f32;
            let x = (ax + (bx - ax) * t).round() as i32;
            let y = (ay + (by - ay) * t).round() as i32 - rail_h;
            put(canvas, x, y - 1, rail_top, 235);
            put(canvas, x, y, rail_mid, 255);
            put(canvas, x, y + 1, rail_dark, 225);
        }
    }

    for &t in &[0.0_f32, 0.5, 1.0] {
        let px = (ax + (bx - ax) * t).round() as i32;
        let py = (ay + (by - ay) * t).round() as i32;
        for dy in 0..14 {
            let y = py - dy;
            put(canvas, px - 2, y, post_shd, 200);
            put(canvas, px - 1, y, post_lit, 255);
            put(canvas, px, y, post_mid, 255);
            put(canvas, px + 1, y, post_shd, 245);
        }
        put(canvas, px - 1, py - 14, post_cap, 255);
        put(canvas, px, py - 14, post_cap, 240);
        put(canvas, px + 1, py - 14, post_mid, 210);
    }
}
