//! Articulated high-resolution AoE2/EE medieval soldiers and siege engines.
//!
//! Features true 16-direction target aiming, weapon-authentic melee & ranged
//! choreography, and realistic per-troop defensive stances:
//! - Archers & Crossbowmen aim directly at their target when shooting; in
//!   hand-to-hand melee they sling their bow/crossbow across their back, draw
//!   a forged combat knife & small round buckler, and raise the buckler high
//!   when defending.
//! - Peasants grip their pitchfork like a two-handed spear thrusting straight
//!   along the target vector, and hold it cross-body in a staff parry when defending.
//! - Macemen wind high overhead and pound down hard onto their opponent, raising
//!   their iron-bossed buckler high when defending.
//! - Pikemen drive deep two-handed spear thrusts straight along the target axis,
//!   and drop into a braced defensive pike guard when defending.
//! - Swordsmen deliver targeted slashes & lunges and lock their kite shield
//!   forward with sword in high parry when defending.
//! - Mounted Knights couch their lance straight at the target and angle their
//!   heraldic kite shield across their flank when defending.

use std::cell::RefCell;
use std::f32::consts::TAU;

use l2_sim::{facing::FACING_DELTA, runner::Fighter, Motion, Troop};
use l2_view::{Canvas, Clip, detail::SCALE, figures::{Colour, Pose}, scene::FIELD_CLIP};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, Paint, PathBuilder, Pixmap, Point, RadialGradient,
    SpreadMode, Stroke, Transform,
};

use super::art_pack;

const W: usize = 64;
const H: usize = 64;
const MAP_W: usize = 36;
const MAP_H: usize = 36;
const CELL: usize = 128;
const CACHE: usize = 2048;
const MAP_CACHE: usize = 512;
type Rgb = [u8; 3];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    troop: Troop,
    team: Colour,
    /// 16-way compass aim direction (0 = East, 4 = South, 8 = West, 12 = North)
    aim16: u8,
    motion: u8,
    step: u8,
    combo: u8,
}

struct Entry {
    key: Key,
    pic: Pixmap,
}

thread_local! {
    static ATLAS: RefCell<[Option<Entry>; CACHE]> = const { RefCell::new([const { None }; CACHE]) };
    static MAP_ATLAS: RefCell<[Option<Entry>; MAP_CACHE]> = const { RefCell::new([const { None }; MAP_CACHE]) };
}

/// Quantize a `(dx, dy)` vector to 16 crisp compass directions (0=E, 4=S, 8=W, 12=N).
#[inline]
fn quantize_aim16(dx: f32, dy: f32) -> u8 {
    let ang = dy.atan2(dx).rem_euclid(TAU);
    ((ang / TAU * 16.0).round() as u8) & 15
}

/// Convert legacy 8-way `facing` (0=N, 1=NE, 2=E, 3=SE, 4=S, 5=SW, 6=W, 7=NW) to `aim16`.
#[inline]
fn facing_to_aim16(facing: u8) -> u8 {
    let (u, v) = FACING_DELTA[(facing & 7) as usize];
    quantize_aim16(u as f32, v as f32)
}

pub(crate) fn draw_troop(
    canvas: &mut Canvas,
    fighter: &Fighter,
    team: Colour,
    pose: Pose,
    tick: u32,
    aim_delta: Option<(i32, i32)>,
    (x, y): (i32, i32),
) {
    let (motion, step, combo) = match fighter.anim {
        Motion::Idle => {
            let idle_step = ((tick / 20 + pose.index as u32 * 3) % 4) as u8;
            (0, idle_step, (pose.index as u8) & 3)
        }
        Motion::Walking => (1, (pose.phase / 4) % 8, 0),
        Motion::Attacking => {
            if pose.defending {
                let guard_step = ((tick / 14 + pose.index as u32) % 4) as u8;
                (6, guard_step, ((pose.index as u32 + tick / 40) & 1) as u8)
            } else {
                // Map the simulation's full 40-tick melee exchange cycle (0.64 s at 62.5 FPS)
                // with deliberate wind-up, crisp impact, and grounded recovery — never fast-forward!
                let t = pose.phase % 40;
                let s = match t {
                    0..=7 => 0,
                    8..=15 => 1,
                    16..=21 => 2,
                    22..=28 => 3,
                    29..=34 => 4,
                    _ => 5,
                };
                let cycle = tick / 40;
                let c = (((pose.index as u32).wrapping_mul(7).wrapping_add(cycle))
                    ^ ((cycle / 3).wrapping_mul(5)))
                    & 3;
                (2, s, c as u8)
            }
        }
        Motion::Shooting => {
            // Map the full ~60-80 tick reload_counter cleanly:
            // reload_counter resets to 0 on the exact tick a missile fires!
            let s = match pose.swing {
                0..=9 => 4,   // crisp release / recoil follow-through
                10..=19 => 5, // recover / reach for next arrow or bolt
                20..=31 => 0, // nock arrow / load crossbow
                32..=43 => 1, // raise & half-draw toward target
                44..=53 => 2, // full draw steady aim straight at target
                _ => 3,       // locked full draw right before firing
            };
            (3, s, ((pose.index as u32 + tick / 48) & 1) as u8)
        }
        Motion::Shovelling => (4, ((pose.phase % 36) / 6) as u8, 0),
        Motion::Dying => {
            // Fall over over the first ~14 ticks, lie flat on the ground for ~50 ticks,
            // then fade cleanly away over the final ~16 ticks before the corpse clears!
            let s = match pose.corpse {
                0..=3 => 0,
                4..=8 => 1,
                9..=14 => 2,
                15..=64 => 3,
                65..=73 => 4,
                _ => 5,
            };
            (5, s, (pose.index as u8) & 1)
        }
    };

    let fallback_facing = match fighter.anim {
        Motion::Walking | Motion::Dying | Motion::Shovelling => fighter.facing,
        Motion::Idle if fighter.troop == Troop::Knights => fighter.facing,
        _ => fighter.facing_drawn,
    } & 7;

    let aim16 = match aim_delta {
        Some((dx, dy)) if (dx | dy) != 0 && matches!(fighter.anim, Motion::Attacking | Motion::Shooting) => {
            quantize_aim16(dx as f32, dy as f32)
        }
        _ => facing_to_aim16(fallback_facing),
    };

    let key = Key { troop: fighter.troop, team, aim16, motion, step, combo };
    draw_cached_clipped(canvas, key, x - 16, y - 24, FIELD_CLIP);
}

/// Draw a full-scale high-res troop sprite clipped to a custom viewport (used by skirmish/UI panels).
pub(crate) fn draw_map_troop(
    canvas: &mut Canvas,
    troop: Troop,
    shield: u8,
    facing: u8,
    phase: u8,
    (cx, cy): (i32, i32),
    clip: Clip,
) {
    let team = match shield {
        1 => Colour::Red,
        2 => Colour::Yellow,
        3 => Colour::Black,
        4 => Colour::Purple,
        5 => Colour::Blue,
        _ => Colour::White,
    };
    let moving = phase != 0;
    let key = Key {
        troop,
        team,
        aim16: facing_to_aim16(facing),
        motion: if moving { 1 } else { 0 },
        step: if moving { phase % 8 } else { 0 },
        combo: 0,
    };
    draw_cached_clipped(canvas, key, cx - 32, cy - 46, clip);
}

/// Draw a campaign-map miniature troop sprite (proportionally scaled to map tiles & buildings),
/// standing completely still (`motion = 0, step = 0`) when stationary and marching only when moving.
pub(crate) fn draw_map_troop_posed(
    canvas: &mut Canvas,
    troop: Troop,
    shield: u8,
    facing: u8,
    moving: bool,
    phase: u8,
    (cx, cy): (i32, i32),
    clip: Clip,
) {
    let team = match shield {
        1 => Colour::Red,
        2 => Colour::Yellow,
        3 => Colour::Black,
        4 => Colour::Purple,
        5 => Colour::Blue,
        _ => Colour::White,
    };
    let key = Key {
        troop,
        team,
        aim16: facing_to_aim16(facing),
        motion: if moving { 1 } else { 0 },
        step: if moving { phase % 8 } else { 0 },
        combo: 0,
    };
    draw_cached_mini_clipped(canvas, key, cx - 18, cy - 27, clip);
}

#[cfg(test)]
pub(crate) fn draw_shovelling_preview(
    canvas: &mut Canvas,
    troop: Troop,
    team: Colour,
    facing: u8,
    step: u8,
    (cx, cy): (i32, i32),
    clip: Clip,
) {
    let key = Key {
        troop,
        team,
        aim16: facing_to_aim16(facing),
        motion: 4,
        step: step % 6,
        combo: 0,
    };
    draw_cached_clipped(canvas, key, cx - 32, cy - 46, clip);
}

#[cfg(test)]
pub(crate) fn draw_dying_preview(
    canvas: &mut Canvas,
    troop: Troop,
    team: Colour,
    facing: u8,
    step: u8,
    (cx, cy): (i32, i32),
    clip: Clip,
) {
    let key = Key {
        troop,
        team,
        aim16: facing_to_aim16(facing),
        motion: 5,
        step: step.min(5),
        combo: 0,
    };
    draw_cached_clipped(canvas, key, cx - 32, cy - 46, clip);
}

#[cfg(test)]
pub(crate) fn draw_action_preview(
    canvas: &mut Canvas,
    troop: Troop,
    team: Colour,
    facing: u8,
    motion: u8,
    step: u8,
    (cx, cy): (i32, i32),
    clip: Clip,
) {
    let key = Key {
        troop,
        team,
        aim16: facing_to_aim16(facing),
        motion,
        step,
        combo: 0,
    };
    draw_cached_clipped(canvas, key, cx - 32, cy - 46, clip);
}

fn downsample_pixmap(src: &Pixmap, dst: &mut Pixmap) {
    let sw = src.width() as usize;
    let sh = src.height() as usize;
    let dw = dst.width() as usize;
    let dh = dst.height() as usize;
    let sdata = src.data();
    let ddata = dst.data_mut();
    let sx_scale = sw as f32 / dw as f32;
    let sy_scale = sh as f32 / dh as f32;
    for dy in 0..dh {
        let sy0 = dy as f32 * sy_scale;
        let sy1 = (dy + 1) as f32 * sy_scale;
        let iy_min = (sy0.floor() as usize).min(sh - 1);
        let iy_max = (sy1.ceil() as usize).min(sh);
        for dx in 0..dw {
            let sx0 = dx as f32 * sx_scale;
            let sx1 = (dx + 1) as f32 * sx_scale;
            let ix_min = (sx0.floor() as usize).min(sw - 1);
            let ix_max = (sx1.ceil() as usize).min(sw);
            let mut acc = [0.0f32; 4];
            let mut wsum = 0.0f32;
            for iy in iy_min..iy_max {
                let wy = (sy1.min((iy + 1) as f32) - sy0.max(iy as f32)).max(0.0);
                let row = iy * sw;
                for ix in ix_min..ix_max {
                    let wx = (sx1.min((ix + 1) as f32) - sx0.max(ix as f32)).max(0.0);
                    let w = wx * wy;
                    if w <= 0.0 {
                        continue;
                    }
                    let o = (row + ix) * 4;
                    acc[0] += f32::from(sdata[o]) * w;
                    acc[1] += f32::from(sdata[o + 1]) * w;
                    acc[2] += f32::from(sdata[o + 2]) * w;
                    acc[3] += f32::from(sdata[o + 3]) * w;
                    wsum += w;
                }
            }
            let out = (dy * dw + dx) * 4;
            if wsum > 0.0 {
                let inv = 1.0 / wsum;
                let a = (acc[3] * inv).round().clamp(0.0, 255.0) as u8;
                ddata[out] = (acc[0] * inv).round().clamp(0.0, f32::from(a)) as u8;
                ddata[out + 1] = (acc[1] * inv).round().clamp(0.0, f32::from(a)) as u8;
                ddata[out + 2] = (acc[2] * inv).round().clamp(0.0, f32::from(a)) as u8;
                ddata[out + 3] = a;
            } else {
                ddata[out..out + 4].fill(0);
            }
        }
    }
}

