//! 3D isometric wooden post-and-rail cattle fences and smoothly wandering
//! individual cattle (`prop-camp-livestock.qoi` cells 0..4) inside active
//! campaign pastures.
//!
//! Follows the original crowding rules strictly:
//! - `0x0F` / `0x13` (`PASTURE`): 0 cows (empty pasture — no fence or herd)
//! - `0x10` / `0x14` (`PASTURE_LOW`): 1 cow per pasture tile
//! - `0x11` / `0x15` (`PASTURE_CROWDED`): 2 cows per pasture tile
//! - `0x12` / `0x16` (`PASTURE_PACKED`): 3 cows per pasture tile
//!
//! Contiguous active cattle tiles in a county form a single fenced field:
//! individual cows wander calmly and randomly across the entire enclosed field
//! (alternating between smooth 1-physical-pixel walking and peaceful head-down
//! grazing, with zero jitter), depth-sorted together with the surrounding 3D
//! split-rail oak wooden fence.

use std::cell::RefCell;
use std::collections::VecDeque;

use l2_kingdom::map::{flags, CampaignMap, MAP_DIM, MAP_TILES};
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

#[derive(Clone, Copy)]
struct FenceSeg {
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    /// Tile index owning this edge (for fog-of-war visibility check).
    tile_idx: usize,
}

#[derive(Clone)]
struct PastureField {
    /// Connected active cattle tiles `(tx, ty)` in this enclosed field.
    tiles: Vec<(u8, u8)>,
    /// Target total cows across this field (sum of 1/2/3 per tile from crowding).
    target_cows: usize,
    /// Outer perimeter segments forming the wooden post-and-rail fence.
    fence: Vec<FenceSeg>,
}

#[derive(Clone)]
struct CowAgent {
    field_idx: usize,
    /// Continuous world-tile coordinates inside the fenced pasture.
    wx: f32,
    wy: f32,
    target_x: f32,
    target_y: f32,
    /// `0` = walking smoothly toward target; `> 0` = calmly standing and grazing.
    pause_ticks: u16,
    /// `true` = facing screen-right (natural sprite orientation), `false` = flipped left.
    facing_right: bool,
    /// `0` = brown-and-white spotted (walk 0 / graze 1), `1` = chestnut/tan (walk 2 / graze 3).
    breed: u8,
    /// Visual logical size (14..=16 logical px) for natural herd variety.
    sz_log: u8,
    /// Calm stroll speed in tiles per tick.
    speed: f32,
    rng: u32,
}

/// Persistent visual-only simulation of all fenced cattle pastures on the campaign map.
pub(super) struct HerdSim {
    signature: u64,
    tile_field: [u16; MAP_TILES],
    fields: Vec<PastureField>,
    cows: Vec<CowAgent>,
}

