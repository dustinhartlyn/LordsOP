//! Full-color meadow, woods, slopes, rivers and bridges for field battles.

mod landscape;

use std::cell::RefCell;

use l2_sim::terrain::{Battlefield, DIM};
use l2_view::{Canvas, detail::SCALE, scene::*};
use tiny_skia::{Color, FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap,
    Point, RadialGradient, Rect, SpreadMode, Stroke, Transform};

use super::{art_pack, noise};
use landscape::{DECK_HALF, Kind, Land, paint_surface};

pub(super) use landscape::{meadow_color, water};

const SIZE: usize = TILE as usize * SCALE;
const CACHE_COLS: usize = VIEW_COLS + 5;
const CACHE_ROWS: usize = VIEW_ROWS + 4;

// Position fixes the lighting and relief; the feature stencil fixes the
// local shore and any approaching roads. The bounded scrolling cache
// keeps overlapping cells without a battle lifetime or revision ID.
struct CachedTile {
    key: Option<(usize, usize, Land)>,
    pixels: Option<Pixmap>,
}

struct PropLayer {
    cam: Camera,
    fingerprint: u64,
    layer: Pixmap,
}

thread_local! {
    static TERRAIN: RefCell<[CachedTile; CACHE_COLS * CACHE_ROWS]> =
        const { RefCell::new([const { CachedTile { key: None, pixels: None } }; CACHE_COLS * CACHE_ROWS]) };
    static PROPS: RefCell<Option<PropLayer>> = const { RefCell::new(None) };
}

