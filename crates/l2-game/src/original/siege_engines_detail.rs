//! High-resolution 3x painterly animated siege engines:
//! - Catapult (wheeled torsion onager with spinning spoked wheels, cranking winch,
//!   boulder-loaded spoon arm, violent firing snap & reload cycle)
//! - Siege Tower (multi-story hide-clad timber belfry with top crenellations,
//!   faction shields & fluttering banner, spinning roller wheels, hinged assault ramp)
//! - Battering Ram (pitched timber testudo shed with faction side shields, spinning wheels,
//!   chain-suspended forged-iron ram beam swinging back and slamming forward with impact sparks)
//! - Boiling Oil (riveted cast-iron cauldron over blazing animated charcoal brazier,
//!   simmering molten glow when idle, tilting forward to pour a blazing oil deluge when firing)

use std::cell::RefCell;

use l2_sim::{runner::Fighter, Motion, Troop};
use l2_view::{Canvas, Clip, detail::SCALE, figures::{Colour, Pose}, scene::FIELD_CLIP};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Point,
    RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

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
    [214, 48, 38],   // Red
    [242, 188, 46],  // Yellow
    [98, 120, 134],  // Black / Iron
    [168, 76, 186],  // Purple
    [48, 118, 224],  // Blue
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
            // Smooth 6-frame operating cycle aligned with swing / reload progress
            let s = match kind {
                0 => {
                    // Catapult: 0=wind, 1=cocked, 2=whip launch, 3=crossbar slam, 4=rebound, 5=reload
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
                    // Battering Ram: 0=pullback, 1=max pullback, 2=surge, 3=IMPACT, 4=recoil, 5=reset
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
                _ => {
                    // Siege Tower ramp deployment & Boiling Oil fiery pour
                    ((pose.swing as u32 / 5) % 6) as u8
                }
            };
            (3, s)
        }
        Motion::Dying => (5, (pose.corpse / 4).min(5) as u8),
        _ => {
            // Subtle idle animation (crackling brazier flames for Oil, rippling banner for others)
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

/// Direct preview/test renderer for a single siege engine into a Pixmap (`W*SCALE` x `H*SCALE`).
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
    let cy = H as f32 * 0.56;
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

/// Convert 8-way facing (0=N, 2=E, 4=S, 6=W) to degrees where 0° = pointing North (-Y).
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
                GradientStop::new(0.0, Color::from_rgba8(14, 22, 16, 165)),
                GradientStop::new(0.60, Color::from_rgba8(14, 22, 16, 98)),
                GradientStop::new(1.0, Color::from_rgba8(14, 22, 16, 0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap(),
        ..Paint::default()
    };
    let tr = Transform::from_row(rx, 0.0, 0.0, ry, cx + 4.0, cy + 5.0)
        .post_scale(SCALE as f32, SCALE as f32);
    p.fill_path(&path, &paint, FillRule::Winding, tr, None);
}

fn draw_spoked_wheel(p: &mut Pixmap, wx: f32, wy: f32, w: f32, h: f32, spin: f32, t: Transform) {
    let tire = make_paint(54, 48, 44, 255);
    let rim = make_paint(136, 92, 48, 255);
    let hub = make_paint(176, 180, 188, 255);
    fill_r(p, wx - w * 0.5, wy - h * 0.5, w, h, &tire, t);
    fill_r(p, wx - w * 0.38, wy - h * 0.42, w * 0.76, h * 0.84, &rim, t);
    // Animated rolling tread / spokes shifting along the wheel height
    let stripe_y = wy - h * 0.36 + ((spin * h * 0.72) % (h * 0.72));
    fill_r(p, wx - w * 0.48, stripe_y - 0.8, w * 0.96, 1.8, &hub, t);
    let stripe_y2 = wy - h * 0.36 + (((spin + 0.5) * h * 0.72) % (h * 0.72));
    fill_r(p, wx - w * 0.48, stripe_y2 - 0.8, w * 0.96, 1.8, &tire, t);
}

fn draw_pennant(p: &mut Pixmap, px: f32, py: f32, liv: [u8; 3], wave: f32, t: Transform) {
    let pole = make_paint(194, 174, 128, 255);
    let flag = make_paint(liv[0], liv[1], liv[2], 255);
    let trim = make_paint(244, 212, 112, 255);
    stroke_line(p, px, py, px, py - 12.0, 1.6, &pole, t);
    let mut pb = PathBuilder::new();
    pb.move_to(px, py - 12.0);
    pb.line_to(px + 11.0, py - 9.5 + wave * 1.8);
    pb.line_to(px + 8.5, py - 7.5 + wave * 1.0);
    pb.line_to(px + 11.5, py - 5.5 + wave * 1.4);
    pb.line_to(px, py - 5.0);
    pb.close();
    if let Some(path) = pb.finish() {
        p.fill_path(&path, &flag, FillRule::Winding, t, None);
    }
    fill_c(p, px, py - 12.6, 1.3, &trim, t);
}

/// 1) CATAPULT (Onager): Heavy wheeled oak frame, torsion rope skein, spinning wheels,
/// throwing arm with boulder cup, dramatic whip launch + airborne boulder + dust burst.
fn paint_catapult(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    facing: u8,
    motion: u8,
    step: u8,
    liv: [u8; 3],
) {
    let rumble = if motion == 1 { ((step as f32 * 0.8).sin()) * 1.0 } else { 0.0 };
    let recoil_y = if motion == 3 && step == 3 { 2.8 } else if motion == 3 && step == 4 { 1.2 } else { 0.0 };
    ground_shadow(p, cx, cy + 2.0, 22.0, 24.0);

    let deg = facing_deg(facing);
    let t = world_t(cx, cy + rumble, deg);

    let oak_dark = make_paint(84, 52, 26, 255);
    let oak_mid = make_paint(138, 92, 48, 255);
    let oak_hi = make_paint(182, 134, 78, 255);
    let iron = make_paint(86, 92, 102, 255);
    let iron_hi = make_paint(176, 184, 196, 255);
    let rope = make_paint(198, 168, 114, 255);
    let rope_dark = make_paint(126, 98, 60, 255);
    let liv_paint = make_paint(liv[0], liv[1], liv[2], 255);
    let stone_dark = make_paint(112, 114, 118, 255);
    let stone_hi = make_paint(196, 198, 192, 255);

    let spin = if motion == 1 { step as f32 / 8.0 } else { 0.0 };

    // 4 spoked wheels
    for (wx, wy) in [(-15.5, -10.5), (15.5, -10.5), (-15.5, 11.5), (15.5, 11.5)] {
        draw_spoked_wheel(p, wx, wy + recoil_y, 5.2, 10.0, spin, t);
    }

    // Axles
    fill_r(p, -16.0, -12.0 + recoil_y, 32.0, 3.0, &oak_dark, t);
    fill_r(p, -16.0, 10.0 + recoil_y, 32.0, 3.0, &oak_dark, t);

    // Main heavy longitudinal side rails & cross-beams
    for sx in [-12.5, 7.5] {
        fill_r(p, sx, -17.5 + recoil_y, 5.0, 36.0, &oak_dark, t);
        fill_r(p, sx + 0.8, -16.8 + recoil_y, 3.4, 34.6, &oak_mid, t);
        fill_r(p, sx + 0.8, -16.8 + recoil_y, 1.3, 34.6, &oak_hi, t);
    }
    // Front & rear heavy timber crossbeams
    for by in [-17.5, 13.5] {
        fill_r(p, -13.0, by + recoil_y, 26.0, 5.0, &oak_dark, t);
        fill_r(p, -12.2, by + 0.8 + recoil_y, 24.4, 3.4, &oak_mid, t);
    }
    // Faction livery side plaques + iron corner brackets
    for sx in [-12.8, 9.8] {
        fill_r(p, sx, -5.0 + recoil_y, 3.0, 12.0, &liv_paint, t);
    }
    for (bx, by) in [(-12.5, -17.5), (8.5, -17.5), (-12.5, 14.5), (8.5, 14.5)] {
        fill_r(p, bx, by + recoil_y, 4.0, 4.0, &iron, t);
        fill_c(p, bx + 2.0, by + 2.0 + recoil_y, 0.9, &iron_hi, t);
    }

    // Twisted torsion rope bundle across the middle
    fill_r(p, -9.5, -3.0 + recoil_y, 19.0, 6.5, &rope_dark, t);
    for k in 0..6 {
        let rx = -8.0 + k as f32 * 3.1;
        stroke_line(p, rx, -2.6 + recoil_y, rx + 1.8, 3.0 + recoil_y, 1.8, &rope, t);
    }

    // Elevated padded crossbar frame (forward half, catches the throwing arm)
    fill_r(p, -12.5, -11.5 + recoil_y, 25.0, 4.8, &oak_dark, t);
    fill_r(p, -11.5, -10.8 + recoil_y, 23.0, 3.2, &oak_hi, t);
    // Leather impact pad at center of crossbar
    fill_r(p, -4.5, -11.8 + recoil_y, 9.0, 5.2, &make_paint(68, 42, 24, 255), t);

    // Rear windlass winch & crank handle
    fill_r(p, -8.5, 11.0 + recoil_y, 17.0, 3.0, &iron, t);
    let crank_off = if motion == 3 && (step == 0 || step == 1) { 3.0 } else { 0.0 };
    stroke_line(p, 8.5, 12.5 + recoil_y, 13.5, 12.5 - crank_off + recoil_y, 1.8, &iron_hi, t);

    // Throwing arm + spoon cup + boulder animation!
    // Positive Y = pulled back to rear; Negative Y = whipped forward over crossbar!
    let (arm_tip_y, has_stone_in_cup, flying_stone_y, dust_burst) = match (motion, step) {
        (3, 0) => (14.5, true, None, false),         // Winding back
        (3, 1) => (18.5, true, None, false),         // Cocked fully taut!
        (3, 2) => (-5.0, true, None, false),         // Violent mid-whip snap!
        (3, 3) => (-18.0, false, Some(-30.0), true), // Slammed into crossbar, stone launching!
        (3, 4) => (-13.0, false, Some(-37.0), false),// Rebound, boulder soaring away
        (3, 5) => (4.5, true, None, false),          // Reloading fresh stone
        _ => (12.5, true, None, false),              // Idle / walking loaded
    };

    // Motion streak during whip launch (step 2-3)
    if motion == 3 && (step == 2 || step == 3) {
        let streak = make_paint(246, 224, 168, 125);
        stroke_line(p, 0.0, 12.0 + recoil_y, 0.0, arm_tip_y + recoil_y, 5.5, &streak, t);
    }

    // Thick oak throwing arm pivoted at torsion rope (0, 0)
    stroke_line(p, 0.0, recoil_y, 0.0, arm_tip_y + recoil_y, 4.6, &oak_dark, t);
    stroke_line(p, -0.5, recoil_y, -0.5, arm_tip_y + recoil_y, 2.8, &oak_hi, t);

    // Iron-banded spoon cup at arm tip
    fill_c(p, 0.0, arm_tip_y + recoil_y, 5.2, &iron, t);
    fill_c(p, 0.0, arm_tip_y + recoil_y, 3.8, &oak_dark, t);
    if has_stone_in_cup {
        fill_c(p, 0.0, arm_tip_y + recoil_y, 3.4, &stone_dark, t);
        fill_c(p, -1.0, arm_tip_y - 1.0 + recoil_y, 1.8, &stone_hi, t);
    }
    if let Some(sy) = flying_stone_y {
        fill_c(p, 0.0, sy, 4.2, &stone_dark, t);
        fill_c(p, -1.2, sy - 1.2, 2.1, &stone_hi, t);
    }
    if dust_burst {
        let dust = make_paint(236, 218, 178, 160);
        fill_c(p, -6.5, -11.0, 4.2, &dust, t);
        fill_c(p, 6.5, -11.0, 4.2, &dust, t);
        fill_c(p, 0.0, -15.0, 3.5, &dust, t);
    }

    // Small heraldic pennant on rear post
    let wave = ((step as f32) * 1.5).sin();
    draw_pennant(p, -11.0, 15.0 + recoil_y, liv, wave, Transform::from_translate(cx - 10.0, cy + 10.0).post_scale(SCALE as f32, SCALE as f32));
}

/// 2) SIEGE TOWER: Towering multi-story hide-clad timber belfry with top battlement deck,
/// faction shields, rolling wheels, fluttering pennant, and hinged iron-bound assault ramp.
fn paint_siege_tower(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    facing: u8,
    motion: u8,
    step: u8,
    liv: [u8; 3],
) {
    let sway = if motion == 1 { ((step as f32 * 0.78).sin()) * 1.4 } else { 0.0 };
    ground_shadow(p, cx + 2.0, cy + 3.0, 24.0, 24.0);

    let deg = facing_deg(facing);
    let t_dir = world_t(cx + sway, cy, deg);
    let t_up = Transform::from_translate(cx + sway, cy).post_scale(SCALE as f32, SCALE as f32);

    let oak_dark = make_paint(76, 48, 24, 255);
    let oak_mid = make_paint(132, 88, 46, 255);
    let oak_hi = make_paint(178, 132, 76, 255);
    let hide = make_paint(108, 76, 48, 255);
    let hide_lit = make_paint(146, 108, 68, 255);
    let iron = make_paint(88, 94, 104, 255);
    let iron_hi = make_paint(180, 188, 198, 255);
    let liv_paint = make_paint(liv[0], liv[1], liv[2], 255);
    let spin = if motion == 1 { step as f32 / 8.0 } else { 0.0 };

    // Massive base wheels oriented along facing
    for (wx, wy) in [(-16.0, -12.0), (16.0, -12.0), (-16.0, 12.0), (16.0, 12.0)] {
        draw_spoked_wheel(p, wx, wy, 5.5, 10.5, spin, t_dir);
    }

    // Tall 2.5D upright 3-story timber belfry tower body (always rises vertically upward!)
    // Lower skirt / chassis
    fill_r(p, -15.5, -6.0, 31.0, 24.0, &oak_dark, t_up);
    fill_r(p, -14.0, -4.5, 28.0, 21.0, &hide, t_up);
    // Mid-story tapered walls (fireproof wet-oxhide panels + iron corner bands)
    fill_r(p, -14.5, -19.0, 29.0, 24.0, &oak_dark, t_up);
    fill_r(p, -13.0, -17.5, 26.0, 21.0, &hide_lit, t_up);
    // Vertical timber framing beams & horizontal floor braces
    for bx in [-13.5, -4.5, 4.5, 11.5] {
        fill_r(p, bx, -18.5, 2.2, 34.0, &oak_dark, t_up);
    }
    for by in [-7.0, 4.0, 13.0] {
        fill_r(p, -14.5, by, 29.0, 2.6, &oak_mid, t_up);
        fill_r(p, -14.5, by, 29.0, 1.0, &iron, t_up);
    }
    // Faction heraldic shields mounted along the front parapet!
    for sx in [-9.0, 0.0, 9.0] {
        fill_r(p, sx - 2.8, -15.5, 5.6, 6.8, &iron_hi, t_up);
        fill_r(p, sx - 2.0, -14.7, 4.0, 5.2, &liv_paint, t_up);
    }

    // Top battlemented assault deck + crenellated wooden hoarding merlons
    fill_r(p, -16.0, -28.0, 32.0, 13.0, &oak_dark, t_up);
    fill_r(p, -14.5, -26.5, 29.0, 10.0, &oak_hi, t_up);
    for px in (-12..=12).step_by(4) {
        stroke_line(p, px as f32, -26.5, px as f32, -16.5, 0.9, &oak_dark, t_up);
    }
    for mx in [-16.0, -8.5, -1.0, 6.5, 12.5] {
        fill_r(p, mx, -30.2, 3.8, 3.8, &oak_mid, t_up);
        fill_r(p, mx + 0.5, -29.7, 2.8, 1.4, &oak_hi, t_up);
    }

    // Hinged iron-bound assault draw-ramp attached right to the top battlement edge,
    // visibly swinging outward & downward onto the castle wall during attack frames!
    let t_ramp = world_t(cx + sway, cy - 22.0, deg);
    let ramp_len = match (motion, step) {
        (3, 0) => 5.0,
        (3, 1) => 11.0,
        (3, 2) => 17.5,
        (3, 3) => 22.0,
        (3, 4) | (3, 5) => 24.5,
        _ => 3.5,
    };
    if ramp_len > 4.0 {
        fill_r(p, -10.0, -ramp_len, 20.0, ramp_len + 2.0, &oak_dark, t_ramp);
        fill_r(p, -8.6, -ramp_len + 1.0, 17.2, ramp_len, &oak_hi, t_ramp);
        let mut ry = -3.0;
        while ry > -ramp_len + 2.0 {
            fill_r(p, -8.6, ry, 17.2, 1.5, &oak_dark, t_ramp);
            ry -= 3.8;
        }
        stroke_line(p, -9.6, 0.0, -9.6, -ramp_len * 0.88, 1.5, &iron_hi, t_ramp);
        stroke_line(p, 9.6, 0.0, 9.6, -ramp_len * 0.88, 1.5, &iron_hi, t_ramp);
        if motion == 3 && (step == 3 || step == 4) {
            let dust = make_paint(236, 218, 178, 175);
            fill_c(p, -8.0, -ramp_len, 4.5, &dust, t_ramp);
            fill_c(p, 8.0, -ramp_len, 4.5, &dust, t_ramp);
        }
    }

    // Fluttering faction banner atop the Siege Tower
    let wave = ((step as f32) * 1.4).sin();
    draw_pennant(p, 0.0, -24.0, liv, wave, t_up);
}

/// 3) BATTERING RAM: Wheeled pitched-roof timber testudo shed with faction side shields,
/// chain-suspended forged-iron oak ram beam drawing deep back and slamming forward with sparks!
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
    ground_shadow(p, cx, cy + 2.0, 21.0, 24.0);

    let deg = facing_deg(facing);
    let t = world_t(cx, cy + rumble, deg);

    let oak_dark = make_paint(76, 46, 22, 255);
    let oak_mid = make_paint(136, 90, 46, 255);
    let oak_hi = make_paint(184, 136, 78, 255);
    let roof_lit = make_paint(154, 108, 58, 255);
    let roof_shd = make_paint(102, 66, 34, 255);
    let iron = make_paint(88, 94, 106, 255);
    let iron_hi = make_paint(194, 202, 214, 255);
    let liv_paint = make_paint(liv[0], liv[1], liv[2], 255);
    let spin = if motion == 1 { step as f32 / 8.0 } else { 0.0 };

    // 4 heavy iron-rimmed spoked wheels under the testudo eaves
    for (wx, wy) in [(-15.5, -10.0), (15.5, -10.0), (-15.5, 11.0), (15.5, 11.0)] {
        draw_spoked_wheel(p, wx, wy, 5.0, 9.5, spin, t);
    }

    // Ram beam forward/backward swing offset (negative Y = slamming forward out the front!)
    let (ram_shift, impact_spark) = match (motion, step) {
        (3, 0) => (5.5, false),   // Pulling back
        (3, 1) => (8.5, false),   // Max pullback tension!
        (3, 2) => (-5.0, false),  // Surging forward
        (3, 3) => (-11.5, true),  // FULL EXTENSION IMPACT!
        (3, 4) => (-4.0, false),  // Recoil
        (3, 5) => (1.0, false),   // Reset
        (1, s) => (((s as f32 * 0.78).sin()) * 2.2, false),
        _ => (0.0, false),
    };

    // Massive suspended oak ram log projecting from the front & rear of the shed
    fill_r(p, -3.8, -22.0 + ram_shift, 7.6, 40.0, &oak_dark, t);
    fill_r(p, -2.6, -21.2 + ram_shift, 5.2, 38.4, &oak_mid, t);
    fill_r(p, -2.2, -21.2 + ram_shift, 1.8, 38.4, &oak_hi, t);
    // Forged-iron ram head + iron collar bands at the tip!
    fill_r(p, -5.0, -25.5 + ram_shift, 10.0, 7.5, &iron, t);
    fill_r(p, -4.0, -24.8 + ram_shift, 6.0, 5.8, &iron_hi, t);
    // Iron horns / ram crown bevel
    fill_r(p, -6.2, -22.5 + ram_shift, 2.2, 4.2, &iron_hi, t);
    fill_r(p, 4.0, -22.5 + ram_shift, 2.2, 4.2, &iron_hi, t);

    // Impact sparks & wood/stone splinters right at the ram head on step 3!
    if impact_spark {
        let flash = make_paint(255, 240, 168, 240);
        let spark = make_paint(255, 166, 48, 225);
        fill_c(p, 0.0, -27.5 + ram_shift, 6.5, &spark, t);
        fill_c(p, 0.0, -27.5 + ram_shift, 3.6, &flash, t);
        for (dx, dy) in [(-7.5, -31.0), (7.5, -31.0), (-9.0, -24.0), (9.0, -24.0)] {
            stroke_line(p, 0.0, -26.5 + ram_shift, dx, dy + ram_shift, 1.8, &flash, t);
        }
    }

    // Protective steep-pitched timber testudo shed roof over the ram
    let shed_jolt = if impact_spark { 1.4 } else { 0.0 };
    fill_r(p, -14.5, -16.5 + shed_jolt, 29.0, 33.0, &oak_dark, t);
    // Left sunlit roof slope + right shaded roof slope
    fill_r(p, -13.4, -15.4 + shed_jolt, 13.4, 30.8, &roof_lit, t);
    fill_r(p, 0.0, -15.4 + shed_jolt, 13.4, 30.8, &roof_shd, t);
    // Shingle / hide plank courses across the roof
    for ry in (-12..=12).step_by(5) {
        fill_r(p, -13.4, ry as f32 + shed_jolt, 26.8, 1.2, &oak_dark, t);
    }
    // Iron-strapped central roof ridge beam
    fill_r(p, -2.0, -16.5 + shed_jolt, 4.0, 33.0, &oak_hi, t);
    for by in [-12.0, 0.0, 12.0] {
        fill_r(p, -14.5, by - 1.2 + shed_jolt, 29.0, 2.4, &iron, t);
        fill_c(p, 0.0, by + shed_jolt, 1.2, &iron_hi, t);
    }
    // Faction livery side shields hung along both eaves
    for sy in [-8.0, 4.0] {
        fill_r(p, -14.8, sy + shed_jolt, 3.2, 6.5, &liv_paint, t);
        fill_r(p, 11.6, sy + shed_jolt, 3.2, 6.5, &liv_paint, t);
    }
}

