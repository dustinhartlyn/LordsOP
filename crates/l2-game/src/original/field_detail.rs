//! Full-color meadow, woods, slopes, rivers and bridges for field battles.

mod landscape;

use std::cell::RefCell;

use l2_sim::terrain::{Battlefield, DIM};
use l2_view::{Canvas, detail::SCALE, scene::*};
use tiny_skia::{Color, FillRule, GradientStop, Paint, Path, PathBuilder, Pixmap, Point, RadialGradient, SpreadMode, Stroke, Transform};

use super::{art_pack, noise};
use landscape::{Kind, Land, field_border_at, paint_surface};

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
    let origin = ((mx * TILE as usize) as f32, (my * TILE as usize) as f32);
    // Pass 1 paints only seamless 3x ground & river surfaces; overhanging grand painted bridges,
    // 3D sunlit hedgerows, split-rail fences, oaks, pines, and ridge boulders are stamped unclipped
    // in back-to-front order in Pass 2 (`paint_props_overlay`).
    paint_surface(tile, land, origin);
}

fn paint_props_overlay(layer: &mut Pixmap, field: &Battlefield, cam: Camera) {
    let row_start = -2_i32;
    let row_end = VIEW_ROWS as i32 + 3;
    let col_start = -3_i32;
    let col_end = VIEW_COLS as i32 + 4;
    let s = SCALE as f32;
    let bprops = art_pack::prop_battle_props();

    // Pass 2a: Grand oil-painted Stone-and-Timber River Bridges (replaces old flat procedural decks!)
    let mut drawn_bridges: Vec<(usize, usize)> = Vec::new();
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
            if land.kind() != Kind::Bridge {
                continue;
            }
            let column = (land.frame() as usize - 0x8c) % 4;
            let start_x = mx_u.saturating_sub(column);
            // Walk north and south to find the exact full span of this bridge crossing
            let mut top_y = my_u;
            while top_y > 0 && Land::at(field, mx_u, top_y - 1).kind() == Kind::Bridge {
                top_y -= 1;
            }
            let mut bot_y = my_u;
            while bot_y + 1 < DIM && Land::at(field, mx_u, bot_y + 1).kind() == Kind::Bridge {
                bot_y += 1;
            }
            if drawn_bridges.contains(&(start_x, top_y)) {
                continue;
            }
            drawn_bridges.push((start_x, top_y));

            let cx_logical = ((start_x as i32 + 2 - cam.x as i32) * TILE) as f32;
            let y0_logical = ((top_y as i32 - cam.y as i32) * TILE) as f32 - 14.0;
            let y1_logical = ((bot_y as i32 + 1 - cam.y as i32) * TILE) as f32 + 14.0;
            let span_h = (y1_logical - y0_logical).max(76.0);
            let bridge_w = (span_h * 0.94).clamp(112.0, 152.0);
            // Soft cast water shadow beneath the eastern side of the stone-and-timber span
            oval(
                layer,
                cx_logical + 14.0,
                (y0_logical + y1_logical) * 0.5 + 4.0,
                bridge_w * 0.44,
                span_h * 0.46,
                [14, 28, 30, 145],
                [14, 28, 30, 0],
            );
            art_pack::stamp_atlas_cell(
                layer,
                bprops,
                0,
                256,
                cx_logical * s,
                y1_logical * s,
                bridge_w * s,
                span_h * s,
                [1.02, 1.0, 0.96],
                0.0,
                false,
            );
        }
    }

    // Pass 2b: Back-to-front painter's order for 3D farm hedgerows, split-rail wooden fences,
    // multi-tile AoE2 oaks/pines, and mossy limestone ridge outcrops!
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
                        let radius = 5.6 + ((hash >> 7) & 7) as f32 * 0.44;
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
                        tree(layer, ox + 16.0, oy + 18.0, 5.4);
                    }
                }
                Kind::Meadow => {
                    // Stamp continuous painted 3D sunlit farm hedgerows & wooden split-rail fences along field edges
                    let world_ox = (mx_u * TILE as usize) as f32;
                    let world_oy = (my_u * TILE as usize) as f32;
                    for &ly in &[6.0_f32, 16.0, 26.0] {
                        for &lx in &[6.0_f32, 18.0, 30.0] {
                            let Some(is_hedge) = field_border_at(land, lx, ly, world_ox + lx, world_oy + ly) else {
                                continue;
                            };
                            let sx = ox + lx;
                            let sy = oy + ly;
                            let hseed = noise(mx * 3 + (lx as i32 / 10), my * 3 + (ly as i32 / 10), 0x7b1d_4a29);
                            let flip = (hseed & 1) != 0;
                            if is_hedge {
                                oval(layer, sx + 1.5, sy + 2.5, 13.5, 4.8, [22, 36, 18, 124], [22, 36, 18, 0]);
                                let w = (26.0 + ((hseed >> 2) & 3) as f32 * 1.4) * s;
                                art_pack::stamp_atlas_cell(
                                    layer,
                                    bprops,
                                    1 * 256,
                                    256,
                                    sx * s,
                                    (sy + 4.0) * s,
                                    w,
                                    w,
                                    [1.02, 1.04, 0.96],
                                    0.0,
                                    flip,
                                );
                            } else {
                                oval(layer, sx + 1.2, sy + 2.0, 11.5, 2.8, [26, 36, 20, 88], [26, 36, 20, 0]);
                                let w = 24.0 * s;
                                art_pack::stamp_atlas_cell(
                                    layer,
                                    bprops,
                                    2 * 256,
                                    256,
                                    sx * s,
                                    (sy + 3.0) * s,
                                    w,
                                    w,
                                    [1.02, 1.0, 0.96],
                                    0.0,
                                    flip,
                                );
                            }
                        }
                    }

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

fn stroke(tile: &mut Pixmap, path: &Path, colour: [u8; 4], width: f32) {
    let mut paint = Paint::default();
    paint.set_color(rgba(colour));
    let stroke = Stroke { width, line_cap: tiny_skia::LineCap::Round, ..Stroke::default() };
    tile.stroke_path(path, &paint, &stroke, scale(), None);
}