impl HerdSim {
    pub(super) fn new() -> Self {
        Self {
            signature: u64::MAX,
            tile_field: [u16::MAX; MAP_TILES],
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

        // Snapshot existing cows so surviving fields keep their smoothly wandering cows.
        let prev_cows = std::mem::take(&mut self.cows);
        self.tile_field.fill(u16::MAX);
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

                // Build outer perimeter wooden fence segments along exposed tile edges.
                // Inset slightly (0.455 instead of 0.50) so posts rest cleanly on the
                // trampled earth edge inside the pasture boundary.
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
                    // Extend corners cleanly to 0.455 when adjacent edge is also fenced,
                    // or to 0.500 when continuing straight into a neighbor tile of the same field.
                    let x_lo = if same(-1, 0) { fx - 0.50 } else { fx - EDGE };
                    let x_hi = if same(1, 0) { fx + 0.50 } else { fx + EDGE };
                    let y_lo = if same(0, -1) { fy - 0.50 } else { fy - EDGE };
                    let y_hi = if same(0, 1) { fy + 0.50 } else { fy + EDGE };
                    if !same(0, -1) {
                        fence.push(FenceSeg { ax: x_lo, ay: fy - EDGE, bx: x_hi, by: fy - EDGE, tile_idx: ti });
                    }
                    if !same(0, 1) {
                        fence.push(FenceSeg { ax: x_lo, ay: fy + EDGE, bx: x_hi, by: fy + EDGE, tile_idx: ti });
                    }
                    if !same(-1, 0) {
                        fence.push(FenceSeg { ax: fx - EDGE, ay: y_lo, bx: fx - EDGE, by: y_hi, tile_idx: ti });
                    }
                    if !same(1, 0) {
                        fence.push(FenceSeg { ax: fx + EDGE, ay: y_lo, bx: fx + EDGE, by: y_hi, tile_idx: ti });
                    }
                }

                self.fields.push(PastureField { tiles, target_cows, fence });
            }
        }

        // Preserve still-valid cows inside their matching fields, then spawn/trim to match crowding.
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

        // Spawn any additional cows needed to reach the exact 1/2/3 per-tile crowding count.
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
                let (target_x, target_y) = self.pick_waypoint(fidx, wx, wy, &mut rng);
                // Stagger initial grazing vs walking so herds immediately look natural and alive.
                let pause_ticks = if xorshift32(&mut rng) % 3 == 0 {
                    0
                } else {
                    25 + (xorshift32(&mut rng) % 120) as u16
                };
                let breed = (xorshift32(&mut rng) & 1) as u8;
                let sz_log = 14 + (xorshift32(&mut rng) % 3) as u8; // 14..=16 logical px
                let speed = 0.0048 + rand_f32(&mut rng) * 0.0032;
                let facing_right = (target_x - wx) - (target_y - wy) >= 0.0;
                self.cows.push(CowAgent {
                    field_idx: fidx,
                    wx,
                    wy,
                    target_x,
                    target_y,
                    pause_ticks,
                    facing_right,
                    breed,
                    sz_log,
                    speed,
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
        // Keep cows comfortably inside the wooden fence perimeter (never clipping rails!)
        const MARGIN: f32 = 0.24;
        let lx = wx - ix as f32;
        let ly = wy - iy as f32;
        let same = |dx: i32, dy: i32| -> bool {
            let (nx, ny) = (ix + dx, iy + dy);
            (nx as u32) < MAP_DIM as u32
                && (ny as u32) < MAP_DIM as u32
                && self.tile_field[ny as usize * MAP_DIM + nx as usize] == fid
        };
        if lx < -0.5 + MARGIN && !same(-1, 0) {
            return false;
        }
        if lx > 0.5 - MARGIN && !same(1, 0) {
            return false;
        }
        if ly < -0.5 + MARGIN && !same(0, -1) {
            return false;
        }
        if ly > 0.5 - MARGIN && !same(0, 1) {
            return false;
        }
        true
    }

    fn random_point_in_tile(&self, field_idx: usize, tx: u8, ty: u8, rng: &mut u32) -> (f32, f32) {
        let fid = field_idx as u16;
        let (ix, iy) = (tx as i32, ty as i32);
        let same = |dx: i32, dy: i32| -> bool {
            let (nx, ny) = (ix + dx, iy + dy);
            (nx as u32) < MAP_DIM as u32
                && (ny as u32) < MAP_DIM as u32
                && self.tile_field[ny as usize * MAP_DIM + nx as usize] == fid
        };
        const MARGIN: f32 = 0.25;
        let lo_x = if same(-1, 0) { -0.44 } else { -0.5 + MARGIN };
        let hi_x = if same(1, 0) { 0.44 } else { 0.5 - MARGIN };
        let lo_y = if same(0, -1) { -0.44 } else { -0.5 + MARGIN };
        let hi_y = if same(0, 1) { 0.44 } else { 0.5 - MARGIN };
        let wx = ix as f32 + lo_x + rand_f32(rng) * (hi_x - lo_x);
        let wy = iy as f32 + lo_y + rand_f32(rng) * (hi_y - lo_y);
        (wx, wy)
    }

    fn pick_waypoint(&self, field_idx: usize, cur_x: f32, cur_y: f32, rng: &mut u32) -> (f32, f32) {
        let tiles = &self.fields[field_idx].tiles;
        if tiles.is_empty() {
            return (cur_x, cur_y);
        }
        // Try a few nearby random tiles inside the same fenced field whose straight walk stays inside.
        for _ in 0..8 {
            let (tx, ty) = tiles[(xorshift32(rng) as usize) % tiles.len()];
            let (gx, gy) = self.random_point_in_tile(field_idx, tx, ty, rng);
            let dist = (gx - cur_x).hypot(gy - cur_y);
            if !(0.22..=2.6).contains(&dist) {
                continue;
            }
            let steps = (dist * 5.0).ceil().clamp(2.0, 14.0) as usize;
            let clear = (1..=steps).all(|st| {
                let t = st as f32 / steps as f32;
                self.point_inside_field(field_idx, cur_x + (gx - cur_x) * t, cur_y + (gy - cur_y) * t)
            });
            if clear {
                return (gx, gy);
            }
        }
        // Fallback: stroll gently inside the cow's current tile.
        let ix = cur_x.round().clamp(0.0, (MAP_DIM - 1) as f32) as u8;
        let iy = cur_y.round().clamp(0.0, (MAP_DIM - 1) as f32) as u8;
        self.random_point_in_tile(field_idx, ix, iy, rng)
    }

    /// Advance all wandering cows by one calm simulation tick.
    pub(super) fn step(&mut self, map: &CampaignMap) {
        self.sync(map);
        let n = self.cows.len();
        for i in 0..n {
            if self.cows[i].pause_ticks > 0 {
                self.cows[i].pause_ticks -= 1;
                if self.cows[i].pause_ticks == 0 {
                    let fidx = self.cows[i].field_idx;
                    let (wx, wy) = (self.cows[i].wx, self.cows[i].wy);
                    let mut rng = self.cows[i].rng;
                    let (tx, ty) = self.pick_waypoint(fidx, wx, wy, &mut rng);
                    let cow = &mut self.cows[i];
                    cow.rng = rng;
                    cow.target_x = tx;
                    cow.target_y = ty;
                    let screen_dx = (tx - wx) - (ty - wy);
                    if screen_dx.abs() > 0.04 {
                        cow.facing_right = screen_dx > 0.0;
                    }
                }
                continue;
            }

            let fidx = self.cows[i].field_idx;
            let (wx, wy) = (self.cows[i].wx, self.cows[i].wy);
            let (tx, ty) = (self.cows[i].target_x, self.cows[i].target_y);
            let speed = self.cows[i].speed;
            let dx = tx - wx;
            let dy = ty - wy;
            let dist = dx.hypot(dy);
            if dist <= speed * 1.4 {
                let cow = &mut self.cows[i];
                cow.wx = tx;
                cow.wy = ty;
                cow.pause_ticks = 60 + (xorshift32(&mut cow.rng) % 140) as u16;
                continue;
            }

            let mut vx = (dx / dist) * speed;
            let mut vy = (dy / dist) * speed;

            // Gentle soft separation from close herd-mates so cows spread naturally across the pasture
            for j in 0..n {
                if i == j || self.cows[j].field_idx != fidx {
                    continue;
                }
                let rx = wx - self.cows[j].wx;
                let ry = wy - self.cows[j].wy;
                let d2 = rx * rx + ry * ry;
                if d2 > 1e-5 && d2 < 0.085 {
                    let inv = 0.0012 / d2.sqrt();
                    vx += rx * inv;
                    vy += ry * inv;
                }
            }

            let nx = wx + vx;
            let ny = wy + vy;
            if self.point_inside_field(fidx, nx, ny) {
                let cow = &mut self.cows[i];
                cow.wx = nx;
                cow.wy = ny;
                let screen_dx = vx - vy;
                if screen_dx.abs() > 0.0012 {
                    cow.facing_right = screen_dx > 0.0;
                }
            } else {
                // Reached fence edge — pause calmly to graze and choose a new interior waypoint next
                let cow = &mut self.cows[i];
                cow.pause_ticks = 45 + (xorshift32(&mut cow.rng) % 95) as u16;
            }
        }
    }
}

