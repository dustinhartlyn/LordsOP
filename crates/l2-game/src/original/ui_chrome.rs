//! True-color 3x medieval UI chrome (carved stone, aged oak, antique parchment,
//! burnished bronze & gold rivets) for every standalone screen and dialog.

use std::cell::RefCell;

use l2_view::{Canvas, Clip, detail::SCALE};
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Rect,
    SpreadMode, Stroke, Transform,
};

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
    selected: u8,
    map_hash: u64,
    palette_rgb: [[u8; 3]; 256],
    pix: Pixmap,
}

thread_local! {
    static PANEL_CACHE: RefCell<Vec<(PanelKey, Pixmap)>> = const { RefCell::new(Vec::new()) };
    static RULE_SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static ICON_CACHE: RefCell<Vec<(IconKey, Pixmap)>> = const { RefCell::new(Vec::new()) };
    static SHIELD_CACHE: RefCell<Vec<(ShieldKey, Pixmap)>> = const { RefCell::new(Vec::new()) };
    static MINIMAP_CACHE: RefCell<Option<MinimapCache>> = const { RefCell::new(None) };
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

/// High-craft 3x beveled metallic medieval heater shield with embossed heraldic
/// crest for all 5 noble houses (0=Crimson Crown, 1=Gold Eagle, 2=Iron Cross,
/// 3=Purple Fleur-de-Lis, 4=Cobalt Tower & Star). Cached per `(w, h, slot)`.
pub(crate) fn mini_shield(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32, index: usize) {
    if !canvas.has_detail() || w <= 0 || h <= 0 {
        return;
    }
    // Primary enamel, secondary quarter shade, rim metal, primary emblem, emblem highlight
    const HOUSES: [([u8; 3], [u8; 3], [u8; 3], [u8; 3], [u8; 3]); 5] = [
        // 0: Royal Crimson — Gold Crown & Chevron
        ([156, 30, 30], [116, 18, 22], [228, 188, 92], [238, 198, 94], [255, 236, 168]),
        // 1: Sunlit Gold — Obsidian Imperial Eagle
        ([206, 158, 44], [164, 118, 28], [244, 212, 122], [38, 30, 26], [96, 82, 68]),
        // 2: Forged Iron — Silver & Gold Knightly Cross
        ([84, 96, 108], [58, 68, 80], [198, 206, 214], [222, 228, 236], [246, 206, 112]),
        // 3: Royal Purple — Burnished Gold Fleur-de-Lis
        ([112, 46, 134], [78, 28, 98], [226, 188, 96], [242, 204, 102], [255, 240, 178]),
        // 4: Sapphire Cobalt — Silver Keep Tower & Rising Star
        ([36, 82, 162], [24, 56, 118], [214, 222, 234], [232, 238, 246], [248, 214, 116]),
    ];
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

    let (base_rgb, dark_rgb, rim_rgb, crest_rgb, hi_rgb) = HOUSES[slot];
    let Some(mut pix) = Pixmap::new(pw as u32, ph as u32) else { return };
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let (fw, fh) = (w as f32, h as f32);

    let heater = |inset: f32, dx: f32, dy: f32| -> Option<tiny_skia::Path> {
        let l = fw * (0.08 + inset) + dx;
        let r = fw * (0.92 - inset) + dx;
        let top = fh * (0.06 + inset * 0.9) + dy;
        let mid_y = fh * (0.54 - inset * 0.15) + dy;
        let bot = fh * (0.95 - inset * 1.1) + dy;
        let cx = fw * 0.50 + dx;
        let mut pb = PathBuilder::new();
        pb.move_to(l, top);
        pb.line_to(r, top);
        pb.line_to(r, mid_y);
        pb.quad_to(r - (r - cx) * 0.04, fh * (0.83 - inset * 0.4) + dy, cx, bot);
        pb.quad_to(l + (cx - l) * 0.04, fh * (0.83 - inset * 0.4) + dy, l, mid_y);
        pb.close();
        pb.finish()
    };

    let mut p = Paint { anti_alias: true, ..Paint::default() };

    // 1) Soft grounded drop shadow
    if let Some(sh) = heater(0.0, (fw * 0.035).clamp(0.8, 2.2), (fh * 0.035).clamp(0.8, 2.4)) {
        p.set_color_rgba8(10, 7, 5, 130);
        pix.fill_path(&sh, &p, FillRule::Winding, t, None);
    }

    // 2) Outer forged dark-iron silhouette & burnished metallic rim
    if let Some(outer) = heater(0.0, 0.0, 0.0) {
        p.set_color_rgba8(24, 18, 12, 255);
        pix.fill_path(&outer, &p, FillRule::Winding, t, None);
        if let Some(rim_grad) = LinearGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(fw, fh),
            vec![
                GradientStop::new(
                    0.0,
                    Color::from_rgba8(
                        rim_rgb[0].saturating_add(24),
                        rim_rgb[1].saturating_add(24),
                        rim_rgb[2].saturating_add(24),
                        255,
                    ),
                ),
                GradientStop::new(0.50, Color::from_rgba8(rim_rgb[0], rim_rgb[1], rim_rgb[2], 255)),
                GradientStop::new(
                    1.0,
                    Color::from_rgba8(
                        (u16::from(rim_rgb[0]) * 52 / 100) as u8,
                        (u16::from(rim_rgb[1]) * 52 / 100) as u8,
                        (u16::from(rim_rgb[2]) * 52 / 100) as u8,
                        255,
                    ),
                ),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let mut rp = Paint { shader: rim_grad, anti_alias: true, ..Paint::default() };
            if let Some(mid) = heater(0.025, 0.0, 0.0) {
                pix.fill_path(&mid, &rp, FillRule::Winding, t, None);
            }
            rp.shader = tiny_skia::Shader::SolidColor(Color::from_rgba8(24, 18, 12, 240));
            pix.stroke_path(
                &outer,
                &rp,
                &Stroke { width: (fw * 0.032).clamp(0.7, 1.8), ..Stroke::default() },
                t,
                None,
            );
        }
    }

    // 3) Sculpted inner enamel field with curved metallic lighting & heraldic division
    if let Some(inner) = heater(0.075, 0.0, 0.0) {
        if let Some(bg_grad) = LinearGradient::new(
            Point::from_xy(fw * 0.14, fh * 0.10),
            Point::from_xy(fw * 0.86, fh * 0.90),
            vec![
                GradientStop::new(
                    0.0,
                    Color::from_rgba8(
                        base_rgb[0].saturating_add(34),
                        base_rgb[1].saturating_add(30),
                        base_rgb[2].saturating_add(24),
                        255,
                    ),
                ),
                GradientStop::new(0.48, Color::from_rgba8(base_rgb[0], base_rgb[1], base_rgb[2], 255)),
                GradientStop::new(1.0, Color::from_rgba8(dark_rgb[0], dark_rgb[1], dark_rgb[2], 255)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let bp = Paint { shader: bg_grad, anti_alias: true, ..Paint::default() };
            pix.fill_path(&inner, &bp, FillRule::Winding, t, None);
        }

        // Subtle curved shield ridge shadow on the right half (classic 3D heater-shield fold!)
        let mut right_pb = PathBuilder::new();
        right_pb.move_to(fw * 0.50, fh * 0.12);
        right_pb.line_to(fw * 0.86, fh * 0.12);
        right_pb.line_to(fw * 0.86, fh * 0.53);
        right_pb.quad_to(fw * 0.84, fh * 0.79, fw * 0.50, fh * 0.89);
        right_pb.close();
        if let Some(rp) = right_pb.finish() {
            p.set_color_rgba8(14, 10, 8, 52);
            pix.fill_path(&rp, &p, FillRule::Winding, t, None);
        }

        // Subtle sunlit diagonal enamel gleam on upper-left quarter
        let mut gleam = PathBuilder::new();
        gleam.move_to(fw * 0.17, fh * 0.14);
        gleam.line_to(fw * 0.48, fh * 0.14);
        gleam.line_to(fw * 0.17, fh * 0.46);
        gleam.close();
        if let Some(gp) = gleam.finish() {
            p.set_color_rgba8(255, 248, 224, 34);
            pix.fill_path(&gp, &p, FillRule::Winding, t, None);
        }

        // Crisp dark inner bevel groove
        p.set_color_rgba8(24, 16, 10, 185);
        pix.stroke_path(
            &inner,
            &p,
            &Stroke { width: (fw * 0.028).clamp(0.6, 1.5), ..Stroke::default() },
            t,
            None,
        );
    }

    // 4) Embossed medieval heraldic emblem per faction (when readable, w >= 12)
    if w >= 12 {
        let draw_charge = |pix: &mut Pixmap, ox: f32, oy: f32, col: [u8; 3], a: u8| {
            let mut cp = Paint { anti_alias: true, ..Paint::default() };
            cp.set_color_rgba8(col[0], col[1], col[2], a);
            let px = |u: f32| fw * u + ox;
            let py = |v: f32| fh * v + oy;
            let fill_poly = |pix: &mut Pixmap, pts: &[(f32, f32)]| {
                let mut pb = PathBuilder::new();
                pb.move_to(px(pts[0].0), py(pts[0].1));
                for &(u, v) in &pts[1..] {
                    pb.line_to(px(u), py(v));
                }
                pb.close();
                if let Some(path) = pb.finish() {
                    pix.fill_path(&path, &cp, FillRule::Winding, t, None);
                }
            };
            match slot {
                0 => {
                    // Royal Crimson: Three-point medieval crown + heraldic chevron below
                    fill_poly(
                        pix,
                        &[
                            (0.28, 0.46),
                            (0.25, 0.25),
                            (0.39, 0.36),
                            (0.50, 0.21),
                            (0.61, 0.36),
                            (0.75, 0.25),
                            (0.72, 0.46),
                        ],
                    );
                    fill_poly(pix, &[(0.28, 0.48), (0.72, 0.48), (0.72, 0.53), (0.28, 0.53)]);
                    // Heraldic chevron
                    fill_poly(
                        pix,
                        &[
                            (0.24, 0.72),
                            (0.50, 0.56),
                            (0.76, 0.72),
                            (0.72, 0.78),
                            (0.50, 0.64),
                            (0.28, 0.78),
                        ],
                    );
                }
                1 => {
                    // Sunlit Gold: Heraldic Imperial Spread Eagle (swept pinions & fanned tail)
                    fill_poly(
                        pix,
                        &[
                            (0.50, 0.16), // crown of head
                            (0.55, 0.19),
                            (0.58, 0.22), // beak right
                            (0.54, 0.25),
                            (0.55, 0.31),
                            (0.68, 0.22), // upper-right wing shoulder
                            (0.81, 0.24), // outer-right top pinion
                            (0.76, 0.31),
                            (0.80, 0.36), // mid-right feather
                            (0.71, 0.40),
                            (0.75, 0.46), // lower-right feather
                            (0.60, 0.45),
                            (0.58, 0.57), // right flank
                            (0.66, 0.68), // right talon
                            (0.60, 0.69),
                            (0.55, 0.63),
                            (0.59, 0.77), // right tail fan
                            (0.50, 0.73), // center tail notch
                            (0.41, 0.77), // left tail fan
                            (0.45, 0.63),
                            (0.40, 0.69),
                            (0.34, 0.68), // left talon
                            (0.42, 0.57), // left flank
                            (0.40, 0.45),
                            (0.25, 0.46), // lower-left feather
                            (0.29, 0.40),
                            (0.20, 0.36), // mid-left feather
                            (0.24, 0.31),
                            (0.19, 0.24), // outer-left top pinion
                            (0.32, 0.22), // upper-left wing shoulder
                            (0.45, 0.31),
                            (0.46, 0.21),
                        ],
                    );
                }
                2 => {
                    // Forged Iron: Knightly Cross Patonce (flared arms)
                    fill_poly(
                        pix,
                        &[
                            (0.41, 0.20),
                            (0.59, 0.20),
                            (0.54, 0.40),
                            (0.75, 0.36),
                            (0.75, 0.54),
                            (0.54, 0.50),
                            (0.59, 0.76),
                            (0.41, 0.76),
                            (0.46, 0.50),
                            (0.25, 0.54),
                            (0.25, 0.36),
                            (0.46, 0.40),
                        ],
                    );
                }
                3 => {
                    // Royal Purple: Golden Fleur-de-Lis
                    // Central lance petal
                    fill_poly(
                        pix,
                        &[
                            (0.50, 0.19),
                            (0.57, 0.34),
                            (0.54, 0.58),
                            (0.50, 0.77),
                            (0.46, 0.58),
                            (0.43, 0.34),
                        ],
                    );
                    // Left & right curled petals
                    fill_poly(
                        pix,
                        &[
                            (0.46, 0.56),
                            (0.34, 0.44),
                            (0.24, 0.37),
                            (0.24, 0.50),
                            (0.34, 0.59),
                            (0.44, 0.63),
                        ],
                    );
                    fill_poly(
                        pix,
                        &[
                            (0.54, 0.56),
                            (0.66, 0.44),
                            (0.76, 0.37),
                            (0.76, 0.50),
                            (0.66, 0.59),
                            (0.56, 0.63),
                        ],
                    );
                    // Horizontal tie-bar
                    fill_poly(pix, &[(0.32, 0.55), (0.68, 0.55), (0.68, 0.61), (0.32, 0.61)]);
                }
                _ => {
                    // Sapphire Cobalt: Crenellated Fortress Tower + Star above
                    fill_poly(
                        pix,
                        &[
                            (0.30, 0.36),
                            (0.37, 0.36),
                            (0.37, 0.42),
                            (0.46, 0.42),
                            (0.46, 0.36),
                            (0.54, 0.36),
                            (0.54, 0.42),
                            (0.63, 0.42),
                            (0.63, 0.36),
                            (0.70, 0.36),
                            (0.70, 0.47),
                            (0.65, 0.50),
                            (0.67, 0.75),
                            (0.33, 0.75),
                            (0.35, 0.50),
                            (0.30, 0.47),
                        ],
                    );
                    // Heraldic 4-point star above tower
                    fill_poly(
                        pix,
                        &[
                            (0.50, 0.17),
                            (0.53, 0.24),
                            (0.60, 0.26),
                            (0.53, 0.29),
                            (0.50, 0.35),
                            (0.47, 0.29),
                            (0.40, 0.26),
                            (0.47, 0.24),
                        ],
                    );
                }
            }
        };

        // Dark embossed drop shadow under emblem
        let off = (fw * 0.025).clamp(0.5, 1.6);
        draw_charge(&mut pix, off, off * 1.2, [16, 11, 8], 165);
        // Primary metallic heraldic emblem
        draw_charge(&mut pix, 0.0, 0.0, crest_rgb, 255);
        // Crisp upper-left gleam highlight
        draw_charge(&mut pix, -off * 0.35, -off * 0.35, hi_rgb, 110);

        // Central golden boss on Iron Cross & arched gate on Cobalt Tower
        if slot == 2 {
            if let Some(c) = PathBuilder::from_circle(fw * 0.50, fh * 0.45, (fw * 0.07).clamp(1.2, 4.5)) {
                p.set_color_rgba8(hi_rgb[0], hi_rgb[1], hi_rgb[2], 255);
                pix.fill_path(&c, &p, FillRule::Winding, t, None);
            }
        } else if slot == 4 && w >= 22 {
            let mut arch = PathBuilder::new();
            arch.move_to(fw * 0.44, fh * 0.75);
            arch.line_to(fw * 0.44, fh * 0.62);
            arch.quad_to(fw * 0.50, fh * 0.55, fw * 0.56, fh * 0.62);
            arch.line_to(fw * 0.56, fh * 0.75);
            arch.close();
            if let Some(ap) = arch.finish() {
                p.set_color_rgba8(22, 44, 92, 235);
                pix.fill_path(&ap, &p, FillRule::Winding, t, None);
            }
        }
    }

    // 5) Tiny gilded border rivets on larger shields (w >= 28)
    if w >= 28 {
        let rr = (fw * 0.022).clamp(0.8, 1.5);
        for &(rx, ry) in &[
            (0.14, 0.11),
            (0.50, 0.10),
            (0.86, 0.11),
            (0.13, 0.50),
            (0.87, 0.50),
            (0.50, 0.89),
        ] {
            if let Some(dot) = PathBuilder::from_circle(fw * rx, fh * ry, rr) {
                p.set_color_rgba8(255, 240, 186, 225);
                pix.fill_path(&dot, &p, FillRule::Winding, t, None);
            }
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
    if !canvas.has_detail() {
        return;
    }
    let side = l2_view::chrome::MINIMAP_DIM as usize;
    let pw = side * SCALE;
    let ph = side * SCALE;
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
    let clip = Clip::new(at.0, at.1, at.0 + side as i32, at.1 + side as i32);
    let hit = MINIMAP_CACHE.with(|cache| {
        let cache = cache.borrow();
        if let Some(c) = cache.as_ref() {
            if c.selected == selected && c.map_hash == map_hash && c.palette_rgb == palette_rgb {
                canvas.blit_detail_opaque(c.pix.data(), pw, at.0, at.1, clip);
                return true;
            }
        }
        false
    });
    if hit {
        frame(canvas, at.0, at.1, side as i32, side as i32, true);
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
    let inv = 1.0 / SCALE as f32;
    for py in 0..ph {
        let fy = (py as f32 + 0.5) * inv - 0.5;
        let cy = (py / SCALE).min(side - 1);
        let row = py * pw;
        for px in 0..pw {
            let fx = (px as f32 + 0.5) * inv - 0.5;
            let cx = (px / SCALE).min(side - 1);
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
                let local_x = px % SCALE;
                let local_y = py % SCALE;
                let edge_border = (local_y == 0 && n_c != county)
                    || (local_y == SCALE - 1 && s_c != county)
                    || (local_x == 0 && w_c != county)
                    || (local_x == SCALE - 1 && e_c != county);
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
        *cache.borrow_mut() = Some(MinimapCache { selected, map_hash, palette_rgb, pix });
    });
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
    let (src, sx) = match level {
        0 => (art_pack::prop_castles(), 0),
        1 => (art_pack::prop_castles(), 256),
        2 => (art_pack::prop_castle_keep(), 0),
        3 => (art_pack::prop_castles(), 512),
        _ => (art_pack::prop_castles(), 768),
    };
    let side = (w.min(h) - 10).max(32);
    let cx = x + (w - side) / 2;
    let cy = y + (h - side) / 2 + 4;
    art_pack::blit_region_to_canvas(canvas, src, sx, 0, 256, 256, cx, cy, side, side, false);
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
            let keep = art_pack::prop_castle_keep();
            for (i, &(x, y, r, b)) in TYPE_BOUNDS.iter().enumerate() {
                let (w, h) = (r - x + 1, b - y);
                panel(canvas, x, y, w, h, Surface::Stone, Border::Gold);
                let (src, sx) = match i {
                    0 => (castles, 0),
                    1 => (castles, 256),
                    2 => (keep, 0),
                    3 => (castles, 512),
                    _ => (castles, 768),
                };
                let side = (w.min(h) - 20).max(28);
                art_pack::blit_region_to_canvas(
                    canvas,
                    src,
                    sx,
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
