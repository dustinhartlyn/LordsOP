//! True-color 3x medieval UI chrome (carved stone, aged oak, antique parchment,
//! burnished bronze & gold rivets) for every standalone screen and dialog.

use l2_view::{Canvas, Clip, detail::SCALE};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use super::art_pack;

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Surface {
    Stone,
    Oak,
    DarkOak,
    Parchment,
    Bronze,
    Gold,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Border {
    None,
    Bevel,
    Gold,
    RivetedGold,
}

/// Fill a logical rectangle with a richly textured 3x medieval material and border.
pub(crate) fn panel(
    canvas: &mut Canvas,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    surface: Surface,
    border: Border,
) {
    if !canvas.has_detail() || w <= 0 || h <= 0 {
        return;
    }
    let pw = (w as usize) * SCALE;
    let ph = (h as usize) * SCALE;
    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };

    let tex = match surface {
        Surface::Stone => art_pack::ui_stone(),
        Surface::Oak | Surface::DarkOak | Surface::Bronze | Surface::Gold => art_pack::ui_oak(),
        Surface::Parchment => art_pack::ui_parchment(),
    };
    let data = pix.data_mut();
    let ox = x.wrapping_mul(SCALE as i32);
    let oy = y.wrapping_mul(SCALE as i32);
    for py in 0..ph {
        let vy = py as f32 / ph.max(1) as f32;
        let row = py * pw;
        for px in 0..pw {
            let s = tex.sample_u8(ox + px as i32, oy + py as i32);
            let [r, g, b] = match surface {
                Surface::Stone => {
                    let shade = 1.06 - vy * 0.16;
                    [
                        (f32::from(s[0]) * shade).clamp(0.0, 255.0) as u8,
                        (f32::from(s[1]) * shade).clamp(0.0, 255.0) as u8,
                        (f32::from(s[2]) * shade).clamp(0.0, 255.0) as u8,
                    ]
                }
                Surface::Oak => {
                    let shade = 1.12 - vy * 0.18;
                    [
                        (f32::from(s[0]) * shade + 6.0).clamp(0.0, 255.0) as u8,
                        (f32::from(s[1]) * shade + 4.0).clamp(0.0, 255.0) as u8,
                        (f32::from(s[2]) * shade + 2.0).clamp(0.0, 255.0) as u8,
                    ]
                }
                Surface::DarkOak => {
                    let shade = 0.74 - vy * 0.14;
                    [
                        (f32::from(s[0]) * shade + 4.0).clamp(0.0, 255.0) as u8,
                        (f32::from(s[1]) * shade + 2.0).clamp(0.0, 255.0) as u8,
                        (f32::from(s[2]) * shade + 1.0).clamp(0.0, 255.0) as u8,
                    ]
                }
                Surface::Parchment => {
                    let edge = (px as f32 / pw.max(1) as f32 - 0.5).abs() * 0.16
                        + (vy - 0.5).abs() * 0.16;
                    let shade = 1.02 - edge;
                    [
                        (f32::from(s[0]) * shade).clamp(0.0, 255.0) as u8,
                        (f32::from(s[1]) * shade).clamp(0.0, 255.0) as u8,
                        (f32::from(s[2]) * shade).clamp(0.0, 255.0) as u8,
                    ]
                }
                Surface::Bronze => {
                    let grain = (f32::from(s[0]) - 56.0) * 0.35;
                    let lr = 128.0 * (1.0 - vy) + 74.0 * vy + grain;
                    let lg = 92.0 * (1.0 - vy) + 50.0 * vy + grain * 0.85;
                    let lb = 44.0 * (1.0 - vy) + 24.0 * vy + grain * 0.65;
                    [lr.clamp(0.0, 255.0) as u8, lg.clamp(0.0, 255.0) as u8, lb.clamp(0.0, 255.0) as u8]
                }
                Surface::Gold => {
                    let grain = (f32::from(s[0]) - 56.0) * 0.25;
                    let lr = 236.0 * (1.0 - vy) + 178.0 * vy + grain;
                    let lg = 190.0 * (1.0 - vy) + 128.0 * vy + grain * 0.85;
                    let lb = 94.0 * (1.0 - vy) + 52.0 * vy + grain * 0.6;
                    [lr.clamp(0.0, 255.0) as u8, lg.clamp(0.0, 255.0) as u8, lb.clamp(0.0, 255.0) as u8]
                }
            };
            let di = (row + px) * 4;
            data[di..di + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }

    draw_border(&mut pix, w as f32, h as f32, border);
    canvas.blit_detail_opaque(pix.data(), pw, x, y, Clip::new(x, y, x + w, y + h));
}

fn draw_border(pix: &mut Pixmap, fw: f32, fh: f32, border: Border) {
    if border == Border::None || fw < 3.0 || fh < 3.0 {
        return;
    }
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let mut stroke_box = |inset: f32, width: f32, rgba: [u8; 4]| {
        if fw <= inset * 2.0 + 0.5 || fh <= inset * 2.0 + 0.5 {
            return;
        }
        let Some(r) = Rect::from_xywh(inset, inset, fw - inset * 2.0, fh - inset * 2.0) else { return };
        let path = PathBuilder::from_rect(r);
        let mut p = Paint::default();
        p.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        pix.stroke_path(&path, &p, &Stroke { width, ..Stroke::default() }, t, None);
    };
    match border {
        Border::None => {}
        Border::Bevel => {
            stroke_box(0.4, 0.9, [26, 18, 12, 240]);
            // Top/left warm highlight + bottom/right shadow
            let mut paint = Paint::default();
            paint.set_color_rgba8(186, 152, 98, 160);
            if let Some(r) = Rect::from_xywh(1.0, 1.0, (fw - 2.0).max(0.5), 0.7) {
                pix.fill_rect(r, &paint, t, None);
            }
            if let Some(r) = Rect::from_xywh(1.0, 1.0, 0.7, (fh - 2.0).max(0.5)) {
                pix.fill_rect(r, &paint, t, None);
            }
            paint.set_color_rgba8(22, 14, 9, 170);
            if let Some(r) = Rect::from_xywh(1.0, fh - 1.7, (fw - 2.0).max(0.5), 0.7) {
                pix.fill_rect(r, &paint, t, None);
            }
            if let Some(r) = Rect::from_xywh(fw - 1.7, 1.0, 0.7, (fh - 2.0).max(0.5)) {
                pix.fill_rect(r, &paint, t, None);
            }
        }
        Border::Gold | Border::RivetedGold => {
            stroke_box(0.4, 1.1, [34, 22, 12, 255]);
            stroke_box(1.3, 1.1, [206, 166, 94, 250]);
            stroke_box(2.5, 0.7, [98, 74, 42, 220]);
            if border == Border::RivetedGold && fw >= 24.0 && fh >= 24.0 {
                let mut dark = Paint::default();
                dark.set_color_rgba8(48, 30, 14, 255);
                let mut gold = Paint::default();
                gold.set_color_rgba8(236, 198, 118, 255);
                for (rx, ry) in [(5.5, 5.5), (fw - 5.5, 5.5), (5.5, fh - 5.5), (fw - 5.5, fh - 5.5)] {
                    if let Some(c) = PathBuilder::from_circle(rx, ry, 2.0) {
                        pix.fill_path(&c, &dark, FillRule::Winding, t, None);
                    }
                    if let Some(c) = PathBuilder::from_circle(rx - 0.3, ry - 0.3, 1.35) {
                        pix.fill_path(&c, &gold, FillRule::Winding, t, None);
                    }
                }
            }
        }
    }
}

/// Interactive beveled medieval card/button with optional left accent ribbon and hover glow.
pub(crate) fn card(
    canvas: &mut Canvas,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    surface: Surface,
    hot: bool,
    accent: Option<[u8; 3]>,
) {
    if !canvas.has_detail() || w <= 2 || h <= 2 {
        return;
    }
    let surf = if hot && matches!(surface, Surface::Oak | Surface::DarkOak | Surface::Stone) {
        Surface::Bronze
    } else {
        surface
    };
    panel(canvas, x, y, w, h, surf, if hot { Border::Gold } else { Border::Bevel });
    if let Some([r, g, b]) = accent {
        if h >= 8 {
            rule(canvas, x + 2, y + 3, 2, h - 6, [r, g, b, 240]);
        }
    }
}

/// Top medieval carved oak-and-bronze menu bar.
pub(crate) fn bar_chrome(canvas: &mut Canvas, w: i32, h: i32) {
    if !canvas.has_detail() {
        return;
    }
    panel(canvas, 0, 0, w, h, Surface::DarkOak, Border::None);
    rule(canvas, 0, 0, w, 1, [196, 158, 92, 220]);
    rule(canvas, 0, h - 2, w, 1, [172, 134, 74, 245]);
    rule(canvas, 0, h - 1, w, 1, [26, 16, 10, 255]);
}

/// Draw a true-color RGBA rectangle directly on the 3x detail plane (without clearing detail!).
pub(crate) fn rule(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32, rgba: [u8; 4]) {
    if !canvas.has_detail() || w <= 0 || h <= 0 {
        return;
    }
    let pw = (w as usize) * SCALE;
    let ph = (h as usize) * SCALE;
    let [r, g, b, a] = rgba;
    let af = u16::from(a);
    let premul = [
        ((u16::from(r) * af + 127) / 255) as u8,
        ((u16::from(g) * af + 127) / 255) as u8,
        ((u16::from(b) * af + 127) / 255) as u8,
        a,
    ];
    let mut buf = vec![0u8; pw * ph * 4];
    for px in buf.chunks_exact_mut(4) {
        px.copy_from_slice(&premul);
    }
    canvas.blit_detail(&buf, pw, x, y, Clip::WHOLE);
}

/// Soft drop shadow behind floating medieval panels.
pub(crate) fn shadow(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    rule(canvas, x + 4, y + 5, w, h, [14, 10, 6, 135]);
    rule(canvas, x + 2, y + 3, w, h, [14, 10, 6, 90]);
}

/// Ornate 2px bronze/gold border frame drawn over an area (e.g. around a minimap) without touching its interior.
pub(crate) fn frame(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32, gold: bool) {
    let outer = if gold { [214, 174, 98, 255] } else { [154, 122, 72, 240] };
    let inner = [34, 22, 12, 255];
    rule(canvas, x, y, w, 1, outer);
    rule(canvas, x, y + h - 1, w, 1, outer);
    rule(canvas, x, y, 1, h, outer);
    rule(canvas, x + w - 1, y, 1, h, outer);
    if w > 3 && h > 3 {
        rule(canvas, x + 1, y + 1, w - 2, 1, inner);
        rule(canvas, x + 1, y + h - 2, w - 2, 1, inner);
        rule(canvas, x + 1, y + 1, 1, h - 2, inner);
        rule(canvas, x + w - 2, y + 1, 1, h - 2, inner);
    }
}

/// Crisp anti-aliased line icon drawn directly on the 3x detail layer (preserves wood/stone grain underneath!).
pub(crate) fn icon_lines(
    canvas: &mut Canvas,
    ox: i32,
    oy: i32,
    segments: &[(i32, i32, i32, i32)],
    rgb: [u8; 3],
) {
    if !canvas.has_detail() {
        return;
    }
    const R: i32 = 8;
    let side = (R * 2 + 1) as usize * SCALE;
    let Some(mut pix) = Pixmap::new(side as u32, side as u32) else { return };
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let mut pb = PathBuilder::new();
    for &(x0, y0, x1, y1) in segments {
        pb.move_to((x0 + R) as f32 + 0.5, (y0 + R) as f32 + 0.5);
        pb.line_to((x1 + R) as f32 + 0.5, (y1 + R) as f32 + 0.5);
    }
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        // Subtle 1px dark drop shadow
        paint.set_color(Color::from_rgba8(24, 16, 10, 175));
        let stroke = Stroke {
            width: 1.35,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Stroke::default()
        };
        pix.stroke_path(
            &path,
            &paint,
            &stroke,
            t.post_translate(1.2, 1.5),
            None,
        );
        paint.set_color(Color::from_rgba8(rgb[0], rgb[1], rgb[2], 255));
        pix.stroke_path(&path, &paint, &stroke, t, None);
    }
    canvas.blit_detail(pix.data(), side, ox - R, oy - R, Clip::WHOLE);
}

/// Draw one of our metallic heraldic shields (`shields.qoi`) scaled crisply into `(x, y, w, h)`.
pub(crate) fn mini_shield(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32, index: usize) {
    if !canvas.has_detail() || w <= 0 || h <= 0 {
        return;
    }
    let src = art_pack::shields_raw();
    // shields.qoi layout: 5 shields spaced by 88*3 = 264 px horizontally, cell 60*3 = 180 wide, 65*3 = 195 tall
    let slot = index % 5;
    let sx0 = slot * 88 * SCALE;
    let sw = 60 * SCALE;
    let sh = 65 * SCALE;
    if sx0 + sw > src.width || sh > src.height {
        return;
    }
    let pw = (w as usize) * SCALE;
    let ph = (h as usize) * SCALE;
    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };
    let data = pix.data_mut();
    for py in 0..ph {
        let sv = (py as f32 + 0.5) * (sh as f32 / ph as f32) - 0.5;
        let iy0 = (sv.floor() as i32).clamp(0, sh as i32 - 1) as usize;
        let iy1 = (iy0 + 1).min(sh - 1);
        let fy = (sv - sv.floor()).clamp(0.0, 1.0);
        let row = py * pw;
        for px in 0..pw {
            let su = (px as f32 + 0.5) * (sw as f32 / pw as f32) - 0.5;
            let ix0 = (su.floor() as i32).clamp(0, sw as i32 - 1) as usize;
            let ix1 = (ix0 + 1).min(sw - 1);
            let fx = (su - su.floor()).clamp(0.0, 1.0);
            let p00 = (iy0 * src.width + sx0 + ix0) * 4;
            let p10 = (iy0 * src.width + sx0 + ix1) * 4;
            let p01 = (iy1 * src.width + sx0 + ix0) * 4;
            let p11 = (iy1 * src.width + sx0 + ix1) * 4;
            let s = &src.rgba;
            let bilerp = |ch: usize| {
                let top = f32::from(s[p00 + ch]) + (f32::from(s[p10 + ch]) - f32::from(s[p00 + ch])) * fx;
                let bot = f32::from(s[p01 + ch]) + (f32::from(s[p11 + ch]) - f32::from(s[p01 + ch])) * fx;
                top + (bot - top) * fy
            };
            let a = bilerp(3);
            if a < 4.0 {
                continue;
            }
            let af = (a / 255.0).clamp(0.0, 1.0);
            let di = (row + px) * 4;
            data[di] = (bilerp(0) * af).clamp(0.0, 255.0) as u8;
            data[di + 1] = (bilerp(1) * af).clamp(0.0, 255.0) as u8;
            data[di + 2] = (bilerp(2) * af).clamp(0.0, 255.0) as u8;
            data[di + 3] = a.clamp(0.0, 255.0) as u8;
        }
    }
    canvas.blit_detail(pix.data(), pw, x, y, Clip::new(x, y, x + w, y + h));
}
