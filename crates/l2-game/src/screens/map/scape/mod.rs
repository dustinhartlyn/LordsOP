//! Concept-matched high-resolution AoE2/EE painterly campaign map renderer.
//!
//! Renders continuous, seamlessly blended world-space terrain at full 3x native
//! detail resolution (`1440x1368` physical pixels for the campaign viewport):
//! - Organic domain-warped coastlines with cobalt-teal ocean, turquoise shoals,
//!   white lapping surf foam, golden sandy beaches, and sunlit coastal boulders
//! - Warm golden-hour sunlit meadow grass (`tex-grass`) with dappled sunlight,
//!   wildflower speckles, NW directional hill relief, and seamless seasonal
//!   transitions including crisp winter snowdrifts (`tex-snow`)
//! - Smooth curved sandy-ochre dirt roads with wheel ruts & automatic curved
//!   access paths connecting castles, towns, quarries, mines, sawmills,
//!   smithies, and homestead cottages smoothly into the road network
//! - Item-specific blended ground aprons beneath every settlement & industry
//!   site (cobbled castle baileys & village squares, crushed-limestone quarry
//!   spoil rings, iron-ore mine yards, woodchip logging yards, cinder forge
//!   yards, homestead dirt yards, and hedgerow-blended farmland verges)
//! - Strict back-to-front depth-sorted painted isometric props grounded with
//!   true silhouette-projected directional cast shadows and contour-hugging
//!   ground-contact AO (zero floating oval drop shadows).
//!
//! Scrolling performance:
//! - Caches the rendered 3x viewport `Pixmap` and shifts it in-place on pan,
//!   rendering only the 1 (cardinal) or 2 (diagonal) newly uncovered strips
//!   in parallel horizontal bands across CPU cores.

use std::sync::LazyLock;

use l2_formats::maps::MapSlot;
use l2_kingdom::industry::{self, MapToggle};
use l2_kingdom::map::{self, flags, terrain, CampaignMap, SiteState, MAP_DIM, MAP_TILES};
use l2_kingdom::tables::Commodity;
use l2_view::campaign::{self, Fog, Lattice, Viewport, Zoom};
use l2_view::detail::SCALE;
use l2_view::{Canvas, Tags};
use tiny_skia::Pixmap;

use crate::original::art_pack::{self, RawImage, ShadowSpec};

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

const SPEC_ROAD: u8 = 1;
const SPEC_FARM: u8 = 2;
const SPEC_BORDER: u8 = 4;
const SPEC_SITE: u8 = 8;
const SPEC_FARM_EDGE: u8 = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SiteKind {
    Castle,
    Town,
    Quarry,
    Mine,
    Lumber,
    Smithy,
    Cottage,
    Ruin,
}

#[derive(Clone, Copy)]
struct SiteFootprint {
    cx: f32,
    cy: f32,
    radius: f32,
    kind: SiteKind,
}

#[derive(Clone, Copy)]
struct RoadSeg {
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    /// Relative half-width in tiles (main road ~0.20, spur path ~0.10..0.145).
    half_w: f32,
    /// Opacity multiplier (main roads 0.92, footpaths 0.78).
    strength: f32,
    /// True for narrow secondary spur paths (soft worn center instead of double wagon ruts).
    is_spur: bool,
}

struct WorldFields {
    key: FieldKey,
    /// Interleaved `[land, wood, mtn, pad]` per tile for single-lookup 4-channel bilerp.
    fields4: [[f32; 4]; MAP_TILES],
    /// Precomputed NW directional hillslope shading per tile.
    slope: [f32; MAP_TILES],
    fog_g: [f32; MAP_TILES],
    farm_kind: [u8; MAP_TILES], // 0=none, 1=fallow/plowed, 2=wheat, 3=pasture
    farm_stage: [u8; MAP_TILES],
    /// Per-tile bitmask (`SPEC_*`) for O(1) fast-path skip.
    tile_special: [u8; MAP_TILES],
    road_segs: Vec<RoadSeg>,
    /// Flat CSR spatial index of road & spur segments per tile.
    road_offsets: [u32; MAP_TILES + 1],
    road_indices: Vec<u16>,
    /// Typed radial/organic ground footprints for every building & industry site.
    sites: Vec<SiteFootprint>,
    site_offsets: [u32; MAP_TILES + 1],
    site_indices: Vec<u16>,
}

struct CachedFrame {
    pix: Pixmap,
    pw: usize,
    ph: usize,
    zoom: u8,
    season: u8,
    view: Viewport,
}

pub(super) struct Cache {
    slot: usize,
    lattice: Lattice,
    fields: WorldFields,
    frame: Option<CachedFrame>,
}

#[derive(Clone, Copy)]
enum PropAtlas {
    Forest,
    Mountains,
    Towns,
    Livestock,
    Castles,
    CastleKeep,
    CastlesBuilding,
    CastlesDamaged,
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
    shadow: ShadowSpec,
}

#[derive(Clone, Copy)]
struct FenceSegPx {
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    sort_y: f32,
}

#[derive(Clone, Copy)]
enum ScapeItem {
    Prop(usize),
    Fence(usize),
}

/// Low-frequency smooth fields sampled once per logical pixel vertex (`1x` grid).
#[derive(Clone, Copy, Default)]
struct SmoothSample {
    land: f32,
    wood: f32,
    mtn: f32,
    pad: f32,
    dapple: f32,
    slope: f32,
    fog: f32,
}

/// Inline SSE2-friendly floor (avoids non-inlined `libm::floorf` calls on baseline x86-64).
#[inline(always)]
fn fast_floor(x: f32) -> i32 {
    let i = x as i32;
    i - i32::from(x < i as f32)
}

#[inline(always)]
fn fast_round(x: f32) -> i32 {
    fast_floor(x + 0.5)
}

const NOISE_DIM: usize = 128;
const NOISE_MASK: usize = NOISE_DIM - 1;

static NOISE_LUT: LazyLock<[f32; NOISE_DIM * NOISE_DIM]> = LazyLock::new(|| {
    let mut lut = [0.0f32; NOISE_DIM * NOISE_DIM];
    for y in 0..NOISE_DIM {
        for x in 0..NOISE_DIM {
            lut[y * NOISE_DIM + x] = hash_f(x as i32, y as i32, 0x7a3d);
        }
    }
    lut
});

static FBM_LUT: LazyLock<[f32; NOISE_DIM * NOISE_DIM]> = LazyLock::new(|| {
    let base = &*NOISE_LUT;
    let mut lut = [0.0f32; NOISE_DIM * NOISE_DIM];
    for y in 0..NOISE_DIM {
        for x in 0..NOISE_DIM {
            let fx = x as f32 * 0.5;
            let fy = y as f32 * 0.5;
            let o1 = smooth_noise_raw(base, fx, fy, 0, 0);
            let o2 = smooth_noise_raw(base, fx * 2.0, fy * 2.0, 47, 83);
            lut[y * NOISE_DIM + x] = o1 * 0.67 + o2 * 0.33;
        }
    }
    lut
});

static WARP_LUT: LazyLock<[[f32; 2]; NOISE_DIM * NOISE_DIM]> = LazyLock::new(|| {
    let fbm = &*FBM_LUT;
    let mut lut = [[0.0f32; 2]; NOISE_DIM * NOISE_DIM];
    for y in 0..NOISE_DIM {
        for x in 0..NOISE_DIM {
            let i0 = ((y + 17) & NOISE_MASK) * NOISE_DIM + ((x + 29) & NOISE_MASK);
            let i1 = ((y + 61) & NOISE_MASK) * NOISE_DIM + ((x + 103) & NOISE_MASK);
            lut[y * NOISE_DIM + x] = [(fbm[i0] - 0.5) * 0.28, (fbm[i1] - 0.5) * 0.28];
        }
    }
    lut
});

#[inline(always)]
fn hash2(x: i32, y: i32, seed: u32) -> u32 {
    let mut n = (x as u32).wrapping_mul(0x9e37_79b1)
        ^ (y as u32).wrapping_mul(0x85eb_ca6b)
        ^ seed.wrapping_mul(0xc2b2_ae35);
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846c_a68b);
    n ^ (n >> 16)
}

#[inline(always)]
fn hash_f(x: i32, y: i32, seed: u32) -> f32 {
    (hash2(x, y, seed) & 0xFFFF) as f32 * (1.0 / 65535.0)
}

#[inline(always)]
fn smooth_noise_raw(lut: &[f32; NOISE_DIM * NOISE_DIM], x: f32, y: f32, ox: usize, oy: usize) -> f32 {
    let ix = fast_floor(x);
    let iy = fast_floor(y);
    let fx = x - ix as f32;
    let fy = y - iy as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let x0 = (ix as usize).wrapping_add(ox) & NOISE_MASK;
    let y0 = (iy as usize).wrapping_add(oy) & NOISE_MASK;
    let x1 = (x0 + 1) & NOISE_MASK;
    let y1 = (y0 + 1) & NOISE_MASK;
    let r0 = y0 * NOISE_DIM;
    let r1 = y1 * NOISE_DIM;
    let a = lut[r0 + x0];
    let b = lut[r0 + x1];
    let c = lut[r1 + x0];
    let d = lut[r1 + x1];
    (a + (b - a) * ux) * (1.0 - uy) + (c + (d - c) * ux) * uy
}

#[inline(always)]
fn sample_fbm(lut: &[f32; NOISE_DIM * NOISE_DIM], x: f32, y: f32, ox: usize, oy: usize) -> f32 {
    let sx = x * 2.0;
    let sy = y * 2.0;
    let ix = fast_floor(sx);
    let iy = fast_floor(sy);
    let fx = sx - ix as f32;
    let fy = sy - iy as f32;
    let x0 = (ix as usize).wrapping_add(ox) & NOISE_MASK;
    let y0 = (iy as usize).wrapping_add(oy) & NOISE_MASK;
    let x1 = (x0 + 1) & NOISE_MASK;
    let y1 = (y0 + 1) & NOISE_MASK;
    let r0 = y0 * NOISE_DIM;
    let r1 = y1 * NOISE_DIM;
    let a = lut[r0 + x0];
    let b = lut[r0 + x1];
    let c = lut[r1 + x0];
    let d = lut[r1 + x1];
    (a + (b - a) * fx) * (1.0 - fy) + (c + (d - c) * fx) * fy
}

#[inline(always)]
fn sample_warp(lut: &[[f32; 2]; NOISE_DIM * NOISE_DIM], x: f32, y: f32) -> [f32; 2] {
    let sx = x * 2.0;
    let sy = y * 2.0;
    let ix = fast_floor(sx);
    let iy = fast_floor(sy);
    let fx = sx - ix as f32;
    let fy = sy - iy as f32;
    let x0 = (ix as usize) & NOISE_MASK;
    let y0 = (iy as usize) & NOISE_MASK;
    let x1 = (x0 + 1) & NOISE_MASK;
    let y1 = (y0 + 1) & NOISE_MASK;
    let r0 = y0 * NOISE_DIM;
    let r1 = y1 * NOISE_DIM;
    let a = lut[r0 + x0];
    let b = lut[r0 + x1];
    let c = lut[r1 + x0];
    let d = lut[r1 + x1];
    let wy0 = 1.0 - fy;
    [
        (a[0] + (b[0] - a[0]) * fx) * wy0 + (c[0] + (d[0] - c[0]) * fx) * fy,
        (a[1] + (b[1] - a[1]) * fx) * wy0 + (c[1] + (d[1] - c[1]) * fx) * fy,
    ]
}

