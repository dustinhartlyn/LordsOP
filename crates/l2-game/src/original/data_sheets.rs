//! Pure non-artwork simulation, hit-test grid, connectivity, and font-metric tables
//! for standalone mode. Zero legacy artwork or pixel illustrations live here.

use l2_formats::pl8::{FRAME_RECORD_LEN, HEADER_LEN};
use l2_view::village;

pub(super) struct Grid {
    w: i32,
    h: i32,
    cells: Vec<u8>,
}

impl Grid {
    pub(super) fn new(w: i32, h: i32) -> Self {
        Self { w, h, cells: vec![0; (w * h) as usize] }
    }

    pub(super) fn set(&mut self, x: i32, y: i32, v: u8) {
        if (0..self.w).contains(&x) && (0..self.h).contains(&y) {
            self.cells[(y * self.w + x) as usize] = v;
        }
    }

    fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, v: u8) {
        let left = x.max(0);
        let right = (x + w).min(self.w);
        if left < right {
            for yy in y.max(0)..(y + h).min(self.h) {
                let row = yy * self.w;
                self.cells[(row + left) as usize..(row + right) as usize].fill(v);
            }
        }
    }
}

pub(super) fn pack_pl8(frames: impl IntoIterator<Item = Grid>) -> Vec<u8> {
    let frames: Vec<_> = frames.into_iter().collect();
    let header = HEADER_LEN + FRAME_RECORD_LEN * frames.len();
    let mut out = Vec::with_capacity(header + frames.iter().map(|f| f.cells.len()).sum::<usize>());
    out.resize(header, 0);
    out[2..4].copy_from_slice(&(frames.len() as u16).to_le_bytes());
    for (i, f) in frames.into_iter().enumerate() {
        let at = HEADER_LEN + FRAME_RECORD_LEN * i;
        let start = out.len() as u32;
        out[at..at + 2].copy_from_slice(&(f.w as u16).to_le_bytes());
        out[at + 2..at + 4].copy_from_slice(&(f.h as u16).to_le_bytes());
        out[at + 4..at + 8].copy_from_slice(&start.to_le_bytes());
        out.extend(f.cells);
    }
    out
}

fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut n = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca6b) ^ seed;
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846c_a68b);
    n ^ (n >> 16)
}

/// Non-artwork simulation layouts, hit-test grids, and font width metric tables.
pub(super) fn asset(name: &str) -> Option<Vec<u8>> {
    Some(match name {
        // Simulation terrain & castle layout ID tables read by l2-sim (never rendered).
        "batfield.pl8" => pack_pl8((0..48).map(field_layout)),
        "batfiel2.pl8" => pack_pl8((0..20).map(field_layout)),
        "stnfield.pl8" | "stnfiel2.pl8" => pack_pl8((0..20).flat_map(castle_layout)),
        // Clickable region ID grids (never rendered).
        "vill_gd8.pl8" => pack_pl8([village_grid()]),
        "mercgrid.pl8" => pack_pl8([site_grid(true)]),
        "arm_grid.pl8" => pack_pl8([site_grid(false)]),
        // Font width/metric sheets (standalone text renders via ab_glyph TrueType outlines).
        "fntl2_14.pl8" => typeset(Face::Body),
        "fntl2_22.pl8" => typeset(Face::Heading),
        "fntl2_9.pl8" => typeset(Face::Small),
        "font_10.pl8" => typeset(Face::Numerals),
        "fnt_8.pl8" => typeset(Face::Tiny),
        _ => return None,
    })
}

/// Placement rectangle `(x, y, w, h)` for painted event tableaux in `MovieScreen`.
pub(crate) fn tableau_rect(film: crate::movie::Film) -> Option<(i32, i32, i32, i32)> {
    use crate::movie::Film;
    let (w, h) = match film {
        Film::Castle(_) => (320, 200),
        Film::Capture { .. } => (400, 192),
        Film::Ending { .. } => (296, 184),
        Film::Battle { .. } => (360, 224),
        _ => return None,
    };
    let (x, y) = match film {
        Film::Battle { .. } => (60, 118),
        Film::Castle(_) => (160, 140),
        _ => film.at(),
    };
    Some((x, y, w, h))
}

// ---------------------------------------------------------------------------
// Battlefield terrain connectivity tables (pure 4-bit direction lookup)
// ---------------------------------------------------------------------------

const N: u8 = 1;
const E: u8 = 2;
const S: u8 = 4;
const W: u8 = 8;
const ALL: u8 = N | E | S | W;
const CORNERS: [u8; 4] = [N | E, E | S, S | W, W | N];