fn draw_cached_mini_clipped(canvas: &mut Canvas, key: Key, ox: i32, oy: i32, clip: Clip) {
    if !canvas.has_detail() {
        return;
    }
    let slot = (key.troop as usize * 1021
        ^ key.team as usize * 6791
        ^ key.aim16 as usize * 31
        ^ key.motion as usize * 389
        ^ key.step as usize * 131
        ^ key.combo as usize * 53)
        & (MAP_CACHE - 1);
    MAP_ATLAS.with_borrow_mut(|map_atlas| {
        let entry = &mut map_atlas[slot];
        let needs_build = match entry {
            Some(prior) => prior.key != key,
            None => true,
        };
        if needs_build {
            let full_slot = (key.troop as usize * 1021
                ^ key.team as usize * 6791
                ^ key.aim16 as usize * 31
                ^ key.motion as usize * 389
                ^ key.step as usize * 131
                ^ key.combo as usize * 53)
                & (CACHE - 1);
            ATLAS.with_borrow_mut(|atlas| {
                let full_entry = &mut atlas[full_slot];
                if let Some(prior) = full_entry {
                    if prior.key != key {
                        prior.pic.data_mut().fill(0);
                        paint(&mut prior.pic, key);
                        prior.key = key;
                    }
                } else {
                    let mut pic = Pixmap::new((W * SCALE) as u32, (H * SCALE) as u32).unwrap();
                    paint(&mut pic, key);
                    *full_entry = Some(Entry { key, pic });
                }
                let src = &full_entry.as_ref().unwrap().pic;
                if let Some(prior) = entry {
                    downsample_pixmap(src, &mut prior.pic);
                    prior.key = key;
                } else {
                    let mut mini = Pixmap::new((MAP_W * SCALE) as u32, (MAP_H * SCALE) as u32).unwrap();
                    downsample_pixmap(src, &mut mini);
                    *entry = Some(Entry { key, pic: mini });
                }
            });
        }
        canvas.blit_detail(entry.as_ref().unwrap().pic.data(), MAP_W * SCALE, ox, oy, clip);
    });
}

fn draw_cached_clipped(canvas: &mut Canvas, key: Key, ox: i32, oy: i32, clip: Clip) {
    if !canvas.has_detail() {
        return;
    }
    let slot = (key.troop as usize * 1021
        ^ key.team as usize * 6791
        ^ key.aim16 as usize * 31
        ^ key.motion as usize * 389
        ^ key.step as usize * 131
        ^ key.combo as usize * 53)
        & (CACHE - 1);
    ATLAS.with_borrow_mut(|atlas| {
        let entry = &mut atlas[slot];
        if let Some(prior) = entry {
            if prior.key != key {
                prior.pic.data_mut().fill(0);
                paint(&mut prior.pic, key);
                prior.key = key;
            }
        } else {
            let mut pic = Pixmap::new((W * SCALE) as u32, (H * SCALE) as u32).unwrap();
            paint(&mut pic, key);
            *entry = Some(Entry { key, pic });
        }
        canvas.blit_detail(entry.as_ref().unwrap().pic.data(), W * SCALE, ox, oy, clip);
    });
}

// Historically grounded weathered medieval heraldic wool & linen dyes
// (harmonized with the photorealistic stone masonry, weathered oak siege engines & turf):
// 0 Unbleached Linen White, 1 Madder Crimson, 2 Ochre Gold, 3 Weathered Iron Slate, 4 Tyrian Plum, 5 Woad Royal Blue
const LIVERY: [Rgb; 6] = [
    [214, 206, 186],
    [168, 42, 34],
    [196, 148, 44],
    [88, 104, 118],
    [126, 56, 136],
    [46, 92, 162],
];

fn troop_slot(troop: Troop) -> Option<usize> {
    match troop {
        Troop::Peasants => Some(0),
        Troop::Archers => Some(1),
        Troop::Crossbowmen => Some(2),
        Troop::Pikemen => Some(3),
        Troop::Macemen => Some(4),
        Troop::Swordsmen => Some(5),
        Troop::Knights => Some(6),
        _ => None,
    }
}

fn engine_slot(troop: Troop) -> Option<usize> {
    match troop {
        Troop::Catapults => Some(0),
        Troop::SiegeTowers => Some(1),
        Troop::BatteringRams => Some(2),
        Troop::Oil => Some(3),
        _ => None,
    }
}

/// Articulated pose for a soldier (angles in degrees, offsets in logical pixels in local facing space).
#[derive(Clone, Copy, Default)]
struct RigPose {
    body_dx: f32,
    body_dy: f32,
    body_deg: f32,
    back_leg_deg: f32,
    back_leg_dy: f32,
    front_leg_deg: f32,
    front_leg_dy: f32,
    shield_dx: f32,
    shield_dy: f32,
    shield_deg: f32,
    weapon_dx: f32,
    weapon_dy: f32,
    weapon_deg: f32,
    bow_draw: f32,     // 0..1 string draw for Archer (draws live bowstring + arrow!)
    bolt_loaded: bool, // Draw loaded steel quarrel on Crossbow while aiming
    ranged_melee: bool, // Archer/Crossbowman in close combat: bow/xbow on back, knife + buckler out!
    dim: f32,
}

