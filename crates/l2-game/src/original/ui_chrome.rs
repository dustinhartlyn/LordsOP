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

/// Stamp one of the 13 gilded medieval emblem icons from `ui-icons.qoi` (`0..13`):
/// 0=wheat, 1=cattle, 2=timber, 3=stone, 4=iron, 5=anvil/forge, 6=gold crowns,
/// 7=swords/shield, 8=castle, 9=peasant, 10=helmet/crossbow, 11=bread/cheese,
/// 12=fallow plowed dark soil.
pub(crate) fn icon_badge(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32, idx: usize) {
    if !canvas.has_detail() || w <= 0 || h <= 0 {
        return;
    }
    let icons = art_pack::ui_icons();
    let slot = idx % 13;
    art_pack::blit_region_to_canvas(canvas, icons, slot * 84, 0, 84, 84, x, y, w, h, true);
}

/// Crisp 3x beveled medieval inset well or raised button recess (does not touch indexed pixels).
pub(crate) fn inset_well(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32, raised: bool) {
    if !canvas.has_detail() || w < 2 || h < 2 {
        return;
    }
    if raised {
        rule(canvas, x, y, w, 1, [224, 184, 106, 235]);
        rule(canvas, x, y, 1, h, [210, 170, 96, 225]);
        rule(canvas, x, y + h - 1, w, 1, [26, 16, 10, 240]);
        rule(canvas, x + w - 1, y, 1, h, [26, 16, 10, 240]);
    } else {
        // Subtle darkened recess + bevelled warm rim
        rule(canvas, x, y, w, h, [18, 12, 8, 72]);
        rule(canvas, x, y, w, 1, [24, 16, 10, 235]);
        rule(canvas, x, y, 1, h, [24, 16, 10, 235]);
        rule(canvas, x, y + h - 1, w, 1, [196, 158, 92, 185]);
        rule(canvas, x + w - 1, y, 1, h, [196, 158, 92, 185]);
    }
}

/// Crisp 3x gilded burnished bronze/gold medieval OK seal with checkmark.
pub(crate) fn ok_seal(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    if !canvas.has_detail() || w < 6 || h < 6 {
        return;
    }
    panel(canvas, x, y, w, h, Surface::Gold, Border::Bevel);
    let cx = x + w / 2;
    let cy = y + h / 2;
    icon_lines(canvas, cx, cy, &[(-5, 0, -1, 4), (-1, 4, 6, -4)], [32, 20, 10]);
}

