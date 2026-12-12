//! Painterly seasonal medieval valley panorama for the standalone Village workforce planner.

use l2_kingdom::tables::{Commodity, Season, Weather};
use l2_view::{detail::SCALE, village as vill, Canvas, Clip};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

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
    let src = crate::original::art_pack::village_panorama();
    let sw = src.width;
    let sh = src.height;
    let rgba = &src.rgba;
    let data = pix.data_mut();

    let snow = scene.season == Season::Winter || scene.weather == Some(Weather::Frost);
    let autumn = !snow && scene.season == Season::Autumn;
    let summer = !snow && scene.season == Season::Summer;
    let rain = !snow && matches!(scene.weather, Some(Weather::Storms | Weather::Flooding));
    let drought = !snow && scene.weather == Some(Weather::Drought);

    let inv_pw = 1.0 / pw.max(1) as f32;
    let inv_ph = 1.0 / ph.max(1) as f32;

    for py in 0..ph {
        let v = (py as f32 + 0.5) * inv_ph;
        let sy = (v * (sh - 1) as f32).clamp(0.0, (sh - 1) as f32);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;
        let row0 = y0 * sw;
        let row1 = y1 * sw;
        let dst_row = py * pw;

        for px in 0..pw {
            let u = (px as f32 + 0.5) * inv_pw;
            let sx = (u * (sw - 1) as f32).clamp(0.0, (sw - 1) as f32);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;

            let i00 = (row0 + x0) * 4;
            let i10 = (row0 + x1) * 4;
            let i01 = (row1 + x0) * 4;
            let i11 = (row1 + x1) * 4;
            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;

            let mut r = rgba[i00] as f32 * w00
                + rgba[i10] as f32 * w10
                + rgba[i01] as f32 * w01
                + rgba[i11] as f32 * w11;
            let mut g = rgba[i00 + 1] as f32 * w00
                + rgba[i10 + 1] as f32 * w10
                + rgba[i01 + 1] as f32 * w01
                + rgba[i11 + 1] as f32 * w11;
            let mut b = rgba[i00 + 2] as f32 * w00
                + rgba[i10 + 2] as f32 * w10
                + rgba[i01 + 2] as f32 * w01
                + rgba[i11 + 2] as f32 * w11;

            if snow {
                // Frosty winter atmosphere & snow-dusted hillside/roofs
                let luma = (r * 0.30 + g * 0.59 + b * 0.11) / 255.0;
                let frost = (0.34 + luma * 0.34).clamp(0.28, 0.72);
                r = r * (1.0 - frost) + 216.0 * frost;
                g = g * (1.0 - frost) + 228.0 * frost;
                b = b * (1.0 - frost) + 240.0 * frost;
            } else if autumn {
                // Warm golden-amber autumn foliage shift
                let green_excess = (g - r * 0.85).max(0.0);
                r = (r * 1.07 + green_excess * 0.38).min(255.0);
                g = (g * 0.96 + green_excess * 0.08).min(255.0);
                b *= 0.86;
            } else if summer {
                // Warm sunlit summer clarity
                r = (r * 1.04).min(255.0);
                g = (g * 1.03).min(255.0);
                b = (b * 0.96).min(255.0);
            }

            if drought {
                r = (r * 1.10 + 8.0).min(255.0);
                g = (g * 0.98).min(255.0);
                b *= 0.80;
            } else if rain {
                let luma = r * 0.30 + g * 0.59 + b * 0.11;
                r = r * 0.65 + luma * 0.25;
                g = g * 0.68 + luma * 0.26;
                b = (b * 0.76 + luma * 0.28 + 8.0).min(255.0);
            }

            // Gentle edge vignette so the panorama settles naturally inside the dark-oak atlas frame
            let vx = (u - 0.5) * 2.0;
            let vy = (v - 0.5) * 2.0;
            let vig = (1.0 - 0.14 * (vx * vx * 0.8 + vy * vy).min(1.4)).clamp(0.76, 1.0);

            let o = (dst_row + px) * 4;
            data[o] = (r * vig).clamp(0.0, 255.0) as u8;
            data[o + 1] = (g * vig).clamp(0.0, 255.0) as u8;
            data[o + 2] = (b * vig).clamp(0.0, 255.0) as u8;
            data[o + 3] = 255;
        }
    }

    // Refined gilded map pins marking which county industry sites exist in this valley
    let t = Transform::from_scale(SCALE as f32, SCALE as f32);
    let mut pin = |x: f32, y: f32, fill: [u8; 4]| {
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        if let Some(sh) = PathBuilder::from_circle(x + 0.9, y + 1.2, 5.4) {
            paint.set_color_rgba8(18, 12, 8, 165);
            pix.fill_path(&sh, &paint, FillRule::Winding, t, None);
        }
        if let Some(outer) = PathBuilder::from_circle(x, y, 5.0) {
            paint.set_color_rgba8(226, 186, 102, 245);
            pix.fill_path(&outer, &paint, FillRule::Winding, t, None);
            paint.set_color_rgba8(42, 26, 12, 235);
            pix.stroke_path(&outer, &paint, &Stroke { width: 0.9, ..Stroke::default() }, t, None);
        }
        if let Some(inner) = PathBuilder::from_circle(x, y, 3.3) {
            paint.set_color_rgba8(fill[0], fill[1], fill[2], fill[3]);
            pix.fill_path(&inner, &paint, FillRule::Winding, t, None);
        }
        if let Some(hi) = PathBuilder::from_circle(x - 1.0, y - 1.0, 1.1) {
            paint.set_color_rgba8(255, 248, 224, 210);
            pix.fill_path(&hi, &paint, FillRule::Winding, t, None);
        }
    };
    if scene.resources[Commodity::Iron.index()] {
        pin(295.0, 59.0, [132, 142, 158, 255]);
    }
    if scene.resources[Commodity::Stone.index()] {
        pin(314.0, 48.0, [188, 182, 168, 255]);
    }
    if scene.resources[Commodity::Wood.index()] {
        pin(340.0, 34.0, [86, 134, 64, 255]);
    }
    if scene.resources[Commodity::Weapons.index()] {
        pin(326.0, 92.0, [216, 114, 42, 255]);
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
