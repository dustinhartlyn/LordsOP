//! Campaign map unit miniatures: articulated painted marching armies, painted
//! horse-drawn medieval merchant wagons, and tall wooden flagpoles with live
//! 6-faction heraldic waving pennants (`prop-camp-livestock.qoi`), grounded
//! with true silhouette-projected cast shadows (zero floating ovals).
//!
//! All static/cyclic 3x unit sprites (`flag` = 6 factions x 8 phases, `cart` /
//! `cart_mini` = 2 orientations) are lazily rasterized once and cached in
//! thread-local storage for instant per-frame blitting during map scrolling.

use std::cell::RefCell;

use l2_view::detail::SCALE;
use l2_view::{Canvas, Clip};
use tiny_skia::Pixmap;

use crate::original::art_pack::{self, ShadowSpec};

const FLAG_W: usize = 60;
const FLAG_H: usize = 48;
const FLAG_ANCHOR_X: i32 = 19;
const CART_W: usize = 80;
const CART_H: usize = 52;
const CART_ANCHOR_X: i32 = 32;
const CART_MINI_W: usize = 38;
const CART_MINI_H: usize = 24;
const CART_MINI_ANCHOR_X: i32 = 15;

thread_local! {
    static FLAG_CACHE: RefCell<[Option<Pixmap>; 48]> = const { RefCell::new([const { None }; 48]) };
    /// 4 isometric road orientations (SE, SW, NE, NW) x 4 horse walking stride frames.
    static CART_CACHE: RefCell<[Option<Pixmap>; 16]> = const { RefCell::new([const { None }; 16]) };
    /// 4 isometric road orientations (SE, SW, NE, NW) for far-zoom strategic view.
    static CART_MINI_CACHE: RefCell<[Option<Pixmap>; 4]> = const { RefCell::new([const { None }; 4]) };
}

/// Maps 8-way unit `facing` (`0..=7`) to `(rear_3_4, flip_x)` so wagons always
/// align strictly parallel to the 4 isometric road axes:
/// - `0` (NE up-right, `(+28, -14)`): `(true, false)`
/// - `1, 2, 3` (E / SE down-right `(+28, +14)` / S): `(false, false)`
/// - `4, 5` (SW down-left `(-28, +14)` / W): `(false, true)`
/// - `6` (NW up-left `(-28, -14)`): `(true, true)`
/// - `7` (N up): `(true, false)`
#[inline]
fn wagon_orientation(facing: u8) -> (bool, bool) {
    match facing & 7 {
        0 | 7 => (true, false),  // NE (up-right along road)
        6 => (true, true),       // NW (up-left along road)
        4 | 5 => (false, true),  // SW (down-left along road)
        _ => (false, false),     // SE (down-right along road)
    }
}

/// Tall medieval wooden flagpole with waving swallow-tail pennant recolored to
/// the exact realm faction color (Crimson, Gold, Iron Slate, Purple, Blue, Ivory).
pub(super) fn flag(canvas: &mut Canvas, (cx, cy): (i32, i32), frame: usize, clip: Clip) -> bool {
    if !canvas.has_detail() {
        return false;
    }
    let faction = (frame / 8) % 6;
    let phase_idx = frame % 8;
    let slot = faction * 8 + phase_idx;
    let pw = FLAG_W * SCALE;

    FLAG_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let pix = cache[slot].get_or_insert_with(|| render_flag(faction, phase_idx as f32));
        canvas.blit_detail(pix.data(), pw, cx - (FLAG_ANCHOR_X - 7), cy - 18, clip);
    });
    true
}