pub(super) fn water_edges(i: usize) -> (u8, u8) {
    let missing = match i {
        0xa8..=0xab => N,
        0xac..=0xad | 0xc7 => N | E,
        0xae..=0xb1 | 0xce..=0xd0 => E,
        0xb2..=0xb3 | 0xc8 => E | S,
        0xb4..=0xb7 | 0xd1..=0xd3 => S,
        0xb8..=0xb9 | 0xc9 => S | W,
        0xba..=0xbd | 0xd4..=0xd6 => W,
        0xbe..=0xbf | 0xca => W | N,
        0xc0 => N | E | S,
        0xc1 => E | S | W,
        0xc2 => S | W | N,
        0xc3 => W | N | E,
        0xc4 => ALL,
        0xc5 => N | S,
        0xc6 => E | W,
        0xcb..=0xcd => N,
        _ => 0,
    };
    let notches: u8 = match i {
        0xc7 | 0xcb | 0xcf => 4,
        0xc8 | 0xce | 0xd2 => 8,
        0xc9 | 0xd1 | 0xd5 => 1,
        0xca | 0xcc | 0xd4 => 2,
        0xcd => 6,
        0xd0 => 12,
        0xd3 => 9,
        0xd6 => 3,
        0xd7..=0xda => 1 << (i - 0xd7),
        0xdb => 3,
        0xdc => 6,
        0xdd => 12,
        0xde => 9,
        0xdf => 5,
        0xe0 => 10,
        0xe1 => 7,
        0xe2 => 14,
        0xe3 => 13,
        0xe4 => 11,
        0xe5 => 15,
        _ => 0,
    };
    (missing, notches)
}

pub(super) fn road_mask(i: usize) -> u8 {
    match i {
        0 | 1 => N | S,
        2 | 3 => E | W,
        4..=7 => CORNERS[[0, 1, 2, 3][i - 4]],
        8 => N,
        9 => S,
        10 => E,
        11 => W,
        12 | 13 => 0,
        14 => ALL ^ W,
        15 => ALL ^ N,
        16 => ALL ^ E,
        17 => ALL ^ S,
        _ => ALL,
    }
}

// ---------------------------------------------------------------------------
// Simulation battlefield & castle layout ID grids (read by l2-sim)
// ---------------------------------------------------------------------------

const MAP: i32 = l2_sim::terrain::DIM as i32;

fn field_layout(i: usize) -> Grid {
    let mut a = Grid::new(MAP, MAP);
    let seed = i as u32;
    let variant = i % 6;
    for y in 16..64 {
        for x in 1..79 {
            let h = hash(x / 3, y / 3, seed);
            let d = |cx: i32, cy: i32, sx: i32, sy: i32| {
                let (dx, dy) = ((x - cx) * 16 / sx, (y - cy) * 16 / sy);
                dx * dx + dy * dy < 238 + (h % 63) as i32
            };
            let shift = (i / 6 % 7) as i32 - 3;
            let trees = d(12 + shift, 32, 9, 12)
                || d(64 + shift, 46, 12, 10)
                || variant == 1 && d(46, 38 + shift, 10, 7)
                || variant == 4 && d(24, 53, 8, 6);
            let ridge = variant != 1 && (d(58 - shift, 26, 12, 5) || d(16, 52 + shift, 9, 4))
                || variant == 3 && d(34 + shift, 37, 8, 4);
            let lake = variant == 2 && d(53, 44 + shift, 13, 7)
                || variant == 5 && d(18, 38, 8, 12);
            let river_y = 39 + ((x * 5 + shift * 5).rem_euclid(67) - 33).abs() / 8;
            let river = matches!(variant, 0 | 4)
                && (y - river_y).abs() <= 1 + (h % 2) as i32
                && !(10..=17).contains(&x) && !(39..=44).contains(&x);
            a.set(x, y, if river || lake {
                0x09
            } else if ridge {
                0x02
            } else if trees {
                0x0a
            } else if (variant == 3 || variant == 5) && h % 83 == 0 {
                0x24 + (h % 24) as u8
            } else {
                0
            });
        }
    }
    if matches!(variant, 0 | 4) {
        // River channel (y = 38..=41) spanned cleanly by a 4-wide north-south bridge
        // (abutments on y = 37 & y = 42; clear all 4 bridge columns of water BEFORE
        // placing the x = 39 bridge markers so the center deck lanes x = 40, 41 are walkable!)
        a.fill(34, 38, 14, 4, 0x09);
        a.fill(39, 36, 4, 9, 0);
        a.set(39, 37, 0x10);
        a.set(39, 39, 0x12);
        a.set(39, 40, 0x12);
        a.set(39, 41, 0x14);
    }
    for (side, y, marker) in [(0, 9, 0x04), (1, 67, 0x0f)] {
        for k in 0..12 {
            let x = 13 + (k % 6) * 9;
            let py = y + (k / 6) * 5;
            a.set(x, py, marker);
            a.set(x, py + 1, marker);
            a.set(x + 2, py, 0x40 + k as u8);
        }
        let end_y = if side == 0 { 64 } else { 17 };
        for k in 0..4 {
            let x = 19 + k * 12;
            a.set(x, end_y, marker);
            a.set(x, end_y + 1, 0x07);
            if k != 0 { a.set(x + k, end_y + 1, 0x08); }
        }
        for group in 0..2 {
            let ry = if side == 0 { 15 + group * 3 } else { 61 - group * 3 };
            for k in 0..3 {
                let x = 27 + k * 10;
                a.set(x, ry, marker);
                a.set(x + 1, ry, [0x41, 0, 0x42][k as usize]);
                a.set(x, ry + 1, 0x08);
                if group != 0 { a.set(x + 1, ry + 1, 0x07); }
            }
        }
    }
    a
}