/// True-color 3x replacement for `System.pl8` / `System2.pl8` buttons, arrows, ticks, and slider parts.
pub(crate) fn system_widget(canvas: &mut Canvas, frame: usize, x: i32, y: i32) -> bool {
    use l2_view::chrome::system;
    if !canvas.has_detail() {
        return false;
    }
    match frame {
        system::OK | system::OK_ALT => {
            ok_seal(canvas, x, y, 24, 24);
            true
        }
        system::ARROW_UP | 22 => {
            let pressed = frame == 22;
            panel(canvas, x, y, 24, 24, if pressed { Surface::DarkOak } else { Surface::Bronze }, Border::Gold);
            icon_lines(canvas, x + 12, y + 12, &[(-5, 3, 0, -4), (0, -4, 5, 3)], [252, 236, 192]);
            true
        }
        system::ARROW_DOWN | 24 => {
            let pressed = frame == 24;
            panel(canvas, x, y, 24, 24, if pressed { Surface::DarkOak } else { Surface::Bronze }, Border::Gold);
            icon_lines(canvas, x + 12, y + 12, &[(-5, -3, 0, 4), (0, 4, 5, -3)], [252, 236, 192]);
            true
        }
        25 | 26 => {
            // Supplies PLUS button
            let pressed = frame == 26;
            panel(canvas, x, y, 24, 24, if pressed { Surface::Gold } else { Surface::Bronze }, Border::Gold);
            icon_lines(canvas, x + 12, y + 12, &[(-4, 0, 4, 0), (0, -4, 0, 4)], [252, 240, 200]);
            true
        }
        27 | 28 => {
            // Supplies MINUS button
            let pressed = frame == 28;
            panel(canvas, x, y, 24, 24, if pressed { Surface::DarkOak } else { Surface::Bronze }, Border::Gold);
            icon_lines(canvas, x + 12, y + 12, &[(-4, 0, 4, 0)], [252, 236, 192]);
            true
        }
        29 | 30 => {
            // Confirm / thumbs-up / yes button
            let pressed = frame == 30;
            panel(canvas, x, y, 24, 24, if pressed { Surface::Gold } else { Surface::Bronze }, Border::Gold);
            icon_lines(canvas, x + 12, y + 12, &[(-5, 0, -1, 4), (-1, 4, 6, -4)], [252, 240, 200]);
            true
        }
        31 | 32 => {
            // Cancel / thumbs-down / no button
            let pressed = frame == 32;
            panel(canvas, x, y, 24, 24, if pressed { Surface::DarkOak } else { Surface::Bronze }, Border::Gold);
            icon_lines(canvas, x + 12, y + 12, &[(-4, -4, 4, 4), (4, -4, -4, 4)], [244, 152, 128]);
            true
        }
        33 | 34 => {
            // Continue / forward button (Raise Army)
            let pressed = frame == 34;
            panel(canvas, x, y, 24, 24, if pressed { Surface::Gold } else { Surface::Bronze }, Border::Gold);
            icon_lines(canvas, x + 12, y + 12, &[(-5, 0, 5, 0), (1, -4, 5, 0), (1, 4, 5, 0)], [252, 240, 200]);
            true
        }
        system::SLIDER_CAP_LEFT => {
            panel(canvas, x, y, 24, 24, Surface::Bronze, Border::Gold);
            icon_lines(canvas, x + 12, y + 12, &[(3, -5, -4, 0), (-4, 0, 3, 5)], [252, 236, 192]);
            true
        }
        system::SLIDER_CAP_RIGHT => {
            panel(canvas, x, y, 24, 24, Surface::Bronze, Border::Gold);
            icon_lines(canvas, x + 12, y + 12, &[(-3, -5, 4, 0), (4, 0, -3, 5)], [252, 236, 192]);
            true
        }
        0x4E => {
            panel(canvas, x, y, 16, 16, Surface::Bronze, Border::Gold);
            icon_lines(canvas, x + 8, y + 8, &[(2, -4, -3, 0), (-3, 0, 2, 4)], [252, 236, 192]);
            true
        }
        0x4F => {
            panel(canvas, x, y, 16, 16, Surface::Bronze, Border::Gold);
            icon_lines(canvas, x + 8, y + 8, &[(-2, -4, 3, 0), (3, 0, -2, 4)], [252, 236, 192]);
            true
        }
        system::SLIDER_KNOB => {
            panel(canvas, x + 1, y + 4, 14, 24, Surface::Gold, Border::Bevel);
            rule(canvas, x + 7, y + 8, 2, 16, [52, 34, 16, 200]);
            true
        }
        0x50 => {
            // Raise Army slim vertical slider knob
            panel(canvas, x - 3, y + 1, 9, 22, Surface::Gold, Border::Bevel);
            rule(canvas, x + 1, y + 4, 1, 16, [52, 34, 16, 200]);
            true
        }
        0x51 => {
            // Raise Army left icon (Peasants staying)
            icon_badge(canvas, x, y, 28, 28, 9);
            true
        }
        0x52 => {
            // Raise Army right icon (Soldiers levied)
            icon_badge(canvas, x, y, 28, 28, 7);
            true
        }
        0x53 => {
            // Raise Army inline happiness emblem
            icon_badge(canvas, x + 2, y - 1, 16, 16, 9);
            true
        }
        35 | 36 => {
            // Small scroll up arrow
            panel(canvas, x, y, 20, 20, Surface::Bronze, Border::Bevel);
            icon_lines(canvas, x + 10, y + 10, &[(-4, 2, 0, -3), (0, -3, 4, 2)], [252, 236, 192]);
            true
        }
        37 | 38 => {
            // Small scroll down arrow
            panel(canvas, x, y, 20, 20, Surface::Bronze, Border::Bevel);
            icon_lines(canvas, x + 10, y + 10, &[(-4, -2, 0, 3), (0, 3, 4, -2)], [252, 236, 192]);
            true
        }
        58 | 59 | 70 | 71 => {
            // None / Min / Max-Sell double-chevron left
            let pressed = matches!(frame, 59 | 71);
            panel(canvas, x, y, 24, 24, if pressed { Surface::DarkOak } else { Surface::Bronze }, Border::Gold);
            icon_lines(
                canvas,
                x + 12,
                y + 12,
                &[(0, -4, -4, 0), (-4, 0, 0, 4), (5, -4, 1, 0), (1, 0, 5, 4)],
                [252, 236, 192],
            );
            true
        }
        60 | 61 | 72 | 73 => {
            // All / Max / Max-Buy double-chevron right
            let pressed = matches!(frame, 61 | 73);
            panel(canvas, x, y, 24, 24, if pressed { Surface::Gold } else { Surface::Bronze }, Border::Gold);
            icon_lines(
                canvas,
                x + 12,
                y + 12,
                &[(-5, -4, -1, 0), (-1, 0, -5, 4), (0, -4, 4, 0), (4, 0, 0, 4)],
                [252, 236, 192],
            );
            true
        }
        64 | 65 => {
            // Action button on Court ("Greatest nobles") and Diplomacy menu rows
            let pressed = frame == 65;
            panel(canvas, x, y, 30, 30, if pressed { Surface::Gold } else { Surface::Bronze }, Border::Gold);
            icon_lines(
                canvas,
                x + 15,
                y + 15,
                &[(-5, 0, 5, 0), (1, -4, 5, 0), (1, 4, 5, 0)],
                if pressed { [34, 20, 10] } else { [252, 236, 192] },
            );
            true
        }
        66 | 67 => {
            // Minus button (-1)
            let pressed = frame == 67;
            panel(canvas, x, y, 24, 24, if pressed { Surface::DarkOak } else { Surface::Bronze }, Border::Gold);
            icon_lines(canvas, x + 12, y + 12, &[(-4, 0, 4, 0)], [252, 236, 192]);
            true
        }
        68 | 69 => {
            // Plus button (+1)
            let pressed = frame == 69;
            panel(canvas, x, y, 24, 24, if pressed { Surface::Gold } else { Surface::Bronze }, Border::Gold);
            icon_lines(canvas, x + 12, y + 12, &[(-4, 0, 4, 0), (0, -4, 0, 4)], [252, 240, 200]);
            true
        }
        _ => {
            // Clean bronze & gold button plate for any remaining system widget frame
            panel(canvas, x, y, 24, 24, Surface::Bronze, Border::Gold);
            icon_lines(canvas, x + 12, y + 12, &[(-3, 0, 3, 0), (0, -3, 0, 3)], [244, 224, 174]);
            true
        }
    }
}

