//! True-color 3x medieval UI chrome (carved stone, aged oak, antique parchment,
//! burnished bronze & gold rivets) for every standalone screen and dialog.

use std::cell::RefCell;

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

type PanelKey = (i32, i32, i32, i32, Surface, Border);
type IconKey = (u64, usize, [u8; 3]);
type ShieldKey = (i32, i32, usize);

struct MinimapCache {
    dest_side: usize,
    selected: u8,
    map_hash: u64,
    palette_rgb: [[u8; 3]; 256],
    pix: Pixmap,
}

struct AerialPreviewCache {
    slot_id: usize,
    dest_side: usize,
    pix: Pixmap,
}

thread_local! {
    static PANEL_CACHE: RefCell<Vec<(PanelKey, Pixmap)>> = const { RefCell::new(Vec::new()) };
    static RULE_SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static ICON_CACHE: RefCell<Vec<(IconKey, Pixmap)>> = const { RefCell::new(Vec::new()) };
    static SHIELD_CACHE: RefCell<Vec<(ShieldKey, Pixmap)>> = const { RefCell::new(Vec::new()) };
    static MINIMAP_CACHE: RefCell<Option<MinimapCache>> = const { RefCell::new(None) };
    static AERIAL_PREVIEW_CACHE: RefCell<Vec<AerialPreviewCache>> = const { RefCell::new(Vec::new()) };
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
    let key: PanelKey = (x, y, w, h, surface, border);
    let clip = Clip::new(x, y, x + w, y + h);

    let hit = PANEL_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(pos) = cache.iter().position(|(k, _)| *k == key) {
            // Move hot entry to end (MRU)
            if pos + 1 < cache.len() {
                let entry = cache.remove(pos);
                cache.push(entry);
            }
            let (_, pix) = cache.last().unwrap();
            canvas.blit_detail_opaque(pix.data(), pw, x, y, clip);
            true
        } else {
            false
        }
    });
    if hit {
        return;
    }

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
    canvas.blit_detail_opaque(pix.data(), pw, x, y, clip);
    PANEL_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 64 {
            cache.remove(0);
        }
        cache.push((key, pix));
    });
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
    let needed = pw * ph * 4;
    RULE_SCRATCH.with(|scratch| {
        let mut buf = scratch.borrow_mut();
        if buf.len() < needed {
            buf.resize(needed, 0);
        }
        let slice = &mut buf[..needed];
        for px in slice.chunks_exact_mut(4) {
            px.copy_from_slice(&premul);
        }
        if a == 255 {
            canvas.blit_detail_opaque(slice, pw, x, y, Clip::WHOLE);
        } else {
            canvas.blit_detail(slice, pw, x, y, Clip::WHOLE);
        }
    });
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
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &(x0, y0, x1, y1) in segments {
        for v in [x0, y0, x1, y1] {
            h ^= v as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
    let key: IconKey = (h, segments.len(), rgb);
    let hit = ICON_CACHE.with(|cache| {
        let cache = cache.borrow();
        if let Some((_, pix)) = cache.iter().find(|(k, _)| *k == key) {
            canvas.blit_detail(pix.data(), side, ox - R, oy - R, Clip::WHOLE);
            true
        } else {
            false
        }
    });
    if hit {
        return;
    }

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
    ICON_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 64 {
            cache.remove(0);
        }
        cache.push((key, pix));
    });
}

/// Crisp anti-aliased 3x oval selection halo / waypoint ring on the battlefield ground plane.
pub(crate) fn selection_ring(canvas: &mut Canvas, cx: i32, cy: i32, rx: f32, ry: f32, rgba: [u8; 4]) {
    if !canvas.has_detail() {
        return;
    }
    let pad = (rx.ceil() as i32 + 4).max(16);
    let w = (pad * 2) as usize * SCALE;
    let Some(mut pix) = Pixmap::new(w as u32, w as u32) else { return };
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let mid = pad as f32;
    if let Some(path) = Rect::from_xywh(mid - rx, mid - ry, rx * 2.0, ry * 2.0)
        .and_then(PathBuilder::from_oval)
    {
        let mut p = Paint { anti_alias: true, ..Paint::default() };
        p.set_color_rgba8(18, 12, 8, 195);
        pix.stroke_path(&path, &p, &Stroke { width: 2.3, ..Stroke::default() }, t, None);
        p.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        pix.stroke_path(&path, &p, &Stroke { width: 1.25, ..Stroke::default() }, t, None);
    }
    canvas.blit_detail(pix.data(), w, cx - pad, cy - pad, l2_view::scene::FIELD_CLIP);
}

/// Crisp 3x flickering fire & rising smoke plume for damaged campaign buildings.
pub(crate) fn map_fire_plume(canvas: &mut Canvas, cx: i32, cy: i32, tick: u32, clip: Clip) {
    if !canvas.has_detail() {
        return;
    }
    const R: i32 = 14;
    let side = (R * 2) as usize * SCALE;
    let Some(mut pix) = Pixmap::new(side as u32, side as u32) else { return };
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let m = R as f32;
    let sway = ((tick as f32 * 0.65).sin()) * 1.4;
    let mut fill_c = |x: f32, y: f32, rad: f32, c: [u8; 4]| {
        if let Some(path) = PathBuilder::from_circle(x, y, rad) {
            let mut p = Paint { anti_alias: true, ..Paint::default() };
            p.set_color_rgba8(c[0], c[1], c[2], c[3]);
            pix.fill_path(&path, &p, FillRule::Winding, t, None);
        }
    };
    fill_c(m + sway * 0.7, m - 7.5, 5.2, [46, 40, 36, 115]);
    fill_c(m + sway * 0.4, m - 4.0, 4.4, [62, 50, 42, 145]);
    fill_c(m, m - 1.0, 4.6, [238, 108, 28, 210]);
    fill_c(m + sway * 0.3, m - 2.2, 2.7, [254, 214, 86, 240]);
    canvas.blit_detail(pix.data(), side, cx - R, cy - R, clip);
}

/// Crisp 3x metallic beveled medallion waypoint dot for campaign army move preview.
pub(crate) fn path_orb(canvas: &mut Canvas, cx: i32, cy: i32, rgba: [u8; 4], action: bool, clip: Clip) {
    if !canvas.has_detail() {
        return;
    }
    const R: i32 = 10;
    let side = (R * 2) as usize * SCALE;
    let Some(mut pix) = Pixmap::new(side as u32, side as u32) else { return };
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let m = R as f32;
    let rad = if action { 5.2 } else { 3.8 };
    let mut p = Paint { anti_alias: true, ..Paint::default() };
    if let Some(sh) = PathBuilder::from_circle(m + 0.8, m + 1.0, rad + 1.2) {
        p.set_color_rgba8(18, 14, 10, 150);
        pix.fill_path(&sh, &p, FillRule::Winding, t, None);
    }
    if let Some(rim) = PathBuilder::from_circle(m, m, rad + 0.9) {
        p.set_color_rgba8(32, 22, 12, 235);
        pix.fill_path(&rim, &p, FillRule::Winding, t, None);
    }
    if let Some(body) = PathBuilder::from_circle(m, m, rad) {
        p.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        pix.fill_path(&body, &p, FillRule::Winding, t, None);
    }
    if let Some(hi) = PathBuilder::from_circle(m - rad * 0.3, m - rad * 0.3, rad * 0.36) {
        p.set_color_rgba8(255, 250, 226, 215);
        pix.fill_path(&hi, &p, FillRule::Winding, t, None);
    }
    canvas.blit_detail(pix.data(), side, cx - R, cy - R, clip);
}

/// Crisp 3x right-pointing Play triangle icon centered at `(cx, cy)`.
pub(crate) fn play_triangle(canvas: &mut Canvas, cx: i32, cy: i32, r: i32, rgba: [u8; 4]) {
    if !canvas.has_detail() || r <= 1 {
        return;
    }
    let pad = r + 2;
    let side = (pad * 2) as usize * SCALE;
    let Some(mut pix) = Pixmap::new(side as u32, side as u32) else { return };
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let m = pad as f32;
    let rf = r as f32;
    let mut pb = PathBuilder::new();
    pb.move_to(m - rf * 0.72, m - rf * 0.92);
    pb.line_to(m + rf * 0.96, m);
    pb.line_to(m - rf * 0.72, m + rf * 0.92);
    pb.close();
    if let Some(path) = pb.finish() {
        let mut p = Paint { anti_alias: true, ..Paint::default() };
        p.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        pix.fill_path(&path, &p, FillRule::Winding, t, None);
    }
    let clip = Clip::new(cx - pad, cy - pad, cx + pad, cy + pad);
    canvas.blit_detail(pix.data(), side, cx - pad, cy - pad, clip);
}

/// Painterly, physically-shaded 3x medieval heater shield sampled from the
/// bundled `ui-shields.qoi` atlas for all 5 noble houses (0=Crimson Crown,
/// 1=Gold Eagle, 2=Iron Cross & Boss, 3=Purple Fleur-de-Lis, 4=Cobalt Keep).
/// Cached per `(w, h, slot)` for instant blitting on every frame.
pub(crate) fn mini_shield(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32, index: usize) {
    if !canvas.has_detail() || w <= 0 || h <= 0 {
        return;
    }
    let slot = index % 5;
    let pw = (w as usize) * SCALE;
    let ph = (h as usize) * SCALE;
    let key: ShieldKey = (w, h, slot);
    let clip = Clip::new(x, y, x + w, y + h);
    let hit = SHIELD_CACHE.with(|cache| {
        let cache = cache.borrow();
        if let Some((_, pix)) = cache.iter().find(|(k, _)| *k == key) {
            canvas.blit_detail(pix.data(), pw, x, y, clip);
            true
        } else {
            false
        }
    });
    if hit {
        return;
    }

    let atlas = art_pack::ui_shields();
    let cell_w = atlas.width / 5;
    let cell_h = atlas.height;
    let src_x = slot * cell_w;
    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };
    let dst = pix.data_mut();
    let inv_w = cell_w as f32 / pw as f32;
    let inv_h = cell_h as f32 / ph as f32;
    let sw = atlas.width;
    let s = &atlas.rgba;

    // Area-weighted 2x2 supersampled bilinear downsample for crisp details at every UI size
    for py in 0..ph {
        let row_out = py * pw;
        for px in 0..pw {
            let mut acc = [0.0f32; 4];
            for sy in 0..2 {
                let sv = ((py as f32) + 0.25 + 0.5 * sy as f32) * inv_h - 0.5;
                let ly0 = (sv.floor() as i32).clamp(0, cell_h as i32 - 1) as usize;
                let ly1 = (ly0 + 1).min(cell_h - 1);
                let fy = (sv - sv.floor()).clamp(0.0, 1.0);
                let r0 = ly0 * sw + src_x;
                let r1 = ly1 * sw + src_x;
                for sx in 0..2 {
                    let su = ((px as f32) + 0.25 + 0.5 * sx as f32) * inv_w - 0.5;
                    let lx0 = (su.floor() as i32).clamp(0, cell_w as i32 - 1) as usize;
                    let lx1 = (lx0 + 1).min(cell_w - 1);
                    let fx = (su - su.floor()).clamp(0.0, 1.0);
                    let p00 = (r0 + lx0) * 4;
                    let p10 = (r0 + lx1) * 4;
                    let p01 = (r1 + lx0) * 4;
                    let p11 = (r1 + lx1) * 4;
                    for ch in 0..4 {
                        let top = f32::from(s[p00 + ch])
                            + (f32::from(s[p10 + ch]) - f32::from(s[p00 + ch])) * fx;
                        let bot = f32::from(s[p01 + ch])
                            + (f32::from(s[p11 + ch]) - f32::from(s[p01 + ch])) * fx;
                        acc[ch] += top + (bot - top) * fy;
                    }
                }
            }
            let a = (acc[3] * 0.25).clamp(0.0, 255.0);
            if a < 1.5 {
                continue;
            }
            let af = a * (1.0 / 255.0);
            let di = (row_out + px) * 4;
            dst[di] = ((acc[0] * 0.25) * af).clamp(0.0, 255.0) as u8;
            dst[di + 1] = ((acc[1] * 0.25) * af).clamp(0.0, 255.0) as u8;
            dst[di + 2] = ((acc[2] * 0.25) * af).clamp(0.0, 255.0) as u8;
            dst[di + 3] = a as u8;
        }
    }

    canvas.blit_detail(pix.data(), pw, x, y, clip);
    SHIELD_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 32 {
            cache.remove(0);
        }
        cache.push((key, pix));
    });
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
    let count = (icons.width / 84).max(1);
    let slot = idx % count;
    art_pack::blit_region_to_canvas(canvas, icons, slot * 84, 0, 84, 84, x, y, w, h, true);
}

/// Exact `ui-icons.qoi` slot for every tradable `Good` id (`1..=14`):
/// 1=Grain(0), 2=Cattle(1), 3=Sheep(1), 4=Ale(13), 5=Wool(11), 6=Iron(4),
/// 7=Stone(3), 8=Timber(2), 9=Pikes(14), 10=Bows(15), 11=Maces(16),
/// 12=Crossbows(17), 13=Swords(18), 14=Mail(19).
pub(crate) fn trade_good_icon(good_id: usize) -> usize {
    match good_id {
        1 => 0,   // Grain (wheat sheaf)
        2 | 3 => 1, // Cattle / Sheep
        4 => 13,  // Ale (foaming tankard & oak barrel)
        5 => 11,  // Wool / Food
        6 => 4,   // Iron (dark ore & ingots)
        7 => 3,   // Stone (carved limestone blocks)
        8 => 2,   // Timber (stacked logs)
        9 => 14,  // Pikes (crossed steel pikes)
        10 => 15, // Bows (yew longbow & quiver)
        11 => 16, // Maces (crossed flanged steel war maces)
        12 => 17, // Crossbows (wooden-stock crossbow & bolts)
        13 => 18, // Swords (knightly longsword)
        14 => 19, // Mail (chainmail hauberk & knight's helm)
        _ => 6,
    }
}