fn castle_layout(i: usize) -> [Grid; 2] {
    use l2_sim::castle::{ESCAPE_GROUND, ESCAPE_MOAT, MARKER_SIDE0, MARKER_SIDE4};

    let stone = i > 1;
    let bp = &super::castle_blueprints::BLUEPRINTS[i % super::castle_blueprints::BLUEPRINTS.len()];
    let mut a = Grid::new(MAP, MAP);
    a.fill(0, 0, MAP, MAP, ESCAPE_GROUND);

    let mut keep_x = (bp.wx0 + bp.wx1) / 2;
    let mut keep_y = (bp.wy0 + bp.wy1) / 2;
    let mut bailey_cells: Vec<(i32, i32)> = Vec::new();
    let mut walk_cells: Vec<(i32, i32)> = Vec::new();
    let mut db_idx = 0u8;

    for (ry, row) in bp.rows.iter().enumerate() {
        let y = bp.y0 + ry as i32;
        for (rx, ch) in row.bytes().enumerate() {
            let x = bp.x0 + rx as i32;
            let frame = match ch {
                b'.' => ESCAPE_GROUND,
                b'M' => ESCAPE_MOAT,
                b'1' => {
                    bailey_cells.push((x, y));
                    1
                }
                b's' => if stone { 176 } else { 37 },
                b'W' => if stone { 80 } else { 4 },
                b'w' => {
                    walk_cells.push((x, y));
                    if stone { 96 } else { 20 }
                }
                b't' => {
                    walk_cells.push((x, y));
                    if stone { 4 } else { 84 }
                }
                b'R' => if stone { 5 } else { 69 },
                b'H' => {
                    walk_cells.push((x, y));
                    if stone { 24 } else { 70 }
                }
                b'r' => if stone { 16 } else { 37 },
                b'K' => {
                    keep_x = x;
                    keep_y = y;
                    0
                }
                b'h' => if stone { 48 } else { 13 },
                b'G' => if stone { 172 } else { 118 },
                b'D' => {
                    let f = if stone { 164 + (db_idx & 3) } else { 118 };
                    db_idx = db_idx.wrapping_add(1);
                    f
                }
                b'A' => {
                    bailey_cells.push((x, y));
                    if stone { 226 } else { 1 }
                }
                b'B' => if stone { 220 } else { 4 },
                b'U' => {
                    walk_cells.push((x, y));
                    if stone { 224 } else { 20 }
                }
                _ => ESCAPE_GROUND,
            };
            a.set(x, y, frame);
        }
    }

    // Build once to know exact classified `SURFACE_BAILEY` and `SURFACE_FIELD` cells so all
    // 24 deployment markers (12 defender + 12 attacker) are guaranteed 100% passable & valid!
    let preview_sheet = l2_sim::CastleSheet {
        frames: a.cells.clone(),
        structures: vec![0u8; (MAP * MAP) as usize],
    };
    let classified = l2_sim::castle::build(i as u8, &preview_sheet);
    bailey_cells.clear();
    let mut elevated_def_cells: Vec<(i32, i32)> = Vec::new();
    let mut field_cells: Vec<(i32, i32)> = Vec::new();
    for y in 2..MAP - 2 {
        for x in 2..MAP - 2 {
            let c = classified.at(x as usize, y as usize);
            if c.surface == l2_sim::siege::SURFACE_BAILEY
                && c.flags & l2_sim::terrain::flag::IMPASSABLE == 0
                && c.elevation == 0
            {
                bailey_cells.push((x, y));
            } else if matches!(c.surface, l2_sim::siege::SURFACE_RAMPART_WALK | l2_sim::siege::SURFACE_KEEP)
                && c.flags & l2_sim::terrain::flag::IMPASSABLE == 0
                && c.flags & l2_sim::siege::FLAG_KEEP == 0
                && c.elevation >= 2
            {
                elevated_def_cells.push((x, y));
            } else if c.surface == l2_sim::siege::SURFACE_FIELD
                && c.flags & l2_sim::terrain::flag::IMPASSABLE == 0
                && y >= (bp.wy1 + 3).min(68)
            {
                field_cells.push((x, y));
            }
        }
    }

    // 3) Deployment, wall-slot, and siege approach markers (collision-free!)
    let mut markers = Grid::new(MAP, MAP);
    let mut used = [false; (MAP * MAP) as usize];
    let rect_free = |used: &[bool; (MAP * MAP) as usize], x0: i32, y0: i32, x1: i32, y1: i32| -> bool {
        if x0 < 1 || y0 < 1 || x1 >= MAP - 1 || y1 >= MAP - 1 {
            return false;
        }
        for yy in y0..=y1 {
            for xx in x0..=x1 {
                if used[(yy * MAP + xx) as usize] {
                    return false;
                }
            }
        }
        true
    };
    let reserve_rect = |used: &mut [bool; (MAP * MAP) as usize], x0: i32, y0: i32, x1: i32, y1: i32| {
        for yy in y0.max(0)..=y1.min(MAP - 1) {
            for xx in x0.max(0)..=x1.min(MAP - 1) {
                used[(yy * MAP + xx) as usize] = true;
            }
        }
    };

    // Reserve castle_ref (`0x43`) at (keep_x, keep_y + 2) including `i + 3` which `tables` clears
    if rect_free(&used, keep_x, keep_y + 2, keep_x + 3, keep_y + 2) {
        reserve_rect(&mut used, keep_x, keep_y + 2, keep_x + 3, keep_y + 2);
        markers.set(keep_x, keep_y + 2, MARKER_SIDE4);
        markers.set(keep_x + 1, keep_y + 2, 0x43);
    }

    let mut deploy = |side, slot, x, y, used: &mut [bool; (MAP * MAP) as usize]| -> bool {
        let cells = [
            (x - 2, y),
            (x - 1, y),
            (x, y),
            (x + 1, y),
            (x - 2, y + 1),
            (x - 1, y + 1),
        ];
        if cells.iter().any(|&(cx, cy)| cx < 1 || cy < 1 || cx >= MAP - 1 || cy >= MAP - 1 || used[(cy * MAP + cx) as usize]) {
            return false;
        }
        for &(cx, cy) in &cells {
            used[(cy * MAP + cx) as usize] = true;
        }
        markers.set(x - 2, y, side);
        markers.set(x - 1, y, side);
        markers.set(x, y, 0x40 + slot as u8);
        true
    };

    let cx = (bp.wx0 + bp.wx1) / 2;
    let gate_cx = (bp.gate_l + bp.gate_r) / 2;
    let south = bp.wy1;

    // Place all 12 defender deployment spots cleanly inside guaranteed-passable bailey cells.
    bailey_cells.sort_by_key(|&(x, y)| {
        let row_odd = (y - south).rem_euclid(2);
        let col_phase = (x - gate_cx - row_odd * 2).rem_euclid(4);
        let aligned = i32::from(col_phase != 0);
        let dy = (y - (south - 5)).abs();
        let dx = (x - gate_cx).abs();
        (aligned, dy * 2 + dx, y, x)
    });
    let mut def_placed = 0usize;
    for &(bx, by) in &bailey_cells {
        if def_placed >= 12 {
            break;
        }
        let far_keep = (bx - keep_x).abs() + (by - keep_y).abs() >= 2;
        if far_keep && deploy(MARKER_SIDE0, def_placed, bx, by, &mut used) {
            def_placed += 1;
        }
    }
    for &(bx, by) in &bailey_cells {
        if def_placed >= 12 {
            break;
        }
        if deploy(MARKER_SIDE0, def_placed, bx, by, &mut used) {
            def_placed += 1;
        }
    }
    // For compact keeps (like Stone Keep), place remaining garrison slots cleanly near the
    // interior center of the Keep deck / ramparts — never hugging the outer north parapet so
    // unit formations and boiling oil cauldrons never spill outside the castle walls.
    let safe_interior = |x: i32, y: i32| -> bool {
        for dy in -2..=2 {
            for dx in -2..=2 {
                let nx = (x + dx).clamp(0, MAP - 1) as usize;
                let ny = (y + dy).clamp(0, MAP - 1) as usize;
                let s = classified.at(nx, ny).surface;
                if s == l2_sim::siege::SURFACE_FIELD || s == l2_sim::siege::SURFACE_WATER {
                    return false;
                }
            }
        }
        true
    };
    let keep_center_y = (keep_y + 5).min(south - 3);
    elevated_def_cells.sort_by_key(|&(x, y)| {
        let unsafe_edge = i32::from(!safe_interior(x, y));
        let row_odd = (y - keep_center_y).rem_euclid(2);
        let col_phase = (x - gate_cx - row_odd * 2).rem_euclid(4);
        let aligned = i32::from(col_phase != 0);
        let dist = (y - keep_center_y).abs() * 2 + (x - gate_cx).abs();
        (unsafe_edge, aligned, dist, y, x)
    });
    for &(ex, ey) in &elevated_def_cells {
        if def_placed >= 12 {
            break;
        }
        if deploy(MARKER_SIDE0, def_placed, ex, ey, &mut used) {
            def_placed += 1;
        }
    }

    // Place all 12 attacker deployment spots on guaranteed open `SURFACE_FIELD` cells south of the castle
    let atk_target_y = (south + 7).clamp(63, 72);
    field_cells.sort_by_key(|&(x, y)| {
        let row_odd = (y - atk_target_y).rem_euclid(2);
        let col_phase = (x - gate_cx - row_odd * 2).rem_euclid(5);
        let aligned = i32::from(col_phase != 0);
        let dy = (y - atk_target_y).abs();
        let dx = (x - gate_cx).abs();
        (aligned, dy * 3 + dx, y, x)
    });
    let mut atk_placed = 0usize;
    for &(fx, fy) in &field_cells {
        if atk_placed >= 12 {
            break;
        }
        if deploy(MARKER_SIDE4, atk_placed, fx, fy, &mut used) {
            atk_placed += 1;
        }
    }

    let mut mark = |side, kind, slot: usize, bits: usize, x, y, used: &mut [bool; (MAP * MAP) as usize]| -> bool {
        if !rect_free(used, x - 2, y - 2, x + 1, y - 1) {
            return false;
        }
        reserve_rect(used, x - 2, y - 2, x + 1, y - 1);
        markers.set(x - 2, y - 2, side);
        markers.set(x - 1, y - 2, kind);
        for b in 0..bits {
            if slot & (1 << (bits - 1 - b)) != 0 {
                markers.set(x - 2 + b as i32, y - 1, 7);
            }
        }
        true
    };

    let hw = ((bp.wx1 - bp.wx0) / 2).max(5);
    for (g_idx, kind) in [0x40u8, 0x41, 0x44, 0x47].into_iter().enumerate() {
        for slot in 0..16 {
            if !walk_cells.is_empty() && g_idx < 3 {
                let start = (slot * walk_cells.len() / 16 + g_idx * 3) % walk_cells.len();
                let mut placed = false;
                for off in 0..walk_cells.len() {
                    let (wx, wy) = walk_cells[(start + off) % walk_cells.len()];
                    if mark(MARKER_SIDE0, kind, slot, 4, wx, wy, &mut used) {
                        placed = true;
                        break;
                    }
                }
                if placed {
                    continue;
                }
            }
            let (base_x, base_y) = {
                let spread = hw + 4;
                let x = (cx + if slot % 2 == 0 { -spread } else { spread }).clamp(4, 75);
                let y = (bp.wy0 + 2 + (slot / 2) as i32 * 2).min(south - 2);
                (x, y)
            };
            'search: for rad in 0..=8i32 {
                for dy in -rad..=rad {
                    for dx in -rad..=rad {
                        if dx.abs().max(dy.abs()) != rad {
                            continue;
                        }
                        if mark(MARKER_SIDE0, kind, slot, 4, base_x + dx, base_y + dy, &mut used) {
                            break 'search;
                        }
                    }
                }
            }
        }
    }
    let appr_y = (south + 5).clamp(50, 62);
    for (kind, y) in [(0x40, 60), (0x41, 57), (0x47, 53), (0x44, appr_y)] {
        for (lane, dx) in [-12, -4, 4, 12].into_iter().enumerate() {
            let _ = mark(MARKER_SIDE4, kind, lane, 2, (gate_cx + dx).clamp(6, 74), y, &mut used);
        }
    }
    [a, markers]
}