fn terrain_fingerprint(field: &Battlefield, cam: Camera) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let y0 = cam.y.saturating_sub(2);
    let y1 = (cam.y + VIEW_ROWS + 3).min(DIM);
    let x0 = cam.x.saturating_sub(2);
    let x1 = (cam.x + VIEW_COLS + 3).min(DIM);
    for my in y0..y1 {
        for mx in x0..x1 {
            let c = field.at(mx, my);
            h ^= u64::from(c.gfx) | (u64::from(c.terrain) << 8) | (u64::from(c.flags) << 16);
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

pub(crate) fn draw_field_detail(canvas: &mut Canvas, field: &Battlefield, cam: Camera) {
    // Pass 1: seamless cached 96x96 ground & bridge tiles
    TERRAIN.with_borrow_mut(|cache| {
        for row in 0..VIEW_ROWS {
            for col in 0..VIEW_COLS {
                let (mx, my) = (cam.x + col, cam.y + row);
                if mx >= DIM || my >= DIM {
                    continue;
                }
                let land = Land::at(field, mx, my);
                if land.frame() >= 252 {
                    continue;
                }
                let slot = &mut cache[my % CACHE_ROWS * CACHE_COLS + mx % CACHE_COLS];
                let key = (mx, my, land);
                let tile = slot.pixels.get_or_insert_with(|| Pixmap::new(SIZE as u32, SIZE as u32).unwrap());
                if slot.key != Some(key) {
                    paint_tile(tile, land, mx, my);
                    slot.key = Some(key);
                }
                canvas.blit_detail_opaque(tile.data(), SIZE, ORIGIN_X + col as i32 * TILE,
                    ORIGIN_Y + row as i32 * TILE, FIELD_CLIP);
            }
        }
    });

    // Pass 2: unclipped overhanging 3D props (lush multi-tile oak/pine trees, mossy hillside
    // boulder outcrops on ridges & rocks) rendered back-to-front across the whole viewport!
    let fp = terrain_fingerprint(field, cam);
    PROPS.with_borrow_mut(|slot| {
        let needs_paint = slot.as_ref().is_none_or(|p| p.cam != cam || p.fingerprint != fp);
        if needs_paint {
            let pw = (VIEW_COLS * SIZE) as u32;
            let ph = (VIEW_ROWS * SIZE) as u32;
            let mut layer = Pixmap::new(pw, ph).unwrap();
            paint_props_overlay(&mut layer, field, cam);
            *slot = Some(PropLayer { cam, fingerprint: fp, layer });
        }
        let overlay = &slot.as_ref().unwrap().layer;
        canvas.blit_detail(overlay.data(), overlay.width() as usize, ORIGIN_X, ORIGIN_Y, FIELD_CLIP);
    });
}

fn scale() -> Transform { Transform::from_scale(SCALE as f32, SCALE as f32) }

fn paint_tile(tile: &mut Pixmap, land: Land, mx: usize, my: usize) {
    let n = land.frame() as usize;
    let origin = ((mx * TILE as usize) as f32, (my * TILE as usize) as f32);
    // Pass 1 paints only seamless ground surfaces & river bridges; overhanging trees
    // and mossy ridge boulders are rendered unclipped in Pass 2 (`paint_props_overlay`).
    paint_surface(tile, land, origin);
    if land.kind() == Kind::Bridge {
        let column = (n - 0x8c) % 4;
        let start = mx as i32 - column as i32;
        let boards = noise(start, my as i32, 0x32aa_70f4);
        let center = (2 - column as i32) as f32 * TILE as f32;
        bridge(tile, boards, center, land.bridge_ends(), my % 2 == 0);
    }
}

fn paint_props_overlay(layer: &mut Pixmap, field: &Battlefield, cam: Camera) {
    let row_start = -2_i32;
    let row_end = VIEW_ROWS as i32 + 3;
    let col_start = -2_i32;
    let col_end = VIEW_COLS as i32 + 3;

    // Back-to-front painter's order so southern tree canopies & ridge outcrops cleanly overlap northern ones
    for row in row_start..row_end {
        let my = cam.y as i32 + row;
        if !(0..DIM as i32).contains(&my) {
            continue;
        }
        let my_u = my as usize;
        for col in col_start..col_end {
            let mx = cam.x as i32 + col;
            if !(0..DIM as i32).contains(&mx) {
                continue;
            }
            let mx_u = mx as usize;
            let land = Land::at(field, mx_u, my_u);
            let n = land.frame() as usize;
            if n >= 252 {
                continue;
            }
            let ox = (col * TILE) as f32;
            let oy = (row * TILE) as f32;
            match land.kind() {
                Kind::Woodland => {
                    let seed = noise(mx, my, 0xf376_9d31);
                    let count = 2 + (seed & 1) as i32;
                    for k in 0..count {
                        let hash = noise(k, 11, seed);
                        let x = ox + 5.0 + k as f32 * (26.0 / count as f32) + (hash & 7) as f32 * 0.7;
                        let y = oy + 14.0 + ((hash >> 3) % 14) as f32;
                        let radius = 5.4 + ((hash >> 7) & 7) as f32 * 0.42;
                        tree(layer, x, y, radius);
                    }
                }
                Kind::Slope => {
                    // Organic scattered 3D mossy boulders & granite outcrops along ridge scarps
                    let south_is_slope = (my_u + 1 < DIM)
                        && Land::at(field, mx_u, my_u + 1).kind() == Kind::Slope;
                    let north_is_slope = my_u > 0
                        && Land::at(field, mx_u, my_u - 1).kind() == Kind::Slope;
                    let seed = noise(mx, my, 0x8a41_5c2d);
                    let scarp_edge = !south_is_slope && north_is_slope;
                    let ridge_crest = !north_is_slope && south_is_slope;
                    if (scarp_edge && (seed & 7) < 5) || (!ridge_crest && (seed % 9 == 0)) {
                        let x = ox + 6.0 + (seed & 15) as f32 * 1.4;
                        let y = oy + 10.0 + ((seed >> 4) & 15) as f32 * 1.1;
                        let w = if scarp_edge { 24.0 } else { 20.0 } + ((seed >> 8) & 15) as f32 * 1.35;
                        ridge_rock(layer, x, y, w, seed);
                    }
                    // Occasional gnarled oak/pine clinging to ridge shoulder
                    if ridge_crest && (seed & 15) < 3 {
                        tree(layer, ox + 16.0, oy + 18.0, 5.2);
                    }
                }
                Kind::Meadow => {
                    if matches!(n, 0x20..=0x3f | 0x7c..=0x8b) {
                        let seed = noise(mx, my, 0xf376_9d31);
                        let x = ox + 13.0 + (seed & 7) as f32 * 0.95;
                        let y = oy + 16.0 + ((seed >> 3) & 7) as f32 * 1.1;
                        let w = 22.0 + ((seed >> 6) & 7) as f32 * 1.7;
                        ridge_rock(layer, x, y, w, seed);
                        if n >= 0x80 {
                            tree(layer, ox + 25.0 - (seed & 3) as f32, y + 6.5, 5.6);
                        }
                    }
                }
                Kind::Water | Kind::Bridge => {}
            }
        }
    }
}

fn ridge_rock(layer: &mut Pixmap, x: f32, y: f32, w: f32, seed: u32) {
    oval(layer, x + 2.5, y + 1.8, w * 0.48, w * 0.24, [24, 38, 22, 142], [24, 38, 22, 0]);
    let flip = ((seed >> 15) & 1) != 0;
    let dest = w * SCALE as f32;
    let shift = (((seed >> 17) & 7) as f32 - 3.5) * 0.025;
    let variety = ((seed >> 12) as usize) % 3;
    if variety == 0 {
        let props = art_pack::prop_world_props();
        art_pack::stamp_atlas_cell(
            layer,
            props,
            3 * 256,
            256,
            x * SCALE as f32,
            (y + 5.0) * SCALE as f32,
            dest,
            dest,
            [1.02 + shift, 1.04 + shift * 0.7, 0.96],
            0.0,
            flip,
        );
    } else {
        let rocks = art_pack::prop_rock();
        let slot = variety - 1;
        art_pack::stamp_atlas_cell(
            layer,
            rocks,
            slot * 128,
            128,
            x * SCALE as f32,
            (y + 4.5) * SCALE as f32,
            dest * 0.90,
            dest * 0.90,
            [1.0 + shift, 1.0 + shift * 0.6, 0.95],
            0.0,
            flip,
        );
    }
}

fn bridge(tile: &mut Pixmap, boards: u32, center: f32, [north, south]: [bool; 2], bent: bool) {
    const EDGE: f32 = TILE as f32;
    const COURSE: f32 = EDGE / 7.0;
    let mut paint = Paint::default();
    let transform = scale();
    let left = center - DECK_HALF;
    let width = DECK_HALF * 2.0;
    for (side, reach, shade) in [(-1.0, 3.2, 102), (1.0, 21.0, 211)] {
        let edge = center + side * DECK_HALF;
        let outside = edge + side * reach;
        let (start, end) = (edge.min(outside), edge.max(outside));
        if end <= 0.0 || start >= EDGE { continue; }
        paint.shader = LinearGradient::new(Point::from_xy(edge, 0.0), Point::from_xy(outside, 0.0),
            vec![GradientStop::new(0.0, rgba([22, 32, 31, shade])),
                 GradientStop::new(0.47, rgba([22, 32, 31, shade - shade / 3])),
                 GradientStop::new(1.0, rgba([22, 32, 31, 0]))],
            SpreadMode::Pad, Transform::identity()).unwrap();
        tile.fill_rect(Rect::from_xywh(start, 0.0, end - start, EDGE).unwrap(), &paint, transform, None);
    }
    // Side elevation of a pile-supported span. The truss is drawn outside
    // the deck on the lee side, below the rail and above its river shadow.
    let east = left + width;
    if (-13.0..=EDGE + 1.0).contains(&east) {
        paint.set_color_rgba8(64, 47, 32, 255);
        tile.fill_rect(Rect::from_xywh(east - 0.8, 0.0, 4.9, EDGE).unwrap(), &paint, transform, None);
        paint.set_color_rgba8(112, 82, 52, 255);
        tile.fill_rect(Rect::from_xywh(east + 0.5, 0.0, 1.5, EDGE).unwrap(), &paint, transform, None);
        let mut timber = PathBuilder::new();
        for (a, b) in [(0.5, 8.0), (10.0, 17.5), (20.0, 27.5)] {
            timber.move_to(east + 1.24, a);
            timber.line_to(east + 3.48, b);
        }
        stroke(tile, &timber.finish().unwrap(), [152, 111, 66, 158], 0.92);
        if bent && !north && !south {
            // A cutwater throws an elongated shadow and splits surface
            // flow before the dark pile meets the deck's stringer.
            oval(tile, east + 7.0, 16.0, 8.0, 6.1, [17, 29, 32, 165], [17, 29, 32, 0]);
            for (offset, pigment) in [(0.0, [119, 117, 93, 255]), (2.0, [92, 91, 73, 255])] {
                let mut point = PathBuilder::new();
                point.move_to(east, 11.4 + offset);
                point.line_to(east + 4.7, 9.7 + offset);
                point.line_to(east + 7.1, 14.5 + offset);
                point.line_to(east + 6.9, 19.1 + offset);
                point.line_to(east, 20.5 + offset);
                point.close();
                paint.set_color(rgba(pigment));
                tile.fill_path(&point.finish().unwrap(), &paint, FillRule::Winding, transform, None);
            }
            let mut wake = PathBuilder::new();
            wake.move_to(east + 6.4, 9.1);
            wake.quad_to(east + 10.3, 10.2, east + 15.5, 11.2);
            wake.move_to(east + 7.9, 20.6);
            wake.quad_to(east + 11.9, 22.7, east + 19.7, 21.9);
            stroke(tile, &wake.finish().unwrap(), [132, 172, 166, 127], 0.65);
        }
    }
    if left < EDGE && left + width > 0.0 {
        // Fill bridge deck directly from our real weathered oak timber planks texture!
        let planks = art_pack::planks();
        let x0 = (left.max(0.0) * SCALE as f32).floor() as usize;
        let x1 = ((left + width).min(EDGE) * SCALE as f32).ceil() as usize;
        let data = tile.data_mut();
        let offset_y = (boards & 255) as i32;
        for py in 0..SIZE {
            let row = py * SIZE;
            for px in x0..x1.min(SIZE) {
                let lx = px as f32 / SCALE as f32;
                let norm = ((lx - left) / width).clamp(0.0, 1.0);
                // Subtle wheel-rut dust streaks along the deck + sunlit west rail edge
                let rut = (1.0 - ((norm - 0.30).abs() / 0.12).min(1.0))
                    .max(1.0 - ((norm - 0.70).abs() / 0.12).min(1.0));
                let edge_shade = if norm < 0.06 { 1.12 } else if norm > 0.94 { 0.80 } else { 1.0 };
                let s = planks.sample_u8(px as i32 * 2, py as i32 * 2 + offset_y);
                let r = (f32::from(s[0]) * edge_shade + rut * 22.0).clamp(0.0, 255.0) as u8;
                let g = (f32::from(s[1]) * edge_shade + rut * 19.0).clamp(0.0, 255.0) as u8;
                let b = (f32::from(s[2]) * edge_shade + rut * 13.0).clamp(0.0, 255.0) as u8;
                let di = (row + px) * 4;
                data[di..di + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
        let deck = Rect::from_xywh(left, 0.0, width, EDGE).unwrap();
        let _ = (COURSE, deck);
        for (end, active) in [(0.0, north), (EDGE - 3.6, south)] {
            if !active { continue; }
            // Dressed limestone bridge abutment lip & timber threshold beams
            paint.set_color_rgba8(68, 62, 52, 255);
            tile.fill_rect(Rect::from_xywh(left - 2.4, end, width + 4.8, 3.6).unwrap(), &paint, transform, None);
            paint.set_color_rgba8(168, 158, 132, 255);
            tile.fill_rect(Rect::from_xywh(left - 1.8, end + 0.4, width + 3.6, 2.3).unwrap(), &paint, transform, None);
            paint.set_color_rgba8(212, 202, 174, 235);
            tile.fill_rect(Rect::from_xywh(left - 1.4, end + 0.45, width + 2.8, 0.75).unwrap(), &paint, transform, None);
        }
    }
    // Chunky stone-and-timber side parapets with heavy corner posts
    for rail in [left, left + width] {
        if !(-2.4..=EDGE + 2.4).contains(&rail) { continue; }
        paint.set_color_rgba8(58, 52, 42, 255);
        tile.fill_rect(Rect::from_xywh(rail - 1.5, 0.0, 3.2, EDGE).unwrap(), &paint, transform, None);
        paint.set_color_rgba8(152, 140, 114, 255);
        tile.fill_rect(Rect::from_xywh(rail - 1.35, 0.0, 2.15, EDGE).unwrap(), &paint, transform, None);
        paint.set_color_rgba8(204, 192, 160, 230);
        tile.fill_rect(Rect::from_xywh(rail - 1.3, 0.0, 0.65, EDGE).unwrap(), &paint, transform, None);
        for y in [5.5, 16.0, 25.5] {
            paint.set_color_rgba8(64, 58, 48, 255);
            tile.fill_rect(Rect::from_xywh(rail - 1.4, y, 2.8, 2.2).unwrap(), &paint, transform, None);
            paint.set_color_rgba8(198, 188, 156, 240);
            tile.fill_rect(Rect::from_xywh(rail - 1.1, y + 0.25, 1.9, 1.4).unwrap(), &paint, transform, None);
        }
    }
}

fn rgba(c: [u8; 4]) -> Color { Color::from_rgba8(c[0], c[1], c[2], c[3]) }

fn oval(tile: &mut Pixmap, x: f32, y: f32, rx: f32, ry: f32, inner: [u8; 4], edge: [u8; 4]) {
    let path = PathBuilder::from_circle(0.0, 0.0, 1.0).unwrap();
    let mut paint = Paint::default();
    paint.shader = RadialGradient::new(Point::from_xy(-0.28, -0.35), Point::zero(), 1.0,
        vec![GradientStop::new(0.10, rgba(inner)), GradientStop::new(1.0, rgba(edge))],
        SpreadMode::Pad, Transform::identity()).unwrap();
    let transform = Transform::from_row(rx, 0.0, 0.0, ry, x, y).post_concat(scale());
    tile.fill_path(&path, &paint, FillRule::Winding, transform, None);
}

fn tree(tile: &mut Pixmap, x: f32, y: f32, r: f32) {
    // Grounded high-overhead circular shadow + multi-variety AoE2 oak & pine sprites!
    let seed = noise((x * 16.0) as i32, (y * 16.0) as i32, 0x51a7_3c29);
    let slot = (seed as usize) % 4;
    let is_pine = slot == 3;
    oval(
        tile,
        x + 2.2,
        y + 0.4,
        r * if is_pine { 1.15 } else { 1.48 },
        r * 0.72,
        [24, 42, 26, 155],
        [24, 42, 26, 0],
    );
    let trees = art_pack::prop_trees();
    let dest_h = (r * if is_pine { 4.0 } else { 3.45 } * SCALE as f32).max(18.0);
    let dest_w = dest_h * if is_pine { 0.80 } else { 1.02 };
    let flip = ((seed >> 4) & 1) != 0;
    let shift = (((seed >> 8) & 7) as f32 - 3.5) * 0.022;
    let tint = if is_pine {
        [0.95 + shift * 0.5, 1.02 + shift * 0.5, 0.95]
    } else {
        [1.02 + shift, 1.03 + shift * 0.6, 0.95]
    };
    art_pack::stamp_atlas_cell(
        tile,
        trees,
        slot * 128,
        128,
        x * SCALE as f32,
        (y + 1.5) * SCALE as f32,
        dest_w,
        dest_h,
        tint,
        0.0,
        flip,
    );
}

fn stroke(tile: &mut Pixmap, path: &Path, colour: [u8;4], width: f32) {
    let mut paint = Paint::default();
    paint.set_color(rgba(colour));
    let stroke = Stroke { width, line_cap: tiny_skia::LineCap::Round, ..Stroke::default() };
    tile.stroke_path(path, &paint, &stroke, scale(), None);
}
