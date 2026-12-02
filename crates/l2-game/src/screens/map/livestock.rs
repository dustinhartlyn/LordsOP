//! Painted isometric grazing cattle and sheep herds inside active campaign
//! pastures (`prop-camp-livestock.qoi` cells 0..4), with gentle grazing motion
//! and grounded contact shadows.
//!
//! Each distinct `(cell, size, flip)` herd sprite (with its soft contact shadow
//! baked in) is lazily rasterized once into a thread-local cache so scrolling
//! blits every visible pasture with zero heap allocations and zero resampling.

use std::cell::RefCell;

use l2_view::campaign::{self, Viewport, Zoom};
use l2_view::detail::SCALE;
use l2_view::{Canvas, Clip};
use tiny_skia::{Color, FillRule, GradientStop, Paint, PathBuilder, Pixmap, Point, RadialGradient, SpreadMode, Transform};

use crate::original::art_pack;

const SPRITE_W: usize = 28;
const SPRITE_H: usize = 26;
const FOOT_OFFSET_Y: i32 = (SPRITE_H as i32) - 3;

type HerdKey = (usize, u8, bool);

thread_local! {
    static HERD_CACHE: RefCell<Vec<(HerdKey, Pixmap)>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn visible<'a>(
    screen: &'a super::MapScreen,
    ctx: &'a crate::screen::Ctx,
) -> impl Iterator<Item = ((usize, usize), u8)> + 'a {
    let map = &ctx.game.kingdom.campaign.map;
    campaign::visible_cells(screen.view, &screen.zoom).filter_map(move |(row, col)| {
        let (x, y) = campaign::cell_to_tile(row, col)?;
        let i = l2_kingdom::map::index(x as u8, y as u8);
        let terrain = map.terrain[i];
        (matches!(terrain, 0x10..=0x12 | 0x14..=0x16)
            && map.flags[i] & l2_kingdom::map::flags::FARMLAND != 0
            && !ctx.game.hides_tile(i))
        .then_some(((x, y), terrain))
    })
}

pub(super) fn draw(
    canvas: &mut Canvas,
    view: Viewport,
    zoom: &Zoom,
    tile: (usize, usize),
    terrain: u8,
    tick: u32,
    clip: Clip,
) {
    if !canvas.has_detail() || zoom.set != 0 {
        return;
    }
    let Some((cx, cy)) = campaign::tile_centre(view, zoom, tile.0, tile.1) else {
        return;
    };
    let dense = matches!(terrain, 0x12 | 0x16);
    let seed = (tile.0 as u32).wrapping_mul(0x9e37_79b1) ^ (tile.1 as u32).wrapping_mul(0x85eb_ca6b);

    // Place 1 or 2 gentle grazing livestock groups inside the fenced pasture diamond
    let groups: &[(f32, f32, usize, u8, bool)] = if dense {
        match seed % 3 {
            0 => &[(-9.0, 2.0, 0, 20, false), (10.0, 5.0, 2, 18, true)],
            1 => &[(-8.0, 4.0, 2, 19, false), (9.0, 2.0, 3, 19, false)],
            _ => &[(-9.0, 3.0, 3, 19, true), (9.0, 4.0, 0, 19, false)],
        }
    } else {
        match seed % 4 {
            0 => &[(0.0, 3.0, 0, 20, false)],
            1 => &[(1.0, 3.0, 2, 19, true)],
            2 => &[(-1.0, 3.0, 3, 19, false)],
            _ => &[(0.0, 3.0, 1, 16, (seed & 8) != 0)],
        }
    };

    let pw = SPRITE_W * SCALE;
    HERD_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        for (gi, &(dx, dy, cell, sz_log, flip)) in groups.iter().enumerate() {
            let key: HerdKey = (cell, sz_log, flip);
            let idx = if let Some(pos) = cache.iter().position(|(k, _)| *k == key) {
                pos
            } else {
                cache.push((key, render_herd(cell, f32::from(sz_log), flip)));
                cache.len() - 1
            };
            // Very slow, calm pasture wander (never jittery!)
            let phase = (tick as f32 * 0.04 + (seed as f32 * 0.001) + gi as f32 * 2.1).sin();
            let fx = cx + (dx + phase * 1.4).round() as i32;
            let fy = cy + (dy + 6.0).round() as i32;
            canvas.blit_detail(
                cache[idx].1.data(),
                pw,
                fx - (SPRITE_W as i32) / 2,
                fy - FOOT_OFFSET_Y,
                clip,
            );
        }
    });
}

fn render_herd(cell: usize, sz_log: f32, flip: bool) -> Pixmap {
    let pw = (SPRITE_W * SCALE) as u32;
    let ph = (SPRITE_H * SCALE) as u32;
    let mut pix = Pixmap::new(pw, ph).unwrap();
    let s = SCALE as f32;
    let img = art_pack::prop_camp_livestock();
    let px = (SPRITE_W as f32 * 0.5) * s;
    let py = (FOOT_OFFSET_Y as f32) * s;
    let sz = sz_log * s;
    draw_shadow(&mut pix, px + 1.5 * s, py - 2.0 * s, sz * 0.38, sz * 0.14);
    art_pack::stamp_atlas_cell(
        &mut pix,
        img,
        cell * 256,
        256,
        px,
        py,
        sz,
        sz,
        [1.0, 1.0, 0.96],
        0.0,
        flip,
    );
    pix
}

fn draw_shadow(pix: &mut Pixmap, cx: f32, cy: f32, rx: f32, ry: f32) {
    let Some(path) = PathBuilder::from_circle(0.0, 0.0, 1.0) else { return };
    let origin = Point::zero();
    let paint = Paint {
        shader: RadialGradient::new(
            origin,
            origin,
            1.0,
            vec![
                GradientStop::new(0.0, Color::from_rgba8(22, 28, 16, 100)),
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