// ---------------------------------------------------------------------------
// Hit-test click grids (village, merchant, armoury)
// ---------------------------------------------------------------------------

fn village_grid() -> Grid {
    let mut a = Grid::new(village::GRID_COLS as i32, village::GRID_ROWS as i32);
    for y in 0..a.h {
        for x in 0..a.w {
            let (px, py) = (x * village::GRID_CELL + 4, y * village::GRID_CELL + 4);
            let mut pick = (i32::MAX, 0u8);
            for (id, &(ox, oy)) in village::ORIGINS.iter().enumerate() {
                if (ox - 5..ox + 88).contains(&px) && (oy - 23..oy + 59).contains(&py) {
                    let dx = px - (ox + 43);
                    let dy = py - (oy + 17);
                    let score = dx * dx + dy * dy;
                    if score < pick.0 {
                        pick = (score, id as u8 + 1);
                    }
                }
            }
            a.set(x, y, pick.1);
        }
    }
    a
}

fn site_grid(merchant: bool) -> Grid {
    let mut a = Grid::new(80, 60);
    for y in 0..60 {
        for x in 0..80 {
            let (mx, my) = (x * 8 + 4, y * 8 + 4);
            let id = if merchant {
                crate::original::ui_chrome::MARKET_WARES
                    .iter()
                    .find(|w| {
                        let (hx, hy, hw, hh) = w.hit;
                        (hx..hx + hw).contains(&mx) && (hy..hy + hh).contains(&my)
                    })
                    .map_or(0, |w| w.good)
            } else {
                crate::screens::armoury::RACK_HOTSPOTS.iter()
                    .find(|&&(l, t, r, b, _)| (l..r).contains(&mx) && (t..b).contains(&my))
                    .map_or(0, |&(_, _, _, _, id)| id)
            };
            a.set(x, y, id);
        }
    }
    a
}

