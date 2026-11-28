//! Articulated high-resolution AoE2/EE medieval soldiers and siege engines.
//! Every soldier is composed from real painted concept-art parts (body/torso,
//! independent back & front legs or warhorse legs, shield, and unique weapon)
//! with live 6-faction heraldic livery recoloring, true striding/galloping walks,
//! dynamic bowstring & arrow drawing, and 4 varied weapon-specific combat moves
//! per troop type (zero paper-cutout shaking and zero slash-arc strokes).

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
const CELL: usize = 128;
const CACHE: usize = 1024;
type Rgb = [u8; 3];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    troop: Troop,
    team: Colour,
    facing: u8,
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
}

pub(crate) fn draw_troop(
    canvas: &mut Canvas,
    fighter: &Fighter,
    team: Colour,
    pose: Pose,
    tick: u32,
    (x, y): (i32, i32),
) {
    let (motion, step, combo) = match fighter.anim {
        Motion::Idle => {
            // Subtle idle breathing / weight shift (never frozen)
            let idle_step = ((tick / 16 + pose.index as u32 * 3) % 4) as u8;
            (0, idle_step, (pose.index as u8) & 3)
        }
        Motion::Walking => {
            // Smooth 8-frame articulated stride / horse gallop cycle
            (1, (pose.phase / 3) % 8, 0)
        }
        Motion::Attacking => {
            if pose.defending {
                // Active defensive shield/weapon guard shifting organically
                let guard_step = ((tick / 8 + pose.index as u32) % 4) as u8;
                (6, guard_step, ((pose.index as u32 + tick / 24) & 3) as u8)
            } else {
                // 4 varied unique-weapon attack combos changing smoothly between strike cycles
                let cycle = tick / 18;
                let c = (((pose.index as u32).wrapping_mul(7).wrapping_add(cycle))
                    ^ ((cycle / 3).wrapping_mul(5))) & 3;
                let s = ((pose.phase / 3) % 6) as u8;
                (2, s, c as u8)
            }
        }
        Motion::Shooting => {
            let s = (pose.swing / 4).min(5) as u8;
            (3, s, ((pose.index as u32 + tick / 32) & 1) as u8)
        }
        Motion::Shovelling => (4, (pose.phase / 3) % 6, 0),
        Motion::Dying => (5, (pose.corpse / 4).min(5) as u8, (pose.index as u8) & 1),
    };
    let facing = match fighter.anim {
        Motion::Walking | Motion::Dying | Motion::Shovelling => fighter.facing,
        Motion::Idle if fighter.troop == Troop::Knights => fighter.facing,
        _ => fighter.facing_drawn,
    } & 7;
    let key = Key { troop: fighter.troop, team, facing, motion, step, combo };
    draw_cached_clipped(canvas, key, x - 16, y - 24, FIELD_CLIP);
}

/// Draw a high-res troop sprite clipped to a custom viewport (used for campaign map armies).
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
    let key = Key {
        troop,
        team,
        facing: facing & 7,
        motion: 1,
        step: phase % 8,
        combo: 0,
    };
    draw_cached_clipped(canvas, key, cx - 32, cy - 46, clip);
}

pub(crate) fn draw_siege_engine(
    canvas: &mut Canvas,
    fighter: &Fighter,
    team: Colour,
    pose: Pose,
    (x, y): (i32, i32),
) {
    let (motion, step) = match fighter.anim {
        Motion::Walking => (1, (pose.phase / 4) % 4),
        Motion::Attacking | Motion::Shooting => (3, (pose.swing / 5).min(4) as u8),
        Motion::Dying => (5, (pose.corpse / 4).min(5) as u8),
        _ => (0, 0),
    };
    let key = Key {
        troop: fighter.troop,
        team,
        facing: fighter.facing & 7,
        motion,
        step,
        combo: 0,
    };
    draw_cached_clipped(canvas, key, x - 16, y - 24, FIELD_CLIP);
}

