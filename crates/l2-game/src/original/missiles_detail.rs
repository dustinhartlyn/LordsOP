//! Native 3x painted battlefield projectiles: angled wooden arrows with feather
//! fletching & steel broadheads, heavy iron crossbow bolts, blazing fire arrows,
//! tumbling 3D catapult boulders with parabolic arc ground shadows, masonry debris,
//! burning field fires, and boiling siege oil.

use l2_sim::facing::FACING_DELTA;
use l2_sim::missile::{CLASS_DEBRIS, CLASS_FIRE, CLASS_OIL, Missile};
use l2_view::{Canvas, detail::SCALE, scene::FIELD_CLIP};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, Paint, PathBuilder, Pixmap, Point, RadialGradient,
    SpreadMode, Stroke, Transform,
};

const STAMP: usize = 56;
const HALF: f32 = STAMP as f32 * 0.5;

/// Render one live battlefield missile at full 3x native detail resolution.
pub(crate) fn draw_missile(canvas: &mut Canvas, m: &Missile, sx: i32, sy: i32, is_wood_impact: bool) {
    if !canvas.has_detail() {
        return;
    }
    let pw = (STAMP * SCALE) as u32;
    let Some(mut pix) = Pixmap::new(pw, pw) else { return };
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);

    // Compute exact flight direction vector (pointing from tail toward head)
    let (mut vx, mut vy) = ((m.target_x - m.x) as f32, (m.target_y - m.y) as f32);
    let dist = vx.hypot(vy);
    if dist < 1.5 {
        let (dx, dy) = FACING_DELTA[(m.dir & 7) as usize];
        vx = dx as f32;
        vy = dy as f32;
        let d2 = vx.hypot(vy).max(1.0);
        vx /= d2;
        vy /= d2;
    } else {
        vx /= dist;
        vy /= dist;
    }

    // Parabolic arc height in logical pixels (0 at launch/impact, peak at mid-flight)
    let range = f32::from(m.range_ticks.max(8));
    let frac = (f32::from(m.ticks_flown) / range).clamp(0.0, 1.0);
    let arc = 4.0 * frac * (1.0 - frac);

    match m.class {
        1 => draw_arrow(&mut pix, t, vx, vy, arc, m.fire_arrow != 0, m.ticks_flown),
        2 => draw_bolt(&mut pix, t, vx, vy, arc, m.fire_arrow != 0, m.ticks_flown),
        3 => draw_boulder(&mut pix, vx, vy, arc, m.ticks_flown),
        CLASS_DEBRIS => draw_debris(
            &mut pix,
            t,
            m.ticks_flown,
            m.ttl,
            (m.x as i32).wrapping_mul(31) ^ (m.y as i32).wrapping_mul(17),
            is_wood_impact,
        ),
        CLASS_FIRE => draw_fire(&mut pix, t, m.ticks_flown, m.x as i32 ^ m.y as i32),
        CLASS_OIL => draw_oil(&mut pix, t, m.ticks_flown, m.x as i32 ^ m.y as i32),
        _ => draw_arrow(&mut pix, t, vx, vy, arc, m.fire_arrow != 0, m.ticks_flown),
    }

    canvas.blit_detail(
        pix.data(),
        STAMP * SCALE,
        sx - (STAMP as i32) / 2,
        sy - (STAMP as i32) / 2,
        FIELD_CLIP,
    );
}

pub(crate) fn is_wood_impact_cell(field: &l2_sim::Battlefield, cx: usize, cy: usize) -> bool {
    let c = field.at(cx, cy);
    c.flags & (l2_sim::siege::FLAG_WALL | l2_sim::siege::FLAG_DRAWBRIDGE) != 0
        || c.surface == l2_sim::siege::SURFACE_WALL
        || c.surface == l2_sim::siege::SURFACE_DRAWBRIDGE
}

