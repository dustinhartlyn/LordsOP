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
pub(crate) fn draw_missile(canvas: &mut Canvas, m: &Missile, sx: i32, sy: i32) {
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
        3 => draw_boulder(&mut pix, t, vx, vy, arc, m.ticks_flown),
        CLASS_DEBRIS => draw_debris(&mut pix, t, m.ticks_flown, m.ttl),
        CLASS_FIRE => draw_fire(&mut pix, t, m.ticks_flown, m.x as i32 ^ m.y as i32),
        CLASS_OIL => draw_oil(&mut pix, t, m.ticks_flown),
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

fn draw_boulder(pix: &mut Pixmap, t: Transform, vx: f32, vy: f32, arc: f32, tick: i16) {
    let lift = arc * 22.0;
    let cx = HALF;
    let cy = HALF - lift;

    // Ground shadow directly beneath the tumbling boulder (scales with altitude)
    let sh_r = 4.6 + (1.0 - arc) * 2.4;
    radial_glow(
        pix,
        t,
        cx,
        HALF + 3.0,
        sh_r,
        [18, 26, 16, (145.0 - arc * 65.0).clamp(48.0, 145.0) as u8],
        [18, 26, 16, 0],
    );

    // Subtle stone dust trail behind the flying rock
    for i in 1..=3 {
        let d = i as f32 * 4.5;
        radial_glow(
            pix,
            t,
            cx - vx * d,
            cy - vy * d,
            3.2 + i as f32 * 0.7,
            [178, 168, 146, (82 - i * 20).max(16) as u8],
            [178, 168, 146, 0],
        );
    }

    // Faceted tumbling 3D limestone catapult boulder
    let ang = tick as f32 * 0.34;
    let rad = 5.4 + arc * 1.4;
    let mut pb = PathBuilder::new();
    for i in 0..8 {
        let a = ang + i as f32 * (std::f32::consts::TAU / 8.0);
        let r_var = rad * [1.0, 0.86, 1.05, 0.92, 0.98, 0.84, 1.04, 0.90][i];
        let x = cx + a.cos() * r_var;
        let y = cy + a.sin() * r_var;
        if i == 0 { pb.move_to(x, y); } else { pb.line_to(x, y); }
    }
    pb.close();
    if let Some(path) = pb.finish() {
        fill_rgba(pix, t, &path, [132, 124, 108, 255]);
        stroke_path(pix, t, &path, 0.9, [48, 44, 38, 245]);
    }
    // Sunlit upper-left stone facet + shaded lower-right underside
    if let Some(hi) = PathBuilder::from_circle(cx - rad * 0.28, cy - rad * 0.28, rad * 0.48) {
        fill_rgba(pix, t, &hi, [202, 194, 172, 225]);
    }
    if let Some(lo) = PathBuilder::from_circle(cx + rad * 0.25, cy + rad * 0.28, rad * 0.42) {
        fill_rgba(pix, t, &lo, [78, 72, 62, 165]);
    }
}

fn draw_debris(pix: &mut Pixmap, t: Transform, tick: i16, ttl: i16) {
    let fade = (f32::from(ttl) / 40.0).clamp(0.15, 1.0);
    radial_glow(
        pix,
        t,
        HALF,
        HALF,
        12.0,
        [168, 158, 138, (125.0 * fade) as u8],
        [140, 132, 114, 0],
    );
    for i in 0..6 {
        let a = i as f32 * 1.05 + tick as f32 * 0.12;
        let d = 3.0 + (i as f32 * 1.7) + (1.0 - fade) * 5.0;
        let x = HALF + a.cos() * d;
        let y = HALF + a.sin() * d * 0.7;
        if let Some(chip) = PathBuilder::from_circle(x, y, 1.8) {
            fill_rgba(pix, t, &chip, [142, 134, 116, (235.0 * fade) as u8]);
        }
    }
}

fn draw_fire(pix: &mut Pixmap, t: Transform, tick: i16, seed: i32) {
    let flick = ((tick as f32 * 0.45 + seed as f32).sin()) * 1.6;
    // Soft dark rising smoke plume
    radial_glow(pix, t, HALF + flick * 0.5, HALF - 8.5, 9.5, [48, 42, 38, 135], [48, 42, 38, 0]);
    // Outer warm firelight halo
    radial_glow(pix, t, HALF, HALF, 10.5, [242, 106, 24, 175], [242, 64, 12, 0]);
    // Three dancing flame tongues
    for (ox, oy, h) in [(-3.0, 1.0, 7.5), (0.0, 0.0, 10.5), (3.2, 1.5, 6.8)] {
        let sway = ((tick as f32 * 0.6 + ox + seed as f32).sin()) * 1.5;
        let mut pb = PathBuilder::new();
        pb.move_to(HALF + ox - 2.6, HALF + oy + 2.0);
        pb.quad_to(HALF + ox - 2.2, HALF + oy - h * 0.5, HALF + ox + sway, HALF + oy - h);
        pb.quad_to(HALF + ox + 2.2, HALF + oy - h * 0.5, HALF + ox + 2.6, HALF + oy + 2.0);
        pb.close();
        if let Some(p) = pb.finish() {
            fill_rgba(pix, t, &p, [246, 124, 26, 235]);
        }
    }
    radial_glow(pix, t, HALF + flick * 0.3, HALF - 1.5, 3.6, [255, 244, 172, 245], [255, 180, 48, 0]);
}

fn draw_oil(pix: &mut Pixmap, t: Transform, tick: i16) {
    let pulse = ((tick as f32 * 0.5).sin()) * 1.2;
    radial_glow(pix, t, HALF, HALF, 9.0 + pulse, [36, 28, 22, 220], [36, 28, 22, 0]);
    radial_glow(pix, t, HALF, HALF - 1.0, 5.2, [248, 132, 32, 225], [248, 72, 14, 0]);
    radial_glow(pix, t, HALF, HALF - 1.5, 2.2, [255, 232, 140, 240], [255, 160, 40, 0]);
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