// ---------------------------------------------------------------------------
// Font width/metric tables (TrueType ab_glyph renders all detail-layer text)
// ---------------------------------------------------------------------------

const CAPITALS: [[u8; 7]; 26] = [
    [14,17,17,31,17,17,17], [30,17,17,30,17,17,30], [15,16,16,16,16,16,15],
    [30,17,17,17,17,17,30], [31,16,16,30,16,16,31], [31,16,16,30,16,16,16],
    [15,16,16,23,17,17,15], [17,17,17,31,17,17,17], [7,2,2,2,2,2,7],
    [7,2,2,2,2,18,12], [17,18,20,24,20,18,17], [16,16,16,16,16,16,31],
    [17,27,21,21,17,17,17], [17,25,21,19,17,17,17], [14,17,17,17,17,17,14],
    [30,17,17,30,16,16,16], [14,17,17,17,21,18,13], [30,17,17,30,20,18,17],
    [15,16,16,14,1,1,30], [31,4,4,4,4,4,4], [17,17,17,17,17,17,14],
    [17,17,17,17,10,10,4], [17,17,17,21,21,27,17], [17,17,10,4,10,17,17],
    [17,17,10,4,4,4,4], [31,1,2,4,8,16,31],
];

const LOWER: [[u8; 9]; 26] = [
    [0,0,0,14,1,15,17,15,0], [16,16,16,30,17,17,17,30,0], [0,0,0,15,16,16,16,15,0],
    [1,1,1,15,17,17,17,15,0], [0,0,0,14,17,31,16,15,0], [6,9,8,28,8,8,8,28,0],
    [0,0,0,15,17,17,15,1,14], [16,16,16,30,17,17,17,17,0], [4,0,0,12,4,4,4,14,0],
    [2,0,0,6,2,2,2,18,12], [16,16,16,18,20,24,20,18,0], [12,4,4,4,4,4,4,6,0],
    [0,0,0,26,21,21,21,21,0], [0,0,0,30,17,17,17,17,0], [0,0,0,14,17,17,17,14,0],
    [0,0,0,30,17,17,30,16,16], [0,0,0,15,17,17,15,1,1], [0,0,0,22,25,16,16,16,0],
    [0,0,0,15,16,14,1,30,0], [0,8,8,30,8,8,9,6,0], [0,0,0,17,17,17,17,15,0],
    [0,0,0,17,17,10,10,4,0], [0,0,0,17,17,21,21,10,0], [0,0,0,17,10,4,10,17,0],
    [0,0,0,17,17,17,15,1,14], [0,0,0,31,2,4,8,31,0],
];