/// One clickable tradable ware painted directly into `room-merchant.qoi`,
/// pairing its exact ground-level stall hitbox with its adjacent `36x36` gilded icon badge.
#[derive(Clone, Copy)]
pub(crate) struct MarketWare {
    pub good: u8,
    pub hit: (i32, i32, i32, i32), // (x, y, w, h) in 640x480 logical pixels
    pub icon: (i32, i32),          // (x, y) of 36x36 gilded badge beside the painted ware
}

pub(crate) const MARKET_ICON_SZ: i32 = 36;

/// All 12 active market stalls aligned to the exact painted caravan wares in `room-merchant.qoi`
/// (zero overlaps, unified sunlit countryside meadow caravan scene with upright weapon racks,
/// zero castle background, and keeping the bottom-right OK button completely clear).
pub(crate) const MARKET_WARES: [MarketWare; 12] = [
    // Left side (Provisions & Materials): Cattle, Ale, Grain, Timber, Iron, Stone
    MarketWare { good: 2,  hit: (16, 130, 148, 90),  icon: (20, 182) },  // Cattle (tethered cows on meadow)
    MarketWare { good: 4,  hit: (112, 176, 148, 78), icon: (224, 218) }, // Ale (bound wooden barrels on skids)
    MarketWare { good: 1,  hit: (4, 224, 152, 92),   icon: (120, 248) }, // Grain (wheat sheaves & burlap sacks)
    MarketWare { good: 8,  hit: (136, 254, 174, 88), icon: (272, 304) }, // Timber (stacked felled brown logs)
    MarketWare { good: 6,  hit: (12, 326, 184, 142), icon: (16, 432) },  // Iron (crate, ore heap & dark ingots)
    MarketWare { good: 7,  hit: (198, 352, 134, 112), icon: (296, 426) }, // Stone (stacked hewn limestone blocks)
    // Right side (Armorer's upright wooden weapon racks & armor stand): Pikes, Bows, Maces, Crossbows, Swords, Mail
    MarketWare { good: 9,  hit: (442, 110, 108, 114), icon: (444, 182) }, // Pikes (upright oak pike rack)
    MarketWare { good: 10, hit: (552, 112, 84, 130),  icon: (592, 114) }, // Bows (upright longbow & quiver rack)
    MarketWare { good: 11, hit: (362, 214, 142, 98),  icon: (364, 216) }, // Maces (upright hanging war-mace rack)
    MarketWare { good: 12, hit: (510, 236, 124, 132), icon: (594, 332) }, // Crossbows (upright crossbow rack)
    MarketWare { good: 13, hit: (400, 304, 174, 130), icon: (536, 376) }, // Swords (upright longsword rack)
    MarketWare { good: 14, hit: (338, 254, 68, 196),  icon: (346, 412) }, // Mail (chainmail & helm armor stand)
];

/// Hover price plaque position for a good on the standalone painted market square.
pub(crate) fn market_plaque_xy(good_id: usize, plaque_w: i32, plaque_h: i32) -> Option<(i32, i32)> {
    let w = MARKET_WARES.iter().find(|w| usize::from(w.good) == good_id)?;
    let (ix, iy) = w.icon;
    // Place hover price plaque cleanly above the icon badge (or below if near top) and clamp inside 640x480
    let px = (ix + MARKET_ICON_SZ / 2 - plaque_w / 2).clamp(8, 632 - plaque_w);
    let py = if iy >= plaque_h + 16 { iy - plaque_h - 6 } else { iy + MARKET_ICON_SZ + 6 };
    Some((px, py.clamp(8, 444 - plaque_h)))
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
    campaign_minimap_sized(
        canvas,
        map,
        at,
        l2_view::chrome::MINIMAP_DIM as usize,
        selected,
        county_rgb,
    );
}