/// Compute authentic target-directed rig poses for all 7 medieval troop types.
/// `pitch_deg` is the vertical elevation angle to the target in local facing-forward space:
///   `-76°` = straight North, `-45°` = NE/NW, `0°` = East/West, `+45°` = SE/SW, `+76°` = straight South.
fn compute_rig_pose(troop: Troop, k: Key, pitch_deg: f32) -> RigPose {
    let mut r = RigPose { dim: 1.0, ..RigPose::default() };
    let mounted = troop == Troop::Knights;
    // Anatomically clamped vertical aim cones so weapons and elbows NEVER invert overhead or
    // point backward behind a soldier's knees when fighting straight North or South!
    let melee_pitch = (pitch_deg * 0.34).clamp(-24.0, 24.0);
    let xbow_pitch = (pitch_deg * 0.36).clamp(-26.0, 26.0);
    let bow_pitch = (pitch_deg * 0.22).clamp(-16.0, 16.0);
    let (p_sin, p_cos) = melee_pitch.to_radians().sin_cos();
    let (x_sin, x_cos) = xbow_pitch.to_radians().sin_cos();

    // Rest carry angles (matching each weapon's native sprite orientation in soldiers-parts.qoi)
    let rest_w_deg = match troop {
        Troop::Peasants => 18.0,    // pitchfork upright slightly forward
        Troop::Archers => -8.0,     // longbow held at ease
        Troop::Crossbowmen => 16.0, // crossbow carried angled slightly down
        Troop::Pikemen => -48.0,    // pike carried angled upward on shoulder
        Troop::Macemen => 18.0,     // morningstar held upright at ready
        Troop::Swordsmen => 24.0,   // broadsword held ready
        Troop::Knights => 22.0,     // lance carried angled upward (Knight faces left natively!)
        _ => 0.0,
    };
    r.weapon_deg = rest_w_deg;

    match k.motion {
        0 => {
            // Idle: alive subtle breathing & ready stance
            let breath = [0.0, -0.35, -0.5, -0.2][k.step as usize % 4];
            r.body_dy = breath;
            r.weapon_dy = breath * 0.8;
            r.weapon_deg = rest_w_deg + breath * 3.5;
            r.shield_dy = breath * 0.6;
        }
        1 => {
            // Walking / Galloping: smooth 8-frame articulated stride
            let theta = (k.step as f32 / 8.0) * TAU;
            let (s, c) = theta.sin_cos();
            if mounted {
                let s_hind = (theta + 1.85).sin();
                let c_hind = (theta + 1.85).cos();
                r.front_leg_deg = s * 34.0;
                r.front_leg_dy = (-c).max(0.0) * -2.2;
                r.back_leg_deg = s_hind * 30.0;
                r.back_leg_dy = (-c_hind).max(0.0) * -1.8;
                r.body_dy = -s.max(0.0) * 1.9;
                r.body_deg = (theta + 0.5).sin() * 6.5;
                r.weapon_deg = 16.0 + r.body_deg * 0.6;
                r.shield_dy = r.body_dy * 0.7;
            } else {
                r.back_leg_deg = -s * 28.0;
                r.back_leg_dy = (-c).max(0.0) * -2.2;
                r.front_leg_deg = s * 28.0;
                r.front_leg_dy = c.max(0.0) * -2.2;
                r.body_dy = -(s.abs()) * 1.1;
                r.body_deg = 5.0 + s * 2.5;
                r.shield_dx = -s * 1.4;
                r.shield_dy = r.body_dy;
                r.weapon_dx = s * 1.8;
                r.weapon_dy = r.body_dy;
                r.weapon_deg = rest_w_deg + s * 10.0;
            }
        }
        2 => {
            // Target-directed, weapon-authentic melee attacks!
            let i = (k.step as usize) % 6;
            match troop {
                Troop::Peasants => {
                    // PEASANT: Uses pitchfork strictly as a TWO-HANDED SPEAR thrusting straight at the target!
                    // Native pitchfork points UP (-90°), so +90° + melee_pitch points tines at target!
                    let spear_ang = 90.0 + melee_pitch;
                    match k.combo & 1 {
                        0 => {
                            // Committed two-handed spear lunge straight along target vector
                            let thrust = [-1.0, -2.6, 5.2, 6.2, 2.8, 0.0][i];
                            let ang_var = [-8.0, -4.0, 0.0, 0.0, 2.0, -6.0][i];
                            r.weapon_deg = spear_ang + ang_var;
                            r.weapon_dx = 7.4 + thrust * p_cos;
                            r.weapon_dy = 1.6 + thrust * p_sin;
                            r.body_deg = [-4.0, -8.0, 14.0, 16.0, 8.0, 1.0][i];
                            r.body_dx = [-0.8, -1.8, 3.4, 3.8, 1.6, 0.0][i] * p_cos.max(0.5);
                            r.body_dy = [0.0, 0.0, 1.0, 1.2, 0.5, 0.0][i] * p_sin;
                            r.front_leg_deg = [-4.0, -10.0, 26.0, 28.0, 14.0, 4.0][i];
                            r.back_leg_deg = [4.0, 10.0, -24.0, -26.0, -12.0, -4.0][i];
                        }
                        _ => {
                            // Rapid two-handed pitchfork double-jab directly toward target!
                            let thrust = [-2.0, 4.8, -1.0, 6.0, 2.6, -0.4][i];
                            r.weapon_deg = spear_ang + [-5.0, 0.0, -4.0, 2.0, 0.0, -6.0][i];
                            r.weapon_dx = 7.4 + thrust * p_cos;
                            r.weapon_dy = 1.6 + thrust * p_sin;
                            r.body_deg = [-3.0, 11.0, 2.0, 15.0, 7.0, 1.0][i];
                            r.body_dx = [-0.8, 2.4, 0.0, 3.4, 1.4, 0.0][i] * p_cos.max(0.5);
                            r.front_leg_deg = [0.0, 18.0, 6.0, 24.0, 12.0, 2.0][i];
                            r.back_leg_deg = [0.0, -16.0, -6.0, -22.0, -10.0, -2.0][i];
                        }
                    }
                }
                Troop::Macemen => {
                    // MACEMAN: Heavy committed OVERHEAD POUNDING blows straight down onto the target!
                    let impact_ang = 86.0 + melee_pitch * 0.75;
                    match k.combo & 2 {
                        0 => {
                            // Crushing heavy overhead morningstar pound onto target
                            r.weapon_deg = [
                                -12.0,
                                -46.0,
                                -58.0,
                                impact_ang - 12.0,
                                impact_ang + 10.0,
                                24.0,
                            ][i];
                            let reach = [-0.5, -1.2, -0.8, 6.2, 5.4, 1.2][i];
                            r.weapon_dx = 4.4 + reach * p_cos;
                            r.weapon_dy = [-1.2, -4.4, -5.2, -0.8, 1.0, 0.0][i] + reach.max(0.0) * p_sin * 0.45;
                            r.body_deg = [-4.0, -10.0, -9.0, 16.0, 13.0, 3.0][i];
                            r.body_dx = [-0.5, -1.6, -0.8, 3.6, 2.8, 0.5][i];
                            r.body_dy = [0.0, -0.6, -0.8, 1.2, 1.4, 0.0][i];
                            r.front_leg_deg = [0.0, -12.0, -6.0, 24.0, 18.0, 6.0][i];
                            r.back_leg_deg = [0.0, 10.0, 8.0, -22.0, -16.0, -4.0][i];
                            r.shield_dx = [0.5, 2.0, 2.4, -0.8, -0.4, 0.5][i];
                            r.shield_dy = [-1.0, -2.0, -2.0, 0.4, 0.4, -0.5][i];
                        }
                        _ => {
                            // Buckler shove + crushing downward pound onto target!
                            r.shield_dx = [0.5, 4.6, 4.0, 1.0, 0.0, 0.5][i];
                            r.shield_dy = [-1.0, -2.0, -1.6, 0.0, 0.0, -0.5][i];
                            r.shield_deg = [0.0, 14.0, 10.0, 0.0, 0.0, 0.0][i];
                            r.weapon_deg = [
                                -8.0,
                                -42.0,
                                -54.0,
                                impact_ang - 6.0,
                                impact_ang + 12.0,
                                20.0,
                            ][i];
                            let reach = [-0.5, -1.0, -0.6, 6.6, 5.8, 1.2][i];
                            r.weapon_dx = 4.4 + reach * p_cos;
                            r.weapon_dy = [-1.0, -4.0, -4.8, -0.6, 1.2, 0.0][i] + reach.max(0.0) * p_sin * 0.45;
                            r.body_deg = [0.0, -8.0, -8.0, 15.0, 11.0, 2.0][i];
                            r.front_leg_deg = [0.0, 10.0, -4.0, 24.0, 16.0, 4.0][i];
                            r.back_leg_deg = [0.0, -8.0, 6.0, -20.0, -14.0, -4.0][i];
                        }
                    }
                }
                Troop::Swordsmen => {
                    // SWORDSMAN: Decisive target-directed downward cleave, forward lunging thrust & shield slam!
                    let thrust_ang = 88.0 + melee_pitch;
                    match k.combo & 3 {
                        0 | 3 => {
                            // High diagonal knightly cleave straight onto target
                            r.weapon_deg = [
                                -10.0,
                                -44.0,
                                -56.0,
                                thrust_ang - 12.0,
                                thrust_ang + 12.0,
                                26.0,
                            ][i];
                            let reach = [-0.5, -1.2, -0.6, 6.0, 5.2, 1.2][i];
                            r.weapon_dx = 3.5 + reach * p_cos;
                            r.weapon_dy = [0.0, -3.8, -4.5, 1.6, 2.4, 0.5][i] + reach.max(0.0) * p_sin * 0.45;
                            r.body_deg = [-2.0, -8.0, -6.0, 14.0, 10.0, 2.0][i];
                            r.body_dx = [0.0, -1.4, -0.5, 3.4, 2.2, 0.5][i];
                            r.front_leg_deg = [0.0, -10.0, -5.0, 24.0, 16.0, 6.0][i];
                            r.back_leg_deg = [0.0, 8.0, 6.0, -22.0, -14.0, -4.0][i];
                            r.shield_dx = [0.5, 2.4, 2.8, -0.8, -0.4, 0.5][i];
                            r.shield_dy = [-0.5, -2.0, -2.0, 0.4, 0.4, 0.0][i];
                        }
                        1 => {
                            // Piercing straight-arm sword lunge directly along target vector!
                            let thrust = [-1.8, -3.2, 7.2, 8.0, 3.8, 0.5][i];
                            r.weapon_deg = thrust_ang + [-10.0, -4.0, 0.0, 0.0, 2.0, -8.0][i];
                            r.weapon_dx = 4.2 + thrust * p_cos;
                            r.weapon_dy = 1.2 + thrust * p_sin;
                            r.body_deg = [-3.0, -7.0, 14.0, 15.0, 8.0, 2.0][i];
                            r.body_dx = [-0.8, -1.6, 3.8, 4.2, 2.0, 0.5][i] * p_cos.max(0.5);
                            r.front_leg_deg = [-4.0, -8.0, 24.0, 26.0, 14.0, 4.0][i];
                            r.back_leg_deg = [4.0, 10.0, -22.0, -24.0, -12.0, -4.0][i];
                            r.shield_dx = [0.5, 1.6, -1.5, -1.5, -0.4, 0.0][i];
                        }
                        _ => {
                            // Kite shield slam + fast targeted cut
                            r.shield_dx = [0.0, -1.0, 5.2, 4.4, 1.6, 0.0][i];
                            r.shield_dy = [-0.5, -1.6, -2.0, -1.2, -0.5, 0.0][i];
                            r.shield_deg = [0.0, -10.0, 14.0, 10.0, 4.0, 0.0][i];
                            let reach = [-0.8, -1.2, -0.6, 6.2, 5.0, 1.0][i];
                            r.weapon_deg = [
                                28.0,
                                -40.0,
                                -52.0,
                                thrust_ang - 6.0,
                                thrust_ang + 12.0,
                                22.0,
                            ][i];
                            r.weapon_dx = 3.5 + reach * p_cos;
                            r.weapon_dy = reach.max(0.0) * p_sin * 0.45;
                            r.body_deg = [0.0, -5.0, 10.0, 13.0, 6.0, 1.0][i];
                            r.front_leg_deg = [0.0, -6.0, 20.0, 22.0, 12.0, 4.0][i];
                            r.back_leg_deg = [0.0, 6.0, -18.0, -20.0, -10.0, -2.0][i];
                        }
                    }
                }
                Troop::Pikemen => {
                    // PIKEMAN: Levels long pike cleanly toward opponent and drives two-handed thrusts!
                    let thrust = [-1.0, -2.6, 5.2, 6.4, 2.8, -0.4][i];
                    let ang_var = if (k.combo & 1) == 0 {
                        [-6.0, -3.0, 0.0, 0.0, -2.0, -8.0][i]
                    } else {
                        [6.0, 4.0, 0.0, 0.0, 2.0, -6.0][i]
                    };
                    r.weapon_deg = melee_pitch + ang_var;
                    r.weapon_dx = thrust * p_cos;
                    r.weapon_dy = thrust * p_sin;
                    r.body_deg = [-4.0, -8.0, 14.0, 16.0, 8.0, 1.0][i];
                    r.body_dx = [-0.8, -1.8, 3.4, 3.8, 1.6, 0.0][i] * p_cos.max(0.5);
                    r.front_leg_deg = [-6.0, -10.0, 24.0, 26.0, 14.0, 4.0][i];
                    r.back_leg_deg = [6.0, 10.0, -22.0, -24.0, -12.0, -4.0][i];
                }
                Troop::Knights => {
                    // KNIGHT: Native faces LEFT -> local forward X is NEGATIVE, target angle is `-melee_pitch`!
                    match k.combo & 1 {
                        0 => {
                            // Couched lance charge thrust aimed cleanly at the target!
                            let thrust = [-1.8, -3.8, 7.4, 8.4, 3.6, -0.5][i];
                            r.weapon_deg = -melee_pitch + [6.0, 3.0, 0.0, 0.0, 2.0, 8.0][i];
                            r.weapon_dx = -thrust * p_cos;
                            r.weapon_dy = thrust * p_sin;
                            r.body_dx = -[-1.2, -2.2, 3.6, 4.0, 1.6, 0.0][i] * p_cos.max(0.5);
                            r.body_deg = [2.0, 5.0, -8.0, -9.0, -3.0, 0.0][i];
                            r.front_leg_deg = [-12.0, -22.0, 28.0, 32.0, 14.0, 4.0][i];
                            r.back_leg_deg = [10.0, 18.0, -24.0, -28.0, -12.0, -4.0][i];
                        }
                        _ => {
                            // High overhead cavalry lance strike aimed down onto target!
                            r.weapon_deg = [
                                14.0,
                                38.0,
                                46.0,
                                -melee_pitch - 8.0,
                                -melee_pitch - 16.0,
                                12.0,
                            ][i];
                            let reach = [-1.0, -1.8, -0.8, 6.0, 5.0, 1.0][i];
                            r.weapon_dx = -reach * p_cos;
                            r.weapon_dy = [0.0, -3.0, -3.6, 1.6, 2.2, 0.5][i] + reach.max(0.0) * p_sin * 0.45;
                            r.body_deg = [2.0, 8.0, 6.0, -9.0, -6.0, -1.0][i];
                            r.front_leg_deg = [0.0, 16.0, 20.0, -16.0, -10.0, 0.0][i];
                            r.back_leg_deg = [0.0, -12.0, -14.0, 14.0, 8.0, 0.0][i];
                        }
                    }
                }
                // ARCHERS & CROSSBOWMEN IN HAND-TO-HAND MELEE:
                // Sling bow/crossbow diagonally across their back, pull out forged fighting knife
                // + small round buckler shield, and stab/slash directly toward the opponent!
                Troop::Archers | Troop::Crossbowmen => {
                    r.ranged_melee = true;
                    match k.combo & 1 {
                        0 => {
                            // Fast lunging knife stab directly along target vector (buckler guarding chest!)
                            let thrust = [-2.0, -4.0, 7.0, 7.8, 3.4, 0.0][i];
                            r.weapon_deg = melee_pitch + [-8.0, -4.0, 0.0, 0.0, 4.0, -4.0][i];
                            r.weapon_dx = thrust * p_cos;
                            r.weapon_dy = thrust * p_sin;
                            r.shield_dx = [1.5, 2.4, 0.5, 0.0, 1.0, 1.5][i];
                            r.shield_dy = [-1.5, -2.0, -1.0, -1.0, -1.5, -1.5][i];
                            r.body_deg = [-2.0, -6.0, 12.0, 13.0, 6.0, 1.0][i];
                            r.body_dx = [-0.5, -1.4, 2.8, 3.2, 1.4, 0.0][i] * p_cos.max(0.5);
                            r.front_leg_deg = [-4.0, -8.0, 22.0, 24.0, 12.0, 4.0][i];
                            r.back_leg_deg = [4.0, 8.0, -20.0, -22.0, -10.0, -2.0][i];
                        }
                        _ => {
                            // Buckler guard + rapid diagonal knife slash across target!
                            let reach = [-1.2, -3.0, 5.6, 6.4, 2.6, 0.5][i];
                            r.weapon_deg = [
                                melee_pitch - 36.0,
                                melee_pitch - 58.0,
                                melee_pitch + 12.0,
                                melee_pitch + 34.0,
                                melee_pitch + 16.0,
                                melee_pitch - 10.0,
                            ][i];
                            r.weapon_dx = reach * p_cos;
                            r.weapon_dy = reach * p_sin;
                            r.shield_dx = [2.0, 3.2, 2.8, 1.5, 1.5, 1.5][i];
                            r.shield_dy = [-2.0, -2.8, -2.4, -1.5, -1.5, -1.5][i];
                            r.body_deg = [-3.0, -7.0, 10.0, 12.0, 6.0, 1.0][i];
                            r.front_leg_deg = [0.0, -8.0, 18.0, 22.0, 10.0, 4.0][i];
                            r.back_leg_deg = [0.0, 8.0, -16.0, -18.0, -8.0, -2.0][i];
                        }
                    }
                }
                _ => {}
            }
        }
        3 => {
            // SHOOTING: Realistic medieval English longbow & shouldered crossbow postures!
            let i = (k.step as usize) % 6;
            if troop == Troop::Archers {
                // Hold the longbow PROUDLY UPRIGHT at eye/shoulder height (`bow_pitch` clamped ±16°),
                // front bow arm extended straight gripping the riser, rear drawing hand pulling
                // the bowstring & arrow nock straight back to the archer's CHEEK (never underhanded!).
                r.bow_draw = [0.20, 0.65, 0.96, 1.0, 0.0, 0.0][i];
                let aim_wobble = [-4.0, -1.5, 0.0, 0.0, -6.0, -2.0][i];
                r.weapon_deg = bow_pitch + aim_wobble;
                r.weapon_dx = [1.0, 2.6, 3.6, 3.6, 2.2, 1.2][i];
                r.weapon_dy = [-1.6, -3.6, -4.4, -4.4, -3.0, -1.8][i] + bow_pitch * 0.06;
                r.body_deg = [-1.5, -3.5, -4.5, -4.5, 1.8, 0.0][i];
                r.front_leg_deg = [8.0, 12.0, 15.0, 15.0, 10.0, 8.0][i];
                r.back_leg_deg = [-8.0, -12.0, -15.0, -15.0, -10.0, -8.0][i];
            } else {
                // Crossbowman: dip to load -> raise to shoulder & aim along `xbow_pitch` -> crisp recoil!
                r.bolt_loaded = matches!(i, 1 | 2 | 3);
                let load_bias = [20.0, 6.0, 0.0, 0.0, -8.0, 5.0][i];
                r.weapon_deg = xbow_pitch * [0.35, 0.75, 1.0, 1.0, 0.85, 0.55][i] + load_bias;
                let push = [-0.6, 0.8, 2.6, 2.8, -1.4, 0.5][i];
                r.weapon_dx = push * x_cos;
                r.weapon_dy = push * x_sin + [1.2, 0.0, -1.2, -1.2, -1.4, 0.0][i];
                r.body_deg = [5.0, 1.5, 0.0, -1.0, -5.0, 0.0][i] + xbow_pitch * 0.10;
                r.front_leg_deg = [8.0, 10.0, 14.0, 14.0, 10.0, 8.0][i];
                r.back_leg_deg = [-8.0, -10.0, -14.0, -14.0, -10.0, -8.0][i];
            }
        }
        4 => {
            // Shovelling / Filling moat: deeply bent over forward like original Lords II,
            // bracing legs wide while plunging spade, heaving dark wet mud, and tossing forward.
            let i = (k.step as usize) % 6;
            r.body_deg = [24.0, 38.0, 44.0, 32.0, 18.0, 22.0][i];
            r.body_dx = [1.0, 2.2, 2.8, 2.0, 1.2, 0.8][i];
            r.body_dy = [2.4, 4.4, 5.4, 3.8, 2.0, 2.2][i];
            r.front_leg_deg = [14.0, 22.0, 24.0, 18.0, 14.0, 12.0][i];
            r.back_leg_deg = [-14.0, -20.0, -22.0, -16.0, -12.0, -12.0][i];
        }
        5 => {
            // Dying collapse: stagger -> fall over -> hit ground -> lie flat on the ground!
            let t = match k.step {
                0 => 0.28,
                1 => 0.64,
                2 => 0.92,
                _ => 1.0,
            };
            let dir = if k.combo == 0 { 1.0 } else { -1.0 };
            r.body_deg = dir * t * 92.0;
            r.body_dx = dir * t * 5.2;
            r.body_dy = t * 13.5;
            r.front_leg_deg = dir * t * 86.0;
            r.back_leg_deg = dir * t * 74.0;
            r.front_leg_dy = t * 10.2;
            r.back_leg_dy = t * 10.8;
            r.weapon_deg = rest_w_deg + dir * t * 104.0;
            r.weapon_dx = dir * t * 10.5;
            r.weapon_dy = t * 14.2;
            r.shield_dx = -dir * t * 4.5;
            r.shield_dy = t * 12.8;
            r.shield_deg = dir * t * 82.0;
            r.dim = 1.0 - t * 0.24;
        }
        _ => {
            // Motion 6: REALISTIC PER-TROOP DEFENSIVE GUARD / SHIELD BLOCK!
            let i = (k.step as usize) % 4;
            let brace = [0.0, 1.4, 0.8, -0.3][i];
            match troop {
                Troop::Archers | Troop::Crossbowmen => {
                    // Bow/crossbow slung on back, small buckler raised HIGH & FORWARD blocking attacks,
                    // steel fighting knife held tucked close in defensive guard!
                    r.ranged_melee = true;
                    r.body_deg = -6.0 - brace * 2.0;
                    r.body_dy = 0.8;
                    r.shield_dx = 5.2 + brace * 1.1;
                    r.shield_dy = -4.2 - brace * 0.5;
                    r.shield_deg = -14.0 - brace * 4.0;
                    r.weapon_deg = pitch_deg * 0.35 - 38.0 - brace * 4.0;
                    r.weapon_dx = -2.2;
                    r.weapon_dy = 1.0;
                    r.front_leg_deg = 16.0;
                    r.back_leg_deg = -14.0;
                }
                Troop::Swordsmen => {
                    // Heraldic kite shield locked HIGH & FORWARD across chest/face, sword cocked in high parry!
                    r.body_deg = -5.0 - brace * 2.0;
                    r.body_dy = 0.9;
                    r.shield_dx = 4.6 + brace * 1.2;
                    r.shield_dy = -3.8 - brace * 0.5;
                    r.shield_deg = -12.0 - brace * 4.0;
                    r.weapon_deg = -26.0 - brace * 5.0;
                    r.weapon_dx = -2.0;
                    r.weapon_dy = -1.5;
                    r.front_leg_deg = 16.0;
                    r.back_leg_deg = -15.0;
                }
                Troop::Macemen => {
                    // Iron-bossed buckler punched HIGH & FORWARD toward attacker, mace cocked back ready to counter!
                    r.body_deg = -5.0 - brace * 2.0;
                    r.body_dy = 0.7;
                    r.shield_dx = 4.8 + brace * 1.1;
                    r.shield_dy = -4.0 - brace * 0.5;
                    r.shield_deg = -14.0 - brace * 4.0;
                    r.weapon_deg = -34.0 - brace * 5.0;
                    r.weapon_dx = -2.5;
                    r.weapon_dy = -1.8;
                    r.front_leg_deg = 15.0;
                    r.back_leg_deg = -14.0;
                }
                Troop::Peasants => {
                    // Two-handed defensive staff/pitchfork parry held diagonally across chest!
                    r.body_deg = -6.0 - brace * 2.0;
                    r.body_dy = 1.0;
                    r.weapon_deg = 32.0 + pitch_deg * 0.22 - brace * 4.0;
                    r.weapon_dx = 9.5 + brace * 0.8;
                    r.weapon_dy = -1.0 - brace * 0.4;
                    r.front_leg_deg = 16.0;
                    r.back_leg_deg = -16.0;
                }
                Troop::Pikemen => {
                    // Low braced anti-charge defensive pike guard angled firmly toward attacker!
                    r.body_deg = -7.0 - brace * 1.5;
                    r.body_dy = 1.4;
                    r.weapon_deg = pitch_deg * 0.45 - 16.0 - brace * 3.0;
                    r.weapon_dx = 3.5 + brace * 0.8;
                    r.weapon_dy = 1.2;
                    r.front_leg_deg = 20.0;
                    r.back_leg_deg = -18.0;
                }
                Troop::Knights => {
                    // Warhorse braced back slightly, kite shield angled forward across chest/flank, lance raised!
                    r.body_deg = 5.0 + brace * 1.8;
                    r.shield_dx = -4.2 - brace * 1.0;
                    r.shield_dy = -2.2 - brace * 0.4;
                    r.shield_deg = 12.0 + brace * 3.5;
                    r.weapon_deg = 36.0 + brace * 4.0;
                    r.weapon_dx = 2.0;
                    r.weapon_dy = -1.5;
                    r.front_leg_deg = 12.0;
                    r.back_leg_deg = -10.0;
                }
                _ => {}
            }
        }
    }
    r
}

