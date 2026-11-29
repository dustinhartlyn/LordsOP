//! Blank-slate campaign map terrain stub (all old procedural terrain, Perlin snow,
//! procedural roads, fields, and vector buildings have been deleted).

use l2_formats::maps::MapSlot;
use l2_kingdom::map::{self, flags, CampaignMap, MAP_DIM, MAP_TILES};
use l2_view::campaign::{self, Fog, Lattice, Overrides, Viewport, Zoom};
use l2_view::detail::SCALE;
use l2_view::Canvas;
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Transform};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Key {
    pub slot: usize,
    pub zoom: u8,
    pub view: Viewport,
    pub turn: u32,
    pub season: u8,
    pub fields: u64,
    pub castles: u64,
    pub sites: u64,
    pub fog: u64,
}

pub(super) struct Cache {
    key: Key,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    cache: &mut Option<Cache>,
    canvas: &mut Canvas,
    key: Key,
    zoom: &Zoom,
    slot: &MapSlot<'_>,
    lattice: &Lattice,
    map: &CampaignMap,
    _graphics: &Overrides,
    fog: Fog<'_>,
) {
    let _ = slot;
    *cache = Some(Cache { key });
    canvas.enable_detail();

    let clip = zoom.clip();
    let w = (clip.x1 - clip.x0).max(1) as usize;
    let h = (clip.y1 - clip.y0).max(1) as usize;
    let mut pix = Pixmap::new((w * SCALE) as u32, (h * SCALE) as u32).unwrap();
    // Neutral blank slate background (zero old procedural terrain!)
    pix.fill(Color::from_rgba8(24, 30, 36, 255));

    let s = SCALE as f32;
    let t = Transform::from_scale(s, s);
    let hp = zoom.half_pitch as f32;
    let rs = zoom.row_step as f32;
    let winter = campaign::season_slot(key.season) == 3;

    for (row, col) in campaign::visible_cells(key.view, zoom) {
        let (sx, sy) = campaign::cell_to_screen(key.view, zoom, row, col);
        let ox = (sx - clip.x0) as f32;
        let oy = (sy - clip.y0) as f32;
        let Some((tx, ty)) = campaign::cell_to_tile(row, col) else {
            continue;
        };
        if tx >= MAP_DIM || ty >= MAP_DIM {
            continue;
        }
        let idx = map::index(tx as u8, ty as u8);
        if idx >= MAP_TILES {
            continue;
        }
        let hidden = fog.is_some_and(|f| f(tx, ty));
        let rgb = if hidden {
            [18, 22, 26]
        } else {
            let f = map.flags[idx];
            let terr = map.terrain[idx];
            let bank = map.bank[idx] & map::BANK_SELECTOR;
            let _ = lattice;
            if map.county[idx] == 0 || f & flags::NO_COUNTY != 0 {
                [38, 66, 92]
            } else if f & flags::CASTLE != 0 {
                [136, 132, 124]
            } else if f & flags::SETTLEMENT != 0 {
                [146, 114, 78]
            } else if f & flags::ROAD != 0 {
                [144, 122, 88]
            } else if f & flags::FARMLAND != 0 {
                if terr == 0 {
                    [110, 104, 82]
                } else if (0x0f..=0x16).contains(&terr) {
                    [74, 118, 62]
                } else {
                    [154, 132, 74]
                }
            } else if f & flags::ROUGH != 0 && bank == map::BANK_MOUNTAIN {
                if winter { [168, 178, 186] } else { [108, 102, 88] }
            } else if f & flags::ROUGH != 0 {
                if winter { [72, 92, 86] } else { [46, 78, 48] }
            } else if winter {
                [214, 222, 228]
            } else {
                [76, 108, 62]
            }
        };

        let mut pb = PathBuilder::new();
        pb.move_to(ox + hp, oy);
        pb.line_to(ox + hp * 2.0, oy + rs);
        pb.line_to(ox + hp, oy + rs * 2.0);
        pb.line_to(ox, oy + rs);
        pb.close();
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color_rgba8(rgb[0], rgb[1], rgb[2], 255);
            pix.fill_path(&path, &paint, FillRule::Winding, t, None);
        }
    }

    canvas.blit_detail_opaque(pix.data(), w * SCALE, clip.x0, clip.y0, clip);
}
