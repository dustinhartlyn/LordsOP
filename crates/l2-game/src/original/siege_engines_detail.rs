//! High-resolution 3x top-down orthographic animated siege engines.
//!
//! Styled directly after the classic top-down NW->SE lit craftsmanship of Lords of the Realm II:
//! - Catapult: Heavy weathered oak torsion carriage on 4 solid wooden wheels, diagonal timber
//!   bracing, braided hemp torsion rope skein, iron windlass & gears, tapered oak throwing arm
//!   with leather boulder cup, whip launch & airborne granite boulder.
//! - Siege Tower: Strict top-down timber belfry topped with an overlapping weathered slate-shingle
//!   pitched roof (sunlit NW slope, shaded SE slope), 6 iron-rimmed wheels, rear timber slats,
//!   heraldic side livery, and chained wooden assault draw-ramp dropping onto the battlements.
//! - Battering Ram: Wheeled timber testudo shed draped with stitched patchwork fireproof oxhides,
//!   4 heavy wooden wheels, and a chain-suspended forged-iron pointed ram head slamming forward.
//! - Boiling Oil: Heavy top-down hammered cast-iron cauldron filled with bubbling molten golden-amber
//!   oil, tilting cleanly toward the target facing to pour a blazing deluge over the wall.

use std::cell::RefCell;

use l2_sim::{runner::Fighter, Motion, Troop};
use l2_view::{Canvas, Clip, detail::SCALE, figures::{Colour, Pose}, scene::FIELD_CLIP};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Point,
    RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

use super::art_pack;

const W: usize = 84;
const H: usize = 84;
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

const LIVERY: [[u8; 3]; 6] = [
    [238, 232, 212], // White
    [206, 46, 38],   // Red
    [232, 182, 46],  // Yellow
    [94, 114, 128],  // Black / Iron
    [156, 70, 178],  // Purple
    [46, 112, 214],  // Blue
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
            let s = match kind {
                0 => {
                    let t = (pose.swing as u32) % 36;
                    match t {
                        0..=5 => 2,
                        6..=11 => 3,
                        12..=17 => 4,
                        18..=23 => 5,
                        24..=29 => 0,
                        _ => 1,
                    }
                }
                2 => {
                    let t = (pose.swing as u32) % 36;
                    match t {
                        0..=5 => 3,
                        6..=11 => 4,
                        12..=17 => 5,
                        18..=23 => 0,
                        24..=29 => 1,
                        _ => 2,
                    }
                }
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
    let mut pic = Pixmap::new((W * SCALE) as u32, (H * SCALE) as u32).unwrap();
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
            let mut pic = Pixmap::new((W * SCALE) as u32, (H * SCALE) as u32).unwrap();
            paint_engine(&mut pic, key);
            *entry = Some(Entry { key, pic });
        }
        canvas.blit_detail(entry.as_ref().unwrap().pic.data(), W * SCALE, ox, oy, clip);
    });
}

fn paint_engine(p: &mut Pixmap, k: EngineKey) {
    let cx = W as f32 * 0.5;
    let cy = H as f32 * 0.54;
    let liv = LIVERY[k.team as usize];

    if k.motion == 5 {
        paint_destroyed_engine(p, cx, cy, k.kind, liv, k.step);
        apply_painterly_grain(p, k.kind);
        return;
    }

    match k.kind {
        0 => paint_catapult(p, cx, cy, k.facing, k.motion, k.step, liv),
        1 => paint_siege_tower(p, cx, cy, k.facing, k.motion, k.step, liv),
        2 => paint_battering_ram(p, cx, cy, k.facing, k.motion, k.step, liv),
        _ => paint_boiling_oil(p, cx, cy, k.facing, k.motion, k.step, liv),
    }
    apply_painterly_grain(p, k.kind);
}

/// Modulates opaque engine pixels with subtle painted wood/rock grain & crisp NW->SE directional
/// micro-lighting so engines sit naturally on top-down stone walls and sunlit meadow grass.
fn apply_painterly_grain(p: &mut Pixmap, kind: u8) {
    let pw = p.width() as usize;
    let ph = p.height() as usize;
    let tex = if kind == 1 || kind == 3 {
        art_pack::rock()
    } else {
        art_pack::ui_oak()
    };
    let data = p.data_mut();
    for y in 0..ph {
        let row = y * pw;
        for x in 0..pw {
            let idx = (row + x) * 4;
            let a = data[idx + 3];
            if a < 210 {
                continue;
            }
            let r = data[idx];
            let g = data[idx + 1];
            let b = data[idx + 2];
            // Preserve luminous molten oil / fire sparks untouched
            if r > 225 && g > 130 && b < 110 {
                continue;
            }
            let smp = tex.sample_u8(x as i32, y as i32);
            let lum = (f32::from(smp[0]) * 0.5 + f32::from(smp[1]) * 0.35 + f32::from(smp[2]) * 0.15) / 128.0;
            let grain = 0.88 + 0.24 * lum.clamp(0.4, 1.5);
            // Gentle NW->SE global top-down light slope across the sprite
            let dir = 1.04 - (x as f32 / pw as f32 * 0.05 + y as f32 / ph as f32 * 0.05);
            let k = grain * dir;
            data[idx] = (f32::from(r) * k).clamp(0.0, 255.0) as u8;
            data[idx + 1] = (f32::from(g) * k).clamp(0.0, 255.0) as u8;
            data[idx + 2] = (f32::from(b) * k).clamp(0.0, 255.0) as u8;
        }
    }
}