fn render_flag(faction: usize, phase: f32) -> Pixmap {
    const LIVERY: [[f32; 3]; 6] = [
        [206.0, 42.0, 36.0],   // 0: Crimson
        [226.0, 174.0, 42.0],  // 1: Royal Gold
        [124.0, 138.0, 150.0], // 2: Iron Slate
        [156.0, 68.0, 174.0],  // 3: Royal Purple
        [44.0, 108.0, 212.0],  // 4: Cobalt Blue
        [232.0, 224.0, 202.0], // 5: Peasant Ivory
    ];
    let liv = LIVERY[faction];
    let pw = FLAG_W * SCALE;
    let ph = FLAG_H * SCALE;
    let mut pix = Pixmap::new(pw as u32, ph as u32).unwrap();
    let s = SCALE as f32;
    let img = art_pack::prop_camp_livestock();
    let cell_x = 6 * 256; // Flagpole cell
    let cell_w = 256usize;
    let sh = img.height;

    let dest_w = 34.0 * s;
    let dest_h = 42.0 * s;
    let pole_cx = (FLAG_ANCHOR_X as f32) * s;
    let foot_y = (FLAG_H as f32 - 2.0) * s;

    // Cast true silhouette of the wooden pole & pennant onto the ground (zero floating oval!)
    art_pack::stamp_atlas_shadow(
        &mut pix,
        img,
        cell_x,
        cell_w,
        pole_cx,
        foot_y,
        dest_w,
        dest_h,
        false,
        ShadowSpec {
            shear_x: 0.60,
            squash_y: 0.28,
            iso_slope: 0.0,
            alpha: 82,
            contact_alpha: 72,
            contact_px: 2.2,
            rgb: [24, 30, 16],
        },
    );

    let ox = pole_cx - dest_w * 0.5;
    let oy = foot_y - dest_h;
    let inv_w = cell_w as f32 / dest_w;
    let inv_h = sh as f32 / dest_h;
    let wave_ang = phase * (std::f32::consts::TAU / 8.0);
    let data = pix.data_mut();
    let src = &img.rgba;
    let aw = img.width;

    for py in 0..ph {
        let base_sv = ((py as f32 + 0.5) - oy) * inv_h - 0.5;
        if base_sv < 0.0 || base_sv >= sh as f32 {
            continue;
        }
        let row = py * pw;
        for px in 0..pw {
            let su = ((px as f32 + 0.5) - ox) * inv_w - 0.5;
            if su < 0.0 || su >= cell_w as f32 {
                continue;
            }
            let cloth_dist = ((su - 118.0) / 110.0).clamp(0.0, 1.0);
            let ripple = if base_sv < 115.0 && cloth_dist > 0.02 {
                (cloth_dist * 5.2 - wave_ang).sin() * cloth_dist * 7.5
            } else {
                0.0
            };
            let sv = (base_sv + ripple).clamp(0.0, sh as f32 - 1.0);
            let lx0 = (su.floor() as usize).min(cell_w - 1);
            let lx1 = (lx0 + 1).min(cell_w - 1);
            let ly0 = (sv.floor() as usize).min(sh - 1);
            let ly1 = (ly0 + 1).min(sh - 1);
            let fx = su - su.floor();
            let fy = sv - sv.floor();
            let p00 = (ly0 * aw + cell_x + lx0) * 4;
            let p10 = (ly0 * aw + cell_x + lx1) * 4;
            let p01 = (ly1 * aw + cell_x + lx0) * 4;
            let p11 = (ly1 * aw + cell_x + lx1) * 4;
            let bilerp = |ch: usize| {
                let top = f32::from(src[p00 + ch]) + (f32::from(src[p10 + ch]) - f32::from(src[p00 + ch])) * fx;
                let bot = f32::from(src[p01 + ch]) + (f32::from(src[p11 + ch]) - f32::from(src[p01 + ch])) * fx;
                top + (bot - top) * fy
            };
            let a = bilerp(3);
            if a < 8.0 {
                continue;
            }
            let mut r = bilerp(0);
            let mut g = bilerp(1);
            let mut b = bilerp(2);
            if faction != 0 && cloth_dist > 0.0 && r > g + 28.0 && r > b + 28.0 && g < 135.0 {
                let shade = (r / 172.0).clamp(0.32, 1.25);
                r = (liv[0] * shade).clamp(0.0, 255.0);
                g = (liv[1] * shade).clamp(0.0, 255.0);
                b = (liv[2] * shade).clamp(0.0, 255.0);
            }
            let sa = a.round().clamp(0.0, 255.0) as u8;
            let af = f32::from(sa) * (1.0 / 255.0);
            let sr = (r * af).floor().min(f32::from(sa)) as u8;
            let sg = (g * af).floor().min(f32::from(sa)) as u8;
            let sb = (b * af).floor().min(f32::from(sa)) as u8;
            let di = (row + px) * 4;
            if sa == 255 {
                data[di..di + 4].copy_from_slice(&[sr, sg, sb, 255]);
            } else {
                let inv = 255 - u16::from(sa);
                let na = sa.saturating_add(((u16::from(data[di + 3]) * inv + 127) / 255) as u8);
                data[di] = sr.saturating_add(((u16::from(data[di]) * inv + 127) / 255) as u8).min(na);
                data[di + 1] = sg.saturating_add(((u16::from(data[di + 1]) * inv + 127) / 255) as u8).min(na);
                data[di + 2] = sb.saturating_add(((u16::from(data[di + 2]) * inv + 127) / 255) as u8).min(na);
                data[di + 3] = na;
            }
        }
    }
    pix
}