fn draw_arrow(
    pix: &mut Pixmap,
    t: Transform,
    vx: f32,
    vy: f32,
    arc: f32,
    fire: bool,
    tick: i16,
) {
    let lift = arc * 15.0;
    let cx = HALF;
    let cy = HALF - lift;
    let (px, py) = (-vy, vx); // perpendicular unit vector

    // 1. Soft ground shadow directly below the flying arrow (grounds its altitude!)
    let sh_y = HALF + 3.0;
    stroke_line(
        pix,
        t,
        (cx - vx * 7.5, sh_y - vy * 7.5),
        (cx + vx * 7.5, sh_y + vy * 7.5),
        1.5,
        [20, 28, 18, (115.0 - arc * 48.0).clamp(38.0, 115.0) as u8],
    );

    // 2. Crisp dark outline behind shaft for high readability over grass/stone/wheat
    let tail = (cx - vx * 8.5, cy - vy * 8.5);
    let head = (cx + vx * 8.2, cy + vy * 8.2);
    stroke_line(pix, t, tail, head, 2.3, [34, 24, 14, 235]);

    // 3. Turned ash-wood arrow shaft + sunlit top ridge
    stroke_line(pix, t, tail, head, 1.35, [158, 112, 62, 255]);
    stroke_line(
        pix,
        t,
        (tail.0 - 0.25, tail.1 - 0.35),
        (head.0 - 0.25, head.1 - 0.35),
        0.55,
        [222, 182, 120, 240],
    );

    // 4. White goose-feather fletching vanes at the tail
    let fletch_base = (cx - vx * 5.6, cy - vy * 5.6);
    for side in [-1.0_f32, 1.0] {
        let mut pb = PathBuilder::new();
        pb.move_to(fletch_base.0, fletch_base.1);
        pb.line_to(
            tail.0 - vx * 1.4 + px * side * 2.5,
            tail.1 - vy * 1.4 + py * side * 2.5,
        );
        pb.line_to(
            tail.0 + vx * 0.4 + px * side * 2.1,
            tail.1 + vy * 0.4 + py * side * 2.1,
        );
        pb.line_to(fletch_base.0 + vx * 1.4, fletch_base.1 + vy * 1.4);
        pb.close();
        if let Some(path) = pb.finish() {
            fill_rgba(pix, t, &path, [244, 240, 224, 245]);
            stroke_path(pix, t, &path, 0.45, [92, 84, 72, 185]);
        }
    }

    // 5. Forged steel barbed broadhead tip
    let tip = (cx + vx * 10.6, cy + vy * 10.6);
    let barb_l = (cx + vx * 6.4 + px * 2.1, cy + vy * 6.4 + py * 2.1);
    let barb_r = (cx + vx * 6.4 - px * 2.1, cy + vy * 6.4 - py * 2.1);
    let mut pb = PathBuilder::new();
    pb.move_to(tip.0, tip.1);
    pb.line_to(barb_l.0, barb_l.1);
    pb.line_to(cx + vx * 7.6, cy + vy * 7.6);
    pb.line_to(barb_r.0, barb_r.1);
    pb.close();
    if let Some(path) = pb.finish() {
        fill_rgba(pix, t, &path, [206, 214, 224, 255]);
        stroke_path(pix, t, &path, 0.55, [36, 40, 48, 240]);
    }
    // Specular steel glint along arrowhead edge
    stroke_line(pix, t, tip, barb_l, 0.5, [252, 254, 255, 220]);

    // 6. Fire arrow blazing pitch-rag head + flickering ember trail
    if fire {
        let flick = ((tick as f32 * 0.9).sin() * 1.2) as f32;
        radial_glow(pix, t, head.0, head.1, 4.8 + flick * 0.5, [255, 138, 32, 210], [255, 80, 12, 0]);
        radial_glow(pix, t, head.0 + vx * 0.8, head.1 + vy * 0.8, 2.4, [255, 242, 168, 250], [255, 168, 42, 0]);
        for i in 1..=3 {
            let d = i as f32 * 3.8;
            let wobble = ((tick as f32 * 1.3 + i as f32 * 2.1).sin()) * 1.3;
            let ex = head.0 - vx * d + px * wobble;
            let ey = head.1 - vy * d + py * wobble;
            radial_glow(
                pix,
                t,
                ex,
                ey,
                (2.2 - i as f32 * 0.45).max(0.7),
                [255, 194, 72, (210 - i * 48).max(40) as u8],
                [255, 96, 18, 0],
            );
        }
    }
}

