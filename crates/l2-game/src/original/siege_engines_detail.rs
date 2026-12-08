//! High-resolution 3x top-down orthographic photorealistic medieval siege engines.
//!
//! Every engine is rendered per-pixel in local rotated coordinates using real world-space NW->SE
//! directional 3D normal-mapped lighting and our embedded high-resolution painterly material
//! textures (`ui_oak`, `rock`, `ui_stone`, `earth`, `ui_parchment`) — zero flat cartoon vector
//! fills and zero thick black cartoon outlines:
//! - Catapult: Beveled weathered oak torsion carriage with grain-aligned timbers, iron-bound
//!   wheels, 3D helical braided hemp torsion skein, forged iron brackets & winch, tapered oak arm,
//!   and sphere-normal-mapped granite boulder.
//! - Siege Tower: Strict top-down pitched weathered grey-blue slate-shingle roof with per-shingle
//!   normal shading & overlap shadows, heavy oak ridge beam, 6 iron-rimmed wheels, rear ladder,
//!   forged iron chains, and hinged plank assault draw-ramp.
//! - Battering Ram: Pitched timber testudo draped in organically stitched mottled fireproof oxhides
//!   with stretched roof-rib contours, 4 wheels, peeled oak ram log, and chamfered forged-iron
//!   pointed ram head.
//! - Boiling Oil: Heavy hammered dark cast-iron cauldron with 3D torus rim speculars, forged iron
//!   handles & hearth tripod, filled with realistic dark viscous simmering pitch/oil swirling with
//!   warm amber-orange convection glints (tilting to pour blazing oil when triggered).

use std::cell::RefCell;

use l2_sim::{runner::Fighter, Motion, Troop};
use l2_view::{Canvas, Clip, detail::SCALE, figures::{Colour, Pose}, scene::FIELD_CLIP};
use tiny_skia::Pixmap;

use super::art_pack;

const W: usize = 84;
const H: usize = 84;
const PW: usize = W * SCALE;
const PH: usize = H * SCALE;
const CACHE: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq)]
struct EngineKey {
    kind: u8,
    team: Colour,
    facing: u8,
    motion: u8,
    step: u8,
}

struct Entry {
    key: EngineKey,
    pic: Pixmap,
}

thread_local! {
    static ENGINE_ATLAS: RefCell<[Option<Entry>; CACHE]> = const { RefCell::new([const { None }; CACHE]) };
}

/// Muted historical heraldic textile dyes (never neon cartoon primaries).
const LIVERY: [[f32; 3]; 6] = [
    [206.0, 200.0, 184.0], // White / Ivory
    [164.0, 44.0, 38.0],   // Crimson
    [186.0, 146.0, 46.0],  // Ochre Gold
    [68.0, 74.0, 82.0],    // Iron / Charcoal
    [122.0, 58.0, 140.0],  // Imperial Purple
    [48.0, 88.0, 162.0],   // Royal Blue
];

pub(crate) fn draw_siege_engine(
    canvas: &mut Canvas,
    fighter: &Fighter,
    team: Colour,
    pose: Pose,
    tick: u32,
    (x, y): (i32, i32),
) {
    if !canvas.has_detail() {
        return;
    }
    let kind = match fighter.troop {
        Troop::Catapults => 0,
        Troop::SiegeTowers => 1,
        Troop::BatteringRams => 2,
        Troop::Oil => 3,
        _ => return,
    };

    let (motion, step) = match fighter.anim {
        Motion::Walking => (1u8, ((pose.phase / 3) % 8) as u8),
        Motion::Attacking | Motion::Shooting => {
            // Drive siege engine operating cycles directly from `tick` (offset per engine index)
            // because `BattleRunner::siege_pose` only advances `phase` for Boiling Oil — previously
            // freezing Battering Rams and Catapults on frame 0 after their very first hit!
            let s = match kind {
                0 => {
                    let t = tick.wrapping_add(pose.index as u32 * 11) % 42;
                    match t {
                        0..=6 => 0,
                        7..=13 => 1,
                        14..=19 => 2,
                        20..=26 => 3,
                        27..=33 => 4,
                        _ => 5,
                    }
                }
                2 => {
                    let t = tick.wrapping_add(pose.index as u32 * 7) % 36;
                    match t {
                        0..=5 => 0,
                        6..=11 => 1,
                        12..=16 => 2,
                        17..=22 => 3,
                        23..=29 => 4,
                        _ => 5,
                    }
                }
                1 => ((tick.wrapping_add(pose.index as u32 * 5) / 6) % 6) as u8,
                _ => ((pose.swing as u32 / 5) % 6) as u8,
            };
            (3, s)
        }
        Motion::Dying => (5, (pose.corpse / 4).min(5) as u8),
        _ => {
            let idle = ((tick / 12 + pose.index as u32) % 4) as u8;
            (0, idle)
        }
    };

    let key = EngineKey {
        kind,
        team,
        facing: fighter.facing & 7,
        motion,
        step,
    };

    draw_engine_cached(canvas, key, x - 26, y - 34, FIELD_CLIP);
}

#[cfg(test)]
pub(crate) fn render_engine_preview(
    troop: Troop,
    team: Colour,
    facing: u8,
    motion: u8,
    step: u8,
) -> Pixmap {
    let kind = match troop {
        Troop::Catapults => 0,
        Troop::SiegeTowers => 1,
        Troop::BatteringRams => 2,
        _ => 3,
    };
    let mut pic = Pixmap::new(PW as u32, PH as u32).unwrap();
    paint_engine(&mut pic, EngineKey { kind, team, facing: facing & 7, motion, step });
    pic
}

fn draw_engine_cached(canvas: &mut Canvas, key: EngineKey, ox: i32, oy: i32, clip: Clip) {
    let slot = (key.kind as usize * 1021
        ^ key.team as usize * 6791
        ^ key.facing as usize * 53
        ^ key.motion as usize * 389
        ^ key.step as usize * 131)
        & (CACHE - 1);
    ENGINE_ATLAS.with_borrow_mut(|atlas| {
        let entry = &mut atlas[slot];
        if let Some(prior) = entry {
            if prior.key != key {
                prior.pic.data_mut().fill(0);
                paint_engine(&mut prior.pic, key);
                prior.key = key;
            }
        } else {
            let mut pic = Pixmap::new(PW as u32, PH as u32).unwrap();
            paint_engine(&mut pic, key);
            *entry = Some(Entry { key, pic });
        }
        canvas.blit_detail(entry.as_ref().unwrap().pic.data(), PW, ox, oy, clip);
    });
}

// ---------------------------------------------------------------------------
// Core per-pixel 3D shading & painterly material primitives
// ---------------------------------------------------------------------------

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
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
fn vnoise(x: f32, y: f32, seed: u32) -> f32 {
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
    vnoise(x, y, seed) * 0.65 + vnoise(x * 2.17 + 5.1, y * 2.17 - 3.7, seed + 23) * 0.35
}

#[inline]
fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

#[inline]
fn over(dst: [f32; 4], src_rgb: [f32; 3], src_a: f32) -> [f32; 4] {
    let a = src_a.clamp(0.0, 1.0);
    if a <= 0.001 {
        return dst;
    }
    let out_a = a + dst[3] * (1.0 - a);
    if out_a <= 0.001 {
        return [0.0; 4];
    }
    let inv = (1.0 - a) * dst[3];
    [
        (src_rgb[0] * a + dst[0] * inv) / out_a,
        (src_rgb[1] * a + dst[1] * inv) / out_a,
        (src_rgb[2] * a + dst[2] * inv) / out_a,
        out_a,
    ]
}

/// World-space directional sunlight vector (NW -> SE overhead) rotated into engine local space.
#[derive(Clone, Copy)]
struct LocalLight {
    lx: f32,
    ly: f32,
    lz: f32,
}

impl LocalLight {
    fn from_facing(facing: u8) -> Self {
        let rad = (facing & 7) as f32 * std::f32::consts::FRAC_PI_4;
        let (s, c) = rad.sin_cos();
        // World light comes from NW: (-0.58, -0.58, 0.57)
        let wx = -0.58f32;
        let wy = -0.58f32;
        Self {
            lx: wx * c + wy * s,
            ly: -wx * s + wy * c,
            lz: 0.57,
        }
    }

    #[inline]
    fn shade(&self, nx: f32, ny: f32, nz: f32, spec_pow: f32, spec_str: f32) -> (f32, f32) {
        let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt().max(0.001);
        let (nx, ny, nz) = (nx * inv, ny * inv, nz * inv);
        let ndl = (nx * self.lx + ny * self.ly + nz * self.lz).clamp(-0.4, 1.0);
        // Warm sun + cool ambient hemisphere fill
        let diff = 0.44 + 0.72 * (ndl * 0.5 + 0.5).powf(1.1);
        // Half-vector with top-down view (0, 0, 1)
        let hx = self.lx;
        let hy = self.ly;
        let hz = self.lz + 1.0;
        let hinv = 1.0 / (hx * hx + hy * hy + hz * hz).sqrt();
        let ndh = (nx * hx * hinv + ny * hy * hinv + nz * hz * hinv).max(0.0);
        let spec = ndh.powf(spec_pow) * spec_str;
        (diff, spec)
    }
}

/// Sample authentic weathered oak timber grain aligned with the beam (`horiz`: grain runs along X).
#[inline]
fn sample_oak(u: f32, v: f32, horiz: bool, tone: f32, seed: i32) -> [f32; 3] {
    let oak = art_pack::ui_oak();
    let (gu, gv) = if horiz { (u * 3.8, v * 5.2) } else { (v * 3.8, u * 5.2) };
    let t = oak.sample_u8(gu as i32 + seed * 29, gv as i32 + seed * 17);
    let fiber = 0.90 + 0.16 * vnoise(gu * 0.12 + seed as f32, gv * 0.65, 311);
    let l = (f32::from(t[0]) * 0.48 + f32::from(t[1]) * 0.36 + f32::from(t[2]) * 0.16) / 112.0;
    let k = tone * fiber * (0.68 + 0.36 * l);
    [138.0 * k, 96.0 * k, 56.0 * k]
}

/// Sample realistic hammered pitted wrought/cast iron.
#[inline]
fn sample_iron(u: f32, v: f32, nx: f32, ny: f32, nz: f32, lt: LocalLight, bright: f32) -> [f32; 3] {
    let rk = art_pack::rock().sample_u8((u * 4.5) as i32 + 17, (v * 4.5) as i32 + 43);
    let pit = (f32::from(rk[0]) * 0.5 + f32::from(rk[1]) * 0.5) / 135.0;
    let micro = (vnoise(u * 1.4, v * 1.4, 521) - 0.5) * 0.18;
    let (diff, spec) = lt.shade(nx + micro, ny - micro, nz, 18.0, 0.55 * bright);
    let base = (44.0 + 34.0 * bright) * (0.76 + 0.28 * pit) * diff;
    let sp = spec * 190.0;
    [
        (base * 0.96 + sp * 0.98).clamp(12.0, 238.0),
        (base * 0.99 + sp * 1.00).clamp(12.0, 240.0),
        (base * 1.06 + sp * 1.04).clamp(14.0, 246.0),
    ]
}