/// Painted horse-drawn covered medieval merchant/supply wagon (`prop-camp-wagons.qoi`,
/// 8 cells: `0..4` SE front-3/4 walk cycle, `4..8` NE rear-3/4 walk cycle; mirrored for SW/NW),
/// aligned strictly parallel to the isometric road with animated walking horse & rolling wheels.
pub(super) fn cart(
    canvas: &mut Canvas,
    (cx, cy): (i32, i32),
    facing: u8,
    walk_phase: usize,
    clip: Clip,
) {
    if !canvas.has_detail() {
        return;
    }
    let (rear, flip_x) = wagon_orientation(facing);
    let orient = (usize::from(rear) << 1) | usize::from(flip_x);
    let phase = walk_phase & 3;
    let slot = orient * 4 + phase;
    let cell = if rear { 4 + phase } else { phase };
    let pw = CART_W * SCALE;
    CART_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let pix = cache[slot].get_or_insert_with(|| {
            let ph = CART_H * SCALE;
            let mut pix = Pixmap::new(pw as u32, ph as u32).unwrap();
            let s = SCALE as f32;
            let img = art_pack::prop_camp_wagons();
            let sz = 46.0 * s;
            let ax = (CART_ANCHOR_X as f32) * s;
            let fy = (CART_H as f32 - 4.0) * s;
            art_pack::stamp_atlas_shadow(
                &mut pix,
                img,
                cell * 256,
                256,
                ax,
                fy,
                sz,
                sz,
                flip_x,
                ShadowSpec {
                    shear_x: 0.52,
                    squash_y: 0.26,
                    iso_slope: 0.14,
                    alpha: 92,
                    contact_alpha: 72,
                    contact_px: 2.6,
                    rgb: [24, 30, 16],
                },
            );
            art_pack::stamp_atlas_cell(
                &mut pix,
                img,
                cell * 256,
                256,
                ax,
                fy,
                sz,
                sz,
                [1.02, 1.0, 0.96],
                0.0,
                flip_x,
            );
            pix
        });
        canvas.blit_detail(pix.data(), pw, cx - CART_ANCHOR_X, cy - (CART_H as i32) + 12, clip);
    });
}