const SIGNS: [[u8; 7]; 27] = [
    [4,12,4,4,4,4,14], [14,17,1,6,8,16,31], [30,1,1,14,1,1,30],
    [2,6,10,18,31,2,2], [31,16,16,30,1,1,30], [7,8,16,30,17,17,14],
    [31,1,2,4,8,8,8], [14,17,17,14,17,17,14], [14,17,17,15,1,2,28],
    [14,17,19,21,25,17,14],
    [4,4,4,4,4,0,4], [10,10,20,0,0,0,0], [25,25,2,4,8,19,19],
    [0,4,21,14,21,4,0], [2,4,8,8,8,4,2], [8,4,2,2,2,4,8],
    [0,0,0,14,0,0,0], [0,4,4,31,4,4,0], [0,0,31,0,31,0,0],
    [0,0,4,0,0,4,0], [0,0,4,0,0,4,8], [4,4,8,0,0,0,0],
    [14,17,1,6,4,0,4], [1,1,2,4,8,16,16], [0,0,0,0,0,4,8],
    [0,0,0,0,0,0,4], [0,0,4,14,4,0,0],
];

fn glyph_rows(i: usize) -> [u8; 9] {
    if i < 26 { return LOWER[i]; }
    if (79..=104).contains(&i) {
        let j = i - 79;
        let base = b"aaaaaaeeeeiiiioooouuuunnos"[j];
        let mut rows = LOWER[usize::from(base - b'a')];
        rows[0] = if j % 3 == 0 { 8 } else { 4 };
        rows[1] = if j % 3 == 0 { 4 } else { 10 };
        return rows;
    }
    let mut rows = [0; 9];
    let source = match i {
        26..=51 => CAPITALS[i - 26],
        52..=78 => SIGNS[i - 52],
        _ => SIGNS[26],
    };
    rows[1..8].copy_from_slice(&source);
    rows
}

