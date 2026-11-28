use l2_view::campaign::{self, Zoom};
use l2_view::detail::SCALE;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};

use crate::original::art_pack;
use super::{hash, lerp, mix, noise, ramp, shade, Band, Parcel, Pigments, Point, Rgb, Setting, Site, Surface, Works};

fn blend_rgb(base: Rgb, tex: [f32; 3], t: f32) -> Rgb {
    [
        (f32::from(base[0]) * (1.0 - t) + tex[0] * t).clamp(0.0, 255.0) as u8,
        (f32::from(base[1]) * (1.0 - t) + tex[1] * t).clamp(0.0, 255.0) as u8,
        (f32::from(base[2]) * (1.0 - t) + tex[2] * t).clamp(0.0, 255.0) as u8,
    ]
}

fn tint_sample(tex: [f32; 3], tint: [f32; 3]) -> [f32; 3] {
    [
        (tex[0] * tint[0]).clamp(0.0, 255.0),
        (tex[1] * tint[1]).clamp(0.0, 255.0),
        (tex[2] * tint[2]).clamp(0.0, 255.0),
    ]
}

fn add_detail(base: Rgb, delta: [f32; 3], strength: f32) -> Rgb {
    [
        (f32::from(base[0]) + delta[0] * strength).clamp(0.0, 255.0) as u8,
        (f32::from(base[1]) + delta[1] * strength).clamp(0.0, 255.0) as u8,
        (f32::from(base[2]) + delta[2] * strength).clamp(0.0, 255.0) as u8,
    ]
}

pub(super) struct Painter<'a> {
    image: &'a mut Pixmap,
    transform: Transform,
    season: usize,
    far: bool,
}

const CREAM: Rgb = [220, 203, 161];
const MASON: Rgb = [166, 151, 116];
const SHADE: Rgb = [104, 102, 87];
const INK: Rgb = [68, 70, 61];
const TIMBER: Rgb = [107, 79, 52];
const CLAY: Rgb = [155, 62, 38];
const SLATE: Rgb = [57, 85, 107];
const SNOW: Rgb = [228, 237, 231];
pub(super) const CROWN_MARGIN: i32 = 20;

const GRASS: [[Rgb; 3]; 4] = [
    [[70, 114, 42], [126, 158, 58], [170, 166, 74]],
    [[74, 116, 40], [134, 160, 56], [176, 164, 70]],
    [[90, 106, 44], [140, 138, 56], [172, 142, 66]],
    [[98, 96, 76], [138, 130, 102], [166, 152, 120]],
];

const LEAVES: [[Rgb; 3]; 4] = [
    [[35, 62, 38], [60, 96, 46], [107, 133, 61]],
    [[33, 62, 34], [65, 104, 44], [120, 141, 62]],
    [[47, 63, 34], [88, 101, 44], [149, 128, 62]],
    [[26, 49, 43], [54, 82, 65], [110, 140, 112]],
];

fn unit(bits: u32) -> f32 {
    (bits & 255) as f32 * (1.0 / 255.0)
}

fn append_polygon(path: &mut PathBuilder, points: &[Point]) {
    path.move_to(points[0].0, points[0].1);
    for &(x, y) in &points[1..] {
        path.line_to(x, y);
    }
    path.close();
}

pub(super) fn terrain(
    setting: Setting, works: Works, colors: &Pigments, (u, v): Point, seed: u32, season: usize, near: bool,
) -> Surface {
    let (x, y) = (u - v, u + v);
    let [grass_dark, grass_mid, grass_dry] = GRASS[season];
    let shoreline = 1.0 - ramp(setting.coast, 0.32, 0.78);
    let reach = noise(u * 0.37 + 8.0, v * 0.31, seed ^ 0x804);
    let knolls = noise(u * 0.72 - v * 0.14, v * 0.62 + u * 0.12, seed ^ 0x474);
    let landform = reach * 0.64 + knolls * 0.36;
    let tended = ramp(setting.tended, 0.018, 0.31);
    let outcrop = (1.0 - 1.0 / (1.0 + setting.rock * 1.45)) * shoreline;
    let (along, across) = (u * 1.38 + v * 0.76, v * 1.54 - u * 0.66);
    let bedding = if outcrop > 0.07 {
        noise(along * 0.46 + 0.72, across * 1.56 + knolls * 0.67, seed ^ 0x881)
    } else {
        0.5
    };
    // Continuous shelves with short scarps above longer aprons of scree.
    let shelf = ramp(bedding, 0.28, 0.57);
    let crown = outcrop * outcrop * (0.33 + landform * 0.71 + shelf * 0.54);
    let elevation = shoreline * landform * (0.19 - tended * 0.09) + crown - setting.coast * 0.10;
    let rock = ramp(outcrop, 0.14, 0.54) * ramp(bedding * 0.59 + outcrop * 0.41, 0.26, 0.67);

    let sod = noise(x * 1.91 + y * 0.42, y * 2.5 + reach, seed ^ 0xf91);
    let dry = ramp(landform * 0.58 + sod * 0.42, 0.48, 0.76) * (1.0 - tended * 0.43);
    let dark = ramp((1.0 - landform) * 0.59 + sod * 0.41, 0.45, 0.73);
    let mut pigment = mix(mix(grass_mid, grass_dark, dark * 0.42), grass_dry, dry * 0.38);
    let grain = if near { noise(x * 7.8 - y * 2.15, y * 8.6 + sod, seed ^ 0x4d3) } else { sod };
    // Full-RGB sunlit AoE2 meadow turf texture (crisp at both near & far zoom!)
    let grass_tint = match season {
        0 => [1.06, 1.08, 0.94],
        1 => [1.14, 1.08, 0.88],
        2 => [1.26, 1.02, 0.72],
        _ => [0.92, 0.96, 0.96],
    };
    let grass_tex = tint_sample(art_pack::grass().sample_f32(x * 84.0, y * 84.0), grass_tint);
    let grass_mix = (if near { 0.76 } else { 0.56 }) * (1.0 - rock);
    pigment = blend_rgb(pigment, grass_tex, grass_mix);
    if near {
        let meadow = ramp(grain * 0.54 + sod * 0.46, 0.36, 0.74) * (1.0 - rock);
        pigment = mix(pigment, grass_dark, meadow * 0.16);
    }
    if rock > 0.0 {
        let slab = noise(along * 2.67, across * 3.28 + bedding, seed ^ 0x7ef1);
        let warp = noise(along * 0.82, across * 1.37, seed ^ 0xb5a7);
        let face = across * (2.4 + warp * 1.63) + along * 0.72 + slab * 0.43;
        let layer = face.rem_euclid(1.0);
        let exposed_bed = ramp(slab * 0.64 + bedding * 0.36, 0.30, 0.69);
        let bedding_joint = (1.0 - ramp(layer.min(1.0 - layer), 0.029, 0.19)) * exposed_bed;
        let lip = ramp(layer, 0.05, 0.23) * (1.0 - ramp(layer, 0.27, 0.55)) * exposed_bed;
        let base = mix(shade(colors.rock, -36.0), shade(colors.rock, 26.0),
            ramp(slab * 0.55 + bedding * 0.45, 0.28, 0.80));
        let rock_d = art_pack::rock().detail(x * 68.0, y * 68.0);
        let strata = add_detail(shade(base, lip * 34.0 - bedding_joint * 30.0), rock_d, if near { 0.88 } else { 0.45 });
        let exposed = ramp(rock + (slab - 0.5) * 0.22, 0.13, 0.51);
        pigment = mix(pigment, strata, exposed);
    }

    let woodland = setting.wood * shoreline;
    let stand = if woodland > 0.08 {
        ramp(woodland + (sod - 0.50) * 0.37 + (knolls - 0.50) * 0.23, 0.17, 0.80)
    } else {
        0.0
    };
    if season == 3 {
        // Crisp sunlit winter snowfields with sculpted sastrugi drift ridges,
        // cool blue-violet leeward shadows, and sharp frosty turf/rock transitions.
        let drift = noise(x * 0.86 + y * 0.48, y * 1.72 + reach, seed ^ 0x2e7);
        let micro_edge = if near { noise(x * 8.4 - y * 3.1, y * 9.2 + sod, seed ^ 0x91e3) } else { sod };
        let lee = ramp(stand, 0.05, 0.31) * (1.0 - ramp(stand, 0.36, 0.64));
        let weather = drift * 0.60 + sod * 0.24 + micro_edge * 0.16 + lee * 0.14
            - rock * (0.14 + (1.0 - shelf) * 0.20) - tended * 0.12;
        // Tighter ramp so snowdrift edges look crisp & sculpted instead of blurry grey blobs!
        let cover = ramp(weather, 0.34, 0.43);
        let sunlit_snow = [242, 246, 250];
        let shadow_snow = [174, 192, 212];
        let crest = ramp(weather + (landform - 0.5) * 0.28, 0.36, 0.66);
        let mut crust = mix(shadow_snow, sunlit_snow, crest);
        if near {
            let sastrugi = noise(x * 4.2 + y * 9.8, y * 24.0, seed ^ 0xed29) - 0.5;
            let rock_g = art_pack::rock().detail(x * 74.0, y * 74.0);
            let lip = ramp(cover, 0.12, 0.48) * (1.0 - ramp(cover, 0.56, 1.0));
            crust = add_detail(
                shade(crust, sastrugi * 24.0 - lip * 32.0),
                rock_g,
                0.28,
            );
        }
        pigment = mix(pigment, crust, cover);
    }
    let litter = mix(LEAVES[season][0], shade(colors.pine, 17.0), ramp(sod, 0.24, 0.73));
    pigment = mix(pigment, litter, stand * if near { 0.76 } else { 0.94 });
    let lift = elevation.max(0.0) * 0.075 + crown * 0.37 / (1.0 + crown * 1.52);
    // Only occasional natural saplings in untended damp hollows (no noisy scatter dots).
    let scrub = if near && woodland < 0.12 {
        let hollow = (1.0 - knolls) * 0.58 + sod * 0.42;
        ramp(hollow, 0.56, 0.74) * 0.22 * shoreline * (1.0 - tended) * (1.0 - rock)
    } else { 0.0 };
    let mut surface = Surface { pigment, elevation, canopy: stand.max(scrub), lift };
    if works.foundation.is_some() || works.road.is_some() || works.tracks != 0 {
        grade_works(works, &mut surface, (u, v), (landform, sod, grain), colors.rock, seed, season);
    }
    surface
}

