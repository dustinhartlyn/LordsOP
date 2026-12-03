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
    // Tiers 0..=4 are the 5 canonical Lords of the Realm II castle types:
    //   0 = Wooden Palisade
    //   1 = Motte & Bailey (outer timber bailey + inner raised motte palisade ring)
    //   2 = Norman / Stone Keep (stone curtain + water moat + inner square keep wall)
    //   3 = Stone Castle (bastioned curtain + double moat + drawbridge + inner cross-wall ward)
    //   4 = Royal Castle (full concentric double-wall fortress + double moat + drawbridge)
    // Scenarios 5..19 vary across stone fortresses (tiers 2..4) with slight position offsets.
    let tier = if i < 5 { i } else { 2 + (i % 3) };
    let cx = 40 + if i < 5 { 0 } else { (i / 5 % 3) as i32 - 1 };
    let cy = 23;
    let (hw, hh, ditch) = match tier {
        0 => (9, 8, 0),    // Compact rugged Wooden Palisade
        1 => (12, 11, 0),  // Two-stage Motte & Bailey
        2 => (12, 10, 1),  // Compact imposing Norman Keep + water moat
        3 => (14, 12, 2),  // Bastioned Stone Castle + wide moat + barbican drawbridge
        _ => (17, 14, 2),  // Grand Concentric Royal Castle + wide moat + drawbridge
    };
    let (left, right, north, south) = (cx - hw, cx + hw, cy - hh, cy + hh);
    let mut a = Grid::new(MAP, MAP);
    a.fill(0, 0, MAP, MAP, ESCAPE_GROUND);

    let (curtain, flank, tower, walk, stair, door) = if stone {
        (172u8, 173u8, 174u8, 113u8, 176u8, 48u8)
    } else {
        (118u8, 119u8, 120u8, 20u8, 37u8, 13u8)
    };
    let (gate_l, gate_r) = (cx - 2, cx + 1);
    let has_drawbridge = stone && tier >= 3;

    // 1) Surrounding moat + outer curtain wall + outer rampart walkways + bailey floor
    for y in north - ditch..=south + ditch {
        for x in left - ditch..=right + ditch {
            let (dx, dy) = ((x - cx).abs(), (y - cy).abs());
            let in_db_cols = (gate_l..=gate_r).contains(&x);
            let in_narrow_gate = (cx - 1..=cx).contains(&x);
            let near_gate = if has_drawbridge { in_db_cols } else { in_narrow_gate };

            let frame = if dx > hw || dy > hh {
                // Moat ring (causeway strictly at the south gate approach for Tier 2;
                // Tiers 3-4 leave moat water right under the drawbridge!)
                if y > south && near_gate && !has_drawbridge {
                    1
                } else {
                    ESCAPE_MOAT
                }
            } else if dy == hh {
                if y == south && in_db_cols && has_drawbridge {
                    164 + (x - gate_l) as u8
                } else if dx == hw || (dx > 0 && dx % 6 == 0) {
                    tower
                } else {
                    curtain
                }
            } else if dx == hw {
                flank
            } else if dx == hw - 1
                || y == north + 1
                || (y == south - 1 && !near_gate && dx > 2)
            {
                // Continuous elevation-2 rampart walkway along all 4 outer walls
                walk
            } else if (dx == hw - 2 && (y == cy - 1 || y == cy || y == cy + 1))
                || (y == north + 2 && (dx == 3 || dx == 4))
            {
                // Courtyard stairs connecting bailey (elev 0) up to ramparts (elev 2)
                stair
            } else {
                // Open level bailey courtyard
                1 + ((x + y).abs() % 3) as u8
            };
            a.set(x, y, frame);
        }
    }

    // 2) Tier-specific inner Lords of the Realm II fortifications!
    let keep_y = match tier {
        0 => cy - 2,
        1 => {
            // Motte & Bailey: inner elevated motte palisade ring in northern half
            let (ml, mr, mn, ms) = (cx - 6, cx + 6, north + 3, cy + 1);
            for y in mn..=ms {
                for x in ml..=mr {
                    let on_h = y == mn || y == ms;
                    let on_v = x == ml || x == mr;
                    let inner_gate = y == ms && (x == cx - 1 || x == cx);
                    if inner_gate {
                        a.set(x, y, 1);
                    } else if on_h && on_v {
                        a.set(x, y, tower);
                    } else if on_h {
                        a.set(x, y, curtain);
                    } else if on_v {
                        a.set(x, y, flank);
                    } else if x == ml + 1 || x == mr - 1 || y == mn + 1 {
                        a.set(x, y, stair);
                    } else {
                        a.set(x, y, 1);
                    }
                }
            }
            mn + 4
        }
        2 => {
            // Norman Keep: fortified inner square stone keep wall surrounding central donjon
            let (kl, kr, kn, ks) = (cx - 5, cx + 5, north + 4, cy + 2);
            for y in kn..=ks {
                for x in kl..=kr {
                    let on_h = y == kn || y == ks;
                    let on_v = x == kl || x == kr;
                    let inner_gate = y == ks && (x == cx - 1 || x == cx);
                    if inner_gate {
                        a.set(x, y, 1);
                    } else if on_h && on_v {
                        a.set(x, y, tower);
                    } else if on_h {
                        a.set(x, y, curtain);
                    } else if on_v {
                        a.set(x, y, flank);
                    } else if y == kn + 1 && x > kl + 1 && x < kr - 1 {
                        a.set(x, y, walk);
                    } else {
                        a.set(x, y, 1);
                    }
                }
            }
            kn + 4
        }
        3 => {
            // Stone Castle: fortified inner bailey cross-wall dividing outer kill-zone & inner ward
            let cross_y = cy + 2;
            for x in left + 1..=right - 1 {
                let inner_gate = x == cx - 1 || x == cx;
                if inner_gate {
                    a.set(x, cross_y, 1);
                } else if x == cx - 2 || x == cx + 1 {
                    a.set(x, cross_y, tower);
                } else {
                    a.set(x, cross_y, curtain);
                }
                if !inner_gate && x > left + 1 && x < right - 1 {
                    a.set(x, cross_y - 1, walk);
                }
            }
            // Stairs onto cross-wall ramparts
            a.set(cx - 5, cross_y - 2, stair);
            a.set(cx + 5, cross_y - 2, stair);
            north + 6
        }
        _ => {
            // Royal Castle: full concentric inner fortress wall with 4 inner bastions & inner gate
            let (il, ir, in_, is_) = (cx - 10, cx + 10, north + 5, south - 6);
            for y in in_..=is_ {
                for x in il..=ir {
                    let on_h = y == in_ || y == is_;
                    let on_v = x == il || x == ir;
                    let inner_gate = y == is_ && (x == cx - 1 || x == cx);
                    if inner_gate {
                        a.set(x, y, 1);
                    } else if on_h && on_v {
                        a.set(x, y, tower);
                    } else if on_h {
                        a.set(x, y, curtain);
                    } else if on_v {
                        a.set(x, y, flank);
                    } else if x == il + 1 || x == ir - 1 || y == in_ + 1
                        || (y == is_ - 1 && (x < cx - 2 || x > cx + 1))
                    {
                        a.set(x, y, walk);
                    } else if (x == il + 2 || x == ir - 2) && y == (in_ + is_) / 2 {
                        a.set(x, y, stair);
                    } else {
                        a.set(x, y, 1);
                    }
                }
            }
            (in_ + is_) / 2 - 1
        }
    };

    // Keep flag tile & adjacent keep door (`code::SEVEN`) for `Battlefield_ClassifyBailey`
    a.set(cx, keep_y, 0);
    a.set(cx, keep_y + 1, door);
    a.set(cx, keep_y + 2, 1);

    // 3) Deployment, wall-slot, and siege approach markers
    let mut markers = Grid::new(MAP, MAP);
    let mut deploy = |side, slot, x, y| {
        markers.set(x - 2, y, side);
        markers.set(x - 1, y, side);
        markers.set(x, y, 0x40 + slot as u8);
    };
    let gar_y = match tier {
        0 => south - 3,
        1 => south - 4,
        2 => south - 3,
        3 => south - 4,
        _ => south - 3,
    };
    let gar_span = (hw - 4).clamp(3, 10);
    for slot in 0..12 {
        let frac = [-2, 2, -5, 5, -8, 8][(slot % 6) as usize].clamp(-gar_span, gar_span);
        deploy(MARKER_SIDE0, slot, cx + frac, gar_y - (slot / 6) as i32 * 2);
        deploy(MARKER_SIDE4, slot, cx - 15 + (slot % 6) * 6, 63 + (slot / 6) * 5);
    }
    let mut mark = |side, kind, slot: usize, bits: usize, x, y| {
        markers.set(x - 2, y - 2, side);
        markers.set(x - 1, y - 2, kind);
        for b in 0..bits {
            if slot & (1 << (bits - 1 - b)) != 0 {
                markers.set(x - 2 + b as i32, y - 1, 7);
            }
        }
    };
    for (kind, spread) in [(0x40, hw - 1), (0x41, (hw - 4).max(3)), (0x44, 3), (0x47, hw + 4)] {
        for slot in 0..16 {
            let x = cx + if slot % 2 == 0 { -spread } else { spread };
            let y = (north + 2 + (slot / 2) as i32 * 2).min(south - 2);
            mark(MARKER_SIDE0, kind, slot, 4, x, y);
        }
    }
    for (kind, y) in [(0x40, 60), (0x41, 57), (0x47, 53), (0x44, south + ditch + 5)] {
        for (lane, dx) in [-12, -4, 4, 12].into_iter().enumerate() {
            mark(MARKER_SIDE4, kind, lane, 2, cx + dx, y);
        }
    }
    markers.set(cx, keep_y + 2, MARKER_SIDE4);
    markers.set(cx + 1, keep_y + 2, 0x43);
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
}