/// 4) BOILING OIL CAULDRON: Riveted cast-iron cauldron over a blazing animated charcoal brazier
/// with simmering heat bubbles when idle and a fiery blazing deluge cascade when pouring!
fn paint_boiling_oil(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    facing: u8,
    motion: u8,
    step: u8,
    liv: [u8; 3],
) {
    ground_shadow(p, cx, cy + 3.0, 17.0, 15.0);
    let deg = facing_deg(facing);
    let t_dir = world_t(cx, cy, deg);
    let t_up = Transform::from_translate(cx, cy).post_scale(SCALE as f32, SCALE as f32);

    let iron_dark = make_paint(44, 46, 52, 255);
    let iron_mid = make_paint(88, 92, 102, 255);
    let iron_hi = make_paint(164, 170, 182, 255);
    let oak = make_paint(136, 88, 44, 255);
    let coal = make_paint(210, 62, 18, 240);
    let flame_orange = make_paint(248, 134, 28, 245);
    let flame_gold = make_paint(255, 224, 96, 250);
    let oil_hot = make_paint(224, 114, 24, 255);
    let liv_paint = make_paint(liv[0], liv[1], liv[2], 255);

    let flicker = ((step as f32 * 1.7).sin()) * 1.6;

    // Blazing charcoal brazier ring underneath
    fill_c(p, 0.0, 6.0, 13.5, &iron_dark, t_up);
    fill_c(p, 0.0, 6.0, 10.5, &coal, t_up);
    for (fx, fy, fr) in [
        (-6.0, 5.0 + flicker * 0.4, 4.2),
        (5.5, 4.5 - flicker * 0.4, 4.0),
        (0.0, 7.5 + flicker * 0.3, 4.5),
    ] {
        fill_c(p, fx, fy, fr, &flame_orange, t_up);
        fill_c(p, fx, fy - 0.8, fr * 0.55, &flame_gold, t_up);
    }

    // Iron tripod frame + oak tipping levers
    stroke_line(p, -14.0, 11.0, -9.0, -4.0, 2.8, &iron_mid, t_up);
    stroke_line(p, 14.0, 11.0, 9.0, -4.0, 2.8, &iron_mid, t_up);
    stroke_line(p, -16.0, -4.0, 16.0, -4.0, 2.6, &oak, t_up);

    // Cauldron tilt & blazing molten pour cascade along facing when attacking!
    let tilt = match (motion, step) {
        (3, 0) => 2.5,
        (3, 1) => 6.0,
        (3, 2) | (3, 3) => 9.5,
        (3, 4) => 4.5,
        _ => 0.0,
    };

    if motion == 3 && (step == 1 || step == 2 || step == 3) {
        let pour_len = if step == 1 { 14.0 } else if step == 2 { 28.0 } else { 32.0 };
        let pour_w = if step == 1 { 7.0 } else { 11.5 };
        // Blazing stream of boiling oil pouring forward over the parapet!
        fill_r(p, -pour_w * 0.5, -8.0 - pour_len, pour_w, pour_len, &flame_orange, t_dir);
        fill_r(p, -pour_w * 0.28, -8.0 - pour_len * 0.92, pour_w * 0.56, pour_len * 0.88, &flame_gold, t_dir);
        // Fiery splash & smoke clouds at impact tip
        fill_c(p, 0.0, -9.0 - pour_len, 8.5, &coal, t_dir);
        fill_c(p, -3.5, -10.0 - pour_len, 6.0, &flame_orange, t_dir);
        fill_c(p, 3.5, -9.0 - pour_len, 5.5, &flame_gold, t_dir);
        if step == 3 {
            let smoke = make_paint(58, 52, 48, 155);
            fill_c(p, -5.0, -14.0 - pour_len, 6.2, &smoke, t_dir);
            fill_c(p, 5.0, -12.0 - pour_len, 5.8, &smoke, t_dir);
        }
    }

    // Riveted cast-iron cauldron body
    let cy_off = -3.0 - tilt * 0.35;
    fill_c(p, 0.0, cy_off, 11.8, &iron_dark, t_up);
    fill_c(p, -1.2, cy_off - 1.2, 9.8, &iron_mid, t_up);
    // Faction shield emblem bolted to the cauldron's front
    fill_r(p, -3.2, cy_off + 2.5, 6.4, 5.5, &iron_hi, t_up);
    fill_r(p, -2.4, cy_off + 3.2, 4.8, 4.0, &liv_paint, t_up);
    // Molten simmering oil rim at top of cauldron
    fill_c(p, 0.0, cy_off - 3.5, 8.4, &iron_hi, t_up);
    fill_c(p, 0.0, cy_off - 3.5, 7.0, &oil_hot, t_up);
    fill_c(p, flicker * 0.7, cy_off - 4.0, 3.4, &flame_gold, t_up);
    // Shimmering heat/steam bubbles rising gently
    let steam = make_paint(236, 228, 212, 120);
    fill_c(p, -3.5 + flicker * 0.5, cy_off - 10.0 - (step % 3) as f32 * 2.2, 2.4, &steam, t_up);
    fill_c(p, 3.5 - flicker * 0.4, cy_off - 13.0 - ((step + 1) % 3) as f32 * 2.0, 2.8, &steam, t_up);
}

