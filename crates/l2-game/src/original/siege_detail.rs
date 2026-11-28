//! Native siege materials, keyed by the same building and damage codes as the
//! indexed renderer. Terrain colors follow world coordinates, not the viewport.

use std::{cell::RefCell, sync::OnceLock};
use l2_sim::{siege::{self, code}, terrain::{Battlefield, DIM, id}};
use l2_view::{Canvas, detail::SCALE, scene::*};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};

use super::{art_pack, field_detail::{meadow_color, water}, noise};

const SIDE: usize = TILE as usize * SCALE;
// Roofs and low sun shadows can be visible when their foundations are not.
const PAD: usize = 2;
const COLS: usize = VIEW_COLS + 2 * PAD;
const ROWS: usize = VIEW_ROWS + 2 * PAD;
type Surface = [Tile; COLS * ROWS];
static STONE: [OnceLock<Pixmap>; 256] = [const { OnceLock::new() }; 256];
static WOOD: [OnceLock<Pixmap>; 256] = [const { OnceLock::new() }; 256];
static WATER: [OnceLock<Pixmap>; 70] = [const { OnceLock::new() }; 70];
thread_local! {
    static SCENE: RefCell<Option<Scene>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Timber {
    #[default]
    None,
    Curtain,
    Gallery,
    Keep,
    Breach,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Tile {
    frame: u8,
    ground_bank: bool,
    breached: bool,
    timber: Timber,
}

struct Scene {
    cam: Camera,
    stone: bool,
    cells: Surface,
    layer: Pixmap,
}

pub(crate) fn draw_siege_detail(canvas: &mut Canvas, field: &Battlefield, cam: Camera, ground: Ground) {
    let stone = ground == Ground::Stone;
    let tile = |i: usize| {
        let x = cam.x as isize + (i % COLS) as isize - PAD as isize;
        let y = cam.y as isize + (i / COLS) as isize - PAD as isize;
        if !(0..DIM as isize).contains(&x) || !(0..DIM as isize).contains(&y) {
            return Tile::default();
        }
        let raw = field.at(x as usize, y as usize);
        let ground_bank = raw.tileset() != 0;
        let timber = if stone { Timber::None }
            else if raw.flags & siege::FLAG_KEEP != 0 { Timber::Keep }
            else if raw.flags & siege::FLAG_WALL != 0 { Timber::Curtain }
            else if raw.surface == siege::SURFACE_COLLAPSED || !ground_bank
                && siege::STRUCTURE_WOOD[raw.gfx as usize * 2] == code::WALL { Timber::Breach }
            else if raw.surface == siege::SURFACE_RAMPART_WALK && !ground_bank
                && !(raw.flags & 1 != 0 && siege::DOCK_FRAMES.contains(&raw.gfx)) { Timber::Gallery }
            else { Timber::None };
        let breached = timber == Timber::None
            && (raw.surface == siege::SURFACE_COLLAPSED
                || (ground_bank && (OVERLAY_BASE..=OVERLAY_CAP).contains(&(raw.gfx as usize))));
        Tile { frame: raw.gfx, ground_bank, breached, timber }
    };
    SCENE.with_borrow_mut(|cache| {
        if cache.as_ref().is_none_or(|c| c.cam != cam || c.stone != stone || c.cells.iter().enumerate().any(|(i, c)| *c != tile(i))) {
            *cache = Some(paint(cam, stone, std::array::from_fn(tile), plan(field, stone)));
        }
        let scene = cache.as_ref().unwrap();
        let width = scene.layer.width() as usize;
        canvas.blit_detail_opaque(scene.layer.data(), width, ORIGIN_X, ORIGIN_Y, FIELD_CLIP);
    });
}

fn paint(cam: Camera, stone: bool, cells: Surface, plan: Option<Plan>) -> Scene {
    let mut layer = Pixmap::new((SIDE * VIEW_COLS) as u32, (SIDE * VIEW_ROWS) as u32).unwrap();
    let pitch = layer.width() as usize;
    let mut tile = Pixmap::new(SIDE as u32, SIDE as u32).unwrap();
    for i in 0..VIEW_COLS * VIEW_ROWS {
        let (col, row) = (i % VIEW_COLS, i / VIEW_COLS);
        let cell = cells[(row + PAD) * COLS + col + PAD];
        let n = cell.frame as usize;
        let structure = !cell.ground_bank && cell.timber == Timber::None
            && ((if stone { siege::STRUCTURE_STONE[n * 2] } else { siege::STRUCTURE_WOOD[n * 2] }) != 0
                || n != 0 && siege::DOCK_FRAMES.contains(&cell.frame)
                || stone && (siege::DRAWBRIDGE_FRAMES.contains(&cell.frame) || (204..=207).contains(&n)));
        let material = if cell.ground_bank && (0xa0..=0xe5).contains(&n) {
            Some(WATER[n - 0xa0].get_or_init(|| {
                let mut p = Pixmap::new(SIDE as u32, SIDE as u32).unwrap();
                water(&mut p, n);
                p
            }))
        } else if structure {
            let atlas = if stone { &STONE } else { &WOOD };
            Some(atlas[n].get_or_init(|| building(n, stone)))
        } else { None };
        ground_tile(&mut tile, (cam.x + col, cam.y + row), structure, plan.as_ref());
        if let Some(material) = material {
            tile.draw_pixmap(0, 0, material.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), None);
        }
        if cell.breached {
            // Breached/damaged rubble is stamped in full 3D oil-painted detail in stone_fort/timber_fort
        }
        for (dy, scan) in tile.data().chunks_exact(SIDE * 4).enumerate() {
            let at = ((row * SIDE + dy) * pitch + col * SIDE) * 4;
            layer.data_mut()[at..at + SIDE * 4].copy_from_slice(scan);
        }
    }
    if !stone {
        timber_fort(&mut layer, &cells, cam, plan.as_ref());
    } else {
        stone_fort(&mut layer, &cells, cam, plan.as_ref());
    }
    Scene { cam, stone, cells, layer }
}

/// High-overhead 3D AoE2 stone fortress architecture pass: casts wall & tower shadows,
/// stamps modular oil-painted crenelated limestone curtain walls, breached wall rubble,
/// 3D round & square crenelated corner bastion towers, twin-turret stone gatehouse with
/// portcullis & drawbridge, courtyard props, and the towering 4-towered limestone keep!
fn stone_fort(p: &mut Pixmap, cells: &Surface, cam: Camera, plan: Option<&Plan>) {
    let origin = ((cam.x as i32 - PAD as i32) * TILE, (cam.y as i32 - PAD as i32) * TILE);
    let cell_center = |i: usize| {
        (
            (origin.0 + (i % COLS) as i32 * TILE + TILE / 2) as f32,
            (origin.1 + (i / COLS) as i32 * TILE + TILE / 2) as f32,
        )
    };
    let local = |(x, y): Point2| (x - cam.x as f32 * TILE as f32, y - cam.y as f32 * TILE as f32);
    let parts = art_pack::prop_siege_parts();
    let stone_kit = art_pack::prop_siege_stone();
    let bprops = art_pack::prop_battle_props();
    let keep_sprite = art_pack::prop_castle_keep();
    let s = SCALE as f32;

    let Some(plan) = plan else { return };
    let ((l, n), (r, s_wall)) = plan.bounds;

    // 1. Soft directional sun-cast shadows along the outer fortress walls and corners
    for &(ax, ay, bx, by) in &[
        (l, n, r, n),
        (l, s_wall, r, s_wall),
        (l, n, l, s_wall),
        (r, n, r, s_wall),
    ] {
        let a = local((ax, ay));
        let b = local((bx, by));
        if in_view(a, 160.0) || in_view(b, 160.0) {
            cast_band(p, a, b, 24.0);
        }
    }

    // 2. Modular oil-painted 3D Crenelated Limestone Curtain Walls & Breached Rubble (back-to-front!)
    for (i, cell) in cells.iter().enumerate() {
        let (wx, wy) = cell_center(i);
        let at = local((wx, wy));
        if !in_view(at, 64.0) {
            continue;
        }
        let f = cell.frame as usize;
        let is_wall = !cell.ground_bank && siege::STRUCTURE_STONE[f * 2] == code::WALL;
        if cell.breached {
            oval(p, (at.0 + 3.0, at.1 + 4.0), (18.0, 9.0), [24, 32, 20, 108]);
            art_pack::stamp_atlas_cell(
                p,
                stone_kit,
                3 * 256,
                256,
                at.0 * s,
                (at.1 + 16.0) * s,
                38.0 * s,
                38.0 * s,
                [1.0, 0.99, 0.96],
                0.0,
                (i & 1) != 0,
            );
            continue;
        }
        if !is_wall {
            continue;
        }
        // Leave clean space at the south gate opening for the twin-turret stone gatehouse!
        if plan.entrance && (wx - plan.gate.0).abs() < 38.0 && (wy - s_wall).abs() < 24.0 {
            continue;
        }
        // Leave clean space right at the 4 corners for the towering bastion towers
        let at_corner = ((wx - l).abs() < 18.0 || (wx - r).abs() < 18.0)
            && ((wy - n).abs() < 18.0 || (wy - s_wall).abs() < 18.0);
        if at_corner {
            continue;
        }
        let side_dist = (wx - l).abs().min((r - wx).abs());
        let end_dist = (wy - n).abs().min((s_wall - wy).abs());
        let vertical = side_dist < end_dist;
        if vertical {
            // Vertical N-S crenelated stone curtain wall (slot 1)
            let flip = wx > (l + r) * 0.5;
            art_pack::stamp_atlas_cell(
                p,
                stone_kit,
                1 * 256,
                256,
                at.0 * s,
                (at.1 + 18.0) * s,
                40.0 * s,
                38.0 * s,
                [1.02, 1.0, 0.97],
                0.0,
                flip,
            );
        } else {
            // Horizontal E-W tall 3D crenelated limestone curtain wall with merlons & arrow slits (slot 0)
            art_pack::stamp_atlas_cell(
                p,
                stone_kit,
                0,
                256,
                at.0 * s,
                (at.1 + 16.0) * s,
                36.0 * s,
                48.0 * s,
                [1.02, 1.0, 0.97],
                0.0,
                false,
            );
        }
    }

    // 3. Corner bastion towers (4 outer fortress corners) — 3D round crenelated stone towers!
    let corners = [(l, n), (r, n), (l, s_wall), (r, s_wall)];
    for (idx, &pt) in corners.iter().enumerate() {
        let at = local(pt);
        if !in_view(at, 96.0) {
            continue;
        }
        oval(p, (at.0 + 12.0, at.1 + 11.0), (28.0, 16.0), [22, 32, 20, 118]);
        oval(p, (at.0 + 6.0, at.1 + 7.5), (21.0, 12.0), [18, 26, 16, 145]);
        let slot = if idx >= 2 { 0 } else { 1 };
        let dest_w = 56.0 * s;
        let dest_h = dest_w * (parts.height as f32 / 160.0);
        art_pack::stamp_atlas_cell(
            p,
            parts,
            slot * 160,
            160,
            at.0 * s,
            (at.1 + 18.0) * s,
            dest_w,
            dest_h,
            [1.02, 1.0, 0.96],
            0.0,
            false,
        );
    }

    // 4. Grand oil-painted Twin-Turret Stone Castle Gatehouse with Iron Portcullis & Drawbridge!
    if plan.entrance {
        let gate_at = local(plan.gate);
        if in_view(gate_at, 120.0) {
            oval(p, (gate_at.0 + 10.0, gate_at.1 + 12.0), (46.0, 20.0), [22, 32, 20, 128]);
            let dest = 84.0 * s;
            art_pack::stamp_atlas_cell(
                p,
                stone_kit,
                2 * 256,
                256,
                gate_at.0 * s,
                (gate_at.1 + 26.0) * s,
                dest,
                dest,
                [1.02, 1.0, 0.97],
                0.0,
                false,
            );
        }
    }

    // 5. Courtyard village well & painted supply crates/barrels in the stone bailey
    let well_world = (
        plan.keep.0 + (r - plan.keep.0) * 0.42,
        plan.keep.1 + (s_wall - plan.keep.1) * 0.48,
    );
    let well_at = local(well_world);
    if in_view(well_at, 64.0) {
        oval(p, (well_at.0 + 4.0, well_at.1 + 4.0), (18.0, 9.5), [26, 34, 22, 108]);
        let props = art_pack::prop_world_props();
        let dest = 42.0 * s;
        art_pack::stamp_atlas_cell(
            p,
            props,
            1 * 256,
            256,
            well_at.0 * s,
            (well_at.1 + 10.0) * s,
            dest,
            dest,
            [1.0, 0.99, 0.96],
            0.0,
            false,
        );
    }
    let supply_world = (
        plan.keep.0 - (plan.keep.0 - l) * 0.44,
        plan.keep.1 + (s_wall - plan.keep.1) * 0.42,
    );
    let supply_at = local(supply_world);
    if in_view(supply_at, 64.0) {
        oval(p, (supply_at.0 + 4.0, supply_at.1 + 5.0), (20.0, 10.0), [24, 32, 20, 108]);
        let dest = 42.0 * s;
        art_pack::stamp_atlas_cell(
            p,
            bprops,
            3 * 256,
            256,
            supply_at.0 * s,
            (supply_at.1 + 12.0) * s,
            dest,
            dest,
            [1.0, 0.99, 0.96],
            0.0,
            false,
        );
    }

    // 6. Inner Keep: stamp our towering 3D 4-towered AoE2 limestone keep centered over the keep plinth!
    let keep_at = local(plan.keep);
    if in_view(keep_at, 165.0) {
        oval(p, (keep_at.0 + 18.0, keep_at.1 + 18.0), (74.0, 38.0), [22, 32, 20, 88]);
        oval(p, (keep_at.0 + 8.0, keep_at.1 + 12.0), (62.0, 31.0), [18, 26, 16, 122]);
        let dest_w = 156.0 * s;
        let dest_h = dest_w * (keep_sprite.height as f32 / keep_sprite.width as f32);
        art_pack::stamp_sprite(
            p,
            keep_sprite,
            keep_at.0 * s,
            (keep_at.1 + 42.0) * s,
            dest_w,
            dest_h,
            [1.02, 1.0, 0.97],
            0.0,
            false,
        );
    }
}

fn ground_tile(tile: &mut Pixmap, (x, y): (usize, usize), of_wall: bool, plan: Option<&Plan>) {
    // Sample macroscopic shading at logical pixels, then apply native 3x AoE2
    // grass, medieval cobblestone, and packed-earth textures directly per pixel!
    const N: usize = TILE as usize + 1;
    let origin = ((x * TILE as usize) as f32, (y * TILE as usize) as f32);
    let samples: [[[f32; 3]; N]; N] = std::array::from_fn(|j| std::array::from_fn(|i| {
        let (wx, wy) = (origin.0 + i as f32, origin.1 + j as f32);
        let grass = meadow_color(wx, wy).map(f32::from);
        plan.map_or(grass, |p| p.pigment((wx, wy), grass, of_wall))
    }));
    let is_stone = plan.is_some_and(|p| p.yard.is_none());
    let grass_tex = art_pack::grass();
    let road_tex = if is_stone { art_pack::cobble() } else { art_pack::earth() };
    let base_px = (x * SIDE) as i32;
    let base_py = (y * SIDE) as i32;
    let blend = |a: f32, b: f32, s: f32| a + (b - a) * s;
    for (i, pixel) in tile.data_mut().chunks_exact_mut(4).enumerate() {
        let (px, py) = (i % SIDE, i / SIDE);
        let pitch = SIDE / (N - 1);
        let (u, v) = (((px % pitch) as f32 + 0.5) / pitch as f32, ((py % pitch) as f32 + 0.5) / pitch as f32);
        let (col, row) = (px / pitch, py / pitch);
        let (nw, ne, sw, se) = (samples[row][col], samples[row][col + 1],
            samples[row + 1][col], samples[row + 1][col + 1]);
        let c: [f32; 3] = std::array::from_fn(|ch| {
            blend(blend(nw[ch], ne[ch], u), blend(sw[ch], se[ch], u), v)
        });
        let wx = base_px + px as i32;
        let wy = base_py + py as i32;
        // Dual-scale offset grass blending removes visible 256x256 tile seams on siege meadows
        let road_factor = ((c[0] - c[1] + 10.0) / 30.0).clamp(0.0, 1.0);
        let gs1 = grass_tex.sample_u8(wx, wy);
        let gs2 = grass_tex.sample_u8((wx >> 1) + 97, (wy >> 1) + 149);
        let rs = road_tex.sample_u8(wx, wy);
        for ch in 0..3 {
            let g_mix = f32::from(gs1[ch]) * 0.64 + f32::from(gs2[ch]) * 0.36;
            let gd = (g_mix - grass_tex.mean[ch]) * 0.56;
            let rd = (f32::from(rs[ch]) - road_tex.mean[ch]) * if is_stone { 0.86 } else { 0.72 };
            let detail = gd * (1.0 - road_factor) + rd * road_factor;
            pixel[ch] = (c[ch] + detail).clamp(0.0, 255.0) as u8;
        }
        pixel[3] = 255;
    }
}

type Point2 = (f32, f32);

#[derive(Clone, Copy)]
struct Bed {
    center: Point2,
    half: Point2,
}

struct Yard {
    beds: [Bed; 3],
    work: [Point2; 3],
    junction: Point2,
}

struct Plan {
    keep: Point2,
    gate: Point2,
    bounds: (Point2, Point2),
    entrance: bool,
    jambs: Option<(usize, usize)>,
    yard: Option<Yard>,
}

fn plan(field: &Battlefield, stone: bool) -> Option<Plan> {
    let castle = if stone { &siege::STRUCTURE_STONE } else { &siege::STRUCTURE_WOOD };
    let kind = |x, y| {
        let cell = field.at(x, y);
        if cell.tileset() == 0 { castle[cell.gfx as usize * 2] } else { 0 }
    };
    let mut kmin = (DIM, DIM);
    let mut kmax = (0, 0);
    let mut has_keep = false;
    let mut min = (DIM, DIM);
    let mut max = (0, 0);
    for y in 0..DIM {
        for x in 0..DIM {
            let cell = field.at(x, y);
            let is_keep = cell.flags & siege::FLAG_KEEP != 0 || kind(x, y) == code::KEEP;
            if is_keep {
                has_keep = true;
                kmin.0 = kmin.0.min(x); kmin.1 = kmin.1.min(y);
                kmax.0 = kmax.0.max(x); kmax.1 = kmax.1.max(y);
            }
            if matches!(kind(x, y), code::WALL | code::DRAWBRIDGE) {
                min.0 = min.0.min(x); min.1 = min.1.min(y);
                max.0 = max.0.max(x); max.1 = max.1.max(y);
            }
        }
    }
    if !has_keep {
        return None;
    }
    let keep = ((kmin.0 + kmax.0) / 2, (kmin.1 + kmax.1) / 2);
    if max.0 <= min.0 + 2 || max.1 <= min.1 + 2 || max.1 + 1 >= DIM {
        return None;
    }
    let south = max.1;
    let (start, end) = (min.0 + 2, max.0 - 2);
    let valid_gap = |x| {
        let cell = field.at(x, south + 1);
        let passage = field.at(x, south);
        (passage.tileset() == 0 && (passage.gfx == 1 || kind(x, south) == code::DRAWBRIDGE))
            && cell.terrain != id::WATER
    };
    let pick = (start..=end).filter(|&x| kind(x, south) == code::DRAWBRIDGE).min_by_key(|x| x.abs_diff(keep.0))
        .or_else(|| (start..=end).filter(|&x| valid_gap(x)).min_by_key(|x| x.abs_diff(keep.0)));
    let opening = pick.map(|first| {
        let is_open = |x| kind(x, south) == code::DRAWBRIDGE || valid_gap(x);
        let l = (start..first).rev().take_while(|&x| is_open(x)).last().unwrap_or(first);
        let r = (first + 1..=end).take_while(|&x| is_open(x)).last().unwrap_or(first);
        (l, r)
    });
    // A closed fortress still has a courtyard path, but it ends short of the wall.
    let gate_x = opening.map_or(keep.0 as f32, |(l, r)| (l + r) as f32 * 0.5);
    let units = |(x,y): (usize,usize)| ((x as f32 + 0.5) * TILE as f32, (y as f32 + 0.5) * TILE as f32);
    let (keep, (l, n), (r, s)) = (units(keep), units(min), units(max));
    let gate = ((gate_x + 0.5) * TILE as f32, s);
    let yard = (!stone).then(|| {
        let w = r - l;
        let h = s - n;
        let bed = |x, y, hw, hh| Bed { center: (x, y), half: (hw, hh) };
        Yard {
            beds: [
                bed(l + w * 0.103, n + h * 0.37, (w * 0.035).min(27.0), (h * 0.082).min(48.0)),
                bed(l + w * 0.174, n + h * 0.41, (w * 0.023).min(18.0), (h * 0.061).min(35.0)),
                bed(r - w * 0.108, n + h * 0.42, (w * 0.036).min(28.0), (h * 0.086).min(49.0)),
            ],
            work: [
                (l + w * 0.139, n + h * 0.634),
                (r - w * 0.12, n + h * 0.704),
                (keep.0 - w * 0.14, keep.1 + h * 0.078),
            ],
            junction: (keep.0 * 0.55 + gate.0 * 0.45, keep.1 + (s - keep.1) * 0.53),
        }
    });
    Some(Plan { keep, gate, bounds: ((l, n), (r, s)), entrance: pick.is_some(),
        jambs: opening.map(|(l, r)| (l - 1, r + 1)), yard })
}

impl Plan {
    fn pigment(&self, q: Point2, grass: [f32; 3], wall: bool) -> [f32; 3] {
        if let Some(yard) = &self.yard {
            return self.timber_ground(q, grass, yard);
        }
        self.stone_ground(q, grass, wall)
    }

    fn timber_ground(&self, q @ (x, y): Point2, grass: [f32; 3], yard: &Yard) -> [f32; 3] {
        let ((l, n), (r, s)) = self.bounds;
        let dx = (l - x).max(x - r);
        let dy = (n - y).max(y - s);
        let edge = dx.max(dy);
        let lit = if dx > dy { if x < l { 0.6 } else { -0.7 } }
            else if y < n { 0.55 } else { -1.0 };
        let fold = (x * 0.055 + y * 0.084).sin() + (x * 0.146 - y * 0.178).cos() * 0.43;
        let drift = (x * 0.018 + y * 0.032).sin() * (x * 0.022 - y * 0.021).cos();
        let ragged = (x * 0.13 + y * 0.20).sin() * 1.5 + drift * 3.2;
        let porch = (self.keep.0, self.keep.1 + 21.0);
        let end = if self.entrance { self.gate } else { (self.gate.0, s - 64.0) };
        let (ax, ay) = self.gate;
        let approach = [(ax - 13.0, ay + 83.0), (ax - 60.0, ay + 240.0)];
        let mut drive = distance(q, porch, yard.junction).min(distance(q, yard.junction, end));
        if self.entrance {
            drive = drive.min(distance(q, self.gate, approach[0])).min(distance(q, approach[0], approach[1]));
        }
        let road = 1.0 - smooth(15.0, 21.0, drive + ragged);
        let lane = |a, b, width| 1.0 - smooth(width - 5.5, width, distance(q, a, b) + ragged);
        let pad = |(cx, cy), (hx, hy)| {
            let (u, v) = ((x - cx) / hx, (y - cy) / hy);
            1.0 - smooth(0.77, 1.06, u * u + v * v + fold * 0.11)
        };

        // The hardpan is continuous beneath the hall apron, workshop, and
        // kitchen-garden headlands. It meets the drive but leaves a grass bailey.
        let [west, east, near] = yard.work;
        let headland = |i: usize| {
            let bed = yard.beds[i];
            (bed.center.0, bed.center.1 + bed.half.1 + 4.0)
        };
        let tracks = lane(porch, near, 28.0).max(lane(near, headland(1), 18.0))
            .max(lane(west, headland(1), 16.0)).max(lane(east, headland(2), 15.0))
            .max(lane(west, yard.junction, 21.0)).max(lane(yard.junction, east, 20.0));
        let turning = pad(yard.junction, (((r - l) * 0.12).clamp(38.0, 76.0), 35.0));
        let work = pad(west, (43.0, 31.0)).max(pad(east, (43.0, 34.0))).max(pad(near, (43.0, 32.0)));
        let apron = pad(porch, (41.0, 29.0))
            .max(lane(headland(0), headland(1), 18.0));
        let mut gardens: f32 = 0.0;
        let mut loam: f32 = 0.0;
        let mut bed_toe: f32 = 0.0;
        for bed in &yard.beds {
            let bx = (x - bed.center.0).abs() - bed.half.0;
            let by = (y - bed.center.1).abs() - bed.half.1;
            let rim = bx.max(by) + bx.min(by).max(0.0) * 0.42 + ragged * 0.42;
            gardens = gardens.max(1.0 - smooth(6.5, 12.0, rim));
            loam = loam.max(1.0 - smooth(-0.8, 1.8, rim));
            let toe = (bx.max(y - bed.center.1 - bed.half.1 - 1.0) + 0.7).abs();
            bed_toe = bed_toe.max((1.0 - smooth(0.7, 3.3, toe))
                * smooth(bed.center.1 + bed.half.1 - 1.0, bed.center.1 + bed.half.1 + 1.0, y));
        }
        let base = ((x - self.keep.0).abs() - 16.2).max((y - self.keep.1 - 3.4).abs() - 12.0);
        let plinth = 1.0 - smooth(-0.2, 4.6, base);
        let path = (1.0 - smooth(5.0, 13.5, (edge + 58.0 + ragged).abs())) * 0.84;
        let verge = 0.58 + 0.36 * smooth(-0.63, 0.60, fold + drift * 0.40);
        let hardpan = (tracks * verge).max(turning * 0.83).max(work * 0.89)
            .max(apron * 0.92).max(gardens * 0.73).max(path);
        let earth = (1.0 - smooth(4.0, 23.0, (edge - 10.0 - ragged * 0.5).abs()))
            * (1.0 - road) * 0.68;
        let dust = hardpan.max(road).max(earth);
        let ruts = (1.0 - smooth(0.9, 3.5, (drive - 7.5 - ragged * 0.32).abs())) * road;
        let hash = noise(x as i32, y as i32, 0xd8ec_12a5);
        let grain = (hash >> 24) as f32 * (1.0 / 255.0) - 0.5;
        let grit = grain * (2.0 + dust * 13.0);
        let fleck = match hash & 63 {
            0..=3 => 21.0 * dust,
            4..=6 => -14.0 * dust,
            _ => 0.0,
        };

        let packed = [142.0, 113.0, 79.0];
        let worn = [175.0, 143.0, 100.0];
        let soil = [111.0, 81.0, 52.0];
        let road_mix = road * (1.0 - apron * 0.56 - work * 0.21);
        let ground: [f32; 3] = std::array::from_fn(|i| {
            let color = grass[i] + (packed[i] - grass[i]) * dust;
            let color = color + (worn[i] - color) * road_mix;
            color + (soil[i] - color) * loam + fold * dust * 12.0 + grit + fleck
                - ruts * (13.0 + fold * 5.0) - plinth * 25.0 - bed_toe * 13.0
        });

        // Cut faces have exposed earth and a turf crest; unlike cast shadows
        // the ditch has a floor and a lit bank on its opposite side.
        let cut = edge - 45.0 + ragged * 0.79;
        let across = cut.abs();
        if across >= 17.1 { return ground; }
        let unbridged = if self.entrance {
            1.0 - (1.0 - smooth(22.0, 29.0, drive)) * smooth(s + 10.0, s + 26.0, y)
        } else { 1.0 };
        let ditch = (1.0 - smooth(9.5, 13.5, across)) * unbridged;
        let floor = 1.0 - smooth(2.0, 5.9, across + cut * 0.16);
        let lip = (1.0 - smooth(0.9, 3.9, (across - 13.2).abs())) * unbridged;
        let along = if dx > dy { y } else { x };
        let ribs = (along * 0.78 + cut * 0.58).sin() * 4.1 + fold * 8.5;
        let face_light = -(1.0 - floor) * cut.signum() * lit;
        let bank = [154.0, 130.0, 88.0];
        let bottom = [54.0, 44.0, 30.0];
        std::array::from_fn(|i| {
            let cut_earth = bank[i] + (bottom[i] - bank[i]) * floor
                + face_light * 38.0 + grain * 18.0 + ribs * (1.0 - floor);
            ground[i] + (cut_earth - ground[i]) * ditch
                + lip * (0.76 + face_light * 0.32) * [24.0, 26.0, 10.0][i]
        })
    }

    fn stone_ground(&self, (x, y): Point2, grass: [f32; 3], wall: bool) -> [f32; 3] {
        let ((left, north), (right, south)) = self.bounds;
        let (dx, dy) = ((left - x).max(x - right), (north - y).max(y - south));
        let border = dx.max(dy);
        let light = if dx > dy { if x < left { 1.0 } else { -0.7 } }
            else if y < north { 0.74 } else { -1.0 };
        let smooth = |a: f32, b: f32, d: f32| {
            let t = ((d - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let wear = self.wear((x, y));
        let ripple = (x * 0.057 + y * 0.039).sin() + (x * 0.132 - y * 0.104).cos() * 0.45;
        let compacted = (1.0 - smooth(-24.0, 3.0, border)) * (0.52 + ripple * 0.12);
        let drive = smooth(0.14, 0.94, wear);
        let terrace = (1.0 - smooth(9.0, 42.0, (border - 18.0).abs())) * (1.0 - drive);
        let cut_at = border + ripple * 3.5 - 43.0;
        let trench = (1.0 - smooth(4.5, 19.0, cut_at.abs())) * (1.0 - drive);
        let cut_light = trench * cut_at.clamp(-13.0, 13.0) * light * 1.34;
        let shadow = self.wall_shadow((x,y)) * (1.0 - drive * 0.65);
        let (sx, sy) = if x < self.keep.0 {
            (x - (left + 68.0) - ripple * 1.7, y - (north + (south - north) * 0.29))
        } else {
            (right - 68.0 - x + ripple * 1.7, y - (north + (south - north) * 0.38))
        };
        // Low kitchen gardens: use pigment rather than obstacle silhouettes
        // and leave the road from the gate clear.
        let garden = (1.0 - smooth(39.0, 47.0, sx.abs()))
            * (1.0 - smooth(45.0, 60.0, sy.abs()))
            * (1.0 - smooth(0.05, 0.31, wear))
            * (1.0 - smooth(-57.0, -37.0, border));
        let row = ((sx + sy * 0.08) * 0.43).sin();
        let gravel = (x * 0.38 + y * 0.71).sin() * (x * 0.29 - y * 0.62).cos();
        let road = [194.0, 170.0, 128.0];
        std::array::from_fn(|i| {
            let dust = (compacted + drive * 0.82).clamp(0.0, 0.94);
            let mixed = grass[i] + (road[i] - grass[i]) * dust;
            let bed = [104.0, 105.0, 63.0][i] + row * [13.0, 17.0, 6.0][i] + gravel * 2.9;
            let mixed = mixed + (bed - mixed) * garden * 0.91;
            mixed + terrace * [16.0, 13.0, 3.0][i] - trench * [28.0, 34.0, 18.0][i]
                + cut_light * 1.18 + ripple * (1.0 + dust * 2.6) + gravel * dust * 2.2
                - shadow * 38.0 - if wall { 10.0 } else { 0.0 }
        })
    }

    fn wear(&self, q: Point2) -> f32 {
        let (x,y) = q;
        let ((left, north), (right, south)) = self.bounds;
        let middle_y = self.keep.1 + (south - self.keep.1) * 0.55;
        let junction = (self.keep.0 * 0.62 + self.gate.0 * 0.38, middle_y);
        let end = if self.entrance { self.gate } else { (self.gate.0, south - 42.0) };
        let near = |a,b,w: f32| (1.0 - distance(q,a,b) / w).clamp(0.0,1.0);
        let mut lane = near(self.keep,junction,36.0).max(near(junction,end,34.0));
        if self.entrance {
            lane = lane.max(near(self.gate,(self.gate.0 - 46.0, south + 250.0),32.0));
        }
        let quadrangle = near((left + 40.0,middle_y + 20.0),junction,24.0)
            .max(near(junction,(right - 34.0,middle_y - 18.0),25.0));
        let wallwalk = if (north + 6.0..=south - 18.0).contains(&y) {
            (1.0 - ((x - left - 26.0).abs().min((right - x - 23.0).abs()) / 34.0)).max(0.0)
        } else { 0.0 };
        let yard = (1.0 - ((x - self.keep.0).hypot(y - self.keep.1) / 84.0)).max(0.0);
        lane.max(quadrangle * 0.79).max(yard * 0.8).max(wallwalk * 0.52)
    }

    fn wall_shadow(&self, (x,y): Point2) -> f32 {
        let ((l,n),(r,s)) = self.bounds;
        let along_x = (l - 6.0..=r + 22.0).contains(&x);
        let along_y = (n + 3.0..=s + 20.0).contains(&y);
        let band = |a: f32, b| {
            let d = a - b;
            if (0.0..=31.0).contains(&d) { 1.0 - d / 31.0 } else { 0.0 }
        };
        let horizontal = if along_x { band(y,n).max(band(y,s)) } else { 0.0 };
        let vertical = if along_y { band(x,l).max(band(x,r)) } else { 0.0 };
        horizontal.max(vertical)
    }
}

fn smooth(a: f32, b: f32, d: f32) -> f32 {
    let t = ((d - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn distance((x,y): Point2, (ax,ay): Point2, (bx,by): Point2) -> f32 {
    let (dx,dy) = (bx-ax,by-ay);
    let t = (((x-ax)*dx+(y-ay)*dy)/(dx*dx+dy*dy)).clamp(0.0,1.0);
    (x-ax-t*dx).hypot(y-ay-t*dy)
}

type Ink = [u8; 4];
const TARRED: Ink = [63, 46, 34, 255];
const BEAM: Ink = [107, 70, 44, 255];
const SAPWOOD: Ink = [170, 123, 76, 255];

#[derive(Clone, Copy)]
struct Run {
    vertical: bool,
    inward: f32,
}

impl Run {
    fn point(self, (x, y): Point2, along: f32, across: f32) -> Point2 {
        let across = across * self.inward;
        if self.vertical { (x + across, y + along) } else { (x + along, y + across) }
    }

    fn face(self, p: &mut Pixmap, at: Point2, (a, b, c, d): (f32, f32, f32, f32), ink: Ink) {
        let (x1, y1) = self.point(at, a, b);
        let (x2, y2) = self.point(at, c, d);
        rect(p, (x1.min(x2), y1.min(y2), (x1 - x2).abs(), (y1 - y2).abs()), ink);
    }
}

#[derive(Clone, Copy)]
enum Work {
    Empty,
    Wall(Run),
    Platform,
    Corner,
    Jamb,
    Gallery { run: Run, tie: Option<f32>, stairs: bool },
    Hall,
    Breach,
}

fn timber_fort(p: &mut Pixmap, cells: &Surface, cam: Camera, plan: Option<&Plan>) {
    let origin = ((cam.x as i32 - PAD as i32) * TILE, (cam.y as i32 - PAD as i32) * TILE);
    let center = |i: usize| ((origin.0 + (i % COLS) as i32 * TILE + TILE / 2) as f32,
        (origin.1 + (i / COLS) as i32 * TILE + TILE / 2) as f32);
    let local = |(x, y): Point2| (x - cam.x as f32 * TILE as f32, y - cam.y as f32 * TILE as f32);
    let works: [Work; COLS * ROWS] = std::array::from_fn(|i| {
        let tile = cells[i];
        let (x, y) = center(i);
        let mut nearest = Run { vertical: tile.frame == 119, inward: 1.0 };
        let mut corner = false;
        let mut jamb = false;
        if let Some(plan) = plan {
            let ((l, n), (r, s)) = plan.bounds;
            let side = (x - l).abs().min((r - x).abs());
            let end = (y - n).abs().min((s - y).abs());
            nearest = if side < end {
                Run { vertical: true, inward: if x < (l + r) * 0.5 { 1.0 } else { -1.0 } }
            } else {
                Run { vertical: false, inward: if y < (n + s) * 0.5 { 1.0 } else { -1.0 } }
            };
            corner = side == 0.0 && end == 0.0;
            jamb = y == s && plan.jambs.is_some_and(|(a, b)| {
                let x = (x as usize) / TILE as usize;
                x == a || x == b
            });
        }
        match tile.timber {
            Timber::Curtain if jamb => Work::Jamb,
            Timber::Curtain if corner => Work::Corner,
            Timber::Curtain if tile.frame == 120 => Work::Platform,
            Timber::Curtain => Work::Wall(nearest),
            Timber::Gallery => {
                let neighbor = |run: Run, steps| {
                    let (nx, ny) = run.point(((i % COLS) as f32, (i / COLS) as f32), 0.0, steps);
                    if (0.0..COLS as f32).contains(&nx) && (0.0..ROWS as f32).contains(&ny) {
                        cells[ny as usize * COLS + nx as usize].timber
                    } else { Timber::None }
                };
                let left = Run { vertical: true, inward: 1.0 };
                let right = Run { vertical: true, inward: -1.0 };
                let north = Run { vertical: false, inward: 1.0 };
                let south = Run { vertical: false, inward: -1.0 };
                let mut tie = None;
                for steps in [1.0, 2.0] {
                    if let Some(run) = [nearest, left, north, right, south].into_iter().find(|&run| {
                        neighbor(run, -steps) == Timber::Curtain
                            && (steps == 1.0 || neighbor(run, -1.0) == Timber::None)
                    }) {
                        nearest = run;
                        tie = Some(steps * TILE as f32);
                        break;
                    }
                }
                let beat = (if nearest.vertical { y } else { x }) as i32 / TILE;
                let stairs = beat.rem_euclid(7) == 2 && neighbor(nearest, 1.0) == Timber::None;
                Work::Gallery { run: nearest, tie, stairs }
            }
            Timber::Keep => Work::Hall,
            Timber::Breach => Work::Breach,
            Timber::None => Work::Empty,
        }
    });

    // Match the landings to the actual stairs; the supports and shadows pass
    // over these ground marks rather than competing with them.
    for (i, work) in works.iter().enumerate() {
        let at = local(center(i));
        if !in_view(at, 61.0) { continue; }
        match *work {
            Work::Gallery { run, stairs: true, .. } => gallery_landing(p, at, run),
            Work::Hall => hall_landing(p, at),
            _ => {}
        }
    }

    // First lay all shadows on the landscape, not the neighbouring roof or
    // walkway. Ground, framing, decks and towers can then overlap naturally.
    for (i, work) in works.iter().enumerate() {
        let at = local(center(i));
        if !in_view(at, 61.0) { continue; }
        match *work {
            Work::Wall(run) => {
                let a = run.point(at, -16.0, 0.0);
                let b = run.point(at, 16.0, 0.0);
                cast_band(p, a, b, 21.0);
            }
            Work::Corner | Work::Jamb => cast_box(p, at, (13.5, 10.0), 34.0),
            Work::Platform => cast_box(p, at, (14.0, 10.0), 24.0),
            Work::Gallery { run, .. } => {
                cast_band(p, run.point(at, -16.0, -8.0), run.point(at, 16.0, -8.0), 13.0);
            }
            Work::Hall => cast_box(p, at, (17.0, 11.0), 42.0),
            _ => {}
        }
    }
    if let Some(yard) = plan.and_then(|plan| plan.yard.as_ref()) {
        dress_yard(p, yard, local);
    }
    for (i, work) in works.iter().enumerate() {
        if let Work::Gallery { run, tie, stairs } = *work {
            let (x, y) = center(i);
            let at = local((x, y));
            if !in_view(at, 58.0) { continue; }
            let seed = noise(x as i32, y as i32, 0x2367);
            gallery(p, at, run, tie, stairs, seed);
        }
    }
    for (i, work) in works.iter().enumerate() {
        let (x, y) = center(i);
        let at = local((x, y));
        if !in_view(at, 64.0) { continue; }
        let seed = || noise(x as i32, y as i32, 0xbc41);
        match *work {
            Work::Wall(run) => curtain(p, at, run, seed()),
            Work::Corner => watchtower(p, at, false),
            Work::Jamb => {
                // If there's a real fort entrance, we stamp the grand Timber Gatehouse once below;
                // otherwise crown the jamb with a corner watchtower.
                if plan.is_none_or(|pl| !pl.entrance) {
                    watchtower(p, at, true);
                }
            }
            Work::Platform => watchtower(p, at, (i & 1) != 0),
            Work::Hall => longhouse(p, at, seed()),
            Work::Breach => breach(p, at, seed()),
            Work::Empty | Work::Gallery { .. } => {}
        }
    }
    // Stamp the grand oil-painted Pitched-Roof Timber Fort Gatehouse with Plank Bridge!
    if let Some(pl) = plan.filter(|pl| pl.entrance) {
        let gate_at = local(pl.gate);
        if in_view(gate_at, 110.0) {
            oval(p, (gate_at.0 + 8.0, gate_at.1 + 10.0), (40.0, 18.0), [24, 34, 20, 128]);
            let wood_kit = art_pack::prop_siege_wood();
            let s = SCALE as f32;
            let dest = 78.0 * s;
            art_pack::stamp_atlas_cell(
                p,
                wood_kit,
                2 * 256,
                256,
                gate_at.0 * s,
                (gate_at.1 + 26.0) * s,
                dest,
                dest,
                [1.03, 1.0, 0.96],
                0.0,
                false,
            );
        }
    }
}

fn offset((x, y): Point2, dx: f32, dy: f32) -> Point2 { (x + dx, y + dy) }

fn gallery_landing(p: &mut Pixmap, at: Point2, run: Run) {
    let verge = [(-10.9, 22.0), (9.1, 22.0), (12.6, 37.0), (6.3, 46.6), (-8.3, 44.9), (-12.6, 35.1)]
        .map(|(a, d)| run.point(at, a, d));
    poly(p, &verge, [146, 114, 78, 222]);
    let toe = run.point(at, 0.0, 29.3);
    let radii = if run.vertical { (4.6, 8.8) } else { (8.5, 3.3) };
    oval(p, offset(toe, 0.4, 0.5), radii, [66, 51, 34, 111]);
    for (a, d, w, h, shade) in [
        (-3.5, 32.0, 3.5, 1.9, 2), (3.5, 34.8, 3.1, 2.1, -12),
        (-1.2, 38.2, 3.2, 1.8, 8), (5.2, 40.0, 1.7, 1.0, -4), (-3.8, 42.3, 2.2, 1.2, -13),
    ] {
        sett(p, run.point(at, a, d), (w, h), shade);
    }
}

fn hall_landing(p: &mut Pixmap, at: Point2) {
    poly(p, &[offset(at, -17.0, 12.8), offset(at, 12.2, 11.7), offset(at, 12.8, 17.7),
        offset(at, -10.9, 18.6), offset(at, -17.4, 16.7)], [80, 63, 46, 132]);
    for (dx, dy, w, h, shade) in [
        (-5.6, 20.4, 4.0, 2.1, 5), (2.9, 20.8, 3.8, 2.3, -3),
        (-6.2, 25.4, 4.3, 2.3, -8), (2.8, 25.6, 3.8, 2.1, 9),
        (-5.1, 30.3, 3.6, 1.9, 6), (3.3, 29.8, 3.2, 1.7, -11),
        (-1.9, 34.4, 3.6, 1.6, -15),
    ] {
        sett(p, offset(at, dx, dy), (w, h), shade);
    }
}

fn sett(p: &mut Pixmap, (x, y): Point2, (w, h): Point2, shade: i16) {
    let stone = [(x - w, y - h * 0.16), (x - w * 0.57, y - h),
        (x + w * 0.47, y - h * 0.87), (x + w, y - h * 0.10),
        (x + w * 0.74, y + h * 0.76), (x - w * 0.48, y + h)];
    poly(p, &stone.map(|q| offset(q, 0.32, 0.62)), [78, 64, 48, 152]);
    poly(p, &stone, timber_tone([156, 143, 112], shade));
    stroke(p, stone[1], stone[2], 0.53, timber_tone([186, 165, 126], shade));
}

fn cast_band(p: &mut Pixmap, a: Point2, b: Point2, reach: f32) {
    for (fade, ink) in [(1.13, [32, 47, 38, 17]), (0.97, [32, 47, 38, 34]),
        (0.72, [32, 47, 38, 47]), (0.34, [32, 47, 38, 48])]
    {
        let d = reach * fade;
        poly(p, &[a, b, offset(b, d * 0.79, d * 0.57), offset(a, d * 0.79, d * 0.57)], ink);
    }
}

fn cast_box(p: &mut Pixmap, (x, y): Point2, (w, h): Point2, reach: f32) {
    oval(p, (x + 2.4, y + 3.1), (w + 2.8, h + 3.5), [32, 47, 38, 65]);
    for (fade, ink) in [(1.13, [32, 47, 38, 18]), (0.94, [32, 47, 38, 26]),
        (0.74, [32, 47, 38, 36]), (0.56, [32, 47, 38, 43]), (0.29, [32, 47, 38, 58])]
    {
        let dy = reach * fade * 0.57;
        let dx = reach * fade * 0.79;
        poly(p, &[(x - w, y - h), (x + w, y - h), (x + w + dx, y - h + dy),
            (x + w + dx, y + h + dy), (x - w + dx, y + h + dy), (x - w, y + h)], ink);
    }
}

fn timber_tone(base: [u8; 3], shade: i16) -> Ink {
    let [r, g, b] = base.map(|ch| (i16::from(ch) + shade).clamp(0, 255) as u8);
    [r, g, b, 255]
}

fn gallery(p: &mut Pixmap, (x, y): Point2, run: Run, tie: Option<f32>, stairs: bool, seed: u32) {
    let at = (x, y);
    let floor = (x, y - 6.0);
    if let Some(depth) = tie {
        let inner = if run.vertical { 11.0 } else { 8.0 };
        // The bank rises beneath the fighting gallery. Raised cross-ties
        // socket into the stakes, with feet below the open inner edge.
        run.face(p, at, (-16.0, -depth + 2.0, 16.0, 12.8), [129, 105, 67, 255]);
        run.face(p, at, (-16.0, -depth + 2.0, 16.0, -10.0), [138, 110, 70, 255]);
        run.face(p, at, (-16.0, 9.7, 16.0, 12.5), [102, 80, 51, 255]);
        for post in [-11.0, 7.0] {
            let a = run.point(floor, post, -depth);
            let b = run.point(floor, post, inner);
            stroke(p, a, b, 3.7, TARRED);
            stroke(p, offset(a, -0.5, -0.7), offset(b, -0.5, -0.7), 1.2, SAPWOOD);
            let foot = run.point(at, post, 12.0);
            stroke(p, b, offset(foot, 0.0, 3.5), 2.6, BEAM);
            let brace = run.point(floor, post + 5.6, 11.5);
            stroke(p, brace, offset(foot, 0.2, 2.5), 1.7, TARRED);
        }
    }
    run.face(p, at, (-16.0, -11.6, 16.0, 12.3), TARRED);
    run.face(p, floor, (-16.0, -12.4, 16.0, 11.5), [102, 73, 50, 255]);
    for board in 0..5 {
        let u = -11.8 + board as f32 * 4.6;
        let n = noise(board, 4, seed);
        let tone = timber_tone([153, 119, 82], (n % 21) as i16 - 10);
        run.face(p, floor, (-16.0, u, 16.0, u + 4.13), tone);
        run.face(p, floor, (-16.0, u, 16.0, u + 0.52), timber_tone([179, 142, 96], (n % 17) as i16 - 8));
        let join = ((n >> 8) % 23) as f32 - 11.0;
        run.face(p, floor, (join, u + 0.5, join + 0.55, u + 4.13), BEAM);
    }
    run.face(p, floor, (-16.0, 10.4, 16.0, 12.4), SAPWOOD);
    for along in [-11.0, 7.0] {
        let foot = run.point(at, along, 11.8);
        let post = offset(foot, 0.0, -11.0);
        stroke(p, foot, post, 2.2, TARRED);
        stroke(p, offset(foot, -0.55, -0.7), offset(post, -0.55, -0.7), 0.75, SAPWOOD);
    }
    if stairs {
        // The staircase runs from the inner rail down into the bailey.
        run.face(p, at, (-9.0, 10.0, 9.0, 32.0), [82, 59, 38, 103]);
        for tread in 0..6 {
            let t = tread as f32;
            let at = (x, y - (6.0 - t));
            let v = 10.0 + t * 3.35;
            run.face(p, at, (-7.5, v, 7.5, v + 4.3), BEAM);
            run.face(p, at, (-7.5, v + 0.18, 7.5, v + 2.6), [170, 131, 87, 255]);
            run.face(p, at, (-7.1, v + 0.35, 7.1, v + 0.95), [190, 153, 106, 255]);
        }
        for along in [-8.0, 8.0] {
            let top = run.point((x, y - 9.0), along, 10.0);
            let end = run.point((x, y - 1.5), along, 29.7);
            stroke(p, top, end, 1.6, BEAM);
        }
    }
}

fn curtain(p: &mut Pixmap, (x, y): Point2, run: Run, _seed: u32) {
    let wood_kit = art_pack::prop_siege_wood();
    let s = SCALE as f32;
    if run.vertical {
        // Oil-painted North-South pointed-log palisade wall with inner timber rampart (slot 1)
        // Flip horizontally on east walls so the sharpened stakes ALWAYS face outward!
        let flip = run.inward < 0.0;
        art_pack::stamp_atlas_cell(
            p,
            wood_kit,
            1 * 256,
            256,
            x * s,
            (y + 18.0) * s,
            38.0 * s,
            36.0 * s,
            [1.02, 1.0, 0.96],
            0.0,
            flip,
        );
    } else {
        // Oil-painted East-West pointed-log palisade wall with iron-lashed tie beams (slot 0)
        art_pack::stamp_atlas_cell(
            p,
            wood_kit,
            0,
            256,
            x * s,
            (y + 16.0) * s,
            36.0 * s,
            48.0 * s,
            [1.03, 1.0, 0.96],
            0.0,
            false,
        );
    }
}

fn watchtower(p: &mut Pixmap, (x, y): Point2, flip: bool) {
    let wood_kit = art_pack::prop_siege_wood();
    let s = SCALE as f32;
    oval(p, (x + 8.0, y + 8.0), (24.0, 13.0), [24, 34, 20, 126]);
    let dest = 56.0 * s;
    art_pack::stamp_atlas_cell(
        p,
        wood_kit,
        3 * 256,
        256,
        x * s,
        (y + 18.0) * s,
        dest,
        dest,
        [1.03, 1.0, 0.96],
        0.0,
        flip,
    );
}

fn stroke(p: &mut Pixmap, a: Point2, b: Point2, width: f32, ink: Ink) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx.hypot(dy);
    if length < f32::EPSILON { return; }
    let (u, v) = (dy * width / (2.0 * length), -dx * width / (2.0 * length));
    poly(p, &[offset(a, u, v), offset(b, u, v), offset(b, -u, -v), offset(a, -u, -v)], ink);
}

fn longhouse(p: &mut Pixmap, (x, y): Point2, _seed: u32) {
    let parts = art_pack::prop_siege_parts();
    let s = SCALE as f32;
    let dest_w = 74.0 * s;
    let dest_h = dest_w * (parts.height as f32 / 160.0);
    art_pack::stamp_atlas_cell(
        p,
        parts,
        3 * 160,
        160,
        x * s,
        (y + 21.0) * s,
        dest_w,
        dest_h,
        [1.04, 1.01, 0.96],
        0.0,
        false,
    );
}

fn breach(p: &mut Pixmap, (x, y): Point2, seed: u32) {
    for k in 0..6 {
        let n = noise(k, 5, seed);
        let a = (x + (n % 25) as f32 - 12.0, y + ((n >> 8) % 18) as f32 - 6.0);
        let b = offset(a, ((n >> 16) % 7) as f32 - 2.0, -3.3 - ((n >> 21) % 4) as f32);
        stroke(p, offset(a, 1.4, 1.2), offset(b, 2.0, 2.0), 2.7, [53, 44, 31, 117]);
        stroke(p, a, b, 2.5, BEAM);
        stroke(p, offset(a, -0.4, -0.45), offset(b, -0.4, -0.45), 0.85, SAPWOOD);
    }
}

fn dress_yard(p: &mut Pixmap, yard: &Yard, local: impl Fn(Point2) -> Point2) {
    for (i, bed) in yard.beds.iter().enumerate() {
        let at = local(bed.center);
        if in_view(at, 62.0) { kitchen_bed(p, at, bed.half, i as u32 + 0x29); }
    }
    for (i, &work) in yard.work.iter().enumerate() {
        let at = local(work);
        if in_view(at, 46.0) { working_ground(p, at, i); }
    }
    // Medieval stone village well, handcart & barrels beside the wooden fort yard junction
    let well_at = local((yard.junction.0 + 34.0, yard.junction.1 - 12.0));
    if in_view(well_at, 64.0) {
        oval(p, (well_at.0 + 4.0, well_at.1 + 4.0), (17.0, 9.0), [36, 32, 22, 118]);
        let props = art_pack::prop_world_props();
        let s = SCALE as f32;
        let dest = 40.0 * s;
        art_pack::stamp_atlas_cell(
            p,
            props,
            1 * 256,
            256,
            well_at.0 * s,
            (well_at.1 + 10.0) * s,
            dest,
            dest,
            [1.02, 1.0, 0.95],
            0.0,
            true,
        );
    }
}

fn in_view((x, y): Point2, margin: f32) -> bool {
    (-margin..VIEW_COLS as f32 * TILE as f32 + margin).contains(&x)
        && (-margin..VIEW_ROWS as f32 * TILE as f32 + margin).contains(&y)
}

fn kitchen_bed(p: &mut Pixmap, (x, y): Point2, (w, h): Point2, seed: u32) {
    let rows = (w / 5.2).ceil() as i32;
    let plants = (h / 5.5).ceil() as i32;
    if rows < 2 || plants < 2 { return; }
    let spacing = 2.0 * w / (rows + 1) as f32;
    // Sunlit shoulders of the furrows and dark flanks are laid before the
    // separate crop rows, with a deliberate walking gap between beds.
    for row in 0..rows {
        let bx = x - w + (row as f32 + 1.0) * spacing;
        let wav = (noise(row, 0, seed) % 7) as f32 * 0.29;
        poly(p, &[(bx - 2.6, y - h + 4.1), (bx + 0.5 + wav, y - h + 1.7), (bx + 2.4, y + h - 4.2),
            (bx + 0.2, y + h - 1.2), (bx - 1.2 + wav, y + h * 0.4)],
            [151, 110, 68, 185]);
        stroke(p, (bx + 2.9, y - h + 4.0), (bx + 2.9 - wav, y + h - 3.1), 1.75, [74, 60, 39, 144]);
        for i in 0..plants {
            let n = noise(row, i, seed);
            let px = bx + ((n % 13) as f32 - 6.0) * 0.20;
            let py = y - h + 4.0 + (2.0 * h - 8.0) * (i as f32 + 0.5) / plants as f32
                + (((n >> 8) % 11) as f32 - 5.0) * 0.19;
            let delta = ((n >> 18) % 19) as i16 - 7;
            let roots = row % 2 == 1;
            oval(p, (px + 0.9, py + 0.8), (2.6, 1.7), [45, 52, 30, 111]);
            oval(p, (px, py), (2.15, 1.8), timber_tone(if roots { [84, 100, 55] } else { [74, 102, 54] }, delta));
            oval(p, (px - 0.55, py - 0.7), (1.2, 0.8),
                timber_tone(if roots { [129, 138, 65] } else { [113, 132, 78] }, delta));
        }
    }
    // Flush edging stays visually low; the bottom end is open to the track.
    stroke(p, (x - w, y + h * 0.44), (x - w, y - h + 1.6), 1.55, [103, 75, 43, 200]);
    stroke(p, (x - w - 0.45, y + h * 0.44), (x - w - 0.45, y - h + 1.6), 0.55, [185, 152, 91, 208]);
    stroke(p, (x - w, y - h + 1.6), (x + w, y - h + 1.6), 1.3, [167, 122, 70, 215]);
}

fn working_ground(p: &mut Pixmap, (x, y): Point2, kind: usize) {
    // Oil-painted courtyard supply clusters (stacked timber logs, banded oak barrels, crates & cart wheel)
    oval(p, (x + 4.0, y + 4.5), (21.0, 10.5), [36, 32, 22, 112]);
    let bprops = art_pack::prop_battle_props();
    let s = SCALE as f32;
    let dest = 42.0 * s;
    art_pack::stamp_atlas_cell(
        p,
        bprops,
        3 * 256,
        256,
        x * s,
        (y + 12.0) * s,
        dest,
        dest,
        [1.02, 1.0, 0.96],
        0.0,
        kind == 1,
    );
}

fn oval(p: &mut Pixmap, (x, y): Point2, (w, h): Point2, [r, g, b, a]: Ink) {
    let Some(path) = Rect::from_xywh(x - w, y - h, w * 2.0, h * 2.0).and_then(PathBuilder::from_oval) else { return };
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, a);
    p.fill_path(&path, &paint, FillRule::Winding, transform(), None);
}

fn building(n: usize, stone: bool) -> Pixmap {
    let mut p = Pixmap::new(SIDE as u32, SIDE as u32).unwrap();
    let kind = if stone { siege::STRUCTURE_STONE[n * 2] } else { siege::STRUCTURE_WOOD[n * 2] };
    if stone && siege::DRAWBRIDGE_FRAMES.contains(&(n as u8)) {
        if n != 197 {
            // Keep moat water cleanly beneath the grand oil-painted stone gatehouse drawbridge!
            water(&mut p, 0xa0);
        }
        return p;
    }
    let dock = n != 0 && siege::DOCK_FRAMES.contains(&(n as u8));
    if dock || kind == code::DRAWBRIDGE {
        if stone {
            // Cobblestone gate threshold cleanly beneath the Twin-Turret Stone Gatehouse
            deck(&mut p, (0., 0., 32., 32.), true, n);
        } else {
            deck(&mut p, (0., 3., 32., 26.), false, n);
            rect(&mut p, (0., 5., 32., 1.1), [190, 150, 101, 217]);
            rect(&mut p, (0., 25., 32., 1.4), [82, 59, 41, 217]);
        }
    } else if stone && kind == code::WALL {
        // Subtle grounded shadow footing under modular oil-painted 3D limestone walls stamped in stone_fort()
        rect(&mut p, (0., 20.0, 32., 12.0), [24, 34, 20, 105]);
    } else if stone && kind == code::KEEP {
        // Stone plinth beneath the towering 3D keep stamped in stone_fort()
        rect(&mut p, (2., 4., 28., 26.), [44, 48, 36, 118]);
        deck(&mut p, (1., 2., 30., 28.), true, n);
    } else if kind == 1 || stone && (204..=207).contains(&n) {
        rect(&mut p, (-1., 0., 34., 32.), [150, 136, 101, 179]);
        for k in 0..9 {
            let h = noise(k, 19, n as u32);
            let (x, y) = ((h & 31) as f32, ((h >> 8) & 31) as f32);
            rect(&mut p, (x, y, 1.4, 0.73), [193, 177, 142, 176]);
        }
    } else if kind != 0 {
        // Inner stone rampart deck / cobblestone gallery with warm courtyard contrast
        deck(&mut p, (0., 0., 32., 32.), stone, n);
        if kind == code::TEN {
            rect(&mut p, (0., 0., 32., 32.), [62, 54, 42, 95]);
            rect(&mut p, (1., 1., 30., 2.), [216, 202, 172, 135]);
            rect(&mut p, (1., 29., 30., 2.), [44, 38, 30, 165]);
        }
    }
    p
}

fn deck(p: &mut Pixmap, (x, y, w, h): (f32, f32, f32, f32), stone: bool, seed: usize) {
    let tex = if stone { art_pack::masonry() } else { art_pack::planks() };
    let x0 = (x.max(0.0) * SCALE as f32).floor() as usize;
    let y0 = (y.max(0.0) * SCALE as f32).floor() as usize;
    let x1 = ((x + w).min(TILE as f32) * SCALE as f32).ceil() as usize;
    let y1 = ((y + h).min(TILE as f32) * SCALE as f32).ceil() as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let pw = p.width() as usize;
    let ph = p.height() as usize;
    let data = p.data_mut();
    let ox = ((seed * 37) & 255) as i32;
    let oy = ((seed * 53) & 255) as i32;
    for py in y0..y1.min(ph) {
        let vy = (py - y0) as f32 / (y1 - y0).max(1) as f32;
        // Crisp high-overhead sunlit top coping and darker bottom bevel
        let shade = if py - y0 < 3 {
            1.14
        } else if y1 - py <= 3 {
            0.76
        } else {
            1.06 - vy * 0.14
        };
        let row = py * pw;
        for px in x0..x1.min(pw) {
            let side_shade = if px - x0 < 2 { 1.07 } else if x1 - px <= 2 { 0.84 } else { 1.0 };
            let s = tex.sample_u8(px as i32 * 2 + ox, py as i32 * 2 + oy);
            let k = shade * side_shade;
            let di = (row + px) * 4;
            data[di] = (f32::from(s[0]) * k).clamp(0.0, 255.0) as u8;
            data[di + 1] = (f32::from(s[1]) * k).clamp(0.0, 255.0) as u8;
            data[di + 2] = (f32::from(s[2]) * k).clamp(0.0, 255.0) as u8;
            data[di + 3] = 255;
        }
    }
}

fn transform() -> Transform { Transform::from_scale(SCALE as f32, SCALE as f32) }

fn rect(p: &mut Pixmap, (x, y, w, h): (f32, f32, f32, f32), [r,g,b,a]: [u8;4]) {
    let Some(rct) = Rect::from_xywh(x,y,w,h) else { return };
    let mut paint = Paint::default();
    paint.set_color_rgba8(r,g,b,a);
    p.fill_rect(rct, &paint, transform(), None);
}

fn poly(p: &mut Pixmap, points: &[(f32,f32)], [r,g,b,a]: [u8;4]) {
    let mut bld = PathBuilder::new();
    bld.move_to(points[0].0,points[0].1);
    for &(x,y) in &points[1..] { bld.line_to(x,y); }
    bld.close();
    let mut paint = Paint::default();
    paint.set_color_rgba8(r,g,b,a);
    p.fill_path(&bld.finish().unwrap(),&paint,FillRule::Winding,transform(),None);
}