fn draw_bolt(
    pix: &mut Pixmap,
    t: Transform,
    vx: f32,
    vy: f32,
    arc: f32,
    fire: bool,
    tick: i16,
) {
    let lift = arc * 8.0;
    let cx = HALF;
    let cy = HALF - lift;
    let (px, py) = (-vy, vx);

    // Flatter, faster crossbow quarrel shadow
    let sh_y = HALF + 2.5;
    stroke_line(
        pix,
        t,
        (cx - vx * 5.5, sh_y - vy * 5.5),
        (cx + vx * 5.5, sh_y + vy * 5.5),
        1.6,
        [20, 28, 18, 110],
    );

    let tail = (cx - vx * 6.2, cy - vy * 6.2);
    let head = (cx + vx * 6.0, cy + vy * 6.0);
    // Thicker dark oak quarrel shaft
    stroke_line(pix, t, tail, head, 2.7, [28, 20, 14, 245]);
    stroke_line(pix, t, tail, head, 1.65, [118, 82, 48, 255]);
    stroke_line(pix, t, tail, head, 0.6, [186, 142, 92, 230]);

    // Stiff crimson/leather tail fins
    for side in [-1.0_f32, 1.0] {
        stroke_line(
            pix,
            t,
            (cx - vx * 4.4, cy - vy * 4.4),
            (tail.0 - vx * 0.8 + px * side * 2.1, tail.1 - vy * 0.8 + py * side * 2.1),
            1.15,
            [188, 62, 48, 245],
        );
    }

    // Heavy iron diamond bodkin quarrel tip
    let tip = (cx + vx * 8.6, cy + vy * 8.6);
    let l = (cx + vx * 5.2 + px * 2.0, cy + vy * 5.2 + py * 2.0);
    let r = (cx + vx * 5.2 - px * 2.0, cy + vy * 5.2 - py * 2.0);
    let mut pb = PathBuilder::new();
    pb.move_to(tip.0, tip.1);
    pb.line_to(l.0, l.1);
    pb.line_to(cx + vx * 3.8, cy + vy * 3.8);
    pb.line_to(r.0, r.1);
    pb.close();
    if let Some(path) = pb.finish() {
        fill_rgba(pix, t, &path, [192, 202, 214, 255]);
        stroke_path(pix, t, &path, 0.6, [30, 34, 42, 245]);
    }
    if fire {
        radial_glow(pix, t, head.0, head.1, 4.4, [255, 148, 36, 220], [255, 76, 12, 0]);
        let _ = tick;
    }
}

