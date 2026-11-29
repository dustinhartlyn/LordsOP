//! Blank-slate battlefield terrain stub (all old procedural battle terrain, Perlin grass,
//! mud roads, procedural hills, rivers, and reeds have been deleted).

use l2_sim::terrain::{Battlefield, DIM, id};
use l2_view::{Canvas, detail::SCALE, scene::*};
use tiny_skia::{Paint, Pixmap, Rect, Transform};

pub(crate) fn draw_field_detail(canvas: &mut Canvas, field: &Battlefield, cam: Camera) {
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
            let rgb = if c.terrain == id::WATER {
                [38, 72, 98]
            } else if (0x8c..=0x9f).contains(&c.gfx) {
                [136, 114, 84]
            } else if (0xe6..=0xf8).contains(&c.gfx) {
                [148, 128, 92]
            } else if c.terrain == id::WOODLAND {
                [44, 76, 46]
            } else if c.terrain == id::OBSTACLE {
                [108, 102, 90]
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