fn texture_fleck(x: f32, y: f32, seed: u32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let key = hash(ix as i32, iy as i32, seed);
    if key & 3 == 0 {
        return 0.0;
    }
    let a = x - ix - (0.26 + unit(key >> 9) * 0.47);
    let b = y - iy - (0.32 + unit(key >> 17) * 0.36);
    let edge = (a + b * 0.47).abs() * 1.42 + b.abs();
    let profile = 1.0 - ramp(edge, 0.08, 0.32);
    profile * if b < 0.0 { 19.0 } else { -23.0 }
}

fn earth(season: usize) -> [Rgb; 3] {
    if season == 3 { [[98, 92, 76], [142, 124, 98], [174, 154, 120]] }
    else { [[108, 88, 54], [168, 134, 82], [202, 168, 110]] }
}

fn level(surface: &mut Surface, grade: f32, amount: f32) {
    surface.elevation = lerp(surface.elevation, grade, amount);
    surface.lift *= (1.0 - amount) * (1.0 - amount);
}

fn grade_works(
    works: Works, surface: &mut Surface, (u, v): Point, (landform, sod, grain): (f32, f32, f32), stone: Rgb,
    seed: u32, season: usize,
) {
    let (s, t) = (u - (u + 0.5).floor(), v - (v + 0.5).floor());
    let grade = 0.039 + landform * 0.10;
    let [ditch, loam, gravel] = earth(season);
    if let Some(joins) = works.foundation {
        let edge = |side: u32, distance: f32| if joins & (1u8 << side) == 0u8 { distance } else { 1.0 };
        let a = edge(1, 0.5 - s).min(edge(3, s + 0.5));
        let b = edge(2, 0.5 - t).min(edge(0, t + 0.5));
        let inset = a.min(b) - (0.26 - a.max(b)).max(0.0) * 0.58;
        level(surface, grade, ramp(inset, 0.0, 0.17));
        surface.canopy *= 1.0 - ramp(inset, 0.0, 0.15);
        let wear = texture_fleck((u - v) * 19.0, (u + v) * 14.0, seed ^ 0x30b);
        let worn = ramp(inset, 0.054 + grain * 0.13, 0.28 + sod * 0.064);
        let courtyard = shade(mix(loam, gravel, sod * 0.68), (grain - 0.5) * 13.0 + wear);
        surface.pigment = mix(surface.pigment, courtyard, worn * 0.94);
    }

    if works.tracks == 0 && works.road.is_none() {
        return;
    }
    // Bend within each cell but keep the existing edge mouths (also used by
    // bridges, gates and fields). Width and ground material are world-space
    // fields rather than new strokes ending at every mouth.
    let wander = (noise(u * 1.66 + 7.0, v * 1.53, seed ^ 0x46f) - 0.5) * 0.17;
    let bend = (wander * ramp(0.5 - t.abs(), 0.016, 0.21),
        wander * ramp(0.5 - s.abs(), 0.016, 0.21));
    for (links, main) in [(Some(works.tracks).filter(|&bits| bits != 0), false), (works.road, true)] {
        let Some(links) = links else { continue };
        let flex = if main { 1.0 } else { 0.45 };
        let (distance, transverse) =
            lane_distance(links, (s, t), (t + bend.1 * flex, s - bend.0 * flex));
        let width = (if main { 0.112 } else { 0.042 }) + (sod - 0.5) * 0.024 + (grain - 0.5) * 0.010;
        let reach = width + if main { 0.24 } else { 0.12 };
        if distance >= reach {
            continue;
        }
        let rise = ramp(surface.elevation - grade, 0.060, 0.50);
        let outer = width + if main { 0.058 + rise * 0.14 } else { 0.030 + rise * 0.06 };
        let excavation = 1.0 - ramp(distance, width * 0.92, outer);
        level(surface, grade, excavation);
        surface.canopy *= ramp(distance, width + 0.020, outer + 0.040);
        let face = ramp(distance, width * 0.76, width + 0.040) * (1.0 - ramp(distance, outer - 0.045, outer));
        let bank = shade(mix(ditch, stone, rise * 0.72), (grain - 0.5) * 26.0);
        surface.pigment = mix(surface.pigment, bank, face * lerp(0.28, 0.78, rise));
        if season == 3 {
            let drift = ramp(distance, width + 0.017, width + 0.060)
                * (1.0 - ramp(distance, width + 0.065, width + 0.115));
            let deposit = ramp(sod * 0.72 + grain * 0.28 + transverse * 0.32, 0.37, 0.70);
            surface.pigment = mix(surface.pigment, shade(SNOW, -13.0 + grain * 12.0), drift * deposit * (1.0 - rise * 0.59));
        }
        let tread = (1.0 - ramp(distance, width * 0.54, width + 0.032)) * if main { 0.96 } else { 0.68 };
        let rut = (1.0 - ramp((transverse.abs() - width * 0.46).abs(), 0.010, 0.028))
            * ramp(sod, 0.30, 0.68);
        let crown_lit = 1.0 - ramp(transverse.abs(), 0.0, width * 0.55);
        let (rx, ry) = ((u - v) * 86.0, (u + v) * 86.0);
        let road_rgb = if main {
            // Warm sunlit sandy-ochre medieval packed dirt road with worn center crown & cart ruts
            let dirt = art_pack::earth().sample_f32(rx, ry);
            let cob = art_pack::cobble().sample_f32(rx * 1.1, ry * 1.1);
            let warm_sand = [
                (dirt[0] * 0.88 + cob[0] * 0.22 + 34.0 + crown_lit * 14.0 - rut * 22.0).clamp(0.0, 255.0),
                (dirt[1] * 0.84 + cob[1] * 0.20 + 26.0 + crown_lit * 11.0 - rut * 18.0).clamp(0.0, 255.0),
                (dirt[2] * 0.74 + cob[2] * 0.18 + 14.0 + crown_lit * 6.0 - rut * 13.0).clamp(0.0, 255.0),
            ];
            blend_rgb(gravel, warm_sand, 0.78)
        } else {
            // Warm sunlit country dirt lane
            let dirt = art_pack::earth().sample_f32(rx * 0.85, ry * 0.85);
            let warm_path = [
                (dirt[0] * 0.95 + 24.0).clamp(0.0, 255.0),
                (dirt[1] * 0.90 + 18.0).clamp(0.0, 255.0),
                (dirt[2] * 0.78 + 8.0).clamp(0.0, 255.0),
            ];
            blend_rgb(loam, warm_path, 0.74)
        };
        surface.pigment = mix(surface.pigment, road_rgb, tread);
    }
}

fn lane_distance(links: u8, (s, t): Point, (across_u, across_v): Point) -> Point {
    let mut best = (s * s + t * t, 0.0);
    if links & 0b1010 != 0 {
        let side = if s < 0.0 { 0b1000 } else { 0b0010 };
        let end = if links & side == 0 { s * s } else { 0.0 };
        best = (end + across_u * across_u, across_u);
    }
    if links & 0b0101 != 0 {
        let side = if t < 0.0 { 0b0001 } else { 0b0100 };
        let end = if links & side == 0 { t * t } else { 0.0 };
        let distance = end + across_v * across_v;
        if links & 0b1010 == 0 || distance < best.0 {
            best = (distance, across_v);
        }
    }
    (best.0.sqrt(), best.1)
}