/// Rich 3x painted cartography minimap rendered at any logical square `dest_side` (e.g. 128 or 192).
pub(crate) fn campaign_minimap_sized(
    canvas: &mut Canvas,
    map: &l2_view::chrome::Minimap,
    at: (i32, i32),
    dest_side: usize,
    selected: u8,
    county_rgb: impl Fn(u8) -> [u8; 3],
) {
    if !canvas.has_detail() || dest_side == 0 {
        return;
    }
    let side = l2_view::chrome::MINIMAP_DIM as usize;
    let pw = dest_side * SCALE;
    let ph = dest_side * SCALE;
    let mut palette_rgb = [[124u8, 114, 92]; 256];
    for id in 1..256usize {
        palette_rgb[id] = county_rgb(id as u8);
    }
    // Fast FNV digest over counties + shades (16 KB, <15us) to detect map switches or fog changes
    let mut map_hash: u64 = 0xcbf2_9ce4_8422_2325;
    for chunk in map.counties.chunks_exact(8) {
        let v = u64::from_ne_bytes(chunk.try_into().unwrap());
        map_hash = (map_hash ^ v).wrapping_mul(0x100_0000_01b3);
    }
    for chunk in map.shades.chunks_exact(8) {
        let v = u64::from_ne_bytes(chunk.try_into().unwrap());
        map_hash = (map_hash ^ v).wrapping_mul(0x100_0000_01b3);
    }
    let clip = Clip::new(at.0, at.1, at.0 + dest_side as i32, at.1 + dest_side as i32);
    let hit = MINIMAP_CACHE.with(|cache| {
        let cache = cache.borrow();
        if let Some(c) = cache.as_ref() {
            if c.dest_side == dest_side
                && c.selected == selected
                && c.map_hash == map_hash
                && c.palette_rgb == palette_rgb
            {
                canvas.blit_detail_opaque(c.pix.data(), pw, at.0, at.1, clip);
                return true;
            }
        }
        false
    });
    if hit {
        frame(canvas, at.0, at.1, dest_side as i32, dest_side as i32, true);
        return;
    }

    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };
    let water_tex = art_pack::water();
    let parch_tex = art_pack::ui_parchment();
    // Precompute smooth land mask & elevation shade per 128x128 cell for anti-aliased 3x rendering
    let mut is_land_grid = vec![0.0f32; side * side];
    let mut shade_grid = vec![1.0f32; side * side];
    for i in 0..side * side {
        let c = map.counties[i];
        let sh = map.shades[i];
        if c != 0 && (l2_view::chrome::MINIMAP_SHADE_LO..=l2_view::chrome::MINIMAP_SHADE_HI).contains(&sh) {
            is_land_grid[i] = 1.0;
            shade_grid[i] = match sh {
                68 => 0.80,
                69 => 0.94,
                70 => 1.08,
                71 => 1.22,
                _ => 1.0,
            };
        }
    }
    let sample_f = |grid: &[f32], fx: f32, fy: f32| -> f32 {
        let x0 = (fx.floor() as i32).clamp(0, side as i32 - 1) as usize;
        let y0 = (fy.floor() as i32).clamp(0, side as i32 - 1) as usize;
        let x1 = (x0 + 1).min(side - 1);
        let y1 = (y0 + 1).min(side - 1);
        let u = (fx - fx.floor()).clamp(0.0, 1.0);
        let v = (fy - fy.floor()).clamp(0.0, 1.0);
        let a = grid[y0 * side + x0];
        let b = grid[y0 * side + x1];
        let c = grid[y1 * side + x0];
        let d = grid[y1 * side + x1];
        (a + (b - a) * u) * (1.0 - v) + (c + (d - c) * u) * v
    };
    let data = pix.data_mut();
    let inv = side as f32 / pw as f32;
    let cell_px = (pw / side).max(2);
    for py in 0..ph {
        let fy = (py as f32 + 0.5) * inv - 0.5;
        let cy = ((py * side) / ph).min(side - 1);
        let row = py * pw;
        for px in 0..pw {
            let fx = (px as f32 + 0.5) * inv - 0.5;
            let cx = ((px * side) / pw).min(side - 1);
            let land_cov = sample_f(&is_land_grid, fx, fy);
            let county = map.counties[cy * side + cx];
            let sh_smooth = sample_f(&shade_grid, fx, fy);
            // Smooth water color with turquoise coastal shoals & subtle sea ripples
            let wt = water_tex.sample_u8(px as i32, py as i32);
            let shoal = (land_cov * 1.8).clamp(0.0, 1.0);
            let sea_rgb = [
                (f32::from(wt[0]) * (0.68 + shoal * 0.42)).clamp(0.0, 255.0),
                (f32::from(wt[1]) * (0.86 + shoal * 0.34)).clamp(0.0, 255.0),
                (f32::from(wt[2]) * (1.06 + shoal * 0.16)).clamp(0.0, 255.0),
            ];
            let [r, g, b] = if land_cov < 0.42 || county == 0 {
                // Soft sea-foam rim right along the smooth coastline
                let foam = ((land_cov - 0.28) / 0.14).clamp(0.0, 1.0) * 0.32;
                [
                    (sea_rgb[0] * (1.0 - foam) + 230.0 * foam) as u8,
                    (sea_rgb[1] * (1.0 - foam) + 240.0 * foam) as u8,
                    (sea_rgb[2] * (1.0 - foam) + 238.0 * foam) as u8,
                ]
            } else {
                let is_selected = selected != 0 && county == selected;
                // Sub-pixel crisp county border detection (smooth 1.5 physical-px ink border!)
                let n_c = map.counties[(cy.saturating_sub(1)) * side + cx];
                let s_c = map.counties[((cy + 1).min(side - 1)) * side + cx];
                let w_c = map.counties[cy * side + cx.saturating_sub(1)];
                let e_c = map.counties[cy * side + (cx + 1).min(side - 1)];
                let local_x = px % cell_px;
                let local_y = py % cell_px;
                let edge_border = (local_y == 0 && n_c != county)
                    || (local_y == cell_px - 1 && s_c != county)
                    || (local_x == 0 && w_c != county)
                    || (local_x == cell_px - 1 && e_c != county);
                let coast_edge = land_cov < 0.56;
                if edge_border || coast_edge {
                    if is_selected {
                        [248, 214, 114]
                    } else {
                        [44, 34, 24]
                    }
                } else {
                    let base = palette_rgb[county as usize];
                    let pt = parch_tex.sample_u8(px as i32, py as i32);
                    let grain = (f32::from(pt[0]) - parch_tex.mean[0]) * 0.18;
                    let boost = if is_selected { 1.16 } else { 1.0 };
                    [
                        (f32::from(base[0]) * sh_smooth * boost + grain).clamp(0.0, 255.0) as u8,
                        (f32::from(base[1]) * sh_smooth * boost + grain).clamp(0.0, 255.0) as u8,
                        (f32::from(base[2]) * sh_smooth * boost + grain).clamp(0.0, 255.0) as u8,
                    ]
                }
            };
            let di = (row + px) * 4;
            data[di..di + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    canvas.blit_detail_opaque(pix.data(), pw, at.0, at.1, clip);
    MINIMAP_CACHE.with(|cache| {
        *cache.borrow_mut() = Some(MinimapCache { dest_side, selected, map_hash, palette_rgb, pix });
    });
    frame(canvas, at.0, at.1, dest_side as i32, dest_side as i32, true);
}

/// High-resolution aerial ("view from an airplane") campaign setup preview minimap rendered at
/// full 3x native detail (`576×576` physical px for `dest_side = 192`, `384×384` for `128`).
///
/// Renders smooth organic coastlines, turquoise coastal shallows, sunlit meadows, patchwork
/// farmland, sculpted emerald forest canopies with soft shadows, NW-lit rocky mountain ridges,
/// winding sandy country roads, miniature towns & castles, and crystal-clear county boundaries.
pub(crate) fn campaign_aerial_preview(
    canvas: &mut Canvas,
    slot_id: usize,
    slot: &l2_formats::maps::MapSlot<'_>,
    at: (i32, i32),
    dest_side: usize,
) {
    if !canvas.has_detail() {
        return;
    }
    use l2_formats::maps::{Plane, PLANE_DIM};
    use l2_kingdom::map::{self, flags};

    let pw = dest_side * SCALE;
    let ph = dest_side * SCALE;
    let clip = Clip::new(at.0, at.1, at.0 + dest_side as i32, at.1 + dest_side as i32);

    let hit = AERIAL_PREVIEW_CACHE.with(|cache| {
        let cache = cache.borrow();
        if let Some(c) = cache.iter().find(|c| c.slot_id == slot_id && c.dest_side == dest_side) {
            canvas.blit_detail_opaque(c.pix.data(), pw, at.0, at.1, clip);
            return true;
        }
        false
    });
    if hit {
        frame(canvas, at.0, at.1, dest_side as i32, dest_side as i32, true);
        return;
    }

    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };
    let n = PLANE_DIM; // 64
    let n2 = n * n;
    let mut county_g = vec![0u8; n2];
    let mut land_g = vec![0.0f32; n2];
    let mut forest_g = vec![0.0f32; n2];
    let mut mtn_g = vec![0.0f32; n2];
    let mut farm_g = vec![0.0f32; n2];
    let mut road_g = vec![0.0f32; n2];
    let mut elev_g = vec![0.0f32; n2];
    let mut towns: Vec<(f32, f32)> = Vec::new();
    let mut castles: Vec<(f32, f32)> = Vec::new();

    for y in 0..n {
        for x in 0..n {
            let i = y * n + x;
            let c = slot.at(Plane::County, x, y);
            let f = slot.at(Plane::Flags, x, y);
            let bank = slot.at(Plane::GfxBank, x, y);
            let water = c == 0 || (f & flags::NO_COUNTY) != 0;
            if water {
                elev_g[i] = -0.35;
                continue;
            }
            county_g[i] = c;
            land_g[i] = 1.0;
            if (f & flags::ROAD) != 0 {
                road_g[i] = 1.0;
            }
            if (f & flags::FARMLAND) != 0 {
                farm_g[i] = 1.0;
                elev_g[i] = 0.08;
            } else if (f & flags::CASTLE) != 0 {
                // In Lords II map planes, `flags::CASTLE` (0x40) marks county town blocks.
                let is_nw = (x == 0 || (slot.at(Plane::Flags, x - 1, y) & flags::CASTLE) == 0)
                    && (y == 0 || (slot.at(Plane::Flags, x, y - 1) & flags::CASTLE) == 0);
                if is_nw {
                    towns.push((x as f32 + 0.5, y as f32 + 0.5));
                }
                elev_g[i] = 0.14;
            } else if (f & flags::SETTLEMENT) != 0 {
                let bank_sel = bank & map::BANK_SELECTOR;
                if bank_sel == 0x10 || bank_sel == 0x00 {
                    let is_nw = (x == 0 || (slot.at(Plane::Flags, x - 1, y) & flags::SETTLEMENT) == 0)
                        && (y == 0 || (slot.at(Plane::Flags, x, y - 1) & flags::SETTLEMENT) == 0);
                    if is_nw {
                        castles.push((x as f32 + 0.5, y as f32 + 0.5));
                    }
                }
                elev_g[i] = 0.15;
            } else if (f & flags::ROUGH) != 0 {
                if (bank & map::BANK_SELECTOR) == map::BANK_MOUNTAIN {
                    mtn_g[i] = 1.0;
                    elev_g[i] = 1.0;
                } else {
                    forest_g[i] = 1.0;
                    elev_g[i] = 0.34;
                }
            } else {
                elev_g[i] = 0.12;
            }
        }
    }

    // Gentle elevation blur for smooth aerial hillshade relief
    let mut elev_s = vec![0.0f32; n2];
    for y in 0..n {
        for x in 0..n {
            let mut sum = 0.0f32;
            let mut wt = 0.0f32;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let nx = (x as i32 + dx).clamp(0, n as i32 - 1) as usize;
                    let ny = (y as i32 + dy).clamp(0, n as i32 - 1) as usize;
                    let w = if dx == 0 && dy == 0 { 4.0 } else if dx == 0 || dy == 0 { 2.0 } else { 1.0 };
                    sum += elev_g[ny * n + nx] * w;
                    wt += w;
                }
            }
            elev_s[y * n + x] = sum / wt;
        }
    }

    #[inline]
    fn sample_f(grid: &[f32], n: usize, fx: f32, fy: f32) -> f32 {
        let fx = fx.clamp(0.0, (n - 1) as f32);
        let fy = fy.clamp(0.0, (n - 1) as f32);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(n - 1);
        let y1 = (y0 + 1).min(n - 1);
        let u = fx - x0 as f32;
        let v = fy - y0 as f32;
        let su = u * u * (3.0 - 2.0 * u);
        let sv = v * v * (3.0 - 2.0 * v);
        let a = grid[y0 * n + x0];
        let b = grid[y0 * n + x1];
        let c = grid[y1 * n + x0];
        let d = grid[y1 * n + x1];
        (a + (b - a) * su) * (1.0 - sv) + (c + (d - c) * su) * sv
    }

    #[inline]
    fn hash_n(x: i32, y: i32) -> f32 {
        let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
        h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
        h ^= h >> 15;
        (h & 0xFFFF) as f32 * (1.0 / 65535.0)
    }

    #[inline]
    fn vnoise(x: f32, y: f32) -> f32 {
        let ix = x.floor() as i32;
        let iy = y.floor() as i32;
        let fx = x - ix as f32;
        let fy = y - iy as f32;
        let ux = fx * fx * (3.0 - 2.0 * fx);
        let uy = fy * fy * (3.0 - 2.0 * fy);
        let a = hash_n(ix, iy);
        let b = hash_n(ix + 1, iy);
        let c = hash_n(ix, iy + 1);
        let d = hash_n(ix + 1, iy + 1);
        (a + (b - a) * ux) * (1.0 - uy) + (c + (d - c) * ux) * uy
    }

    // Subtle pastoral county tints so each province is effortlessly distinct while looking like real countryside
    const COUNTY_TINTS: [[f32; 3]; 6] = [
        [1.00, 1.03, 0.92], // lush sunlit meadow green
        [1.10, 1.00, 0.86], // warm golden-harvest countryside
        [0.92, 1.04, 0.98], // cool emerald highland
        [1.06, 0.95, 0.88], // warm russet heath
        [0.95, 1.00, 0.90], // rich olive vale
        [1.04, 1.04, 0.94], // sunlit clover plain
    ];

    let water_tex = art_pack::water();
    let grass_tex = art_pack::grass();
    let canopy_tex = art_pack::canopy();
    let rock_tex = art_pack::rock();
    let wheat_tex = art_pack::wheat();
    let earth_tex = art_pack::earth();

    // First compute smoothly warped county ID per physical pixel so borders curve organically!
    let inv = n as f32 / pw as f32;
    let mut pix_county = vec![0u8; pw * ph];
    let mut pix_land = vec![0.0f32; pw * ph];
    let mut pix_wx = vec![0.0f32; pw * ph];
    let mut pix_wy = vec![0.0f32; pw * ph];

    for py in 0..ph {
        let fy0 = (py as f32 + 0.5) * inv - 0.5;
        let row = py * pw;
        for px in 0..pw {
            let fx0 = (px as f32 + 0.5) * inv - 0.5;
            // Subtle organic fractal domain warp (0.28 tile amplitude) eliminates blocky 64x64 edges
            let wx = (vnoise(fx0 * 0.85 + 3.1, fy0 * 0.85 + 7.4) - 0.5) * 0.34
                + (vnoise(fx0 * 2.1 + 11.7, fy0 * 2.1 + 2.3) - 0.5) * 0.14;
            let wy = (vnoise(fx0 * 0.85 + 17.9, fy0 * 0.85 + 5.2) - 0.5) * 0.34
                + (vnoise(fx0 * 2.1 + 4.8, fy0 * 2.1 + 19.1) - 0.5) * 0.14;
            let fx = (fx0 + wx).clamp(0.0, (n - 1) as f32);
            let fy = (fy0 + wy).clamp(0.0, (n - 1) as f32);
            let land = sample_f(&land_g, n, fx, fy);
            pix_land[row + px] = land;
            pix_wx[row + px] = fx;
            pix_wy[row + px] = fy;
            if land >= 0.48 {
                let cx = (fx.round() as i32).clamp(0, n as i32 - 1) as usize;
                let cy = (fy.round() as i32).clamp(0, n as i32 - 1) as usize;
                let mut c = county_g[cy * n + cx];
                if c == 0 {
                    // Nearest non-zero county in 3x3 when warped right onto shoreline
                    'find_c: for dy in -1i32..=1 {
                        for dx in -1i32..=1 {
                            let nx = (cx as i32 + dx).clamp(0, n as i32 - 1) as usize;
                            let ny = (cy as i32 + dy).clamp(0, n as i32 - 1) as usize;
                            if county_g[ny * n + nx] != 0 {
                                c = county_g[ny * n + nx];
                                break 'find_c;
                            }
                        }
                    }
                }
                pix_county[row + px] = c;
            }
        }
    }

    let data = pix.data_mut();
    for py in 0..ph {
        let row = py * pw;
        for px in 0..pw {
            let idx = row + px;
            let land = pix_land[idx];
            let county = pix_county[idx];
            let fx = pix_wx[idx];
            let fy = pix_wy[idx];

            let rgb = if land < 0.48 || county == 0 {
                // Deep sunlit ocean with luminous turquoise coastal shoals & lapping surf foam
                let wt = water_tex.sample_u8(px as i32, py as i32);
                let wave = (vnoise(fx * 1.4, fy * 1.4) - 0.5) * 14.0;
                let shoal = ((land - 0.08) / 0.40).clamp(0.0, 1.0);
                let deep_r = f32::from(wt[0]) * 0.56 + 10.0;
                let deep_g = f32::from(wt[1]) * 0.78 + 18.0;
                let deep_b = f32::from(wt[2]) * 1.06 + 22.0;
                let mut r = deep_r * (1.0 - shoal * 0.55) + 74.0 * (shoal * 0.55) + wave * 0.4;
                let mut g = deep_g * (1.0 - shoal * 0.45) + 158.0 * (shoal * 0.45) + wave * 0.6;
                let mut b = deep_b * (1.0 - shoal * 0.30) + 168.0 * (shoal * 0.30) + wave * 0.5;
                // Gentle sea-foam rim right against coastline
                let foam = ((land - 0.38) / 0.10).clamp(0.0, 1.0) * 0.46;
                r = r * (1.0 - foam) + 236.0 * foam;
                g = g * (1.0 - foam) + 244.0 * foam;
                b = b * (1.0 - foam) + 240.0 * foam;
                [r.clamp(0.0, 255.0) as u8, g.clamp(0.0, 255.0) as u8, b.clamp(0.0, 255.0) as u8]
            } else {
                // Aerial countryside terrain sampled at crisp high resolution!
                let gt = grass_tex.sample_u8(px as i32, py as i32);
                let tint = COUNTY_TINTS[(county as usize) % COUNTY_TINTS.len()];
                let dapple = 0.93 + 0.14 * vnoise(fx * 0.42 + 9.0, fy * 0.42 + 4.0);
                let mut r = f32::from(gt[0]) * tint[0] * dapple;
                let mut g = f32::from(gt[1]) * tint[1] * dapple;
                let mut b = f32::from(gt[2]) * tint[2] * dapple;

                // Golden sandy beach apron along shoreline
                let beach = ((0.62 - land) / 0.14).clamp(0.0, 1.0);
                if beach > 0.01 {
                    let et = earth_tex.sample_u8(px as i32, py as i32);
                    let br = f32::from(et[0]) * 1.18 + 38.0;
                    let bg = f32::from(et[1]) * 1.12 + 30.0;
                    let bb = f32::from(et[2]) * 0.96 + 18.0;
                    let k = beach * 0.72;
                    r = r * (1.0 - k) + br * k;
                    g = g * (1.0 - k) + bg * k;
                    b = b * (1.0 - k) + bb * k;
                }

                // Patchwork farmland fields (subtle aerial golden wheat & lush pasture plots!)
                let farm = sample_f(&farm_g, n, fx, fy);
                if farm > 0.25 {
                    let wt = wheat_tex.sample_u8(px as i32, py as i32);
                    let plot_sel = ((fx.floor() as i32 * 3 + fy.floor() as i32 * 5) & 3) as usize;
                    let k = ((farm - 0.25) / 0.55).clamp(0.0, 1.0) * 0.52;
                    let (fr, fg, fb) = match plot_sel {
                        0 => (f32::from(wt[0]) * 1.05, f32::from(wt[1]) * 1.00, f32::from(wt[2]) * 0.78),
                        1 => (f32::from(gt[0]) * 0.86, f32::from(gt[1]) * 1.10, f32::from(gt[2]) * 0.74),
                        2 => (f32::from(wt[0]) * 0.92, f32::from(wt[1]) * 0.98, f32::from(wt[2]) * 0.72),
                        _ => (f32::from(gt[0]) * 0.98, f32::from(gt[1]) * 1.02, f32::from(gt[2]) * 0.78),
                    };
                    r = r * (1.0 - k) + fr * k;
                    g = g * (1.0 - k) + fg * k;
                    b = b * (1.0 - k) + fb * k;
                }

                // Winding sandy-ochre dirt roads visible from the air
                let road = sample_f(&road_g, n, fx, fy);
                if road > 0.34 {
                    let k = ((road - 0.34) / 0.36).clamp(0.0, 1.0) * 0.65;
                    r = r * (1.0 - k) + 188.0 * k;
                    g = g * (1.0 - k) + 158.0 * k;
                    b = b * (1.0 - k) + 112.0 * k;
                }

                // Sculpted emerald forest canopies with SE cast shadow!
                let forest_nw = sample_f(&forest_g, n, fx - 0.28, fy - 0.28);
                let forest = sample_f(&forest_g, n, fx, fy);
                if forest_nw > 0.30 && forest < 0.45 {
                    let sh = ((forest_nw - 0.30) * 0.55).clamp(0.0, 0.30);
                    r *= 1.0 - sh;
                    g *= 1.0 - sh;
                    b *= 1.0 - sh;
                }
                if forest > 0.24 {
                    let ct = canopy_tex.sample_u8(px as i32, py as i32);
                    let crown = 0.84 + 0.32 * vnoise(fx * 3.4, fy * 3.4);
                    let k = ((forest - 0.24) / 0.42).clamp(0.0, 1.0) * 0.86;
                    let fr = f32::from(ct[0]) * 0.72 * crown;
                    let fg = f32::from(ct[1]) * 0.84 * crown;
                    let fb = f32::from(ct[2]) * 0.68 * crown;
                    r = r * (1.0 - k) + fr * k;
                    g = g * (1.0 - k) + fg * k;
                    b = b * (1.0 - k) + fb * k;
                }

                // Rugged sunlit limestone mountain ridges with NW directional hillshading
                let mtn = sample_f(&mtn_g, n, fx, fy);
                if mtn > 0.20 {
                    let rt = rock_tex.sample_u8(px as i32, py as i32);
                    let ridge_nw = sample_f(&elev_s, n, fx - 0.35, fy - 0.35);
                    let ridge_se = sample_f(&elev_s, n, fx + 0.35, fy + 0.35);
                    let shade = (1.0 + (ridge_se - ridge_nw) * 1.45).clamp(0.62, 1.38);
                    let peak = ((mtn - 0.62) / 0.38).clamp(0.0, 1.0);
                    let k = ((mtn - 0.20) / 0.42).clamp(0.0, 1.0) * 0.92;
                    let mr = (f32::from(rt[0]) * 1.02 * shade + peak * 46.0).clamp(0.0, 245.0);
                    let mg = (f32::from(rt[1]) * 0.99 * shade + peak * 44.0).clamp(0.0, 242.0);
                    let mb = (f32::from(rt[2]) * 0.94 * shade + peak * 40.0).clamp(0.0, 236.0);
                    r = r * (1.0 - k) + mr * k;
                    g = g * (1.0 - k) + mg * k;
                    b = b * (1.0 - k) + mb * k;
                }

                // Subtle overall terrain hillshade relief across meadows
                let e_nw = sample_f(&elev_s, n, fx - 0.5, fy - 0.5);
                let e_se = sample_f(&elev_s, n, fx + 0.5, fy + 0.5);
                let hill = (1.0 + (e_se - e_nw) * 0.55).clamp(0.84, 1.18);
                r *= hill;
                g *= hill;
                b *= hill;

                // Crystal-clear county boundary lines & coastline ink outline!
                let mut diff_1 = false;
                let mut diff_2 = false;
                let mut sea_edge = false;
                for &(dx, dy) in &[(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let nx = (px as i32 + dx).clamp(0, pw as i32 - 1) as usize;
                    let ny = (py as i32 + dy).clamp(0, ph as i32 - 1) as usize;
                    let nc = pix_county[ny * pw + nx];
                    if nc == 0 {
                        sea_edge = true;
                    } else if nc != county {
                        diff_1 = true;
                    }
                }
                if !diff_1 {
                    for &(dx, dy) in &[(-2i32, 0i32), (2, 0), (0, -2), (0, 2), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                        let nx = (px as i32 + dx).clamp(0, pw as i32 - 1) as usize;
                        let ny = (py as i32 + dy).clamp(0, ph as i32 - 1) as usize;
                        let nc = pix_county[ny * pw + nx];
                        if nc != 0 && nc != county {
                            diff_2 = true;
                            break;
                        }
                    }
                }
                if diff_1 {
                    // Deep crisp charcoal-sepia county boundary line
                    r = r * 0.16 + 26.0 * 0.84;
                    g = g * 0.16 + 20.0 * 0.84;
                    b = b * 0.16 + 14.0 * 0.84;
                } else if diff_2 {
                    // Subtle warm golden-parchment inner highlight right beside county borders so they POP!
                    r = r * 0.62 + 236.0 * 0.38;
                    g = g * 0.62 + 212.0 * 0.38;
                    b = b * 0.62 + 150.0 * 0.38;
                } else if sea_edge {
                    // Subtle dark coastal rim
                    r = r * 0.52 + 44.0 * 0.48;
                    g = g * 0.52 + 38.0 * 0.48;
                    b = b * 0.52 + 28.0 * 0.48;
                }

                [r.clamp(0.0, 255.0) as u8, g.clamp(0.0, 255.0) as u8, b.clamp(0.0, 255.0) as u8]
            };

            let di = idx * 4;
            data[di..di + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }

    // Stamp tiny aerial towns (warm terracotta village clusters) & stone castles (crisp square keeps)
    let scale_px = pw as f32 / n as f32;
    let stamp_dot = |buf: &mut [u8], cx: f32, cy: f32, rad: i32, rgb: [u8; 3], outline: [u8; 3]| {
        let ix = cx.round() as i32;
        let iy = cy.round() as i32;
        for dy in -rad - 1..=rad + 1 {
            let py = iy + dy;
            if py < 0 || py >= ph as i32 { continue; }
            for dx in -rad - 1..=rad + 1 {
                let px = ix + dx;
                if px < 0 || px >= pw as i32 { continue; }
                let d = dx.abs().max(dy.abs());
                let col = if d <= rad { rgb } else { outline };
                let di = (py as usize * pw + px as usize) * 4;
                buf[di..di + 4].copy_from_slice(&[col[0], col[1], col[2], 255]);
            }
        }
    };
    for &(tx, ty) in &towns {
        let px = (tx + 0.5) * scale_px;
        let py = (ty + 0.5) * scale_px;
        let r = if dest_side >= 160 { 2 } else { 1 };
        // Tiny village cluster of warm tiled roofs
        stamp_dot(data, px - r as f32, py, r, [196, 128, 72], [58, 38, 22]);
        stamp_dot(data, px + r as f32, py + 1.0, r, [212, 152, 86], [58, 38, 22]);
    }
    for &(cx, cy) in &castles {
        let px = (cx + 0.5) * scale_px;
        let py = (cy + 0.5) * scale_px;
        let r = if dest_side >= 160 { 2 } else { 1 };
        stamp_dot(data, px, py, r, [214, 210, 198], [46, 42, 38]);
    }

    canvas.blit_detail_opaque(pix.data(), pw, at.0, at.1, clip);
    AERIAL_PREVIEW_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 16 {
            cache.remove(0);
        }
        cache.push(AerialPreviewCache { slot_id, dest_side, pix });
    });
    frame(canvas, at.0, at.1, dest_side as i32, dest_side as i32, true);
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

/// High-resolution native 3x tactical battlefield overview minimap (480x480 physical pixels,
/// smooth bilinear terrain contours, shaded relief, crisp architecture, anti-aliased unit markers).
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
    let side = (DIM * 2) as usize; // 160 logical px -> 480x480 physical px
    let pw = side * SCALE;
    let ph = side * SCALE;
    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };
    let grass = art_pack::grass();
    let water = art_pack::water();

    // Build continuous scalar terrain channels on the 80x80 grid for smooth 480x480 interpolation
    let mut water_g = vec![0.0f32; DIM * DIM];
    let mut wood_g = vec![0.0f32; DIM * DIM];
    let mut rock_g = vec![0.0f32; DIM * DIM];
    let mut elev_g = vec![0.0f32; DIM * DIM];
    let mut struct_g = vec![0u8; DIM * DIM]; // 1=bridge, 2=wall, 3=keep, 4=courtyard/road
    for cy in 0..DIM {
        for cx in 0..DIM {
            let cell = live.runner.field.at(cx, cy);
            let idx = cy * DIM + cx;
            if cell.terrain == id::WATER || (cell.surface == 1 && cell.impassable()) {
                water_g[idx] = 1.0;
            } else if cell.terrain == id::WOODLAND {
                wood_g[idx] = 1.0;
            } else if cell.terrain == id::ROCKS || cell.terrain == id::OBSTACLE {
                rock_g[idx] = 1.0;
                elev_g[idx] = 1.0;
            }
            if matches!(cell.terrain, id::BRIDGE_NEAR | id::BRIDGE_SPAN | id::BRIDGE_FAR) {
                struct_g[idx] = 1;
                water_g[idx] = 0.0;
            } else if cell.elevation >= 4 {
                struct_g[idx] = 3;
                elev_g[idx] = 2.0;
            } else if cell.elevation >= 2 || (cell.impassable() && cell.surface >= 2) {
                struct_g[idx] = 2;
                elev_g[idx] = 1.4;
            } else if cell.elevation == 1 || (0xe6..=0xf8).contains(&cell.gfx) {
                struct_g[idx] = 4;
            }
        }
    }

    let bilerp = |grid: &[f32], fx: f32, fy: f32| -> f32 {
        let x0 = (fx.floor() as i32).clamp(0, DIM as i32 - 1) as usize;
        let y0 = (fy.floor() as i32).clamp(0, DIM as i32 - 1) as usize;
        let x1 = (x0 + 1).min(DIM - 1);
        let y1 = (y0 + 1).min(DIM - 1);
        let u = (fx - fx.floor()).clamp(0.0, 1.0);
        let v = (fy - fy.floor()).clamp(0.0, 1.0);
        let a = grid[y0 * DIM + x0];
        let b = grid[y0 * DIM + x1];
        let c = grid[y1 * DIM + x0];
        let d = grid[y1 * DIM + x1];
        (a + (b - a) * u) * (1.0 - v) + (c + (d - c) * u) * v
    };

    let data = pix.data_mut();
    let inv = DIM as f32 / pw as f32;
    for py in 0..ph {
        let fy = (py as f32 + 0.5) * inv - 0.5;
        let cy = ((py * DIM) / ph).min(DIM - 1);
        let row = py * pw;
        for px in 0..pw {
            let fx = (px as f32 + 0.5) * inv - 0.5;
            let cx = ((px * DIM) / pw).min(DIM - 1);
            let w_val = bilerp(&water_g, fx, fy);
            let wd_val = bilerp(&wood_g, fx, fy);
            let rk_val = bilerp(&rock_g, fx, fy);
            let el_dx = bilerp(&elev_g, fx + 0.4, fy) - bilerp(&elev_g, fx - 0.4, fy);
            let el_dy = bilerp(&elev_g, fx, fy + 0.4) - bilerp(&elev_g, fx, fy - 0.4);
            let relief = (-el_dx * 22.0 - el_dy * 26.0).clamp(-34.0, 34.0);

            // Base smooth meadow with subtle high-res grass texture (zero blocky tiles!)
            let gt = grass.sample_u8(px as i32, py as i32);
            let gd = (f32::from(gt[1]) - grass.mean[1]) * 0.25;
            let mut r = 84.0 + gd * 0.7 + relief * 0.8;
            let mut g = 128.0 + gd + relief * 0.9;
            let mut b = 52.0 + gd * 0.5 + relief * 0.5;

            // Smooth shaded woodland canopy clumps
            if wd_val > 0.08 {
                let k = ((wd_val - 0.08) / 0.52).clamp(0.0, 1.0);
                let canopy_bump = ((px as f32 * 0.28).sin() * (py as f32 * 0.28).cos()) * 12.0;
                r = r * (1.0 - k) + (38.0 + canopy_bump * 0.6) * k;
                g = g * (1.0 - k) + (78.0 + canopy_bump) * k;
                b = b * (1.0 - k) + (36.0 + canopy_bump * 0.4) * k;
            }

            // Smooth sculpted rocky hills & ridges
            if rk_val > 0.10 {
                let k = ((rk_val - 0.10) / 0.45).clamp(0.0, 1.0);
                r = r * (1.0 - k) + (136.0 + relief) * k;
                g = g * (1.0 - k) + (126.0 + relief * 0.9) * k;
                b = b * (1.0 - k) + (104.0 + relief * 0.7) * k;
            }

            // Smooth winding blue river with sandy shore edge
            if w_val > 0.14 {
                let bank = (1.0 - ((w_val - 0.34).abs() / 0.22).min(1.0)) * 0.75;
                r = r * (1.0 - bank) + 178.0 * bank;
                g = g * (1.0 - bank) + 156.0 * bank;
                b = b * (1.0 - bank) + 112.0 * bank;
                if w_val > 0.42 {
                    let wk = ((w_val - 0.42) / 0.24).clamp(0.0, 1.0);
                    let wt = water.sample_u8(px as i32, py as i32);
                    let wr = f32::from(wt[0]) * 0.55 + 22.0;
                    let wg = f32::from(wt[1]) * 0.78 + 30.0;
                    let wb = f32::from(wt[2]) * 0.95 + 42.0;
                    r = r * (1.0 - wk) + wr * wk;
                    g = g * (1.0 - wk) + wg * wk;
                    b = b * (1.0 - wk) + wb * wk;
                }
            }

            // Crisp architectural roads, bridges, fortress walls & keeps
            match struct_g[cy * DIM + cx] {
                4 => {
                    r = r * 0.40 + 178.0 * 0.60;
                    g = g * 0.40 + 152.0 * 0.60;
                    b = b * 0.40 + 106.0 * 0.60;
                }
                1 => {
                    r = 186.0;
                    g = 148.0;
                    b = 94.0;
                }
                2 => {
                    r = 188.0 + relief * 0.5;
                    g = 180.0 + relief * 0.5;
                    b = 158.0 + relief * 0.4;
                }
                3 => {
                    r = 228.0 + relief * 0.4;
                    g = 204.0 + relief * 0.4;
                    b = 148.0 + relief * 0.3;
                }
                _ => {}
            }

            let di = (row + px) * 4;
            data[di..di + 4].copy_from_slice(&[
                r.clamp(0.0, 255.0) as u8,
                g.clamp(0.0, 255.0) as u8,
                b.clamp(0.0, 255.0) as u8,
                255,
            ]);
        }
    }

    // Paint living fighters as crisp anti-aliased circular tactical pips with dark rims!
    let mut paint = Paint { anti_alias: true, ..Paint::default() };
    let cell_px = pw as f32 / DIM as f32;
    for i in 0..live.runner.fighters.len() {
        if !live.runner.is_alive(i) {
            continue;
        }
        let f = &live.runner.fighters[i];
        let cx = ((f.x as f32 + 0.5) * cell_px).clamp(4.0, pw as f32 - 4.0);
        let cy = ((f.y as f32 + 0.5) * cell_px).clamp(4.0, ph as f32 - 4.0);
        let [cr, cg, cb] = if f.side == l2_sim::SIDE_A {
            [250, 214, 72]
        } else {
            [236, 68, 56]
        };
        if let Some(outer) = PathBuilder::from_circle(cx, cy, 4.6) {
            paint.set_color_rgba8(20, 16, 12, 225);
            pix.fill_path(&outer, &paint, FillRule::Winding, Transform::identity(), None);
        }
        if let Some(inner) = PathBuilder::from_circle(cx, cy, 3.2) {
            paint.set_color_rgba8(cr, cg, cb, 255);
            pix.fill_path(&inner, &paint, FillRule::Winding, Transform::identity(), None);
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
        // Skirmish battle ratings realm shields (SHIELD_FRAME0 = 8 -> frames 8..=13)
        8..=13 => {
            mini_shield(canvas, x, y + 4, 28, 32, frame - 8);
            true
        }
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

/// Paint a photorealistic 3x gilded medallion for a **Barren / Unworked Dried Dirt** field.
fn barren_field_medallion(canvas: &mut Canvas, x: i32, y: i32, size: i32) {
    let src = art_pack::icon_field_barren();
    art_pack::blit_region_to_canvas(canvas, src, 0, 0, src.width, src.height, x, y, size, size, true);
    frame(canvas, x, y, size, size, true);
}

/// Paint a photorealistic 3x gilded medallion for **Reclaim Field**
/// (wooden hand-plow & iron spade turning cracked barren earth into lush green sprouts).
fn reclaim_field_medallion(canvas: &mut Canvas, x: i32, y: i32, size: i32) {
    let src = art_pack::icon_field_reclaim();
    art_pack::blit_region_to_canvas(canvas, src, 0, 0, src.width, src.height, x, y, size, size, true);
    frame(canvas, x, y, size, size, true);
}

/// Draw a crisp clickable **Materials Needed / Upgrade Pending** badge floating over a castle
/// waiting for stone/wood before construction begins. Clicking it prompts to cancel the upgrade.
pub(crate) fn castle_materials_badge(
    canvas: &mut Canvas,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    needs_materials: bool,
) {
    if !canvas.has_detail() {
        return;
    }
    let surface = if needs_materials { Surface::DarkOak } else { Surface::Bronze };
    panel(canvas, x, y, w, h, surface, Border::Gold);
    let inner = (w.min(h) - 6).max(8);
    // Crisp stone-masonry icon (index 3) inside the badge
    icon_badge(canvas, x + (w - inner) / 2, y + (h - inner) / 2, inner, inner, 3);
    // Amber/gold warning dot at upper-left when materials are still short
    if needs_materials {
        let dot_w = (w / 3).clamp(7, 11);
        rule(canvas, x + 2, y + 2, dot_w, dot_w, [242, 184, 48, 255]);
        let cx = x + 2 + dot_w / 2;
        let cy = y + 2 + dot_w / 2;
        icon_lines(canvas, cx, cy, &[(0, -3, 0, 0), (0, 2, 0, 3)], [36, 20, 8]);
    }
    // Crisp crimson cancel 'X' tab at upper-right indicating the badge is clickable to cancel
    let cx_sz = (w / 3).clamp(8, 11);
    let rx = x + w - cx_sz - 1;
    let ry = y + 1;
    rule(canvas, rx, ry, cx_sz, cx_sz, [178, 38, 32, 245]);
    let mx = rx + cx_sz / 2;
    let my = ry + cx_sz / 2;
    icon_lines(
        canvas,
        mx,
        my,
        &[(-2, -2, 2, 2), (2, -2, -2, 2)],
        [255, 236, 224],
    );
}

/// Draw a clear, unmistakable **Compare Lords / Standings** button icon on the Diplomacy ("Lords") screen
/// showing three ranked vertical comparison pillars topped with a small golden crown.
pub(crate) fn compare_lords_button(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    if !canvas.has_detail() {
        return;
    }
    panel(canvas, x, y, w, h, Surface::Bronze, Border::Gold);
    // Left comparison bar-chart medallion (32x30)
    let ix = x + 6;
    let iy = y + (h - 26) / 2;
    panel(canvas, ix, iy, 28, 26, Surface::DarkOak, Border::Gold);
    // Baseline
    rule(canvas, ix + 4, iy + 21, 20, 2, [216, 182, 108, 235]);
    // 3 ranked comparison bars (silver left, tall gold center, bronze right)
    rule(canvas, ix + 5, iy + 13, 5, 8, [186, 198, 214, 245]);
    rule(canvas, ix + 11, iy + 7, 6, 14, [246, 204, 86, 255]);
    rule(canvas, ix + 18, iy + 15, 5, 6, [206, 142, 86, 245]);
    // Tiny crown chevron above tallest center bar
    icon_lines(
        canvas,
        ix + 14,
        iy + 5,
        &[(-3, 1, -2, -2), (-2, -2, 0, 0), (0, 0, 2, -2), (2, -2, 3, 1)],
        [255, 226, 118],
    );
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
    // Distinct custom medallions for Barren/Waste vs Reclaiming vs Fallow fields!
    match frame {
        // Barren / Leave Barren / Flooded / Parched (BRUSH_ABANDON = 0x00, Flooded = 33, Parched = 34)
        0x00 | 33 | 34 => {
            barren_field_medallion(canvas, x, y, 48);
            return;
        }
        // Reclaim barren field (BRUSH_RECLAIM = 0x11, plus reclaiming tile states 0x0F..=0x12 / 15..=18)
        0x0F | 0x10 | 0x11 => {
            reclaim_field_medallion(canvas, x, y, 48);
            return;
        }
        // Distinct right-click Army action medallions (Move, Disband, Split, Sortie/Leave Castle)
        0x28 | 0x29 | 0x2A | 0x2B => {
            army_action_medallion(canvas, frame, x, y, 36);
            return;
        }
        _ => {}
    }
    let idx = match frame {
        // Fallow resting plowed soil (BRUSH_FALLOW = 0x01)
        0x01 => 12,
        // Growing Wheat / Grain brush (0x02..=0x0E, BRUSH_GRAIN = 0x0D)
        0x02..=0x0E => 0,
        // Blacksmith / Forge
        0x12 => 5,
        // Pasture / Cattle brush (0x13..=0x16, BRUSH_PASTURE = 0x16)
        0x13..=0x16 => 1,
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

/// Distinct bespoke medallions for the right-click Army panel's action buttons:
/// - `0x28` (`icon::MOVE`): golden marching route arrow & pennant
/// - `0x29` (`icon::SORTIE`): castle arch gatehouse with outward golden arrow
/// - `0x2A` (`icon::DISBAND`): crimson X / broken sword dismiss emblem
/// - `0x2B` (`icon::SPLIT`): twin diverging split arrows (`<- | ->`) separating two squads
fn army_action_medallion(canvas: &mut Canvas, frame: usize, x: i32, y: i32, size: i32) {
    let surface = match frame {
        0x2A => Surface::DarkOak,
        _ => Surface::Bronze,
    };
    panel(canvas, x, y, size, size, surface, Border::Gold);
    let cx = x + size / 2;
    let cy = y + size / 2;
    match frame {
        // 0x28 MOVE: bold golden forward march arrow + small fluttering banner flag
        0x28 => {
            icon_lines(
                canvas,
                cx,
                cy,
                &[(-10, 8, 10, 8)],
                [150, 126, 84],
            );
            icon_lines(
                canvas,
                cx,
                cy,
                &[
                    (-9, 5, 8, -7),
                    (-9, 6, 8, -6),
                    (2, -8, 9, -7),
                    (9, -7, 7, 0),
                    // Vertical banner staff on left
                    (-9, 6, -9, -8),
                    (-9, -8, -2, -6),
                    (-2, -6, -9, -3),
                ],
                [252, 224, 136],
            );
        }
        // 0x29 SORTIE / LEAVE CASTLE: stone battlement arch + outward golden arrow
        0x29 => {
            icon_lines(
                canvas,
                cx,
                cy,
                &[
                    (-10, 9, -10, -7),
                    (-10, -7, -6, -7),
                    (-6, -7, -6, -4),
                    (-6, -4, -2, -4),
                    (-2, -4, -2, -7),
                    (-2, -7, 2, -7),
                    (2, -7, 2, -4),
                    (2, -4, 6, -4),
                    (6, -4, 6, -7),
                    (6, -7, 10, -7),
                    (10, -7, 10, 9),
                ],
                [204, 198, 184],
            );
            icon_lines(
                canvas,
                cx,
                cy,
                &[
                    (0, -1, 0, 11),
                    (0, 11, -5, 6),
                    (0, 11, 5, 6),
                ],
                [252, 224, 136],
            );
        }
        // 0x2A DISBAND: bold crimson X + snapped steel blade (clear destructive action!)
        0x2A => {
            icon_lines(
                canvas,
                cx,
                cy,
                &[(-9, 7, -2, 1), (3, -2, 9, -8), (-10, 3, -5, 8)],
                [188, 194, 202],
            );
            icon_lines(
                canvas,
                cx,
                cy,
                &[
                    (-8, -8, 8, 8),
                    (-8, -7, 7, 8),
                    (-7, -8, 8, 7),
                    (8, -8, -8, 8),
                    (8, -7, -7, 8),
                    (7, -8, -8, 7),
                ],
                [238, 78, 66],
            );
        }
        // 0x2B SPLIT / DIVIDE: crisp center divider + two diverging golden arrows & dual shields
        _ => {
            icon_lines(
                canvas,
                cx,
                cy,
                &[(0, -10, 0, 10)],
                [172, 146, 98],
            );
            icon_lines(
                canvas,
                cx,
                cy,
                &[
                    (-3, 2, -11, 2),
                    (-11, 2, -7, -2),
                    (-11, 2, -7, 6),
                    (3, 2, 11, 2),
                    (11, 2, 7, -2),
                    (11, 2, 7, 6),
                    // Twin unit shields above arrows
                    (-7, -9, -4, -6),
                    (-4, -6, -7, -3),
                    (-7, -3, -10, -6),
                    (-10, -6, -7, -9),
                    (7, -9, 10, -6),
                    (10, -6, 7, -3),
                    (7, -3, 4, -6),
                    (4, -6, 7, -9),
                ],
                [252, 224, 136],
            );
        }
    }
}

/// Render the realistic architectural portrait matching the exact imported castle tier (0..=4:
/// Wooden Palisade, Motte & Bailey, Stone Keep, Stone Castle, Royal Castle).
pub(crate) fn castle_portrait(canvas: &mut Canvas, level: usize, x: i32, y: i32, w: i32, h: i32) {
    if !canvas.has_detail() || w <= 4 || h <= 4 {
        return;
    }
    let src = art_pack::castle_tier(level);
    art_pack::blit_region_to_canvas(canvas, src, 0, 0, src.width, src.height, x, y, w, h, true);
    frame(canvas, x, y, w, h, true);
}

/// Resolve a battle film filename (`bat_win1..5.smk`, `cas_los1..5.smk`, `sge_win1..5.smk`, etc.)
/// into `(won, clip_idx in 0..5)`.
///
/// The canonical variant `1` for each banner prefix preserves the original themed pairing:
/// - `bat_win1` / `bat_los1` -> Clip 0 (Field Victory / Field Defeat)
/// - `cas_win1` / `cas_los1` -> Clip 1 (Castle Stormed / Assault Repulsed)
/// - `sge_win1` / `sge_los1` -> Clip 2 (Castle Held / Castle Lost)
/// Variants `2..=5` cover the full pool of 5 Victory and 5 Defeat multi-shot clips.
pub(crate) fn battle_cine_slot(file: &str) -> (bool, usize) {
    let lower = file.to_ascii_lowercase();
    let won = lower.contains("_win");
    let base = if lower.starts_with("cas_") {
        1
    } else if lower.starts_with("sge_") {
        2
    } else {
        0
    };
    let digit = lower
        .bytes()
        .find(|b| b.is_ascii_digit())
        .map_or(0usize, |b| (b - b'0').saturating_sub(1) as usize);
    (won, (base + digit) % 5)
}

#[inline(always)]
fn sample_bilerp(src: &art_pack::RawImage, cx0: f32, cy0: f32, cw: f32, ch: f32, u: f32, v: f32) -> [f32; 3] {
    let sw = src.width;
    let sh = src.height;
    let rgba = &src.rgba;
    let sx = (cx0 + u * cw).clamp(0.0, (sw - 1) as f32);
    let sy = (cy0 + v * ch).clamp(0.0, (sh - 1) as f32);
    let x0 = sx.floor() as usize;
    let y0 = sy.floor() as usize;
    let x1 = (x0 + 1).min(sw - 1);
    let y1 = (y0 + 1).min(sh - 1);
    let fx = sx - x0 as f32;
    let fy = sy - y0 as f32;
    let row0 = y0 * sw;
    let row1 = y1 * sw;
    let i00 = (row0 + x0) * 4;
    let i10 = (row0 + x1) * 4;
    let i01 = (row1 + x0) * 4;
    let i11 = (row1 + x1) * 4;
    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;
    [
        rgba[i00] as f32 * w00
            + rgba[i10] as f32 * w10
            + rgba[i01] as f32 * w01
            + rgba[i11] as f32 * w11,
        rgba[i00 + 1] as f32 * w00
            + rgba[i10 + 1] as f32 * w10
            + rgba[i01 + 1] as f32 * w01
            + rgba[i11 + 1] as f32 * w11,
        rgba[i00 + 2] as f32 * w00
            + rgba[i10 + 2] as f32 * w10
            + rgba[i01 + 2] as f32 * w01
            + rgba[i11 + 2] as f32 * w11,
    ]
}

/// Render a smooth 2-shot crossfading Ken Burns + atmospheric FX animated frame for one of the
/// 5 Victory or 5 Defeat realistic medieval battle cinematics directly into the 3x detail canvas.
fn draw_battle_cinematic(
    canvas: &mut Canvas,
    file: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    frame_idx: u16,
    total_frames: u16,
) -> bool {
    use l2_view::{detail::SCALE, Clip};
    if !canvas.has_detail() || w <= 4 || h <= 4 {
        return false;
    }
    let (won, clip_idx) = battle_cine_slot(file);
    let (src_a, src_b) = art_pack::battle_cine_shots(won, clip_idx);

    let total_f = total_frames.max(1) as f32;
    let t = (frame_idx as f32 / total_f).clamp(0.0, 1.0);

    // 2-shot timeline: Shot A plays 0.00..0.56, smooth dissolve 0.44..0.56, Shot B plays 0.44..1.00.
    const XFADE_START: f32 = 0.44;
    const XFADE_END: f32 = 0.56;
    let smoothstep = |v: f32| {
        let c = v.clamp(0.0, 1.0);
        c * c * (3.0 - 2.0 * c)
    };
    let s_a = smoothstep(t / XFADE_END);
    let s_b = smoothstep((t - XFADE_START) / (1.0 - XFADE_START));
    let mix = smoothstep((t - XFADE_START) / (XFADE_END - XFADE_START));

    // Per-clip Ken Burns crop rectangles for Shot A and Shot B: ((x0, y0, w, h) start -> end).
    type CropPair = ((f32, f32, f32, f32), (f32, f32, f32, f32));
    let (kb_a, kb_b): (CropPair, CropPair) = match (won, clip_idx) {
        // V1: Field Triumph (Oak knights -> Golden-hour banner herald & war horn)
        (true, 0) => (
            ((0.00, 0.04, 0.85, 0.85), (0.08, 0.02, 0.92, 0.92)),
            ((0.06, 0.04, 0.90, 0.90), (0.02, 0.00, 0.80, 0.80)),
        ),
        // V2: Keep Captured (Storming breach -> Planting lion banner atop stone parapet)
        (true, 1) => (
            ((0.00, 0.04, 1.00, 0.96), (0.09, 0.06, 0.82, 0.82)),
            ((0.02, 0.08, 0.94, 0.92), (0.12, 0.00, 0.80, 0.80)),
        ),
        // V3: Castle Held (Battlement oil & archers -> High overlook of retreating siege)
        (true, 2) => (
            ((0.10, 0.08, 0.80, 0.80), (0.00, 0.00, 1.00, 1.00)),
            ((0.00, 0.02, 0.96, 0.96), (0.10, 0.04, 0.82, 0.82)),
        ),
        // V4: Archers' Volley (Longbowmen loosing storm -> Cavalry riding past broken shields)
        (true, 3) => (
            ((0.00, 0.08, 0.88, 0.88), (0.12, 0.00, 0.88, 0.88)),
            ((0.00, 0.06, 0.96, 0.94), (0.10, 0.02, 0.80, 0.80)),
        ),
        // V5: Victor's March (Sunset stone bridge march -> Firelit war pavilion royal toast)
        (true, _) => (
            ((0.00, 0.04, 0.92, 0.92), (0.10, 0.02, 0.84, 0.84)),
            ((0.00, 0.02, 1.00, 0.96), (0.10, 0.05, 0.80, 0.80)),
        ),
        // D1: Field Defeat (Somber dusk survivors -> Pouring rain uphill retreat)
        (false, 0) => (
            ((0.00, 0.00, 1.00, 1.00), (0.10, 0.06, 0.80, 0.80)),
            ((0.00, 0.04, 0.92, 0.92), (0.10, 0.02, 0.82, 0.82)),
        ),
        // D2: Assault Repulsed (Ladder tilt up walls -> Shattered charred ram in muddy moat)
        (false, 1) => (
            ((0.04, 0.14, 0.86, 0.86), (0.02, 0.00, 0.90, 0.90)),
            ((0.08, 0.06, 0.84, 0.84), (0.00, 0.00, 1.00, 1.00)),
        ),
        // D3: Castle Lost (Breached burning courtyard -> Enemy marching under burning gatehouse)
        (false, 2) => (
            ((0.00, 0.02, 1.00, 0.96), (0.11, 0.05, 0.78, 0.78)),
            ((0.02, 0.06, 0.96, 0.92), (0.10, 0.02, 0.80, 0.80)),
        ),
        // D4: Broken Shield Wall (Splintered shields & fog cavalry -> Cold twilight battered retreat)
        (false, 3) => (
            ((0.00, 0.06, 0.92, 0.92), (0.10, 0.02, 0.80, 0.80)),
            ((0.00, 0.02, 1.00, 0.96), (0.09, 0.05, 0.82, 0.82)),
        ),
        // D5: Burning War Camp (Tight blazing pavilion -> Wide nightfall camp engulfed in flames)
        (false, _) => (
            ((0.02, 0.06, 0.94, 0.92), (0.10, 0.02, 0.82, 0.82)),
            ((0.10, 0.08, 0.80, 0.80), (0.00, 0.00, 1.00, 1.00)),
        ),
    };

    let lerp = |a: f32, b: f32, k: f32| a + (b - a) * k;
    let cx0_a = lerp(kb_a.0 .0, kb_a.1 .0, s_a) * src_a.width as f32;
    let cy0_a = lerp(kb_a.0 .1, kb_a.1 .1, s_a) * src_a.height as f32;
    let cw_a = lerp(kb_a.0 .2, kb_a.1 .2, s_a) * src_a.width as f32;
    let ch_a = lerp(kb_a.0 .3, kb_a.1 .3, s_a) * src_a.height as f32;

    let cx0_b = lerp(kb_b.0 .0, kb_b.1 .0, s_b) * src_b.width as f32;
    let cy0_b = lerp(kb_b.0 .1, kb_b.1 .1, s_b) * src_b.height as f32;
    let cw_b = lerp(kb_b.0 .2, kb_b.1 .2, s_b) * src_b.width as f32;
    let ch_b = lerp(kb_b.0 .3, kb_b.1 .3, s_b) * src_b.height as f32;

    let pw = (w as usize) * SCALE;
    let ph = (h as usize) * SCALE;
    let mut buf = vec![0u8; pw * ph * 4];

    // Smooth fade-in at start + gentle fade-out at end
    let fade_in = ((frame_idx as f32 + 2.0) / 14.0).clamp(0.15, 1.0);
    let fade_out = ((total_f - frame_idx as f32) / 16.0).clamp(0.25, 1.0);
    let fade = fade_in * fade_out;

    // Shot-aware fire flicker & storm lightning flash
    let ft = frame_idx as f32;
    let fire_weight = match (won, clip_idx) {
        (true, 1) => 0.35 * (1.0 - mix),
        (true, 2) => 0.85 * (1.0 - mix),
        (true, 4) => 0.85 * mix,
        (false, 2) => 1.0,
        (false, 4) => 1.15,
        _ => 0.0,
    };
    let warm = 1.0 + fire_weight * (0.042 * (ft * 0.52).sin() + 0.024 * (ft * 1.17).cos());
    // Brief cold distant lightning flash during D1 Shot B (rainy retreat)
    let lightning = if !won && clip_idx == 0 && mix > 0.5 {
        let phase = (frame_idx as usize) % 67;
        if phase == 14 || phase == 17 {
            0.22 * mix
        } else if phase == 15 {
            0.34 * mix
        } else {
            0.0
        }
    } else {
        0.0
    };

    let inv_pw = 1.0 / pw as f32;
    let inv_ph = 1.0 / ph as f32;

    for py in 0..ph {
        let v = (py as f32 + 0.5) * inv_ph;
        let vy = (v - 0.5) * 2.0;
        let vig_y = vy * vy;
        let dst_row = py * pw;

        for px in 0..pw {
            let u = (px as f32 + 0.5) * inv_pw;
            let [r, g, b] = if mix <= 0.001 {
                sample_bilerp(src_a, cx0_a, cy0_a, cw_a, ch_a, u, v)
            } else if mix >= 0.999 {
                sample_bilerp(src_b, cx0_b, cy0_b, cw_b, ch_b, u, v)
            } else {
                let ca = sample_bilerp(src_a, cx0_a, cy0_a, cw_a, ch_a, u, v);
                let cb = sample_bilerp(src_b, cx0_b, cy0_b, cw_b, ch_b, u, v);
                let inv_m = 1.0 - mix;
                [
                    ca[0] * inv_m + cb[0] * mix,
                    ca[1] * inv_m + cb[1] * mix,
                    ca[2] * inv_m + cb[2] * mix,
                ]
            };

            let vx = (u - 0.5) * 2.0;
            let vig = (1.0 - 0.22 * (vx * vx + vig_y).min(1.6)).clamp(0.62, 1.0);
            let gain = fade * vig;

            let o = (dst_row + px) * 4;
            let lr = r * gain * warm + lightning * 195.0;
            let lg = g * gain * (0.5 + 0.5 * warm) + lightning * 212.0;
            let lb = b * gain + lightning * 245.0;
            buf[o] = lr.clamp(0.0, 255.0) as u8;
            buf[o + 1] = lg.clamp(0.0, 255.0) as u8;
            buf[o + 2] = lb.clamp(0.0, 255.0) as u8;
            buf[o + 3] = 255;
        }
    }

    // Soft radial glow/smoke/ember particle stamper
    let stamp_glow = |buf: &mut [u8], fx: f32, fy: f32, rad: f32, col: [u8; 3], alpha: f32| {
        if alpha <= 0.005 {
            return;
        }
        let cx = (fx * pw as f32) as i32;
        let cy = (fy * ph as f32) as i32;
        let r_i = (rad * ph as f32).ceil() as i32;
        if r_i <= 0 {
            return;
        }
        let inv_r2 = 1.0 / (r_i as f32 * r_i as f32).max(1.0);
        let y0 = (cy - r_i).max(0);
        let y1 = (cy + r_i).min(ph as i32 - 1);
        let x0 = (cx - r_i).max(0);
        let x1 = (cx + r_i).min(pw as i32 - 1);
        for py in y0..=y1 {
            let dy = (py - cy) as f32;
            let dy2 = dy * dy;
            let row = py as usize * pw;
            for px in x0..=x1 {
                let dx = (px - cx) as f32;
                let d2 = (dx * dx + dy2) * inv_r2;
                if d2 >= 1.0 {
                    continue;
                }
                let fall = (1.0 - d2) * (1.0 - d2) * alpha * fade;
                let o = (row + px as usize) * 4;
                buf[o] = (buf[o] as f32 * (1.0 - fall) + col[0] as f32 * fall) as u8;
                buf[o + 1] = (buf[o + 1] as f32 * (1.0 - fall) + col[1] as f32 * fall) as u8;
                buf[o + 2] = (buf[o + 2] as f32 * (1.0 - fall) + col[2] as f32 * fall) as u8;
            }
        }
    };

    // Crisp anti-aliased line streak stamper for pouring rain & flying arrow volleys
    let stamp_streak = |buf: &mut [u8], x0f: f32, y0f: f32, dx_f: f32, dy_f: f32, col: [u8; 3], alpha: f32| {
        if alpha <= 0.005 {
            return;
        }
        let steps = ((dx_f.abs() * pw as f32).max(dy_f.abs() * ph as f32) as i32).clamp(4, 48);
        let a_base = alpha * fade;
        for s_i in 0..=steps {
            let k = s_i as f32 / steps as f32;
            let px = ((x0f + dx_f * k) * pw as f32) as i32;
            let py = ((y0f + dy_f * k) * ph as f32) as i32;
            if px < 1 || py < 1 || px >= pw as i32 - 1 || py >= ph as i32 - 1 {
                continue;
            }
            let taper = (1.0 - (k - 0.5).abs() * 1.6).clamp(0.15, 1.0) * a_base;
            for ox in 0..=1 {
                let o = (py as usize * pw + (px + ox) as usize) * 4;
                let a = if ox == 0 { taper } else { taper * 0.45 };
                buf[o] = (buf[o] as f32 * (1.0 - a) + col[0] as f32 * a) as u8;
                buf[o + 1] = (buf[o + 1] as f32 * (1.0 - a) + col[1] as f32 * a) as u8;
                buf[o + 2] = (buf[o + 2] as f32 * (1.0 - a) + col[2] as f32 * a) as u8;
            }
        }
    };

    let wa = 1.0 - mix;
    let wb = mix;
    match (won, clip_idx) {
        // V1: Field Triumph — sunlit golden dust motes across both shots
        (true, 0) => {
            for i in 0..24 {
                let seed = i as f32 * 1.73 + 0.3;
                let px = (seed * 0.37 + ft * 0.0024 + (ft * 0.03 + seed).sin() * 0.02).fract();
                let py = (seed * 0.61 - ft * 0.0009 + 10.0).fract() * 0.85;
                let pulse = 0.25 + 0.25 * (ft * 0.08 + seed * 3.0).sin();
                stamp_glow(&mut buf, px, py, 0.010, [255, 240, 186], pulse);
            }
        }
        // V2: Keep Captured — breach smoke & celebration embers -> parapet smoke wisps & sunlit specks
        (true, 1) => {
            if wa > 0.01 {
                for i in 0..14 {
                    let p = (i as f32 * 0.09 + ft * 0.006).fract();
                    let px = 0.50 + (i as f32 * 2.1).sin() * 0.09 + p * 0.12;
                    let py = 0.50 - p * 0.48;
                    stamp_glow(&mut buf, px, py, 0.05 + p * 0.08, [168, 164, 160], (1.0 - p) * 0.26 * wa);
                }
                for i in 0..22 {
                    let p = (i as f32 * 0.13 + ft * 0.014).fract();
                    let px = 0.20 + (i as f32 * 0.31).fract() * 0.60 + (ft * 0.06 + i as f32).sin() * 0.02;
                    let py = 0.65 - p * 0.58;
                    stamp_glow(&mut buf, px, py, 0.007, [255, 194, 88], (1.0 - p) * 0.72 * wa);
                }
            }
            if wb > 0.01 {
                for i in 0..10 {
                    let p = (i as f32 * 0.13 + ft * 0.005).fract();
                    let px = 0.12 + p * 0.24 + (p * 4.0 + i as f32).sin() * 0.02;
                    let py = 0.74 - p * 0.52;
                    stamp_glow(&mut buf, px, py, 0.045 + p * 0.07, [182, 180, 178], (1.0 - p) * 0.24 * wb);
                }
                for i in 0..18 {
                    let seed = i as f32 * 2.11 + 0.4;
                    let px = (seed * 0.43 + ft * 0.003).fract();
                    let py = (seed * 0.71 - ft * 0.0012 + 10.0).fract() * 0.78;
                    stamp_glow(&mut buf, px, py, 0.009, [255, 232, 168], 0.35 * wb);
                }
            }
        }
        // V3: Castle Held — boiling-oil steam & brazier embers -> morning valley fog & smoldering siege engines
        (true, 2) => {
            if wa > 0.01 {
                for &(bx, by) in &[(0.15f32, 0.76f32), (0.86, 0.76)] {
                    for i in 0..7 {
                        let p = (i as f32 * 0.15 + ft * 0.009).fract();
                        let px = bx + (p * 4.0 + i as f32).sin() * 0.025 + p * 0.04;
                        let py = by - p * 0.34;
                        stamp_glow(&mut buf, px, py, 0.030 + p * 0.045, [215, 206, 195], (1.0 - p) * 0.28 * wa);
                    }
                    for i in 0..8 {
                        let p = (i as f32 * 0.18 + ft * 0.017).fract();
                        let px = bx + (i as f32 * 2.3).sin() * 0.03;
                        let py = by + 0.04 - p * 0.22;
                        stamp_glow(&mut buf, px, py, 0.007, [255, 152, 52], (1.0 - p) * 0.80 * wa);
                    }
                }
            }
            if wb > 0.01 {
                for i in 0..12 {
                    let p = (i as f32 * 0.11 + ft * 0.005).fract();
                    let px = 0.22 + (i as f32 * 1.4).sin() * 0.10 + p * 0.10;
                    let py = 0.38 - p * 0.32;
                    stamp_glow(&mut buf, px, py, 0.04 + p * 0.06, [204, 202, 194], (1.0 - p) * 0.26 * wb);
                }
                for i in 0..16 {
                    let seed = i as f32 * 1.9 + 0.2;
                    let px = (seed * 0.31 + ft * 0.0018).fract();
                    let py = 0.08 + (seed * 0.53).fract() * 0.40;
                    stamp_glow(&mut buf, px, py, 0.009, [255, 236, 180], 0.32 * wb);
                }
            }
        }
        // V4: Archers' Volley — streaking arrow clouds arcing skyward -> golden sunset dust over cavalry
        (true, 3) => {
            if wa > 0.01 {
                for i in 0..26 {
                    let p = (i as f32 * 0.17 + ft * 0.028).fract();
                    let sx = 0.28 + (i as f32 * 0.23).fract() * 0.42 + p * 0.36;
                    let sy = 0.46 + (i as f32 * 0.37).fract() * 0.16 - p * 0.44;
                    stamp_streak(&mut buf, sx, sy, 0.036, -0.026, [36, 32, 28], (1.0 - p * 0.5) * 0.72 * wa);
                }
                for i in 0..14 {
                    let seed = i as f32 * 1.61;
                    let px = (seed * 0.41 + ft * 0.003).fract();
                    let py = (seed * 0.57).fract() * 0.85;
                    stamp_glow(&mut buf, px, py, 0.010, [255, 236, 182], 0.26 * wa);
                }
            }
            if wb > 0.01 {
                for i in 0..24 {
                    let seed = i as f32 * 1.83 + 0.5;
                    let px = (seed * 0.39 + ft * 0.0032).fract();
                    let py = 0.20 + (seed * 0.67 - ft * 0.001 + 10.0).fract() * 0.70;
                    stamp_glow(&mut buf, px, py, 0.011, [255, 214, 136], 0.34 * wb);
                }
            }
        }
        // V5: Victor's March — crimson sunset shimmer on river -> candle/brazier sparks in royal tent
        (true, _) => {
            if wa > 0.01 {
                for i in 0..20 {
                    let seed = i as f32 * 1.37 + 0.1;
                    let px = (seed * 0.47 + ft * 0.002).fract();
                    let py = 0.68 + (seed * 0.53).fract() * 0.28;
                    let pulse = 0.18 + 0.22 * (ft * 0.12 + seed * 4.0).sin();
                    stamp_glow(&mut buf, px, py, 0.018, [255, 168, 86], pulse * wa);
                }
            }
            if wb > 0.01 {
                for i in 0..22 {
                    let p = (i as f32 * 0.14 + ft * 0.012).fract();
                    let px = if i % 2 == 0 {
                        0.08 + (i as f32 * 1.7).sin() * 0.05
                    } else {
                        0.45 + (i as f32 * 2.3).sin() * 0.16
                    };
                    let py = 0.78 - p * 0.58;
                    stamp_glow(&mut buf, px, py, 0.007, [255, 198, 92], (1.0 - p) * 0.68 * wb);
                }
            }
        }
        // D1: Field Defeat — smoky dusk embers -> pouring rain streaks + cold distant lightning
        (false, 0) => {
            if wa > 0.01 {
                for i in 0..10 {
                    let p = (i as f32 * 0.11 + ft * 0.0055).fract();
                    let px = 0.64 + p * 0.14 + (p * 5.0 + i as f32).sin() * 0.025;
                    let py = 0.48 - p * 0.46;
                    stamp_glow(&mut buf, px, py, 0.045 + p * 0.075, [48, 42, 40], (1.0 - p) * 0.30 * wa);
                }
                for i in 0..18 {
                    let p = (i as f32 * 0.19 + ft * 0.011).fract();
                    let px = 0.58 + (i as f32 * 1.9).sin() * 0.12 + p * 0.15;
                    let py = 0.55 - p * 0.50;
                    stamp_glow(&mut buf, px, py, 0.007, [255, 168, 74], (1.0 - p) * 0.65 * wa);
                }
            }
            if wb > 0.01 {
                for i in 0..46 {
                    let seed = i as f32 * 1.29 + 0.17;
                    let p = (seed * 0.31 + ft * 0.045).fract();
                    let rx = (seed * 0.73 - p * 0.16 + 10.0).fract();
                    let ry = p * 1.05 - 0.05;
                    stamp_streak(&mut buf, rx, ry, -0.024, 0.085, [190, 206, 224], 0.36 * wb);
                }
            }
        }
        // D2: Assault Repulsed — falling wall dust & defender arrows -> driving drizzle & smoldering ram
        (false, 1) => {
            if wa > 0.01 {
                for i in 0..12 {
                    let p = (i as f32 * 0.12 + ft * 0.008).fract();
                    let px = 0.25 + (i as f32 * 0.29).fract() * 0.55 + p * 0.06;
                    let py = 0.22 + p * 0.65;
                    stamp_glow(&mut buf, px, py, 0.045 + p * 0.04, [145, 138, 128], (1.0 - p) * 0.24 * wa);
                }
                for i in 0..18 {
                    let p = (i as f32 * 0.17 + ft * 0.025).fract();
                    let px = 0.78 - p * 0.58 + (i as f32 * 0.13).fract() * 0.22;
                    let py = 0.12 + p * 0.76;
                    stamp_streak(&mut buf, px, py, -0.026, 0.032, [238, 224, 186], (1.0 - p * 0.4) * 0.62 * wa);
                }
            }
            if wb > 0.01 {
                for i in 0..10 {
                    let p = (i as f32 * 0.13 + ft * 0.006).fract();
                    let px = 0.62 + (i as f32 * 1.5).sin() * 0.12 + p * 0.08;
                    let py = 0.66 - p * 0.44;
                    stamp_glow(&mut buf, px, py, 0.04 + p * 0.06, [152, 158, 166], (1.0 - p) * 0.26 * wb);
                }
                for i in 0..38 {
                    let seed = i as f32 * 1.43 + 0.11;
                    let p = (seed * 0.37 + ft * 0.042).fract();
                    let rx = (seed * 0.67 - p * 0.12 + 10.0).fract();
                    let ry = p * 1.05 - 0.05;
                    stamp_streak(&mut buf, rx, ry, -0.018, 0.075, [186, 200, 214], 0.30 * wb);
                }
            }
        }
        // D3: Castle Lost — blazing courtyard inferno -> burning stone gatehouse nightfall & rising sparks
        (false, 2) => {
            if wa > 0.01 {
                for &(fx, fy) in &[(0.28f32, 0.44f32), (0.81, 0.46), (0.14, 0.82)] {
                    for i in 0..8 {
                        let p = (i as f32 * 0.13 + ft * 0.008).fract();
                        let px = fx + p * 0.09 + (p * 5.0 + i as f32).sin() * 0.02;
                        let py = fy - p * 0.42;
                        stamp_glow(&mut buf, px, py, 0.042 + p * 0.065, [34, 30, 28], (1.0 - p) * 0.36 * wa);
                    }
                    for i in 0..10 {
                        let p = (i as f32 * 0.11 + ft * 0.018).fract();
                        let px = fx + (i as f32 * 2.7 + ft * 0.04).sin() * 0.05;
                        let py = fy + 0.05 - p * 0.45;
                        stamp_glow(&mut buf, px, py, 0.008, [255, 138, 38], (1.0 - p) * 0.85 * wa);
                    }
                }
            }
            if wb > 0.01 {
                for &(fx, fy) in &[(0.28f32, 0.24f32), (0.68, 0.22), (0.50, 0.56)] {
                    for i in 0..7 {
                        let p = (i as f32 * 0.14 + ft * 0.009).fract();
                        let px = fx + p * 0.06 + (p * 4.5 + i as f32).sin() * 0.02;
                        let py = fy - p * 0.34;
                        stamp_glow(&mut buf, px, py, 0.045 + p * 0.06, [28, 24, 24], (1.0 - p) * 0.38 * wb);
                    }
                    for i in 0..12 {
                        let p = (i as f32 * 0.13 + ft * 0.020).fract();
                        let px = fx + (i as f32 * 2.1 + ft * 0.05).sin() * 0.09;
                        let py = fy + 0.12 - p * 0.50;
                        stamp_glow(&mut buf, px, py, 0.008, [255, 150, 42], (1.0 - p) * 0.88 * wb);
                    }
                }
            }
        }
        // D4: Broken Shield Wall — drifting silver fog banks -> cold mist drizzle & fading smoke
        (false, 3) => {
            if wa > 0.01 {
                for i in 0..14 {
                    let p = (i as f32 * 0.14 + ft * 0.0045).fract();
                    let px = p * 1.2 - 0.1;
                    let py = 0.28 + (i as f32 * 0.37).fract() * 0.50;
                    stamp_glow(&mut buf, px, py, 0.095, [196, 206, 214], (1.0 - (p - 0.5).abs() * 1.8).max(0.0) * 0.24 * wa);
                }
            }
            if wb > 0.01 {
                for i in 0..34 {
                    let seed = i as f32 * 1.53 + 0.21;
                    let p = (seed * 0.29 + ft * 0.038).fract();
                    let rx = (seed * 0.63 - p * 0.14 + 10.0).fract();
                    let ry = p * 1.05 - 0.05;
                    stamp_streak(&mut buf, rx, ry, -0.020, 0.072, [176, 192, 210], 0.28 * wb);
                }
                for i in 0..10 {
                    let p = (i as f32 * 0.13 + ft * 0.005).fract();
                    let px = 0.18 + (i as f32 * 1.7).sin() * 0.15 + p * 0.10;
                    let py = 0.52 - p * 0.44;
                    stamp_glow(&mut buf, px, py, 0.05 + p * 0.06, [66, 72, 82], (1.0 - p) * 0.24 * wb);
                }
            }
        }
        // D5: Burning War Camp — intense pavilion flames & swirling spark storm across both shots
        (false, _) => {
            for &(fx, fy) in &[(0.22f32, 0.52f32), (0.76, 0.48), (0.52, 0.62)] {
                for i in 0..7 {
                    let p = (i as f32 * 0.15 + ft * 0.008).fract();
                    let px = fx + p * 0.08 + (p * 5.0 + i as f32).sin() * 0.025;
                    let py = fy - p * 0.46;
                    stamp_glow(&mut buf, px, py, 0.048 + p * 0.07, [30, 26, 24], (1.0 - p) * 0.36);
                }
                for i in 0..13 {
                    let p = (i as f32 * 0.11 + ft * 0.021).fract();
                    let px = fx + (i as f32 * 2.5 + ft * 0.05).sin() * 0.10 + p * 0.08;
                    let py = fy + 0.10 - p * 0.58;
                    stamp_glow(&mut buf, px, py, 0.008, [255, 146, 36], (1.0 - p) * 0.90);
                }
            }
        }
    }

    canvas.blit_detail(&buf, pw, x, y, Clip { x0: x, y0: y, x1: x + w, y1: y + h });
    frame(canvas, x, y, w, h, true);
    true
}

/// Render one of the event illustrations or animated battle cinematics in `MovieScreen`.
pub(crate) fn draw_event_tableau_frame(
    canvas: &mut Canvas,
    film: crate::movie::Film,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    frame_idx: u16,
    total_frames: u16,
) -> bool {
    if !canvas.has_detail() || w <= 4 || h <= 4 {
        return false;
    }
    if let crate::movie::Film::Battle { file } = film {
        return draw_battle_cinematic(canvas, file, x, y, w, h, frame_idx, total_frames);
    }
    let (sx, sy) = match film {
        crate::movie::Film::Castle(_) => (0, 0),
        crate::movie::Film::Capture { .. } => (480, 0),
        crate::movie::Film::Ending { .. } => (0, 360),
        _ => return false,
    };
    let ev = art_pack::events_quad();
    art_pack::blit_region_to_canvas(canvas, ev, sx, sy, 480, 360, x, y, w, h, true);
    frame(canvas, x, y, w, h, true);
    true
}

#[allow(dead_code)]
pub(crate) fn draw_event_tableau(
    canvas: &mut Canvas,
    film: crate::movie::Film,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> bool {
    draw_event_tableau_frame(canvas, film, x, y, w, h, 0, 180)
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
            true
        }
        "skirmish.pl8" | "skircust.pl8" => {
            // Dramatic sunlit medieval battlefield painting behind muster UI
            let ev = art_pack::events_quad();
            art_pack::blit_region_to_canvas(canvas, ev, 480, 360, 480, 360, 0, 0, 640, 480, true);
            rule(canvas, 0, 0, 640, 480, [14, 11, 8, 128]);
            // Unified 3-column Skirmish layout: Army Roster | Square Map & Forces | Battle Ledger
            panel(canvas, 11, 14, 225, 455, Surface::Stone, Border::RivetedGold);
            panel(canvas, 242, 14, 194, 455, Surface::Stone, Border::RivetedGold);
            panel(canvas, 444, 14, 194, 455, Surface::DarkOak, Border::RivetedGold);
            panel(canvas, 463, 174, 167, 115, Surface::Stone, Border::Gold);
            true
        }
        "merchant.pl8" => {
            let m = art_pack::room_merchant();
            art_pack::blit_region_to_canvas(canvas, m, 0, 0, m.width, m.height, 0, 0, 640, 480, true);
            // Very light warm atmospheric wash so the painted wares remain vibrant
            rule(canvas, 0, 0, 640, 480, [18, 12, 8, 18]);
            // Place each ware's crisp gilded commodity icon directly beside its painted item in the square
            for ware in &MARKET_WARES {
                let (ix, iy) = ware.icon;
                shadow(canvas, ix, iy, MARKET_ICON_SZ, MARKET_ICON_SZ);
                icon_badge(canvas, ix, iy, MARKET_ICON_SZ, MARKET_ICON_SZ, trade_good_icon(usize::from(ware.good)));
            }
            true
        }
        "armoury.pl8" => {
            let bar = art_pack::room_barracks();
            art_pack::blit_region_to_canvas(canvas, bar, 0, 0, bar.width, bar.height, 0, 0, 640, 480, true);
            rule(canvas, 0, 0, 640, 480, [14, 10, 7, 34]);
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
            // Main castle preview frame (overwritten by CastleScreen for active selection)
            castle_portrait(canvas, 1, PICTURE.x, PICTURE.y, PICTURE.w, PICTURE.h);
            // Five realistic architectural castle chooser cards matching all 5 imported castles
            for (i, &(x, y, r, b)) in TYPE_BOUNDS.iter().enumerate() {
                let (w, h) = (r - x + 1, b - y);
                panel(canvas, x, y, w, h, Surface::DarkOak, Border::Bevel);
                let src = art_pack::castle_tier(i);
                let pad = 4;
                let iw = (w - pad * 2).max(16);
                let ih = (h - pad * 2 - 20).max(24);
                // Center-crop horizontally to match each strip's aspect ratio cleanly without distortion
                let target_aspect = iw as f32 / ih as f32;
                let src_aspect = src.width as f32 / src.height as f32;
                let (sx, sy, sw, sh) = if src_aspect > target_aspect {
                    let nw = (src.height as f32 * target_aspect).round().clamp(1.0, src.width as f32) as usize;
                    ((src.width - nw) / 2, 0, nw, src.height)
                } else {
                    let nh = (src.width as f32 / target_aspect).round().clamp(1.0, src.height as f32) as usize;
                    (0, (src.height - nh) / 2, src.width, nh)
                };
                art_pack::blit_region_to_canvas(
                    canvas,
                    src,
                    sx,
                    sy,
                    sw,
                    sh,
                    x + pad,
                    y + pad,
                    iw,
                    ih,
                    true,
                );
                frame(canvas, x + pad, y + pad, iw, ih, false);
            }
            true
        }
        "score1.pl8" => {
            use crate::screens::ratings::{COL_PITCH, COL_W, COL_X0};
            use l2_sim::Troop;
            let hall = art_pack::room_hall();
            art_pack::blit_region_to_canvas(canvas, hall, 0, 0, hall.width, hall.height, 0, 0, 640, 480, true);
            rule(canvas, 0, 0, 640, 480, [16, 11, 7, 115]);
            panel(canvas, 81, 45, 463, 375, Surface::DarkOak, Border::RivetedGold);
            // Exact troop column order matching STRENGTH_WEIGHT / TROOPS*.ENG:
            let cols = [
                Troop::Peasants,
                Troop::Crossbowmen,
                Troop::Macemen,
                Troop::Swordsmen,
                Troop::Pikemen,
                Troop::Archers,
                Troop::Knights,
            ];
            for (bi, &y) in [100i32, 260].iter().enumerate() {
                panel(canvas, 99, y, 425, 139, Surface::Stone, Border::Gold);
                // Subtle gold divider beneath player name/score header
                rule(canvas, 109, y + 36, 405, 1, [196, 160, 96, 145]);
                // Troop column headers right above the 7 numeric columns
                let clip = l2_view::Clip { x0: 100, y0: y + 26, x1: 523, y1: y + 74 };
                for (c, &troop) in cols.iter().enumerate() {
                    let cx = COL_X0 + c as i32 * COL_PITCH + COL_W / 2;
                    let shield = if bi == 0 { 1 } else { 2 };
                    super::figures_detail::draw_map_troop(canvas, troop, shield, 2, 0, (cx, y + 76), clip);
                }
                for yy in [y + 74, y + 96, y + 116] {
                    rule(canvas, 109, yy, 405, 1, [168, 136, 82, 120]);
                }
            }
            true
        }
        "score2.pl8" => {
            use crate::screens::ratings::{MINE_BOX, MINE_Y0, ROW_PITCH, TOP_BOX, TOP_Y0};
            let hall = art_pack::room_hall();
            art_pack::blit_region_to_canvas(canvas, hall, 0, 0, hall.width, hall.height, 0, 0, 640, 480, true);
            // Rich atmospheric vignette so the Hall of Banners glows behind the two ledger frames
            rule(canvas, 0, 0, 640, 480, [14, 10, 7, 108]);

            // Four distinct heraldic banner shields mounted symmetrically on the left & right hall walls,
            // vertically centered against TOP_BOX (y=10..280) and MINE_BOX (y=300..470)
            for &(bx, shields) in &[(32, [(88i32, 0usize), (332, 1)]), (552, [(88, 4), (332, 3)])] {
                for &(by, sh_id) in &shields {
                    panel(canvas, bx - 6, by - 10, 68, 108, Surface::DarkOak, Border::Gold);
                    rule(canvas, bx, by - 4, 56, 96, [44, 24, 18, 150]);
                    mini_shield(canvas, bx + 4, by + 6, 48, 56, sh_id);
                    rule(canvas, bx + 8, by + 72, 40, 2, [212, 174, 96, 185]);
                    rule(canvas, bx + 14, by + 78, 28, 1, [186, 148, 78, 145]);
                }
            }

            // Top leaderboard panel — pixel-aligned to TOP_BOX (130, 10, 380, 270)
            let (tx, ty, tw, th) = TOP_BOX;
            panel(canvas, tx, ty, tw, th, Surface::DarkOak, Border::RivetedGold);
            // Gilded divider beneath "The Hall of Banners" heading (y = 22..46)
            rule(canvas, tx + 18, ty + 44, tw - 36, 2, [218, 180, 102, 195]);
            // Recessed stone scroll card housing all 10 top scores (rows y = 70..250)
            let lx = tx + 18;
            let lw = tw - 36;
            panel(canvas, lx, TOP_Y0 - 8, lw, 10 * ROW_PITCH + 10, Surface::Stone, Border::Gold);
            for row in 0..10 {
                let ry = TOP_Y0 + row * ROW_PITCH - 3;
                if row % 2 == 1 {
                    rule(canvas, lx + 4, ry, lw - 8, ROW_PITCH, [26, 20, 14, 58]);
                }
                if row > 0 {
                    rule(canvas, lx + 8, ry, lw - 16, 1, [176, 144, 86, 85]);
                }
                // Gold rank pips for top 3 champions, bronze pips for 4..10 (left of NAME_X = 200)
                let pip = if row == 0 {
                    [246, 206, 92, 235]
                } else if row == 1 {
                    [214, 218, 226, 225]
                } else if row == 2 {
                    [204, 142, 84, 225]
                } else {
                    [168, 138, 86, 145]
                };
                rule(canvas, lx + 16, ry + 7, 8, 6, pip);
            }
            // Subtle vertical column rule separating Name (x=200) and Score (x=400)
            rule(canvas, 382, TOP_Y0 - 4, 1, 10 * ROW_PITCH + 2, [186, 152, 92, 115]);

            // Bottom personal rank panel — pixel-aligned to MINE_BOX (130, 300, 380, 170)
            let (mx, my, mw, mh) = MINE_BOX;
            panel(canvas, mx, my, mw, mh, Surface::DarkOak, Border::RivetedGold);
            // Gilded divider beneath player's Rank heading (y = 312..336)
            rule(canvas, mx + 18, my + 44, mw - 36, 2, [218, 180, 102, 195]);
            // Recessed stone scroll card housing the player's 5 personal scores (rows y = 360..440)
            panel(canvas, lx, MINE_Y0 - 8, lw, 5 * ROW_PITCH + 10, Surface::Stone, Border::Gold);
            for row in 0..5 {
                let ry = MINE_Y0 + row * ROW_PITCH - 3;
                if row % 2 == 1 {
                    rule(canvas, lx + 4, ry, lw - 8, ROW_PITCH, [26, 20, 14, 58]);
                }
                if row > 0 {
                    rule(canvas, lx + 8, ry, lw - 16, 1, [176, 144, 86, 85]);
                }
                rule(canvas, lx + 16, ry + 7, 8, 6, [188, 152, 86, 155]);
            }
            rule(canvas, 382, MINE_Y0 - 4, 1, 5 * ROW_PITCH + 2, [186, 152, 92, 115]);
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
                // Categories: 0=Counties (Wheat/Land), 1=Castles, 2=Troops, 3=Crowns, 4=Happiness, 5=People, 6=Rank
                if i == 6 {
                    // Crisp golden crown/ranking emblem for Greatest Noble / Overall Rank
                    let cx = tab.x + tab.w / 2;
                    let cy = tab.y + tab.h / 2;
                    panel(canvas, tab.x + 4, tab.y + 4, tab.w - 8, tab.h - 8, Surface::DarkOak, Border::Gold);
                    rule(canvas, cx - 9, cy + 5, 18, 3, [236, 192, 82, 255]);
                    icon_lines(
                        canvas,
                        cx,
                        cy,
                        &[
                            (-9, 5, -10, -5),
                            (-10, -5, -4, 0),
                            (-4, 0, 0, -7),
                            (0, -7, 4, 0),
                            (4, 0, 10, -5),
                            (10, -5, 9, 5),
                            (-8, 4, 8, 4),
                        ],
                        [252, 218, 104],
                    );
                } else {
                    icon_badge(canvas, tab.x + 4, tab.y + 4, tab.w - 8, tab.h - 8, [0, 8, 7, 6, 11, 9][i]);
                }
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