fn paint_destroyed_engine(
    p: &mut Pixmap,
    cx: f32,
    cy: f32,
    kind: u8,
    liv: [u8; 3],
    step: u8,
) {
    ground_shadow(p, cx, cy + 4.0, 20.0, 14.0);
    let t = Transform::from_translate(cx, cy).post_scale(SCALE as f32, SCALE as f32);
    let charred = make_paint(54, 38, 26, 255);
    let wood = make_paint(112, 74, 38, 255);
    let iron = make_paint(76, 80, 88, 255);
    let liv_paint = make_paint(liv[0], liv[1], liv[2], 210);

    // Shattered cross-beams & broken wheel debris
    stroke_line(p, -16.0, 4.0, 14.0, -5.0, 4.2, &charred, t);
    stroke_line(p, -12.0, -8.0, 15.0, 9.0, 3.6, &wood, t);
    if kind == 3 {
        // Cracked overturned iron cauldron
        fill_c(p, 0.0, 2.0, 9.5, &iron, t);
    } else {
        fill_c(p, -12.0, 8.0, 5.2, &iron, t);
        fill_r(p, 4.0, -2.0, 7.0, 4.5, &liv_paint, t);
    }
    // Fading fire & rising smoke plumes over the wreckage
    if step < 4 {
        let flame = make_paint(244, 122, 32, 210 - step * 35);
        fill_c(p, -2.0, -2.0, 5.5 - step as f32 * 0.6, &flame, t);
    }
    let smoke = make_paint(64, 60, 56, 150u8.saturating_sub(step * 18));
    fill_c(p, 2.0, -8.0 - step as f32 * 2.5, 6.0 + step as f32 * 0.8, &smoke, t);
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
            // Operating frames 0..=3 must visibly animate!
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
