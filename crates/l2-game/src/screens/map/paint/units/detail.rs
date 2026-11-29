//! Campaign map unit miniatures: articulated painted marching armies, painted
//! horse-drawn medieval merchant wagons, and tall wooden flagpoles with live
//! 6-faction heraldic waving pennants (`prop-camp-livestock.qoi`).

use l2_view::detail::SCALE;
use l2_view::{Canvas, Clip};
use tiny_skia::{Color, FillRule, GradientStop, Paint, PathBuilder, Pixmap, Point, RadialGradient, SpreadMode, Transform};

use crate::original::art_pack;

/// Tall medieval wooden flagpole with waving swallow-tail pennant recolored to
/// the exact realm faction color (Crimson, Gold, Iron Slate, Purple, Blue, Ivory).
pub(super) fn flag(canvas: &mut Canvas, (cx, cy): (i32, i32), frame: usize, clip: Clip) -> bool {
    if !canvas.has_detail() {
        return false;
    }
    // `campaign::flag_frame` maps shield 1..=5 -> frames 0..40 (8 phases each);
    // peasant mobs pass phase 0..8 -> treat index >= 40 or mob as ivory/peasant.
    let faction = (frame / 8) % 6;
    let phase = (frame % 8) as f32;
    const LIVERY: [[f32; 3]; 6] = [
        [206.0, 42.0, 36.0],  // 0: Crimson
        [226.0, 174.0, 42.0], // 1: Royal Gold
        [124.0, 138.0, 150.0], // 2: Iron Slate
        [156.0, 68.0, 174.0], // 3: Royal Purple
        [44.0, 108.0, 212.0], // 4: Cobalt Blue
        [232.0, 224.0, 202.0], // 5: Peasant Ivory
    ];
    let liv = LIVERY[faction];

    const W: usize = 38;
    const H: usize = 48;
    let pw = W * SCALE;
    let ph = H * SCALE;
    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return false };
    let s = SCALE as f32;
    let img = art_pack::prop_camp_livestock();
    let cell_x = 6 * 256; // Flagpole cell
    let cell_w = 256usize;
    let sh = img.height;

    // Grounded contact shadow under the wooden pole
    draw_shadow(&mut pix, (W as f32 * 0.42 + 2.0) * s, (H as f32 - 3.0) * s, 6.0 * s, 2.4 * s, 110);

    let dest_w = 34.0 * s;
    let dest_h = 42.0 * s;
    let ox = (W as f32 * 0.5) * s - dest_w * 0.5;
    let oy = (H as f32 - 2.0) * s - dest_h;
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
            // Subtle organic wind ripple strictly on the flying pennant cloth (right of the pole!)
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
            // Recolor crimson cloth pixels cleanly to the faction's livery while preserving fold shading!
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

    canvas.blit_detail(pix.data(), pw, cx - 12, cy - 18, clip);
    true
}

/// Painted horse-drawn covered medieval merchant wagon (`prop-camp-livestock.qoi` cell 4).
pub(super) fn cart(canvas: &mut Canvas, (cx, cy): (i32, i32), left: bool, clip: Clip) {
    if !canvas.has_detail() {
        return;
    }
    const W: usize = 52;
    const H: usize = 44;
    let pw = W * SCALE;
    let ph = H * SCALE;
    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };
    let s = SCALE as f32;
    let img = art_pack::prop_camp_livestock();
    let sz = 40.0 * s;
    draw_shadow(&mut pix, (W as f32 * 0.5 + 2.5) * s, (H as f32 - 5.0) * s, 16.0 * s, 6.5 * s, 118);
    art_pack::stamp_atlas_cell(
        &mut pix,
        img,
        4 * 256,
        256,
        (W as f32 * 0.5) * s,
        (H as f32 - 2.0) * s,
        sz,
        sz,
        [1.02, 1.0, 0.96],
        0.0,
        left,
    );
    canvas.blit_detail(pix.data(), pw, cx - (W as i32) / 2, cy - (H as i32) + 8, clip);
}

/// Miniature painted merchant wagon for far-zoom strategic view (zero boxy UI badges!).
pub(super) fn cart_mini(canvas: &mut Canvas, (cx, cy): (i32, i32), left: bool, clip: Clip) {
    if !canvas.has_detail() {
        return;
    }
    const W: usize = 22;
    const H: usize = 18;
    let pw = W * SCALE;
    let ph = H * SCALE;
    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };
    let s = SCALE as f32;
    let img = art_pack::prop_camp_livestock();
    let sz = 17.0 * s;
    draw_shadow(&mut pix, (W as f32 * 0.5 + 1.0) * s, (H as f32 - 2.0) * s, 6.5 * s, 2.5 * s, 105);
    art_pack::stamp_atlas_cell(
        &mut pix,
        img,
        4 * 256,
        256,
        (W as f32 * 0.5) * s,
        (H as f32 - 1.0) * s,
        sz,
        sz,
        [1.04, 1.02, 0.98],
        0.0,
        left,
    );
    canvas.blit_detail(pix.data(), pw, cx - (W as i32) / 2, cy - (H as i32) + 4, clip);
}

/// High-res AoE2 marching army / peasant mob miniature on the campaign map.
pub(super) fn army(
    canvas: &mut Canvas,
    (cx, cy): (i32, i32),
    shield: u8,
    peasant_mob: bool,
    facing: u8,
    phase: u8,
    clip: Clip,
) {
    use l2_sim::Troop;
    let left = facing >= 5;
    if peasant_mob {
        for (i, (dx, dy)) in [(-8, -3), (7, -2), (0, 3)].into_iter().enumerate() {
            crate::original::draw_map_troop(
                canvas,
                Troop::Peasants,
                shield,
                facing,
                phase.wrapping_add(i as u8 * 2),
                (cx + dx, cy + dy),
                clip,
            );
        }
    } else {
        crate::original::draw_map_troop(
            canvas,
            Troop::Pikemen,
            shield,
            facing,
            phase.wrapping_add(1),
            (cx + if left { 8 } else { -10 }, cy - 4),
            clip,
        );
        crate::original::draw_map_troop(
            canvas,
            Troop::Swordsmen,
            shield,
            facing,
            phase.wrapping_add(3),
            (cx + if left { -8 } else { 8 }, cy + 1),
            clip,
        );
        crate::original::draw_map_troop(
            canvas,
            Troop::Knights,
            shield,
            facing,
            phase,
            (cx, cy),
            clip,
        );
    }
}

fn draw_shadow(pix: &mut Pixmap, cx: f32, cy: f32, rx: f32, ry: f32, alpha: u8) {
    let Some(path) = PathBuilder::from_circle(0.0, 0.0, 1.0) else { return };
    let origin = Point::zero();
    let paint = Paint {
        shader: RadialGradient::new(
            origin,
            origin,
            1.0,
            vec![
                GradientStop::new(0.0, Color::from_rgba8(22, 28, 16, alpha)),
                GradientStop::new(1.0, Color::from_rgba8(22, 28, 16, 0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap(),
        ..Paint::default()
    };
    pix.fill_path(&path, &paint, FillRule::Winding, Transform::from_row(rx, 0.0, 0.0, ry, cx, cy), None);
}