/// Photorealistic per-pixel 3D normal-mapped granite trebuchet boulder slowly tumbling & rolling
/// forward along its flight vector `(vx, vy)`, with altitude-scaled ground shadow below!
fn draw_boulder(pix: &mut Pixmap, vx: f32, vy: f32, arc: f32, tick: i16) {
    let pw = pix.width() as usize;
    let ph = pix.height() as usize;
    let inv_scale = 1.0 / SCALE as f32;

    // Ground shadow sits directly beneath the parabolic arc (shrinking/softening at high altitude)
    let lift = arc * 11.0;
    let cx = HALF;
    let cy = HALF - lift;
    let sh_cx = HALF + 2.5 + arc * 4.5;
    let sh_cy = HALF + 3.5 + arc * 2.5;
    let sh_r = (5.4 - arc * 1.1).max(3.2);

    // Boulder radius grows slightly near peak altitude (closer to overhead camera!)
    let rad = 5.4 + arc * 1.75;
    // Slow forward tumbling rotation angle along flight axis `(vx, vy)`
    let roll = tick as f32 * 0.24;
    let px_axis = -vy;
    let py_axis = vx;
    let rock = super::art_pack::rock();
    let data = pix.data_mut();

    for py in 0..ph {
        let ly = (py as f32 + 0.5) * inv_scale;
        let row = py * pw;
        for px in 0..pw {
            let lx = (px as f32 + 0.5) * inv_scale;

            // 1. Soft altitude-scaled ground shadow on the battlefield
            let sdx = lx - sh_cx;
            let sdy = (ly - sh_cy) * 1.25;
            let sd = (sdx * sdx + sdy * sdy).sqrt();
            let mut out = if sd < sh_r + 1.5 {
                let t = ((sh_r + 1.5 - sd) / (sh_r + 1.5)).clamp(0.0, 1.0);
                let sa = t * t * (0.36 - arc * 0.14).max(0.14);
                [14.0, 14.0, 12.0, sa]
            } else {
                [0.0; 4]
            };

            // 2. Craggy 3D spherical rough granite boulder rolling forward!
            let dx = lx - cx;
            let dy = ly - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if d <= rad + 1.6 {
                // Local coordinates aligned with flight forward (`u_fwd`) and cross (`u_side`)
                let u_fwd = dx * vx + dy * vy;
                let u_side = dx * px_axis + dy * py_axis;
                let ang = dy.atan2(dx);
                // Natural craggy faceted rock silhouette subtly shifting as the boulder rolls forward
                let crag = 1.0
                    + 0.11 * (ang * 5.0 + roll * 0.45).sin()
                    + 0.08 * (ang * 3.0 - roll * 0.30).cos()
                    + 0.05 * (ang * 7.0 + 1.2).sin();
                let eff_r = rad * crag;
                if d <= eff_r + 0.55 {
                    let a = ((eff_r + 0.55 - d) / 0.85).clamp(0.0, 1.0);
                    let nx = (dx / eff_r).clamp(-1.0, 1.0);
                    let ny = (dy / eff_r).clamp(-1.0, 1.0);
                    let nz = (1.0 - (nx * nx + ny * ny).min(0.96)).sqrt();

                    // Forward-rolling spherical texture projection: `theta` rolls forward along `vx, vy`!
                    let sph_fwd = (u_fwd / eff_r).clamp(-1.0, 1.0).asin() - roll;
                    let sph_side = (u_side / eff_r).clamp(-1.0, 1.0).asin();
                    let tu = (sph_fwd * 42.0) as i32;
                    let tv = (sph_side * 42.0) as i32;
                    let c0 = rock.sample_u8(tu, tv);
                    let cr = rock.sample_u8(tu + 2, tv);
                    let cd = rock.sample_u8(tu, tv + 2);
                    // Texture-derived micro-bump relief
                    let lum0 = f32::from(c0[0]) * 0.30 + f32::from(c0[1]) * 0.59 + f32::from(c0[2]) * 0.11;
                    let b_dx = (f32::from(cr[0]) - f32::from(c0[0])) * 0.008;
                    let b_dy = (f32::from(cd[0]) - f32::from(c0[0])) * 0.008;
                    let bx = nx + b_dx;
                    let by = ny + b_dy;
                    let inv_n = 1.0 / (bx * bx + by * by + nz * nz).sqrt().max(0.01);
                    // NW -> SE sunlight directional shading matching terrain & siege engines
                    let ndl = (-0.58 * bx * inv_n - 0.58 * by * inv_n + 0.57 * nz * inv_n).clamp(-0.3, 1.0);
                    let light = 0.42 + 0.84 * (ndl * 0.5 + 0.5).powf(1.15);
                    let r = ((f32::from(c0[0]) * 0.72 + lum0 * 0.28 + 18.0) * light).clamp(18.0, 232.0);
                    let g = ((f32::from(c0[1]) * 0.72 + lum0 * 0.28 + 16.0) * light).clamp(18.0, 228.0);
                    let b = ((f32::from(c0[2]) * 0.70 + lum0 * 0.30 + 14.0) * light).clamp(16.0, 218.0);

                    let inv_a = 1.0 - a;
                    let out_a = a + out[3] * inv_a;
                    if out_a > 0.001 {
                        out = [
                            (r * a + out[0] * out[3] * inv_a) / out_a,
                            (g * a + out[1] * out[3] * inv_a) / out_a,
                            (b * a + out[2] * out[3] * inv_a) / out_a,
                            out_a,
                        ];
                    }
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

#[inline]
fn hash_f(n: i32, seed: i32) -> f32 {
    let mut h = (n as u32).wrapping_mul(0x9e37_79b1) ^ (seed as u32).wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h & 0xffff) as f32 * (1.0 / 65535.0)
}

/// Instantaneous, photorealistic shattering masonry / splintering timber impact destruction!
/// `l2_sim::missile::DEBRIS_TTL` starts at 120 and counts down to 0, so `elapsed = 120 - ttl`
/// fires IMMEDIATELY on frame 0 with ZERO delay — blasting 30 high-velocity jagged rock chunks
/// (or torn oak splinters) along ballistic gravity arcs ahead of an expanding dust shockwave!
fn draw_debris(pix: &mut Pixmap, t: Transform, _tick: i16, ttl: i16, seed: i32, is_wood: bool) {
    // DEBRIS_TTL = 0x78 (120). Impact starts at ttl = 120 (elapsed = 0) and finishes by elapsed = 48!
    let elapsed = (120.0 - f32::from(ttl)).clamp(0.0, 120.0);
    if elapsed >= 50.0 {
        return;
    }
    let age = (elapsed / 44.0).clamp(0.0, 1.0);
    // Explosive initial kinetic launch curve for shrapnel vs slower billowing dust cloud
    let shrap_t = age.powf(0.55);
    let dust_t = age.powf(0.68);
    let dust_alpha = (1.0 - (elapsed / 50.0).powf(1.5)).clamp(0.0, 1.0);

    // 1. Instant kinetic shock flash & jagged radial fracture crack rays on frames 0..10
    if elapsed < 11.0 {
        let f = (1.0 - elapsed / 11.0).clamp(0.0, 1.0);
        radial_glow(
            pix,
            t,
            HALF,
            HALF,
            4.2 + shrap_t * 6.5,
            if is_wood { [224, 182, 118, (165.0 * f) as u8] } else { [242, 236, 220, (175.0 * f) as u8] },
            [180, 170, 152, 0],
        );
        for r in 0..9 {
            let a = (r as f32 * 0.698) + (hash_f(r, seed + 5) - 0.5) * 0.35;
            let len = (6.0 + hash_f(r, seed + 9) * 11.5) * (0.35 + 0.65 * shrap_t);
            stroke_line(
                pix,
                t,
                (HALF + a.cos() * 1.5, HALF + a.sin() * 1.5),
                (HALF + a.cos() * len, HALF + a.sin() * len),
                1.05,
                if is_wood { [186, 146, 92, (215.0 * f) as u8] } else { [230, 224, 210, (220.0 * f) as u8] },
            );
        }
    }

    // 2. Secondary translucent pulverized limestone / wood dust plume expanding behind shrapnel
    for i in 0..7 {
        let ang = (i as f32 * 0.897) + (hash_f(i, seed + 11) - 0.5) * 0.45;
        let reach = (1.8 + hash_f(i, seed + 23) * 8.5) * dust_t;
        let px = HALF + ang.cos() * reach;
        let py = HALF + ang.sin() * reach;
        let rad = (3.6 + hash_f(i, seed + 41) * 3.6) * (0.45 + 0.85 * dust_t);
        let a = ((72.0 + hash_f(i, seed + 71) * 28.0) * dust_alpha).clamp(0.0, 108.0) as u8;
        let col = if is_wood {
            [142, 118, 86, a]
        } else {
            [196, 190, 176, a]
        };
        radial_glow(pix, t, px, py, rad, col, [col[0], col[1], col[2], 0]);
    }

    // 3. 30 FAST-FLYING JAGGED BROKEN ROCK SHRAPNEL / TORN OAK SPLINTERS with ballistic arcs!
    let shard_alpha = (1.0 - (age * 1.05).powi(4)).clamp(0.0, 1.0);
    if shard_alpha <= 0.01 {
        return;
    }
    for i in 0..30 {
        let ang = (i as f32 * (std::f32::consts::TAU / 30.0)) + (hash_f(i, seed + 101) - 0.5) * 0.34;
        // High-speed fast shrapnel flying well beyond the dust cloud!
        let speed = if i < 12 {
            9.5 + hash_f(i, seed + 113) * 16.5 // heavy angular broken rock slabs
        } else {
            14.0 + hash_f(i, seed + 113) * 15.5 // razor-sharp high-velocity rock chips!
        };
        let dist = speed * shrap_t;
        // Ballistic loft + gravity drop so shrapnel genuinely flies up off the impact and falls!
        let loft_peak = 3.5 + hash_f(i, seed + 127) * 6.5;
        let alt = (4.0 * loft_peak * age * (1.0 - age)).max(0.0);
        let gx = HALF + ang.cos() * dist;
        let gy = HALF + ang.sin() * dist;
        let x = gx;
        let y = gy - alt;

        let sz = if i < 10 {
            2.3 + hash_f(i, seed + 139) * 2.1
        } else if i < 20 {
            1.3 + hash_f(i, seed + 139) * 1.2
        } else {
            0.75 + hash_f(i, seed + 139) * 0.85
        };
        let tumble = hash_f(i, seed + 151) * std::f32::consts::TAU
            + age * (6.5 + hash_f(i, seed + 163) * 8.5);

        // Ground shadow offset proportionally to shard height above ground (`alt`)
        if let Some(sh) = PathBuilder::from_circle(gx + 1.2 + alt * 0.25, gy + 1.4 + alt * 0.15, sz * 0.68) {
            fill_rgba(pix, t, &sh, [16, 14, 12, (95.0 * shard_alpha) as u8]);
        }

        // Sharp irregular jagged polygon (5-sided fractured rock / 4-sided jagged timber splinter)
        let mut pb = PathBuilder::new();
        let verts = if is_wood { 4 } else { 5 };
        let mut pts = [(0.0f32, 0.0f32); 5];
        for v in 0..verts {
            let va = tumble + v as f32 * (std::f32::consts::TAU / verts as f32);
            let rx = if is_wood {
                if v % 2 == 0 { sz * 2.8 } else { sz * 0.38 }
            } else {
                // Sharp jagged asymmetrical fractured stone facets!
                let spike = if v % 2 == 0 { 1.35 } else { 0.58 };
                sz * spike * (0.65 + 0.55 * hash_f(i * 7 + v, seed + 173))
            };
            let vx = x + va.cos() * rx;
            let vy = y + va.sin() * rx;
            pts[v as usize] = (vx, vy);
            if v == 0 { pb.move_to(vx, vy); } else { pb.line_to(vx, vy); }
        }
        pb.close();
        if let Some(path) = pb.finish() {
            let a = (255.0 * shard_alpha) as u8;
            let (base_col, hi_col) = if is_wood {
                match i % 3 {
                    0 => ([158, 120, 72, a], [202, 166, 114, a]),
                    1 => ([94, 62, 36, a], [134, 96, 62, a]),
                    _ => ([56, 40, 28, a], [88, 66, 48, a]),
                }
            } else {
                match i % 4 {
                    0 => ([182, 176, 164, a], [228, 224, 212, a]),
                    1 => ([138, 132, 122, a], [186, 180, 168, a]),
                    2 => ([102, 96, 88, a], [148, 142, 132, a]),
                    _ => ([68, 64, 58, a], [112, 106, 98, a]),
                }
            };
            fill_rgba(pix, t, &path, base_col);
            // Sunlit top-left sheared stone facet on larger shrapnel for crisp 3D realism!
            if i < 16 {
                let mut fpb = PathBuilder::new();
                fpb.move_to(x, y);
                fpb.line_to(pts[0].0, pts[0].1);
                fpb.line_to(pts[1].0, pts[1].1);
                fpb.close();
                if let Some(fpath) = fpb.finish() {
                    fill_rgba(pix, t, &fpath, hi_col);
                }
                stroke_path(pix, t, &path, 0.45, [32, 28, 24, (165.0 * shard_alpha) as u8]);
            }
        }
    }
}

/// Translucent smoky burning oil/field fire wisps (zero solid cartoon triangles!).
fn draw_fire(pix: &mut Pixmap, t: Transform, tick: i16, seed: i32) {
    let tf = tick as f32 * 0.24;
    // Delicate rising dark oily smoke wisps
    for i in 0..3 {
        let sway = (tf * 0.7 + i as f32 * 2.1 + seed as f32).sin() * 2.4;
        radial_glow(
            pix,
            t,
            HALF + sway + (i as f32 - 1.0) * 3.0,
            HALF - 6.0 - i as f32 * 2.6,
            6.5 + i as f32 * 1.4,
            [28, 22, 18, 62],
            [28, 22, 18, 0],
        );
    }
    // Translucent ambient oil-fire warmth over ground
    radial_glow(pix, t, HALF, HALF + 1.0, 12.5, [214, 72, 14, 88], [180, 42, 8, 0]);
    // Organic wispy multi-layered translucent flame licks (never opaque solid triangles)
    for i in 0..5 {
        let fi = i as f32;
        let ox = (hash_f(i, seed + 211) - 0.5) * 11.0;
        let oy = (hash_f(i, seed + 223) - 0.5) * 5.0;
        let sway = (tf * (1.1 + fi * 0.17) + fi * 1.9 + seed as f32).sin() * 2.1;
        let rise = 3.5 + ((tf * 1.3 + fi * 2.3).sin() * 0.5 + 0.5) * 4.5;
        radial_glow(
            pix,
            t,
            HALF + ox + sway * 0.5,
            HALF + oy - rise * 0.45,
            4.8 + hash_f(i, seed + 239) * 2.2,
            [244, 118, 22, 152],
            [220, 56, 10, 0],
        );
        radial_glow(
            pix,
            t,
            HALF + ox + sway * 0.75,
            HALF + oy - rise * 0.25,
            2.4 + hash_f(i, seed + 251) * 1.2,
            [255, 224, 122, 178],
            [248, 146, 30, 0],
        );
    }
}

/// Translucent blazing poured oil splash & curling dark pitch flames.
fn draw_oil(pix: &mut Pixmap, t: Transform, tick: i16, seed: i32) {
    let tf = tick as f32 * 0.30;
    // Translucent dark glistening burning pitch slick (terrain stays visible underneath!)
    radial_glow(pix, t, HALF, HALF + 1.0, 13.0, [26, 18, 14, 108], [26, 18, 14, 0]);
    for i in 0..5 {
        let ang = hash_f(i, seed + 307) * std::f32::consts::TAU;
        let d = 2.0 + hash_f(i, seed + 313) * 6.5;
        let sway = (tf + i as f32 * 1.7).sin() * 1.6;
        let px = HALF + ang.cos() * d + sway * 0.4;
        let py = HALF + ang.sin() * d * 0.7 - 1.5;
        radial_glow(pix, t, px, py, 5.2, [238, 92, 16, 142], [190, 40, 8, 0]);
        radial_glow(pix, t, px + sway * 0.3, py - 1.2, 2.5, [255, 218, 112, 165], [248, 132, 24, 0]);
    }
    // Thin oily smoke wisp rising above the splash
    radial_glow(pix, t, HALF + (tf * 0.6).sin() * 2.0, HALF - 7.0, 7.2, [24, 20, 18, 66], [24, 20, 18, 0]);
}

#[cfg(test)]
pub(crate) fn render_debris_preview(ttl: i16, seed: i32, is_wood: bool) -> Pixmap {
    let pw = (STAMP * SCALE) as u32;
    let mut pix = Pixmap::new(pw, pw).unwrap();
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    draw_debris(&mut pix, t, 40 - ttl, ttl, seed, is_wood);
    pix
}

#[cfg(test)]
pub(crate) fn render_boulder_preview(arc: f32, tick: i16) -> Pixmap {
    let pw = (STAMP * SCALE) as u32;
    let mut pix = Pixmap::new(pw, pw).unwrap();
    draw_boulder(&mut pix, 0.85, -0.52, arc, tick);
    pix
}

fn fill_rgba(pix: &mut Pixmap, t: Transform, path: &tiny_skia::Path, rgba: [u8; 4]) {
    let mut p = Paint { anti_alias: true, ..Paint::default() };
    p.set_color(Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]));
    pix.fill_path(path, &p, FillRule::Winding, t, None);
}

fn stroke_path(pix: &mut Pixmap, t: Transform, path: &tiny_skia::Path, width: f32, rgba: [u8; 4]) {
    let mut p = Paint { anti_alias: true, ..Paint::default() };
    p.set_color(Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]));
    let s = Stroke { width, line_cap: LineCap::Round, ..Stroke::default() };
    pix.stroke_path(path, &p, &s, t, None);
}

fn stroke_line(pix: &mut Pixmap, t: Transform, a: (f32, f32), b: (f32, f32), width: f32, rgba: [u8; 4]) {
    let mut pb = PathBuilder::new();
    pb.move_to(a.0, a.1);
    pb.line_to(b.0, b.1);
    if let Some(path) = pb.finish() {
        stroke_path(pix, t, &path, width, rgba);
    }
}

fn radial_glow(pix: &mut Pixmap, t: Transform, cx: f32, cy: f32, r: f32, inner: [u8; 4], outer: [u8; 4]) {
    let Some(path) = PathBuilder::from_circle(cx, cy, r) else { return };
    let paint = Paint {
        anti_alias: true,
        shader: RadialGradient::new(
            Point::from_xy(cx, cy),
            Point::from_xy(cx, cy),
            r.max(0.5),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(inner[0], inner[1], inner[2], inner[3])),
                GradientStop::new(1.0, Color::from_rgba8(outer[0], outer[1], outer[2], outer[3])),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap(),
        ..Paint::default()
    };
    pix.fill_path(&path, &paint, FillRule::Winding, t, None);
}