// Near woodland stamps real pre-rendered AoE2 oak and conifer pine sprites
// in world-space cohorts, with ground shadows and seasonal foliage grading.
pub(super) fn woodland(
    band: &Band, samples: &Band, end_y: i32, surface: &[Surface], pixels: &mut [Rgb],
    seed: u32, season: usize,
) {
    let x0 = band.diagonal;
    let width = (pixels.len() / band.stride) as i32;
    let x1 = x0 + width;
    let y0 = band.along;
    let y1 = y0 + band.stride as i32;
    const DX: i32 = 26;
    const DY: i32 = 18;
    let trees = art_pack::prop_trees();
    let base_tint = match season {
        0 => [1.04, 1.08, 0.94],
        1 => [1.06, 1.05, 0.90],
        2 => [1.24, 0.94, 0.66],
        _ => [0.92, 0.97, 1.05],
    };
    let snow = if season == 3 { 0.78 } else { 0.0 };

    for shadow in [true, false] {
        for row in (y0 - 24).div_euclid(DY)..=(end_y - 1).div_euclid(DY) {
            for col in (x0 - 40).div_euclid(DX)..=(x1 + CROWN_MARGIN - 1).div_euclid(DX) {
                let key = hash(col, row, seed ^ 0x31b);
                let d = col * DX + ((key as i32 & 7) * 2) + (row & 1) * 8;
                let k = row * DY + (((key >> 4) as i32 & 7) * 2);
                if !(x0 - 40..x1 + CROWN_MARGIN).contains(&d) || !(y0 - 24..end_y).contains(&k) {
                    continue;
                }
                let ground = surface[samples.index(d, k)];
                if ground.canopy <= 0.18 + unit(key >> 9) * 0.56 {
                    continue;
                }
                let root_y = k - (ground.lift * super::NEAR_STEPS as f32).round() as i32;
                let grove = hash(col.div_euclid(4), row.div_euclid(5), seed ^ 0x39bf);
                let sapling = ground.canopy < 0.28;
                let spruce = !sapling && ((key >> 28) & 7) < 3 + ((grove >> 6) & 3);
                let height = if sapling {
                    28.0 + ((key >> 20) as i32 & 3) as f32 * 3.2
                } else if spruce {
                    48.0 + ((key >> 20) as i32 & 7) as f32 * 4.0 + ground.canopy * 12.0
                } else {
                    42.0 + ((key >> 20) as i32 & 7) as f32 * 3.8 + ground.canopy * 11.0
                };
                if shadow {
                    for y in root_y.max(y0)..(root_y + 16).min(y1) {
                        let a = (y - root_y) as f32 / 16.0;
                        let tip = (height * 0.62 * a + 10.0) as i32;
                        for x in (d - 10).max(x0)..(d + tip).min(x1) {
                            let p = band.index(x, y);
                            let taper = 1.0 - ramp((x - d) as f32, tip as f32 * 0.36, tip as f32);
                            pixels[p] = mix(pixels[p], [24, 34, 20], (1.0 - a) * taper * 0.54);
                        }
                    }
                    continue;
                }
                let slot = if spruce { 3 } else { ((key >> 16) as usize) % 3 };
                let flip = (key & 256) != 0;
                let var = (unit(key >> 24) - 0.5) * 0.14;
                let tint = if spruce {
                    // Conifers stay deep evergreen even in autumn!
                    [
                        (0.94 + var).clamp(0.7, 1.2),
                        (1.00 + var * 0.6).clamp(0.7, 1.2),
                        (0.94 + var * 0.4).clamp(0.7, 1.2),
                    ]
                } else {
                    [
                        (base_tint[0] + var).clamp(0.7, 1.35),
                        (base_tint[1] + var * 0.7).clamp(0.7, 1.30),
                        (base_tint[2] + var * 0.4).clamp(0.6, 1.20),
                    ]
                };
                let dest_w = if spruce { height * 0.76 } else { height * 1.05 };
                art_pack::stamp_atlas_cell_band(
                    pixels,
                    x0,
                    y0,
                    width,
                    band.stride,
                    trees,
                    slot * 128,
                    128,
                    d as f32,
                    root_y as f32 + 3.0,
                    dest_w,
                    height,
                    tint,
                    snow,
                    flip,
                );
            }
        }
    }
}

pub(super) fn field(
    parcel: Parcel, surface: &mut Surface, (u, v): Point, season: usize, seed: u32, near: bool,
) {
    let (s, t) = (u - u.round(), v - v.round());
    let (inset, side) = [t + 0.5, 0.5 - s, 0.5 - t, s + 0.5]
        .into_iter().enumerate().filter(|&(i, _)| !parcel.joined[i])
        .fold((1.0_f32, 0), |best, (i, d)| if d < best.0 { (d, i) } else { best });
    let (along, across) = if parcel.turned { (v, u) } else { (u, v) };
    let pasture = (0x0f..=0x16).contains(&parcel.state);
    let fallow = parcel.state == 0;
    let winter = season == 3;
    let damp = noise(u * 3.4 + 8.0, v * 3.4, seed ^ 0x12d9);
    let edge = 0.035 + damp * 0.062;
    let worked = ramp(inset, edge, edge + if pasture { 0.084 } else { 0.052 });
    let bend = (noise(along * 0.94, across * 0.51, seed ^ 0x466f) - 0.5) * 0.11;
    let span = if near { 6.0 } else { 4.0 };
    let phase = (across + bend + surface.elevation * 0.06) * span;
    let row = phase.rem_euclid(1.0);
    let streak = if pasture || fallow {
        noise(along * 4.1, across * 5.7, seed ^ 0x3ead)
    } else {
        noise(along * 6.9, phase.floor() * 0.81, seed ^ 0x3ead)
    };
    let variation = (unit(parcel.seed >> 24) - 0.5) * 10.0;
    let (soil, leaf) = match parcel.state {
        0 => (surface.pigment, if winter { [182, 185, 169] } else { [132, 120, 63] }),
        0x0f..=0x16 if winter => ([108, 121, 101], [163, 179, 155]),
        0x0f..=0x16 => (GRASS[season][0], shade(GRASS[season][1], 14.0)),
        _ if winter => ([113, 91, 76], [179, 162, 139]),
        1 => ([102, 64, 40], [156, 109, 64]),
        _ => ([107, 74, 41], [153 + campaign::field_variant(parcel.state) * 10, 142, 61]),
    };
    let ridge = ramp(row, 0.08, 0.28) * (1.0 - ramp(row, 0.46, 0.81));
    let quality = damp * 0.47 + streak * 0.53;
    let cover = if pasture || fallow { ramp(quality, 0.21, 0.78) }
        else { ridge * lerp(0.63, 1.0, quality) };
    let wear = if pasture || fallow { 0.0 } else { ramp(row, 0.53, 0.83) * (1.0 - ramp(row, 0.91, 1.0)) };
    let mut bed = shade(mix(soil, leaf, cover), (quality - 0.5) * 10.0 + variation - wear * 6.0);
    let (tx, ty) = ((u - v) * 88.0, (u + v) * 88.0);
    let k = if near { 0.82 } else { 0.60 };
    if winter {
        // Crisp frost-dusted winter fields with textured furrow ridges instead of flat grey blobs
        if pasture {
            let g = tint_sample(art_pack::grass().sample_f32(tx, ty), [0.96, 1.00, 1.02]);
            let frost_grass = blend_rgb(bed, g, k * 0.58);
            let frost_cap = ramp(quality, 0.44, 0.78);
            bed = mix(frost_grass, [224, 232, 238], frost_cap * 0.65);
        } else if !fallow {
            let e = art_pack::earth().sample_f32(tx, ty);
            let furrow_snow = ramp(ridge, 0.30, 0.78);
            let dark_loam = blend_rgb([102, 88, 76], e, k * 0.68);
            bed = mix(dark_loam, [232, 238, 244], furrow_snow * 0.76);
        }
    } else if pasture {
        let g = tint_sample(art_pack::grass().sample_f32(tx, ty), [1.08, 1.14, 0.94]);
        bed = blend_rgb(bed, g, k);
    } else if parcel.state == 1 {
        // Freshly plowed warm soil with subtle natural furrow shading (not harsh zebra stripes)
        let e = art_pack::earth().sample_f32(tx, ty);
        let furrow = (ridge - 0.5) * 18.0;
        let e_lit = [e[0] + furrow, e[1] + furrow * 0.85, e[2] + furrow * 0.65];
        bed = blend_rgb(bed, e_lit, k);
    } else if !fallow {
        // Sunlit golden AoE2 wheat field!
        let w = art_pack::wheat().sample_f32(tx * 1.15, ty * 1.15);
        let ripeness = (f32::from(campaign::field_variant(parcel.state)) / 3.0).clamp(0.0, 1.0);
        let w_tint = [
            0.88 + ripeness * 0.20,
            0.96 + ripeness * 0.06,
            0.76 + ripeness * 0.14,
        ];
        bed = blend_rgb(bed, tint_sample(w, w_tint), k);
    }
    let exposure = if fallow { 0.30 } else if winter { 0.46 + damp * 0.45 } else { 0.97 };
    surface.pigment = mix(surface.pigment, bed, worked * exposure);
    surface.canopy *= 1.0 - ramp(inset, 0.02, 0.13);
    if fallow || inset > 0.24 {
        return;
    }

    let lateral = if side % 2 == 0 { s } else { t };
    let entrance = if parcel.gates[side] {
        let mouth = 1.0 - ramp((lateral + inset * 0.18).abs(), 0.036, 0.090);
        let earth = if winter { [152, 134, 108] } else { [153, 120, 76] };
        let threshold = mouth * (1.0 - ramp(inset, 0.11, 0.24));
        surface.pigment = mix(surface.pigment, earth, threshold * 0.89);
        1.0 - mouth
    } else {
        1.0
    };
    let line = if side % 2 == 0 { u } else { v };
    let density = noise(line * 4.2, (u + v) * 0.86, seed ^ 0x9812);
    let bush = noise(line * 10.9, (u + v) * 1.53, seed ^ 0x25ac);
    let bank = ((inset - edge * 0.78 - bush * 0.022) / (0.032 + bush * 0.040)).abs();
    let cover = ramp(density + bush * 0.22, 0.24, 0.56) * entrance;
    let leaves = (1.0 - ramp(bank, 0.32, 1.0)) * cover;
    let base = (1.0 - ramp(bank, 0.36, 1.85)) * cover;
    let [shade_leaf, mid_leaf, lit_leaf] = LEAVES[season];
    surface.pigment = mix(surface.pigment, shade_leaf, base * 0.80);
    surface.pigment = mix(surface.pigment, mix(mid_leaf, lit_leaf, (bush * 0.82).min(1.0)), leaves);
    surface.lift += leaves * (0.024 + bush * 0.026);
    if pasture && near {
        // Chunky 3D drystone pasture walls with sunlit limestone cap & grounded shadow footing.
        let skew = 0.118 + (density - 0.5) * 0.042;
        let p = ((line + (side % 2) as f32 * 0.29) * 8.6).rem_euclid(1.0);
        let normal = inset - skew + (bush - 0.5) * 0.014;
        let footing = (1.0 - ramp((normal + 0.020).abs(), 0.018, 0.062)) * entrance;
        let blocks = (1.0 - ramp(normal.abs(), 0.018, 0.038)) * entrance;
        let cap = (1.0 - ramp((normal + 0.006).abs(), 0.008, 0.020)) * entrance;
        let joint = ramp(p, 0.04, 0.20) * (1.0 - ramp(p, 0.82, 0.98));
        let limestone = shade(if winter { [176, 184, 178] } else { [164, 154, 120] },
            bush * 24.0 - (1.0 - joint) * 44.0 - ramp(normal, 0.0, 0.018) * 38.0 + cap * 32.0);
        surface.pigment = mix(surface.pigment, [46, 52, 32], footing * 0.82);
        surface.pigment = mix(surface.pigment, limestone, blocks);
        surface.lift += blocks * 0.066;
    }
}