fn draw_cached_clipped(canvas: &mut Canvas, key: Key, ox: i32, oy: i32, clip: Clip) {
    if !canvas.has_detail() {
        return;
    }
    let slot = (key.troop as usize * 1021
        ^ key.team as usize * 6791
        ^ key.facing as usize * 17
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

// High-contrast Age of Empires II / Empire Earth heraldic faction liveries:
// 0 Ivory White, 1 Crimson Red, 2 Royal Gold, 3 Iron Slate, 4 Royal Purple, 5 Royal Blue
const LIVERY: [Rgb; 6] = [
    [238, 232, 212],
    [214, 48, 38],
    [242, 188, 46],
    [98, 120, 134],
    [168, 76, 186],
    [48, 118, 224],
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

/// Articulated pose for a soldier (angles in degrees, offsets in logical pixels in facing-right local space).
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
    bow_draw: f32, // 0..1 string draw for Archer (draws live bowstring + feathered arrow!)
    dim: f32,
}

fn compute_rig_pose(troop: Troop, k: Key) -> RigPose {
    let mut r = RigPose { dim: 1.0, ..RigPose::default() };
    let mounted = troop == Troop::Knights;

    // Rest weapon angles (each weapon part's painted default orientation):
    // Peasant pitchfork: vertical -> tilt slightly forward +12° at rest
    // Archer longbow: vertical facing right -> 0°
    // Crossbow: horizontal right -> +10° at rest
    // Pikeman pike: horizontal right -> -42° carried diagonally upward at rest
    // Maceman mace: vertical up -> +25° carried ready
    // Swordsman sword: vertical up -> +32° carried ready
    // Knight lance: horizontal left -> +18° angled upward at rest (note Knight faces left natively!)
    let rest_w_deg = match troop {
        Troop::Peasants => 10.0,
        Troop::Archers => 0.0,
        Troop::Crossbowmen => 12.0,
        Troop::Pikemen => -42.0,
        Troop::Macemen => 24.0,
        Troop::Swordsmen => 30.0,
        Troop::Knights => 20.0,
        _ => 0.0,
    };
    r.weapon_deg = rest_w_deg;

    match k.motion {
        0 => {
            // Idle: subtle alive breathing & gentle weapon readiness
            let breath = [0.0, -0.35, -0.5, -0.2][k.step as usize % 4];
            r.body_dy = breath;
            r.weapon_dy = breath * 0.8;
            r.weapon_deg = rest_w_deg + breath * 4.0;
            r.shield_dy = breath * 0.6;
        }
        1 => {
            // Walking / Galloping: genuine 8-frame articulated limb stride (zero shaking!)
            let theta = (k.step as f32 / 8.0) * TAU;
            let (s, c) = theta.sin_cos();
            if mounted {
                // Authentic 4-beat warhorse gallop
                let s_hind = (theta + 1.85).sin();
                let c_hind = (theta + 1.85).cos();
                r.front_leg_deg = s * 34.0;
                r.front_leg_dy = (-c).max(0.0) * -2.2;
                r.back_leg_deg = s_hind * 30.0;
                r.back_leg_dy = (-c_hind).max(0.0) * -1.8;
                r.body_dy = -s.max(0.0) * 1.9;
                r.body_deg = (theta + 0.5).sin() * 6.5;
                r.weapon_deg = 12.0 + r.body_deg * 0.6;
                r.shield_dy = r.body_dy * 0.7;
            } else {
                // Smooth alternating biped marching stride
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
                r.weapon_deg = rest_w_deg + s * 12.0;
            }
        }
        2 => {
            // Multi-move unique-weapon melee combat: 4 distinct choreographed moves per troop!
            let i = (k.step as usize) % 6;
            match troop {
                Troop::Swordsmen => match k.combo & 3 {
                    0 => {
                        // Move 0: High Diagonal Downward Cleave
                        r.weapon_deg = [-20.0, -96.0, -108.0, 62.0, 84.0, 36.0][i];
                        r.weapon_dx = [-1.0, -3.5, -2.0, 5.5, 4.5, 1.5][i];
                        r.weapon_dy = [0.0, -4.5, -5.0, 2.5, 3.0, 0.5][i];
                        r.body_deg = [-2.0, -9.0, -6.0, 12.0, 9.0, 2.0][i];
                        r.body_dx = [0.0, -1.5, -0.5, 3.5, 2.5, 0.5][i];
                        r.front_leg_deg = [0.0, -10.0, -5.0, 22.0, 16.0, 6.0][i];
                        r.back_leg_deg = [0.0, 8.0, 6.0, -20.0, -14.0, -4.0][i];
                        r.shield_dx = [0.0, 2.5, 3.0, -1.5, -1.0, 0.0][i];
                        r.shield_dy = [0.0, -2.0, -2.0, 1.0, 0.5, 0.0][i];
                    }
                    1 => {
                        // Move 1: Wide Horizontal Gut Slash
                        r.weapon_deg = [55.0, 108.0, 92.0, 12.0, -28.0, 20.0][i];
                        r.weapon_dx = [-2.0, -4.5, 2.0, 7.0, 3.5, 0.5][i];
                        r.weapon_dy = [1.5, 2.0, 1.0, 0.0, -1.5, 0.5][i];
                        r.body_deg = [-5.0, -8.0, 4.0, 11.0, 6.0, 1.0][i];
                        r.body_dx = [-1.0, -2.0, 1.5, 4.0, 2.0, 0.0][i];
                        r.front_leg_deg = [-6.0, -12.0, 10.0, 24.0, 14.0, 4.0][i];
                        r.back_leg_deg = [4.0, 10.0, -8.0, -18.0, -10.0, -2.0][i];
                    }
                    2 => {
                        // Move 2: Piercing Forward Sword Thrust
                        r.weapon_deg = [68.0, 86.0, 90.0, 90.0, 86.0, 44.0][i];
                        r.weapon_dx = [-2.5, -5.0, 9.5, 11.0, 5.5, 1.0][i];
                        r.weapon_dy = [1.0, 1.5, 0.5, 0.5, 1.0, 0.5][i];
                        r.body_deg = [-3.0, -6.0, 14.0, 15.0, 8.0, 2.0][i];
                        r.body_dx = [-1.0, -2.0, 4.5, 5.0, 2.5, 0.5][i];
                        r.front_leg_deg = [-4.0, -8.0, 26.0, 28.0, 14.0, 4.0][i];
                        r.back_leg_deg = [4.0, 10.0, -24.0, -26.0, -12.0, -4.0][i];
                        r.shield_dx = [0.0, 1.5, -2.5, -2.5, -1.0, 0.0][i];
                    }
                    _ => {
                        // Move 3: Heraldic Kite Shield Slam + Fast Upward Riposte
                        r.shield_dx = [0.0, -2.0, 7.5, 6.0, 2.0, 0.0][i];
                        r.shield_dy = [0.0, -1.5, -2.5, -1.5, -0.5, 0.0][i];
                        r.shield_deg = [0.0, -12.0, 18.0, 10.0, 4.0, 0.0][i];
                        r.weapon_deg = [48.0, 95.0, 112.0, -18.0, -42.0, 18.0][i];
                        r.weapon_dx = [-2.0, -3.0, -2.5, 6.0, 4.5, 1.0][i];
                        r.body_deg = [0.0, -4.0, 9.0, 11.0, 5.0, 1.0][i];
                        r.front_leg_deg = [0.0, -6.0, 18.0, 22.0, 12.0, 4.0][i];
                        r.back_leg_deg = [0.0, 6.0, -16.0, -18.0, -10.0, -2.0][i];
                    }
                },
                Troop::Macemen => match k.combo & 3 {
                    0 => {
                        // Move 0: Crushing Overhead Morningstar Smash
                        r.weapon_deg = [-18.0, -104.0, -118.0, 68.0, 88.0, 32.0][i];
                        r.weapon_dx = [-1.5, -4.0, -2.5, 5.5, 4.5, 1.0][i];
                        r.weapon_dy = [0.0, -5.0, -5.5, 3.0, 3.5, 0.5][i];
                        r.body_deg = [-3.0, -11.0, -8.0, 14.0, 10.0, 2.0][i];
                        r.body_dx = [0.0, -1.5, -0.5, 3.5, 2.5, 0.5][i];
                        r.front_leg_deg = [0.0, -12.0, -6.0, 24.0, 16.0, 6.0][i];
                        r.back_leg_deg = [0.0, 10.0, 8.0, -22.0, -14.0, -4.0][i];
                    }
                    1 => {
                        // Move 1: Buckler Shield Bash + Heavy Follow-through
                        r.shield_dx = [0.0, -2.0, 8.0, 6.5, 2.5, 0.0][i];
                        r.shield_deg = [0.0, -14.0, 22.0, 12.0, 4.0, 0.0][i];
                        r.weapon_deg = [20.0, -64.0, -82.0, 58.0, 74.0, 28.0][i];
                        r.weapon_dx = [-1.0, -3.5, -2.5, 6.0, 4.5, 1.0][i];
                        r.body_deg = [0.0, -5.0, 8.0, 13.0, 7.0, 1.0][i];
                        r.front_leg_deg = [0.0, -6.0, 16.0, 24.0, 12.0, 4.0][i];
                        r.back_leg_deg = [0.0, 6.0, -14.0, -20.0, -10.0, -2.0][i];
                    }
                    2 => {
                        // Move 2: Low Sweeping Flail Uppercut
                        r.weapon_deg = [82.0, 128.0, 110.0, -12.0, -58.0, 10.0][i];
                        r.weapon_dx = [-1.5, -3.0, 2.0, 6.5, 3.0, 0.5][i];
                        r.weapon_dy = [2.5, 4.0, 2.0, -2.0, -4.0, 0.0][i];
                        r.body_deg = [4.0, 8.0, 10.0, -4.0, -7.0, 0.0][i];
                        r.front_leg_deg = [6.0, 12.0, 20.0, 14.0, 6.0, 2.0][i];
                        r.back_leg_deg = [-4.0, -10.0, -18.0, -12.0, -6.0, -2.0][i];
                    }
                    _ => {
                        // Move 3: Guarded Heavy Side Cleave
                        r.shield_dx = [2.5, 3.5, 3.5, 2.0, 1.5, 1.0][i];
                        r.shield_dy = [-2.0, -3.0, -3.0, -2.0, -1.5, -0.5][i];
                        r.weapon_deg = [-30.0, -76.0, 48.0, 76.0, 46.0, 24.0][i];
                        r.weapon_dx = [-1.0, -2.5, 5.5, 6.5, 3.5, 0.5][i];
                        r.body_deg = [-2.0, -6.0, 9.0, 10.0, 5.0, 1.0][i];
                        r.front_leg_deg = [0.0, -6.0, 18.0, 20.0, 10.0, 2.0][i];
                        r.back_leg_deg = [0.0, 6.0, -16.0, -18.0, -8.0, -2.0][i];
                    }
                },
                Troop::Pikemen => match k.combo & 3 {
                    0 => {
                        // Move 0: Full-Reach High Pike Thrust
                        r.weapon_deg = [-14.0, -6.0, -2.0, -2.0, -8.0, -24.0][i];
                        r.weapon_dx = [-2.5, -6.5, 11.5, 13.0, 5.5, -0.5][i];
                        r.weapon_dy = [-0.5, -1.0, -1.5, -1.5, -0.5, 0.0][i];
                        r.body_deg = [-4.0, -8.0, 13.0, 14.0, 7.0, 1.0][i];
                        r.body_dx = [-1.0, -2.5, 4.0, 4.5, 2.0, 0.0][i];
                        r.front_leg_deg = [-6.0, -10.0, 26.0, 28.0, 14.0, 4.0][i];
                        r.back_leg_deg = [6.0, 10.0, -24.0, -26.0, -12.0, -4.0][i];
                    }
                    1 => {
                        // Move 1: Low Gut Lunge
                        r.weapon_deg = [8.0, 14.0, 10.0, 10.0, 6.0, -16.0][i];
                        r.weapon_dx = [-2.0, -6.0, 10.5, 12.0, 5.0, 0.0][i];
                        r.weapon_dy = [2.0, 3.0, 2.5, 2.5, 1.5, 0.5][i];
                        r.body_deg = [2.0, 0.0, 16.0, 16.0, 9.0, 2.0][i];
                        r.body_dy = [0.5, 1.0, 2.0, 2.0, 1.0, 0.0][i];
                        r.front_leg_deg = [4.0, -4.0, 28.0, 30.0, 16.0, 4.0][i];
                        r.back_leg_deg = [-4.0, 6.0, -26.0, -26.0, -14.0, -4.0][i];
                    }
                    2 => {
                        // Move 2: Overhead Polearm Chop
                        r.weapon_deg = [-48.0, -74.0, -82.0, 22.0, 34.0, -18.0][i];
                        r.weapon_dx = [-1.0, -3.0, -1.5, 6.0, 4.5, 0.5][i];
                        r.weapon_dy = [-2.0, -5.0, -5.5, 2.0, 2.5, 0.0][i];
                        r.body_deg = [-4.0, -10.0, -8.0, 12.0, 8.0, 1.0][i];
                        r.front_leg_deg = [0.0, -10.0, -6.0, 22.0, 14.0, 4.0][i];
                        r.back_leg_deg = [0.0, 8.0, 6.0, -20.0, -12.0, -4.0][i];
                    }
                    _ => {
                        // Move 3: Braced Anti-Cavalry Upward Skewering Thrust
                        r.weapon_deg = [-34.0, -30.0, -24.0, -24.0, -28.0, -36.0][i];
                        r.weapon_dx = [-2.0, -5.5, 9.5, 11.0, 4.5, 0.0][i];
                        r.weapon_dy = [1.0, 2.0, -3.5, -4.0, -1.5, 0.0][i];
                        r.body_deg = [-6.0, -10.0, 6.0, 8.0, 2.0, -2.0][i];
                        r.front_leg_deg = [8.0, 12.0, 24.0, 24.0, 14.0, 6.0][i];
                        r.back_leg_deg = [-8.0, -12.0, -22.0, -22.0, -12.0, -6.0][i];
                    }
                },
                Troop::Peasants => match k.combo & 3 {
                    0 => {
                        // Move 0: Two-handed Pitchfork Forward Thrust
                        r.weapon_deg = [52.0, 82.0, 88.0, 88.0, 80.0, 32.0][i];
                        r.weapon_dx = [-2.0, -5.5, 9.0, 10.5, 4.5, 0.5][i];
                        r.weapon_dy = [1.0, 1.5, 0.5, 0.5, 1.0, 0.5][i];
                        r.body_deg = [-3.0, -7.0, 14.0, 15.0, 8.0, 2.0][i];
                        r.front_leg_deg = [-4.0, -8.0, 24.0, 26.0, 14.0, 4.0][i];
                        r.back_leg_deg = [4.0, 8.0, -22.0, -24.0, -12.0, -4.0][i];
                    }
                    1 => {
                        // Move 1: High Overhead Pitchfork Slam
                        r.weapon_deg = [-16.0, -78.0, -90.0, 56.0, 74.0, 24.0][i];
                        r.weapon_dx = [-1.0, -3.0, -2.0, 5.0, 4.0, 0.5][i];
                        r.weapon_dy = [0.0, -4.5, -5.0, 2.5, 3.0, 0.5][i];
                        r.body_deg = [-2.0, -9.0, -6.0, 12.0, 8.0, 1.0][i];
                        r.front_leg_deg = [0.0, -10.0, -4.0, 20.0, 14.0, 4.0][i];
                        r.back_leg_deg = [0.0, 8.0, 6.0, -18.0, -12.0, -4.0][i];
                    }
                    2 => {
                        // Move 2: Wide Horizontal Fork Sweep
                        r.weapon_deg = [60.0, 114.0, 96.0, 16.0, -24.0, 18.0][i];
                        r.weapon_dx = [-2.0, -4.0, 2.0, 6.5, 3.0, 0.5][i];
                        r.body_deg = [-4.0, -7.0, 4.0, 10.0, 5.0, 1.0][i];
                        r.front_leg_deg = [-4.0, -10.0, 10.0, 22.0, 12.0, 4.0][i];
                        r.back_leg_deg = [4.0, 8.0, -8.0, -16.0, -10.0, -2.0][i];
                    }
                    _ => {
                        // Move 3: Rapid Double-Jab
                        r.weapon_deg = [76.0, 86.0, 78.0, 88.0, 72.0, 26.0][i];
                        r.weapon_dx = [-2.5, 7.5, -1.5, 9.5, 3.0, 0.0][i];
                        r.body_deg = [2.0, 11.0, 4.0, 14.0, 6.0, 1.0][i];
                        r.front_leg_deg = [4.0, 18.0, 8.0, 24.0, 10.0, 2.0][i];
                        r.back_leg_deg = [-4.0, -16.0, -8.0, -22.0, -10.0, -2.0][i];
                    }
                },
                Troop::Knights => match k.combo & 3 {
                    0 => {
                        // Move 0: Couched Lance Full-Speed Charge Thrust (Knight native faces LEFT)
                        r.weapon_deg = [12.0, 4.0, -2.0, -2.0, 4.0, 14.0][i];
                        r.weapon_dx = [3.0, 6.0, -11.5, -13.0, -5.0, 0.5][i];
                        r.body_dx = [1.5, 3.0, -4.5, -5.0, -2.0, 0.0][i];
                        r.body_deg = [2.0, 4.0, -7.0, -8.0, -3.0, 0.0][i];
                        r.front_leg_deg = [-12.0, -22.0, 28.0, 32.0, 14.0, 4.0][i];
                        r.back_leg_deg = [10.0, 18.0, -24.0, -28.0, -12.0, -4.0][i];
                    }
                    1 => {
                        // Move 1: High Overhead Lance Strike
                        r.weapon_deg = [24.0, 66.0, 76.0, -26.0, -38.0, 12.0][i];
                        r.weapon_dx = [1.5, 3.0, 1.0, -6.5, -5.0, -1.0][i];
                        r.weapon_dy = [0.0, -4.5, -5.0, 2.5, 3.0, 0.5][i];
                        r.body_deg = [2.0, 8.0, 6.0, -9.0, -6.0, -1.0][i];
                        r.front_leg_deg = [0.0, 14.0, 18.0, -16.0, -10.0, 0.0][i];
                        r.back_leg_deg = [0.0, -10.0, -12.0, 14.0, 8.0, 0.0][i];
                    }
                    2 => {
                        // Move 2: Warhorse Rearing Slam!
                        r.body_deg = [4.0, 16.0, 22.0, -4.0, -8.0, 0.0][i];
                        r.body_dy = [-0.5, -3.5, -4.8, 0.5, 1.0, 0.0][i];
                        r.front_leg_deg = [10.0, 36.0, 48.0, -18.0, -12.0, 0.0][i];
                        r.front_leg_dy = [-1.0, -4.5, -6.0, 0.5, 0.5, 0.0][i];
                        r.back_leg_deg = [-6.0, -18.0, -22.0, 8.0, 6.0, 0.0][i];
                        r.weapon_deg = [20.0, 46.0, 56.0, -20.0, -32.0, 10.0][i];
                        r.shield_dy = [-0.5, -3.0, -4.0, 0.5, 0.5, 0.0][i];
                    }
                    _ => {
                        // Move 3: Sweeping Cavalry Flank Strike + Shield Guard
                        r.shield_dx = [-1.0, -4.5, -6.0, -4.0, -1.5, 0.0][i];
                        r.shield_deg = [0.0, -10.0, -16.0, -10.0, -4.0, 0.0][i];
                        r.weapon_deg = [-28.0, -52.0, -18.0, 32.0, 46.0, 16.0][i];
                        r.weapon_dx = [2.0, 4.0, -5.5, -8.0, -3.5, 0.0][i];
                        r.body_deg = [3.0, 5.0, -6.0, -7.0, -3.0, 0.0][i];
                        r.front_leg_deg = [-8.0, -16.0, 20.0, 22.0, 10.0, 2.0][i];
                        r.back_leg_deg = [8.0, 14.0, -18.0, -20.0, -8.0, -2.0][i];
                    }
                },
                // Archer & Crossbowman in close melee: clubbing with bowstave / heavy crossbow stock!
                _ => match k.combo & 1 {
                    0 => {
                        r.weapon_deg = [-14.0, -66.0, -78.0, 48.0, 64.0, 20.0][i];
                        r.weapon_dx = [-1.0, -2.5, -1.5, 5.0, 4.0, 0.5][i];
                        r.body_deg = [-2.0, -7.0, -5.0, 11.0, 7.0, 1.0][i];
                        r.front_leg_deg = [0.0, -8.0, -4.0, 18.0, 12.0, 4.0][i];
                        r.back_leg_deg = [0.0, 6.0, 4.0, -16.0, -10.0, -2.0][i];
                    }
                    _ => {
                        r.weapon_deg = [20.0, 44.0, 34.0, -16.0, -24.0, 12.0][i];
                        r.weapon_dx = [-2.0, -4.0, 6.0, 7.5, 3.0, 0.5][i];
                        r.body_deg = [-3.0, -6.0, 10.0, 12.0, 6.0, 1.0][i];
                        r.front_leg_deg = [-4.0, -8.0, 20.0, 22.0, 12.0, 4.0][i];
                        r.back_leg_deg = [4.0, 8.0, -18.0, -20.0, -10.0, -2.0][i];
                    }
                },
            }
        }
        3 => {
            // Shooting (Archer longbow draw-aim-release; Crossbowman crank-aim-fire!)
            let i = (k.step as usize) % 6;
            if troop == Troop::Archers {
                r.bow_draw = [0.15, 0.58, 0.96, 1.0, 0.0, 0.0][i];
                r.weapon_deg = [-8.0, -3.0, 0.0, 0.0, -12.0, -6.0][i];
                r.weapon_dx = [0.0, 1.5, 2.8, 2.8, 1.5, 0.5][i];
                r.weapon_dy = [0.5, -1.0, -1.5, -1.5, -0.5, 0.0][i];
                r.body_deg = [-2.0, -5.0, -7.0, -7.0, 3.0, 0.0][i];
                r.front_leg_deg = [6.0, 10.0, 14.0, 14.0, 10.0, 6.0][i];
                r.back_leg_deg = [-6.0, -10.0, -14.0, -14.0, -10.0, -6.0][i];
            } else {
                // Crossbowman: dip to wind/load -> level to aim -> crisp shot recoil
                r.weapon_deg = [28.0, 18.0, 2.0, 0.0, -10.0, 6.0][i];
                r.weapon_dx = [-1.0, 0.0, 2.5, 2.8, -1.8, 0.5][i];
                r.weapon_dy = [2.0, 1.2, -0.8, -1.0, -1.5, 0.0][i];
                r.body_deg = [6.0, 3.0, 0.0, -1.0, -6.0, 0.0][i];
                r.front_leg_deg = [8.0, 8.0, 12.0, 12.0, 10.0, 6.0][i];
                r.back_leg_deg = [-8.0, -8.0, -12.0, -12.0, -10.0, -6.0][i];
            }
        }
        4 => {
            // Shovelling / Filling moat: rhythmic digging forward bend
            let i = (k.step as usize) % 6;
            r.body_deg = [6.0, 18.0, 24.0, 14.0, 4.0, 6.0][i];
            r.body_dy = [0.5, 2.0, 2.8, 1.5, 0.2, 0.5][i];
            r.weapon_deg = [34.0, 64.0, 78.0, 42.0, 18.0, 30.0][i];
            r.weapon_dy = [1.0, 3.5, 4.5, 1.5, -1.0, 0.5][i];
            r.front_leg_deg = [8.0, 16.0, 20.0, 14.0, 8.0, 8.0][i];
            r.back_leg_deg = [-8.0, -14.0, -18.0, -12.0, -8.0, -8.0][i];
        }
        5 => {
            // Dying: realistic articulated collapse (buckling knees, weapon drops, body falls)
            let t = (k.step as f32 / 4.0).min(1.0);
            let dir = if k.combo == 0 { 1.0 } else { -1.0 };
            r.body_deg = dir * t * 84.0;
            r.body_dx = dir * t * 4.5;
            r.body_dy = t * 11.5;
            r.front_leg_deg = dir * t * 62.0;
            r.back_leg_deg = dir * t * 34.0;
            r.front_leg_dy = t * 8.0;
            r.back_leg_dy = t * 8.5;
            r.weapon_deg = rest_w_deg + dir * t * 96.0;
            r.weapon_dx = dir * t * 8.5;
            r.weapon_dy = t * 12.5;
            r.shield_dx = -dir * t * 3.0;
            r.shield_dy = t * 11.0;
            r.shield_deg = dir * t * 68.0;
            r.dim = 1.0 - t * 0.26;
        }
        _ => {
            // Motion 6: Active defensive guard / shield parry!
            let i = (k.step as usize) % 4;
            let brace = [0.0, 1.2, 0.6, -0.4][i];
            r.body_deg = -4.0 - brace * 2.0;
            r.shield_dx = 3.2 + brace;
            r.shield_dy = -2.2 - brace * 0.4;
            r.shield_deg = -10.0 - brace * 4.0;
            r.weapon_deg = rest_w_deg - 16.0 - brace * 5.0;
            r.weapon_dx = -1.5;
            r.front_leg_deg = 12.0;
            r.back_leg_deg = -12.0;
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
    let (u, v) = FACING_DELTA[k.facing as usize];
    let (uf, vf) = (u as f32, v as f32);
    // Master parts face 3/4 right except Knight (native 3/4 left) -> flip cleanly by facing!
    let flip_x = if k.troop == Troop::Knights { uf > 0.0 } else { uf < 0.0 };
    let north_back = vf < -0.25;
    let mounted = k.troop == Troop::Knights;

    let rig = compute_rig_pose(k.troop, k);
    let livery = LIVERY[k.team as usize];
    let shade = if north_back { 0.94 } else { 1.04 } * rig.dim;

    let parts = art_pack::soldiers_parts();
    let mask = art_pack::soldiers_parts_mask();
    let s = SCALE as f32;
    let cx = 32.0_f32;
    let foot_y = 48.0_f32;
    // Map local facing-right offsets cleanly to screen-space X (respecting flip_x)
    let sx_sign = if flip_x { -1.0 } else { 1.0 };
    // Uniform scale factor mapping 128x128 part cells into crisp AoE2 battle stature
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
        Troop::Archers => (foot_y - 23.0, foot_y - 14.5, -2.6, 2.6, 0.0, 0.0, 7.6, -24.5),
        Troop::Crossbowmen => (foot_y - 23.0, foot_y - 14.5, -2.6, 2.8, 0.0, 0.0, 4.8, -22.0),
        Troop::Pikemen => (foot_y - 23.5, foot_y - 14.5, -2.5, 2.6, 0.0, 0.0, 2.0, -22.5),
        Troop::Macemen => (foot_y - 23.5, foot_y - 14.5, -2.5, 2.5, 6.8, -21.5, -5.8, -23.0),
        Troop::Swordsmen => (foot_y - 23.5, foot_y - 16.2, -2.4, 2.4, 4.8, -21.5, -4.8, -23.0),
        // Mounted Knight (native faces LEFT, so negative X is front of horse!)
        Troop::Knights => (foot_y - 22.5, foot_y - 14.0, 9.8, -5.8, 3.8, -26.5, -2.5, -30.0),
        _ => (foot_y - 23.0, foot_y - 14.5, -2.5, 2.5, 6.0, -21.0, -6.0, -23.0),
    };

    let bx = cx + rig.body_dx * sx_sign;
    let by = body_y + rig.body_dy;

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
        (rig.body_deg * sx_sign).to_radians(),
    );

    // 4. Shield (Col 3 — Maceman buckler, Swordsman & Knight heraldic kite shield)
    if matches!(k.troop, Troop::Macemen | Troop::Swordsmen | Troop::Knights) {
        let shx = bx + (shield_ox + rig.shield_dx) * sx_sign;
        let shy = foot_y + shield_oy + rig.body_dy + rig.shield_dy;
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
    }

    // 5. Unique Weapon (Col 4) — pivots dynamically through every combat move!
    let wx = bx + (weap_ox + rig.weapon_dx) * sx_sign;
    let wy = foot_y + weap_oy + rig.body_dy + rig.weapon_dy;
    let w_scale = match k.troop {
        Troop::Pikemen | Troop::Knights => part_px * 1.06,
        _ => part_px * 0.94,
    };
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
        w_scale,
        livery,
        shade * 1.05,
        flip_x,
        (rig.weapon_deg * sx_sign).to_radians(),
    );

    // 6. Live taut bowstring + nocked feathered arrow for Archer!
    if k.troop == Troop::Archers && k.motion != 5 {
        draw_archer_string_and_arrow(p, wx, wy, sx_sign, rig.weapon_deg, rig.bow_draw, unit_scale * 0.94);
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
    let nock_pull = -10.0 - draw * 26.0;
    let mid_string = xform(nock_pull, 0.0);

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
    // Draw nocked wooden arrow with white fletching & steel broadhead while drawing/aiming!
    if draw > 0.12 {
        let arrow_tail = xform(nock_pull - 2.0, 0.0);
        let arrow_tip = xform(nock_pull + 48.0, 0.0);
        let mut ap = PathBuilder::new();
        ap.move_to(arrow_tail.0, arrow_tail.1);
        ap.line_to(arrow_tip.0, arrow_tip.1);
        if let Some(path) = ap.finish() {
            let mut paint = Paint { anti_alias: true, ..Paint::default() };
            paint.set_color(Color::from_rgba8(178, 128, 72, 255));
            p.stroke_path(
                &path,
                &paint,
                &Stroke { width: 1.05, line_cap: LineCap::Round, ..Stroke::default() },
                t,
                None,
            );
        }
        // Steel broadhead tip
        if let Some(tip_c) = PathBuilder::from_circle(arrow_tip.0, arrow_tip.1, 1.35) {
            let mut paint = Paint { anti_alias: true, ..Paint::default() };
            paint.set_color(Color::from_rgba8(226, 234, 244, 255));
            p.fill_path(&tip_c, &paint, FillRule::Winding, t, None);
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
            // Inverse rotate around the part's exact anatomical pivot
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
                r = r * (1.0 - mw) + (liv[0] * ml).clamp(0.0, 255.0) * mw;
                g = g * (1.0 - mw) + (liv[1] * ml).clamp(0.0, 255.0) * mw;
                b = b * (1.0 - mw) + (liv[2] * ml).clamp(0.0, 255.0) * mw;
            }

            let sa = a.round().clamp(0.0, 255.0) as u8;
            let af = f32::from(sa) * (1.0 / 255.0);
            let sr = ((r * shade).clamp(0.0, 255.0) * af).floor().min(f32::from(sa)) as u8;
            let sg = ((g * shade).clamp(0.0, 255.0) * af).floor().min(f32::from(sa)) as u8;
            let sb = ((b * shade).clamp(0.0, 255.0) * af).floor().min(f32::from(sa)) as u8;
            blend_over(&mut data[(row + px as usize) * 4..], [sr, sg, sb, sa]);
        }
    }
}

fn paint_engine(p: &mut Pixmap, k: Key, slot: usize) {
    let (u, v) = FACING_DELTA[k.facing as usize];
    let (uf, vf) = (u as f32, v as f32);
    let flip_x = uf < 0.0;
    let bob = if k.motion == 1 { [0.0, -0.7, 0.0, -0.7][k.step as usize % 4] } else { 0.0 };
    let recoil = if k.motion == 3 { [0.0, -1.6, 2.4, 1.0, 0.0][k.step as usize % 5] } else { 0.0 };
    let dim = if k.motion == 5 { 0.65 } else { 1.0 };

    let cx = 32.0 + recoil * uf * 0.7;
    let foot_y = 48.0 + bob + recoil * vf * 0.4;
    shadow(p, (cx + 2.5, foot_y - 2.0), (18.0, 9.8));

    let engines = art_pack::siege_engines();
    let dest = 44.0 * SCALE as f32;
    let cell_x0 = slot * CELL;
    let dw = p.width() as i32;
    let dh = p.height() as i32;
    let left = cx * SCALE as f32 - dest * 0.5;
    let top = foot_y * SCALE as f32 - dest;
    let x0 = (left.floor() as i32).max(0);
    let y0 = (top.floor() as i32).max(0);
    let x1 = ((left + dest).ceil() as i32).min(dw);
    let y1 = ((top + dest).ceil() as i32).min(dh);
    let data = p.data_mut();
    let inv = CELL as f32 / dest;

    for py in y0..y1 {
        let sv = ((py as f32 + 0.5) - top) * inv - 0.5;
        let iy0 = (sv.floor() as i32).clamp(0, CELL as i32 - 1) as usize;
        let iy1 = (iy0 + 1).min(CELL - 1);
        let fy = (sv - sv.floor()).clamp(0.0, 1.0);
        let row = py as usize * dw as usize;
        for px in x0..x1 {
            let mut su = ((px as f32 + 0.5) - left) * inv - 0.5;
            if flip_x {
                su = (CELL as f32 - 1.0) - su;
            }
            let ix0 = (su.floor() as i32).clamp(0, CELL as i32 - 1) as usize;
            let ix1 = (ix0 + 1).min(CELL - 1);
            let fx = (su - su.floor()).clamp(0.0, 1.0);

            let p00 = (iy0 * engines.width + cell_x0 + ix0) * 4;
            let p10 = (iy0 * engines.width + cell_x0 + ix1) * 4;
            let p01 = (iy1 * engines.width + cell_x0 + ix0) * 4;
            let p11 = (iy1 * engines.width + cell_x0 + ix1) * 4;
            let bilerp = |ch: usize| {
                let s = &engines.rgba;
                let a = f32::from(s[p00 + ch]) + (f32::from(s[p10 + ch]) - f32::from(s[p00 + ch])) * fx;
                let b = f32::from(s[p01 + ch]) + (f32::from(s[p11 + ch]) - f32::from(s[p01 + ch])) * fx;
                a + (b - a) * fy
            };
            let a = bilerp(3);
            if a < 1.5 {
                continue;
            }
            let sa = a.round().clamp(0.0, 255.0) as u8;
            let af = f32::from(sa) * (1.0 / 255.0);
            let sr = ((bilerp(0) * dim).clamp(0.0, 255.0) * af).floor().min(f32::from(sa)) as u8;
            let sg = ((bilerp(1) * dim).clamp(0.0, 255.0) * af).floor().min(f32::from(sa)) as u8;
            let sb = ((bilerp(2) * dim).clamp(0.0, 255.0) * af).floor().min(f32::from(sa)) as u8;
            blend_over(&mut data[(row + px as usize) * 4..], [sr, sg, sb, sa]);
        }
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