#[derive(Clone, Copy)]
enum Face { Heading, Body, Small, Tiny, Numerals }

fn typeset(face: Face) -> Vec<u8> {
    pack_pl8((0..106).map(|i| {
        let rows = glyph_rows(i);
        let mask = rows.iter().fold(0, |acc, &r| acc | r);
        let full = matches!(face, Face::Numerals) && (52..=61).contains(&i);
        let left = if full { 0 } else { (0..5).find(|&b| mask & (16 >> b) != 0).unwrap_or(0) };
        let right = if full { 4 } else { (0..5).rfind(|&b| mask & (16 >> b) != 0).unwrap_or(4) };
        let (sx, h) = match face {
            Face::Heading => (2, 21),
            Face::Body => (1, 13),
            Face::Small => (1, 10),
            Face::Tiny => (1, 9),
            Face::Numerals => (1, 11),
        };
        let mut a = Grid::new((right - left + 1) * sx, h);
        for y in 0..h {
            let r = rows[(y * 9 / h) as usize];
            for x in left..=right {
                if r & (16 >> x) != 0 {
                    a.fill((x - left) * sx, y, sx, 1, 1);
                    if matches!(face, Face::Heading) && y > 2 && y % 3 == 0 {
                        a.set((x - left) * sx - 1, y, 1);
                    }
                }
            }
        }
        a
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_sim::runner::{Army, BattleRunner};
    use l2_sim::terrain::{build_field, flag};
    use l2_sim::Troop;

    #[test]
    fn river_bridges_have_passable_center_lanes_and_troops_cross_them() {
        for map_idx in [0usize, 4, 6, 10] {
            let grid = field_layout(map_idx);
            let field = build_field(&grid.cells, 0x4242);
            // Both center lanes (x = 40, 41) from north bank (36) to south bank (44) must be passable!
            for y in 36..=44 {
                for x in [40usize, 41] {
                    let c = field.at(x, y);
                    assert_eq!(
                        c.flags & flag::IMPASSABLE,
                        0,
                        "map {map_idx} bridge deck ({x}, {y}) must be passable (gfx={:#x}, terrain={})",
                        c.gfx,
                        c.terrain
                    );
                }
            }
            // Outer bridge parapets over water (y = 38..=41) remain impassable barriers
            for y in 38..=41 {
                for x in [39usize, 42] {
                    assert_ne!(
                        field.at(x, y).flags & flag::IMPASSABLE,
                        0,
                        "map {map_idx} bridge parapet ({x}, {y}) must remain impassable"
                    );
                }
            }

            // Live simulation test: a swordsman ordered from north bank to south bank crosses the bridge!
            let mut runner = BattleRunner::deploy_armies(
                field,
                0x1234,
                Army { troops: &[(Troop::Peasants, 1)], owner: 2, human: false },
                Army { troops: &[(Troop::Swordsmen, 1)], owner: 1, human: true },
            );
            let walker = runner
                .fighters
                .iter()
                .position(|f| f.side == l2_sim::SIDE_A)
                .unwrap();
            let foe = runner
                .fighters
                .iter()
                .position(|f| f.side == l2_sim::SIDE_B)
                .unwrap();
            // Keep enemy far away so soldier marches peacefully straight over the bridge
            runner.fighters[foe].x = 70;
            runner.fighters[foe].y = 70;
            runner.fighters[walker].x = 40;
            runner.fighters[walker].y = 35;
            runner.order_side(l2_sim::SIDE_A, 40, 45);
            for _ in 0..450 {
                runner.step();
                if runner.fighters[walker].y >= 44 {
                    break;
                }
            }
            assert!(
                runner.fighters[walker].y >= 44,
                "map {map_idx}: soldier failed to cross bridge, stuck at ({}, {})",
                runner.fighters[walker].x,
                runner.fighters[walker].y
            );
        }
    }

    #[test]
    fn all_fifteen_castles_have_valid_bailey_walls_and_collision_free_deploy_markers() {
        let bytes = asset("stnfield.pl8").unwrap();
        let sheets = l2_sim::CastleSheets::parse(&bytes).unwrap();
        for lvl in 0..15u8 {
            let sheet = sheets.get(lvl).unwrap();
            let field = l2_sim::castle::build(lvl, sheet);
            let tables = l2_sim::castle::tables(sheet);
            let keep_cnt = field.cells.iter().filter(|c| c.flags & l2_sim::siege::FLAG_KEEP != 0).count();
            let gate_cnt = field
                .cells
                .iter()
                .filter(|c| c.flags & (l2_sim::siege::FLAG_WALL | l2_sim::siege::FLAG_DRAWBRIDGE) != 0)
                .count();
            let walk_cnt = field.cells.iter().filter(|c| c.surface == l2_sim::siege::SURFACE_RAMPART_WALK).count();
            let bailey_cnt = field.cells.iter().filter(|c| c.surface == l2_sim::siege::SURFACE_BAILEY).count();
            assert_eq!(keep_cnt, 1, "castle {lvl} must have exactly 1 keep cell");
            assert!(gate_cnt >= 4, "castle {lvl} must have >= 4 gate/drawbridge cells, got {gate_cnt}");
            assert!(walk_cnt >= 40, "castle {lvl} must have >= 40 rampart walk cells, got {walk_cnt}");
            assert!(bailey_cnt >= 16, "castle {lvl} must have >= 16 bailey cells, got {bailey_cnt}");

            for slot in 0..12 {
                let (dx, dy) = tables.deploy_side0[slot];
                assert_ne!((dx, dy), (0, 0), "castle {lvl} defender deploy slot {slot} collided/missing!");
                let dc = field.at(dx as usize, dy as usize);
                assert!(
                    matches!(
                        dc.surface,
                        l2_sim::siege::SURFACE_BAILEY
                            | l2_sim::siege::SURFACE_RAMPART_WALK
                            | l2_sim::siege::SURFACE_KEEP
                    ),
                    "castle {lvl} defender slot {slot} at ({dx},{dy}) not inside castle (surface={})",
                    dc.surface
                );
                let (ax, ay) = tables.deploy_side4[slot];
                assert_ne!((ax, ay), (0, 0), "castle {lvl} attacker deploy slot {slot} collided/missing!");
                let ac = field.at(ax as usize, ay as usize);
                assert_eq!(
                    ac.surface,
                    l2_sim::siege::SURFACE_FIELD,
                    "castle {lvl} attacker slot {slot} at ({ax},{ay}) not on open field (surface={})",
                    ac.surface
                );
            }
        }
    }
}
