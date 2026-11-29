//! Blank-slate village panorama stub (old village-panorama.qoi & procedural settlement deleted).

use l2_kingdom::tables::{Commodity, Season, Weather};
use l2_view::{Canvas, Clip, detail::SCALE, village as vill};
use tiny_skia::{Color, Pixmap, Rect, Paint, Transform};

const W: i32 = vill::SCENE_W;
const H: i32 = super::SCENE_BOTTOM - super::SCENE_TOP;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Scene {
    season: Season,
    weather: Option<Weather>,
    resources: [bool; 4],
}

pub(super) fn draw(
    canvas: &mut Canvas,
    top: i32,
    season: u8,
    weather: Option<Weather>,
    resources: [bool; 4],
) {
    let scene = Scene {
        season: Season::from_index(season).unwrap_or(Season::Spring),
        weather,
        resources,
    };
    let image = paint(scene);
    canvas.blit_detail_opaque(
        image.data(),
        image.width() as usize,
        vill::SCENE_X,
        top,
        Clip::new(vill::SCENE_X, top, vill::SCENE_X + W, top + H),
    );
}

fn paint(scene: Scene) -> Pixmap {
    let pw = (W as usize) * SCALE;
    let ph = (H as usize) * SCALE;
    let mut pix = Pixmap::new(pw as u32, ph as u32).unwrap();
    let snow = scene.season == Season::Winter || scene.weather == Some(Weather::Frost);
    let bg = if snow {
        Color::from_rgba8(62, 74, 84, 255)
    } else {
        Color::from_rgba8(44, 52, 42, 255)
    };
    pix.fill(bg);

    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let mut marker = |x: f32, y: f32, c: [u8; 4]| {
        if let Some(r) = Rect::from_xywh(x - 6.0, y - 6.0, 12.0, 12.0) {
            let mut paint = Paint::default();
            paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
            pix.fill_rect(r, &paint, t, None);
        }
    };
    if scene.resources[Commodity::Iron.index()] {
        marker(295.0, 59.0, [186, 152, 92, 255]);
    }
    if scene.resources[Commodity::Stone.index()] {
        marker(308.0, 48.0, [164, 160, 148, 255]);
    }
    if scene.resources[Commodity::Wood.index()] {
        marker(328.0, 64.0, [128, 92, 58, 255]);
    }
    if scene.resources[Commodity::Weapons.index()] {
        marker(322.0, 89.0, [202, 118, 52, 255]);
    }
    pix
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panorama_is_opaque_at_native_resolution() {
        let image = paint(Scene { season: Season::Spring, weather: None, resources: [true; 4] });
        assert_eq!(image.width(), W as u32 * SCALE as u32);
        assert_eq!(image.height(), H as u32 * SCALE as u32);
        assert!(image.data().chunks_exact(4).all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn frost_and_resources_change_the_illustration() {
        let base = Scene { season: Season::Summer, weather: None, resources: [false; 4] };
        let summer = paint(base);
        let frost = paint(Scene { weather: Some(Weather::Frost), ..base });
        let mining = paint(Scene { resources: [false, true, false, false], ..base });
        let scale = SCALE as u32;
        assert_ne!(summer.pixel(50 * scale, 77 * scale), frost.pixel(50 * scale, 77 * scale));
        assert_ne!(summer.pixel(295 * scale, 59 * scale), mining.pixel(295 * scale, 59 * scale));
    }
}