fn paint(p: &mut Pixmap, k: Key) {
    if let Some(slot) = engine_slot(k.troop) {
        paint_engine(p, k, slot);
        return;
    }
    let Some(slot) = troop_slot(k.troop) else { return };

    // Decode exact 16-way aim vector (0=E, 4=S, 8=W, 12=N)
    let aim_rad = k.aim16 as f32 * (TAU / 16.0);
    let (adx, ady) = (aim_rad.cos(), aim_rad.sin());
    let mounted = k.troop == Troop::Knights;

    // Master parts face 3/4 right except Knight (native 3/4 left).
    // For pure North (aim16=12) or South (aim16=4), face naturally right-3/4 (left-3/4 for Knight).
    let flip_x = if mounted {
        adx > 0.08
    } else {
        adx < -0.08
    };
    // Vertical aim elevation pitch in local facing-forward space [-76° .. +76°]
    let pitch_deg = ady.atan2(adx.abs().max(0.22)).to_degrees().clamp(-76.0, 76.0);
    let rig = compute_rig_pose(k.troop, k, pitch_deg);
    let livery = LIVERY[k.team as usize];
    // Constant uniform illumination across all 16 compass directions (eliminates dark/light flicker!)
    let shade = 1.0 * rig.dim;

    let parts = art_pack::soldiers_parts();
    let mask = art_pack::soldiers_parts_mask();
    let s = SCALE as f32;
    let cx = 32.0_f32;
    let foot_y = 48.0_f32;
    let sx_sign = if flip_x { -1.0 } else { 1.0 };
    let unit_scale = if mounted { 0.42 } else { 0.34 };
    let part_px = CELL as f32 * unit_scale * s;

    // Grounded contact shadow beneath feet / hooves
    let (srx, sry) = if k.motion == 5 && k.step >= 3 {
        (13.5, 4.6)
    } else if mounted {
        (14.5, 6.8)
    } else {
        (9.0, 4.5)
    };
    shadow(p, (cx + rig.body_dx * sx_sign + 1.8, foot_y + 0.5), (srx, sry));

    // Anchor coordinates in logical pixels (relative to cx, foot_y)
    let (body_y, hip_y, back_hip_x, front_hip_x, shield_ox, shield_oy, weap_ox, weap_oy) = match k.troop {
        Troop::Peasants => (foot_y - 23.0, foot_y - 14.5, -2.5, 2.5, 0.0, 0.0, -7.2, -23.5),
        Troop::Archers => (foot_y - 23.0, foot_y - 14.5, -2.6, 2.6, 5.8, -21.5, 7.6, -24.5),
        Troop::Crossbowmen => (foot_y - 23.0, foot_y - 14.5, -2.6, 2.8, 5.8, -21.5, 4.8, -22.0),
        Troop::Pikemen => (foot_y - 23.5, foot_y - 14.5, -2.5, 2.6, 0.0, 0.0, 2.0, -22.5),
        Troop::Macemen => (foot_y - 23.5, foot_y - 14.5, -2.5, 2.5, 6.8, -21.5, -5.8, -23.0),
        Troop::Swordsmen => (foot_y - 23.5, foot_y - 16.2, -2.4, 2.4, 4.8, -21.5, -4.8, -23.0),
        // Mounted Knight (native faces LEFT, so negative X is front of horse!)
        Troop::Knights => (foot_y - 22.5, foot_y - 14.0, 9.8, -5.8, 3.8, -26.5, -2.5, -30.0),
        _ => (foot_y - 23.0, foot_y - 14.5, -2.5, 2.5, 6.0, -21.0, -6.0, -23.0),
    };

    let bx = cx + rig.body_dx * sx_sign;
    let by = body_y + rig.body_dy;
    let body_rad = (rig.body_deg * sx_sign).to_radians();
    let (b_sin, b_cos) = body_rad.sin_cos();
    let torso_pt = |lx: f32, ly: f32| -> (f32, f32) {
        let mx = lx * sx_sign;
        (bx + mx * b_cos - ly * b_sin, by + mx * b_sin + ly * b_cos)
    };

    // Exact anatomical shoulder joints in logical pixels (tucked naturally into cleaned torsos!)
    let (near_sh, far_sh, arm_len, sleeve_col, cuff_col, hand_col) = match k.troop {
        Troop::Peasants => (
            torso_pt(-4.1, -5.5),
            torso_pt(3.7, -5.5),
            (5.3, 5.3),
            scale_rgb(livery, 0.78),
            [184, 148, 118], // rolled linen / tanned forearm
            [192, 148, 114], // bare peasant hand
        ),
        Troop::Archers => (
            torso_pt(-3.9, -5.5),
            torso_pt(3.5, -5.5),
            (5.3, 5.3),
            scale_rgb(livery, 0.72),
            [102, 70, 44],   // dark leather archer bracer
            [152, 112, 80],  // leather shooting glove
        ),
        Troop::Crossbowmen => (
            torso_pt(-3.9, -5.5),
            torso_pt(3.7, -5.5),
            (5.3, 5.3),
            scale_rgb(livery, 0.74),
            [96, 68, 46],    // padded leather cuff
            [146, 110, 80],  // gloved hand
        ),
        Troop::Pikemen => (
            torso_pt(-3.9, -5.8),
            torso_pt(3.6, -5.8),
            (5.5, 5.5),
            [106, 110, 120], // dark chainmail upper sleeve
            [130, 134, 144], // burnished steel vambrace
            [112, 116, 126], // steel gauntlet
        ),
        Troop::Macemen => (
            torso_pt(-4.0, -5.8),
            torso_pt(3.6, -5.8),
            (5.5, 5.5),
            [86, 98, 122],   // dark steel-blue chainmail matching torso
            [110, 120, 142], // darkened steel vambrace
            [96, 104, 120],  // iron gauntlet
        ),
        Troop::Swordsmen => (
            torso_pt(-3.9, -5.8),
            torso_pt(3.6, -5.8),
            (5.5, 5.5),
            [122, 122, 128], // burnished steel/mail sleeve
            [144, 146, 152], // plate vambrace
            [126, 128, 134], // knightly gauntlet
        ),
        Troop::Knights => (
            torso_pt(2.6, -11.0),
            torso_pt(-2.8, -10.8),
            (5.9, 5.9),
            [146, 152, 164], // plate rerebrace blending out of pauldron
            [166, 172, 186], // polished steel vambrace
            [138, 144, 156], // steel gauntlet
        ),
        _ => (
            torso_pt(-4.0, -5.7),
            torso_pt(3.6, -5.7),
            (5.3, 5.3),
            [120, 124, 134],
            [138, 142, 152],
            [122, 126, 136],
        ),
    };

    // Precompute exact weapon world origin & grip target points so both IK arms lock
    // pixel-accurately onto the moving weapon shaft/hilt, bowstring, and shield!
    let wx = bx + (weap_ox + rig.weapon_dx) * sx_sign;
    let wy = foot_y + weap_oy + rig.body_dy + rig.weapon_dy;
    let w_mul = if matches!(k.troop, Troop::Pikemen | Troop::Knights) { 1.06 } else { 0.94 };
    let w_scale_px = part_px * w_mul;
    let w_sc_log = unit_scale * w_mul;
    let weap_rad = (rig.weapon_deg * sx_sign).to_radians();
    let (w_sin, w_cos) = weap_rad.sin_cos();
    let weap_pt = |lx: f32, ly: f32| -> (f32, f32) {
        let mx = lx * sx_sign * w_sc_log;
        let my = ly * w_sc_log;
        (wx + mx * w_cos - my * w_sin, wy + mx * w_sin + my * w_cos)
    };

    let kx = bx + (2.0 + rig.weapon_dx * 0.58) * sx_sign;
    let ky = foot_y - 22.0 + rig.body_dy + rig.weapon_dy * 0.65;
    let knife_pt = |lx: f32, ly: f32| -> (f32, f32) {
        let mx = lx * sx_sign;
        (kx + mx * w_cos - ly * w_sin, ky + mx * w_sin + ly * w_cos)
    };

    let shx = bx + (shield_ox + rig.shield_dx) * sx_sign;
    let shy = foot_y + shield_oy + rig.body_dy + rig.shield_dy;

    let shovelling = k.motion == 4 && !mounted;
    let shov_phase = (k.step as usize) % 6;
    let shov_top = (
        bx + [1.2, 3.6, 5.0, 3.2, 4.6, 1.8][shov_phase] * sx_sign,
        foot_y - [19.0, 16.0, 14.2, 17.5, 19.0, 19.4][shov_phase],
    );
    let shov_tip = (
        bx + [11.2, 14.6, 16.2, 15.2, 17.8, 12.0][shov_phase] * sx_sign,
        foot_y - [7.2, 1.8, 0.4, 5.8, 10.6, 8.0][shov_phase],
    );

    let (far_hand, near_hand) = if shovelling {
        // Both hands firmly grip the shovel: far hand mid-shaft, near hand on upper D-handle!
        let fhx = shov_top.0 + (shov_tip.0 - shov_top.0) * 0.46;
        let fhy = shov_top.1 + (shov_tip.1 - shov_top.1) * 0.46;
        let nhx = shov_top.0 + (shov_tip.0 - shov_top.0) * 0.08;
        let nhy = shov_top.1 + (shov_tip.1 - shov_top.1) * 0.08;
        ((fhx, fhy), (nhx, nhy))
    } else if rig.ranged_melee {
        // Archer & Crossbowman in melee: off-hand holds buckler, weapon hand grips steel knife hilt!
        ((shx - 1.2 * sx_sign, shy + 0.8), knife_pt(-1.6, 0.0))
    } else {
        match k.troop {
            Troop::Peasants => (weap_pt(0.0, -18.0), weap_pt(0.0, 16.0)),
            Troop::Archers => (
                weap_pt(4.0, 0.0),
                if k.motion == 3 && rig.bow_draw > 0.1 {
                    // Draw hand pulls arrow nock & bowstring straight back to the archer's cheek/jaw!
                    weap_pt(-10.0 - rig.bow_draw * 24.0, -1.5)
                } else {
                    weap_pt(-10.0, 2.0)
                },
            ),
            Troop::Crossbowmen => (weap_pt(14.0, 4.0), weap_pt(-18.0, 4.0)),
            Troop::Pikemen => (weap_pt(18.0, 0.0), weap_pt(-14.0, 0.0)),
            Troop::Macemen => ((shx - 1.2 * sx_sign, shy + 0.8), weap_pt(0.0, 22.0)),
            Troop::Swordsmen => ((shx - 1.2 * sx_sign, shy + 0.8), weap_pt(0.0, 24.0)),
            Troop::Knights => ((shx + 1.2 * sx_sign, shy + 0.8), weap_pt(16.0, 0.0)),
            _ => ((shx, shy), weap_pt(0.0, 18.0)),
        }
    };

    // 0. If Archer or Crossbowman is in close melee (`ranged_melee`), sling their bow/crossbow
    //    diagonally across their BACK (behind the torso)!
    if rig.ranged_melee {
        let back_x = bx - 3.6 * sx_sign;
        let back_y = foot_y - 24.5 + rig.body_dy;
        let slung_deg = if k.troop == Troop::Archers { -34.0 } else { -126.0 };
        blit_part(
            p,
            parts,
            mask,
            slot,
            4,
            back_x * s,
            back_y * s,
            64.0,
            64.0,
            part_px * 0.88,
            livery,
            shade * 0.88,
            flip_x,
            ((slung_deg + rig.body_deg * 0.6) * sx_sign).to_radians(),
        );
    }

    // 1. Back Leg (pivoted at hip (64, 28) in Col 1)
    blit_part(
        p,
        parts,
        mask,
        slot,
        1,
        (bx + back_hip_x * sx_sign) * s,
        (hip_y + rig.back_leg_dy) * s,
        64.0,
        28.0,
        part_px,
        livery,
        shade * 0.94,
        flip_x,
        (rig.back_leg_deg * sx_sign).to_radians(),
    );

    // 2. Front Leg (pivoted at hip (64, 28) in Col 2)
    blit_part(
        p,
        parts,
        mask,
        slot,
        2,
        (bx + front_hip_x * sx_sign) * s,
        (hip_y + rig.front_leg_dy) * s,
        64.0,
        28.0,
        part_px,
        livery,
        shade,
        flip_x,
        (rig.front_leg_deg * sx_sign).to_radians(),
    );

    // True forward horizontal direction in screen space (+1 facing right, -1 facing left).
    // Foot troops face right natively (`fwd = sx_sign`); mounted Knights face left natively (`fwd = -sx_sign`).
    let fwd = if mounted { -sx_sign } else { sx_sign };

    // Per-role anatomical elbow pole vectors so elbows NEVER bend backwards or invert:
    // - Bow holding arm: gentle downward bend keeping the bow arm extended forward cleanly.
    // - Archer drawing arm: straight back at shoulder/cheek level while drawing arrow to cheek!
    // - High overhead wind-up (Maceman/Swordsman): elbow hangs cleanly downward below raised weapon.
    // - Default melee / shield / spear / shovel / carry: naturally downward-and-back.
    let far_pole = if k.troop == Troop::Archers && k.motion == 3 {
        (-fwd * 0.36, 0.93)
    } else {
        (-fwd * 0.56, 0.83)
    };
    let near_pole = if k.troop == Troop::Archers && k.motion == 3 && rig.bow_draw > 0.1 {
        (-fwd * 0.96, -0.26)
    } else if matches!(k.troop, Troop::Macemen | Troop::Swordsmen) && k.motion == 2 && k.step <= 2 {
        (fwd * 0.16, 0.98)
    } else {
        (-fwd * 0.58, 0.81)
    };

    // 2b. Far/Off-hand Articulated IK Arm behind torso (for shield/bow/forward shaft grip!)
    let far_arm_in_front =
        matches!(k.troop, Troop::Peasants | Troop::Pikemen) || k.motion == 6 || shovelling;
    if !far_arm_in_front && k.motion != 5 {
        draw_ik_arm(
            p,
            far_sh,
            far_hand,
            arm_len.0,
            arm_len.1,
            far_pole,
            scale_rgb(sleeve_col, 0.82 * shade),
            scale_rgb(cuff_col, 0.84 * shade),
            scale_rgb(hand_col, 0.88 * shade),
        );
    }

    // 3. Body / Torso + Head (or Warhorse + Rider) in Col 0
    blit_part(
        p,
        parts,
        mask,
        slot,
        0,
        bx * s,
        by * s,
        64.0,
        64.0,
        part_px,
        livery,
        shade,
        flip_x,
        body_rad,
    );

    // 4. Shield (hidden/stowed when shovelling moat dirt with both hands!)
    let draw_shield_before_weapon = k.motion != 6;
    let paint_shield = |p: &mut Pixmap| {
        if shovelling {
            return;
        }
        if matches!(k.troop, Troop::Macemen | Troop::Swordsmen | Troop::Knights) {
            blit_part(
                p,
                parts,
                mask,
                slot,
                3,
                shx * s,
                shy * s,
                64.0,
                64.0,
                part_px,
                livery,
                shade * 1.03,
                flip_x,
                (rig.shield_deg * sx_sign).to_radians(),
            );
        } else if rig.ranged_melee {
            blit_part(
                p,
                parts,
                mask,
                4,
                3,
                shx * s,
                shy * s,
                64.0,
                64.0,
                part_px * 0.78,
                livery,
                shade * 1.02,
                flip_x,
                (rig.shield_deg * sx_sign).to_radians(),
            );
        }
    };

    if draw_shield_before_weapon {
        paint_shield(p);
    }

    // 5. Tool/Weapon — wooden-handled iron spade shovel when digging moats, drawn combat knife
    //    for archers/crossbowmen in melee, or the soldier's primary weapon!
    if shovelling {
        draw_shovel(p, shov_top, shov_tip, sx_sign, shov_phase);
    } else if rig.ranged_melee {
        draw_combat_knife(p, kx, ky, sx_sign, rig.weapon_deg);
    } else {
        blit_part(
            p,
            parts,
            mask,
            slot,
            4,
            wx * s,
            wy * s,
            64.0,
            64.0,
            w_scale_px,
            livery,
            shade * 1.05,
            flip_x,
            weap_rad,
        );

        // 6. Live taut bowstring + nocked feathered arrow for Archer (aimed straight along target!)
        if k.troop == Troop::Archers && k.motion != 5 {
            draw_archer_string_and_arrow(p, wx, wy, sx_sign, rig.weapon_deg, rig.bow_draw, w_sc_log);
        }
        // 7. Loaded gleaming steel bolt on Crossbow tiller while aiming at target!
        if k.troop == Troop::Crossbowmen && rig.bolt_loaded {
            draw_crossbow_bolt(p, wx, wy, sx_sign, rig.weapon_deg);
        }
    }

    // 8. Foreground Articulated 2-Bone IK Arms & Hands gripping weapon shafts/hilts & raised shields!
    if k.motion != 5 {
        if far_arm_in_front {
            draw_ik_arm(
                p,
                far_sh,
                far_hand,
                arm_len.0,
                arm_len.1,
                far_pole,
                scale_rgb(sleeve_col, 0.90 * shade),
                scale_rgb(cuff_col, 0.92 * shade),
                scale_rgb(hand_col, 0.96 * shade),
            );
        }
        // Near/Primary weapon arm (connects near shoulder -> elbow -> hand gripping hilt/shaft/bowstring!)
        draw_ik_arm(
            p,
            near_sh,
            near_hand,
            arm_len.0,
            arm_len.1,
            near_pole,
            scale_rgb(sleeve_col, shade),
            scale_rgb(cuff_col, shade),
            scale_rgb(hand_col, shade),
        );
    }

    // When actively defending (`k.motion == 6`), render raised shield IN FRONT of chest & weapon!
    if !draw_shield_before_weapon {
        paint_shield(p);
    }

    // Smooth fade-out during the final ~16 ticks a fallen corpse lies on the ground (`step >= 4`)
    if k.motion == 5 && k.step >= 4 {
        let fade = if k.step == 4 { 156u16 } else { 78u16 };
        for px in p.data_mut().chunks_exact_mut(4) {
            if px[3] > 0 {
                px[0] = ((u16::from(px[0]) * fade) >> 8) as u8;
                px[1] = ((u16::from(px[1]) * fade) >> 8) as u8;
                px[2] = ((u16::from(px[2]) * fade) >> 8) as u8;
                px[3] = ((u16::from(px[3]) * fade) >> 8) as u8;
            }
        }
    }
}