/// Draw a 3D chamfered weathered oak timber beam in local `(x, y)` coordinates.
#[inline]
#[allow(clippy::too_many_arguments)]
fn eval_beam(
    x: f32,
    y: f32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    horiz: bool,
    tone: f32,
    seed: i32,
    lt: LocalLight,
) -> Option<([f32; 3], f32)> {
    let dx = (x0 - x).max(0.0).max(x - x1);
    let dy = (y0 - y).max(0.0).max(y - y1);
    let dist_out = (dx * dx + dy * dy).sqrt();
    if dist_out > 0.75 {
        return None;
    }
    let alpha = smoothstep(0.75, 0.0, dist_out);
    // Smooth 3D edge bevel normal
    let bev = 1.45f32;
    let dl = (x - x0).max(0.0);
    let dr = (x1 - x).max(0.0);
    let dt = (y - y0).max(0.0);
    let db = (y1 - y).max(0.0);
    let nx = if dl < bev { -(1.0 - dl / bev) * 0.65 } else if dr < bev { (1.0 - dr / bev) * 0.65 } else { 0.0 };
    let ny = if dt < bev { -(1.0 - dt / bev) * 0.65 } else if db < bev { (1.0 - db / bev) * 0.65 } else { 0.0 };
    let (diff, spec) = lt.shade(nx, ny, 0.85, 10.0, 0.08);
    let mut rgb = sample_oak(x, y, horiz, tone, seed);
    rgb[0] = (rgb[0] * diff + spec * 45.0).clamp(14.0, 232.0);
    rgb[1] = (rgb[1] * diff + spec * 38.0).clamp(10.0, 206.0);
    rgb[2] = (rgb[2] * diff + spec * 28.0).clamp(8.0, 172.0);
    Some((rgb, alpha))
}

/// Draw a 3D iron-rimmed heavy wooden siege wheel in local `(x, y)` space.
#[inline]
#[allow(clippy::too_many_arguments)]
fn eval_wheel(
    x: f32,
    y: f32,
    wx: f32,
    wy: f32,
    hw: f32,
    hh: f32,
    spin: f32,
    lt: LocalLight,
) -> Option<([f32; 3], f32)> {
    let lx = x - wx;
    let ly = y - wy;
    let dx = (lx.abs() - hw).max(0.0);
    let dy = (ly.abs() - hh).max(0.0);
    let d_out = (dx * dx + dy * dy).sqrt();
    if d_out > 0.65 {
        return None;
    }
    let a = smoothstep(0.65, 0.0, d_out);
    // Cylindrical curvature along wheel tread (Y) and beveled tire edge (X)
    let ny = (ly / hh.max(1.0)).clamp(-1.0, 1.0) * 0.72;
    let nx = (lx / hw.max(1.0)).clamp(-1.0, 1.0) * 0.42;
    let nz = (1.0 - ny * ny * 0.65).max(0.25).sqrt();
    let is_tire = lx.abs() > hw * 0.62;
    let cleat_pos = ((ly / hh) * 0.5 + 0.5 + spin).rem_euclid(0.34);
    let is_cleat = cleat_pos < 0.075;
    let rgb = if is_tire || is_cleat {
        sample_iron(x, y, nx, ny, nz, lt, if is_cleat { 0.95 } else { 0.55 })
    } else {
        let (diff, _) = lt.shade(nx, ny, nz, 8.0, 0.04);
        let o = sample_oak(x, y, false, 0.92, (wx * 3.0 + wy) as i32);
        [o[0] * diff, o[1] * diff, o[2] * diff]
    };
    Some((rgb, a))
}

/// Evaluate a forged iron link chain between `(x0, y0)` and `(x1, y1)`.
#[inline]
fn eval_chain(
    x: f32,
    y: f32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    lt: LocalLight,
) -> Option<([f32; 3], f32)> {
    let vx = x1 - x0;
    let vy = y1 - y0;
    let len = (vx * vx + vy * vy).sqrt().max(0.01);
    let t = (((x - x0) * vx + (y - y0) * vy) / (len * len)).clamp(0.0, 1.0);
    let px = x0 + vx * t;
    let py = y0 + vy * t;
    let d = ((x - px).powi(2) + (y - py).powi(2)).sqrt();
    if d > 1.45 {
        return None;
    }
    let link_phase = (t * len * 0.55).fract();
    let link_w = 0.85 + 0.45 * (link_phase * std::f32::consts::TAU).sin().abs();
    if d > link_w + 0.35 {
        return None;
    }
    let a = smoothstep(link_w + 0.35, link_w - 0.15, d);
    let nx = (x - px) / link_w.max(0.4);
    let ny = (y - py) / link_w.max(0.4);
    let bright = if link_phase < 0.5 { 1.05 } else { 0.65 };
    Some((sample_iron(x, y, nx, ny, 0.75, lt, bright), a))
}

/// Render an engine into `p` by iterating physical pixels, computing world-space NW->SE soft
/// shadow, rotating into engine local logical coordinates `(lx, ly)`, and evaluating `eval(lx, ly)`.
fn render_engine_pixels<F>(p: &mut Pixmap, cx: f32, cy: f32, deg: f32, shadow_rx: f32, shadow_ry: f32, eval: F)
where
    F: Fn(f32, f32) -> [f32; 4],
{
    let rad = deg.to_radians();
    let (s, c) = rad.sin_cos();
    let inv_scale = 1.0 / SCALE as f32;
    let data = p.data_mut();

    for py in 0..PH {
        let wy = (py as f32 + 0.5) * inv_scale - cy;
        let row = py * PW;
        for px in 0..PW {
            let wx = (px as f32 + 0.5) * inv_scale - cx;
            // Soft elliptical NW->SE ground contact shadow beneath engine
            let sdx = (wx - 5.2) / shadow_rx;
            let sdy = (wy - 5.2) / shadow_ry;
            let sd = (sdx * sdx + sdy * sdy).sqrt();
            let mut out = if sd < 1.0 {
                let sa = (1.0 - smoothstep(0.38, 1.0, sd)) * 0.48;
                [14.0, 16.0, 14.0, sa]
            } else {
                [0.0; 4]
            };

            // Inverse-rotate world offset into engine local space (facing UP = -Y)
            let lx = wx * c + wy * s;
            let ly = -wx * s + wy * c;
            let fg = eval(lx, ly);
            if fg[3] > 0.001 {
                out = over(out, [fg[0], fg[1], fg[2]], fg[3]);
            }

            if out[3] > 0.004 {
                let a = out[3].clamp(0.0, 1.0);
                let idx = (row + px) * 4;
                // tiny-skia Pixmap stores premultiplied RGBA
                data[idx] = (out[0].clamp(0.0, 255.0) * a) as u8;
                data[idx + 1] = (out[1].clamp(0.0, 255.0) * a) as u8;
                data[idx + 2] = (out[2].clamp(0.0, 255.0) * a) as u8;
                data[idx + 3] = (a * 255.0) as u8;
            }
        }
    }
}

/// Bilinear sample of a straight-RGBA embedded sprite (`u, v` in `0.0..=1.0`), returning
/// `[r, g, b, a]` where `r,g,b in 0..255` and `a in 0..1`.
#[inline]
fn sample_raw_sprite(img: &art_pack::RawImage, u: f32, v: f32) -> [f32; 4] {
    if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
        return [0.0; 4];
    }
    let fx = u * (img.width - 1) as f32;
    let fy = v * (img.height - 1) as f32;
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(img.width - 1);
    let y1 = (y0 + 1).min(img.height - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let at = |x: usize, y: usize| -> [f32; 4] {
        let i = (y * img.width + x) * 4;
        let a = f32::from(img.rgba[i + 3]) * (1.0 / 255.0);
        // Interpolate in premultiplied RGB so transparent edge pixels never bleed dark halos!
        [
            f32::from(img.rgba[i]) * a,
            f32::from(img.rgba[i + 1]) * a,
            f32::from(img.rgba[i + 2]) * a,
            a,
        ]
    };
    let a = at(x0, y0);
    let b = at(x1, y0);
    let c = at(x0, y1);
    let d = at(x1, y1);
    let mut pm = [0.0f32; 4];
    for ch in 0..4 {
        let top = a[ch] + (b[ch] - a[ch]) * tx;
        let bot = c[ch] + (d[ch] - c[ch]) * tx;
        pm[ch] = top + (bot - top) * ty;
    }
    if pm[3] <= 0.004 {
        return [0.0; 4];
    }
    let inv = 1.0 / pm[3];
    [
        (pm[0] * inv).clamp(0.0, 255.0),
        (pm[1] * inv).clamp(0.0, 255.0),
        (pm[2] * inv).clamp(0.0, 255.0),
        pm[3].clamp(0.0, 1.0),
    ]
}