/// Miniature directional painted merchant/supply wagon for far-zoom strategic view.
pub(super) fn cart_mini(canvas: &mut Canvas, (cx, cy): (i32, i32), facing: u8, clip: Clip) {
    if !canvas.has_detail() {
        return;
    }
    let (rear, flip_x) = wagon_orientation(facing);
    let slot = (usize::from(rear) << 1) | usize::from(flip_x);
    let cell = if rear { 4 } else { 0 };
    let pw = CART_MINI_W * SCALE;
    CART_MINI_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let pix = cache[slot].get_or_insert_with(|| {
            let ph = CART_MINI_H * SCALE;
            let mut pix = Pixmap::new(pw as u32, ph as u32).unwrap();
            let s = SCALE as f32;
            let img = art_pack::prop_camp_wagons();
            let sz = 19.0 * s;
            let ax = (CART_MINI_ANCHOR_X as f32) * s;
            let fy = (CART_MINI_H as f32 - 2.0) * s;
            art_pack::stamp_atlas_shadow(
                &mut pix,
                img,
                cell * 256,
                256,
                ax,
                fy,
                sz,
                sz,
                flip_x,
                ShadowSpec {
                    shear_x: 0.52,
                    squash_y: 0.26,
                    iso_slope: 0.14,
                    alpha: 86,
                    contact_alpha: 62,
                    contact_px: 1.8,
                    rgb: [24, 30, 16],
                },
            );
            art_pack::stamp_atlas_cell(
                &mut pix,
                img,
                cell * 256,
                256,
                ax,
                fy,
                sz,
                sz,
                [1.04, 1.02, 0.98],
                0.0,
                flip_x,
            );
            pix
        });
        canvas.blit_detail(pix.data(), pw, cx - CART_MINI_ANCHOR_X, cy - (CART_MINI_H as i32) + 6, clip);
    });
}

/// High-res marching/standing army or peasant mob on the campaign map.
///
/// Mirrors the original game's 1-, 2-, or 3-soldier formation by `unit.size_class()`,
/// chooses foot soldiers (or knights ONLY when knights are actually present in `unit.troops`),
/// and stands completely still (`moving == false`) unless the unit is actively marching.
pub(super) fn army(
    canvas: &mut Canvas,
    (cx, cy): (i32, i32),
    unit: &l2_kingdom::Unit,
    moving: bool,
    walk_phase: u8,
    clip: Clip,
) {
    use l2_sim::Troop;
    let count = (unit.size_class() + 1).clamp(1, 3);
    let offsets: &[(i32, i32)] = match count {
        1 => &[(0, 4)],
        2 => &[(-7, 1), (7, 5)],
        _ => &[(-9, -1), (9, 0), (0, 6)],
    };

    let mut chosen = [Troop::Swordsmen; 3];
    if unit.kind == l2_kingdom::UnitKind::PeasantMob {
        chosen = [Troop::Peasants; 3];
    } else {
        const MAP_TROOPS: [Troop; 7] = [
            Troop::Peasants,
            Troop::Crossbowmen,
            Troop::Macemen,
            Troop::Swordsmen,
            Troop::Pikemen,
            Troop::Archers,
            Troop::Knights,
        ];
        // Collect all troop types actually present in this army (never show a horse unless Knights > 0!)
        let mut present: Vec<(i32, Troop)> = unit
            .troops
            .iter()
            .enumerate()
            .filter_map(|(i, &n)| (n > 0).then_some((n, MAP_TROOPS[i])))
            .collect();
        present.sort_by(|a, b| b.0.cmp(&a.0));
        if present.is_empty() {
            chosen = [Troop::Swordsmen; 3];
        } else {
            for (slot, dst) in chosen.iter_mut().enumerate().take(count) {
                *dst = present[slot.min(present.len() - 1)].1;
            }
        }
    }

    for (i, &(dx, dy)) in offsets.iter().enumerate() {
        let step = if moving { walk_phase.wrapping_add(i as u8 * 2) } else { 0 };
        crate::original::draw_map_troop_posed(
            canvas,
            chosen[i],
            unit.shield,
            unit.facing,
            moving,
            step,
            (cx + dx, cy + dy),
            clip,
        );
    }
}