impl<'a> Painter<'a> {
    pub(super) fn new(image: &'a mut Pixmap, zoom: &Zoom, (x, y): (i32, i32), season: u8) -> Self {
        let s = SCALE as f32;
        let (sx, sy) = (s * zoom.half_pitch as f32 / 30.0, s * zoom.row_step as f32 / 15.0);
        let transform = Transform::from_row(sx, 0.0, 0.0, sy, s * x as f32, s * y as f32);
        Self { image, transform, season: campaign::season_slot(season), far: zoom.set != 0 }
    }

    fn fill(&mut self, path: Path, rgb: Rgb, opacity: u8) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgb[0], rgb[1], rgb[2], opacity);
        paint.anti_alias = true;
        self.image.fill_path(&path, &paint, FillRule::Winding, self.transform, None);
    }

    fn stroke(&mut self, path: &Path, width: f32, rgb: Rgb, opacity: u8) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgb[0], rgb[1], rgb[2], opacity);
        paint.anti_alias = true;
        let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
        self.image.stroke_path(path, &paint, &stroke, self.transform, None);
    }

    fn poly(&mut self, points: &[Point], rgb: Rgb) {
        self.wash(points, rgb, 255);
    }

    fn wash(&mut self, points: &[Point], rgb: Rgb, opacity: u8) {
        let mut path = PathBuilder::with_capacity(points.len() + 1, points.len());
        append_polygon(&mut path, points);
        if let Some(path) = path.finish() {
            self.fill(path, rgb, opacity);
        }
    }

    fn flow(&mut self, from: Point, control: Point, to: Point, width: f32, rgb: Rgb, opacity: u8) {
        let mut path = PathBuilder::with_capacity(2, 3);
        path.move_to(from.0, from.1);
        path.quad_to(control.0, control.1, to.0, to.1);
        if let Some(path) = path.finish() {
            self.stroke(&path, width, rgb, opacity);
        }
    }

    fn line(&mut self, from: Point, to: Point, width: f32, rgb: Rgb, opacity: u8) {
        let mut path = PathBuilder::with_capacity(2, 2);
        path.move_to(from.0, from.1);
        path.line_to(to.0, to.1);
        if let Some(path) = path.finish() {
            self.stroke(&path, width, rgb, opacity);
        }
    }

    fn mark(&mut self, (x, y): Point, rx: f32, ry: f32, rgb: Rgb, opacity: u8) {
        if let Some(path) = Rect::from_xywh(x - rx, y - ry, rx * 2.0, ry * 2.0)
            .and_then(PathBuilder::from_oval)
        {
            self.fill(path, rgb, opacity);
        }
    }

    fn cast_shadow(&mut self, (x, y): Point, w: f32, h: f32) {
        let (dx, dy) = (h * 0.56, h * 0.24);
        let umbra = [33, 43, 28];
        self.wash(&[(x - w, y), (x + dx - w * 0.55, y + dy - w * 0.35),
            (x + dx + w * 0.73, y + dy + w * 0.07), (x + w * 0.79, y + w * 0.45),
            (x, y + w * 0.52)], umbra, 119);
        self.line((x - w * 0.91, y + 0.30), (x + w * 0.75, y + 0.56), 1.12, umbra, 219);
    }

    fn segments(
        &mut self, pairs: impl IntoIterator<Item = (Point, Point)>, width: f32, color: Rgb, opacity: u8,
    ) {
        let pairs = pairs.into_iter();
        let capacity = pairs.size_hint().0 * 2;
        let mut path = PathBuilder::with_capacity(capacity, capacity);
        for (a, b) in pairs {
            path.move_to(a.0, a.1);
            path.line_to(b.0, b.1);
        }
        if let Some(path) = path.finish() {
            self.stroke(&path, width, color, opacity);
        }
    }

    fn apron_link(&mut self, start: Point, control: Point, end: Point, width: f32) {
        let [_, loam, gravel] = earth(self.season);
        self.flow(start, control, end, width * 1.32, loam, 211);
        self.flow(start, control, end, width, gravel, 191);
    }

    pub(super) fn bridge(&mut self, (x, y): Point) {
        let p = |t: f32, h: f32| (x * t, y * t + h);
        self.wash(&[p(-1.05, 0.0), p(1.05, 0.0), p(1.08, 4.8), p(-0.84, 5.6)], [26, 49, 45], 145);
        self.poly(&[p(-1.05, -0.5), p(1.05, -0.5), p(1.05, 2.55), p(-1.05, 2.55)], [91, 63, 38]);
        self.poly(&[p(-1.05, -2.8), p(1.05, -2.8), p(1.05, 1.3), p(-1.05, 1.3)], [169, 122, 70]);
        self.line(p(-1.05, -2.8), p(1.05, -2.8), 0.80, shade(TIMBER, 42.0), 245);
        if !self.far {
            self.segments((-6..=6).map(|i| {
                let t = i as f32 * 0.145;
                (p(t, -2.5), p(t, 1.1))
            }), 0.54, shade(TIMBER, -20.0), 191);
            self.line(p(-0.90, -4.30), p(0.90, -4.30), 0.72, TIMBER, 245);
            for t in [-0.84, 0.0, 0.84] {
                self.line(p(t, -4.4), p(t, 2.0), 1.24, TIMBER, 255);
                self.mark(p(t, -4.35), 0.87, 0.52, CREAM, 255);
            }
        }
    }

    pub(super) fn boundary(&mut self, (x, y): Point, seed: u32) {
        let t = (if y < 0.0 { 1.0 } else { -1.0 }, if x < 0.0 { -0.5 } else { 0.5 });
        // Survey markers stay legible without suggesting a continuous wall.
        if self.far {
            self.line((x - 8.0 * t.0, y - 8.0 * t.1), (x + 8.0 * t.0, y + 8.0 * t.1), 1.1, CREAM, 124);
        } else {
            for i in 0..2 {
                let n = seed.rotate_left(i * 11);
                let a = (n & 15) as f32 * 0.33 - 8.0 + i as f32 * 11.0;
                let (x, y) = (x + a * t.0, y + a * t.1 + (n >> 7 & 3) as f32 * 0.44);
                self.wash(&[(x - 1.5, y + 0.2), (x - 0.61, y - 0.88), (x + 0.59, y - 0.7),
                    (x + 1.25, y + 0.3), (x + 0.26, y + 0.68)], SHADE, 168);
                self.line((x - 0.86, y - 0.56), (x + 0.50, y - 0.74), 0.50, CREAM, 162);
            }
        }
    }

    fn season_tint(&self) -> [f32; 3] {
        match self.season {
            0 => [1.02, 1.04, 0.97],
            1 => [1.04, 1.01, 0.93],
            2 => [1.08, 0.96, 0.88],
            _ => [0.92, 0.97, 1.05],
        }
    }

    fn stamp_world_prop(&mut self, slot: usize, (x, y): Point, w_logical: f32, flip: bool) {
        let atlas = art_pack::prop_world_props();
        let px = self.transform.sx * x + self.transform.tx;
        let py = self.transform.sy * y + self.transform.ty;
        let dest_w = (w_logical * self.transform.sx).max(12.0);
        let dest_h = dest_w * (atlas.height as f32 / 256.0);
        let snow = if self.season == 3 { 0.72 } else { 0.0 };
        art_pack::stamp_atlas_cell(
            self.image,
            atlas,
            slot * 256,
            256,
            px,
            py,
            dest_w,
            dest_h,
            self.season_tint(),
            snow,
            flip,
        );
    }

    pub(super) fn coast_cliff(&mut self, seed: u32) {
        let flip = (seed & 1) != 0;
        let ox = ((seed >> 3 & 7) as f32 - 3.5) * 1.4;
        let oy = ((seed >> 7 & 7) as f32 - 3.5) * 0.8;
        let size = 34.0 + ((seed >> 11) & 7) as f32 * 2.2;
        self.cast_shadow((ox + 2.0, oy + 4.0), size * 0.36, size * 0.28);
        self.stamp_world_prop(2, (ox, oy + 10.5), size, flip);
    }

    fn stamp_building(&mut self, slot: usize, (x, y): Point, w_logical: f32, flip: bool) {
        let atlas = art_pack::prop_buildings();
        let px = self.transform.sx * x + self.transform.tx;
        let py = self.transform.sy * y + self.transform.ty;
        let dest_w = (w_logical * self.transform.sx).max(10.0);
        let dest_h = dest_w * (atlas.height as f32 / 160.0);
        let snow = if self.season == 3 { 0.72 } else { 0.0 };
        art_pack::stamp_atlas_cell(
            self.image,
            atlas,
            slot * 160,
            160,
            px,
            py,
            dest_w,
            dest_h,
            self.season_tint(),
            snow,
            flip,
        );
    }

    fn tree(&mut self, (x, y): Point, h: f32, lean: f32) {
        self.cast_shadow((x, y), h * 0.24, h * 0.75);
        let trees = art_pack::prop_trees();
        let px = self.transform.sx * x + self.transform.tx;
        let py = self.transform.sy * y + self.transform.ty;
        let pick = (x.abs() as usize * 7 + y.abs() as usize * 13 + (lean > 0.0) as usize) % 4;
        let dest_h = (h * 1.56 * self.transform.sy).max(7.0);
        let dest_w = if pick == 3 { dest_h * 0.94 } else { dest_h * 1.04 };
        let tint = if pick == 3 {
            [0.95, 1.02, 0.95]
        } else {
            match self.season {
                0 => [1.02, 1.04, 0.96],
                1 => [1.04, 1.01, 0.92],
                2 => [1.22, 0.92, 0.72],
                _ => [0.88, 0.96, 1.02],
            }
        };
        let snow = if self.season == 3 { 0.75 } else { 0.0 };
        art_pack::stamp_atlas_cell(
            self.image,
            trees,
            pick * 128,
            128,
            px,
            py + self.transform.sy * 1.4,
            dest_w,
            dest_h,
            tint,
            snow,
            lean < 0.0,
        );
    }

    pub(super) fn town(&mut self, part: usize, tier: u8, seed: u32) {
        let offset = ((seed >> 11 & 7) as f32 - 3.5) * 0.45;
        let flip = (seed & 1) != 0;
        if part == 0 {
            self.apron((3.5, 6.2), 15.5 + f32::from(tier) * 1.3, (0.0, 0.2));
            self.cast_shadow((3.5, 8.2), 16.0, 15.0 + f32::from(tier) * 2.5);
            // Commanding half-timbered AoE2 Tudor town manor hall
            self.stamp_building(0, (3.2, 13.0), 38.0 + f32::from(tier) * 4.0, false);
            if tier >= 1 {
                self.cast_shadow((-12.5, 8.2), 8.6, 7.4);
                self.stamp_building(1, (-12.2, 11.6), 23.0, flip);
            }
            return;
        }
        let (back, front) = match part {
            1 => ((-11.5 + offset, 1.4), (3.5, 7.6)),
            2 => ((-7.2, 0.6), (11.2 + offset, 5.4)),
            _ => ((-11.2 + offset, 0.4), (10.2, 8.2)),
        };
        self.apron(back, 8.4, (0.0, 1.8));
        self.apron(front, 9.8, (0.0, 1.8));
        let (back_slot, front_slot) = match part {
            1 => (4, 1), // Timber barn + thatched farmhouse
            2 => (1, 3), // Thatched farmhouse + guildhouse manor
            _ => (2, 1), // Fortified longhouse + thatched farmhouse
        };
        self.cast_shadow(back, 8.8, 7.8);
        self.stamp_building(back_slot, (back.0, back.1 + 4.4), 24.0, flip);
        self.cast_shadow(front, 10.2, 9.0);
        self.stamp_building(front_slot, (front.0, front.1 + 4.8), 27.0, !flip);
        if part == 3 {
            // Bustling medieval village square: stone well, shingle roof, cart & grain barrels!
            self.apron((-2.2, 9.8), 9.6, (2.0, 2.0));
            self.cast_shadow((-2.2, 10.2), 8.2, 6.2);
            self.stamp_world_prop(1, (-2.2, 14.5), 24.0, flip);
        } else if tier > 0 {
            self.cast_shadow((-2.5, 11.4), 7.6, 6.8);
            self.stamp_building(2, (-2.5, 14.6), 22.5, flip);
        }
    }

    fn apron(&mut self, (x, y): Point, w: f32, lane: Point) {
        let [edge, loam, worn] = earth(self.season);
        let landing = (x - w * 0.10, y + w * 0.47);
        let corner = (lerp(landing.0, lane.0, 0.62), lerp(landing.1, lane.1, 0.37));
        // Wear follows the foundation and fans out where traffic meets the lane.
        let yard = [(x - w * 1.01, y + w * 0.20), (x - w * 0.33, y - w * 0.42),
            (x + w * 0.78, y - w * 0.15), (x + w * 0.97, y + w * 0.25),
            (x + w * 0.64, y + w * 0.45), landing, (x - w * 0.77, y + w * 0.37)];
        self.wash(&yard, edge, 131);
        self.wash(&[yard[0], (x - w * 0.24, y - w * 0.23), yard[3],
            (x + w * 0.52, y + w * 0.39), landing, (x - w * 0.70, y + w * 0.28)], loam, 206);
        self.apron_link(landing, corner, lane, 2.2);
        if !self.far {
            let (cx, cy) = landing;
            // End of a deliberately worn footpath, not a full-color decal
            // across the lot. The stone chips stay inside the packed apron.
            self.line((cx - w * 0.52, cy - w * 0.13), landing, 0.79, worn, 188);
            for i in 0..11 {
                let key = hash((cx * 4.0) as i32 + i, (cy * 4.0) as i32, 0x4fd2);
                let sx = x + (unit(key >> 5) - 0.5) * w * 1.29;
                let sy = y + (0.22 + unit(key >> 13) * 0.16) * w;
                let tint = if key & 1 == 0 { shade(worn, 17.0) } else { edge };
                self.line((sx, sy), (sx + 0.38 + unit(key >> 22) * 0.52, sy - 0.28), 0.39, tint, 164);
            }
        }
    }

    fn house(&mut self, (x, y): Point, w: f32, h: f32, roof: Rgb) {
        let wooden = roof == TIMBER;
        let turned = roof == SLATE || wooden;
        let (long, short) = if w > 8.0 { (0.69, 0.31) } else { (0.61, 0.39) };
        let p = |s: f32, t: f32, z: f32| {
            let (a, b) = if turned { (t * short, s * long) } else { (s * long, t * short) };
            (x + (a - b) * w, y + (a + b) * w * 0.49 - z)
        };
        let ridge = h + w * 0.61;
        let frost = self.season == 3;
        let (lit, dark) = if wooden { ([167, 127, 80], [102, 73, 50]) }
            else { ([211, 173, 120], [142, 113, 78]) };
        let (facing, gable) = if turned { (dark, lit) } else { (lit, dark) };
        let projected = |(x, y): Point| (x + ridge * 0.54, y + ridge * 0.24);
        let contact = [42, 43, 24];
        self.wash(&[p(-1.0, -1.0, 0.0), projected(p(0.19, -1.0, 0.0)),
            projected(p(1.0, 0.27, 0.0)), projected(p(1.0, 1.0, 0.0)),
            p(1.0, 1.0, 0.0), p(-1.0, 1.0, 0.0)], contact, 117);
        self.line(p(-1.01, 1.01, -0.37), p(1.02, 1.03, -0.34), 1.12, contact, 237);
        self.line(p(1.02, 1.02, -0.36), p(1.02, -1.0, -0.24), 0.88, contact, 227);
        self.poly(&[p(-1.0, 1.0, 0.0), p(-1.0, 1.0, h), p(1.0, 1.0, h), p(1.0, 1.0, 0.0)], facing);
        self.poly(&[p(1.0, -1.0, 0.0), p(1.0, -1.0, h), p(1.0, 0.0, ridge),
            p(1.0, 1.0, h), p(1.0, 1.0, 0.0)], gable);
        let base = h * 0.24;
        self.stone_face(|t, z| p(t * 1.99 - 0.99, 1.02, z), shade(facing, -31.0), w, base);
        self.stone_face(|t, z| p(1.01, t * 1.99 - 0.99, z), shade(gable, -31.0), w * 0.6, base);

        let oak = shade(TIMBER, if turned { -37.0 } else { -22.0 });
        if !self.far {
            self.line(p(-0.99, 1.02, h * 0.88), p(0.99, 1.02, h * 0.88), 0.82, oak, 234);
            self.segments([-0.94_f32, 0.17, 0.94].into_iter().map(|t| {
                (p(t, 1.02, base), p(t, 1.02, h * 0.87))
            }), 0.63, oak, 231);
            self.line(p(0.23, 1.02, base), p(0.91, 1.02, h * 0.86), 0.58, oak, 214);
            self.line(p(1.02, -0.93, h * 0.88), p(1.02, 0.93, h * 0.88), 0.75, shade(gable, -56.0), 242);
            self.line(p(1.02, 0.0, h * 0.87), p(1.02, 0.0, ridge - 0.82), 0.77, shade(gable, -54.0), 240);
        }
        let opening = [49, 36, 23];
        self.poly(&[p(-0.61, 1.04, 0.11), p(-0.61, 1.04, h * 0.64), p(-0.23, 1.04, h * 0.64),
            p(-0.23, 1.04, 0.11)], opening);
        self.wash(&[p(-0.71, 1.06, 0.0), p(-0.15, 1.06, 0.0),
            p(-0.12, 1.39, 0.0), p(-0.72, 1.39, 0.0)], shade(facing, -26.0), 239);
        self.line(p(-0.70, 1.11, 0.0), p(-0.14, 1.11, 0.0), 0.70, shade(facing, 3.0), 244);
        self.poly(&[p(1.03, -0.68, h * 0.41), p(1.03, -0.68, h * 0.70),
            p(1.03, -0.36, h * 0.70), p(1.03, -0.36, h * 0.41)], opening);
        if !self.far {
            self.line(p(-0.48, 1.04, 0.39), p(-0.48, 1.04, h * 0.58), 0.41, TIMBER, 192);
            self.line(p(0.53, 1.03, h * 0.48), p(0.53, 1.03, h * 0.70), 1.02, opening, 255);
            self.line(p(0.37, 1.03, h * 0.41), p(0.70, 1.03, h * 0.41), 0.56, shade(facing, 18.0), 235);
            self.line(p(1.03, -0.74, h * 0.36), p(1.03, -0.30, h * 0.36), 0.51, shade(gable, 19.0), 227);
        }

        let profile = |s: f32, t: f32| p(s, t, h + (ridge - h) * (1.0 - t.abs()) + 0.41);
        for side in [-1.0_f32, 1.0] {
            let sun = (side > 0.0) != turned;
            let color = shade(roof, if sun { 17.0 } else { -23.0 });
            let q = |s, t| profile(s, side * t);
            self.poly(&[q(-1.14, 1.20), q(1.13, 1.20), q(1.13, 0.0), q(-1.14, 0.0)], color);
            if !self.far {
                if wooden {
                    self.segments((-4..=4).map(|i| {
                        let t = i as f32 * 0.235;
                        (q(t, 0.04), q(t, 1.17))
                    }), 0.43, shade(color, -27.0), 208);
                    self.segments([-0.78, -0.29, 0.46, 0.85].into_iter().map(|t| {
                        (q(t, 0.15), q(t + 0.025, 1.14))
                    }), 0.47, shade(color, 17.0), 211);
                } else {
                    self.shingles(q, color, w);
                }
            }
            if frost {
                let snow = if sun { SNOW } else { [161, 184, 186] };
                self.poly(&[q(-1.13, 0.90), q(-0.49, 1.02), q(0.12, 0.78),
                    q(0.68, 0.97), q(1.11, 0.85), q(1.12, 0.0), q(-1.13, 0.0)], snow);
            }
            self.line(q(-1.13, 1.20), q(1.12, 1.20), 0.77, shade(color, -35.0), 253);
            if sun && !self.far {
                self.line(q(-1.12, 1.13), q(1.11, 1.13), 0.42, shade(color, 24.0), 241);
            }
        }
        self.line(profile(-1.12, 0.0), profile(1.12, 0.0), 0.65,
            if frost { SNOW } else { shade(roof, 23.0) }, 244);
        if w > 6.1 {
            let (cx, cy) = profile(-0.52, if turned { -0.20 } else { 0.20 });
            self.chimney((cx, cy), if w > 8.0 { 1.28 } else { 0.91 }, 3.53, frost);
        }
    }

    fn shingles(&mut self, p: impl Fn(f32, f32) -> Point, color: Rgb, width: f32) {
        let courses = if width > 8.0 { 5 } else { 4 };
        let step = 1.19 / courses as f32;
        let ends = if width > 8.0 { 7 } else { 5 };
        for row in 0..courses {
            let s = row as f32 * step;
            let seam = s + step - 0.015;
            self.poly(&[p(-1.12, s + 0.027), p(1.11, s + 0.02), p(1.11, s + step * 0.64),
                p(-1.12, s + step * 0.70)], shade(color, 8.0 + (row % 3) as f32 * 4.0));
            self.line(p(-1.11, seam), p(1.10, seam), 0.44, shade(color, -26.0), 237);
            self.segments((1..ends).map(|i| {
                let t = -1.11 + (i as f32 + (row % 2) as f32 * 0.43) * 2.19 / ends as f32;
                (p(t, s + 0.016), p(t + 0.012, seam))
            }), 0.34, shade(color, -25.0), 216);
        }
    }

    fn chimney(&mut self, (x, y): Point, w: f32, h: f32, frost: bool) {
        let p = |a: f32, b: f32| (x + a * w, y + b);
        self.poly(&[p(-1.0, 0.0), p(-1.0, -h), p(0.16, -h + 0.48), p(1.0, -h),
            p(1.0, 0.10), p(0.16, 0.62)], shade(CLAY, -12.0));
        self.poly(&[p(-1.0, 0.0), p(-1.0, -h), p(0.16, -h + 0.48), p(0.16, 0.62)], shade(CLAY, 23.0));
        self.poly(&[p(-1.17, -h), p(0.0, -h - 0.60), p(1.17, -h), p(0.10, -h + 0.71)],
            if frost { SNOW } else { shade(CLAY, 49.0) });
        self.line(p(-0.40, -h), p(0.42, -h + 0.09), 0.46, shade(INK, -16.0), 253);
        if !self.far {
            self.segments([0.36, 0.68].into_iter().map(|z| (p(-0.98, -h * z), p(0.12, -h * z + 0.48))),
                0.39, shade(CLAY, -31.0), 218);
        }
    }

    fn stone_face(&mut self, p: impl Fn(f32, f32) -> Point, color: Rgb, width: f32, height: f32) {
        self.poly(&[p(0.0, 0.0), p(1.0, 0.0), p(1.0, height), p(0.0, height)], color);
        if self.far {
            return;
        }
        let courses = ((height / 2.16).round() as usize).clamp(1, 9);
        let bays = ((width / 3.42).round() as usize).clamp(1, 9);
        let rise = height / courses as f32;
        let span = 1.0 / bays as f32;
        let (mut warm, mut cool) = (PathBuilder::new(), PathBuilder::new());
        let mut joints = PathBuilder::with_capacity(2 * courses * (bays + 1), 2 * courses * (bays + 1));
        for row in 0..courses {
            let z = row as f32 * rise;
            let shift = if row % 2 == 0 { 0.0 } else { -0.48 };
            for i in 0..=bays {
                let a = ((i as f32 + shift) * span).max(0.0);
                let b = ((i as f32 + shift + 1.0) * span).min(1.0);
                if b - a > 0.14 * span && (row + i) % 3 != 1 {
                    let to = if (row * 5 + i) % 4 < 2 { &mut warm } else { &mut cool };
                    append_polygon(to, &[p(a, z), p(b, z), p(b, z + rise), p(a, z + rise)]);
                }
                let t = (i as f32 + shift) * span;
                if t > 0.0 && t < 1.0 {
                    let (a, b) = (p(t, z + 0.14), p(t, z + rise - 0.14));
                    joints.move_to(a.0, a.1);
                    joints.line_to(b.0, b.1);
                }
            }
            if row > 0 {
                let (a, b) = (p(0.015, z), p(0.985, z));
                joints.move_to(a.0, a.1);
                joints.line_to(b.0, b.1);
            }
        }
        for (path, tint) in [(warm, 13.0), (cool, -11.0)] {
            if let Some(path) = path.finish() {
                self.fill(path, shade(color, tint), 255);
            }
        }
        if let Some(path) = joints.finish() {
            self.stroke(&path, 0.45, shade(color, -31.0), 223);
        }
    }

    fn tower(&mut self, (x, y): Point, w: f32, h: f32, stone: bool) {
        let p = |a: f32, b: f32| (x + a * w, y + b);
        let face = |a: f32, b: f32, z: f32| p(a, b - z);
        let left = |t, z| face(lerp(-1.0, 0.04, t), lerp(-1.5, 2.0, t), z);
        let right = |t, z| face(lerp(0.04, 1.0, t), lerp(2.0, -1.5, t), z);
        let top = -h;
        self.cast_shadow((x, y), w, h + if stone { 0.0 } else { w });
        self.stone_face(left, MASON, w, h);
        self.stone_face(right, SHADE, w, h);
        self.line(left(0.02, 1.4), left(0.99, 1.4), 0.74, shade(MASON, 29.0), 235);
        self.line(right(0.01, 1.4), right(0.98, 1.4), 0.67, shade(SHADE, 22.0), 227);
        self.line(left(1.0, 1.65), left(1.0, h - 0.02), 0.54, shade(MASON, 3.0), 186);
        let opening = [46, 43, 29];
        for z in [0.27_f32, 0.66] {
            self.line(left(0.53, z * h), left(0.53, z * h + 2.45), w * 0.19, opening, 255);
            if !self.far {
                self.line(left(0.37, z * h - 0.17), left(0.69, z * h - 0.17), 0.53, shade(MASON, 24.0), 249);
            }
        }
        self.line(right(0.57, h * 0.52), right(0.57, h * 0.52 + 2.51), w * 0.15, opening, 250);
        if stone {
            let coping = if self.season == 3 { SNOW } else { CREAM };
            self.poly(&[p(-1.1, top - 1.4), p(0.0, top - 4.13), p(1.06, top - 1.4), p(0.04, top + 2.04)], coping);
            self.poly(&[p(-0.74, top - 1.46), p(0.0, top - 3.28), p(0.73, top - 1.46), p(0.04, top + 0.90)], SHADE);
            for (offset, down) in [(-0.88, -1.45), (-0.30, 0.3), (0.30, 0.5), (0.88, -1.41)] {
                self.poly(&[p(offset - 0.20, top + down), p(offset - 0.20, top + down - 2.5),
                    p(offset + 0.17, top + down - 2.3), p(offset + 0.17, top + down + 0.3)],
                    shade(MASON, if offset < 0.0 { 26.0 } else { -10.0 }));
            }
        } else {
            let [peak, a, b, c] = [p(-0.09, top - w * 1.68), p(-1.15, top - 1.4),
                p(0.04, top + 2.35), p(1.14, top - 1.4)];
            let roof = if self.season == 3 { SNOW } else { shade(SLATE, 19.0) };
            self.poly(&[peak, a, b], roof);
            self.poly(&[peak, b, c], shade(roof, -36.0));
            self.line(a, b, 0.78, shade(roof, -29.0), 245);
            self.line(b, c, 0.78, shade(roof, -55.0), 245);
            if !self.far {
                let lerp_point = |(x, y): Point, (u, v): Point, t| (lerp(x, u, t), lerp(y, v, t));
                for (edge, tint) in [(a, -24.0), (c, -49.0)] {
                    self.segments([0.29, 0.48, 0.66, 0.83].into_iter().map(|t| {
                        (lerp_point(peak, edge, t), lerp_point(peak, b, t))
                    }), 0.39, shade(roof, tint), 219);
                }
            }
        }
    }

    pub(super) fn castle(&mut self, frame: u8, (x, y): Point, approach: Option<(usize, Point)>) {
        let rank = f32::from((frame % 20) / 4);
        let built = frame >= 80 || frame < 40;
        let scaffold = (40..60).contains(&frame);
        let court = [(x, y - 11.5), (x + 27.2, y), (x, y + 14.0), (x - 27.2, y)];
        let [back, right, front, left] = court;
        let surfaces = [(left, back), (back, right), (right, front), (front, left)];
        let [_, loam, paving] = earth(self.season);
        self.wash(&court, loam, 242);
        let rise = if scaffold { 1.7 } else if built { 6.0 + rank * 1.05 } else { 3.7 + rank * 0.62 };
        if scaffold {
            for (a, b) in surfaces {
                self.curtain(a, b, rise, MASON, false);
                let at = |t, h| (lerp(a.0, b.0, t), lerp(a.1, b.1, t) - h);
                for t in [0.09, 0.36, 0.63, 0.91] {
                    self.line(at(t, 0.0), at(t, 6.8), 0.91, TIMBER, 255);
                }
                self.line(at(0.07, 5.8), at(0.96, 5.8), 0.95, shade(TIMBER, 26.0), 225);
                self.line(at(0.07, 1.2), at(0.79, 6.0), 0.77, TIMBER, 219);
            }
            return;
        }

        let entry = approach.map_or(3, |(side, _)| side);
        let (ga, gb) = surfaces[entry];
        let gate = (lerp(ga.0, gb.0, 0.48), lerp(ga.1, gb.1, 0.48));
        if let Some((_, lane)) = approach {
            self.apron(gate, 4.6, lane);
        }
        let hub = (x - 0.2, y + 3.5);
        let bend = (gate.0 * 0.64 + x * 0.36, y + 1.0);
        self.apron_link(hub, bend, gate, 3.42);
        if !self.far {
            self.segments((-2..=3).map(|row| {
                let t = row as f32;
                ((x - 11.0 + t * 2.0, y - t * 0.73), (x + 7.0 + t * 2.0, y + 1.8 - t * 0.73))
            }), 0.48, shade(paving, 11.0), 137);
        }
        if built || !scaffold {
            // Grounded stone apron + crisp pre-rendered AoE2/EE fortress matching all 5 castle ranks!
            self.cast_shadow((x + 2.0, y + 7.0), 30.0 + rank * 2.0, 26.0 + rank * 1.8);
            let px = self.transform.sx * x + self.transform.tx;
            let py = self.transform.sy * (y + 18.5) + self.transform.ty;
            let mut tint = self.season_tint();
            if !built {
                // Damaged / partial state: weathered stone tone
                tint = [tint[0] * 0.82, tint[1] * 0.78, tint[2] * 0.74];
            }
            let snow = if self.season == 3 { 0.72 } else { 0.0 };
            let castles = art_pack::prop_castles();
            // Map rank 0..=4 cleanly across our 4 distinct fortress tiers:
            // 0: Wooden Palisade, 1: Motte & Bailey, 2: Stone Keep & Walls, 3..=4: Royal Concentric Castle
            let slot = (rank as usize).min(3);
            let scale_f = if built { 1.0 + rank * 0.055 } else { 0.84 + rank * 0.04 };
            let dest_w = 78.0 * scale_f * self.transform.sx;
            let dest_h = dest_w;
            art_pack::stamp_atlas_cell(
                self.image,
                castles,
                slot * 256,
                256,
                px,
                py,
                dest_w,
                dest_h,
                tint,
                snow,
                false,
            );
            return;
        }
        let buff = shade(MASON, 16.0);
        let walls = [shade(MASON, -20.0), MASON, SHADE, buff];
        let wall = |p: &mut Self, side: usize| {
            let (a, b) = surfaces[side];
            p.curtain(a, b, rise, walls[side], built);
            if side == entry {
                p.gate(a, b, rise, walls[side]);
            }
        };
        wall(self, 0);
        wall(self, 1);
        self.bastion(back, 3.75, rise + 4.9, built);
        self.tower((x - 4.8, y - 1.0), 7.0 + rank * 0.57,
            rise + if built { 14.1 + rank * 1.1 } else { 7.0 }, !built);
        if built {
            self.house((x + 8.1, y + 2.0), 4.6, 5.0, CLAY);
        }
        wall(self, 2);
        wall(self, 3);
        self.bastion(left, 4.35, rise + 5.1 + rank * 0.34, built);
        self.bastion(right, 4.48, rise + 5.8 + rank * 0.34, built);
        self.bastion(front, 3.85, rise + 3.6 + rank * 0.19, built);
    }

    fn curtain(&mut self, a: Point, b: Point, rise: f32, face: Rgb, built: bool) {
        let p = |t, h| (lerp(a.0, b.0, t), lerp(a.1, b.1, t) - h);
        let coping = if self.season == 3 { SNOW } else { shade(face, 35.0) };
        self.wash(&[a, b, (b.0 + rise * 0.56, b.1 + rise * 0.24),
            (a.0 + rise * 0.56, a.1 + rise * 0.24)], [42, 46, 31], 114);
        self.stone_face(p, face, (b.0 - a.0).abs(), rise);
        self.line(a, b, 1.05, shade(face, -53.0), 225);
        self.line(p(0.0, rise - 0.67), p(1.0, rise - 0.67), 0.73, shade(face, -24.0), 200);
        self.line(p(0.0, rise), p(1.0, rise), 1.30, coping, 253);
        if built {
            for i in 0..8 {
                let t = i as f32 * 0.133 + 0.008;
                let [a, b, c, d] = [p(t, rise - 0.13), p(t + 0.067, rise - 0.13),
                    p(t + 0.067, rise + 1.84), p(t, rise + 1.84)];
                self.poly(&[a, b, c, d], shade(face, 12.0));
                self.poly(&[d, c, (c.0 + 0.26, c.1 - 0.58), (d.0 + 0.26, d.1 - 0.58)], coping);
            }
        }
    }

    fn gate(&mut self, a: Point, b: Point, rise: f32, face: Rgb) {
        let p = |s: f32, h| (lerp(a.0, b.0, 0.48 + s * 0.105), lerp(a.1, b.1, 0.48 + s * 0.105) - h);
        let h = rise * 0.79;
        self.poly(&[p(-1.15, 0.0), p(-1.15, h * 0.57), p(-0.75, h * 0.91), p(0.0, h),
            p(0.75, h * 0.91), p(1.15, h * 0.57), p(1.15, 0.0)], shade(face, 32.0));
        self.poly(&[p(-0.73, 0.0), p(-0.73, h * 0.53), p(-0.43, h * 0.76), p(0.0, h * 0.83),
            p(0.43, h * 0.76), p(0.73, h * 0.53), p(0.73, 0.0)], shade(INK, -13.0));
        if !self.far {
            self.segments([
                (p(-1.09, h * 0.45), p(-0.73, h * 0.45)),
                (p(-0.85, h * 0.83), p(-0.57, h * 0.66)),
                (p(0.0, h), p(0.0, h * 0.84)),
                (p(0.85, h * 0.83), p(0.57, h * 0.66)),
                (p(1.09, h * 0.45), p(0.73, h * 0.45)),
            ], 0.43, shade(face, -27.0), 223);
            self.segments([-0.43, 0.0, 0.43].into_iter().map(|s| (p(s, 0.29), p(s, h * 0.64))),
                0.51, shade(TIMBER, 18.0), 249);
            self.line(p(-0.63, h * 0.32), p(0.63, h * 0.32), 0.55, TIMBER, 253);
            self.line(p(-0.67, 0.0), p(0.71, 0.0), 0.77, shade(MASON, 14.0), 249);
        }
    }

    fn bastion(&mut self, (x, y): Point, r: f32, h: f32, built: bool) {
        let p = |(u, v): Point, z, scale| (x + u * r * scale, y + v * r * scale * 0.51 - z);
        let ring = [(-1.0, 0.0), (-0.72, 0.72), (0.0, 1.0), (0.72, 0.72), (1.0, 0.0),
            (0.72, -0.72), (0.0, -1.0), (-0.72, -0.72)];
        let coping = if self.season == 3 { SNOW } else { CREAM };
        self.cast_shadow((x, y), r, h);
        for (i, pair) in ring.windows(2).take(4).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let face = shade(MASON, [3.0, 16.0, -23.0, -47.0][i]);
            let panel = |t, z| p((lerp(a.0, b.0, t), lerp(a.1, b.1, t)), z, 1.1 - z / h * 0.10);
            self.stone_face(panel, face, r * 0.72, h);
            self.line(panel(0.0, 1.10), panel(1.0, 1.10), 0.61, shade(face, 19.0), 237);
        }
        self.poly(&ring.map(|point| p(point, h, 1.06)), coping);
        self.poly(&ring.map(|point| p(point, h - 0.24, 0.70)), shade(SHADE, -39.0));
        if built {
            for i in [0, 2, 4, 6] {
                let point = ring[i];
                let (a, b) = p(point, h, 1.01);
                self.poly(&[(a - 0.78, b + 0.12), (a + 0.75, b + 0.13), (a + 0.76, b - 1.65),
                    (a - 0.79, b - 1.65)], shade(MASON, if i < 3 { 17.0 } else { -5.0 }));
                self.line((a - 0.72, b - 1.68), (a + 0.78, b - 1.68), 0.49, coping, 255);
            }
        }
        self.line((x - r * 0.33, y - h * 0.54), (x - r * 0.33, y - h * 0.73), 0.66, INK, 231);
    }

    pub(super) fn industry(&mut self, site: Site, wrecked: bool, working: bool) {
        if wrecked {
            let rocks = art_pack::prop_rock();
            let px = self.transform.sx * 0.0 + self.transform.tx;
            let py = self.transform.sy * 8.0 + self.transform.ty;
            let w = 24.0 * self.transform.sx;
            art_pack::stamp_atlas_cell(
                self.image,
                rocks,
                0,
                128,
                px,
                py,
                w,
                w,
                [0.72, 0.68, 0.62],
                if self.season == 3 { 0.6 } else { 0.0 },
                false,
            );
            return;
        }
        match site {
            Site::Quarry => {
                // Deep stepped excavated limestone quarry pit with wooden crane, ladders & cut stone blocks!
                self.apron((0.0, 7.5), 22.0, (0.0, 2.0));
                self.stamp_world_prop(0, (0.0, 19.0), 58.0, false);
            }
            Site::Forge => {
                // Crisp AoE2 Tudor guildhouse & blacksmith forge
                self.apron((-1.0, 6.0), 11.5, (0.0, 1.5));
                self.cast_shadow((-1.0, 6.8), 13.0, 11.0);
                self.stamp_building(3, (-0.5, 13.0), 34.0, false);
                if working {
                    self.mark((-5.2, 2.2), 1.8, 1.5, [238, 134, 52], 220);
                }
            }
            Site::Logging => {
                // Flanking AoE2 trees + timber sawmill shed & stacked logs
                self.tree((-16.5, -1.5), 13.0, -0.5);
                self.tree((15.0, -3.5), 14.5, 0.6);
                self.cast_shadow((0.0, 7.5), 15.0, 9.0);
                self.stamp_building(6, (0.0, 14.2), 44.0, false);
            }
            Site::Mine => {
                // Crisp AoE2 timbered iron mine shaft, glowing furnace & ore cart
                self.cast_shadow((0.0, 8.0), 18.0, 12.0);
                self.stamp_building(7, (0.0, 14.2), 48.0, false);
                if !working {
                    self.cart((1.5, 4.5), SHADE);
                }
            }
        }
    }

    fn cart(&mut self, (x, y): Point, color: Rgb) {
        self.poly(&[(x - 2.6, y - 2.1), (x + 2.2, y - 2.0), (x + 1.7, y + 0.7),
            (x - 2.0, y + 0.6)], color);
        self.mark((x - 1.6, y + 0.9), 0.62, 0.60, INK, 238);
        self.mark((x + 1.3, y + 1.0), 0.68, 0.61, INK, 238);
    }

    pub(super) fn motion(&mut self, site: Site, frame: u8) {
        match site {
            Site::Quarry => {
                let y = 0.4 + f32::from(frame.saturating_sub(1).min(7)) * 0.40;
                self.mark((4.7, y), 1.65, 0.75, shade(CREAM, 37.0), 222);
            }
            Site::Forge => {
                let flicker = f32::from(frame % 3) * 0.25;
                self.mark((-5.25, 2.1 - flicker), 1.31, 1.05 + flicker, [204, 104, 52], 228);
                self.mark((-5.55, 2.5 - flicker), 0.55, 0.70, [255, 191, 105], 255);
            }
            Site::Logging => {
                let x = 5.5 + f32::from(frame.saturating_sub(20).min(8)) * 0.44;
                self.line((x - 2.0, 3.0), (x + 2.3, 1.72), 0.84, shade(CREAM, 16.0), 241);
            }
            Site::Mine => {
                let x = -0.8 + f32::from(frame.saturating_sub(30).min(15)) * 0.55;
                self.cart((x, 3.0 + x * 0.115), shade(SHADE, 18.0));
            }
        }
    }

}