/// Render a photorealistic embedded top-down siege engine sprite (`catapult`, `ram`, or `tower`)
/// with exact rotated silhouette NW->SE cast shadow, subtle weathered team heraldic pennant,
/// and live walking/recoil/ramming motion!
#[allow(clippy::too_many_arguments)]
fn paint_photo_siege_sprite(
    p: &mut Pixmap,
    img: &art_pack::RawImage,
    cx: f32,
    cy: f32,
    deg: f32,
    span_px: f32,
    local_dx: f32,
    local_dy: f32,
    liv: [f32; 3],
    pennant_pos: (f32, f32),
    dust_burst: Option<(f32, f32, f32)>,
) {
    let rad = deg.to_radians();
    let (s, c) = rad.sin_cos();
    let inv_scale = 1.0 / SCALE as f32;
    let inv_span = 1.0 / span_px;
    let data = p.data_mut();

    for py in 0..PH {
        let wy = (py as f32 + 0.5) * inv_scale - cy;
        let row = py * PW;
        for px in 0..PW {
            let wx = (px as f32 + 0.5) * inv_scale - cx;

            // 1. Pixel-exact silhouette cast shadow offset SE (+4.5, +4.8) in world space
            let swx = wx - 4.5;
            let swy = wy - 4.8;
            let slx = swx * c + swy * s - local_dx;
            let sly = -swx * s + swy * c - local_dy;
            let su = slx * inv_span + 0.5;
            let sv = sly * inv_span + 0.5;
            let sh_a = sample_raw_sprite(img, su, sv)[3];
            let mut out = if sh_a > 0.02 {
                [14.0, 16.0, 14.0, (sh_a * 0.44).clamp(0.0, 0.46)]
            } else {
                [0.0; 4]
            };

            // 2. Inverse-rotate world offset into local sprite space (facing UP = -Y)
            let lx = wx * c + wy * s - local_dx;
            let ly = -wx * s + wy * c - local_dy;
            let u = lx * inv_span + 0.5;
            let v = ly * inv_span + 0.5;
            let fg = sample_raw_sprite(img, u, v);
            if fg[3] > 0.004 {
                out = over(out, [fg[0], fg[1], fg[2]], fg[3]);
            }

            // 3. Small weathered medieval team pennant ribbon on engine corner for clear side ID
            let pdx = lx - pennant_pos.0;
            let pdy = ly - pennant_pos.1;
            if (0.0..=9.5).contains(&pdx) && (-3.0..=3.2).contains(&pdy) {
                let pu = pdx / 9.5;
                let wave = (pu * 5.2).sin() * 0.8 * pu;
                let half_h = 2.4 * (1.0 - pu * 0.55);
                let dv = (pdy - wave).abs();
                if dv <= half_h {
                    let cloth = 0.78 + 0.24 * (pu * 6.0).cos();
                    let a = smoothstep(half_h, half_h - 0.55, dv) * 0.92;
                    let col = [
                        (liv[0] * cloth).clamp(16.0, 238.0),
                        (liv[1] * cloth).clamp(16.0, 238.0),
                        (liv[2] * cloth).clamp(16.0, 238.0),
                    ];
                    out = over(out, col, a);
                }
            }
            // Tiny iron/wood pennant pin
            if (pdx * pdx + pdy * pdy) <= 1.35 * 1.35 {
                out = over(out, [54.0, 48.0, 42.0], 0.95);
            }

            // 4. Optional dust / timber-splinter burst right on firing or ram gate-slam frame!
            if let Some((bx, by, strength)) = dust_burst {
                let ddx = lx - bx;
                let ddy = ly - by;
                let dd = (ddx * ddx + ddy * ddy).sqrt();
                let rad_b = 11.5 * strength;
                if dd < rad_b {
                    let n = fbm2(lx * 0.45, ly * 0.45, 919);
                    let a = (1.0 - dd / rad_b).powi(2) * (0.45 + 0.55 * n) * 0.62 * strength;
                    out = over(out, [210.0, 198.0, 174.0], a);
                }
            }

            if out[3] > 0.004 {
                let a = out[3].clamp(0.0, 1.0);
                let idx = (row + px) * 4;
                data[idx] = (out[0].clamp(0.0, 255.0) * a) as u8;
                data[idx + 1] = (out[1].clamp(0.0, 255.0) * a) as u8;
                data[idx + 2] = (out[2].clamp(0.0, 255.0) * a) as u8;
                data[idx + 3] = (a * 255.0).clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Render the covered Battering Ram with TWO separate layers so the wheeled rawhide-covered
/// testudo shed remains firmly planted on the ground while ONLY the suspended iron-capped oak
/// battering log pulls deeply backward and slams violently forward into the gate!
#[allow(clippy::too_many_arguments)]
fn paint_battering_ram_photo(
    p: &mut Pixmap,
    shed_img: &art_pack::RawImage,
    log_img: &art_pack::RawImage,
    cx: f32,
    cy: f32,
    deg: f32,
    span_px: f32,
    shed_dx: f32,
    shed_dy: f32,
    log_dy: f32,
    liv: [f32; 3],
    pennant_pos: (f32, f32),
    dust_burst: Option<(f32, f32, f32)>,
) {
    let rad = deg.to_radians();
    let (s, c) = rad.sin_cos();
    let inv_scale = 1.0 / SCALE as f32;
    let inv_span = 1.0 / span_px;
    let data = p.data_mut();

    for py in 0..PH {
        let wy = (py as f32 + 0.5) * inv_scale - cy;
        let row = py * PW;
        for px in 0..PW {
            let wx = (px as f32 + 0.5) * inv_scale - cx;

            // 1. Combined pixel-exact silhouette NW->SE cast shadow (shed + sliding log!)
            let swx = wx - 4.5;
            let swy = wy - 4.8;
            let slx_s = swx * c + swy * s - shed_dx;
            let sly_s = -swx * s + swy * c - shed_dy;
            let sh_shed = sample_raw_sprite(shed_img, slx_s * inv_span + 0.5, sly_s * inv_span + 0.5)[3];
            let sh_log = sample_raw_sprite(log_img, slx_s * inv_span + 0.5, (sly_s - log_dy) * inv_span + 0.5)[3];
            let sh_a = sh_shed.max(sh_log);
            let mut out = if sh_a > 0.02 {
                [14.0, 16.0, 14.0, (sh_a * 0.44).clamp(0.0, 0.46)]
            } else {
                [0.0; 4]
            };

            // 2. Local coordinates in shed space (facing UP = -Y)
            let lx = wx * c + wy * s - shed_dx;
            let ly = -wx * s + wy * c - shed_dy;

            // 3. Sliding iron-capped oak battering log UNDERNEATH the stationary shed roof!
            let log_fg = sample_raw_sprite(log_img, lx * inv_span + 0.5, (ly - log_dy) * inv_span + 0.5);
            if log_fg[3] > 0.004 {
                out = over(out, [log_fg[0], log_fg[1], log_fg[2]], log_fg[3]);
            }

            // 4. Stationary wheeled rawhide-covered timber testudo shed ON TOP!
            let shed_fg = sample_raw_sprite(shed_img, lx * inv_span + 0.5, ly * inv_span + 0.5);
            if shed_fg[3] > 0.004 {
                out = over(out, [shed_fg[0], shed_fg[1], shed_fg[2]], shed_fg[3]);
            }

            // 5. Small weathered medieval team pennant ribbon on rear shed corner
            let pdx = lx - pennant_pos.0;
            let pdy = ly - pennant_pos.1;
            if (0.0..=9.5).contains(&pdx) && (-3.0..=3.2).contains(&pdy) {
                let pu = pdx / 9.5;
                let wave = (pu * 5.2).sin() * 0.8 * pu;
                let half_h = 2.4 * (1.0 - pu * 0.55);
                let dv = (pdy - wave).abs();
                if dv <= half_h {
                    let cloth = 0.78 + 0.24 * (pu * 6.0).cos();
                    let a = smoothstep(half_h, half_h - 0.55, dv) * 0.92;
                    let col = [
                        (liv[0] * cloth).clamp(16.0, 238.0),
                        (liv[1] * cloth).clamp(16.0, 238.0),
                        (liv[2] * cloth).clamp(16.0, 238.0),
                    ];
                    out = over(out, col, a);
                }
            }
            if (pdx * pdx + pdy * pdy) <= 1.35 * 1.35 {
                out = over(out, [54.0, 48.0, 42.0], 0.95);
            }

            // 6. Impact wood-splinter & dust burst right at the iron ram head when it slams the gate!
            if let Some((bx, by, strength)) = dust_burst {
                let ddx = lx - bx;
                let ddy = ly - by;
                let dd = (ddx * ddx + ddy * ddy).sqrt();
                let rad_b = 11.5 * strength;
                if dd < rad_b {
                    let n = fbm2(lx * 0.45, ly * 0.45, 919);
                    let a = (1.0 - dd / rad_b).powi(2) * (0.45 + 0.55 * n) * 0.65 * strength;
                    out = over(out, [212.0, 198.0, 174.0], a);
                }
            }

            if out[3] > 0.004 {
                let a = out[3].clamp(0.0, 1.0);
                let idx = (row + px) * 4;
                data[idx] = (out[0].clamp(0.0, 255.0) * a) as u8;
                data[idx + 1] = (out[1].clamp(0.0, 255.0) * a) as u8;
                data[idx + 2] = (out[2].clamp(0.0, 255.0) * a) as u8;
                data[idx + 3] = (a * 255.0).clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Render a photorealistic medieval counterweight TREBUCHET with animated swinging throwing arm,
/// dropping iron-bound ballast counterweight box, braided hemp sling, and launching granite boulder!
/// Uses `art_pack::prop_siege_trebuchet_base()` for the weathered dark oak wheeled A-frame trestle
/// while preserving `art_pack::prop_siege_catapult()` safely in the repo.
#[allow(clippy::too_many_arguments)]
fn paint_trebuchet_photo(
    p: &mut Pixmap,
    base_img: &art_pack::RawImage,
    cx: f32,
    cy: f32,
    facing: u8,
    deg: f32,
    span_px: f32,
    walk_dx: f32,
    walk_dy: f32,
    motion: u8,
    step: u8,
    liv: [f32; 3],
) {
    let rad = deg.to_radians();
    let (s, c) = rad.sin_cos();
    let inv_scale = 1.0 / SCALE as f32;
    let inv_span = 1.0 / span_px;
    let lt = LocalLight::from_facing(facing);
    let data = p.data_mut();

    // Trebuchet mechanical animation state across the 6 throwing phases (`pivot_y = -9.5` in local space):
    // `arm_tip_y`: projected top-down tip of the long throwing arm (+Y = rear cocked, -Y = swung forward!)
    // `arm_elev`: height above pivot (0 = flat horizontal, 1 = vertical zenith overhead!) -> drives shadow & foreshortening
    // `cw_y`: projected counterweight hopper position on short front arm
    // `sling_tip_y`: braided hemp sling pouch position
    // `rock_pos`: optional rough granite boulder sitting in sling or launching out the front
    let pivot_y = -9.5f32;
    let (arm_tip_y, arm_elev, cw_y, sling_tip_y, rock_pos, burst) = if motion == 3 {
        match step % 6 {
            0 => (23.0f32, 0.15f32, -21.5f32, 29.0f32, Some((0.0f32, 29.5f32, 3.9f32)), None),           // Cocked & loaded in trough
            1 => (7.5, 0.72, -16.5, 19.0, Some((0.0, 20.0, 4.1)), None),                                   // Counterweight dropping, arm rising!
            2 => (-15.0, 0.96, -12.0, -30.5, Some((0.0, -33.5, 4.5)), Some((0.0f32, -31.0f32, 1.0f32))),  // APEX RELEASE! sling whips rock out front!
            3 => (-29.5, 0.35, -9.8, -37.0, None, Some((0.0, -34.0, 0.55))),                               // Full forward follow-through
            4 => (-4.0, 0.85, -14.5, 4.5, None, None),                                                     // Pendulum swing back over pivot
            _ => (18.5, 0.25, -19.8, 24.5, Some((0.0, 25.0, 3.8)), None),                                  // Winching back down & reloading
        }
    } else {
        // Idle / Walking: cocked back holding boulder ready to fire
        (22.5, 0.15, -21.0, 28.5, Some((0.0, 29.0, 3.8)), None)
    };

    // Counterweight box size slightly scales with elevation (larger when hoisted high at top!)
    let cw_elev = (1.0 - (cw_y - pivot_y).abs() / 14.0).clamp(0.0, 1.0);
    let cw_hw = 6.2 + (1.0 - cw_elev) * 0.9;
    let cw_hh = 4.4 + (1.0 - cw_elev) * 0.6;
    let rock_tex = art_pack::rock();

    for py in 0..PH {
        let wy = (py as f32 + 0.5) * inv_scale - cy;
        let row = py * PW;
        for px in 0..PW {
            let wx = (px as f32 + 0.5) * inv_scale - cx;

            // 1. Pixel-exact silhouette cast shadow of the wooden trebuchet trestle carriage
            let swx = wx - 4.6;
            let swy = wy - 4.8;
            let slx = swx * c + swy * s - walk_dx;
            let sly = -swx * s + swy * c - walk_dy;
            let sh_a = sample_raw_sprite(base_img, slx * inv_span + 0.5, sly * inv_span + 0.5)[3];
            let mut out = if sh_a > 0.02 {
                [14.0, 16.0, 14.0, (sh_a * 0.44).clamp(0.0, 0.46)]
            } else {
                [0.0; 4]
            };

            // 2. Local trebuchet space (facing UP = -Y)
            let lx = wx * c + wy * s - walk_dx;
            let ly = -wx * s + wy * c - walk_dy;

            // 3. Base weathered oak A-frame trestle carriage + 4 wheels + ropes
            let fg = sample_raw_sprite(base_img, lx * inv_span + 0.5, ly * inv_span + 0.5);
            if fg[3] > 0.004 {
                out = over(out, [fg[0], fg[1], fg[2]], fg[3]);
            }

            // 4. Dynamic height-shifted cast shadow of the rising throwing arm & counterweight onto frame!
            let arm_sh_off = 3.0 + arm_elev * 7.5;
            let alx_s = lx - arm_sh_off * 0.72;
            let aly_s = ly - arm_sh_off * 0.72;
            let ay0 = cw_y.min(arm_tip_y);
            let ay1 = cw_y.max(arm_tip_y);
            if aly_s >= ay0 && aly_s <= ay1 && alx_s.abs() <= 2.4 {
                out = over(out, [14.0, 14.0, 12.0], 0.34);
            }

            // 5. Heavy iron-bound oak COUNTERWEIGHT HOPPER BOX filled with ballast stones on short arm!
            let cdx = lx;
            let cdy = ly - cw_y;
            if cdx.abs() <= cw_hw + 0.6 && cdy.abs() <= cw_hh + 0.6 {
                let a = smoothstep(cw_hw + 0.6, cw_hw - 0.3, cdx.abs())
                    * smoothstep(cw_hh + 0.6, cw_hh - 0.3, cdy.abs());
                let on_rim = cdx.abs() > cw_hw - 1.5 || cdy.abs() > cw_hh - 1.4;
                let on_strap = (cdx.abs() - cw_hw * 0.48).abs() < 0.85 || cdy.abs() < 0.75;
                let col = if on_strap {
                    sample_iron(lx, ly, cdx / cw_hw, cdy / cw_hh, 0.85, lt, 0.55)
                } else if on_rim {
                    let mut oak = sample_oak(lx, ly, cdy.abs() > cw_hh - 1.4, 0.84, 71);
                    let (diff, _) = lt.shade(cdx / cw_hw * 0.5, cdy / cw_hh * 0.5, 0.85, 8.0, 0.0);
                    oak[0] *= diff; oak[1] *= diff; oak[2] *= diff;
                    oak
                } else {
                    // Packed rough grey ballast stones inside the open counterweight hopper!
                    let rk = rock_tex.sample_u8((lx * 5.0) as i32 + 41, (ly * 5.0) as i32 + 23);
                    let n = vnoise(lx * 0.9, ly * 0.9, 613);
                    let k = 0.66 + 0.34 * n;
                    [f32::from(rk[0]) * k, f32::from(rk[1]) * k, f32::from(rk[2]) * k]
                };
                out = over(out, col, a);
            }

            // 6. Heavy forged-iron horizontal pivot axle & A-frame trestle upright caps at `pivot_y`
            if (ly - pivot_y).abs() <= 1.75 && lx.abs() <= 15.8 {
                let a = smoothstep(1.75, 1.0, (ly - pivot_y).abs());
                let ny = (ly - pivot_y) / 1.75;
                out = over(out, sample_iron(lx, ly, 0.0, ny, 0.85, lt, 0.62), a);
            }
            for ux in [-12.5f32, 12.5f32] {
                if let Some((c_b, a_b)) = eval_beam(lx, ly, ux - 2.2, pivot_y - 3.6, ux + 2.2, pivot_y + 3.6, false, 0.92, 41, lt) {
                    out = over(out, c_b, a_b);
                }
            }

            // 7. Braided hemp sling cords stretching from throwing arm tip to sling pouch!
            {
                let sy0 = arm_tip_y.min(sling_tip_y);
                let sy1 = arm_tip_y.max(sling_tip_y);
                if ly >= sy0 - 0.5 && ly <= sy1 + 0.5 && lx.abs() <= 3.6 {
                    let frac = ((ly - arm_tip_y) / (sling_tip_y - arm_tip_y).abs().max(1.0)).abs().clamp(0.0, 1.0);
                    let spread = 1.6 * (frac * (1.0 - frac) * 4.0).sqrt();
                    let d_rope = (lx.abs() - spread).abs();
                    if d_rope < 0.85 {
                        let twist = 0.80 + 0.22 * ((ly * 2.2).sin() * 0.5 + 0.5);
                        let a = smoothstep(0.85, 0.2, d_rope);
                        out = over(out, [152.0 * twist, 130.0 * twist, 88.0 * twist], a);
                    }
                }
            }

            // 8. Tapered heavy weathered oak THROWING ARM sweeping smoothly from counterweight to tip!
            if ly >= ay0 - 0.7 && ly <= ay1 + 0.7 && lx.abs() <= 3.5 {
                let frac_arm = ((ly - cw_y) / (arm_tip_y - cw_y)).clamp(0.0, 1.0);
                // Thickest at pivot/counterweight (`2.6px`), tapering smoothly to `1.45px` at throwing tip
                let half_w = 2.55 - frac_arm * 1.10;
                if lx.abs() <= half_w + 0.55 {
                    let a = smoothstep(half_w + 0.55, half_w - 0.2, lx.abs());
                    let nx = (lx / half_w.max(0.5)).clamp(-1.0, 1.0);
                    let nz = (1.0 - nx * nx * 0.65).max(0.2).sqrt();
                    // Brighten arm slightly when swung high toward the sun (`arm_elev`)
                    let hi = 0.94 + arm_elev * 0.24;
                    let on_band = ((ly - pivot_y).abs() < 1.3)
                        || ((ly - (pivot_y + (arm_tip_y - pivot_y) * 0.45)).abs() < 0.85)
                        || ((ly - arm_tip_y).abs() < 1.1);
                    let col = if on_band {
                        sample_iron(lx, ly, nx, 0.0, nz, lt, 0.65)
                    } else {
                        let (diff, _) = lt.shade(nx, 0.0, nz, 8.0, 0.0);
                        let mut oak = sample_oak(lx, ly, false, 1.02 * hi, 53);
                        oak[0] *= diff; oak[1] *= diff; oak[2] *= diff;
                        oak
                    };
                    out = over(out, col, a);
                }
            }

            // 9. Rough 3D granite boulder resting in the worn leather sling pouch / launching forward!
            if let Some((rx, ry, r_rad)) = rock_pos {
                let rdx = lx - rx;
                let rdy = ly - ry;
                let rd = (rdx * rdx + rdy * rdy).sqrt();
                let ang = rdy.atan2(rdx);
                let crag = 1.0 + 0.12 * (ang * 5.0 + 0.7).sin() + 0.08 * (ang * 3.0 - 1.1).cos();
                let eff_r = r_rad * crag;
                if rd <= eff_r + 0.5 {
                    let a = smoothstep(eff_r + 0.5, eff_r - 0.35, rd);
                    let nx = (rdx / eff_r).clamp(-1.0, 1.0);
                    let ny = (rdy / eff_r).clamp(-1.0, 1.0);
                    let nz = (1.0 - (nx * nx + ny * ny).min(0.96)).sqrt();
                    let rk = rock_tex.sample_u8((lx * 6.0) as i32 + 17, (ly * 6.0) as i32 + 31);
                    let (diff, _) = lt.shade(nx, ny, nz, 6.0, 0.0);
                    let col = [
                        (f32::from(rk[0]) * 0.92 + 24.0) * diff,
                        (f32::from(rk[1]) * 0.90 + 22.0) * diff,
                        (f32::from(rk[2]) * 0.86 + 18.0) * diff,
                    ];
                    out = over(out, col, a);
                }
            }

            // 10. Small weathered team pennant ribbon on front-right trestle post
            let pdx = lx - 14.5;
            let pdy = ly - (-22.0);
            if (0.0..=9.5).contains(&pdx) && (-3.0..=3.2).contains(&pdy) {
                let pu = pdx / 9.5;
                let wave = (pu * 5.2).sin() * 0.8 * pu;
                let half_h = 2.4 * (1.0 - pu * 0.55);
                let dv = (pdy - wave).abs();
                if dv <= half_h {
                    let cloth = 0.78 + 0.24 * (pu * 6.0).cos();
                    let a = smoothstep(half_h, half_h - 0.55, dv) * 0.92;
                    let col = [
                        (liv[0] * cloth).clamp(16.0, 238.0),
                        (liv[1] * cloth).clamp(16.0, 238.0),
                        (liv[2] * cloth).clamp(16.0, 238.0),
                    ];
                    out = over(out, col, a);
                }
            }
            if (pdx * pdx + pdy * pdy) <= 1.35 * 1.35 {
                out = over(out, [54.0, 48.0, 42.0], 0.95);
            }

            // 11. Subtle dust/sling snap puff right at rock release apex
            if let Some((bx, by, strength)) = burst {
                let ddx = lx - bx;
                let ddy = ly - by;
                let dd = (ddx * ddx + ddy * ddy).sqrt();
                let rad_b = 10.5 * strength;
                if dd < rad_b {
                    let n = fbm2(lx * 0.45, ly * 0.45, 919);
                    let a = (1.0 - dd / rad_b).powi(2) * (0.45 + 0.55 * n) * 0.58 * strength;
                    out = over(out, [212.0, 200.0, 178.0], a);
                }
            }

            if out[3] > 0.004 {
                let a = out[3].clamp(0.0, 1.0);
                let idx = (row + px) * 4;
                data[idx] = (out[0].clamp(0.0, 255.0) * a) as u8;
                data[idx + 1] = (out[1].clamp(0.0, 255.0) * a) as u8;
                data[idx + 2] = (out[2].clamp(0.0, 255.0) * a) as u8;
                data[idx + 3] = (a * 255.0).clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn paint_engine(p: &mut Pixmap, k: EngineKey) {
    let cx = W as f32 * 0.5;
    let cy = H as f32 * 0.54;
    let liv = LIVERY[k.team as usize];

    if k.motion == 5 {
        paint_destroyed_engine(p, cx, cy, k.kind, liv, k.step);
        return;
    }

    let deg = k.facing as f32 * 45.0;
    let walk_bob = if k.motion == 1 {
        ((k.step as f32) * std::f32::consts::FRAC_PI_4).sin() * 0.85
    } else {
        0.0
    };
    let walk_sway = if k.motion == 1 {
        ((k.step as f32) * std::f32::consts::FRAC_PI_4).cos() * 0.65
    } else {
        0.0
    };

    match k.kind {
        0 => {
            // Animated medieval counterweight TREBUCHET (heavy oak trestle, dropping ballast box,
            // swinging throwing arm, braided hemp sling, and launching rough granite boulder)!
            paint_trebuchet_photo(
                p,
                art_pack::prop_siege_trebuchet_base(),
                cx,
                cy,
                k.facing,
                deg,
                70.0,
                walk_sway,
                walk_bob,
                k.motion,
                k.step,
                liv,
            );
        }
        1 => {
            // Photorealistic top-down weathered slate-roofed medieval siege tower!
            let dock_surge = if k.motion == 3 {
                [0.0, -1.2, -2.6, -3.4, -2.8, -1.2][(k.step as usize) % 6]
            } else {
                0.0
            };
            paint_photo_siege_sprite(
                p,
                art_pack::prop_siege_tower(),
                cx,
                cy,
                deg,
                74.0,
                walk_sway * 0.8,
                walk_bob + dock_surge,
                liv,
                (1.5, -18.0),
                None,
            );
        }
        2 => {
            // Photorealistic covered battering ram: the wheeled rawhide shed stays firmly planted
            // while men inside pull ONLY the heavy iron-capped oak log back and slam it forward!
            let (log_slide_y, shed_shudder_y, burst) = if k.motion == 3 {
                match k.step % 6 {
                    0 => (4.5, 0.0, None),                         // Men starting to draw log back
                    1 => (9.2, 0.0, None),                         // Pulled way back (rear butt out!)
                    2 => (-2.5, 0.0, None),                        // Heaving log violently forward
                    3 => (-9.0, -0.7, Some((0.0, -37.0, 1.05))),   // SLAM! ram head smashes gate!
                    4 => (-3.5, 0.3, Some((0.0, -36.0, 0.50))),    // Rebound from gate impact
                    _ => (1.5, 0.0, None),                         // Resetting for next heave
                }
            } else {
                (0.0, 0.0, None)
            };
            paint_battering_ram_photo(
                p,
                art_pack::prop_siege_ram(),
                art_pack::prop_siege_ram_log(),
                cx,
                cy,
                deg,
                70.0,
                walk_sway,
                walk_bob + shed_shudder_y,
                log_slide_y,
                liv,
                (10.0, 20.0),
                burst,
            );
        }
        _ => {
            // Already-praised realistic hammered cast-iron boiling oil cauldron!
            paint_boiling_oil(p, cx, cy, k.facing, k.motion, k.step, liv);
        }
    }
}

#[allow(dead_code)]
fn _unused_legacy_engine_dispatch(p: &mut Pixmap, k: EngineKey) {
    let cx = W as f32 * 0.5;
    let cy = H as f32 * 0.54;
    let liv = LIVERY[k.team as usize];
    if k.motion == 5 {
        paint_destroyed_engine(p, cx, cy, k.kind, liv, k.step);
        return;
    }

    match k.kind {
        0 => paint_catapult(p, cx, cy, k.facing, k.motion, k.step, liv),
        1 => paint_siege_tower(p, cx, cy, k.facing, k.motion, k.step, liv),
        2 => paint_battering_ram(p, cx, cy, k.facing, k.motion, k.step, liv),
        _ => paint_boiling_oil(p, cx, cy, k.facing, k.motion, k.step, liv),
    }
}

// ---------------------------------------------------------------------------
// 1) CATAPULT (Realistic weathered oak onager, hemp torsion rope & granite boulder)
// ---------------------------------------------------------------------------

fn paint_catapult(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    facing: u8,
    motion: u8,
    step: u8,
    liv: [f32; 3],
) {
    let rumble = if motion == 1 { ((step as f32 * 0.8).sin()) * 0.8 } else { 0.0 };
    let recoil_y = if motion == 3 && step == 3 { 2.5 } else if motion == 3 && step == 4 { 1.0 } else { 0.0 };
    let spin = if motion == 1 { step as f32 / 8.0 } else { 0.0 };
    let lt = LocalLight::from_facing(facing);
    let deg = (facing & 7) as f32 * 45.0;

    let (arm_tip_y, has_stone_in_cup, flying_stone_y, dust_burst) = match (motion, step) {
        (3, 0) => (15.0f32, true, None, false),
        (3, 1) => (19.0, true, None, false),
        (3, 2) => (-5.0, true, None, false),
        (3, 3) => (-18.0, false, Some(-30.0f32), true),
        (3, 4) => (-13.0, false, Some(-36.5f32), false),
        (3, 5) => (5.0, true, None, false),
        _ => (13.0, true, None, false),
    };

    render_engine_pixels(p, cx, cy + rumble, deg, 22.5, 24.5, |x, y| {
        let mut out = [0.0f32; 4];
        let ry = y - recoil_y;

        // 1. Iron axles & 4 heavy spoked wooden wheels
        if ry.abs() < 22.0 && x.abs() < 22.0 {
            for (wx, wy) in [(-16.8, -11.5), (16.8, -11.5), (-16.8, 12.2), (16.8, 12.2)] {
                if let Some((c, a)) = eval_wheel(x, ry, wx, wy, 2.9, 5.5, spin, lt) {
                    out = over(out, c, a);
                }
            }
            for ay in [-11.5f32, 12.2] {
                if (ry - ay).abs() <= 1.5 && x.abs() <= 17.5 {
                    let a = smoothstep(1.5, 0.9, (ry - ay).abs());
                    let ny = (ry - ay) / 1.5;
                    out = over(out, sample_iron(x, ry, 0.0, ny, 0.85, lt, 0.55), a);
                }
            }
        }

        // 2. Dark recessed under-chassis cross-bracing
        if x.abs() <= 11.5 && ry >= -15.5 && ry <= 16.5 {
            let d1 = (x * 0.78 - ry * 0.62).abs();
            let d2 = (x * 0.78 + ry * 0.62).abs();
            if d1 < 1.9 || d2 < 1.9 {
                let d = d1.min(d2);
                let a = smoothstep(1.9, 1.2, d);
                let o = sample_oak(x, ry, true, 0.56, 7);
                out = over(out, o, a);
            }
        }

        // 3. Main heavy longitudinal oak side beams + front & rear crossbeams
        for &(sx0, sx1, seed) in &[(-14.2f32, -8.8f32, 11), (8.8, 14.2, 23)] {
            if let Some((c, a)) = eval_beam(x, ry, sx0, -19.2, sx1, 19.6, false, 0.96, seed, lt) {
                out = over(out, c, a);
            }
        }
        for &(by0, by1, seed) in &[(-19.2f32, -14.2f32, 31), (14.4, 19.4, 43)] {
            if let Some((c, a)) = eval_beam(x, ry, -14.2, by0, 14.2, by1, true, 0.90, seed, lt) {
                out = over(out, c, a);
            }
        }

        // 4. Subtle weathered heraldic dyed cloth trim wrapped on side rails
        if ry >= -3.5 && ry <= 5.5 && ((x >= -13.9 && x <= -11.4) || (x >= 11.4 && x <= 13.9)) {
            let weave = 0.86 + 0.20 * vnoise(x * 2.5, ry * 2.5, 709);
            let (diff, _) = lt.shade(if x < 0.0 { -0.25 } else { 0.25 }, 0.0, 0.95, 6.0, 0.05);
            out = over(out, [liv[0] * weave * diff, liv[1] * weave * diff, liv[2] * weave * diff], 0.92);
        }

        // 5. Forged iron corner plates & dome rivets
        for &(bx, by) in &[(-14.2f32, -19.2f32), (9.8, -19.2), (-14.2, 15.0), (9.8, 15.0)] {
            if x >= bx && x <= bx + 4.4 && ry >= by && ry <= by + 4.4 {
                let rdx = x - (bx + 2.2);
                let rdy = ry - (by + 2.2);
                let rd = (rdx * rdx + rdy * rdy).sqrt();
                let (nx, ny, br) = if rd < 1.1 { (rdx, rdy, 1.35) } else { (0.0, 0.0, 0.72) };
                out = over(out, sample_iron(x, ry, nx, ny, 0.9, lt, br), 1.0);
            }
        }

        // 6. Thick 3D braided hemp torsion rope skein stretched across chassis
        if x.abs() <= 9.6 && ry >= -5.2 && ry <= 1.2 {
            let cy_r = -2.0f32;
            let ry_n = ((ry - cy_r) / 3.2).clamp(-1.0, 1.0);
            let a = smoothstep(1.0, 0.85, ry_n.abs()) * smoothstep(9.6, 8.8, x.abs());
            // Helical diagonal rope twists
            let strand = (x * 1.45 - ry * 1.25).sin();
            let sub = (x * 4.5 + ry * 3.8).sin() * 0.25;
            let nx = strand * 0.55;
            let ny = ry_n * 0.72 - strand * 0.32;
            let nz = (1.0 - (ry_n * 0.72).powi(2)).max(0.25).sqrt();
            let (diff, _) = lt.shade(nx, ny, nz, 6.0, 0.04);
            let groove = 0.74 + 0.26 * (strand * 0.5 + 0.5) + sub * 0.08;
            let hemp = [174.0 * groove * diff, 144.0 * groove * diff, 96.0 * groove * diff];
            out = over(out, hemp, a);
        }

        // 7. Forward padded oak catching crossbar (with leather bumper pad)
        if let Some((c, a)) = eval_beam(x, ry, -13.6, -13.0, 13.6, -8.4, true, 1.04, 59, lt) {
            out = over(out, c, a);
        }
        if x.abs() <= 4.8 && ry >= -13.2 && ry <= -8.2 {
            let ea = art_pack::earth().sample_u8((x * 4.0) as i32, (ry * 4.0) as i32);
            let (diff, _) = lt.shade(0.0, (ry + 10.7) * 0.2, 0.95, 8.0, 0.05);
            let pad = [f32::from(ea[0]) * 0.72 * diff, f32::from(ea[1]) * 0.56 * diff, f32::from(ea[2]) * 0.42 * diff];
            out = over(out, pad, 0.95);
        }

        // 8. Rear iron windlass roller & crank
        if x.abs() <= 9.2 && ry >= 10.8 && ry <= 13.8 {
            let ny = (ry - 12.3) / 1.5;
            let a = smoothstep(1.0, 0.75, ny.abs());
            out = over(out, sample_iron(x, ry, 0.0, ny, 0.8, lt, 0.92), a);
        }

        // 9. Tapered oak throwing arm + leather sling cup + 3D granite boulder
        let ay0 = -2.0f32.min(arm_tip_y);
        let ay1 = -2.0f32.max(arm_tip_y);
        if ry >= ay0 - 1.0 && ry <= ay1 + 1.0 && x.abs() <= 3.0 {
            let hw = 2.05f32;
            let a = smoothstep(hw + 0.5, hw - 0.1, x.abs())
                * smoothstep(ay0 - 0.5, ay0 + 0.2, ry)
                * smoothstep(ay1 + 0.5, ay1 - 0.2, ry);
            let nx = (x / hw).clamp(-1.0, 1.0) * 0.78;
            let nz = (1.0 - nx * nx * 0.6).max(0.3).sqrt();
            let (diff, spec) = lt.shade(nx, 0.0, nz, 12.0, 0.10);
            let o = sample_oak(x, ry, false, 1.08, 71);
            out = over(out, [o[0] * diff + spec * 40.0, o[1] * diff + spec * 34.0, o[2] * diff + spec * 24.0], a);
        }
        // Iron-rimmed wooden spoon cup
        let cd = (x * x + (ry - arm_tip_y).powi(2)).sqrt();
        if cd <= 5.2 {
            let a = smoothstep(5.2, 4.4, cd);
            let nx = x / 5.2;
            let ny = (ry - arm_tip_y) / 5.2;
            let col = if cd > 3.6 {
                sample_iron(x, ry, nx, ny, 0.75, lt, 0.85)
            } else {
                // Dark concave spoon bowl
                let o = sample_oak(x, ry, false, 0.52, 83);
                [o[0], o[1], o[2]]
            };
            out = over(out, col, a);
        }
        // 3D sphere-normal-mapped speckled granite boulder (in cup OR flying forward!)
        let stone_center = if has_stone_in_cup { Some((arm_tip_y, 3.6f32)) } else { flying_stone_y.map(|sy| (sy - recoil_y, 4.4f32)) };
        if let Some((sy, sr)) = stone_center {
            let bdx = x;
            let bdy = ry - sy;
            let bd = (bdx * bdx + bdy * bdy).sqrt();
            let rough = 1.0 + 0.07 * (bdy.atan2(bdx) * 5.0).sin();
            if bd <= sr * rough + 0.4 {
                let a = smoothstep(sr * rough + 0.4, sr * rough - 0.3, bd);
                let nx = (bdx / sr).clamp(-1.0, 1.0);
                let ny = (bdy / sr).clamp(-1.0, 1.0);
                let nz = (1.0 - (nx * nx + ny * ny).min(0.95)).sqrt();
                let (diff, spec) = lt.shade(nx, ny, nz, 12.0, 0.14);
                let rk = art_pack::rock().sample_u8((bdx * 6.0) as i32 + 91, (bdy * 6.0) as i32 + 37);
                let col = [
                    (f32::from(rk[0]) * 1.15 * diff + spec * 65.0).clamp(24.0, 236.0),
                    (f32::from(rk[1]) * 1.14 * diff + spec * 62.0).clamp(24.0, 232.0),
                    (f32::from(rk[2]) * 1.10 * diff + spec * 58.0).clamp(24.0, 224.0),
                ];
                out = over(out, col, a);
            }
        }
        // Subtle launch dust puff
        if dust_burst {
            for &(dx_c, dy_c, rad) in &[(-6.5f32, -12.0f32, 4.5f32), (6.5, -12.0, 4.5), (0.0, -15.5, 4.0)] {
                let dd = ((x - dx_c).powi(2) + (ry - dy_c).powi(2)).sqrt();
                if dd < rad {
                    let da = (1.0 - dd / rad).powi(2) * 0.45 * (0.6 + 0.4 * vnoise(x * 0.9, ry * 0.9, 911));
                    out = over(out, [206.0, 192.0, 162.0], da);
                }
            }
        }
        out
    });
}

// ---------------------------------------------------------------------------
// 2) SIEGE TOWER (Weathered grey-blue slate-shingle pitched roof + timber belfry)
// ---------------------------------------------------------------------------

fn paint_siege_tower(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    facing: u8,
    motion: u8,
    step: u8,
    liv: [f32; 3],
) {
    let rumble = if motion == 1 { ((step as f32 * 0.78).sin()) * 0.85 } else { 0.0 };
    let spin = if motion == 1 { step as f32 / 8.0 } else { 0.0 };
    let lt = LocalLight::from_facing(facing);
    let deg = (facing & 7) as f32 * 45.0;

    let ramp_len = match (motion, step) {
        (3, 0) => 7.0f32,
        (3, 1) => 13.0,
        (3, 2) => 19.0,
        (3, 3) => 24.0,
        (3, 4) | (3, 5) => 26.0,
        _ => 4.2,
    };

    render_engine_pixels(p, cx + rumble, cy, deg, 25.0, 27.5, |x, y| {
        let mut out = [0.0f32; 4];

        // 1. 6 heavy iron-rimmed wheels along both sides
        for &(wx, wy) in &[
            (-19.0f32, -12.5f32), (19.0, -12.5),
            (-19.0, 0.0), (19.0, 0.0),
            (-19.0, 12.5), (19.0, 12.5),
        ] {
            if let Some((c, a)) = eval_wheel(x, y, wx, wy, 2.5, 4.7, spin, lt) {
                out = over(out, c, a);
            }
        }

        // 2. Hinged wooden assault draw-ramp projecting forward (-Y) + forged draw-chains
        if ramp_len > 3.8 {
            let ry0 = -17.2 - ramp_len;
            if x.abs() <= 11.2 && y >= ry0 - 0.6 && y <= -16.2 {
                if let Some((mut c, a)) = eval_beam(x, y, -10.8, ry0, 10.8, -16.4, true, 1.05, 101, lt) {
                    // Transverse assault cleats & plank seams
                    let pmod = (y - ry0).rem_euclid(3.6);
                    if pmod < 0.65 {
                        c[0] *= 0.60; c[1] *= 0.60; c[2] *= 0.60;
                    } else if pmod < 1.15 {
                        c[0] *= 1.12; c[1] *= 1.12; c[2] *= 1.10;
                    }
                    out = over(out, c, a);
                }
            }
            for sx in [-10.0f32, 10.0] {
                if let Some((c, a)) = eval_chain(x, y, sx, -16.5, sx, ry0 + 2.5, lt) {
                    out = over(out, c, a);
                }
            }
        }

        // 3. Heavy timber chassis & rear boarding deck + ladder
        if let Some((c, a)) = eval_beam(x, y, -16.8, -17.5, 16.8, 19.2, true, 0.72, 113, lt) {
            out = over(out, c, a);
        }
        if x.abs() <= 15.2 && y >= 10.2 && y <= 18.6 {
            let seam = (y - 10.2).rem_euclid(2.7) < 0.55;
            let mut o = sample_oak(x, y, true, 0.88, 127);
            let (diff, _) = lt.shade(0.0, 0.15, 0.96, 6.0, 0.04);
            let k = diff * if seam { 0.58 } else { 1.0 };
            o[0] *= k; o[1] *= k; o[2] *= k;
            out = over(out, o, 1.0);
            // Boarding ladder rails & rungs
            let rail = (x + 4.8).abs() < 0.9 || (x - 4.8).abs() < 0.9;
            let rung = x.abs() <= 4.8 && (y - 11.4).rem_euclid(2.5) < 0.85;
            if rail || rung {
                let lo = sample_oak(x, y, !rail, 1.18, 131);
                out = over(out, [lo[0] * diff, lo[1] * diff, lo[2] * diff], 1.0);
            }
        }

        // 4. Pitched weathered grey-blue slate-shingle roof (real per-shingle 3D normals!)
        if x.abs() <= 17.2 && y >= -16.8 && y <= 11.2 {
            let edge_a = smoothstep(17.2, 16.4, x.abs())
                * smoothstep(-16.8, -16.0, y)
                * smoothstep(11.2, 10.4, y);
            // Pitched roof plane normal: left slope faces (-0.52, 0, 0.85), right faces (+0.52, 0, 0.85)
            let slope_nx = if x < 0.0 { -0.54 } else { 0.54 };
            // Overlapping shingle courses stepping outward from ridge (x == 0) down both slopes
            let dist_ridge = x.abs();
            let col_w = 3.8f32;
            let row_h = 4.4f32;
            let col = (dist_ridge / col_w).floor() as i32;
            let shift = (col & 1) as f32 * (row_h * 0.5);
            let row = ((y + 18.0 + shift) / row_h).floor() as i32;
            let cu = (dist_ridge / col_w).fract(); // 0 at upper tuck, 1 at lower overlap lip
            let rv = ((y + 18.0 + shift) / row_h).fract();

            // Per-shingle stone hue & roughness from `art_pack::rock()` + `ui_stone()`
            let h1 = hash_f32(col * (if x < 0.0 { -1 } else { 1 }), row, 601);
            let h2 = hash_f32(col + 17, row + 31, 613);
            let rk = art_pack::rock().sample_u8((x * 4.5) as i32 + col * 11, (y * 4.5) as i32 + row * 13);
            let rk_l = (f32::from(rk[0]) * 0.35 + f32::from(rk[1]) * 0.45 + f32::from(rk[2]) * 0.20) / 128.0;

            // Shingle overlap shadow under lip (`cu < 0.16`) + vertical seam (`rv < 0.10`)
            let overlap_sh = if cu < 0.16 { 0.58 + 0.42 * (cu / 0.16) } else if cu > 0.90 { 1.08 } else { 1.0 };
            let seam_sh = if rv < 0.09 { 0.68 } else { 1.0 };
            let tilt_nx = slope_nx + (cu - 0.5) * 0.14 * x.signum();
            let (diff, spec) = lt.shade(tilt_nx, (rv - 0.5) * 0.08, 0.84, 14.0, 0.12);

            let base_v = (104.0 + 34.0 * h1) * (0.76 + 0.28 * rk_l) * overlap_sh * seam_sh * diff;
            // Subtle cool slate-blue / warm weathered grey variation + rare faint moss tint
            let mut rgb = [
                base_v * (0.94 + 0.08 * h2) + spec * 70.0,
                base_v * (0.97 + 0.04 * h2) + spec * 72.0,
                base_v * (1.04 - 0.06 * h2) + spec * 78.0,
            ];
            if h2 < 0.16 {
                rgb[0] *= 0.92; rgb[1] *= 1.00; rgb[2] *= 0.88;
            }
            // Shadow under ridge beam
            if dist_ridge < 3.2 {
                let ao = 0.66 + 0.34 * smoothstep(1.5, 3.2, dist_ridge);
                rgb[0] *= ao; rgb[1] *= ao; rgb[2] *= ao;
            }
            out = over(out, rgb, edge_a);
        }

        // 5. Heavy timber roof ridge beam & front iron draw-chain cross-bar
        if let Some((c, a)) = eval_beam(x, y, -1.75, -16.8, 1.75, 11.2, false, 0.94, 149, lt) {
            out = over(out, c, a);
        }
        // Subtle weathered faction heraldic shield/cloth panels bolted along side eaves
        if y >= -7.5 && y <= 3.5 && ((x >= -17.5 && x <= -15.2) || (x >= 15.2 && x <= 17.5)) {
            let weave = 0.86 + 0.18 * vnoise(x * 2.5, y * 2.5, 733);
            let (diff, _) = lt.shade(if x < 0.0 { -0.5 } else { 0.5 }, 0.0, 0.86, 6.0, 0.05);
            out = over(out, [liv[0] * weave * diff, liv[1] * weave * diff, liv[2] * weave * diff], 0.94);
        }
        if let Some((c, a)) = eval_chain(x, y, -11.5, -17.2, 11.5, -17.2, lt) {
            out = over(out, c, a);
        }
        out
    });
}

// ---------------------------------------------------------------------------
// 3) BATTERING RAM (Stitched patchwork oxhide testudo + forged-iron ram head)
// ---------------------------------------------------------------------------

fn paint_battering_ram(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    facing: u8,
    motion: u8,
    step: u8,
    liv: [f32; 3],
) {
    let rumble = if motion == 1 { ((step as f32 * 0.8).sin()) * 0.8 } else { 0.0 };
    let spin = if motion == 1 { step as f32 / 8.0 } else { 0.0 };
    let lt = LocalLight::from_facing(facing);
    let deg = (facing & 7) as f32 * 45.0;

    let (ram_shift, impact_spark) = match (motion, step) {
        (3, 0) => (5.0f32, false),
        (3, 1) => (8.0, false),
        (3, 2) => (-4.8, false),
        (3, 3) => (-11.0, true),
        (3, 4) => (-3.8, false),
        (3, 5) => (1.0, false),
        (1, s) => (((s as f32 * 0.78).sin()) * 1.8, false),
        _ => (0.0, false),
    };
    let jolt = if impact_spark { 1.1 } else { 0.0 };

    render_engine_pixels(p, cx, cy + rumble, deg, 21.5, 25.5, |x, y| {
        let mut out = [0.0f32; 4];

        // 1. 4 heavy wheels peeking out under the oxhide eaves
        for &(wx, wy) in &[(-16.0f32, -10.0f32), (16.0, -10.0), (-16.0, 11.2), (16.0, 11.2)] {
            if let Some((c, a)) = eval_wheel(x, y, wx, wy, 2.5, 4.9, spin, lt) {
                out = over(out, c, a);
            }
        }

        // 2. Peeled oak battering log + chamfered forged blackened-iron ram head protruding forward
        let ly_ram = y - ram_shift;
        if ly_ram >= -20.5 && ly_ram <= 17.5 && x.abs() <= 3.1 {
            let hw = 2.65f32;
            let a = smoothstep(hw + 0.45, hw - 0.15, x.abs());
            let nx = (x / hw).clamp(-1.0, 1.0) * 0.82;
            let nz = (1.0 - nx * nx * 0.65).max(0.25).sqrt();
            let (diff, spec) = lt.shade(nx, 0.0, nz, 10.0, 0.08);
            let o = sample_oak(x, ly_ram, false, 1.02, 163);
            out = over(out, [o[0] * diff + spec * 35.0, o[1] * diff + spec * 30.0, o[2] * diff + spec * 20.0], a);
        }
        // Forged iron collar bands + arrowhead ram cap (`ly_ram in -29.5 .. -18.0`)
        if ly_ram >= -29.5 && ly_ram <= -17.5 && x.abs() <= 6.0 {
            let half_w = if ly_ram < -20.5 {
                // Tapered spearhead point from -29.5 down to -20.5
                ((ly_ram + 29.5) / 9.0) * 5.2
            } else {
                // Collar neck from -20.5 down to -17.5
                5.2 - ((ly_ram + 20.5) / 3.0) * 1.6
            };
            if half_w > 0.0 && x.abs() <= half_w + 0.55 {
                let a = smoothstep(half_w + 0.55, half_w - 0.15, x.abs());
                // Crisp beveled 2-facet forged steel ridge down centerline (x == 0)
                let nx = if x < 0.0 { -0.58 } else { 0.58 };
                let ny = -0.28;
                let col = sample_iron(x, ly_ram, nx, ny, 0.76, lt, 1.15);
                out = over(out, col, a);
            }
        }
        // Suspension chains anchoring ram log to the testudo frame
        if let Some((c, a)) = eval_chain(x, y, -8.5, -17.0, -3.5, -20.5 + ram_shift * 0.65, lt) {
            out = over(out, c, a);
        }
        if let Some((c, a)) = eval_chain(x, y, 8.5, -17.0, 3.5, -20.5 + ram_shift * 0.65, lt) {
            out = over(out, c, a);
        }

        // Impact sparks when ram strikes the gate
        if impact_spark {
            let sd = (x * x + (ly_ram + 29.5).powi(2)).sqrt();
            if sd < 6.5 {
                let glow = (1.0 - sd / 6.5).powi(2);
                out = over(out, [252.0, 210.0 + glow * 35.0, 108.0 + glow * 85.0], glow * 0.85);
            }
        }

        // 3. Pitched timber testudo roof draped in organic stitched fireproof cowhides!
        let ry = y - jolt;
        if x.abs() <= 15.2 && ry >= -17.2 && ry <= 17.2 {
            // Slight organic sagging/draped leather edge along eaves
            let sag = (ry * 0.45).sin() * 0.35;
            let hw = 14.8 + sag;
            let a = smoothstep(hw + 0.5, hw - 0.25, x.abs())
                * smoothstep(-17.2, -16.4, ry)
                * smoothstep(17.2, 16.4, ry);
            if a > 0.01 {
                // Organic Voronoi-like hide pelt patches (3x2 curved overlapping hides, NOT rectangles!)
                let pelt_w = fbm2(x * 0.18 + 3.1, ry * 0.18 - 2.4, 809);
                let px_w = x + (pelt_w - 0.5) * 3.8;
                let py_w = ry + (fbm2(x * 0.18 - 4.7, ry * 0.18 + 1.9, 821) - 0.5) * 3.8;
                let side_id = if x < 0.0 { 0i32 } else { 1 };
                let row_id = ((py_w + 18.0) / 11.8).floor() as i32;
                let seam_y = ((py_w + 18.0) / 11.8).fract();
                let is_seam = seam_y < 0.075 || seam_y > 0.945;

                // Natural cowhide pelts with organic dapple spots (tan, cream, russet, umber)
                let pelt_base: [f32; 3] = match (side_id, row_id.rem_euclid(3)) {
                    (0, 0) => [174.0, 138.0, 92.0],  // warm weathered tan
                    (0, 1) => [138.0, 90.0, 52.0],   // rich russet hide
                    (0, 2) => [188.0, 162.0, 118.0], // pale parchment hide
                    (1, 0) => [112.0, 74.0, 44.0],   // dark chestnut hide
                    (1, 1) => [164.0, 124.0, 78.0],  // ochre rawhide
                    _ => [102.0, 68.0, 42.0],        // umber oxhide
                };
                // Organic mottled cowhide dappling + leather pore grain from `earth` + `parchment`
                let dapple = fbm2(px_w * 0.26, py_w * 0.26, 839 + (side_id * 7 + row_id) as u32);
                let dark_spot = smoothstep(0.56, 0.72, dapple);
                let hide_col = lerp3(pelt_base, [72.0, 46.0, 28.0], dark_spot * 0.55);

                let ea = art_pack::earth().sample_u8((x * 4.0) as i32, (ry * 4.0) as i32);
                let pa = art_pack::ui_parchment().sample_u8((x * 3.0) as i32, (ry * 3.0) as i32);
                let grain = (f32::from(ea[0]) * 0.4 + f32::from(pa[0]) * 0.6) / 155.0;

                // Subtle 3D stretched-leather undulations over internal timber roof rafters!
                let rib_wave = ((ry + 16.0) * 0.56).cos() * 0.14;
                let slope_nx = if x < 0.0 { -0.52 } else { 0.52 };
                let (diff, spec) = lt.shade(slope_nx, rib_wave, 0.84, 10.0, 0.08);
                let seam_k = if is_seam { 0.58 } else { 1.0 };
                let stitch = if is_seam && ((x * 1.4).fract().abs() < 0.35) { 1.28 } else { 1.0 };
                let k = (0.76 + 0.28 * grain) * diff * seam_k * stitch;
                let mut col = [
                    (hide_col[0] * k + spec * 36.0).clamp(16.0, 232.0),
                    (hide_col[1] * k + spec * 30.0).clamp(12.0, 214.0),
                    (hide_col[2] * k + spec * 22.0).clamp(10.0, 184.0),
                ];
                // Subtle shadow hugging oak ridge pole
                if x.abs() < 3.0 {
                    let ao = 0.68 + 0.32 * smoothstep(1.4, 3.0, x.abs());
                    col[0] *= ao; col[1] *= ao; col[2] *= ao;
                }
                out = over(out, col, a);
            }
        }

        // 4. Oak ridge beam + subtle iron-mounted faction heraldic plates on eaves
        if let Some((c, a)) = eval_beam(x, ry, -1.65, -17.2, 1.65, 17.2, false, 0.90, 173, lt) {
            out = over(out, c, a);
        }
        for sy0 in [-9.0f32, 3.0] {
            if ry >= sy0 && ry <= sy0 + 6.2 && ((x >= -15.3 && x <= -13.0) || (x >= 13.0 && x <= 15.3)) {
                let weave = 0.86 + 0.18 * vnoise(x * 2.5, ry * 2.5, 757);
                let (diff, _) = lt.shade(if x < 0.0 { -0.5 } else { 0.5 }, 0.0, 0.86, 6.0, 0.05);
                out = over(out, [liv[0] * weave * diff, liv[1] * weave * diff, liv[2] * weave * diff], 0.92);
            }
        }
        out
    });
}

// ---------------------------------------------------------------------------
// 4) BOILING OIL CAULDRON (Hammered cast iron + dark viscous heated pitch/oil)
// ---------------------------------------------------------------------------

fn paint_boiling_oil(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    facing: u8,
    motion: u8,
    step: u8,
    liv: [f32; 3],
) {
    let lt = LocalLight::from_facing(facing);
    let deg = (facing & 7) as f32 * 45.0;
    let pouring = motion == 3 && (step == 1 || step == 2 || step == 3);
    let tilt_y = if pouring { -3.2f32 } else { 0.0 };
    let phase = step as f32 * 1.15;

    render_engine_pixels(p, cx, cy, deg, 16.0, 16.0, |x, y| {
        let mut out = [0.0f32; 4];

        // 1. Realistic blazing pitch/oil cascade pouring over the wall when attacking
        if pouring {
            let pour_len = if step == 1 { 15.0 } else if step == 2 { 26.0 } else { 30.0 };
            let py_tip = -9.0 - pour_len;
            if y <= -8.0 && y >= py_tip - 8.0 {
                let t = ((-8.0 - y) / pour_len).clamp(0.0, 1.0);
                let wobble = (y * 0.45 + phase).sin() * 1.1;
                let half_w = (3.4 + t * 2.8) * (1.0 + 0.18 * (y * 0.7 - phase).cos());
                let dx_s = (x - wobble).abs();
                let splash_d = ((x - wobble).powi(2) + (y - py_tip).powi(2)).sqrt();
                let in_stream = y >= py_tip && dx_s <= half_w;
                let in_splash = splash_d <= 7.8;
                if in_stream || in_splash {
                    let core = if in_splash {
                        (1.0 - splash_d / 7.8).clamp(0.0, 1.0)
                    } else {
                        (1.0 - dx_s / half_w).clamp(0.0, 1.0)
                    };
                    let turb = fbm2(x * 0.35 + phase, y * 0.35 - phase * 1.4, 907);
                    let heat = (core * 0.85 + turb * 0.45).clamp(0.0, 1.0);
                    // Realistic dark scorching pitch rim -> hot burnt amber -> incandescent core
                    let col = if heat > 0.76 {
                        lerp3([228.0, 118.0, 26.0], [250.0, 198.0, 88.0], (heat - 0.76) / 0.24)
                    } else if heat > 0.40 {
                        lerp3([84.0, 30.0, 12.0], [228.0, 118.0, 26.0], (heat - 0.40) / 0.36)
                    } else {
                        lerp3([32.0, 18.0, 14.0], [84.0, 30.0, 12.0], heat / 0.40)
                    };
                    let a = smoothstep(0.02, 0.26, core);
                    out = over(out, col, a);
                }
            }
        }

        // 2. Forged iron hearth tripod feet & subtle glowing hearth coals beneath cauldron
        let cy_pot = y - tilt_y;
        let d = (x * x + cy_pot * cy_pot).sqrt();
        let ang = cy_pot.atan2(x);
        if d >= 11.5 && d <= 16.4 {
            // 3 heavy riveted tripod feet at 120 deg intervals
            let foot_ang = (ang + std::f32::consts::FRAC_PI_6).rem_euclid(std::f32::consts::TAU / 3.0);
            let dist_foot = (foot_ang - std::f32::consts::TAU / 6.0).abs();
            if dist_foot < 0.22 {
                let a = smoothstep(16.4, 15.2, d) * smoothstep(0.22, 0.14, dist_foot);
                out = over(out, sample_iron(x, cy_pot, x / d, cy_pot / d, 0.7, lt, 0.58), a);
            } else if d < 15.0 {
                // Faint dark-orange glowing brazier embers peeking under the pot belly
                let ember = fbm2(x * 0.45 + phase * 0.4, cy_pot * 0.45, 929);
                if ember > 0.54 {
                    let g = smoothstep(0.54, 0.84, ember) * smoothstep(15.0, 13.0, d);
                    out = over(out, [186.0, 62.0, 16.0], g * 0.65);
                }
            }
        }

        // 3. Forged cast-iron side pouring handles / lugs
        if cy_pot.abs() <= 2.3 && x.abs() >= 12.0 && x.abs() <= 17.2 {
            let a = smoothstep(2.3, 1.6, cy_pot.abs()) * smoothstep(17.2, 16.2, x.abs());
            let ny = cy_pot / 2.3;
            out = over(out, sample_iron(x, cy_pot, 0.0, ny, 0.8, lt, 0.85), a);
        }

        // 4. Heavy hammered cast-iron cauldron body & 3D torus rolled rim (`d <= 14.0`)
        if d <= 14.2 {
            let rim_outer = 13.8f32;
            let rim_inner = 9.8f32;
            let rim_mid = (rim_outer + rim_inner) * 0.5;
            let rim_half = (rim_outer - rim_inner) * 0.5;
            let a = smoothstep(rim_outer + 0.45, rim_outer - 0.25, d);

            if d >= rim_inner {
                // Genuine 3D torus surface normal along the thick rolled cast-iron rim
                let u_rim = ((d - rim_mid) / rim_half).clamp(-1.0, 1.0);
                let inv_d = 1.0 / d.max(0.5);
                let nx = (x * inv_d) * u_rim * 0.88;
                let ny = (cy_pot * inv_d) * u_rim * 0.88;
                let nz = (1.0 - (u_rim * 0.88).powi(2)).max(0.22).sqrt();
                let mut iron = sample_iron(x, cy_pot, nx, ny, nz, lt, 0.90);
                // Subtle riveted iron studs every 60 degrees around the rim
                let rivet_a = ang.rem_euclid(std::f32::consts::FRAC_PI_3);
                if (rivet_a - std::f32::consts::FRAC_PI_6).abs() < 0.08 && u_rim.abs() < 0.45 {
                    iron[0] *= 1.24; iron[1] *= 1.24; iron[2] *= 1.25;
                }
                // Small muted heraldic cloth tie / marker on rear lug (never a bright neon circle!)
                if cy_pot > 10.6 && x.abs() < 2.6 {
                    let la = smoothstep(2.6, 1.8, x.abs());
                    iron = lerp3(iron, [liv[0] * 0.82, liv[1] * 0.82, liv[2] * 0.82], la * 0.85);
                }
                out = over(out, iron, a);
            } else {
                // 5. Realistic dark viscous heated boiling oil / pitch inside the cauldron!
                // Deep obsidian-mahogany around the iron wall, swirling with glossy hot burnt-amber
                // convection ripples and subtle oil-surface specular sheen (NEVER cartoon bullseye!)
                let nr = (d / rim_inner).clamp(0.0, 1.0);
                let wx = x * 0.34 + fbm2(x * 0.28 + phase * 0.5, cy_pot * 0.28, 941) * 1.4;
                let wy = cy_pot * 0.34 + fbm2(x * 0.28 - 3.1, cy_pot * 0.28 + phase * 0.5, 953) * 1.4;
                let swirl = fbm2(wx, wy, 967);
                let swirl_dx = fbm2(wx + 0.14, wy, 967) - swirl;
                let swirl_dy = fbm2(wx, wy + 0.14, 967) - swirl;
                let (diff, spec) = lt.shade(-swirl_dx * 3.8, -swirl_dy * 3.8, 0.85, 28.0, 0.72);

                // Heat intensity stronger in interior convection eddies, cooler/darker at iron wall
                let wall_ao = smoothstep(1.0, 0.70, nr);
                let heat = (swirl * 0.82 + (1.0 - nr * nr) * 0.32).clamp(0.0, 1.0) * wall_ao;
                let mut oil = if heat > 0.68 {
                    lerp3([158.0, 62.0, 16.0], [226.0, 128.0, 38.0], (heat - 0.68) / 0.32)
                } else if heat > 0.36 {
                    lerp3([54.0, 22.0, 10.0], [158.0, 62.0, 16.0], (heat - 0.36) / 0.32)
                } else {
                    lerp3([20.0, 12.0, 10.0], [54.0, 22.0, 10.0], heat / 0.36)
                };
                // Glossy viscous hot-oil specular highlights
                let sp = spec * 155.0 * wall_ao;
                oil[0] = (oil[0] * (0.82 + 0.28 * diff) + sp).clamp(12.0, 250.0);
                oil[1] = (oil[1] * (0.82 + 0.28 * diff) + sp * 0.78).clamp(8.0, 214.0);
                oil[2] = (oil[2] * (0.82 + 0.28 * diff) + sp * 0.42).clamp(6.0, 148.0);
                out = over(out, oil, 1.0);
            }
        }
        out
    });
}

// ---------------------------------------------------------------------------
// 5) DESTROYED ENGINE WRECKAGE (Splintered charred timber, broken iron & rising smoke)
// ---------------------------------------------------------------------------

fn paint_destroyed_engine(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    kind: u8,
    liv: [f32; 3],
    step: u8,
) {
    let lt = LocalLight::from_facing(0);
    render_engine_pixels(p, cx, cy, 0.0, 20.0, 16.0, |x, y| {
        let mut out = [0.0f32; 4];

        // Splintered charred oak beams crossed diagonally
        let u1 = x * 0.94 - y * 0.34;
        let v1 = x * 0.34 + y * 0.94;
        if let Some((c, a)) = eval_beam(u1, v1, -16.5, -2.0, 15.5, 2.0, true, 0.42, 211, lt) {
            out = over(out, c, a);
        }
        let u2 = x * 0.80 + y * 0.60;
        let v2 = -x * 0.60 + y * 0.80;
        if let Some((c, a)) = eval_beam(u2, v2, -14.5, -1.6, 15.5, 1.6, true, 0.64, 223, lt) {
            out = over(out, c, a);
        }

        if kind == 3 {
            // Cracked overturned cast-iron cauldron + dark oil scorch mark
            let d = (x * x + (y - 1.5).powi(2)).sqrt();
            if d < 12.0 {
                let a = smoothstep(12.0, 10.6, d);
                out = over(out, sample_iron(x, y, x / 12.0, (y - 1.5) / 12.0, 0.72, lt, 0.55), a);
            }
        } else {
            // Broken wheel + torn muted livery rag
            if let Some((c, a)) = eval_wheel(x, y, -10.5, 8.5, 4.2, 4.2, 0.2, lt) {
                out = over(out, c, a);
            }
            if x >= 3.0 && x <= 10.0 && y >= 2.5 && y <= 7.0 {
                let n = fbm2(x * 0.6, y * 0.6, 877);
                if n > 0.32 {
                    out = over(out, [liv[0] * 0.62, liv[1] * 0.62, liv[2] * 0.62], 0.85);
                }
            }
        }

        // Dying embers & drifting realistic charcoal smoke plume
        if step < 4 {
            let fd = ((x + 2.0).powi(2) + (y + 1.5).powi(2)).sqrt();
            let fr = 5.4 - step as f32 * 0.7;
            if fd < fr {
                let g = (1.0 - fd / fr).powi(2) * (0.55 + 0.45 * fbm2(x * 0.5, y * 0.5, 977));
                out = over(out, [224.0, 106.0, 24.0], g * 0.85);
            }
        }
        let sd = ((x - 2.0).powi(2) + (y + 7.5 + step as f32 * 2.2).powi(2)).sqrt();
        let sr = 6.2 + step as f32 * 0.9;
        if sd < sr {
            let sa = (1.0 - sd / sr).powi(2) * (0.52 - step as f32 * 0.06).max(0.08)
                * (0.5 + 0.5 * fbm2(x * 0.4, y * 0.4, 983));
            out = over(out, [52.0, 48.0, 46.0], sa);
        }
        out
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_four_siege_engines_animate_distinctly_across_operating_frames() {
        let engines = [
            (Troop::Catapults, "catapult"),
            (Troop::SiegeTowers, "siege_tower"),
            (Troop::BatteringRams, "battering_ram"),
            (Troop::Oil, "boiling_oil"),
        ];
        let dump_dir = std::env::var("L2_DUMP_ENGINES").ok();
        let cell_w = PW;
        let cell_h = PH;
        let cols = 7usize; // idle, walk0, op0..op3, dead
        let rows = engines.len();
        let mut sheet = vec![28u8; cols * cell_w * rows * cell_h * 4];
        for px in sheet.chunks_exact_mut(4) {
            px[0] = 68;
            px[1] = 104;
            px[2] = 54;
            px[3] = 255;
        }

        for (r, &(troop, name)) in engines.iter().enumerate() {
            let frames = [
                (0u8, 0u8),
                (1, 3),
                (3, 0),
                (3, 1),
                (3, 2),
                (3, 3),
                (5, 2),
            ];
            let mut hashes = Vec::new();
            for (c, &(motion, step)) in frames.iter().enumerate() {
                let pic = render_engine_preview(troop, Colour::Red, 0, motion, step);
                let mut h: u64 = 0xcbf29ce484222325;
                let mut non_zero = 0usize;
                for y in 0..cell_h {
                    for x in 0..cell_w {
                        let si = (y * cell_w + x) * 4;
                        let sa = pic.data()[si + 3];
                        if sa > 0 {
                            non_zero += 1;
                            for &b in &pic.data()[si..si + 4] {
                                h ^= u64::from(b);
                                h = h.wrapping_mul(0x100000001b3);
                            }
                        }
                        if dump_dir.is_some() && sa > 0 {
                            let di = ((r * cell_h + y) * (cols * cell_w) + c * cell_w + x) * 4;
                            let inv = 255 - u16::from(sa);
                            sheet[di] = pic.data()[si].saturating_add(((u16::from(sheet[di]) * inv) / 255) as u8);
                            sheet[di + 1] = pic.data()[si + 1].saturating_add(((u16::from(sheet[di + 1]) * inv) / 255) as u8);
                            sheet[di + 2] = pic.data()[si + 2].saturating_add(((u16::from(sheet[di + 2]) * inv) / 255) as u8);
                        }
                    }
                }
                assert!(non_zero > 500, "{name} frame ({motion},{step}) must render detailed artwork");
                hashes.push(h);
            }
            assert_ne!(hashes[2], hashes[5], "{name} must animate across operating stages");
            assert_ne!(hashes[0], hashes[6], "{name} destroyed frame must differ from idle");
        }

        if let Some(dir) = dump_dir {
            std::fs::create_dir_all(&dir).unwrap();
            let sw = cols * cell_w;
            let sh = rows * cell_h;
            let mut out = format!("P6\n{sw} {sh}\n255\n").into_bytes();
            out.reserve(sw * sh * 3);
            for px in sheet.chunks_exact(4) {
                out.extend_from_slice(&px[..3]);
            }
            std::fs::write(std::path::PathBuf::from(&dir).join("siege_engines_sheet.ppm"), out).unwrap();
        }
    }
}