#[inline(always)]
fn bilerp_grid(grid: &[f32; MAP_TILES], fx: f32, fy: f32) -> f32 {
    let x0 = fast_floor(fx);
    let y0 = fast_floor(fy);
    let u = fx - x0 as f32;
    let v = fy - y0 as f32;
    if (x0 as u32) < (MAP_DIM as u32 - 1) && (y0 as u32) < (MAP_DIM as u32 - 1) {
        let i00 = y0 as usize * MAP_DIM + x0 as usize;
        let a = grid[i00];
        let b = grid[i00 + 1];
        let c = grid[i00 + MAP_DIM];
        let d = grid[i00 + MAP_DIM + 1];
        return (a + (b - a) * u) * (1.0 - v) + (c + (d - c) * u) * v;
    }
    let at = |x: i32, y: i32| -> f32 {
        if (x as u32) < MAP_DIM as u32 && (y as u32) < MAP_DIM as u32 {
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

#[inline(always)]
fn bilerp_fields4(grid: &[[f32; 4]; MAP_TILES], fx: f32, fy: f32) -> [f32; 4] {
    let x0 = fast_floor(fx);
    let y0 = fast_floor(fy);
    let u = fx - x0 as f32;
    let v = fy - y0 as f32;
    let u1 = 1.0 - u;
    let v1 = 1.0 - v;
    let w00 = u1 * v1;
    let w10 = u * v1;
    let w01 = u1 * v;
    let w11 = u * v;
    if (x0 as u32) < (MAP_DIM as u32 - 1) && (y0 as u32) < (MAP_DIM as u32 - 1) {
        let i00 = y0 as usize * MAP_DIM + x0 as usize;
        let a = grid[i00];
        let b = grid[i00 + 1];
        let c = grid[i00 + MAP_DIM];
        let d = grid[i00 + MAP_DIM + 1];
        return [
            a[0] * w00 + b[0] * w10 + c[0] * w01 + d[0] * w11,
            a[1] * w00 + b[1] * w10 + c[1] * w01 + d[1] * w11,
            a[2] * w00 + b[2] * w10 + c[2] * w01 + d[2] * w11,
            a[3] * w00 + b[3] * w10 + c[3] * w01 + d[3] * w11,
        ];
    }
    let at = |x: i32, y: i32| -> [f32; 4] {
        if (x as u32) < MAP_DIM as u32 && (y as u32) < MAP_DIM as u32 {
            grid[y as usize * MAP_DIM + x as usize]
        } else {
            [0.0; 4]
        }
    };
    let a = at(x0, y0);
    let b = at(x0 + 1, y0);
    let c = at(x0, y0 + 1);
    let d = at(x0 + 1, y0 + 1);
    [
        a[0] * w00 + b[0] * w10 + c[0] * w01 + d[0] * w11,
        a[1] * w00 + b[1] * w10 + c[1] * w01 + d[1] * w11,
        a[2] * w00 + b[2] * w10 + c[2] * w01 + d[2] * w11,
        a[3] * w00 + b[3] * w10 + c[3] * w01 + d[3] * w11,
    ]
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

#[inline]
fn is_town_or_facility(map: &CampaignMap, nx: i32, ny: i32) -> bool {
    if (nx as u32) >= MAP_DIM as u32 || (ny as u32) >= MAP_DIM as u32 {
        return false;
    }
    let nidx = ny as usize * MAP_DIM + nx as usize;
    (map.flags[nidx] & (flags::SETTLEMENT | flags::CASTLE | flags::PLOT)) != 0
}

/// True when tile `(tx, ty)` sits visually in front of ANY mine, quarry, smithy, lumber mill,
/// castle, town, or cottage (`flags::SETTLEMENT | flags::CASTLE | flags::PLOT`).
/// A mountain must NEVER appear in front of a mine or any part of a town.
fn mountain_in_front_of_facility(map: &CampaignMap, tx: usize, ty: usize) -> bool {
    let x = tx as i32;
    let y = ty as i32;
    // Isometric screen-up is (-dx, -dy). Any facility within 1..=2 isometric steps behind
    // this tile (including (1,0), (0,1), (1,1), (2,0), (0,2), (2,1), (1,2), (2,2)) must have
    // a 100% clear unobstructed view with ZERO mountains in front of it.
    const BEHIND: [(i32, i32); 8] = [
        (1, 0), (0, 1), (1, 1),
        (2, 0), (0, 2), (2, 1), (1, 2), (2, 2),
    ];
    BEHIND.iter().any(|&(dx, dy)| is_town_or_facility(map, x - dx, y - dy))
}

fn build_fields(key: FieldKey, map: &CampaignMap, fog: Fog<'_>) -> WorldFields {
    let mut fields4 = [[0.0f32; 4]; MAP_TILES];
    let mut elev_raw = [0.0f32; MAP_TILES];
    let mut fog_g = [0.0f32; MAP_TILES];
    let mut farm_kind = [0u8; MAP_TILES];
    let mut farm_stage = [0u8; MAP_TILES];
    let mut tile_special = [0u8; MAP_TILES];
    let mut sites: Vec<SiteFootprint> = Vec::with_capacity(128);
    let mut road_nodes: Vec<(f32, f32)> = Vec::with_capacity(512);
    let mut town_hubs: Vec<(f32, f32)> = Vec::with_capacity(32);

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
            fields4[idx][0] = 1.0; // land
            let f = map.flags[idx];
            if (f & (flags::SETTLEMENT | flags::CASTLE | flags::PLOT)) == 0
                && is_mountain(map, idx)
                && !mountain_in_front_of_facility(map, x, y)
            {
                fields4[idx][2] = 1.0; // mtn
                elev_raw[idx] = 1.0;
            } else if (f & (flags::SETTLEMENT | flags::CASTLE | flags::PLOT)) == 0 && is_woodland(map, idx) {
                fields4[idx][1] = 1.0; // wood
                elev_raw[idx] = 0.28;
            } else {
                elev_raw[idx] = 0.14;
            }
            if f & flags::ROAD != 0 {
                road_nodes.push((x as f32, y as f32));
            }
            if f & (flags::CASTLE | flags::SETTLEMENT | flags::PLOT) != 0 {
                fields4[idx][3] = 1.0; // gentle courtyard elevation/pad
            }
            if (f & flags::FARMLAND != 0) && (f & (flags::CASTLE | flags::SETTLEMENT | flags::PLOT) == 0) {
                let t = map.terrain[idx];
                if matches!(t, 0x10..=0x12 | 0x14..=0x16) {
                    farm_kind[idx] = 4; // Active cattle pasture (wildflower meadow + fence)
                } else if matches!(t, 0x0f | 0x13) {
                    farm_kind[idx] = 3; // Empty pasture (wildflower meadow, no cattle)
                } else if (0x02..=0x0e).contains(&t) {
                    farm_kind[idx] = 2; // Growing / mature wheat
                    farm_stage[idx] = t - 0x02;
                } else if matches!(t, 0x00 | 0x18) {
                    farm_kind[idx] = 5; // Barren / waste or parched dried cracked dirt
                } else if (0x19..=0x1c).contains(&t) {
                    farm_kind[idx] = 6; // Being reclaimed (4 progressive clearing stages)
                    farm_stage[idx] = t - 0x19;
                } else if t == 0x17 {
                    farm_kind[idx] = 7; // Flooded muddy field
                } else {
                    farm_kind[idx] = 1; // Fallow resting plowed soil (0x01)
                }
                tile_special[idx] |= SPEC_FARM;
            }

            // Collect item-specific terrain footprints (castles, towns, quarries, mines, sawmills, smithies, cottages)
            if f & flags::CASTLE != 0 {
                let is_nw = (x == 0 || map.flags[idx - 1] & flags::CASTLE == 0)
                    && (y == 0 || map.flags[idx - MAP_DIM] & flags::CASTLE == 0);
                if is_nw {
                    let cx = x as f32 + 0.52;
                    let cy = y as f32 + 0.56;
                    sites.push(SiteFootprint { cx, cy, radius: 1.72, kind: SiteKind::Town });
                    town_hubs.push((cx, cy));
                }
            } else if f & flags::PLOT != 0 {
                let burnt = map.terrain[idx] == terrain::DWELLING_BURNT;
                sites.push(SiteFootprint {
                    cx: x as f32,
                    cy: y as f32,
                    radius: if burnt { 0.94 } else { 0.88 },
                    kind: if burnt { SiteKind::Ruin } else { SiteKind::Cottage },
                });
            } else if f & flags::SETTLEMENT != 0 {
                let terr = map.terrain[idx];
                if terrain::castle_type(terr).is_some_and(|lvl| lvl > 0) {
                    let is_nw = (x == 0
                        || map.flags[idx - 1] & flags::SETTLEMENT == 0
                        || !terrain::castle_type(map.terrain[idx - 1]).is_some_and(|lvl| lvl > 0))
                        && (y == 0
                            || map.flags[idx - MAP_DIM] & flags::SETTLEMENT == 0
                            || !terrain::castle_type(map.terrain[idx - MAP_DIM]).is_some_and(|lvl| lvl > 0));
                    if is_nw {
                        sites.push(SiteFootprint {
                            cx: x as f32 + 0.48,
                            cy: y as f32 + 0.56,
                            radius: 1.78,
                            kind: SiteKind::Castle,
                        });
                        // Gentle fortified hilltop mound under castles!
                        elev_raw[idx] = 0.44;
                        if x + 1 < MAP_DIM {
                            elev_raw[idx + 1] = 0.44;
                        }
                        if y + 1 < MAP_DIM {
                            elev_raw[idx + MAP_DIM] = 0.44;
                            if x + 1 < MAP_DIM {
                                elev_raw[idx + MAP_DIM + 1] = 0.44;
                            }
                        }
                    }
                } else if let Some(MapToggle::Industry(comm)) = industry::map_toggle_for_graphic(terr) {
                    let wrecked = matches!(map::industry_state(terr), Some((_, SiteState::Wrecked)));
                    let (kind, radius) = if wrecked {
                        (SiteKind::Ruin, 0.96)
                    } else {
                        match comm {
                            Commodity::Stone => (SiteKind::Quarry, 1.32),
                            Commodity::Iron => (SiteKind::Mine, 1.18),
                            Commodity::Wood => (SiteKind::Lumber, 1.18),
                            Commodity::Weapons => (SiteKind::Smithy, 1.12),
                        }
                    };
                    sites.push(SiteFootprint { cx: x as f32, cy: y as f32, radius, kind });
                }
            }

            // Mark county border tiles once
            let my_c = map.county[idx];
            if my_c != 0 {
                let has_border = [(0i32, -1i32), (0, 1), (-1, 0), (1, 0)].iter().any(|&(dx, dy)| {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if (0..MAP_DIM as i32).contains(&nx) && (0..MAP_DIM as i32).contains(&ny) {
                        let oc = map.county[ny as usize * MAP_DIM + nx as usize];
                        oc != 0 && oc != my_c
                    } else {
                        false
                    }
                });
                if has_border {
                    tile_special[idx] |= SPEC_BORDER;
                }
            }
        }
    }

    // Mark land tiles directly adjacent to farmland so outer stone walls get a soft hedgerow verge
    for y in 0..MAP_DIM as i32 {
        for x in 0..MAP_DIM as i32 {
            let idx = y as usize * MAP_DIM + x as usize;
            if farm_kind[idx] != 0 || is_water(map, idx) {
                continue;
            }
            let adj_farm = [(0, -1), (0, 1), (-1, 0), (1, 0)].iter().any(|&(dx, dy)| {
                let (nx, ny) = (x + dx, y + dy);
                (nx as u32) < MAP_DIM as u32
                    && (ny as u32) < MAP_DIM as u32
                    && farm_kind[ny as usize * MAP_DIM + nx as usize] != 0
            });
            if adj_farm {
                tile_special[idx] |= SPEC_FARM_EDGE;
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

    let mut slope = [0.0f32; MAP_TILES];
    for y in 0..MAP_DIM {
        for x in 0..MAP_DIM {
            let ex = bilerp_grid(&elev, x as f32 + 0.35, y as f32)
                - bilerp_grid(&elev, x as f32 - 0.35, y as f32);
            let ey = bilerp_grid(&elev, x as f32, y as f32 + 0.35)
                - bilerp_grid(&elev, x as f32, y as f32 - 0.35);
            slope[y * MAP_DIM + x] = (-ex * 34.0 - ey * 38.0).clamp(-32.0, 34.0);
        }
    }

    // Build smooth organically curved main road segments using Chaikin corner rounding
    let is_road_node = |x: i32, y: i32| -> bool {
        if !(0..MAP_DIM as i32).contains(&x) || !(0..MAP_DIM as i32).contains(&y) {
            return false;
        }
        let i = y as usize * MAP_DIM + x as usize;
        !is_water(map, i) && map.flags[i] & flags::ROAD != 0
    };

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
                }
            }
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

    let mut road_segs: Vec<RoadSeg> = Vec::with_capacity(1024);
    let mut push_main = |ax: f32, ay: f32, bx: f32, by: f32| {
        road_segs.push(RoadSeg { ax, ay, bx, by, half_w: 0.20, strength: 0.92, is_spur: false });
    };
    for y in 0..MAP_DIM as i32 {
        for x in 0..MAP_DIM as i32 {
            let idx = y as usize * MAP_DIM + x as usize;
            if adj[idx].is_empty() {
                if is_road_node(x, y) {
                    push_main(x as f32 - 0.15, y as f32, x as f32 + 0.15, y as f32);
                }
                continue;
            }
            let (fx, fy) = (x as f32, y as f32);
            if adj[idx].len() == 2 {
                let (ax, ay) = adj[idx][0];
                let (bx, by) = adj[idx][1];
                let m0 = (0.5 * (fx + ax), 0.5 * (fy + ay));
                let m1 = (0.5 * (fx + bx), 0.5 * (fy + by));
                let c0 = (0.25 * m0.0 + 0.50 * fx + 0.25 * m1.0, 0.25 * m0.1 + 0.50 * fy + 0.25 * m1.1);
                let q1 = (0.5625 * m0.0 + 0.375 * fx + 0.0625 * m1.0, 0.5625 * m0.1 + 0.375 * fy + 0.0625 * m1.1);
                let q2 = (0.0625 * m0.0 + 0.375 * fx + 0.5625 * m1.0, 0.0625 * m0.1 + 0.375 * fy + 0.5625 * m1.1);
                push_main(m0.0, m0.1, q1.0, q1.1);
                push_main(q1.0, q1.1, c0.0, c0.1);
                push_main(c0.0, c0.1, q2.0, q2.1);
                push_main(q2.0, q2.1, m1.0, m1.1);
            } else {
                for &(nx, ny) in &adj[idx] {
                    push_main(fx, fy, 0.5 * (fx + nx), 0.5 * (fy + ny));
                }
            }
        }
    }

    // Generate organic curved access paths connecting castles, towns, industry sites,
    // and isolated cottages smoothly into the nearest road (or nearby town square)!
    let curve_clear = |ax: f32, ay: f32, cx: f32, cy: f32, bx: f32, by: f32| -> bool {
        let approx_len = (cx - ax).hypot(cy - ay) + (bx - cx).hypot(by - cy);
        let steps = (approx_len * 3.0).ceil().clamp(3.0, 24.0) as usize;
        for step in 1..steps {
            let t = step as f32 / steps as f32;
            let u = 1.0 - t;
            let px = fast_round(u * u * ax + 2.0 * u * t * cx + t * t * bx);
            let py = fast_round(u * u * ay + 2.0 * u * t * cy + t * t * by);
            if (px as u32) >= MAP_DIM as u32 || (py as u32) >= MAP_DIM as u32 {
                return false;
            }
            let tidx = py as usize * MAP_DIM + px as usize;
            if is_water(map, tidx) || is_mountain(map, tidx) || farm_kind[tidx] != 0 {
                return false;
            }
        }
        true
    };

    for (si, site) in sites.iter().enumerate() {
        if site.kind == SiteKind::Ruin {
            continue;
        }
        // Cottages clustered right inside a town already sit on the village square —
        // only isolated rural cottages spawn a narrow footpath to the nearest road.
        if site.kind == SiteKind::Cottage {
            let near_town = town_hubs
                .iter()
                .any(|&(tx, ty)| (tx - site.cx).hypot(ty - site.cy) <= 2.35);
            if near_town {
                continue;
            }
        }
        let (sx, sy) = match site.kind {
            // Aim dead-center into the castle's arched front-left gatehouse!
            SiteKind::Castle => (site.cx - 0.14, site.cy + 0.52),
            SiteKind::Town => (site.cx + 0.04, site.cy + 0.52),
            _ => (site.cx, site.cy),
        };
        let max_dist = match site.kind {
            SiteKind::Castle => 9.5_f32,
            SiteKind::Town => 6.5_f32,
            SiteKind::Quarry | SiteKind::Mine | SiteKind::Lumber | SiteKind::Smithy => 7.0_f32,
            SiteKind::Cottage => 4.2_f32,
            SiteKind::Ruin => 0.0,
        };
        let mut best: Option<(f32, f32, f32, f32, f32)> = None;
        let mut try_target = |tx: f32, ty: f32, score_bias: f32| {
            let dist = (tx - sx).hypot(ty - sy);
            if dist < 0.35 || dist > max_dist {
                return;
            }
            let score = dist + score_bias;
            if best.is_some_and(|(bs, _, _, _, _)| score >= bs) {
                return;
            }
            let dx = tx - sx;
            let dy = ty - sy;
            let nx = -dy / dist.max(0.01);
            let ny = dx / dist.max(0.01);
            let h = hash2(fast_round(sx * 10.0), fast_round(sy * 10.0), si as u32 ^ 0x91d);
            let sign = if h & 1 == 0 { 1.0 } else { -1.0 };
            let bow_mag = (0.11 + ((h >> 4) & 0xF) as f32 * 0.011) * (dist * 0.32).clamp(0.42, 1.30);
            // Try preferred curve bow, opposite bow, then gentle straight chord so paths route around ponds/farms
            let candidates = [sign * bow_mag, -sign * bow_mag, 0.0];
            for bow in candidates {
                let ctrl_x = 0.5 * (sx + tx) + nx * bow;
                let ctrl_y = 0.5 * (sy + ty) + ny * bow;
                if curve_clear(sx, sy, ctrl_x, ctrl_y, tx, ty) {
                    best = Some((score, tx, ty, ctrl_x, ctrl_y));
                    return;
                }
            }
        };

        for &(rx, ry) in &road_nodes {
            try_target(rx, ry, 0.0);
        }
        // Industry sites & castles can also connect cleanly into a very close town square
        // (slight bias prefers a direct main road when equally close).
        if !matches!(site.kind, SiteKind::Town | SiteKind::Cottage) {
            for &(tx, ty) in &town_hubs {
                if (tx - sx).hypot(ty - sy) >= 1.15 {
                    try_target(tx, ty, 0.85);
                }
            }
        }

        if let Some((_, tx, ty, ctrl_x, ctrl_y)) = best {
            let dist = (tx - sx).hypot(ty - sy);
            let (half_w, strength) = match site.kind {
                SiteKind::Castle => (0.155, 0.90),
                SiteKind::Town => (0.150, 0.90),
                SiteKind::Quarry | SiteKind::Mine | SiteKind::Lumber | SiteKind::Smithy => (0.126, 0.86),
                SiteKind::Cottage | SiteKind::Ruin => (0.095, 0.78),
            };
            let eval = |t: f32| -> (f32, f32) {
                let u = 1.0 - t;
                (
                    u * u * sx + 2.0 * u * t * ctrl_x + t * t * tx,
                    u * u * sy + 2.0 * u * t * ctrl_y + t * t * ty,
                )
            };
            let sub = if dist > 3.6 { 5 } else if dist > 2.0 { 4 } else { 3 };
            let mut prev = (sx, sy);
            for k in 1..=sub {
                let next = eval(k as f32 / sub as f32);
                road_segs.push(RoadSeg {
                    ax: prev.0,
                    ay: prev.1,
                    bx: next.0,
                    by: next.1,
                    half_w,
                    strength,
                    is_spur: true,
                });
                prev = next;
            }
        }
    }

    // Build generous CSR spatial index for roads + spur paths (zero tile-boundary clipping!)
    let mut counts = [0u32; MAP_TILES];
    for seg in &road_segs {
        let pad_r = seg.half_w * 1.30 + 0.62;
        let x0 = fast_round(seg.ax.min(seg.bx) - pad_r).clamp(0, MAP_DIM as i32 - 1);
        let x1 = fast_round(seg.ax.max(seg.bx) + pad_r).clamp(0, MAP_DIM as i32 - 1);
        let y0 = fast_round(seg.ay.min(seg.by) - pad_r).clamp(0, MAP_DIM as i32 - 1);
        let y1 = fast_round(seg.ay.max(seg.by) + pad_r).clamp(0, MAP_DIM as i32 - 1);
        for ry in y0..=y1 {
            for rx in x0..=x1 {
                let tidx = ry as usize * MAP_DIM + rx as usize;
                counts[tidx] += 1;
                tile_special[tidx] |= SPEC_ROAD;
            }
        }
    }
    let mut road_offsets = [0u32; MAP_TILES + 1];
    for i in 0..MAP_TILES {
        road_offsets[i + 1] = road_offsets[i] + counts[i];
    }
    let total = road_offsets[MAP_TILES] as usize;
    let mut road_indices = vec![0u16; total];
    let mut cursor = [0u32; MAP_TILES];
    cursor.copy_from_slice(&road_offsets[..MAP_TILES]);
    for (si, seg) in road_segs.iter().enumerate() {
        let pad_r = seg.half_w * 1.30 + 0.62;
        let x0 = fast_round(seg.ax.min(seg.bx) - pad_r).clamp(0, MAP_DIM as i32 - 1);
        let x1 = fast_round(seg.ax.max(seg.bx) + pad_r).clamp(0, MAP_DIM as i32 - 1);
        let y0 = fast_round(seg.ay.min(seg.by) - pad_r).clamp(0, MAP_DIM as i32 - 1);
        let y1 = fast_round(seg.ay.max(seg.by) + pad_r).clamp(0, MAP_DIM as i32 - 1);
        for ry in y0..=y1 {
            for rx in x0..=x1 {
                let tidx = ry as usize * MAP_DIM + rx as usize;
                road_indices[cursor[tidx] as usize] = si as u16;
                cursor[tidx] += 1;
            }
        }
    }

    // Build generous CSR spatial index for item-specific site ground aprons
    let mut s_counts = [0u32; MAP_TILES];
    for site in &sites {
        let r = site.radius + 0.62;
        let x0 = fast_round(site.cx - r).clamp(0, MAP_DIM as i32 - 1);
        let x1 = fast_round(site.cx + r).clamp(0, MAP_DIM as i32 - 1);
        let y0 = fast_round(site.cy - r).clamp(0, MAP_DIM as i32 - 1);
        let y1 = fast_round(site.cy + r).clamp(0, MAP_DIM as i32 - 1);
        for ry in y0..=y1 {
            for rx in x0..=x1 {
                let tidx = ry as usize * MAP_DIM + rx as usize;
                s_counts[tidx] += 1;
                tile_special[tidx] |= SPEC_SITE;
            }
        }
    }
    let mut site_offsets = [0u32; MAP_TILES + 1];
    for i in 0..MAP_TILES {
        site_offsets[i + 1] = site_offsets[i] + s_counts[i];
    }
    let s_total = site_offsets[MAP_TILES] as usize;
    let mut site_indices = vec![0u16; s_total];
    let mut s_cursor = [0u32; MAP_TILES];
    s_cursor.copy_from_slice(&site_offsets[..MAP_TILES]);
    for (si, site) in sites.iter().enumerate() {
        let r = site.radius + 0.62;
        let x0 = fast_round(site.cx - r).clamp(0, MAP_DIM as i32 - 1);
        let x1 = fast_round(site.cx + r).clamp(0, MAP_DIM as i32 - 1);
        let y0 = fast_round(site.cy - r).clamp(0, MAP_DIM as i32 - 1);
        let y1 = fast_round(site.cy + r).clamp(0, MAP_DIM as i32 - 1);
        for ry in y0..=y1 {
            for rx in x0..=x1 {
                let tidx = ry as usize * MAP_DIM + rx as usize;
                site_indices[s_cursor[tidx] as usize] = si as u16;
                s_cursor[tidx] += 1;
            }
        }
    }

    WorldFields {
        key,
        fields4,
        slope,
        fog_g,
        farm_kind,
        farm_stage,
        tile_special,
        road_segs,
        road_offsets,
        road_indices,
        sites,
        site_offsets,
        site_indices,
    }
}

#[inline(always)]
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

#[inline(always)]
fn tile_to_screen_f(tx: f32, ty: f32, view: Viewport, zoom: &Zoom) -> (f32, f32) {
    let cx = zoom.view_x as f32
        + (32.0 - view.col as f32) * zoom.pitch as f32
        + (tx - ty) * zoom.half_pitch as f32;
    let cy = zoom.view_y as f32
        + (2.0 - view.row as f32) * zoom.row_step as f32
        + (tx + ty) * zoom.row_step as f32;
    (cx, cy)
}

/// Shift `pix` in-place by `(shift_x, shift_y)` physical pixels without allocating.
fn shift_pixmap_in_place(pix: &mut Pixmap, pw: usize, ph: usize, shift_x: i32, shift_y: i32) {
    let abs_x = shift_x.unsigned_abs() as usize;
    let abs_y = shift_y.unsigned_abs() as usize;
    if abs_x >= pw || abs_y >= ph {
        return;
    }
    let copy_bytes = (pw - abs_x) * 4;
    let src_x = if shift_x < 0 { abs_x } else { 0 };
    let dst_x = if shift_x > 0 { abs_x } else { 0 };
    let data = pix.data_mut();
    if shift_y > 0 {
        for dst_y in (abs_y..ph).rev() {
            let src_y = dst_y - abs_y;
            let src_off = (src_y * pw + src_x) * 4;
            let dst_off = (dst_y * pw + dst_x) * 4;
            data.copy_within(src_off..src_off + copy_bytes, dst_off);
        }
    } else {
        for dst_y in 0..(ph - abs_y) {
            let src_y = dst_y + abs_y;
            let src_off = (src_y * pw + src_x) * 4;
            let dst_off = (dst_y * pw + dst_x) * 4;
            data.copy_within(src_off..src_off + copy_bytes, dst_off);
        }
    }
}

/// Populate county hit-test tags using the cached `Lattice` and draw the 3x
/// painterly campaign map using incremental scroll-shifting.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    cache: &mut Option<Cache>,
    canvas: &mut Canvas,
    tags: &mut Tags,
    key: Key,
    zoom: &Zoom,
    slot: &MapSlot<'_>,
    map: &CampaignMap,
    counties: &[l2_kingdom::county::County],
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
    match cache {
        Some(c) if c.slot == key.slot => {
            if c.fields.key != fkey {
                c.fields = build_fields(fkey, map, fog);
                c.frame = None;
            }
        }
        _ => {
            *cache = Some(Cache {
                slot: key.slot,
                lattice: Lattice::build(slot),
                fields: build_fields(fkey, map, fog),
                frame: None,
            });
        }
    }
    let c = cache.as_mut().unwrap();
    campaign::fill_tags(slot, &c.lattice, key.view, zoom, tags);

    let clip = zoom.clip();
    let lw = (clip.x1 - clip.x0).max(1) as usize;
    let lh = (clip.y1 - clip.y0).max(1) as usize;
    let pw = lw * SCALE;
    let ph = lh * SCALE;

    let mut dirty_rects: [(usize, usize, usize, usize); 2] = [(0, 0, 0, 0); 2];
    let mut dirty_count = 0usize;

    let can_reuse = c.frame.as_ref().is_some_and(|f| {
        f.pw == pw && f.ph == ph && f.zoom == key.zoom && f.season == key.season
    });

    if can_reuse {
        let f = c.frame.as_mut().unwrap();
        let dcol = key.view.col - f.view.col;
        let drow = key.view.row - f.view.row;
        let shift_x = -dcol * zoom.pitch * SCALE as i32;
        let shift_y = -drow * zoom.row_step * SCALE as i32;
        if shift_x == 0 && shift_y == 0 {
            canvas.blit_detail_opaque(f.pix.data(), pw, clip.x0, clip.y0, clip);
            return;
        }
        if shift_x.abs() < pw as i32 && shift_y.abs() < ph as i32 {
            shift_pixmap_in_place(&mut f.pix, pw, ph, shift_x, shift_y);
            if shift_x != 0 {
                let (hx0, hx1) = if shift_x > 0 {
                    (0, shift_x as usize)
                } else {
                    ((pw as i32 + shift_x) as usize, pw)
                };
                dirty_rects[dirty_count] = (hx0, 0, hx1, ph);
                dirty_count += 1;
            }
            if shift_y != 0 {
                let vx0 = if shift_x > 0 { shift_x as usize } else { 0 };
                let vx1 = if shift_x < 0 { (pw as i32 + shift_x) as usize } else { pw };
                if vx0 < vx1 {
                    let (vy0, vy1) = if shift_y > 0 {
                        (0, shift_y as usize)
                    } else {
                        ((ph as i32 + shift_y) as usize, ph)
                    };
                    dirty_rects[dirty_count] = (vx0, vy0, vx1, vy1);
                    dirty_count += 1;
                }
            }
            f.view = key.view;
        } else {
            f.view = key.view;
            dirty_rects[0] = (0, 0, pw, ph);
            dirty_count = 1;
        }
    } else {
        let pix = c
            .frame
            .take()
            .filter(|f| f.pw == pw && f.ph == ph)
            .map(|f| f.pix)
            .unwrap_or_else(|| Pixmap::new(pw as u32, ph as u32).unwrap());
        c.frame = Some(CachedFrame {
            pix,
            pw,
            ph,
            zoom: key.zoom,
            season: key.season,
            view: key.view,
        });
        dirty_rects[0] = (0, 0, pw, ph);
        dirty_count = 1;
    }

    let wf = &c.fields;
    let pix = &mut c.frame.as_mut().unwrap().pix;
    for &(rx0, ry0, rx1, ry1) in &dirty_rects[..dirty_count] {
        render_rect(pix, pw, wf, key, zoom, clip, map, counties, fog, (rx0, ry0, rx1, ry1));
    }

    canvas.blit_detail_opaque(pix.data(), pw, clip.x0, clip.y0, clip);
}

#[allow(clippy::too_many_arguments)]
fn render_rect(
    pix: &mut Pixmap,
    pw: usize,
    wf: &WorldFields,
    key: Key,
    zoom: &Zoom,
    clip: l2_view::Clip,
    map: &CampaignMap,
    counties: &[l2_kingdom::county::County],
    fog: Fog<'_>,
    rect: (usize, usize, usize, usize),
) {
    let (rx0, ry0, rx1, ry1) = rect;
    if rx0 >= rx1 || ry0 >= ry1 {
        return;
    }

    let season = campaign::season_slot(key.season); // 0=Spring, 1=Summer, 2=Autumn, 3=Winter
    let far = zoom.id == campaign::FAR.id;
    let snow_amt = if season == 3 { 1.0_f32 } else { 0.0 };
    let shadow_rgb: [u8; 3] = if season == 3 { [54, 76, 110] } else { [24, 30, 16] };

    let origin_cx = zoom.view_x as f32 + (32.0 - key.view.col as f32) * zoom.pitch as f32;
    let origin_cy = zoom.view_y as f32 + (2.0 - key.view.row as f32) * zoom.row_step as f32;
    let inv_hp = 1.0 / zoom.half_pitch as f32;
    let inv_rs = 1.0 / zoom.row_step as f32;
    let inv_scale = 1.0 / SCALE as f32;
    let has_fog = fog.is_some();

    let s = SCALE as f32;
    let zoom_s = if far { zoom.pitch as f32 / campaign::NEAR.pitch as f32 } else { 1.0 };

    let corner_t = |px: usize, py: usize| -> (f32, f32) {
        let lx = clip.x0 as f32 + px as f32 * inv_scale;
        let ly = clip.y0 as f32 + py as f32 * inv_scale;
        let u = (lx - origin_cx) * inv_hp;
        let v = (ly - origin_cy) * inv_rs;
        (0.5 * (u + v), 0.5 * (v - u))
    };
    let c0 = corner_t(rx0, ry0);
    let c1 = corner_t(rx1, ry0);
    let c2 = corner_t(rx0, ry1);
    let c3 = corner_t(rx1, ry1);
    // Generous tile search margin so tall castles/mountains and their East-cast silhouette
    // shadows are always included identically across narrow incremental scroll strips!
    let margin = 8.0_f32;
    let x_lo = fast_floor(c0.0.min(c1.0).min(c2.0).min(c3.0) - margin).clamp(0, MAP_DIM as i32 - 1) as usize;
    let x_hi = (fast_floor(c0.0.max(c1.0).max(c2.0).max(c3.0) + margin) + 1).clamp(0, MAP_DIM as i32 - 1) as usize;
    let y_lo = fast_floor(c0.1.min(c1.1).min(c2.1).min(c3.1) - margin).clamp(0, MAP_DIM as i32 - 1) as usize;
    let y_hi = (fast_floor(c0.1.max(c1.1).max(c2.1).max(c3.1) + margin) + 1).clamp(0, MAP_DIM as i32 - 1) as usize;

    let (frx0, fry0, frx1, fry1) = (rx0 as f32, ry0 as f32, rx1 as f32, ry1 as f32);
    let mut props: Vec<Prop> = Vec::with_capacity(256);
    let mut fences: Vec<FenceSegPx> = Vec::with_capacity(96);

    let to_pix = |tx: f32, ty: f32| -> (f32, f32) {
        let (sx, sy) = tile_to_screen_f(tx, ty, key.view, zoom);
        ((sx - clip.x0 as f32) * s, (sy - clip.y0 as f32) * s)
    };

    let mut push_if_visible = |p: Prop| {
        let (sx0, sy0, sx1, sy1) = p.shadow.bounds(p.cx, p.foot_y, p.w, p.h);
        let px0 = (p.cx - p.w * 0.5).min(sx0);
        let px1 = (p.cx + p.w * 0.5).max(sx1);
        let py0 = (p.foot_y - p.h).min(sy0);
        let py1 = p.foot_y.max(sy1);
        if px1 >= frx0 && px0 <= frx1 && py1 >= fry0 && py0 <= fry1 {
            props.push(p);
        }
    };

    let mut push_fence_if_visible = |ax: f32, ay: f32, bx: f32, by: f32| {
        let px0 = ax.min(bx) - 4.0;
        let px1 = ax.max(bx) + 10.0;
        let py0 = ay.min(by) - 18.0;
        let py1 = ay.max(by) + 4.0;
        if px1 >= frx0 && px0 <= frx1 && py1 >= fry0 && py0 <= fry1 {
            fences.push(FenceSegPx { ax, ay, bx, by, sort_y: 0.5 * (ay + by) });
        }
    };

    let no_shadow = ShadowSpec {
        shear_x: 0.0,
        squash_y: 0.0,
        iso_slope: 0.0,
        alpha: 0,
        contact_alpha: 0,
        contact_px: 0.0,
        rgb: shadow_rgb,
    };
    let building_shadow = |alpha: u8, contact_px: f32| ShadowSpec {
        shear_x: 0.58,
        squash_y: 0.30,
        iso_slope: 0.22,
        alpha,
        contact_alpha: (alpha as u16 * 3 / 4) as u8,
        contact_px: contact_px * zoom_s,
        rgb: shadow_rgb,
    };
    let tree_shadow = ShadowSpec {
        shear_x: 0.66,
        squash_y: 0.32,
        iso_slope: 0.04,
        alpha: 92,
        contact_alpha: 68,
        contact_px: 2.8 * zoom_s,
        rgb: shadow_rgb,
    };
    let mtn_shadow = ShadowSpec {
        shear_x: 0.52,
        squash_y: 0.28,
        iso_slope: 0.22,
        alpha: 92,
        contact_alpha: 78,
        contact_px: 4.4 * zoom_s,
        rgb: shadow_rgb,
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

            // 0. 3D Wooden Cattle Pasture Fences (depth-sorted with ALL buildings; pulled slightly
            //    inward along any edge bordering a Blacksmith, Lumber Mill, Town, Castle, or Cottage
            //    so buildings and pasture fences never visually collide!)
            if !far && wf.farm_kind[idx] == 4 {
                const EDGE: f32 = 0.44;
                const EDGE_CLEAR: f32 = 0.34;
                let my_c = map.county[idx];
                let same_pasture = |dx: i32, dy: i32| -> bool {
                    let (nx, ny) = (tx as i32 + dx, ty as i32 + dy);
                    if (nx as u32) < MAP_DIM as u32 && (ny as u32) < MAP_DIM as u32 {
                        let ni = ny as usize * MAP_DIM + nx as usize;
                        wf.farm_kind[ni] == 4 && map.county[ni] == my_c
                    } else {
                        false
                    }
                };
                let edge_for = |dx: i32, dy: i32| -> f32 {
                    if is_town_or_facility(map, tx as i32 + dx, ty as i32 + dy) {
                        EDGE_CLEAR
                    } else {
                        EDGE
                    }
                };
                let fx = tx as f32;
                let fy = ty as f32;
                let e_w = edge_for(-1, 0);
                let e_e = edge_for(1, 0);
                let e_n = edge_for(0, -1);
                let e_s = edge_for(0, 1);
                let x_lo = if same_pasture(-1, 0) { fx - 0.50 } else { fx - e_w };
                let x_hi = if same_pasture(1, 0) { fx + 0.50 } else { fx + e_e };
                let y_lo = if same_pasture(0, -1) { fy - 0.50 } else { fy - e_n };
                let y_hi = if same_pasture(0, 1) { fy + 0.50 } else { fy + e_s };
                if !same_pasture(0, -1) {
                    let (ax, ay) = to_pix(x_lo, fy - e_n);
                    let (bx, by) = to_pix(x_hi, fy - e_n);
                    push_fence_if_visible(ax, ay, bx, by);
                }
                if !same_pasture(0, 1) {
                    let (ax, ay) = to_pix(x_lo, fy + e_s);
                    let (bx, by) = to_pix(x_hi, fy + e_s);
                    push_fence_if_visible(ax, ay, bx, by);
                }
                if !same_pasture(-1, 0) {
                    let (ax, ay) = to_pix(fx - e_w, y_lo);
                    let (bx, by) = to_pix(fx - e_w, y_hi);
                    push_fence_if_visible(ax, ay, bx, by);
                }
                if !same_pasture(1, 0) {
                    let (ax, ay) = to_pix(fx + e_e, y_lo);
                    let (bx, by) = to_pix(fx + e_e, y_hi);
                    push_fence_if_visible(ax, ay, bx, by);
                }
            }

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
                        push_if_visible(Prop {
                            atlas: PropAtlas::Mountains,
                            cell: 3,
                            cx,
                            foot_y: cy + 5.0 * s,
                            w: sz * 1.25,
                            h: sz,
                            tint: [1.0, 0.99, 0.96],
                            snow: snow_amt * 0.72,
                            flip_x: (h & 1) != 0,
                            shadow: ShadowSpec {
                                shear_x: 0.44,
                                squash_y: 0.26,
                                iso_slope: 0.18,
                                alpha: 76,
                                contact_alpha: 68,
                                contact_px: 2.8,
                                rgb: shadow_rgb,
                            },
                        });
                    }
                }
            }

            // 2. Sculpted Limestone Mountain Ridges & Crags
            // A mountain must NEVER appear in front of a Mine, Quarry, Smithy, Lumber Mill, Town,
            // Castle, or Cottage (`flags::SETTLEMENT | flags::CASTLE | flags::PLOT`).
            if (f & (flags::SETTLEMENT | flags::CASTLE | flags::PLOT)) == 0 && is_mountain(map, idx) {
                if mountain_in_front_of_facility(map, tx, ty) {
                    continue;
                }
                // For outer ridges 3 tiles south ((3,2), (2,3), (3,3)), cap height strictly so no
                // tall peak can ever project visually into the facility behind it.
                let outer_screen = is_town_or_facility(map, tx as i32 - 3, ty as i32 - 2)
                    || is_town_or_facility(map, tx as i32 - 2, ty as i32 - 3)
                    || is_town_or_facility(map, tx as i32 - 3, ty as i32 - 3);
                let (cx, cy) = to_pix(tx as f32, ty as f32);
                let base_sz = if far { 28.0 } else { 66.0 + (h % 14) as f32 };
                let max_h = if outer_screen {
                    base_sz.min(if far { 20.0 } else { 42.0 })
                } else {
                    base_sz
                };
                let sz = max_h * zoom_s * s;
                let (atlas, cell) = if outer_screen {
                    (PropAtlas::Mountains, 3)
                } else {
                    match h % 5 {
                        0 => (PropAtlas::Mountains, 0),
                        1 => (PropAtlas::Mountains, 1),
                        2 => (PropAtlas::Mountains, 2),
                        3 => (PropAtlas::WorldProps, 2),
                        _ => (PropAtlas::WorldProps, 3),
                    }
                };
                let w_mult = if matches!(atlas, PropAtlas::Mountains) { 1.25 } else { 1.05 };
                push_if_visible(Prop {
                    atlas,
                    cell,
                    cx,
                    foot_y: cy + 12.0 * zoom_s * s,
                    w: sz * w_mult,
                    h: sz,
                    tint: if season == 2 { [1.03, 0.98, 0.92] } else { [1.0, 1.0, 1.0] },
                    snow: snow_amt * 0.85,
                    flip_x: (h & 8) != 0,
                    shadow: mtn_shadow,
                });
                if !far && !outer_screen && h % 2 == 0 {
                    let (px, py) = to_pix(tx as f32 - 0.28, ty as f32 + 0.24);
                    let tsz = (28.0 + (h % 8) as f32) * s;
                    push_if_visible(Prop {
                        atlas: PropAtlas::Forest,
                        cell: if h & 16 != 0 { 0 } else { 1 },
                        cx: px,
                        foot_y: py + 6.0 * s,
                        w: tsz,
                        h: tsz,
                        tint: [0.96, 1.0, 0.96],
                        snow: snow_amt * 0.78,
                        flip_x: (h & 4) != 0,
                        shadow: tree_shadow,
                    });
                }
                continue;
            }

            // 3. Dense Lush Conifer & Oak Forests
            if (f & (flags::SETTLEMENT | flags::CASTLE | flags::PLOT)) == 0 && is_woodland(map, idx) {
                let blocks_near = is_town_or_facility(map, tx as i32 - 1, ty as i32)
                    || is_town_or_facility(map, tx as i32, ty as i32 - 1)
                    || is_town_or_facility(map, tx as i32 - 1, ty as i32 - 1);
                if blocks_near {
                    continue;
                }
                let blocks_facility = is_town_or_facility(map, tx as i32 - 2, ty as i32 - 1)
                    || is_town_or_facility(map, tx as i32 - 1, ty as i32 - 2)
                    || is_town_or_facility(map, tx as i32 - 2, ty as i32 - 2);
                let count = if far || blocks_facility { 1 } else { 3 + (h % 2) as usize };
                for k in 0..count {
                    let hk = hash2(tx as i32 * 5 + k as i32, ty as i32 * 7 + k as i32, key.slot as u32 ^ 0x3b1);
                    let ox = if far { 0.0 } else if blocks_facility { 0.22 } else { ((hk & 0xFF) as f32 / 255.0 - 0.5) * 0.78 };
                    let oy = if far { 0.0 } else if blocks_facility { 0.22 } else { (((hk >> 8) & 0xFF) as f32 / 255.0 - 0.5) * 0.78 };
                    let (cx, cy) = to_pix(tx as f32 + ox, ty as f32 + oy);
                    let cell = match season {
                        2 => [0, 1, 2, 5, 6, 7, 7][(hk as usize >> 16) % 7],
                        3 => [0, 1, 2, 2, 3, 4][(hk as usize >> 16) % 6],
                        _ => [0, 1, 2, 2, 4, 5, 6][(hk as usize >> 16) % 7],
                    };
                    let base_sz = if far {
                        22.0 + (hk % 6) as f32
                    } else if blocks_facility {
                        22.0 + (hk % 6) as f32
                    } else if matches!(cell, 1 | 2 | 6) {
                        44.0 + (hk % 14) as f32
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
                    push_if_visible(Prop {
                        atlas: PropAtlas::Forest,
                        cell,
                        cx,
                        foot_y: cy + 7.0 * zoom_s * s,
                        w: sz,
                        h: sz,
                        tint,
                        snow: snow_amt * 0.96,
                        flip_x: (hk & 1) != 0,
                        shadow: tree_shadow,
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
                        push_if_visible(Prop {
                            atlas: PropAtlas::Towns,
                            cell: 0,
                            cx,
                            foot_y: cy + 12.0 * zoom_s * s,
                            w: sz,
                            h: sz,
                            tint: [1.02, 1.0, 0.96],
                            snow: snow_amt * 0.72,
                            flip_x: false,
                            shadow: building_shadow(98, 3.0),
                        });
                    } else {
                        // Compact 2x2 town buildings kept strictly inside the [0.0..1.0] tile block
                        // so town roofs never collide with adjacent blacksmiths, pastures, or roads.
                        let layout: [(f32, f32, PropAtlas, usize, f32, bool); 6] = [
                            (0.18, 0.14, PropAtlas::Towns, 0, 44.0, false),
                            (0.84, 0.22, PropAtlas::Towns, 1, 38.0, false),
                            (0.12, 0.72, PropAtlas::Towns, 5, 36.0, false),
                            (0.52, 0.52, PropAtlas::Towns, 4, 20.0, false),
                            (0.46, 0.88, PropAtlas::Towns, 2, 36.0, false),
                            (0.86, 0.78, PropAtlas::Towns, 3, 35.0, true),
                        ];
                        for &(dx, dy, atlas, cell, sz_log, flip) in &layout {
                            let (cx, cy) = to_pix(tx as f32 + dx, ty as f32 + dy);
                            let sz = sz_log * s;
                            push_if_visible(Prop {
                                atlas,
                                cell,
                                cx,
                                foot_y: cy + 6.0 * s,
                                w: sz,
                                h: sz,
                                tint: [1.02, 1.0, 0.96],
                                snow: snow_amt * 0.74,
                                flip_x: flip,
                                shadow: building_shadow(96, 3.0),
                            });
                        }
                    }
                }
                continue;
            }

            // 5. Standalone Dwelling Plots (`flags::PLOT`)
            if f & flags::PLOT != 0 {
                let (cx, cy) = to_pix(tx as f32, ty as f32);
                let burnt = map.terrain[idx] == terrain::DWELLING_BURNT;
                let sz = (if far { 26.0 } else { 36.0 }) * zoom_s * s;
                push_if_visible(Prop {
                    atlas: if burnt { PropAtlas::Livestock } else { PropAtlas::Towns },
                    cell: if burnt { 7 } else if h & 1 == 0 { 3 } else { 2 },
                    cx,
                    foot_y: cy + 7.0 * zoom_s * s,
                    w: sz,
                    h: sz,
                    tint: if burnt { [0.92, 0.88, 0.84] } else { [1.0, 1.0, 0.97] },
                    snow: snow_amt * 0.72,
                    flip_x: (h & 2) != 0,
                    shadow: building_shadow(if burnt { 78 } else { 92 }, 3.0),
                });
                continue;
            }

            // 6. Castles & Industry Sites (`flags::SETTLEMENT`)
            if f & flags::SETTLEMENT != 0 {
                let terr = map.terrain[idx];
                if let Some(level) = terrain::castle_type(terr) {
                    // level == 0 is CASTLE_PLOT (empty unbuilt plot — do NOT draw a castle!)
                    if level == 0 {
                        continue;
                    }
                    let is_nw = (tx == 0
                        || map.flags[idx - 1] & flags::SETTLEMENT == 0
                        || !terrain::castle_type(map.terrain[idx - 1]).is_some_and(|l| l > 0))
                        && (ty == 0
                            || map.flags[idx - MAP_DIM] & flags::SETTLEMENT == 0
                            || !terrain::castle_type(map.terrain[idx - MAP_DIM]).is_some_and(|l| l > 0));
                    if is_nw {
                        let (cx, cy) = to_pix(tx as f32 + 0.5, ty as f32 + 0.5);
                        let sz = (if far { 68.0 } else { 104.0 }) * zoom_s * s;
                        let intact_atlas = |lv: u8| match lv {
                            1 => (PropAtlas::Castles, 0),    // Wooden Palisade
                            2 => (PropAtlas::Castles, 1),    // Motte and Bailey
                            3 => (PropAtlas::CastleKeep, 0), // Dry Stone Keep
                            4 => (PropAtlas::Castles, 2),    // Dry Stone Castle
                            _ => (PropAtlas::Castles, 3),    // Moated Royal Castle
                        };
                        let county_rec = counties.get(map.county[idx] as usize);
                        let (atlas, cell) = match county_rec {
                            Some(c) if c.castle_degraded == l2_kingdom::siege::CASTLE_DEGRADED_DAMAGED => {
                                let lv = c.castle_type.max(level).clamp(1, 5);
                                (PropAtlas::CastlesDamaged, (lv - 1) as usize)
                            }
                            Some(c) if c.castle_degraded == l2_kingdom::siege::CASTLE_DEGRADED_BUILDING => {
                                let waiting = industry::castle_materials_percent(c) < 100
                                    || (c.castle_percent == 0 && c.castle_work_left == c.castle_work_total);
                                if waiting && c.castle_building != 0 {
                                    // Upgrade has not started building yet — keep showing the existing standing castle!
                                    intact_atlas(c.castle_building.clamp(1, 5))
                                } else {
                                    let lv = c.castle_type.max(level).clamp(1, 5);
                                    (PropAtlas::CastlesBuilding, (lv - 1) as usize)
                                }
                            }
                            _ => intact_atlas(level),
                        };
                        push_if_visible(Prop {
                            atlas,
                            cell,
                            cx,
                            foot_y: cy + 20.0 * zoom_s * s,
                            w: sz,
                            h: sz,
                            tint: [1.03, 1.01, 0.97],
                            snow: snow_amt * 0.68,
                            flip_x: false,
                            shadow: ShadowSpec {
                                shear_x: 0.62,
                                squash_y: 0.31,
                                iso_slope: 0.24,
                                alpha: 108,
                                contact_alpha: 88,
                                contact_px: 4.5 * zoom_s,
                                rgb: shadow_rgb,
                            },
                        });
                    }
                    continue;
                }

                if let Some(MapToggle::Industry(comm)) = industry::map_toggle_for_graphic(terr) {
                    let wrecked = matches!(map::industry_state(terr), Some((_, SiteState::Wrecked)));
                    let (cx, cy) = to_pix(tx as f32, ty as f32);
                    // Keep every industry building compactly proportioned to its own isometric tile
                    // so Blacksmiths, Lumber Mills, Mines, and Quarries never bleed onto adjacent
                    // pastures, towns, or cottages.
                    let (atlas, cell, sz_log) = if wrecked {
                        (PropAtlas::Livestock, 7, 38.0)
                    } else {
                        match comm {
                            Commodity::Stone => (PropAtlas::WorldProps, 0, 50.0),
                            Commodity::Iron => (PropAtlas::WorldProps, 1, 44.0),
                            Commodity::Wood => (PropAtlas::Towns, 7, 39.0),
                            Commodity::Weapons => (PropAtlas::Towns, 6, 39.0),
                        }
                    };
                    let sz = (if far { 30.0 } else { sz_log }) * zoom_s * s;
                    let is_quarry = matches!(comm, Commodity::Stone) && !wrecked;
                    let is_mine = matches!(comm, Commodity::Iron) && !wrecked;
                    // Stone Quarry is a sunken open pit carved DOWN into the ground:
                    // ZERO exterior drop shadow, light rim frost only (deep interior stays dark)!
                    let shadow = if is_quarry {
                        no_shadow
                    } else {
                        building_shadow(if wrecked { 78 } else { 92 }, 3.0)
                    };
                    // Every Iron Mine shaft should visually emerge out of a mountainside!
                    // If the map has no mountain tile immediately behind this mine, nestle a
                    // sculpted limestone rock face tightly behind the tunnel portal (depth-sorted
                    // strictly behind the shaft and strictly within the mine's own back footprint
                    // so it never overlaps any adjacent pasture or town).
                    if is_mine {
                        let has_mtn_behind = [(-1i32, -1i32), (-1, 0), (0, -1)].iter().any(|&(dx, dy)| {
                            let (nx, ny) = (tx as i32 + dx, ty as i32 + dy);
                            (nx as u32) < MAP_DIM as u32
                                && (ny as u32) < MAP_DIM as u32
                                && is_mountain(map, ny as usize * MAP_DIM + nx as usize)
                        });
                        if !has_mtn_behind {
                            let mh = (if far { 22.0 } else { 42.0 }) * zoom_s * s;
                            push_if_visible(Prop {
                                atlas: PropAtlas::Mountains,
                                cell: 2,
                                cx: cx + 2.0 * zoom_s * s,
                                foot_y: cy + 3.0 * zoom_s * s,
                                w: mh * 1.28,
                                h: mh,
                                tint: if season == 2 { [1.03, 0.98, 0.92] } else { [1.0, 1.0, 1.0] },
                                snow: snow_amt * 0.82,
                                flip_x: false,
                                shadow: mtn_shadow,
                            });
                        }
                    }
                    push_if_visible(Prop {
                        atlas,
                        cell,
                        cx,
                        foot_y: cy + (if is_quarry { 13.0 } else if is_mine { 9.0 } else { 6.0 }) * zoom_s * s,
                        w: sz,
                        h: sz,
                        tint: if wrecked {
                            [0.82, 0.78, 0.74]
                        } else if is_quarry {
                            [1.0, 0.99, 0.96]
                        } else {
                            [1.02, 1.0, 0.96]
                        },
                        snow: if is_quarry { snow_amt * 0.22 } else { snow_amt * 0.68 },
                        flip_x: false,
                        shadow,
                    });
                }
            }
        }
    }

    // Stable back-to-front painter's depth order across ALL buildings, trees, AND wooden pasture fences!
    let mut items: Vec<(f32, ScapeItem)> = Vec::with_capacity(props.len() + fences.len());
    for (i, p) in props.iter().enumerate() {
        items.push((p.foot_y, ScapeItem::Prop(i)));
    }
    for (i, f) in fences.iter().enumerate() {
        items.push((f.sort_y, ScapeItem::Fence(i)));
    }
    items.sort_by(|a, b| a.0.total_cmp(&b.0));

    let lx0 = rx0 / SCALE;
    let lx1 = rx1 / SCALE;
    let ly0 = ry0 / SCALE;
    let ly1 = ry1 / SCALE;
    let total_log_rows = ly1 - ly0;
    let area = (rx1 - rx0) * (ry1 - ry0);
    let max_threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(6);
    let bands = if area >= 60_000 && total_log_rows >= 8 && max_threads > 1 {
        max_threads.min(total_log_rows / 4).max(1)
    } else {
        1
    };

    let row_stride_bytes = pw * 4;
    let full_data = pix.data_mut();
    let band_slice = &mut full_data[ly0 * SCALE * row_stride_bytes..ly1 * SCALE * row_stride_bytes];

    if bands <= 1 {
        render_band(
            band_slice,
            pw,
            wf,
            map,
            &props,
            &fences,
            &items,
            clip,
            origin_cx,
            origin_cy,
            inv_hp,
            inv_rs,
            season,
            far,
            has_fog,
            lx0,
            lx1,
            ly0,
            ly1,
        );
        return;
    }

    std::thread::scope(|scope| {
        let mut rem_slice = band_slice;
        let mut cur_ly = ly0;
        let mut rem_rows = total_log_rows;
        for b in 0..bands {
            let b_rows = rem_rows.div_ceil(bands - b);
            let b_ly0 = cur_ly;
            let b_ly1 = cur_ly + b_rows;
            cur_ly = b_ly1;
            rem_rows -= b_rows;
            let (chunk, rest) = rem_slice.split_at_mut(b_rows * SCALE * row_stride_bytes);
            rem_slice = rest;
            let props_ref = &props;
            let fences_ref = &fences;
            let items_ref = &items;
            if b + 1 == bands {
                render_band(
                    chunk,
                    pw,
                    wf,
                    map,
                    props_ref,
                    fences_ref,
                    items_ref,
                    clip,
                    origin_cx,
                    origin_cy,
                    inv_hp,
                    inv_rs,
                    season,
                    far,
                    has_fog,
                    lx0,
                    lx1,
                    b_ly0,
                    b_ly1,
                );
            } else {
                scope.spawn(move || {
                    render_band(
                        chunk,
                        pw,
                        wf,
                        map,
                        props_ref,
                        fences_ref,
                        items_ref,
                        clip,
                        origin_cx,
                        origin_cy,
                        inv_hp,
                        inv_rs,
                        season,
                        far,
                        has_fog,
                        lx0,
                        lx1,
                        b_ly0,
                        b_ly1,
                    );
                });
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn render_band(
    data: &mut [u8],
    pw: usize,
    wf: &WorldFields,
    map: &CampaignMap,
    props: &[Prop],
    fences: &[FenceSegPx],
    items: &[(f32, ScapeItem)],
    clip: l2_view::Clip,
    origin_cx: f32,
    origin_cy: f32,
    inv_hp: f32,
    inv_rs: f32,
    season: usize,
    far: bool,
    has_fog: bool,
    lx0: usize,
    lx1: usize,
    ly0: usize,
    ly1: usize,
) {
    let inv_scale = 1.0 / SCALE as f32;
    let grass_tex = art_pack::grass();
    let water_tex = art_pack::water();
    let earth_tex = art_pack::earth();
    let cobble_tex = art_pack::cobble();
    let wheat_tex = art_pack::wheat();
    let snow_tex = art_pack::snow();
    let tex_world_scale = if far { 16.0_f32 } else { 58.0_f32 };
    let noise_lut = &*NOISE_LUT;
    let fbm_lut = &*FBM_LUT;
    let warp_lut = &*WARP_LUT;
    let grass_mean = grass_tex.mean;
    let earth_mean = earth_tex.mean[0];
    let cobble_mean = cobble_tex.mean;

    let gw = lx1 - lx0 + 1;
    let gh = ly1 - ly0 + 1;
    let mut smooth_grid = vec![SmoothSample::default(); gw * gh];
    for gy in 0..gh {
        let ly = (clip.y0 + (ly0 + gy) as i32) as f32;
        let v = (ly - origin_cy) * inv_rs;
        let row = gy * gw;
        for gx in 0..gw {
            let lx = (clip.x0 + (lx0 + gx) as i32) as f32;
            let u = (lx - origin_cx) * inv_hp;
            let tx = 0.5 * (u + v);
            let ty = 0.5 * (v - u);
            let [warp_x, warp_y] = sample_warp(warp_lut, tx * 1.15, ty * 1.15);
            let wtx = tx + warp_x;
            let wty = ty + warp_y;
            let [land, wood, mtn, pad] = bilerp_fields4(&wf.fields4, wtx, wty);
            let (dapple, slope) = if land >= 0.42 {
                (
                    sample_fbm(fbm_lut, tx * 0.55, ty * 0.55, 51, 73),
                    bilerp_grid(&wf.slope, tx, ty),
                )
            } else {
                (0.5, 0.0)
            };
            let fg = if has_fog { bilerp_grid(&wf.fog_g, wtx, wty) } else { 0.0 };
            smooth_grid[row + gx] = SmoothSample { land, wood, mtn, pad, dapple, slope, fog: fg };
        }
    }

    const SUB_T: [f32; SCALE] = [1.0 / 6.0, 0.5, 5.0 / 6.0];
    let du_sub = inv_scale * inv_hp;
    let dv_sub = inv_scale * inv_rs;
    let band_py0 = ly0 * SCALE;

    for ly_idx in ly0..ly1 {
        let gy = ly_idx - ly0;
        let g_row0 = gy * gw;
        let g_row1 = (gy + 1) * gw;
        let v_base = ((clip.y0 + ly_idx as i32) as f32 - origin_cy) * inv_rs;
        let local_py_base = (ly_idx - ly0) * SCALE;

        for lx_idx in lx0..lx1 {
            let gx = lx_idx - lx0;
            let s00 = smooth_grid[g_row0 + gx];
            let s10 = smooth_grid[g_row0 + gx + 1];
            let s01 = smooth_grid[g_row1 + gx];
            let s11 = smooth_grid[g_row1 + gx + 1];

            let u_base = ((clip.x0 + lx_idx as i32) as f32 - origin_cx) * inv_hp;
            let px_base = lx_idx * SCALE;

            let max_land = s00.land.max(s10.land).max(s01.land).max(s11.land);
            let min_land = s00.land.min(s10.land).min(s01.land).min(s11.land);
            let max_fog = s00.fog.max(s10.fog).max(s01.fog).max(s11.fog);

            // FAST PATH A: Pure open water block
            if max_land < 0.32 && max_fog <= 0.02 {
                let land_avg = 0.25 * (s00.land + s10.land + s01.land + s11.land);
                let shoal = ((land_avg - 0.16) * (1.0 / 0.34)).clamp(0.0, 1.0);
                let mr = 0.42 + shoal * 0.42;
                let mg = 0.64 + shoal * 0.38;
                let mb = 0.86 + shoal * 0.20;
                let ar = 8.0 + shoal * 24.0 + if season == 3 { 10.0 } else { 0.0 };
                let ag = 18.0 + shoal * 34.0 + if season == 3 { 14.0 } else { 0.0 };
                let ab = 28.0 + shoal * 18.0 + if season == 3 { 22.0 } else { 0.0 };
                for sy in 0..SCALE {
                    let v = v_base + (sy as f32 + 0.5) * dv_sub;
                    let wv = (v * tex_world_scale) as i32;
                    let wv2 = (wv >> 1) - 41;
                    let row_off = (local_py_base + sy) * pw + px_base;
                    for sx in 0..SCALE {
                        let u = u_base + (sx as f32 + 0.5) * du_sub;
                        let wu = (u * tex_world_scale) as i32;
                        let wt = water_tex.sample_u8(wu, wv);
                        let wt2 = water_tex.sample_u8((wu >> 1) + 73, wv2);
                        let wr = f32::from(wt[0]) * 0.65 + f32::from(wt2[0]) * 0.35;
                        let wg = f32::from(wt[1]) * 0.65 + f32::from(wt2[1]) * 0.35;
                        let wb = f32::from(wt[2]) * 0.65 + f32::from(wt2[2]) * 0.35;
                        let di = (row_off + sx) * 4;
                        data[di] = (wr * mr + ar).clamp(0.0, 255.0) as u8;
                        data[di + 1] = (wg * mg + ag).clamp(0.0, 255.0) as u8;
                        data[di + 2] = (wb * mb + ab).clamp(0.0, 255.0) as u8;
                        data[di + 3] = 255;
                    }
                }
                continue;
            }

            let max_mtn = s00.mtn.max(s10.mtn).max(s01.mtn).max(s11.mtn);
            let max_pad = s00.pad.max(s10.pad).max(s01.pad).max(s11.pad);
            let center_u = u_base + 1.5 * du_sub;
            let center_v = v_base + 1.5 * dv_sub;
            let c_tx = 0.5 * (center_u + center_v);
            let c_ty = 0.5 * (center_v - center_u);
            let c_itx = fast_round(c_tx);
            let c_ity = fast_round(c_ty);
            let c_spec = if (c_itx as u32) < MAP_DIM as u32 && (c_ity as u32) < MAP_DIM as u32 {
                let near_tile_edge = (c_tx - c_itx as f32).abs() > 0.46 || (c_ty - c_ity as f32).abs() > 0.46;
                if near_tile_edge { 0xFF } else { wf.tile_special[c_ity as usize * MAP_DIM + c_itx as usize] }
            } else {
                0xFF
            };

            // FAST PATH B: Pure land interior (meadow or woodland — zero road/farm/border/site/beach/fog!)
            if min_land >= 0.74 && max_fog <= 0.02 && c_spec == 0 {
                let dapple = 0.25 * (s00.dapple + s10.dapple + s01.dapple + s11.dapple);
                let slope = 0.25 * (s00.slope + s10.slope + s01.slope + s11.slope);
                let wd = 0.25 * (s00.wood + s10.wood + s01.wood + s11.wood);
                let need_earth = max_mtn > 0.04 || max_pad > 0.14;
                if season == 3 && wd <= 0.04 && !need_earth {
                    let add_r = slope * 0.62 - (1.0 - dapple) * 14.0;
                    let add_g = slope * 0.66 - (1.0 - dapple) * 10.0;
                    let add_b = slope * 0.72 - (1.0 - dapple) * 4.0;
                    for sy in 0..SCALE {
                        let v = v_base + (sy as f32 + 0.5) * dv_sub;
                        let wv = (v * tex_world_scale) as i32;
                        let wv2 = (wv >> 1) + 40;
                        let row_off = (local_py_base + sy) * pw + px_base;
                        for sx in 0..SCALE {
                            let u = u_base + (sx as f32 + 0.5) * du_sub;
                            let wu = (u * tex_world_scale) as i32;
                            let st = snow_tex.sample_u8(wu, wv);
                            let st2 = snow_tex.sample_u8((wu >> 1) + 120, wv2);
                            let sr = f32::from(st[0]) * 0.72 + f32::from(st2[0]) * 0.28 + add_r;
                            let sg = f32::from(st[1]) * 0.72 + f32::from(st2[1]) * 0.28 + add_g;
                            let sb = f32::from(st[2]) * 0.72 + f32::from(st2[2]) * 0.28 + add_b;
                            let di = (row_off + sx) * 4;
                            data[di] = sr.clamp(0.0, 255.0) as u8;
                            data[di + 1] = sg.clamp(0.0, 255.0) as u8;
                            data[di + 2] = sb.clamp(0.0, 255.0) as u8;
                            data[di + 3] = 255;
                        }
                    }
                    continue;
                } else if season != 3 && !need_earth {
                    let (mut br, mut bg, mut bb) = match season {
                        0 => (
                            110.0 + dapple * 46.0 + slope * 0.85,
                            140.0 + dapple * 36.0 + slope * 0.90,
                            54.0 + dapple * 20.0 + slope * 0.45,
                        ),
                        1 => (
                            126.0 + dapple * 48.0 + slope * 0.90,
                            144.0 + dapple * 32.0 + slope * 0.88,
                            56.0 + dapple * 18.0 + slope * 0.42,
                        ),
                        _ => (
                            146.0 + dapple * 44.0 + slope * 0.88,
                            132.0 + dapple * 28.0 + slope * 0.78,
                            58.0 + dapple * 16.0 + slope * 0.40,
                        ),
                    };
                    let (mut kr, mut kg, mut kb) = (0.62_f32, 0.68_f32, 0.52_f32);
                    if wd > 0.04 {
                        let k = ((wd - 0.04) * (1.0 / 0.54)).clamp(0.0, 0.86);
                        br += (60.0 - br) * k;
                        bg += (86.0 - bg) * k;
                        bb += (38.0 - bb) * k;
                        kr *= 1.0 - 0.45 * k;
                        kg *= 1.0 - 0.40 * k;
                        kb *= 1.0 - 0.55 * k;
                    }
                    let base_r = br - grass_mean[0] * kr;
                    let base_g = bg - grass_mean[1] * kg;
                    let base_b = bb - grass_mean[2] * kb;
                    let do_flowers = !far && season <= 1 && wd <= 0.04;
                    for sy in 0..SCALE {
                        let v = v_base + (sy as f32 + 0.5) * dv_sub;
                        let wv = (v * tex_world_scale) as i32;
                        let row_off = (local_py_base + sy) * pw + px_base;
                        for sx in 0..SCALE {
                            let u = u_base + (sx as f32 + 0.5) * du_sub;
                            let wu = (u * tex_world_scale) as i32;
                            let gt = grass_tex.sample_u8(wu, wv);
                            let mut cr = base_r + f32::from(gt[0]) * kr;
                            let mut cg = base_g + f32::from(gt[1]) * kg;
                            let mut cb = base_b + f32::from(gt[2]) * kb;
                            if do_flowers {
                                let fu = u * 9.0;
                                let fv = v * 9.0;
                                let i_fu = fast_floor(fu);
                                let i_fv = fast_floor(fv);
                                let fl = hash2(i_fu, i_fv, 0x91);
                                if fl & 0x7F == 0 {
                                    let fx = (fu - i_fu as f32) - 0.5;
                                    let fy = (fv - i_fv as f32) - 0.5;
                                    if fx * fx + fy * fy < 0.045 {
                                        if fl & 0x80 != 0 {
                                            cr = 248.0; cg = 244.0; cb = 216.0;
                                        } else {
                                            cr = 246.0; cg = 216.0; cb = 92.0;
                                        }
                                    }
                                }
                            }
                            let di = (row_off + sx) * 4;
                            data[di] = cr.clamp(0.0, 255.0) as u8;
                            data[di + 1] = cg.clamp(0.0, 255.0) as u8;
                            data[di + 2] = cb.clamp(0.0, 255.0) as u8;
                            data[di + 3] = 255;
                        }
                    }
                    continue;
                }
            }

            // FULL-DETAIL 3x PATH
            for sy in 0..SCALE {
                let ty_sub = SUB_T[sy];
                let ty1 = 1.0 - ty_sub;
                let v = v_base + (sy as f32 + 0.5) * dv_sub;
                let wv = (v * tex_world_scale) as i32;
                let row_off = (local_py_base + sy) * pw + px_base;

                for sx in 0..SCALE {
                    let tx_sub = SUB_T[sx];
                    let tx1 = 1.0 - tx_sub;
                    let w00 = tx1 * ty1;
                    let w10 = tx_sub * ty1;
                    let w01 = tx1 * ty_sub;
                    let w11 = tx_sub * ty_sub;

                    let land_v = s00.land * w00 + s10.land * w10 + s01.land * w01 + s11.land * w11;
                    let u = u_base + (sx as f32 + 0.5) * du_sub;
                    let tx = 0.5 * (u + v);
                    let ty = 0.5 * (v - u);
                    let wu = (u * tex_world_scale) as i32;

                    let [mut r, mut g, mut b] = if land_v < 0.50 {
                        let wt = water_tex.sample_u8(wu, wv);
                        let wt2 = water_tex.sample_u8((wu >> 1) + 73, (wv >> 1) - 41);
                        let wr = f32::from(wt[0]) * 0.65 + f32::from(wt2[0]) * 0.35;
                        let wg = f32::from(wt[1]) * 0.65 + f32::from(wt2[1]) * 0.35;
                        let wb = f32::from(wt[2]) * 0.65 + f32::from(wt2[2]) * 0.35;
                        let shoal = ((land_v - 0.16) * (1.0 / 0.34)).clamp(0.0, 1.0);
                        let mut cr = wr * (0.42 + shoal * 0.42) + 8.0 + shoal * 24.0;
                        let mut cg = wg * (0.64 + shoal * 0.38) + 18.0 + shoal * 34.0;
                        let mut cb = wb * (0.86 + shoal * 0.20) + 28.0 + shoal * 18.0;
                        if season == 3 {
                            cr += 10.0;
                            cg += 14.0;
                            cb += 22.0;
                        }
                        if land_v > 0.32 {
                            let foam_band = 1.0 - ((land_v - 0.445).abs() * (1.0 / 0.055)).min(1.0);
                            let wave_ripple = sample_fbm(fbm_lut, tx * 4.2, ty * 4.2, 89, 11);
                            let foam = (foam_band * (0.48 + 0.72 * wave_ripple)).clamp(0.0, 0.88);
                            let foam2_band = 1.0 - ((land_v - 0.355).abs() * (1.0 / 0.028)).min(1.0);
                            let foam2 = (foam2_band * (wave_ripple - 0.42).max(0.0) * 1.1).clamp(0.0, 0.45);
                            let f_tot = foam.max(foam2);
                            cr += (242.0 - cr) * f_tot;
                            cg += (248.0 - cg) * f_tot;
                            cb += (246.0 - cb) * f_tot;
                        }
                        [cr, cg, cb]
                    } else {
                        let wd = s00.wood * w00 + s10.wood * w10 + s01.wood * w01 + s11.wood * w11;
                        let mt = s00.mtn * w00 + s10.mtn * w10 + s01.mtn * w01 + s11.mtn * w11;
                        let dapple = s00.dapple * w00 + s10.dapple * w10 + s01.dapple * w01 + s11.dapple * w11;
                        let slope = s00.slope * w00 + s10.slope * w10 + s01.slope * w01 + s11.slope * w11;

                        let (gd0, gd1, gd2) = if season != 3 || wd > 0.04 {
                            let gt = grass_tex.sample_u8(wu, wv);
                            (
                                (f32::from(gt[0]) - grass_mean[0]) * 0.62,
                                (f32::from(gt[1]) - grass_mean[1]) * 0.68,
                                (f32::from(gt[2]) - grass_mean[2]) * 0.52,
                            )
                        } else {
                            (0.0, 0.0, 0.0)
                        };

                        let (mut cr, mut cg, mut cb) = match season {
                            0 => (
                                110.0 + dapple * 46.0 + gd0 + slope * 0.85,
                                140.0 + dapple * 36.0 + gd1 + slope * 0.90,
                                54.0 + dapple * 20.0 + gd2 + slope * 0.45,
                            ),
                            1 => (
                                126.0 + dapple * 48.0 + gd0 + slope * 0.90,
                                144.0 + dapple * 32.0 + gd1 + slope * 0.88,
                                56.0 + dapple * 18.0 + gd2 + slope * 0.42,
                            ),
                            2 => (
                                146.0 + dapple * 44.0 + gd0 + slope * 0.88,
                                132.0 + dapple * 28.0 + gd1 + slope * 0.78,
                                58.0 + dapple * 16.0 + gd2 + slope * 0.40,
                            ),
                            _ => {
                                let st = snow_tex.sample_u8(wu, wv);
                                let st2 = snow_tex.sample_u8((wu >> 1) + 120, (wv >> 1) + 40);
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

                        // Deep mossy woodland floor & dappled leaf litter under forest groves
                        if wd > 0.03 {
                            let k = ((wd - 0.03) * (1.0 / 0.54)).clamp(0.0, 0.86);
                            let (fr, fg, fb) = if season == 3 {
                                (128.0 + gd0 * 0.4, 148.0 + gd1 * 0.4, 158.0 + gd2 * 0.4)
                            } else {
                                (60.0 + gd0 * 0.55, 86.0 + gd1 * 0.60, 38.0 + gd2 * 0.45)
                            };
                            cr += (fr - cr) * k;
                            cg += (fg - cg) * k;
                            cb += (fb - cb) * k;
                        }

                        let mut ed_cached: Option<f32> = None;
                        let mut earth_detail = || -> f32 {
                            *ed_cached.get_or_insert_with(|| {
                                let et = earth_tex.sample_u8(wu, wv);
                                (f32::from(et[0]) - earth_mean) * 0.48
                            })
                        };

                        // Rocky alpine scree & limestone talus feathering out from mountain ridges
                        if mt > 0.02 {
                            let ed = earth_detail();
                            let ct = cobble_tex.sample_u8(wu * 2 + 13, wv * 2 - 19);
                            let grit = (f32::from(ct[0]) - cobble_mean[0]) * 0.42;
                            let k = ((mt - 0.02) * (1.0 / 0.48)).clamp(0.0, 0.92);
                            let sm = k * k * (3.0 - 2.0 * k);
                            let (mr, mg, mb) = if season == 3 {
                                (
                                    160.0 + grit * 0.7 + ed * 0.9 + slope,
                                    165.0 + grit * 0.7 + ed * 0.9 + slope,
                                    174.0 + grit * 0.7 + ed * 0.9 + slope,
                                )
                            } else {
                                (
                                    150.0 + grit + ed * 1.1 + slope,
                                    136.0 + grit * 0.9 + ed * 0.95 + slope * 0.9,
                                    108.0 + grit * 0.7 + ed * 0.75 + slope * 0.7,
                                )
                            };
                            cr += (mr - cr) * sm;
                            cg += (mg - cg) * sm;
                            cb += (mb - cb) * sm;
                        }

                        // Golden sandy coastal beach feathering smoothly into coastal grass
                        if land_v < 0.74 {
                            let ed = earth_detail();
                            let sand_k = ((0.74 - land_v) * (1.0 / 0.24)).clamp(0.0, 1.0);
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

                        let itx = fast_round(tx);
                        let ity = fast_round(ty);
                        if (itx as u32) < MAP_DIM as u32 && (ity as u32) < MAP_DIM as u32 {
                            let tidx = ity as usize * MAP_DIM + itx as usize;
                            let spec = wf.tile_special[tidx];

                            // 1) Item-Specific Blended Ground Aprons (cobbled baileys, village squares,
                            //    limestone quarry spoil, iron-ore mine yards, woodchip lumber yards,
                            //    cinder forge yards, homestead dirt yards & charred ruins!)
                            if spec & SPEC_SITE != 0 {
                                let s_start = wf.site_offsets[tidx] as usize;
                                let s_end = wf.site_offsets[tidx + 1] as usize;
                                let [sw_x, sw_y] = sample_warp(warp_lut, tx * 2.2, ty * 2.2);
                                let stx = tx + sw_x * 0.65;
                                let sty = ty + sw_y * 0.65;
                                for &si in &wf.site_indices[s_start..s_end] {
                                    let site = wf.sites[si as usize];
                                    let dx = stx - site.cx;
                                    let dy = sty - site.cy;
                                    let d2 = dx * dx + dy * dy;
                                    let r2 = site.radius * site.radius;
                                    if d2 >= r2 {
                                        continue;
                                    }
                                    let norm = (d2.sqrt() / site.radius).clamp(0.0, 1.0);
                                    let ed = earth_detail();
                                    // Smooth organic feathering from center (1.0) to rim (0.0)
                                    let f_out = 1.0 - norm;
                                    let blend = (f_out * f_out * (3.0 - 2.0 * f_out)).clamp(0.0, 1.0);
                                    match site.kind {
                                        SiteKind::Castle => {
                                            // Inner weathered cobbled stone bailey -> outer trampled dry-earth berm
                                            let ct = cobble_tex.sample_u8((wu * 3) >> 1, (wv * 3) >> 1);
                                            let cd0 = (f32::from(ct[0]) - cobble_mean[0]) * 0.65;
                                            let cd1 = (f32::from(ct[1]) - cobble_mean[1]) * 0.65;
                                            let cd2 = (f32::from(ct[2]) - cobble_mean[2]) * 0.65;
                                            let cob_k = ((0.74 - norm) * (1.0 / 0.26)).clamp(0.0, 1.0);
                                            let (tr, tg, tb) = if season == 3 {
                                                let er = 176.0 + ed * 0.7;
                                                let eg = 176.0 + ed * 0.65;
                                                let eb = 174.0 + ed * 0.65;
                                                let cr_c = 186.0 + cd0 * 0.75;
                                                let cg_c = 190.0 + cd1 * 0.75;
                                                let cb_c = 196.0 + cd2 * 0.75;
                                                (er + (cr_c - er) * cob_k, eg + (cg_c - eg) * cob_k, eb + (cb_c - eb) * cob_k)
                                            } else {
                                                let er = 194.0 + ed * 0.85;
                                                let eg = 164.0 + ed * 0.72;
                                                let eb = 118.0 + ed * 0.55;
                                                let cr_c = 172.0 + cd0;
                                                let cg_c = 164.0 + cd1;
                                                let cb_c = 144.0 + cd2;
                                                (er + (cr_c - er) * cob_k, eg + (cg_c - eg) * cob_k, eb + (cb_c - eb) * cob_k)
                                            };
                                            let k = (blend * 1.32).clamp(0.0, 0.92);
                                            cr += (tr - cr) * k;
                                            cg += (tg - cg) * k;
                                            cb += (tb - cb) * k;
                                        }
                                        SiteKind::Town => {
                                            // Central cobblestone market square around well -> warm packed village earth
                                            let ct = cobble_tex.sample_u8((wu * 3) >> 1, (wv * 3) >> 1);
                                            let cd0 = (f32::from(ct[0]) - cobble_mean[0]) * 0.55;
                                            let cd1 = (f32::from(ct[1]) - cobble_mean[1]) * 0.55;
                                            let cd2 = (f32::from(ct[2]) - cobble_mean[2]) * 0.55;
                                            let cob_k = ((0.58 - norm) * (1.0 / 0.24)).clamp(0.0, 1.0);
                                            let (tr, tg, tb) = if season == 3 {
                                                let er = 174.0 + ed * 0.7;
                                                let eg = 170.0 + ed * 0.65;
                                                let eb = 164.0 + ed * 0.6;
                                                let cr_c = 186.0 + cd0 * 0.65;
                                                let cg_c = 184.0 + cd1 * 0.65;
                                                let cb_c = 180.0 + cd2 * 0.65;
                                                (er + (cr_c - er) * cob_k, eg + (cg_c - eg) * cob_k, eb + (cb_c - eb) * cob_k)
                                            } else {
                                                let er = 200.0 + ed * 0.85;
                                                let eg = 166.0 + ed * 0.72;
                                                let eb = 114.0 + ed * 0.55;
                                                let cr_c = 186.0 + cd0;
                                                let cg_c = 168.0 + cd1;
                                                let cb_c = 136.0 + cd2;
                                                (er + (cr_c - er) * cob_k, eg + (cg_c - eg) * cob_k, eb + (cb_c - eb) * cob_k)
                                            };
                                            let k = (blend * 1.24).clamp(0.0, 0.88);
                                            cr += (tr - cr) * k;
                                            cg += (tg - cg) * k;
                                            cb += (tb - cb) * k;
                                        }
                                        SiteKind::Quarry => {
                                            // Fine crushed-limestone gravel & warm chalky stone-dust spoil collar!
                                            let ct = cobble_tex.sample_u8(wu * 2 + 17, wv * 2 - 29);
                                            let grit = (f32::from(ct[0]) - cobble_mean[0]) * 0.52;
                                            let (qr, qg, qb) = if season == 3 {
                                                (
                                                    196.0 + grit * 0.55 + ed * 0.55,
                                                    186.0 + grit * 0.50 + ed * 0.50,
                                                    168.0 + grit * 0.45 + ed * 0.45,
                                                )
                                            } else {
                                                (
                                                    214.0 + grit * 0.85 + ed * 0.65,
                                                    192.0 + grit * 0.75 + ed * 0.58,
                                                    154.0 + grit * 0.60 + ed * 0.48,
                                                )
                                            };
                                            let k = (blend * 1.35).clamp(0.0, 0.94);
                                            cr += (qr - cr) * k;
                                            cg += (qg - cg) * k;
                                            cb += (qb - cb) * k;
                                        }
                                        SiteKind::Mine => {
                                            // Fine dark iron-rich mineral scree, slag & churned ore earth!
                                            let ct = cobble_tex.sample_u8(wu * 2 - 23, wv * 2 + 31);
                                            let grit = (f32::from(ct[0]) - cobble_mean[0]) * 0.55;
                                            let (mr, mg, mb) = if season == 3 {
                                                (150.0 + grit * 0.55 + ed * 0.55, 146.0 + grit * 0.5 + ed * 0.5, 148.0 + grit * 0.5 + ed * 0.5)
                                            } else {
                                                (140.0 + grit * 0.75 + ed * 0.75, 118.0 + grit * 0.65 + ed * 0.65, 90.0 + grit * 0.55 + ed * 0.55)
                                            };
                                            let k = (blend * 1.32).clamp(0.0, 0.90);
                                            cr += (mr - cr) * k;
                                            cg += (mg - cg) * k;
                                            cb += (mb - cb) * k;
                                        }
                                        SiteKind::Lumber => {
                                            // Warm golden-brown woodchips, bark & mud-rutted logging yard!
                                            let (lr, lg, lb) = if season == 3 {
                                                (168.0 + ed * 0.75, 154.0 + ed * 0.65, 136.0 + ed * 0.6)
                                            } else {
                                                (184.0 + ed * 0.95, 142.0 + ed * 0.80, 90.0 + ed * 0.58)
                                            };
                                            let k = (blend * 1.30).clamp(0.0, 0.90);
                                            cr += (lr - cr) * k;
                                            cg += (lg - cg) * k;
                                            cb += (lb - cb) * k;
                                        }
                                        SiteKind::Smithy => {
                                            // Darkened soot-and-cinder packed forge yard!
                                            let ct = cobble_tex.sample_u8(wu * 2 + 7, wv * 2 - 11);
                                            let grit = (f32::from(ct[0]) - cobble_mean[0]) * 0.48;
                                            let (sr, sg, sb) = if season == 3 {
                                                (144.0 + grit * 0.5 + ed * 0.55, 140.0 + grit * 0.5 + ed * 0.5, 142.0 + grit * 0.5 + ed * 0.5)
                                            } else {
                                                (124.0 + grit * 0.65 + ed * 0.7, 108.0 + grit * 0.6 + ed * 0.6, 88.0 + grit * 0.5 + ed * 0.5)
                                            };
                                            let k = (blend * 1.32).clamp(0.0, 0.90);
                                            cr += (sr - cr) * k;
                                            cg += (sg - cg) * k;
                                            cb += (sb - cb) * k;
                                        }
                                        SiteKind::Cottage => {
                                            // Warm trampled-dirt homestead garden yard
                                            let (hr, hg, hb) = if season == 3 {
                                                (176.0 + ed * 0.6, 174.0 + ed * 0.55, 168.0 + ed * 0.5)
                                            } else {
                                                (192.0 + ed * 0.78, 160.0 + ed * 0.68, 112.0 + ed * 0.50)
                                            };
                                            let k = (blend * 1.15).clamp(0.0, 0.82);
                                            cr += (hr - cr) * k;
                                            cg += (hg - cg) * k;
                                            cb += (hb - cb) * k;
                                        }
                                        SiteKind::Ruin => {
                                            // Charred dark ash & scorched earth patch
                                            let (rr, rg, rb) = if season == 3 {
                                                (136.0 + ed * 0.5, 134.0 + ed * 0.5, 134.0 + ed * 0.5)
                                            } else {
                                                (94.0 + ed * 0.6, 86.0 + ed * 0.55, 76.0 + ed * 0.5)
                                            };
                                            let k = (blend * 1.20).clamp(0.0, 0.88);
                                            cr += (rr - cr) * k;
                                            cg += (rg - cg) * k;
                                            cb += (rb - cb) * k;
                                        }
                                    }
                                }
                            }

                            // 2) Winding sunlit sandy-ochre dirt roads & automatic curved access spur paths!
                            //    Uses continuous smooth blending across segments so T/Y/4-way junctions
                            //    have ZERO Voronoi cliff seams and ZERO X-shaped wheel-rut crosses.
                            if spec & SPEC_ROAD != 0 {
                                let r_start = wf.road_offsets[tidx] as usize;
                                let r_end = wf.road_offsets[tidx + 1] as usize;
                                let [rw_x, rw_y] = sample_warp(warp_lut, tx * 2.4, ty * 2.4);
                                let rpx = tx + rw_x * 0.44;
                                let rpy = ty + rw_y * 0.44;
                                let mut w_best = 0.0_f32;
                                let mut w_second = 0.0_f32;
                                let mut rut_num = 0.0_f32;
                                let mut rut_den = 0.0_f32;
                                for &si in &wf.road_indices[r_start..r_end] {
                                    let seg = wf.road_segs[si as usize];
                                    let hw = if far { seg.half_w * 1.22 } else { seg.half_w };
                                    let lim = hw + 0.13;
                                    let d2 = dist_sq_seg(rpx, rpy, seg.ax, seg.ay, seg.bx, seg.by);
                                    if d2 < lim * lim {
                                        let d = d2.sqrt();
                                        let core = (1.0
                                            - ((d - hw * 0.52).max(0.0) / (hw * 0.48 + 0.13)))
                                            .clamp(0.0, 1.0);
                                        let k = core * core * (3.0 - 2.0 * core);
                                        let w_seg = k * seg.strength;
                                        if w_seg > w_best {
                                            w_second = w_best;
                                            w_best = w_seg;
                                        } else if w_seg > w_second {
                                            w_second = w_seg;
                                        }
                                        let seg_rut = if seg.is_spur {
                                            // Narrow paths have a softly darkened worn center trail
                                            (1.0 - (d / (hw * 0.68)).min(1.0)) * 0.075
                                        } else {
                                            // Main roads have subtle twin wagon wheel ruts
                                            (1.0 - ((d - hw * 0.36).abs() * (1.0 / 0.055)).min(1.0)) * 0.135
                                        };
                                        let rw = w_seg * w_seg;
                                        rut_num += seg_rut * rw;
                                        rut_den += rw;
                                    }
                                }
                                if w_best > 0.002 {
                                    let ed = earth_detail();
                                    // Smooth junction union + fade wheel-rut grooves into a clean trampled apron at crossroads
                                    let blend = (w_best + w_second * (1.0 - w_best) * 0.42).min(0.95);
                                    let junction_fade = (1.0 - (w_second / (w_best + 0.01)) * 0.65).clamp(0.30, 1.0);
                                    let rut = if rut_den > 1e-5 { (rut_num / rut_den) * junction_fade } else { 0.0 };
                                    let (rr, rg, rb) = if season == 3 {
                                        (168.0 + ed * 0.65, 152.0 + ed * 0.55, 132.0 + ed * 0.45)
                                    } else {
                                        (214.0 + ed * 0.72, 174.0 + ed * 0.62, 118.0 + ed * 0.48)
                                    };
                                    let shade = 1.0 - rut;
                                    cr += (rr * shade - cr) * blend;
                                    cg += (rg * shade - cg) * blend;
                                    cb += (rb * shade - cb) * blend;
                                }
                            }

                            // 3) Soft organic hedgerow / trampled verge immediately outside farmland stone walls
                            if spec & SPEC_FARM_EDGE != 0 {
                                let lx_t = tx - itx as f32;
                                let ly_t = ty - ity as f32;
                                let is_farm = |dx: i32, dy: i32| -> bool {
                                    let (nx, ny) = (itx + dx, ity + dy);
                                    (nx as u32) < MAP_DIM as u32
                                        && (ny as u32) < MAP_DIM as u32
                                        && wf.farm_kind[ny as usize * MAP_DIM + nx as usize] != 0
                                };
                                let mut verge = 0.0_f32;
                                let mut wall_cast = 0.0_f32;
                                let vw = 0.21_f32;
                                if ly_t < -0.5 + vw && is_farm(0, -1) {
                                    let t = 1.0 - (ly_t + 0.5) / vw;
                                    verge = verge.max(t);
                                    wall_cast = wall_cast.max((1.0 - (ly_t + 0.5) / 0.095).clamp(0.0, 1.0));
                                }
                                if ly_t > 0.5 - vw && is_farm(0, 1) {
                                    verge = verge.max(1.0 - (0.5 - ly_t) / vw);
                                }
                                if lx_t < -0.5 + vw && is_farm(-1, 0) {
                                    let t = 1.0 - (lx_t + 0.5) / vw;
                                    verge = verge.max(t);
                                    wall_cast = wall_cast.max((1.0 - (lx_t + 0.5) / 0.095).clamp(0.0, 1.0));
                                }
                                if lx_t > 0.5 - vw && is_farm(1, 0) {
                                    verge = verge.max(1.0 - (0.5 - lx_t) / vw);
                                }
                                if verge > 0.0 {
                                    let ed = earth_detail();
                                    let sm = verge * verge * 0.48;
                                    let (vr, vg, vb) = if season == 3 {
                                        (174.0 + ed * 0.5, 178.0 + ed * 0.5, 180.0 + ed * 0.5)
                                    } else {
                                        (144.0 + ed * 0.65, 128.0 + ed * 0.55, 76.0 + ed * 0.4)
                                    };
                                    cr += (vr - cr) * sm;
                                    cg += (vg - cg) * sm;
                                    cb += (vb - cb) * sm;
                                }
                                if wall_cast > 0.0 {
                                    let sh = 1.0 - wall_cast * 0.22;
                                    cr *= sh;
                                    cg *= sh;
                                    cb *= sh;
                                }
                            }

                            // 4) Concept-matched Dry-Stone Walled Farmland Plots
                            if spec & SPEC_FARM != 0 {
                                let fk = wf.farm_kind[tidx];
                                let lx_t = tx - itx as f32;
                                let ly_t = ty - ity as f32;
                                let same = |dx: i32, dy: i32| -> bool {
                                    let (nx, ny) = (itx + dx, ity + dy);
                                    (nx as u32) < MAP_DIM as u32
                                        && (ny as u32) < MAP_DIM as u32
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
                                    if fk == 4 {
                                        // Active cattle pasture perimeter: trampled earth strip beneath the
                                        // 3D wooden post-and-rail fence (drawn at near zoom by `livestock`,
                                        // or crisp warm oak rail line directly at far zoom).
                                        let ed = earth_detail();
                                        if far {
                                            cr = 128.0 + ed * 0.4;
                                            cg = 94.0 + ed * 0.35;
                                            cb = 56.0 + ed * 0.25;
                                        } else if season == 3 {
                                            let tr = 186.0 + ed * 0.45;
                                            let tg = 184.0 + ed * 0.45;
                                            let tb = 180.0 + ed * 0.45;
                                            cr += (tr - cr) * 0.55;
                                            cg += (tg - cg) * 0.55;
                                            cb += (tb - cb) * 0.55;
                                        } else {
                                            let tr = 166.0 + ed * 0.65;
                                            let tg = 144.0 + ed * 0.55;
                                            let tb = 92.0 + ed * 0.40;
                                            cr += (tr - cr) * 0.58;
                                            cg += (tg - cg) * 0.58;
                                            cb += (tb - cb) * 0.58;
                                        }
                                    } else if fk == 5 {
                                        // Barren field edge: low dusty weathered earth verge & scattered dry stones
                                        let ed = earth_detail();
                                        let st_n = smooth_noise_raw(noise_lut, tx * 12.0, ty * 12.0, 29, 71);
                                        if season == 3 {
                                            cr = 176.0 + st_n * 22.0;
                                            cg = 174.0 + st_n * 22.0;
                                            cb = 168.0 + st_n * 22.0;
                                        } else {
                                            cr = 158.0 + ed * 0.45 + st_n * 18.0;
                                            cg = 134.0 + ed * 0.38 + st_n * 14.0;
                                            cb = 96.0 + ed * 0.30 + st_n * 10.0;
                                        }
                                    } else {
                                        let st_n = smooth_noise_raw(noise_lut, tx * 14.0, ty * 14.0, 31, 59);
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
                                    }
                                } else if inside {
                                    match fk {
                                        1 => {
                                            // Fallow resting field: rich dark brown tilled plow furrows
                                            let ed = earth_detail();
                                            let fphase = tx * 9.0;
                                            let tri = ((fphase - fast_floor(fphase) as f32) - 0.5).abs() * 2.0;
                                            let ridge = 0.82 + tri * 0.34;
                                            let (fr, fg, fb) = if season == 3 {
                                                (168.0 + ed * 0.45, 166.0 + ed * 0.45, 164.0 + ed * 0.45)
                                            } else {
                                                (132.0 + ed * 0.7, 94.0 + ed * 0.55, 58.0 + ed * 0.4)
                                            };
                                            cr = fr * ridge;
                                            cg = fg * ridge;
                                            cb = fb * ridge;
                                        }
                                        5 => {
                                            // Barren / Waste field: parched, sun-baked dried cracked dirt
                                            let ed = earth_detail();
                                            let patch = smooth_noise_raw(noise_lut, tx * 4.0, ty * 4.0, 17, 43);
                                            let dust = smooth_noise_raw(noise_lut, tx * 8.5, ty * 8.5, 53, 97);
                                            let c1 = smooth_noise_raw(noise_lut, tx * 9.0, ty * 9.0, 61, 89);
                                            let c2 = smooth_noise_raw(noise_lut, tx * 13.5 + 3.7, ty * 13.5 - 2.1, 103, 23);
                                            // Distinct organic dry-earth cracks across parched dusty soil
                                            let crack1 = (1.0 - ((c1 - 0.50).abs() * 11.0).clamp(0.0, 1.0)).powf(1.8);
                                            let crack2 = (1.0 - ((c2 - 0.50).abs() * 13.0).clamp(0.0, 1.0)).powf(1.8);
                                            let crack = (crack1 * 0.85 + crack2 * 0.60).clamp(0.0, 0.90);
                                            // Scattered pale dry clods & dust pebbles
                                            let peb_h = hash2(fast_floor(tx * 16.0), fast_floor(ty * 16.0), 77);
                                            let peb = if (peb_h & 15) == 0 { 22.0 } else if (peb_h & 31) == 1 { -18.0 } else { 0.0 };
                                            if season == 3 {
                                                cr = (196.0 + patch * 16.0 + ed * 0.3) * (1.0 - crack * 0.22);
                                                cg = (192.0 + patch * 15.0 + ed * 0.3) * (1.0 - crack * 0.22);
                                                cb = (184.0 + patch * 14.0 + ed * 0.25) * (1.0 - crack * 0.22);
                                            } else {
                                                // Pale sun-baked tan/ochre dried dirt (clearly drier & paler than dark tilled fallow)
                                                let base_r = 198.0 + patch * 22.0 + dust * 14.0 + ed * 0.45 + peb;
                                                let base_g = 172.0 + patch * 18.0 + dust * 12.0 + ed * 0.38 + peb * 0.85;
                                                let base_b = 128.0 + patch * 14.0 + dust * 8.0 + ed * 0.28 + peb * 0.65;
                                                let k = 1.0 - crack * 0.48;
                                                cr = (base_r * k).clamp(0.0, 255.0);
                                                cg = (base_g * k).clamp(0.0, 255.0);
                                                cb = (base_b * k).clamp(0.0, 255.0);
                                            }
                                        }
                                        6 => {
                                            // Being reclaimed: progressive transition from dried dirt -> freshly turned soil
                                            let ed = earth_detail();
                                            let prog = (f32::from(wf.farm_stage[tidx]) + 1.0) * 0.25;
                                            let fphase = tx * 8.5;
                                            let tri = ((fphase - fast_floor(fphase) as f32) - 0.5).abs() * 2.0;
                                            let ridge = 1.0 - prog * 0.16 + tri * prog * 0.30;
                                            if season == 3 {
                                                cr = (184.0 - prog * 16.0 + ed * 0.4) * ridge;
                                                cg = (180.0 - prog * 14.0 + ed * 0.4) * ridge;
                                                cb = (174.0 - prog * 10.0 + ed * 0.35) * ridge;
                                            } else {
                                                let dr = 186.0 + ed * 0.5;
                                                let dg = 156.0 + ed * 0.42;
                                                let db = 110.0 + ed * 0.32;
                                                let pr = 136.0 + ed * 0.68;
                                                let pg = 100.0 + ed * 0.55;
                                                let pb = 62.0 + ed * 0.40;
                                                cr = (dr + (pr - dr) * prog) * ridge;
                                                cg = (dg + (pg - dg) * prog) * ridge;
                                                cb = (db + (pb - db) * prog) * ridge;
                                            }
                                        }
                                        7 => {
                                            // Flooded field: dark wet mud with glistening shallow puddles
                                            let ed = earth_detail();
                                            let pud = smooth_noise_raw(noise_lut, tx * 6.5, ty * 6.5, 41, 83);
                                            let wet = ((pud - 0.46) * 4.5).clamp(0.0, 1.0);
                                            let mr = 104.0 + ed * 0.45;
                                            let mg = 86.0 + ed * 0.40;
                                            let mb = 64.0 + ed * 0.32;
                                            cr = mr * (1.0 - wet) + 74.0 * wet;
                                            cg = mg * (1.0 - wet) + 106.0 * wet;
                                            cb = mb * (1.0 - wet) + 128.0 * wet;
                                        }
                                        2 => {
                                            let wt = wheat_tex.sample_u8(wu, wv);
                                            let maturity = (f32::from(wf.farm_stage[tidx]) * 0.1).clamp(0.15, 1.0);
                                            let wphase = ty * 8.5;
                                            let tri = ((wphase - fast_floor(wphase) as f32) - 0.5).abs() * 2.0;
                                            let row_wave = 0.88 + tri * 0.16;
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
                                            // Pastures (farm_kind 3 & 4): lush sunlit wildflower meadow & grass!
                                            if season != 3 {
                                                let tuft = smooth_noise_raw(noise_lut, tx * 8.5, ty * 8.5, 13, 37);
                                                let blade = smooth_noise_raw(noise_lut, tx * 19.0, ty * 19.0, 41, 67);
                                                cr = (92.0 + dapple * 22.0 + tuft * 20.0 + blade * 10.0 + gd0 * 0.62).clamp(0.0, 255.0);
                                                cg = (140.0 + dapple * 26.0 + tuft * 24.0 + blade * 12.0 + gd1 * 0.72).clamp(0.0, 255.0);
                                                cb = (48.0 + dapple * 10.0 + tuft * 8.0 + gd2 * 0.45).clamp(0.0, 255.0);

                                                // Abundant natural English wildflowers (buttercups, daisies, clover, bluebells)
                                                // Two layered blossom scales so clusters read clearly at normal campaign zoom!
                                                for &(cell_scale, rad2, seed, density) in &[
                                                    (if far { 7.5f32 } else { 10.5f32 }, if far { 0.22f32 } else { 0.17f32 }, 193u32, 5u32),
                                                    (if far { 11.0f32 } else { 15.5f32 }, if far { 0.20f32 } else { 0.15f32 }, 317u32, 4u32),
                                                ] {
                                                    let fx_c = tx * cell_scale;
                                                    let fy_c = ty * cell_scale;
                                                    let cx_i = fast_floor(fx_c);
                                                    let cy_i = fast_floor(fy_c);
                                                    let fh = hash2(cx_i, cy_i, seed);
                                                    if (fh & 7) < density {
                                                        let ox = 0.22 + ((fh >> 4) & 15) as f32 * (0.56 / 15.0);
                                                        let oy = 0.22 + ((fh >> 8) & 15) as f32 * (0.56 / 15.0);
                                                        let dx = (fx_c - cx_i as f32) - ox;
                                                        let dy = (fy_c - cy_i as f32) - oy;
                                                        let d2 = dx * dx + dy * dy;
                                                        if d2 < rad2 {
                                                            let bloom = (1.0 - d2 / rad2).sqrt().clamp(0.0, 1.0);
                                                            let strength = (bloom * 0.96).clamp(0.0, 0.96);
                                                            let (fr, fg, fb) = match (fh >> 12) & 7 {
                                                                0 | 1 | 2 => (252.0, 222.0, 58.0),  // Golden buttercup
                                                                3 | 4 => (252.0, 250.0, 232.0),     // Crisp white oxeye daisy
                                                                5 | 6 => (238.0, 128.0, 178.0),     // Rose-pink meadow clover
                                                                _ => (116.0, 168.0, 246.0),         // Cornflower blue
                                                            };
                                                            cr = cr * (1.0 - strength) + fr * strength;
                                                            cg = cg * (1.0 - strength) + fg * strength;
                                                            cb = cb * (1.0 - strength) + fb * strength;
                                                        } else if d2 < rad2 * 2.1 {
                                                            // Soft deeper grass foliage collar framing each blossom
                                                            cr *= 0.92;
                                                            cg *= 0.95;
                                                            cb *= 0.90;
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    let in_wall_shadow = (w_n && ly_t < -0.5 + wall_th + 0.045)
                                        || (w_w && lx_t < -0.5 + wall_th + 0.045);
                                    if in_wall_shadow {
                                        cr *= 0.84;
                                        cg *= 0.84;
                                        cb *= 0.84;
                                    }
                                }
                            }

                            // 5) Subtle, understated dashed cartographic county border
                            if spec & SPEC_BORDER != 0 {
                                let lx_t = tx - itx as f32;
                                let ly_t = ty - ity as f32;
                                let bth = if far { 0.095 } else { 0.032 };
                                let near_edge = ly_t < -0.5 + bth
                                    || ly_t > 0.5 - bth
                                    || lx_t < -0.5 + bth
                                    || lx_t > 0.5 - bth;
                                if near_edge {
                                    let my_c = map.county[tidx];
                                    let diff_c = |dx: i32, dy: i32| -> bool {
                                        let (nx, ny) = (itx + dx, ity + dy);
                                        if (nx as u32) < MAP_DIM as u32 && (ny as u32) < MAP_DIM as u32 {
                                            let oc = map.county[ny as usize * MAP_DIM + nx as usize];
                                            oc != 0 && oc != my_c
                                        } else {
                                            false
                                        }
                                    };
                                    let (on_h, on_v) = (
                                        (ly_t < -0.5 + bth && diff_c(0, -1)) || (ly_t > 0.5 - bth && diff_c(0, 1)),
                                        (lx_t < -0.5 + bth && diff_c(-1, 0)) || (lx_t > 0.5 - bth && diff_c(1, 0)),
                                    );
                                    if on_h || on_v {
                                        let along = (if on_h { tx } else { ty }) * 3.5;
                                        let dash = far || ((along - fast_floor(along) as f32) < 0.62);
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
                        }

                        [cr, cg, cb]
                    };

                    if max_fog > 0.02 {
                        let fg_v = s00.fog * w00 + s10.fog * w10 + s01.fog * w01 + s11.fog * w11;
                        if fg_v > 0.02 {
                            let k = (fg_v * 1.15).clamp(0.0, 0.94);
                            r = r * (1.0 - k) + 22.0 * k;
                            g = g * (1.0 - k) + 20.0 * k;
                            b = b * (1.0 - k) + 18.0 * k;
                        }
                    }

                    let di = (row_off + sx) * 4;
                    data[di] = r.clamp(0.0, 255.0) as u8;
                    data[di + 1] = g.clamp(0.0, 255.0) as u8;
                    data[di + 2] = b.clamp(0.0, 255.0) as u8;
                    data[di + 3] = 255;
                }
            }
        }
    }

    // PASS 2 (per-band):
    // 2a) Project ALL silhouette cast shadows + ground contact AO onto the terrain first
    //     (so neighboring buildings/trees in a cluster never cast dark shadows ON TOP of
    //     adjacent rooftops — all shadows sit naturally on the ground plane!).
    let band_h = ((ly1 - ly0) * SCALE) as i32;
    let y_off = band_py0 as i32;
    let clip_i32 = ((lx0 * SCALE) as i32, y_off, (lx1 * SCALE) as i32, y_off + band_h);
    let band_y0_f = y_off as f32;
    let band_y1_f = (y_off + band_h) as f32;

    let atlas_info = |atlas: PropAtlas| -> (&'static RawImage, usize) {
        match atlas {
            PropAtlas::Forest => (art_pack::prop_camp_forest(), 256),
            PropAtlas::Mountains => (art_pack::prop_camp_mountains(), 320),
            PropAtlas::Towns => (art_pack::prop_camp_towns(), 256),
            PropAtlas::Livestock => (art_pack::prop_camp_livestock(), 256),
            PropAtlas::Castles => (art_pack::prop_castles(), 256),
            PropAtlas::CastleKeep => (art_pack::prop_castle_keep(), 256),
            PropAtlas::CastlesBuilding => (art_pack::prop_castles_building(), 256),
            PropAtlas::CastlesDamaged => (art_pack::prop_castles_damaged(), 256),
            PropAtlas::WorldProps => (art_pack::prop_world_props(), 256),
        }
    };

    for prop in props {
        if prop.shadow.alpha == 0 && prop.shadow.contact_alpha == 0 {
            continue;
        }
        let (_, sy0, _, sy1) = prop.shadow.bounds(prop.cx, prop.foot_y, prop.w, prop.h);
        if sy1 < band_y0_f || sy0 > band_y1_f {
            continue;
        }
        let (img, cell_w) = atlas_info(prop.atlas);
        art_pack::stamp_atlas_shadow_band_rgba(
            data,
            pw,
            y_off,
            band_h,
            img,
            prop.cell * cell_w,
            cell_w,
            prop.cx,
            prop.foot_y,
            prop.w,
            prop.h,
            prop.flip_x,
            prop.shadow,
            clip_i32,
            true,
        );
    }

    let winter = season == 3;
    for seg in fences {
        let sy0 = seg.ay.min(seg.by) - 4.0;
        let sy1 = seg.ay.max(seg.by) + 3.0;
        if sy1 < band_y0_f || sy0 > band_y1_f {
            continue;
        }
        draw_fence_shadow_band(data, pw, y_off, band_h, *seg, winter, clip_i32);
    }

    // 2b) Stamp all painted isometric props AND wooden pasture fences in strict
    //     back-to-front painter's order so buildings cleanly occlude fences behind them!
    for &(_, item) in items {
        match item {
            ScapeItem::Prop(i) => {
                let prop = &props[i];
                let py0 = prop.foot_y - prop.h;
                let py1 = prop.foot_y;
                if py1 < band_y0_f || py0 > band_y1_f {
                    continue;
                }
                let (img, cell_w) = atlas_info(prop.atlas);
                art_pack::stamp_atlas_cell_band_rgba(
                    data,
                    pw,
                    y_off,
                    band_h,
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
                    clip_i32,
                );
            }
            ScapeItem::Fence(i) => {
                let seg = fences[i];
                let py0 = seg.ay.min(seg.by) - 16.0;
                let py1 = seg.ay.max(seg.by) + 2.0;
                if py1 < band_y0_f || py0 > band_y1_f {
                    continue;
                }
                draw_fence_body_band(data, pw, y_off, band_h, seg, winter, clip_i32);
            }
        }
    }
}

#[inline(always)]
fn blend_band_px(
    data: &mut [u8],
    pw: usize,
    y_off: i32,
    band_h: i32,
    x: i32,
    y: i32,
    rgb: [u8; 3],
    a: u8,
    clip: (i32, i32, i32, i32),
) {
    if a == 0 || x < clip.0 || x >= clip.2 || y < clip.1 || y >= clip.3 {
        return;
    }
    let ly = y - y_off;
    if ly < 0 || ly >= band_h {
        return;
    }
    let di = (ly as usize * pw + x as usize) * 4;
    if a == 255 {
        data[di] = rgb[0];
        data[di + 1] = rgb[1];
        data[di + 2] = rgb[2];
        data[di + 3] = 255;
    } else {
        let sa = u16::from(a);
        let inv = 255 - sa;
        data[di] = ((u16::from(rgb[0]) * sa + u16::from(data[di]) * inv + 127) / 255) as u8;
        data[di + 1] = ((u16::from(rgb[1]) * sa + u16::from(data[di + 1]) * inv + 127) / 255) as u8;
        data[di + 2] = ((u16::from(rgb[2]) * sa + u16::from(data[di + 2]) * inv + 127) / 255) as u8;
        data[di + 3] = 255;
    }
}

fn draw_fence_shadow_band(
    data: &mut [u8],
    pw: usize,
    y_off: i32,
    band_h: i32,
    seg: FenceSegPx,
    winter: bool,
    clip: (i32, i32, i32, i32),
) {
    let shadow_rgb = if winter { [54, 76, 110] } else { [24, 30, 16] };
    let len = (seg.bx - seg.ax).hypot(seg.by - seg.ay);
    let steps = len.ceil().max(1.0) as i32;
    for st in 0..=steps {
        let t = st as f32 / steps as f32;
        let gx = (seg.ax + (seg.bx - seg.ax) * t).round() as i32;
        let gy = (seg.ay + (seg.by - seg.ay) * t).round() as i32;
        blend_band_px(data, pw, y_off, band_h, gx + 3, gy - 1, shadow_rgb, 64, clip);
        blend_band_px(data, pw, y_off, band_h, gx + 4, gy - 1, shadow_rgb, 56, clip);
        blend_band_px(data, pw, y_off, band_h, gx + 5, gy - 2, shadow_rgb, 46, clip);
        blend_band_px(data, pw, y_off, band_h, gx + 6, gy - 2, shadow_rgb, 36, clip);
    }
    for &t in &[0.0_f32, 0.5, 1.0] {
        let px = (seg.ax + (seg.bx - seg.ax) * t).round() as i32;
        let py = (seg.ay + (seg.by - seg.ay) * t).round() as i32;
        for sh in 1..=7 {
            let sy = py - (sh * 2) / 5;
            let a = (76 - sh * 7).max(18) as u8;
            blend_band_px(data, pw, y_off, band_h, px + sh + 1, sy, shadow_rgb, a, clip);
            blend_band_px(data, pw, y_off, band_h, px + sh + 1, sy + 1, shadow_rgb, a / 2, clip);
        }
        blend_band_px(data, pw, y_off, band_h, px - 1, py + 1, shadow_rgb, 90, clip);
        blend_band_px(data, pw, y_off, band_h, px, py + 1, shadow_rgb, 110, clip);
        blend_band_px(data, pw, y_off, band_h, px + 1, py + 1, shadow_rgb, 90, clip);
    }
}

fn draw_fence_body_band(
    data: &mut [u8],
    pw: usize,
    y_off: i32,
    band_h: i32,
    seg: FenceSegPx,
    winter: bool,
    clip: (i32, i32, i32, i32),
) {
    let rail_top = if winter { [214, 222, 232] } else { [178, 134, 84] };
    let rail_mid = [132, 92, 52];
    let rail_dark = [66, 44, 24];
    let post_lit = [164, 118, 70];
    let post_mid = [118, 80, 44];
    let post_shd = [58, 38, 20];
    let post_cap = if winter { [230, 238, 246] } else { [196, 152, 98] };

    let len = (seg.bx - seg.ax).hypot(seg.by - seg.ay);
    let steps = len.ceil().max(1.0) as i32;

    for rail_h in [5i32, 10i32] {
        for st in 0..=steps {
            let t = st as f32 / steps as f32;
            let x = (seg.ax + (seg.bx - seg.ax) * t).round() as i32;
            let y = (seg.ay + (seg.by - seg.ay) * t).round() as i32 - rail_h;
            blend_band_px(data, pw, y_off, band_h, x, y - 1, rail_top, 235, clip);
            blend_band_px(data, pw, y_off, band_h, x, y, rail_mid, 255, clip);
            blend_band_px(data, pw, y_off, band_h, x, y + 1, rail_dark, 225, clip);
        }
    }

    for &t in &[0.0_f32, 0.5, 1.0] {
        let px = (seg.ax + (seg.bx - seg.ax) * t).round() as i32;
        let py = (seg.ay + (seg.by - seg.ay) * t).round() as i32;
        for dy in 0..14 {
            let y = py - dy;
            blend_band_px(data, pw, y_off, band_h, px - 2, y, post_shd, 200, clip);
            blend_band_px(data, pw, y_off, band_h, px - 1, y, post_lit, 255, clip);
            blend_band_px(data, pw, y_off, band_h, px, y, post_mid, 255, clip);
            blend_band_px(data, pw, y_off, band_h, px + 1, y, post_shd, 245, clip);
        }
        blend_band_px(data, pw, y_off, band_h, px - 1, py - 14, post_cap, 255, clip);
        blend_band_px(data, pw, y_off, band_h, px, py - 14, post_cap, 240, clip);
        blend_band_px(data, pw, y_off, band_h, px + 1, py - 14, post_mid, 210, clip);
    }
}
