//! Blank-slate siege terrain stub (all old procedural siege ground, mud ditches,
//! procedural walls, galleries, gardens, and decks have been deleted).

use l2_sim::{siege::{self, code}, terrain::{Battlefield, DIM, id}};
use l2_view::{Canvas, detail::SCALE, scene::*};
use tiny_skia::{Paint, Pixmap, Rect, Transform};

pub(crate) fn draw_siege_detail(canvas: &mut Canvas, field: &Battlefield, cam: Camera, ground: Ground) {
    let stone = ground == Ground::Stone;
    let pw = (VIEW_COLS * TILE as usize * SCALE) as u32;
    let ph = (VIEW_ROWS * TILE as usize * SCALE) as u32;
    let mut pix = Pixmap::new(pw, ph).unwrap();
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);

    for row in 0..VIEW_ROWS {
        for col in 0..VIEW_COLS {
            let (mx, my) = (cam.x + col, cam.y + row);
            if mx >= DIM || my >= DIM {
                continue;
            }
            let c = field.at(mx, my);
            let kind = if c.tileset() == 0 {
                if stone {
                    siege::STRUCTURE_STONE[c.gfx as usize * 2]
                } else {
                    siege::STRUCTURE_WOOD[c.gfx as usize * 2]
                }
            } else {
                0
            };
            let rgb = if c.terrain == id::WATER || (c.tileset() != 0 && (0xa0..=0xe5).contains(&c.gfx)) {
                [38, 72, 98]
            } else if c.flags & siege::FLAG_KEEP != 0 || kind == code::KEEP {
                if stone { [146, 142, 132] } else { [138, 106, 72] }
            } else if c.flags & siege::FLAG_WALL != 0 || kind == code::WALL {
                if stone { [126, 122, 114] } else { [112, 82, 52] }
            } else if c.flags & siege::FLAG_DRAWBRIDGE != 0 || kind == code::DRAWBRIDGE {
                [148, 118, 78]
            } else if c.surface == siege::SURFACE_RAMPART_WALK {
                if stone { [108, 106, 98] } else { [96, 74, 52] }
            } else {
                [76, 110, 60]
            };
            let mut paint = Paint::default();
            paint.set_color_rgba8(rgb[0], rgb[1], rgb[2], 255);
            if let Some(r) = Rect::from_xywh(
                (col * TILE as usize) as f32,
                (row * TILE as usize) as f32,
                TILE as f32,
                TILE as f32,
            ) {
                pix.fill_rect(r, &paint, t, None);
            }
        }
    }
    canvas.blit_detail_opaque(pix.data(), pw as usize, ORIGIN_X, ORIGIN_Y, FIELD_CLIP);
}