/// Stamp one of our 5 oil-painted medieval noble portraits (`ui-portraits.qoi`) with gilded trim.
pub(crate) fn lord_portrait(canvas: &mut Canvas, lord: usize, x: i32, y: i32, w: i32, h: i32) {
    if !canvas.has_detail() || w <= 4 || h <= 4 {
        return;
    }
    let portraits = art_pack::ui_portraits();
    let slot = lord % 5;
    art_pack::blit_region_to_canvas(canvas, portraits, slot * 128, 0, 128, 128, x, y, w, h, true);
    frame(canvas, x, y, w, h, false);
}

/// Rich 3x painted cartography minimap (textured water, shaded heraldic land, dark borders, gold selection).
pub(crate) fn campaign_minimap(
    canvas: &mut Canvas,
    map: &l2_view::chrome::Minimap,
    at: (i32, i32),
    selected: u8,
    county_rgb: impl Fn(u8) -> [u8; 3],
) {
    if !canvas.has_detail() {
        return;
    }
    let side = l2_view::chrome::MINIMAP_DIM as usize;
    let pw = side * SCALE;
    let ph = side * SCALE;
    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };
    let water_tex = art_pack::water();
    let mut palette_rgb = [[124u8, 114, 92]; 256];
    for id in 1..256usize {
        palette_rgb[id] = county_rgb(id as u8);
    }
    let data = pix.data_mut();
    for y in 0..side {
        for x in 0..side {
            let idx = y * side + x;
            let county = map.counties[idx];
            let shade = map.shades[idx];
            let is_land = county != 0
                && (l2_view::chrome::MINIMAP_SHADE_LO..=l2_view::chrome::MINIMAP_SHADE_HI).contains(&shade);
            let is_selected = selected != 0 && county == selected;
            let is_border = is_land && {
                let n = if y > 0 { map.counties[(y - 1) * side + x] } else { 0 };
                let s = if y + 1 < side { map.counties[(y + 1) * side + x] } else { 0 };
                let w = if x > 0 { map.counties[y * side + (x - 1)] } else { 0 };
                let e = if x + 1 < side { map.counties[y * side + (x + 1)] } else { 0 };
                n != county || s != county || w != county || e != county
            };
            let shade_f = match shade {
                68 => 0.80,
                69 => 0.94,
                70 => 1.07,
                71 => 1.20,
                _ => 1.0,
            };
            for sy in 0..SCALE {
                let py = y * SCALE + sy;
                let row = py * pw;
                for sx in 0..SCALE {
                    let px = x * SCALE + sx;
                    let [r, g, b] = if !is_land {
                        let wt = water_tex.sample_u8(px as i32, py as i32);
                        let coast_glow = if matches!(shade, 66 | 67) { 1.18 } else { 0.84 };
                        [
                            (f32::from(wt[0]) * coast_glow * 0.78).clamp(0.0, 255.0) as u8,
                            (f32::from(wt[1]) * coast_glow * 0.92).clamp(0.0, 255.0) as u8,
                            (f32::from(wt[2]) * coast_glow * 1.08).clamp(0.0, 255.0) as u8,
                        ]
                    } else if is_border {
                        if is_selected {
                            [248, 214, 114]
                        } else {
                            [38, 28, 18]
                        }
                    } else {
                        let base = palette_rgb[county as usize];
                        let boost = if is_selected { 1.18 } else { 1.0 };
                        let tex_var = (((px * 7 + py * 13) & 7) as f32 - 3.5) * 1.8;
                        [
                            (f32::from(base[0]) * shade_f * boost + tex_var).clamp(0.0, 255.0) as u8,
                            (f32::from(base[1]) * shade_f * boost + tex_var).clamp(0.0, 255.0) as u8,
                            (f32::from(base[2]) * shade_f * boost + tex_var).clamp(0.0, 255.0) as u8,
                        ]
                    };
                    let di = (row + px) * 4;
                    data[di..di + 4].copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
    }
    canvas.blit_detail_opaque(
        pix.data(),
        pw,
        at.0,
        at.1,
        Clip::new(at.0, at.1, at.0 + side as i32, at.1 + side as i32),
    );
    frame(canvas, at.0, at.1, side as i32, side as i32, true);
}

/// Standard heraldic RGB colors for realm shield colors `0..=5` on painted minimaps.
pub(crate) fn realm_minimap_rgb(colour: u8) -> [u8; 3] {
    match colour {
        1 => [186, 62, 52],  // Crimson
        2 => [206, 162, 62], // Gold
        3 => [114, 134, 118], // Sage / Iron
        4 => [152, 86, 158], // Royal Purple
        5 => [72, 124, 178], // Cobalt Blue
        _ => [138, 128, 100], // Independent warm parchment-sage
    }
}

/// True-color 3x tactical battlefield overview minimap (80x80 field at 2 logical px/cell = 160x160).
pub(crate) fn battle_overview(
    canvas: &mut Canvas,
    live: &crate::battlefield::LiveBattle,
    x0: i32,
    y0: i32,
) {
    if !canvas.has_detail() {
        return;
    }
    use l2_sim::terrain::{id, DIM};
    let side = (DIM * 2) as usize; // 160 logical px
    let pw = side * SCALE;
    let ph = side * SCALE;
    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };
    let data = pix.data_mut();
    let grass = art_pack::grass();
    let water = art_pack::water();

    for cy in 0..DIM {
        for cx in 0..DIM {
            let cell = live.runner.field.at(cx, cy);
            let rgb = if cell.terrain == id::WATER || (cell.surface == 1 && cell.impassable()) {
                let s = water.sample_u8(cx as i32 * 4, cy as i32 * 4);
                [s[0].saturating_sub(14), s[1], s[2].saturating_add(16)]
            } else if cell.terrain == id::WOODLAND {
                [44, 82, 42]
            } else if matches!(cell.terrain, id::BRIDGE_NEAR | id::BRIDGE_SPAN | id::BRIDGE_FAR) {
                [164, 134, 88]
            } else if cell.terrain == id::ROCKS || cell.terrain == id::OBSTACLE {
                [124, 114, 98]
            } else if cell.elevation >= 4 {
                [206, 178, 116]
            } else if cell.elevation >= 2 || (cell.impassable() && cell.surface >= 2) {
                [158, 148, 132]
            } else if cell.elevation == 1 {
                [132, 124, 96]
            } else {
                grass.sample_u8(cx as i32 * 4, cy as i32 * 4)
            };
            let bx = cx * 2 * SCALE;
            let by = cy * 2 * SCALE;
            for dy in 0..(2 * SCALE) {
                let row = (by + dy) * pw;
                for dx in 0..(2 * SCALE) {
                    let di = (row + bx + dx) * 4;
                    data[di..di + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                }
            }
        }
    }
    // Paint living fighters as crisp glowing faction pips
    for i in 0..live.runner.fighters.len() {
        if !live.runner.is_alive(i) {
            continue;
        }
        let f = &live.runner.fighters[i];
        let fx = (f.x as usize).min(DIM - 1);
        let fy = (f.y as usize).min(DIM - 1);
        let c = if f.side == l2_sim::SIDE_A { [248, 224, 110] } else { [238, 78, 66] };
        let bx = fx * 2 * SCALE;
        let by = fy * 2 * SCALE;
        for dy in 0..(2 * SCALE) {
            let row = (by + dy) * pw;
            for dx in 0..(2 * SCALE) {
                let di = (row + bx + dx) * 4;
                data[di..di + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
    }
    canvas.blit_detail_opaque(
        pix.data(),
        pw,
        x0,
        y0,
        Clip::new(x0, y0, x0 + side as i32, y0 + side as i32),
    );
    frame(canvas, x0, y0, side as i32, side as i32, true);
}

/// True-color 3x replacement for `Misc_cty.pl8` resource, troop, realm-shield, and county vignette icons.
pub(crate) fn misc_widget(canvas: &mut Canvas, frame: usize, x: i32, y: i32) -> bool {
    if !canvas.has_detail() {
        return false;
    }
    match frame {
        // Compact inline happiness emblem (FRAME_FACE = 0x17) & fed mark (FRAME_FED_MARK = 0x18)
        0x17 => { icon_badge(canvas, x, y, 14, 14, 9); true }
        0x18 => { icon_badge(canvas, x, y, 14, 14, 11); true }
        // Diplomacy royal wax seal (SEAL_FRAME = 0x1D)
        0x1D => { icon_badge(canvas, x - 2, y - 2, 28, 28, 6); true }
        // Realm shields (0x55..=0x5A)
        0x55..=0x5A => {
            let shield_idx = frame.saturating_sub(0x55);
            mini_shield(canvas, x, y, 24, 26, shield_idx);
            true
        }
        // Grain (0x21)
        0x21 => { icon_badge(canvas, x, y, 26, 26, 0); true }
        // Cattle / Herd (0x26)
        0x26 => { icon_badge(canvas, x, y, 26, 26, 1); true }
        // Dairy / Third food / Fed mark (0x22..=0x25, 0x27..=0x2B)
        0x22..=0x25 | 0x27..=0x2B => { icon_badge(canvas, x, y, 24, 24, 11); true }
        // Iron (0x2C)
        0x2C => { icon_badge(canvas, x, y, 24, 24, 4); true }
        // Stone (0x2D)
        0x2D => { icon_badge(canvas, x, y, 24, 24, 3); true }
        // Wood / Timber (0x2E)
        0x2E => { icon_badge(canvas, x, y, 24, 24, 2); true }
        // Seven troop-type icons (0x2F..=0x35)
        0x2F..=0x35 => {
            let badge = match frame - 0x2F {
                0 => 9,  // Peasants
                1 | 5 => 10, // Bowmen / Crossbowmen
                _ => 7,  // Melee / Knights
            };
            icon_badge(canvas, x, y, 22, 22, badge);
            true
        }
        // Happiness face (0x3D..=0x3E)
        0x3D | 0x3E => { icon_badge(canvas, x, y, 22, 22, 9); true }
        // Tax vignette (0x3F..=0x41)
        0x3F..=0x41 => { icon_badge(canvas, x, y, 42, 42, 6); true }
        _ => {
            // Map remaining county misc icons cleanly to gilded medallions
            icon_badge(canvas, x, y, 24, 24, frame % 12);
            true
        }
    }
}

/// True-color 3x replacement for `Icon_tmp.pl8` medallions on InfoScreen & Battle Prompt/Result.
pub(crate) fn info_medallion(canvas: &mut Canvas, frame: usize, x: i32, y: i32) {
    if !canvas.has_detail() {
        return;
    }
    // Shields (battle prompt/result uses Icon_tmp frames 0x2E..=0x34)
    if (0x2E..=0x35).contains(&frame) {
        mini_shield(canvas, x, y, 42, 46, frame - 0x2E);
        return;
    }
    let idx = match frame {
        // Abandon / Fallow / Reclaim plowed resting soil (BRUSH_ABANDON=0x00, BRUSH_FALLOW=0x01, BRUSH_RECLAIM=0x11)
        0x00 | 0x01 | 0x11 => 12,
        // Growing Wheat / Grain brush (0x02..=0x0E, BRUSH_GRAIN=0x0D)
        0x02..=0x0E => 0,
        // Blacksmith / Forge
        0x12 => 5,
        // Pasture / Cattle brush (0x0F..=0x10, 0x13..=0x16, BRUSH_PASTURE=0x16)
        0x0F..=0x10 | 0x13..=0x16 => 1,
        // Scrubland / Village / Ruined village
        0x17 | 0x1B => 9,
        // Road / Sea
        0x18 | 0x1D => 6,
        // Mountain / Stone quarry
        0x19 | 0x1F | 0x20 => 3,
        // Woodland / Logging
        0x1A => 2,
        // Castle / Siege
        0x1C | 0x2D => 8,
        // Iron mine
        0x1E => 4,
        // Merchant / Transport
        0x23 | 0x24 => 6,
        // Peasants
        0x25 => 9,
        // Armies / Battle / Unit actions
        0x26..=0x2C => 7,
        _ => frame % 12,
    };
    let size = if (0x28..=0x2B).contains(&frame) { 36 } else { 48 };
    icon_badge(canvas, x, y, size, size, idx);
}

/// Render a high-res 3x AoE2 castle portrait (clean sunlit sky + emerald hill backdrop!) for Castle Architect screen.
pub(crate) fn castle_portrait(canvas: &mut Canvas, level: usize, x: i32, y: i32, w: i32, h: i32) {
    if !canvas.has_detail() || w <= 4 || h <= 4 {
        return;
    }
    let pw = (w as usize) * SCALE;
    let ph = (h as usize) * SCALE;
    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };
    let grass = art_pack::grass();
    let data = pix.data_mut();
    for py in 0..ph {
        let vy = py as f32 / ph.max(1) as f32;
        let row = py * pw;
        for px in 0..pw {
            let vx = px as f32 / pw.max(1) as f32;
            let hill = 0.56 - 0.06 * ((vx - 0.5) * std::f32::consts::PI).cos();
            let [r, g, b] = if vy < hill {
                // Warm sunlit dawn sky gradient (deep cerulean -> soft golden horizon)
                let t = (vy / hill).clamp(0.0, 1.0);
                let s = t * t;
                [
                    (58.0 + 184.0 * s) as u8,
                    (96.0 + 118.0 * s) as u8,
                    (148.0 + 12.0 * t - 26.0 * s) as u8,
                ]
            } else {
                // Lush sunlit AoE2 emerald meadow hill
                let g_tex = grass.sample_u8(px as i32, py as i32);
                let depth = ((vy - hill) / (1.0 - hill).max(0.01)).clamp(0.0, 1.0);
                let shade = 1.08 - depth * 0.24;
                [
                    (f32::from(g_tex[0]) * shade * 1.05).clamp(0.0, 255.0) as u8,
                    (f32::from(g_tex[1]) * shade * 1.08).clamp(0.0, 255.0) as u8,
                    (f32::from(g_tex[2]) * shade * 0.92).clamp(0.0, 255.0) as u8,
                ]
            };
            let di = (row + px) * 4;
            data[di..di + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    canvas.blit_detail_opaque(pix.data(), pw, x, y, Clip::new(x, y, x + w, y + h));
    let castles = art_pack::prop_castles();
    let slot = match level {
        0 => 0,
        1 => 1,
        2 | 3 => 2,
        _ => 3,
    };
    let side = (w.min(h) - 10).max(32);
    let cx = x + (w - side) / 2;
    let cy = y + (h - side) / 2 + 4;
    art_pack::blit_region_to_canvas(canvas, castles, slot * 256, 0, 256, 256, cx, cy, side, side, false);
    frame(canvas, x, y, w, h, true);
}

/// Render one of the 4 painted AoE2 event illustrations from `events-quad.qoi` in `MovieScreen`.
pub(crate) fn draw_event_tableau(
    canvas: &mut Canvas,
    film: crate::movie::Film,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> bool {
    if !canvas.has_detail() || w <= 4 || h <= 4 {
        return false;
    }
    let (sx, sy) = match film {
        crate::movie::Film::Castle(_) => (0, 0),
        crate::movie::Film::Capture { .. } => (480, 0),
        crate::movie::Film::Ending { .. } => (0, 360),
        crate::movie::Film::Battle { .. } => (480, 360),
        _ => return false,
    };
    let ev = art_pack::events_quad();
    art_pack::blit_region_to_canvas(canvas, ev, sx, sy, 480, 360, x, y, w, h, true);
    frame(canvas, x, y, w, h, true);
    true
}

/// Replace ALL full-screen management & setup `.pl8` backdrops with crisp 3x painted AoE2/EE rooms
/// plus warm riveted-gold & dark-oak architectural frames matching every interactive hotspot!
pub(crate) fn room_backdrop(canvas: &mut Canvas, name: &str) -> bool {
    if !canvas.has_detail() {
        return false;
    }
    match name.to_ascii_lowercase().as_str() {
        "gateway.pl8" => {
            super::gateway_detail::draw_gateway(canvas);
            true
        }
        "custom.pl8" => {
            let hall = art_pack::room_hall();
            art_pack::blit_region_to_canvas(canvas, hall, 0, 0, hall.width, hall.height, 0, 0, 640, 480, true);
            rule(canvas, 0, 0, 640, 480, [16, 11, 7, 115]);
            // Left lord roster column, top map selector & preview box, bottom custom options box
            panel(canvas, 5, 2, 145, 475, Surface::DarkOak, Border::RivetedGold);
            panel(canvas, 152, 8, 336, 224, Surface::Stone, Border::RivetedGold);
            panel(canvas, 492, 8, 142, 224, Surface::DarkOak, Border::Gold);
            panel(canvas, 152, 236, 484, 238, Surface::DarkOak, Border::RivetedGold);
            for (x, _) in crate::screens::setup::CUSTOM_BUTTONS {
                panel(canvas, x, 194, 76, 24, Surface::Bronze, Border::Gold);
            }
            true
        }
        "skirmish.pl8" | "skircust.pl8" => {
            let custom = name.eq_ignore_ascii_case("skircust.pl8");
            // Dramatic sunlit medieval battlefield painting behind muster UI
            let ev = art_pack::events_quad();
            art_pack::blit_region_to_canvas(canvas, ev, 480, 360, 480, 360, 0, 0, 640, 480, true);
            rule(canvas, 0, 0, 640, 480, [16, 12, 8, 96]);
            if custom {
                panel(canvas, 13, 81, 205, 389, Surface::Stone, Border::RivetedGold);
                panel(canvas, 222, 82, 211, 385, Surface::Stone, Border::RivetedGold);
                for (row, icon_idx) in [9, 10, 7, 7, 7, 10, 8].into_iter().enumerate() {
                    icon_badge(canvas, 20, 102 + row as i32 * 30, 24, 24, icon_idx);
                }
                for y in [150, 373] {
                    panel(canvas, 280, y, 124, 26, Surface::Bronze, Border::Gold);
                }
                panel(canvas, 267, 423, 32, 32, Surface::Bronze, Border::Gold);
            } else {
                panel(canvas, 11, 80, 425, 389, Surface::Stone, Border::RivetedGold);
                for x in [11, 278] {
                    panel(canvas, x, 259, 158, 45, Surface::DarkOak, Border::Gold);
                }
                for (i, x) in [20, 275].into_iter().enumerate() {
                    panel(canvas, x, 350, 160, 92, Surface::DarkOak, Border::Gold);
                    mini_shield(canvas, x + 52, 358, 56, 62, if i == 0 { 0 } else { 4 });
                }
            }
            // Right Battle Ledger column
            panel(canvas, 444, 80, 194, 389, Surface::DarkOak, Border::RivetedGold);
            panel(canvas, 463, 174, 167, 117, Surface::Stone, Border::Gold);
            for (i, y) in [291, 322, 353, 384].into_iter().enumerate() {
                panel(canvas, 463, y, 167, 30, Surface::Stone, Border::Bevel);
                icon_badge(canvas, 466, y + 3, 24, 24, [8, 7, 10, 9][i]);
            }
            for x in [461, 519, 577] {
                panel(canvas, x, 422, 56, 52, Surface::Bronze, Border::Gold);
            }
            true
        }
        "merchant.pl8" => {
            use crate::screens::merchant::STALL;
            let m = art_pack::room_merchant();
            art_pack::blit_region_to_canvas(canvas, m, 0, 0, m.width, m.height, 0, 0, 640, 480, true);
            rule(canvas, 0, 0, 640, 480, [18, 12, 8, 62]);
            // Compact non-overlapping gilded commodity badges over the painted market stalls
            for row in STALL.iter().filter(|row| row.x != 0 || row.y != 0) {
                let icon_idx = match row.good {
                    1 => 0,      // Grain
                    2 | 3 => 1,  // Cattle / Sheep
                    4 => 11,     // Ale / Food
                    5 => 11,     // Cheese / Wool
                    6 => 2,      // Wood
                    7 => 3,      // Stone
                    8 => 4,      // Iron
                    9..=14 => 10, // Weapons / Armour
                    _ => 6,
                };
                shadow(canvas, row.x + 36, row.y + 8, 48, 48);
                icon_badge(canvas, row.x + 36, row.y + 8, 48, 48, icon_idx);
            }
            true
        }
        "armoury.pl8" => {
            let arm = art_pack::room_armoury();
            art_pack::blit_region_to_canvas(canvas, arm, 0, 0, arm.width, arm.height, 0, 0, 640, 480, true);
            rule(canvas, 0, 0, 640, 480, [14, 10, 7, 48]);
            panel(canvas, 4, 391, 632, 88, Surface::DarkOak, Border::RivetedGold);
            for (x, y, w, h) in [(542, 396, 92, 28), (542, 425, 92, 25), (542, 450, 92, 29)] {
                panel(canvas, x, y, w, h, Surface::Bronze, Border::Gold);
            }
            true
        }
        "cas_back.pl8" => {
            use crate::screens::castle::{PICTURE, TYPE_BOUNDS};
            let hall = art_pack::room_hall();
            art_pack::blit_region_to_canvas(canvas, hall, 0, 0, hall.width, hall.height, 0, 0, 640, 480, true);
            rule(canvas, 0, 0, 640, 480, [16, 11, 7, 118]);
            // Right info card
            panel(canvas, 489, 8, 150, 244, Surface::DarkOak, Border::RivetedGold);
            // Main castle preview frame (default motte & bailey drawn here; screen overwrites for other levels)
            castle_portrait(canvas, 1, PICTURE.x, PICTURE.y, PICTURE.w, PICTURE.h);
            // Five clickable castle type thumbnail cards along the bottom
            let castles = art_pack::prop_castles();
            for (i, &(x, y, r, b)) in TYPE_BOUNDS.iter().enumerate() {
                let (w, h) = (r - x + 1, b - y);
                panel(canvas, x, y, w, h, Surface::Stone, Border::Gold);
                let slot = match i { 0 => 0, 1 => 1, 2 | 3 => 2, _ => 3 };
                let side = (w.min(h) - 20).max(28);
                art_pack::blit_region_to_canvas(
                    canvas,
                    castles,
                    slot * 256,
                    0,
                    256,
                    256,
                    x + (w - side) / 2,
                    y + (h - side) / 2,
                    side,
                    side,
                    false,
                );
            }
            true
        }
        "score1.pl8" | "score2.pl8" => {
            let hall = art_pack::room_hall();
            art_pack::blit_region_to_canvas(canvas, hall, 0, 0, hall.width, hall.height, 0, 0, 640, 480, true);
            rule(canvas, 0, 0, 640, 480, [16, 11, 7, 115]);
            panel(canvas, 81, 45, 463, 375, Surface::DarkOak, Border::RivetedGold);
            for y in [100, 260] {
                panel(canvas, 99, y, 425, 139, Surface::Stone, Border::Gold);
                for yy in [y + 74, y + 96, y + 116] {
                    rule(canvas, 109, yy, 405, 1, [168, 136, 82, 120]);
                }
            }
            true
        }
        "grtnoble.pl8" => {
            use crate::screens::nobles::{COLUMN_X, TABS};
            let hall = art_pack::room_hall();
            art_pack::blit_region_to_canvas(canvas, hall, 0, 0, hall.width, hall.height, 0, 0, 640, 480, true);
            rule(canvas, 0, 0, 640, 480, [16, 11, 7, 105]);
            for x in COLUMN_X {
                panel(canvas, x - 10, 26, 68, 328, Surface::DarkOak, Border::Gold);
                rule(canvas, x + 4, 247, 52, 1, [204, 166, 94, 160]);
            }
            for (i, tab) in TABS.iter().enumerate() {
                panel(canvas, tab.x, tab.y, tab.w, tab.h, Surface::Bronze, Border::Gold);
                icon_badge(canvas, tab.x + 4, tab.y + 4, tab.w - 8, tab.h - 8, [0, 3, 4, 10, 7, 8, 6][i % 7]);
            }
            panel(canvas, 315, 431, 282, 42, Surface::DarkOak, Border::RivetedGold);
            true
        }
        "smithy.pl8" => {
            let arm = art_pack::room_armoury();
            art_pack::blit_region_to_canvas(canvas, arm, 0, 0, arm.width, arm.height, 0, 24, 480, 360, true);
            true
        }
        _ => false,
    }
}