#[inline]
fn scale_rgb(c: Rgb, mul: f32) -> Rgb {
    [
        (f32::from(c[0]) * mul).clamp(0.0, 255.0) as u8,
        (f32::from(c[1]) * mul).clamp(0.0, 255.0) as u8,
        (f32::from(c[2]) * mul).clamp(0.0, 255.0) as u8,
    ]
}

/// Analytical 2-bone Inverse Kinematics arm (upper sleeve + bent elbow + forearm + gripping hand)
/// with per-role human elbow hinge anatomy (`pole`), so elbows NEVER hyper-extend or bend backwards
/// across any facing, weapon strike, shield block, shovel scoop, or upright cheek-drawn bow shot!
#[allow(clippy::too_many_arguments)]
fn draw_ik_arm(
    p: &mut Pixmap,
    sh: (f32, f32),
    hand: (f32, f32),
    l1: f32,
    l2: f32,
    pole: (f32, f32),
    upper_col: Rgb,
    fore_col: Rgb,
    hand_col: Rgb,
) {
    let dx = hand.0 - sh.0;
    let dy = hand.1 - sh.1;
    let raw_d = dx.hypot(dy).max(0.5);
    let max_reach = (l1 + l2) * 0.96;
    let (eff_l1, eff_l2, d) = if raw_d > max_reach {
        let stretch = raw_d / max_reach;
        (l1 * stretch, l2 * stretch, raw_d)
    } else {
        (l1, l2, raw_d.max(1.2))
    };
    let ux = dx / raw_d;
    let uy = dy / raw_d;

    // Law of cosines for exact anatomical elbow joint
    let cos_a = ((eff_l1 * eff_l1 + d * d - eff_l2 * eff_l2) / (2.0 * eff_l1 * d)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();

    let px1 = -uy;
    let py1 = ux;
    let dot1 = px1 * pole.0 + py1 * pole.1;
    let bend = if dot1 >= 0.0 { 1.0 } else { -1.0 };

    // Temper extreme lateral elbow flare when hand is tucked tightly near shoulder/cheek
    let close_scale = (raw_d / 3.8).clamp(0.42, 0.92);
    let ex = sh.0 + (ux * cos_a + px1 * bend * sin_a * close_scale) * eff_l1;
    let ey = sh.1 + (uy * cos_a + py1 * bend * sin_a * close_scale) * eff_l1;

    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let mut paint = Paint { anti_alias: true, ..Paint::default() };

    let mk_seg = |a: (f32, f32), b: (f32, f32)| -> Option<tiny_skia::Path> {
        let mut pb = PathBuilder::new();
        pb.move_to(a.0, a.1);
        pb.line_to(b.0, b.1);
        pb.finish()
    };

    let upper_path = mk_seg(sh, (ex, ey));
    let fore_path = mk_seg((ex, ey), hand);

    // Pass 1: Subtle ambient-occlusion dark contour (softer & more realistic than cartoon black outline)
    let u_edge = scale_rgb(upper_col, 0.28);
    let f_edge = scale_rgb(fore_col, 0.28);
    let h_edge = scale_rgb(hand_col, 0.30);
    if let Some(ref path) = upper_path {
        paint.set_color_rgba8(u_edge[0], u_edge[1], u_edge[2], 150);
        p.stroke_path(
            path,
            &paint,
            &Stroke { width: 3.05, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }
    if let Some(ref path) = fore_path {
        paint.set_color_rgba8(f_edge[0], f_edge[1], f_edge[2], 150);
        p.stroke_path(
            path,
            &paint,
            &Stroke { width: 2.50, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }
    if let Some(outline) = PathBuilder::from_circle(hand.0, hand.1, 1.52) {
        paint.set_color_rgba8(h_edge[0], h_edge[1], h_edge[2], 165);
        p.fill_path(&outline, &paint, FillRule::Winding, t, None);
    }

    // Pass 2: Cylindrical underside form-shadow across both arm segments
    let u_sh = scale_rgb(upper_col, 0.66);
    let f_sh = scale_rgb(fore_col, 0.66);
    if let Some(ref path) = upper_path {
        paint.set_color_rgba8(u_sh[0], u_sh[1], u_sh[2], 255);
        p.stroke_path(
            path,
            &paint,
            &Stroke { width: 2.65, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }
    if let Some(ref path) = fore_path {
        paint.set_color_rgba8(f_sh[0], f_sh[1], f_sh[2], 255);
        p.stroke_path(
            path,
            &paint,
            &Stroke { width: 2.15, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }

    // Pass 3: Main sunlit painterly body shifted slightly up-left toward sunlight
    let upper_lit = mk_seg((sh.0 - 0.18, sh.1 - 0.24), (ex - 0.18, ey - 0.24));
    let fore_lit = mk_seg((ex - 0.18, ey - 0.24), (hand.0 - 0.18, hand.1 - 0.24));
    if let Some(ref path) = upper_lit {
        paint.set_color_rgba8(upper_col[0], upper_col[1], upper_col[2], 245);
        p.stroke_path(
            path,
            &paint,
            &Stroke { width: 2.05, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }
    if let Some(ref path) = fore_lit {
        paint.set_color_rgba8(fore_col[0], fore_col[1], fore_col[2], 245);
        p.stroke_path(
            path,
            &paint,
            &Stroke { width: 1.65, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }

    // Pass 4: Crisp top-left sunlit ridge catchlight matching the sprite lighting direction
    let u_hi = scale_rgb(upper_col, 1.32);
    let f_hi = scale_rgb(fore_col, 1.32);
    if let Some(path) = mk_seg((sh.0 - 0.42, sh.1 - 0.48), (ex - 0.42, ey - 0.48)) {
        paint.set_color_rgba8(u_hi[0], u_hi[1], u_hi[2], 150);
        p.stroke_path(
            &path,
            &paint,
            &Stroke { width: 0.85, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }
    if let Some(path) = mk_seg((ex - 0.36, ey - 0.42), (hand.0 - 0.36, hand.1 - 0.42)) {
        paint.set_color_rgba8(f_hi[0], f_hi[1], f_hi[2], 150);
        p.stroke_path(
            &path,
            &paint,
            &Stroke { width: 0.72, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }

    // Pass 5: Compact shaded hand / leather glove / steel gauntlet wrapping the weapon grip
    let h_sh = scale_rgb(hand_col, 0.72);
    if let Some(fist) = PathBuilder::from_circle(hand.0, hand.1, 1.38) {
        paint.set_color_rgba8(h_sh[0], h_sh[1], h_sh[2], 255);
        p.fill_path(&fist, &paint, FillRule::Winding, t, None);
    }
    if let Some(fist_lit) = PathBuilder::from_circle(hand.0 - 0.18, hand.1 - 0.22, 1.08) {
        paint.set_color_rgba8(hand_col[0], hand_col[1], hand_col[2], 255);
        p.fill_path(&fist_lit, &paint, FillRule::Winding, t, None);
    }
    if let Some(knuckle) = PathBuilder::from_circle(hand.0 - 0.38, hand.1 - 0.40, 0.56) {
        let hi = scale_rgb(hand_col, 1.28);
        paint.set_color_rgba8(hi[0], hi[1], hi[2], 175);
        p.fill_path(&knuckle, &paint, FillRule::Winding, t, None);
    }
}

/// Realistic medieval wooden-handled iron spade shovel held in both hands while filling moats.
/// Shows dark wet mud heaped on the iron blade when scooping and flying dark clods when tossing!
fn draw_shovel(p: &mut Pixmap, top: (f32, f32), tip: (f32, f32), sx_sign: f32, phase: usize) {
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let mut paint = Paint { anti_alias: true, ..Paint::default() };

    let dx = tip.0 - top.0;
    let dy = tip.1 - top.1;
    let len = dx.hypot(dy).max(1.0);
    let ux = dx / len;
    let uy = dy / len;
    // Perpendicular unit vector pointing slightly upward/right for cross-handle & blade width
    let px = -uy;
    let py = ux;

    let pt = |along: f32, across: f32| (top.0 + ux * along + px * across, top.1 + uy * along + py * across);

    // 1. Weathered ash hardwood cross-handle (T-grip) at the upper end
    let grip_a = pt(-0.4, -2.4);
    let grip_b = pt(-0.4, 2.4);
    let mut pb = PathBuilder::new();
    pb.move_to(grip_a.0, grip_a.1);
    pb.line_to(grip_b.0, grip_b.1);
    if let Some(path) = pb.finish() {
        paint.set_color_rgba8(58, 38, 22, 255);
        p.stroke_path(
            &path,
            &paint,
            &Stroke { width: 2.1, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
        paint.set_color_rgba8(136, 98, 60, 255);
        p.stroke_path(
            &path,
            &paint,
            &Stroke { width: 1.2, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }

    // 2. Long weathered wooden shaft extending down to iron socket
    let sock = pt(len - 5.2, 0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(top.0, top.1);
    pb.line_to(sock.0, sock.1);
    if let Some(path) = pb.finish() {
        paint.set_color_rgba8(52, 34, 18, 255);
        p.stroke_path(
            &path,
            &paint,
            &Stroke { width: 2.2, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
        paint.set_color_rgba8(126, 88, 52, 255);
        p.stroke_path(
            &path,
            &paint,
            &Stroke { width: 1.35, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }
    // Sunlit upper ridge along wooden shaft
    let mut pb = PathBuilder::new();
    pb.move_to(top.0 - 0.35, top.1 - 0.35);
    pb.line_to(sock.0 - 0.35, sock.1 - 0.35);
    if let Some(path) = pb.finish() {
        paint.set_color_rgba8(168, 128, 82, 165);
        p.stroke_path(
            &path,
            &paint,
            &Stroke { width: 0.55, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }

    // 3. Forged dark iron socket collar + pointed rounded iron spade blade
    let blade_pts = [
        pt(len - 5.8, -1.1),
        pt(len - 4.4, -3.1),
        pt(len - 1.2, -2.8),
        pt(len + 1.8, 0.0),
        pt(len - 1.2, 2.8),
        pt(len - 4.4, 3.1),
        pt(len - 5.8, 1.1),
    ];
    let mut pb = PathBuilder::new();
    pb.move_to(blade_pts[0].0, blade_pts[0].1);
    for &(x, y) in &blade_pts[1..] {
        pb.line_to(x, y);
    }
    pb.close();
    if let Some(path) = pb.finish() {
        paint.set_color_rgba8(78, 82, 88, 255);
        p.fill_path(&path, &paint, FillRule::Winding, t, None);
        paint.set_color_rgba8(34, 36, 40, 245);
        p.stroke_path(&path, &paint, &Stroke { width: 0.65, ..Stroke::default() }, t, None);
    }
    // Bright sharpened steel cutting edge along tip of spade
    let mut pb = PathBuilder::new();
    let e0 = pt(len - 1.4, -2.5);
    let e1 = pt(len + 1.5, 0.0);
    let e2 = pt(len - 1.4, 2.5);
    pb.move_to(e0.0, e0.1);
    pb.line_to(e1.0, e1.1);
    pb.line_to(e2.0, e2.1);
    if let Some(path) = pb.finish() {
        paint.set_color_rgba8(172, 180, 188, 210);
        p.stroke_path(
            &path,
            &paint,
            &Stroke { width: 0.75, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }

    // 4. Heaped dark wet mud clod on blade during scoop/lift (`phase == 2 || phase == 3`)
    if phase == 2 || phase == 3 {
        let mc = pt(len - 2.0, -0.5 * sx_sign);
        if let Some(mud) = PathBuilder::from_circle(mc.0, mc.1, 2.2) {
            paint.set_color_rgba8(54, 40, 28, 245);
            p.fill_path(&mud, &paint, FillRule::Winding, t, None);
        }
        if let Some(mud2) = PathBuilder::from_circle(mc.0 - 0.7, mc.1 - 0.6, 1.35) {
            paint.set_color_rgba8(78, 58, 40, 235);
            p.fill_path(&mud2, &paint, FillRule::Winding, t, None);
        }
    }
    // 5. Flying wet dark mud clods tossed forward into the moat on `phase == 4`
    if phase == 4 {
        for (k, (da, dc, r)) in [(3.2, -1.6, 1.25), (5.8, -0.4, 1.05), (4.5, 1.4, 0.90)]
            .into_iter()
            .enumerate()
        {
            let c = pt(len + da, dc * sx_sign);
            if let Some(clod) = PathBuilder::from_circle(c.0, c.1, r) {
                let col = if k == 0 { [58, 42, 28, 235] } else { [46, 34, 24, 215] };
                paint.set_color_rgba8(col[0], col[1], col[2], col[3]);
                p.fill_path(&clod, &paint, FillRule::Winding, t, None);
            }
        }
    }
}

/// Crisp forged medieval combat knife / rondel dagger for Archers & Crossbowmen in melee!
fn draw_combat_knife(p: &mut Pixmap, hx: f32, hy: f32, sx_sign: f32, deg: f32) {
    let rad = (deg * sx_sign).to_radians();
    let (sin_a, cos_a) = rad.sin_cos();
    let xf = |lx: f32, ly: f32| {
        let mx = lx * sx_sign;
        (hx + mx * cos_a - ly * sin_a, hy + mx * sin_a + ly * cos_a)
    };
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let mut paint = Paint { anti_alias: true, ..Paint::default() };

    let mut fill_poly = |p: &mut Pixmap, pts: &[(f32, f32)], col: Color| {
        let mut pb = PathBuilder::new();
        let p0 = xf(pts[0].0, pts[0].1);
        pb.move_to(p0.0, p0.1);
        for &(u, v) in &pts[1..] {
            let pt = xf(u, v);
            pb.line_to(pt.0, pt.1);
        }
        pb.close();
        if let Some(path) = pb.finish() {
            paint.set_color(col);
            p.fill_path(&path, &paint, FillRule::Winding, t, None);
        }
    };

    // Dark forged outline around blade & guard
    fill_poly(
        p,
        &[(-4.2, -1.5), (0.6, -1.6), (0.6, -3.3), (2.4, -3.3), (2.4, -1.9), (12.8, 0.0), (2.4, 1.9), (2.4, 3.3), (0.6, 3.3), (0.6, 1.6), (-4.2, 1.5)],
        Color::from_rgba8(24, 20, 18, 240),
    );
    // Wrapped dark-leather grip + bronze pommel
    fill_poly(
        p,
        &[(-3.6, -1.0), (0.8, -1.0), (0.8, 1.0), (-3.6, 1.0)],
        Color::from_rgba8(96, 62, 36, 255),
    );
    // Brass crossguard
    fill_poly(
        p,
        &[(0.9, -2.7), (2.2, -2.7), (2.2, 2.7), (0.9, 2.7)],
        Color::from_rgba8(204, 162, 74, 255),
    );
    // Upper sunlit steel blade bevel
    fill_poly(
        p,
        &[(2.2, -1.35), (12.0, 0.0), (2.2, 0.0)],
        Color::from_rgba8(232, 238, 246, 255),
    );
    // Lower shaded steel blade bevel
    fill_poly(
        p,
        &[(2.2, 0.0), (12.0, 0.0), (2.2, 1.35)],
        Color::from_rgba8(148, 158, 174, 255),
    );
}

fn draw_crossbow_bolt(p: &mut Pixmap, wx: f32, wy: f32, sx_sign: f32, deg: f32) {
    let rad = (deg * sx_sign).to_radians();
    let (sin_a, cos_a) = rad.sin_cos();
    let xf = |lx: f32, ly: f32| {
        let mx = lx * sx_sign;
        (wx + mx * cos_a - ly * sin_a, wy + mx * sin_a + ly * cos_a)
    };
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let tail = xf(1.0, -0.5);
    let tip = xf(13.5, -0.5);
    let mut pb = PathBuilder::new();
    pb.move_to(tail.0, tail.1);
    pb.line_to(tip.0, tip.1);
    if let Some(path) = pb.finish() {
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color(Color::from_rgba8(196, 152, 92, 255));
        p.stroke_path(
            &path,
            &paint,
            &Stroke { width: 1.0, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }
    // Sharp forged steel crossbow quarrel bodkin point (not a white circle!)
    let tl = xf(11.4, -2.0);
    let tr = xf(11.4, 1.0);
    let tp = xf(15.2, -0.5);
    let mut qp = PathBuilder::new();
    qp.move_to(tp.0, tp.1);
    qp.line_to(tl.0, tl.1);
    qp.line_to(tr.0, tr.1);
    qp.close();
    if let Some(path) = qp.finish() {
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color(Color::from_rgba8(186, 194, 206, 255));
        p.fill_path(&path, &paint, FillRule::Winding, t, None);
    }
}

fn draw_archer_string_and_arrow(
    p: &mut Pixmap,
    wx: f32,
    wy: f32,
    sx_sign: f32,
    bow_deg: f32,
    draw: f32,
    scale: f32,
) {
    let rad = (bow_deg * sx_sign).to_radians();
    let (sin_a, cos_a) = rad.sin_cos();
    let xform = |lx: f32, ly: f32| {
        let mx = lx * sx_sign * scale;
        let my = ly * scale;
        (wx + mx * cos_a - my * sin_a, wy + mx * sin_a + my * cos_a)
    };
    let top_nock = xform(-10.0, -52.0);
    let bot_nock = xform(-10.0, 52.0);
    let nock_pull = -10.0 - draw * 24.0;
    let mid_string = xform(nock_pull, -1.5);

    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let mut pb = PathBuilder::new();
    pb.move_to(top_nock.0, top_nock.1);
    pb.line_to(mid_string.0, mid_string.1);
    pb.line_to(bot_nock.0, bot_nock.1);
    if let Some(path) = pb.finish() {
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color(Color::from_rgba8(236, 228, 206, 220));
        p.stroke_path(
            &path,
            &paint,
            &Stroke { width: 0.75, line_cap: LineCap::Round, ..Stroke::default() },
            t,
            None,
        );
    }
    if draw > 0.12 {
        let arrow_tail = xform(nock_pull - 2.0, -1.5);
        let arrow_tip = xform(nock_pull + 50.0, -1.5);
        let mut ap = PathBuilder::new();
        ap.move_to(arrow_tail.0, arrow_tail.1);
        ap.line_to(arrow_tip.0, arrow_tip.1);
        if let Some(path) = ap.finish() {
            let mut paint = Paint { anti_alias: true, ..Paint::default() };
            paint.set_color(Color::from_rgba8(186, 134, 76, 255));
            p.stroke_path(
                &path,
                &paint,
                &Stroke { width: 1.05, line_cap: LineCap::Round, ..Stroke::default() },
                t,
                None,
            );
        }
        // White feather fletching
        let fl_a = xform(nock_pull + 2.0, -6.0);
        let fl_b = xform(nock_pull + 2.0, 3.0);
        let mut fp = PathBuilder::new();
        fp.move_to(arrow_tail.0, arrow_tail.1);
        fp.line_to(fl_a.0, fl_a.1);
        fp.move_to(arrow_tail.0, arrow_tail.1);
        fp.line_to(fl_b.0, fl_b.1);
        if let Some(path) = fp.finish() {
            let mut paint = Paint { anti_alias: true, ..Paint::default() };
            paint.set_color(Color::from_rgba8(244, 240, 228, 235));
            p.stroke_path(
                &path,
                &paint,
                &Stroke { width: 0.85, line_cap: LineCap::Round, ..Stroke::default() },
                t,
                None,
            );
        }
        // Forged steel broadhead arrowhead (crisp pointed diamond, not a round white dot!)
        let tip_l = xform(nock_pull + 43.5, -4.2);
        let tip_r = xform(nock_pull + 43.5, 1.2);
        let tip_p = xform(nock_pull + 53.5, -1.5);
        let mut tp = PathBuilder::new();
        tp.move_to(tip_p.0, tip_p.1);
        tp.line_to(tip_l.0, tip_l.1);
        tp.line_to(tip_r.0, tip_r.1);
        tp.close();
        if let Some(path) = tp.finish() {
            let mut paint = Paint { anti_alias: true, ..Paint::default() };
            paint.set_color(Color::from_rgba8(186, 194, 204, 255));
            p.fill_path(&path, &paint, FillRule::Winding, t, None);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_part(
    dst: &mut Pixmap,
    atlas: &art_pack::RawImage,
    mask: &art_pack::RawImage,
    row_slot: usize,
    col_slot: usize,
    screen_px: f32,
    screen_py: f32,
    part_pivot_x: f32,
    part_pivot_y: f32,
    dest_size: f32,
    livery: Rgb,
    shade: f32,
    flip_x: bool,
    angle_rad: f32,
) {
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let cell_x0 = col_slot * CELL;
    let cell_y0 = row_slot * CELL;
    let inv = CELL as f32 / dest_size;
    let (sin_a, cos_a) = angle_rad.sin_cos();
    let rad_px = (dest_size * 0.78).ceil() as i32;
    let x0 = (screen_px as i32 - rad_px).max(0);
    let x1 = (screen_px as i32 + rad_px).min(dw);
    let y0 = (screen_py as i32 - rad_px).max(0);
    let y1 = (screen_py as i32 + rad_px).min(dh);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let liv = [f32::from(livery[0]), f32::from(livery[1]), f32::from(livery[2])];
    let data = dst.data_mut();
    let pitch = dw as usize;
    let aw = atlas.width;

    for py in y0..y1 {
        let ry = (py as f32 + 0.5) - screen_py;
        let row = py as usize * pitch;
        for px in x0..x1 {
            let rx = (px as f32 + 0.5) - screen_px;
            let ux = rx * cos_a + ry * sin_a;
            let uy = -rx * sin_a + ry * cos_a;

            let su_raw = if flip_x {
                part_pivot_x - ux * inv - 0.5
            } else {
                part_pivot_x + ux * inv - 0.5
            };
            let sv = part_pivot_y + uy * inv - 0.5;
            if su_raw < -0.5 || su_raw >= CELL as f32 - 0.5 || sv < -0.5 || sv >= CELL as f32 - 0.5 {
                continue;
            }
            let ix0 = (su_raw.floor() as i32).clamp(0, CELL as i32 - 1) as usize;
            let iy0 = (sv.floor() as i32).clamp(0, CELL as i32 - 1) as usize;
            let ix1 = (ix0 + 1).min(CELL - 1);
            let iy1 = (iy0 + 1).min(CELL - 1);
            let fx = (su_raw - su_raw.floor()).clamp(0.0, 1.0);
            let fy = (sv - sv.floor()).clamp(0.0, 1.0);

            let p00 = ((cell_y0 + iy0) * aw + cell_x0 + ix0) * 4;
            let p10 = ((cell_y0 + iy0) * aw + cell_x0 + ix1) * 4;
            let p01 = ((cell_y0 + iy1) * aw + cell_x0 + ix0) * 4;
            let p11 = ((cell_y0 + iy1) * aw + cell_x0 + ix1) * 4;

            let sample = |buf: &[u8], ch: usize| {
                let top = f32::from(buf[p00 + ch]) + (f32::from(buf[p10 + ch]) - f32::from(buf[p00 + ch])) * fx;
                let bot = f32::from(buf[p01 + ch]) + (f32::from(buf[p11 + ch]) - f32::from(buf[p01 + ch])) * fx;
                top + (bot - top) * fy
            };
            let a = sample(&atlas.rgba, 3);
            if a < 2.0 {
                continue;
            }
            let mut r = sample(&atlas.rgba, 0);
            let mut g = sample(&atlas.rgba, 1);
            let mut b = sample(&atlas.rgba, 2);

            let mw = sample(&mask.rgba, 0) / 255.0;
            if mw > 0.01 {
                let ml = sample(&mask.rgba, 1) / 168.0;
                // Subtle linen/wool weave micro-grain anchored in atlas texels so faction tunics
                // look like weathered dyed cloth rather than flat digital color fills!
                let grain_h = ((ix0.wrapping_mul(73) ^ iy0.wrapping_mul(151)) & 31) as f32 * (1.0 / 31.0) - 0.5;
                let weave = 1.0 + grain_h * 0.10;
                r = r * (1.0 - mw) + (liv[0] * ml * weave).clamp(0.0, 255.0) * mw;
                g = g * (1.0 - mw) + (liv[1] * ml * weave).clamp(0.0, 255.0) * mw;
                b = b * (1.0 - mw) + (liv[2] * ml * weave).clamp(0.0, 255.0) * mw;
            }

            // Realistic material contrast & subtle weathered desaturation matching the siege engines:
            // deepens shadow crevices while preserving specular steel glints!
            let luma = r * 0.299 + g * 0.587 + b * 0.114;
            let contrast = 0.88 + (luma / 255.0) * 0.22;
            r = (luma + (r - luma) * 0.90) * contrast;
            g = (luma + (g - luma) * 0.90) * contrast;
            b = (luma + (b - luma) * 0.90) * contrast;

            let sa = a.round().clamp(0.0, 255.0) as u8;
            let af = f32::from(sa) * (1.0 / 255.0);
            let sr = ((r * shade).clamp(0.0, 255.0) * af).floor().min(f32::from(sa)) as u8;
            let sg = ((g * shade).clamp(0.0, 255.0) * af).floor().min(f32::from(sa)) as u8;
            let sb = ((b * shade).clamp(0.0, 255.0) * af).floor().min(f32::from(sa)) as u8;
            blend_over(&mut data[(row + px as usize) * 4..], [sr, sg, sb, sa]);
        }
    }
}

fn paint_engine(p: &mut Pixmap, k: Key, _slot: usize) {
    let cx = 32.0;
    let foot_y = 48.0;
    shadow(p, (cx + 2.5, foot_y - 2.0), (16.0, 8.0));
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let mut paint = Paint::default();
    let liv = LIVERY[k.team as usize];
    paint.set_color_rgba8(liv[0], liv[1], liv[2], 255);
    if let Some(r) = tiny_skia::Rect::from_xywh(cx - 12.0, foot_y - 22.0, 24.0, 18.0) {
        p.fill_rect(r, &paint, t, None);
    }
}

#[inline]
fn blend_over(dst: &mut [u8], src: [u8; 4]) {
    if src[3] == 255 {
        dst[..4].copy_from_slice(&src);
    } else if src[3] > 0 {
        let inv = 255 - u16::from(src[3]);
        let na = src[3].saturating_add(((u16::from(dst[3]) * inv + 127) / 255) as u8);
        dst[0] = src[0].saturating_add(((u16::from(dst[0]) * inv + 127) / 255) as u8).min(na);
        dst[1] = src[1].saturating_add(((u16::from(dst[1]) * inv + 127) / 255) as u8).min(na);
        dst[2] = src[2].saturating_add(((u16::from(dst[2]) * inv + 127) / 255) as u8).min(na);
        dst[3] = na;
    }
}

fn shadow(p: &mut Pixmap, (x, y): (f32, f32), (rx, ry): (f32, f32)) {
    let Some(path) = PathBuilder::from_circle(0.0, 0.0, 1.0) else { return };
    let origin = Point::zero();
    let pigment = |a| Color::from_rgba8(20, 32, 22, a);
    let paint = Paint {
        shader: RadialGradient::new(
            origin,
            origin,
            1.0,
            vec![
                GradientStop::new(0.0, pigment(145)),
                GradientStop::new(0.55, pigment(82)),
                GradientStop::new(1.0, pigment(0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap(),
        ..Paint::default()
    };
    let transform = Transform::from_row(rx, 0.0, 0.0, ry, x, y)
        .post_concat(Transform::from_scale(SCALE as f32, SCALE as f32));
    p.fill_path(&path, &paint, FillRule::Winding, transform, None);
}

#[cfg(test)]
mod map_army_tests {
    use super::*;

    #[test]
    fn campaign_map_soldier_stands_still_when_stationary_and_marches_when_moving() {
        let clip = Clip { x0: 0, y0: 0, x1: 96, y1: 96 };
        let pal = l2_formats::Palette::from_entries([[0, 0, 0]; 256]);
        let render = |moving: bool, phase: u8| -> Vec<u8> {
            let mut canvas = Canvas::new(96, 96);
            canvas.enable_detail();
            draw_map_troop_posed(&mut canvas, Troop::Swordsmen, 1, 3, moving, phase, (48, 56), clip);
            let mut rgba = vec![0u8; 96 * SCALE * 96 * SCALE * 4];
            canvas.to_rgba_at(&pal, SCALE, &mut rgba);
            rgba
        };
        let still_0 = render(false, 0);
        let still_5 = render(false, 5);
        let march_2 = render(true, 2);
        let march_6 = render(true, 6);
        assert_eq!(still_0, still_5, "stationary campaign army must be pixel-identical across tick phases");
        assert_ne!(still_0, march_2, "moving campaign army must switch to marching stride");
        assert_ne!(march_2, march_6, "moving campaign army must animate across stride phases");
    }
}