type CowSpriteKey = (usize, u8, bool, bool);

thread_local! {
    static COW_CACHE: RefCell<Vec<(CowSpriteKey, Pixmap)>> = const { RefCell::new(Vec::new()) };
}

fn render_cow(cell: usize, sz_log: f32, flip: bool, winter: bool) -> Pixmap {
    let pw = (SPRITE_W * SCALE) as u32;
    let ph = (SPRITE_H * SCALE) as u32;
    let mut pix = Pixmap::new(pw, ph).unwrap();
    let s = SCALE as f32;
    let img = art_pack::prop_camp_livestock();
    let px = ANCHOR_X_PX as f32;
    let py = FOOT_OFFSET_Y_PX as f32;
    let sz = sz_log * s;
    let shadow_rgb = if winter { [54, 76, 110] } else { [24, 30, 16] };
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
        [1.0, 1.0, 0.96],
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
        sz_log: u8,
        flip: bool,
    },
}

/// Draw all visible 3D wooden cattle fences and smoothly wandering individual cows,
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

    // 1. Collect visible wooden fence perimeter segments
    for field in &sim.fields {
        for seg in &field.fence {
            if ctx.game.hides_tile(seg.tile_idx) {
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

    // 2. Collect visible individual wandering cows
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
        let grazing = cow.pause_ticks > 0;
        let cell = match (cow.breed, grazing) {
            (0, false) => 0, // Brown-and-white dairy cow walking
            (0, true) => 1,  // Brown-and-white dairy cow grazing
            (_, false) => 2, // Chestnut cow walking
            (_, true) => 3,  // Golden-tan cow grazing
        };
        items.push(DrawItem::Cow {
            sort_y: py,
            px: px.round() as i32,
            py: py.round() as i32,
            cell,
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
                DrawItem::Cow { px, py, cell, sz_log, flip, .. } => {
                    let key: CowSpriteKey = (cell, sz_log, flip, winter);
                    let idx = if let Some(pos) = cache.iter().position(|(k, _)| *k == key) {
                        pos
                    } else {
                        cache.push((key, render_cow(cell, f32::from(sz_log), flip, winter)));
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

/// Paint a crisp 3D isometric split-rail oak wooden fence segment (cast ground
/// shadow + twin horizontal wooden rails + 3 weathered oak vertical posts +
/// winter frost caps) directly at 3x native detail resolution.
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

    let shadow_rgb = if winter { [54, 76, 110] } else { [24, 30, 16] };
    let rail_top = if winter { [214, 222, 232] } else { [178, 134, 84] };
    let rail_mid = [132, 92, 52];
    let rail_dark = [66, 44, 24];
    let post_lit = [164, 118, 70];
    let post_mid = [118, 80, 44];
    let post_shd = [58, 38, 20];
    let post_cap = if winter { [230, 238, 246] } else { [196, 152, 98] };

    let len = (bx - ax).hypot(by - ay);
    let steps = len.ceil().max(1.0) as i32;

    // 1. Subtle ground-plane cast shadow extending slightly East-North-East from rails & posts
    for st in 0..=steps {
        let t = st as f32 / steps as f32;
        let gx = (ax + (bx - ax) * t).round() as i32;
        let gy = (ay + (by - ay) * t).round() as i32;
        put(canvas, gx + 3, gy - 1, shadow_rgb, 64);
        put(canvas, gx + 4, gy - 1, shadow_rgb, 56);
        put(canvas, gx + 5, gy - 2, shadow_rgb, 46);
        put(canvas, gx + 6, gy - 2, shadow_rgb, 36);
    }

    // 2. Twin horizontal split-oak rails (lower rail at y-5, upper rail at y-10 physical px)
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

    // 3. Weathered vertical oak posts at segment ends and midpoint (t = 0.0, 0.5, 1.0)
    for &t in &[0.0_f32, 0.5, 1.0] {
        let px = (ax + (bx - ax) * t).round() as i32;
        let py = (ay + (by - ay) * t).round() as i32;
        // Post cast shadow on ground
        for sh in 1..=7 {
            let sy = py - (sh * 2) / 5;
            let a = (76 - sh * 7).max(18) as u8;
            put(canvas, px + sh + 1, sy, shadow_rgb, a);
            put(canvas, px + sh + 1, sy + 1, shadow_rgb, a / 2);
        }
        // Contact AO right at post base
        put(canvas, px - 1, py + 1, shadow_rgb, 90);
        put(canvas, px, py + 1, shadow_rgb, 110);
        put(canvas, px + 1, py + 1, shadow_rgb, 90);
        // Upright post body (14 physical px tall = ~4.7 logical px)
        for dy in 0..14 {
            let y = py - dy;
            put(canvas, px - 2, y, post_shd, 200);
            put(canvas, px - 1, y, post_lit, 255);
            put(canvas, px, y, post_mid, 255);
            put(canvas, px + 1, y, post_shd, 245);
        }
        // Sunlit / snow-dusted bevel cap on top of post
        put(canvas, px - 1, py - 14, post_cap, 255);
        put(canvas, px, py - 14, post_cap, 240);
        put(canvas, px + 1, py - 14, post_mid, 210);
    }
}