fn facing_deg(facing: u8) -> f32 {
    (facing & 7) as f32 * 45.0
}

fn make_paint(r: u8, g: u8, b: u8, a: u8) -> Paint<'static> {
    let mut pt = Paint { anti_alias: true, ..Paint::default() };
    pt.set_color_rgba8(r, g, b, a);
    pt
}

fn world_t(cx: f32, cy: f32, deg: f32) -> Transform {
    Transform::from_rotate(deg)
        .post_translate(cx, cy)
        .post_scale(SCALE as f32, SCALE as f32)
}

fn fill_r(p: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, paint: &Paint, t: Transform) {
    if let Some(r) = Rect::from_xywh(x, y, w, h) {
        p.fill_rect(r, paint, t, None);
    }
}

fn fill_c(p: &mut Pixmap, cx: f32, cy: f32, rad: f32, paint: &Paint, t: Transform) {
    if let Some(path) = PathBuilder::from_circle(cx, cy, rad) {
        p.fill_path(&path, paint, FillRule::Winding, t, None);
    }
}

fn stroke_line(
    p: &mut Pixmap,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    width: f32,
    paint: &Paint,
    t: Transform,
) {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y1);
    if let Some(path) = pb.finish() {
        let st = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        p.stroke_path(&path, paint, &st, t, None);
    }
}

fn ground_shadow(p: &mut Pixmap, cx: f32, cy: f32, rx: f32, ry: f32) {
    let Some(path) = PathBuilder::from_circle(0.0, 0.0, 1.0) else { return };
    let o = Point::zero();
    let paint = Paint {
        shader: RadialGradient::new(
            o,
            o,
            1.0,
            vec![
                GradientStop::new(0.0, Color::from_rgba8(10, 14, 10, 175)),
                GradientStop::new(0.68, Color::from_rgba8(10, 14, 10, 112)),
                GradientStop::new(1.0, Color::from_rgba8(10, 14, 10, 0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap(),
        ..Paint::default()
    };
    // Crisp NW->SE offset matching castle wall shadow angle!
    let tr = Transform::from_row(rx, 0.0, 0.0, ry, cx + 6.5, cy + 6.5)
        .post_scale(SCALE as f32, SCALE as f32);
    p.fill_path(&path, &paint, FillRule::Winding, tr, None);
}

fn draw_heavy_wheel(p: &mut Pixmap, wx: f32, wy: f32, w: f32, h: f32, spin: f32, t: Transform) {
    let outline = make_paint(26, 18, 12, 255);
    let tire = make_paint(58, 56, 54, 255);
    let wood = make_paint(138, 96, 54, 255);
    let wood_hi = make_paint(178, 134, 82, 255);
    let iron = make_paint(156, 162, 170, 255);

    fill_r(p, wx - w * 0.5 - 0.7, wy - h * 0.5 - 0.7, w + 1.4, h + 1.4, &outline, t);
    fill_r(p, wx - w * 0.5, wy - h * 0.5, w, h, &tire, t);
    fill_r(p, wx - w * 0.36, wy - h * 0.42, w * 0.72, h * 0.84, &wood, t);
    fill_r(p, wx - w * 0.36, wy - h * 0.42, w * 0.28, h * 0.84, &wood_hi, t);
    let tread1 = wy - h * 0.36 + ((spin * h * 0.72) % (h * 0.72));
    fill_r(p, wx - w * 0.48, tread1 - 0.7, w * 0.96, 1.5, &iron, t);
    let tread2 = wy - h * 0.36 + (((spin + 0.5) * h * 0.72) % (h * 0.72));
    fill_r(p, wx - w * 0.48, tread2 - 0.7, w * 0.96, 1.5, &outline, t);
}

fn draw_chain(p: &mut Pixmap, x0: f32, y0: f32, x1: f32, y1: f32, t: Transform) {
    let dark = make_paint(34, 36, 40, 255);
    let link = make_paint(164, 170, 180, 255);
    stroke_line(p, x0, y0, x1, y1, 2.2, &dark, t);
    let steps = 5;
    for k in 0..=steps {
        let f = k as f32 / steps as f32;
        fill_c(p, x0 + (x1 - x0) * f, y0 + (y1 - y0) * f, 1.0, &link, t);
    }
}

/// 1) CATAPULT (Top-down medieval torsion onager matching `orig_engines.png`):
/// Heavy oak carriage with diagonal timber braces, 4 solid wooden wheels, thick braided rope
/// torsion skein, rear windlass roller, iron corner brackets, and long oak throwing arm + boulder.
fn paint_catapult(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    facing: u8,
    motion: u8,
    step: u8,
    liv: [u8; 3],
) {
    let rumble = if motion == 1 { ((step as f32 * 0.8).sin()) * 0.9 } else { 0.0 };
    let recoil_y = if motion == 3 && step == 3 { 2.6 } else if motion == 3 && step == 4 { 1.1 } else { 0.0 };
    ground_shadow(p, cx, cy, 23.0, 25.0);

    let deg = facing_deg(facing);
    let t = world_t(cx, cy + rumble, deg);

    let outline = make_paint(26, 18, 12, 255);
    let oak_dark = make_paint(76, 48, 24, 255);
    let oak_mid = make_paint(136, 94, 52, 255);
    let oak_hi = make_paint(192, 146, 88, 255);
    let iron = make_paint(72, 76, 84, 255);
    let iron_hi = make_paint(172, 178, 188, 255);
    let rope_dark = make_paint(112, 86, 50, 255);
    let rope_hi = make_paint(208, 178, 124, 255);
    let liv_paint = make_paint(liv[0], liv[1], liv[2], 255);
    let stone_dark = make_paint(108, 110, 114, 255);
    let stone_hi = make_paint(198, 200, 194, 255);
    let spin = if motion == 1 { step as f32 / 8.0 } else { 0.0 };

    // 4 massive solid wooden wheels on iron-bound axles
    for (wx, wy) in [(-17.0, -11.5), (17.0, -11.5), (-17.0, 12.5), (17.0, 12.5)] {
        draw_heavy_wheel(p, wx, wy + recoil_y, 5.8, 11.0, spin, t);
    }
    fill_r(p, -17.5, -13.0 + recoil_y, 35.0, 3.2, &outline, t);
    fill_r(p, -17.5, 11.0 + recoil_y, 35.0, 3.2, &outline, t);

    // Recessed under-chassis deck & diagonal A-frame timber bracing
    fill_r(p, -11.0, -14.0 + recoil_y, 22.0, 29.0, &make_paint(42, 28, 16, 165), t);
    stroke_line(p, -11.0, -14.0 + recoil_y, 11.0, 14.0 + recoil_y, 3.0, &oak_dark, t);
    stroke_line(p, 11.0, -14.0 + recoil_y, -11.0, 14.0 + recoil_y, 3.0, &oak_dark, t);

    // Main heavy longitudinal oak side rails (thick beveled timber beams)
    for sx in [-14.0, 8.6] {
        fill_r(p, sx - 0.8, -19.5 + recoil_y, 7.0, 40.0, &outline, t);
        fill_r(p, sx, -18.8 + recoil_y, 5.4, 38.6, &oak_dark, t);
        fill_r(p, sx + 0.7, -18.0 + recoil_y, 3.8, 37.0, &oak_mid, t);
        fill_r(p, sx + 0.7, -18.0 + recoil_y, 1.5, 37.0, &oak_hi, t);
    }
    // Heavy front & rear timber crossbeams
    for by in [-19.0, 14.5] {
        fill_r(p, -14.8, by - 0.7 + recoil_y, 29.6, 6.4, &outline, t);
        fill_r(p, -14.0, by + recoil_y, 28.0, 5.0, &oak_dark, t);
        fill_r(p, -13.2, by + 0.7 + recoil_y, 26.4, 3.2, &oak_mid, t);
        fill_r(p, -13.2, by + 0.7 + recoil_y, 26.4, 1.2, &oak_hi, t);
    }
    // Iron corner plates & rivets + subtle faction livery bands on rails
    for sx in [-13.6, 10.6] {
        fill_r(p, sx, -3.5 + recoil_y, 3.0, 9.5, &liv_paint, t);
    }
    for (bx, by) in [(-14.0, -19.0), (9.5, -19.0), (-14.0, 15.0), (9.5, 15.0)] {
        fill_r(p, bx, by + recoil_y, 4.5, 4.5, &iron, t);
        fill_c(p, bx + 2.2, by + 2.2 + recoil_y, 1.0, &iron_hi, t);
    }

    // Thick twisted hemp torsion rope skein across the forward chassis
    fill_r(p, -10.5, -5.5 + recoil_y, 21.0, 7.6, &outline, t);
    fill_r(p, -9.8, -4.8 + recoil_y, 19.6, 6.2, &rope_dark, t);
    for k in 0..7 {
        let rx = -8.6 + k as f32 * 2.8;
        stroke_line(p, rx, -4.4 + recoil_y, rx + 1.8, 1.0 + recoil_y, 1.9, &rope_hi, t);
    }

    // Heavy padded upright catching crossbar (forward)
    fill_r(p, -13.8, -13.2 + recoil_y, 27.6, 5.6, &outline, t);
    fill_r(p, -13.0, -12.5 + recoil_y, 26.0, 4.2, &oak_mid, t);
    fill_r(p, -13.0, -12.5 + recoil_y, 26.0, 1.6, &oak_hi, t);
    fill_r(p, -5.0, -12.8 + recoil_y, 10.0, 4.8, &make_paint(78, 52, 32, 255), t);

    // Rear iron windlass roller & tension ratchet wheel
    fill_r(p, -9.5, 11.2 + recoil_y, 19.0, 3.2, &iron, t);
    fill_r(p, -8.5, 11.6 + recoil_y, 17.0, 1.2, &iron_hi, t);
    let crank = if motion == 3 && (step == 0 || step == 1) { 3.5 } else { 0.0 };
    stroke_line(p, 9.5, 12.8 + recoil_y, 15.0, 12.8 - crank + recoil_y, 2.0, &iron_hi, t);

    // Throwing arm + boulder animation
    let (arm_tip_y, has_stone_in_cup, flying_stone_y, dust_burst) = match (motion, step) {
        (3, 0) => (15.0, true, None, false),
        (3, 1) => (19.5, true, None, false),
        (3, 2) => (-5.5, true, None, false),
        (3, 3) => (-18.5, false, Some(-31.0), true),
        (3, 4) => (-13.5, false, Some(-38.0), false),
        (3, 5) => (5.0, true, None, false),
        _ => (13.0, true, None, false),
    };

    if motion == 3 && (step == 2 || step == 3) {
        let streak = make_paint(244, 224, 172, 115);
        stroke_line(p, 0.0, 12.0 + recoil_y, 0.0, arm_tip_y + recoil_y, 5.2, &streak, t);
    }

    // Tapered oak throwing beam anchored in torsion skein
    stroke_line(p, 0.0, -2.0 + recoil_y, 0.0, arm_tip_y + recoil_y, 5.6, &outline, t);
    stroke_line(p, 0.0, -2.0 + recoil_y, 0.0, arm_tip_y + recoil_y, 4.0, &oak_mid, t);
    stroke_line(p, -0.7, -2.0 + recoil_y, -0.7, arm_tip_y + recoil_y, 1.8, &oak_hi, t);

    // Iron-banded spoon cup + textured granite boulder
    fill_c(p, 0.0, arm_tip_y + recoil_y, 5.6, &outline, t);
    fill_c(p, 0.0, arm_tip_y + recoil_y, 4.6, &iron, t);
    fill_c(p, 0.0, arm_tip_y + recoil_y, 3.6, &oak_dark, t);
    if has_stone_in_cup {
        fill_c(p, 0.0, arm_tip_y + recoil_y, 3.5, &stone_dark, t);
        fill_c(p, -1.0, arm_tip_y - 1.0 + recoil_y, 1.9, &stone_hi, t);
    }
    if let Some(sy) = flying_stone_y {
        fill_c(p, 0.0, sy, 4.5, &stone_dark, t);
        fill_c(p, -1.2, sy - 1.2, 2.2, &stone_hi, t);
    }
    if dust_burst {
        let dust = make_paint(232, 214, 174, 155);
        fill_c(p, -7.0, -12.0, 4.2, &dust, t);
        fill_c(p, 7.0, -12.0, 4.2, &dust, t);
        fill_c(p, 0.0, -16.0, 3.5, &dust, t);
    }
}

/// 2) SIEGE TOWER (Strict top-down medieval belfry matching `orig_engines.png`):
/// Overlapping weathered grey slate-shingle pitched roof (sunlit NW slope, shaded SE slope),
/// 6 iron-rimmed wheels along the sides, rear wooden slats & assault ladder, iron draw-chains,
/// and hinged wooden draw-ramp extending forward onto the castle wall!
fn paint_siege_tower(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    facing: u8,
    motion: u8,
    step: u8,
    liv: [u8; 3],
) {
    let rumble = if motion == 1 { ((step as f32 * 0.78).sin()) * 1.0 } else { 0.0 };
    ground_shadow(p, cx + 2.0, cy + 2.0, 26.0, 28.0);

    let deg = facing_deg(facing);
    let t = world_t(cx + rumble, cy, deg);

    let outline = make_paint(24, 18, 14, 255);
    let oak_dark = make_paint(74, 48, 26, 255);
    let oak_mid = make_paint(132, 90, 48, 255);
    let oak_hi = make_paint(184, 138, 82, 255);
    let slate_lit = make_paint(156, 154, 150, 255);
    let slate_mid = make_paint(112, 110, 108, 255);
    let slate_shd = make_paint(72, 70, 72, 255);
    let slate_line = make_paint(44, 42, 44, 255);
    let liv_paint = make_paint(liv[0], liv[1], liv[2], 255);
    let spin = if motion == 1 { step as f32 / 8.0 } else { 0.0 };

    // 6 massive timber wheels (3 per side, like orig_engines.png!)
    for (wx, wy) in [
        (-19.5, -13.0), (19.5, -13.0),
        (-19.5, 0.0),   (19.5, 0.0),
        (-19.5, 13.0),  (19.5, 13.0),
    ] {
        draw_heavy_wheel(p, wx, wy, 5.2, 9.5, spin, t);
    }

    // Hinged iron-bound wooden draw-ramp projecting forward (-Y) onto the castle battlements!
    let ramp_len = match (motion, step) {
        (3, 0) => 7.0,
        (3, 1) => 13.0,
        (3, 2) => 19.0,
        (3, 3) => 24.0,
        (3, 4) | (3, 5) => 26.0,
        _ => 4.5,
    };
    if ramp_len > 4.0 {
        let ry0 = -17.5 - ramp_len;
        fill_r(p, -11.5, ry0 - 0.8, 23.0, ramp_len + 2.5, &outline, t);
        fill_r(p, -10.5, ry0, 21.0, ramp_len + 1.0, &oak_mid, t);
        fill_r(p, -9.8, ry0 + 0.6, 19.6, ramp_len, &oak_hi, t);
        let mut py = -19.5;
        while py > ry0 + 2.0 {
            fill_r(p, -10.0, py, 20.0, 1.4, &oak_dark, t);
            py -= 3.6;
        }
        draw_chain(p, -10.5, -17.0, -10.5, ry0 + 3.0, t);
        draw_chain(p, 10.5, -17.0, 10.5, ry0 + 3.0, t);
        if motion == 3 && (step == 3 || step == 4) {
            let dust = make_paint(232, 214, 174, 170);
            fill_c(p, -8.5, ry0, 4.5, &dust, t);
            fill_c(p, 8.5, ry0, 4.5, &dust, t);
        }
    }

    // Main timber tower chassis & rear exposed plank wall + boarding ladder
    fill_r(p, -17.5, -18.5, 35.0, 39.0, &outline, t);
    fill_r(p, -16.5, -17.5, 33.0, 37.0, &oak_dark, t);
    // Rear timber slats visible behind the pitched shingle roof (bottom edge +Y)
    fill_r(p, -15.0, 10.0, 30.0, 8.5, &oak_mid, t);
    for by in [11.8, 14.2, 16.6] {
        fill_r(p, -15.0, by, 30.0, 1.0, &oak_dark, t);
    }
    // Rear assault ladder rungs
    fill_r(p, -5.5, 11.0, 1.6, 8.0, &oak_hi, t);
    fill_r(p, 3.9, 11.0, 1.6, 8.0, &oak_hi, t);
    for ly in [12.5, 15.0, 17.5] {
        fill_r(p, -4.2, ly, 8.4, 1.1, &oak_hi, t);
    }

    // Top-down pitched grey slate-shingle roof (left sunlit slope, right shaded slope — iconic Lords II!)
    fill_r(p, -17.0, -17.0, 34.0, 28.5, &outline, t);
    fill_r(p, -16.0, -16.0, 16.0, 26.5, &slate_lit, t);
    fill_r(p, 0.0, -16.0, 16.0, 26.5, &slate_shd, t);

    // Individual overlapping weathered stone-slate shingle courses on both slopes
    for row in 0..6 {
        let sy = -15.2 + row as f32 * 4.3;
        fill_r(p, -16.0, sy + 3.4, 32.0, 0.9, &slate_line, t);
        let shift = (row & 1) as f32 * 2.5;
        for col in 0..4 {
            let lx = -15.5 + col as f32 * 4.0 + (shift * 0.5);
            if lx < -1.5 {
                let p_var = if (row + col) % 3 == 0 { &slate_mid } else { &slate_lit };
                fill_r(p, lx, sy, 3.3, 3.3, p_var, t);
            }
            let rx = 1.0 + col as f32 * 3.8 + (shift * 0.4);
            if rx + 3.0 <= 16.0 {
                let p_var = if (row + col) % 2 == 0 { &slate_shd } else { &slate_mid };
                fill_r(p, rx, sy, 3.1, 3.3, p_var, t);
            }
        }
    }

    // Timber roof ridge beam & front iron draw-chain cross-bar
    fill_r(p, -1.8, -16.5, 3.6, 27.5, &oak_dark, t);
    fill_r(p, -1.1, -16.0, 1.6, 26.5, &oak_hi, t);
    draw_chain(p, -12.0, -17.5, 12.0, -17.5, t);

    // Faction heraldic banners/stripes mounted cleanly along left & right eaves
    fill_r(p, -17.4, -8.0, 2.8, 12.0, &liv_paint, t);
    fill_r(p, 14.6, -8.0, 2.8, 12.0, &liv_paint, t);
}

/// 3) BATTERING RAM (Strict top-down patchwork oxhide testudo matching `orig_engines.png`):
/// Stitched fireproof cowhide canopy draped over a pitched timber frame, 4 heavy wheels,
/// and a chain-suspended forged-iron pointed ram head protruding forward with impact sparks!
fn paint_battering_ram(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    facing: u8,
    motion: u8,
    step: u8,
    liv: [u8; 3],
) {
    let rumble = if motion == 1 { ((step as f32 * 0.8).sin()) * 0.9 } else { 0.0 };
    ground_shadow(p, cx, cy, 22.0, 26.0);

    let deg = facing_deg(facing);
    let t = world_t(cx, cy + rumble, deg);

    let outline = make_paint(26, 18, 12, 255);
    let oak_dark = make_paint(74, 46, 22, 255);
    let oak_mid = make_paint(136, 92, 48, 255);
    let oak_hi = make_paint(186, 140, 82, 255);
    let hide_cream = make_paint(214, 188, 138, 255);
    let hide_tan = make_paint(176, 134, 78, 255);
    let hide_russet = make_paint(136, 86, 44, 255);
    let hide_dark = make_paint(92, 60, 32, 255);
    let iron = make_paint(78, 84, 94, 255);
    let iron_hi = make_paint(194, 202, 214, 255);
    let liv_paint = make_paint(liv[0], liv[1], liv[2], 255);
    let spin = if motion == 1 { step as f32 / 8.0 } else { 0.0 };

    // 4 heavy iron-rimmed wooden wheels peeking beneath the oxhide eaves
    for (wx, wy) in [(-16.5, -10.0), (16.5, -10.0), (-16.5, 11.5), (16.5, 11.5)] {
        draw_heavy_wheel(p, wx, wy, 5.2, 10.0, spin, t);
    }

    // Ram beam swing offset (-Y = slamming forward out the front!)
    let (ram_shift, impact_spark) = match (motion, step) {
        (3, 0) => (5.5, false),
        (3, 1) => (8.5, false),
        (3, 2) => (-5.0, false),
        (3, 3) => (-11.5, true),
        (3, 4) => (-4.0, false),
        (3, 5) => (1.0, false),
        (1, s) => (((s as f32 * 0.78).sin()) * 2.0, false),
        _ => (0.0, false),
    };

    // Suspended oak ram log + pointed forged-iron arrowhead ram cap + front chains (like orig_engines.png!)
    fill_r(p, -3.6, -21.0 + ram_shift, 7.2, 39.0, &outline, t);
    fill_r(p, -2.6, -20.5 + ram_shift, 5.2, 38.0, &oak_mid, t);
    fill_r(p, -2.2, -20.5 + ram_shift, 1.8, 38.0, &oak_hi, t);

    // Pointed iron ram head (arrowhead silhouette matching orig_engines.png!)
    let mut head = PathBuilder::new();
    head.move_to(0.0, -29.5 + ram_shift);
    head.line_to(5.8, -20.5 + ram_shift);
    head.line_to(3.8, -18.5 + ram_shift);
    head.line_to(-3.8, -18.5 + ram_shift);
    head.line_to(-5.8, -20.5 + ram_shift);
    head.close();
    if let Some(hp) = head.finish() {
        p.fill_path(&hp, &iron, FillRule::Winding, t, None);
    }
    let mut hlit = PathBuilder::new();
    hlit.move_to(0.0, -28.5 + ram_shift);
    hlit.line_to(-0.2, -19.2 + ram_shift);
    hlit.line_to(-4.6, -20.5 + ram_shift);
    hlit.close();
    if let Some(hp) = hlit.finish() {
        p.fill_path(&hp, &iron_hi, FillRule::Winding, t, None);
    }
    draw_chain(p, -9.0, -17.5, -3.8, -21.0 + ram_shift * 0.65, t);
    draw_chain(p, 9.0, -17.5, 3.8, -21.0 + ram_shift * 0.65, t);

    if impact_spark {
        let flash = make_paint(255, 240, 168, 240);
        let spark = make_paint(255, 166, 48, 225);
        fill_c(p, 0.0, -30.5 + ram_shift, 6.2, &spark, t);
        fill_c(p, 0.0, -30.5 + ram_shift, 3.4, &flash, t);
        for (dx, dy) in [(-7.5, -34.0), (7.5, -34.0), (-9.0, -26.5), (9.0, -26.5)] {
            stroke_line(p, 0.0, -29.5 + ram_shift, dx, dy + ram_shift, 1.8, &flash, t);
        }
    }

    // Pitched timber frame draped in stitched patchwork fireproof cowhides (like orig_engines.png!)
    let jolt = if impact_spark { 1.3 } else { 0.0 };
    fill_r(p, -15.5, -17.5 + jolt, 31.0, 35.0, &outline, t);
    fill_r(p, -14.5, -16.5 + jolt, 14.5, 33.0, &hide_tan, t);
    fill_r(p, 0.0, -16.5 + jolt, 14.5, 33.0, &hide_russet, t);

    // Organic cowhide patchwork blotches (cream, warm tan, dark brown) stitched across the roof
    let patches: &[(f32, f32, f32, f32, &Paint)] = &[
        (-13.5, -15.5, 11.0, 9.5, &hide_cream),
        (-12.0, -2.5, 10.5, 10.0, &hide_russet),
        (-13.8, 8.0, 11.5, 7.5, &hide_cream),
        (1.2, -15.5, 11.8, 10.5, &hide_dark),
        (2.0, -4.0, 11.2, 9.0, &hide_tan),
        (1.0, 6.5, 12.2, 9.0, &hide_dark),
    ];
    for &(px, py, pw, ph, pt) in patches {
        fill_r(p, px, py + jolt, pw, ph, pt, t);
    }
    // Stitched leather seam lines & central oak ridge pole
    for sy in [-5.5, 5.5] {
        stroke_line(p, -14.2, sy + jolt, 14.2, sy + jolt, 1.3, &oak_dark, t);
    }
    fill_r(p, -1.6, -17.0 + jolt, 3.2, 34.0, &oak_dark, t);
    fill_r(p, -1.0, -16.5 + jolt, 1.4, 33.0, &oak_hi, t);

    // Faction heraldic shields / livery trim bolted on both eaves
    for sy in [-9.0, 3.5] {
        fill_r(p, -15.8, sy + jolt, 3.0, 7.0, &liv_paint, t);
        fill_r(p, 12.8, sy + jolt, 3.0, 7.0, &liv_paint, t);
    }
}

/// 4) BOILING OIL CAULDRON (Strict top-down hammered cast-iron pot matching `orig_engines.png`):
/// Thick round black-iron cauldron seen from straight above, filled with bubbling incandescent
/// molten amber-gold oil when idle, tipping along `facing` to pour a blazing oil deluge when attacking!
fn paint_boiling_oil(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    facing: u8,
    motion: u8,
    step: u8,
    liv: [u8; 3],
) {
    ground_shadow(p, cx, cy, 16.5, 16.5);
    let deg = facing_deg(facing);
    let t_dir = world_t(cx, cy, deg);

    let outline = make_paint(16, 16, 18, 255);
    let iron_dark = make_paint(38, 40, 46, 255);
    let iron_mid = make_paint(76, 80, 90, 255);
    let iron_hi = make_paint(156, 162, 174, 255);
    let oil_deep = make_paint(194, 82, 16, 255);
    let oil_hot = make_paint(244, 148, 28, 255);
    let oil_core = make_paint(255, 224, 98, 255);
    let liv_paint = make_paint(liv[0], liv[1], liv[2], 255);

    let flicker = ((step as f32 * 1.6).sin()) * 1.5;
    let pouring = motion == 3 && (step == 1 || step == 2 || step == 3);

    // Blazing liquid boiling oil cascade pouring over the parapet when attacking!
    if pouring {
        let pour_len = if step == 1 { 15.0 } else if step == 2 { 27.0 } else { 31.0 };
        let pour_w = if step == 1 { 8.0 } else { 12.0 };
        fill_r(p, -pour_w * 0.5, -10.0 - pour_len, pour_w, pour_len, &oil_deep, t_dir);
        fill_r(p, -pour_w * 0.36, -10.0 - pour_len * 0.94, pour_w * 0.72, pour_len * 0.90, &oil_hot, t_dir);
        fill_r(p, -pour_w * 0.18, -10.0 - pour_len * 0.86, pour_w * 0.36, pour_len * 0.80, &oil_core, t_dir);
        // Fiery splash puddle at impact tip
        fill_c(p, 0.0, -10.0 - pour_len, 8.5, &oil_deep, t_dir);
        fill_c(p, -2.5, -11.0 - pour_len, 5.8, &oil_hot, t_dir);
        fill_c(p, 2.0, -10.0 - pour_len, 4.2, &oil_core, t_dir);
        if step == 3 {
            let smoke = make_paint(54, 50, 48, 145);
            fill_c(p, -5.0, -15.0 - pour_len, 6.0, &smoke, t_dir);
            fill_c(p, 5.0, -13.0 - pour_len, 5.4, &smoke, t_dir);
        }
    }

    // Iron side carrying handles + subtle faction band
    fill_r(p, -17.5, -2.5, 35.0, 5.0, &outline, t_dir);
    fill_r(p, -16.8, -1.8, 33.6, 3.6, &iron_mid, t_dir);

    // Heavy round top-down cast-iron cauldron body (tilted slightly forward when pouring!)
    let tilt_y = if pouring { -3.5 } else { 0.0 };
    fill_c(p, 0.0, tilt_y, 15.0, &outline, t_dir);
    fill_c(p, 0.0, tilt_y, 13.8, &iron_dark, t_dir);
    // NW specular metallic bevel on the thick rolled cast-iron rim
    fill_c(p, -1.2, tilt_y - 1.2, 12.2, &iron_mid, t_dir);
    fill_c(p, -2.2, tilt_y - 2.2, 10.6, &iron_hi, t_dir);
    fill_c(p, 0.0, tilt_y, 10.4, &iron_dark, t_dir);

    // Bubbling molten golden-amber oil interior (or dark tilted kettle belly when tipped over!)
    let oil_y = if pouring { tilt_y - 3.0 } else { tilt_y };
    fill_c(p, 0.0, oil_y, 9.2, &oil_deep, t_dir);
    fill_c(p, -0.8 + flicker * 0.4, oil_y - 0.6, 7.4, &oil_hot, t_dir);
    fill_c(p, -1.6 + flicker * 0.6, oil_y - 1.4, 4.2, &oil_core, t_dir);
    fill_c(p, 3.2 - flicker * 0.5, oil_y + 2.4, 2.2, &oil_core, t_dir);

    // Small team badge rivet on rear rim so owner is identifiable without breaking realism
    fill_c(p, 0.0, tilt_y + 11.8, 2.8, &outline, t_dir);
    fill_c(p, 0.0, tilt_y + 11.8, 2.0, &liv_paint, t_dir);
}

fn paint_destroyed_engine(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    kind: u8,
    liv: [u8; 3],
    step: u8,
) {
    ground_shadow(p, cx, cy + 2.0, 21.0, 16.0);
    let t = Transform::from_translate(cx, cy).post_scale(SCALE as f32, SCALE as f32);
    let outline = make_paint(26, 20, 16, 255);
    let charred = make_paint(54, 40, 28, 255);
    let wood = make_paint(124, 84, 44, 255);
    let iron = make_paint(74, 78, 86, 255);
    let slate = make_paint(112, 110, 108, 255);
    let liv_paint = make_paint(liv[0], liv[1], liv[2], 215);

    // Splintered charred timbers & scattered wreckage debris
    stroke_line(p, -17.0, 5.0, 15.0, -6.0, 5.0, &outline, t);
    stroke_line(p, -17.0, 5.0, 15.0, -6.0, 3.6, &charred, t);
    stroke_line(p, -13.0, -9.0, 16.0, 9.0, 4.4, &outline, t);
    stroke_line(p, -13.0, -9.0, 16.0, 9.0, 3.2, &wood, t);
    if kind == 3 {
        // Cracked overturned black-iron cauldron + spilled oil scorch
        fill_c(p, 0.0, 2.0, 11.5, &outline, t);
        fill_c(p, -1.0, 1.0, 9.6, &iron, t);
    } else {
        // Broken wheel & scattered shingles/hides
        fill_c(p, -12.0, 9.0, 6.2, &outline, t);
        fill_c(p, -12.0, 9.0, 4.8, &wood, t);
        fill_r(p, 5.0, -4.0, 7.5, 5.0, &slate, t);
        fill_r(p, 3.5, 3.5, 7.0, 4.5, &liv_paint, t);
    }
    if step < 4 {
        let flame = make_paint(244, 128, 30, 215 - step * 35);
        fill_c(p, -2.0, -2.0, 5.8 - step as f32 * 0.6, &flame, t);
    }
    let smoke = make_paint(60, 56, 52, 150u8.saturating_sub(step * 18));
    fill_c(p, 2.0, -8.0 - step as f32 * 2.5, 6.2 + step as f32 * 0.8, &smoke, t);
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
        let cell_w = W * SCALE;
        let cell_h = H * SCALE;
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
            std::fs::write(std::path::PathBuf::from(dir).join("siege_engines_sheet.ppm"), out).unwrap();
        }
    }
}
