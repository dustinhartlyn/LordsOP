//! Clean color-block 3x Siege Castle renderer.
//!
//! Renders each castle terrain and fortification cell as a crisp, unambiguous
//! color block with a subtle 1px cell grid so wall contours, towers, ramparts,
//! stairs, moats, drawbridges, keeps, and breaches are immediately readable.

use std::cell::RefCell;

use l2_sim::{
    fire,
    siege::{self, SiegeState},
    terrain::{Battlefield, CELLS, DIM, id},
};
use l2_view::{Canvas, detail::SCALE, figures::Colour, scene::*};
use tiny_skia::Pixmap;

const CELL_PX: usize = TILE as usize * SCALE; // 32 * 3 = 96 physical px per cell
const VIEW_PW: usize = VIEW_COLS * CELL_PX; // 15 * 96 = 1440
const VIEW_PH: usize = VIEW_ROWS * CELL_PX; // 14 * 96 = 1344

#[derive(Clone, Copy, PartialEq, Eq)]
enum GateState {
    None,
    IntactNoBridge,
    DrawbridgeRaised,
    DrawbridgeLowered,
    Breached,
}

struct SiegeAnalysis {
    level: u8,
    stone: bool,
    water_raw: Vec<bool>,
    moat_fill_frac: Vec<f32>,
    is_filled_moat: Vec<bool>,
    intact_wall: Vec<bool>,
    breached_wall: Vec<bool>,
    rampart_walk: Vec<bool>,
    stair_cell: Vec<bool>,
    burning: Vec<bool>,
    dock_ramp: Vec<bool>,
    /// 0 = none, 1 = wood tower, 2 = stone square bastion, 3 = stone round bastion.
    tower_cells: Vec<u8>,
    keep_pos: Option<(usize, usize)>,
    gate_rect: Option<(usize, usize, usize)>,
    gate_state: GateState,
}

struct SiegeCache {
    fingerprint: u64,
    cam_x: usize,
    cam_y: usize,
    analysis: SiegeAnalysis,
    pix: Pixmap,
}

thread_local! {
    static CACHE: RefCell<Option<SiegeCache>> = const { RefCell::new(None) };
}

pub(crate) fn draw_siege_detail(
    canvas: &mut Canvas,
    field: &Battlefield,
    siege: &SiegeState,
    cam: Camera,
    ground: Ground,
    defender_team: Colour,
    _tick: u32,
) {
    let stone = ground == Ground::Stone || siege.castle_level >= 2;
    let fp = fingerprint_siege(field, siege, stone, defender_team);

    CACHE.with(|slot| {
        let mut guard = slot.borrow_mut();
        let needs_rebuild = match guard.as_ref() {
            Some(c) => c.fingerprint != fp,
            None => true,
        };

        if needs_rebuild {
            let analysis = analyze_siege(field, siege, stone);
            let mut pix = Pixmap::new(VIEW_PW as u32, VIEW_PH as u32).unwrap();
            render_siege_rect(
                &mut pix,
                field,
                &analysis,
                cam,
                defender_team,
                (0, 0, VIEW_PW as i32, VIEW_PH as i32),
            );
            *guard = Some(SiegeCache {
                fingerprint: fp,
                cam_x: cam.x,
                cam_y: cam.y,
                analysis,
                pix,
            });
        } else if let Some(cache) = guard.as_mut() {
            if cache.cam_x != cam.x || cache.cam_y != cam.y {
                let dx_cells = cam.x as isize - cache.cam_x as isize;
                let dy_cells = cam.y as isize - cache.cam_y as isize;
                let dx_px = dx_cells * CELL_PX as isize;
                let dy_px = dy_cells * CELL_PX as isize;
                let w = VIEW_PW as i32;
                let h = VIEW_PH as i32;

                if dx_px.abs() < VIEW_PW as isize && dy_px.abs() < VIEW_PH as isize {
                    shift_pixmap(&mut cache.pix, -dx_px as i32, -dy_px as i32);
                    if dx_px > 0 {
                        let rx0 = (w - dx_px as i32).max(0);
                        render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (rx0, 0, w, h));
                    } else if dx_px < 0 {
                        let rx1 = (-dx_px as i32).min(w);
                        render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (0, 0, rx1, h));
                    }
                    if dy_px > 0 {
                        let ry0 = (h - dy_px as i32).max(0);
                        render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (0, ry0, w, h));
                    } else if dy_px < 0 {
                        let ry1 = (-dy_px as i32).min(h);
                        render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (0, 0, w, ry1));
                    }
                } else {
                    render_siege_rect(&mut cache.pix, field, &cache.analysis, cam, defender_team, (0, 0, w, h));
                }
                cache.cam_x = cam.x;
                cache.cam_y = cam.y;
            }
        }

        if let Some(cache) = guard.as_ref() {
            canvas.blit_detail_opaque(cache.pix.data(), VIEW_PW, ORIGIN_X, ORIGIN_Y, FIELD_CLIP);
        }
    });
}

fn fingerprint_siege(field: &Battlefield, siege: &SiegeState, stone: bool, defender_team: Colour) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x0100_0000_01b3);
    };
    mix(&mut h, siege.castle_level as u64);
    mix(&mut h, stone as u64);
    mix(&mut h, siege.drawbridge_down as u64);
    mix(&mut h, siege.gate_breached as u64);
    mix(&mut h, (siege.gate_hits / 1500) as u64);
    mix(&mut h, (siege.rampart_hits / 500) as u64);
    mix(&mut h, siege.wall_damage as u64);
    mix(&mut h, siege.moat_filled as u64);
    mix(&mut h, defender_team as u64);
    for (i, c) in field.cells.iter().enumerate() {
        if c.surface != siege::SURFACE_FIELD || c.terrain != id::OPEN || c.flags != 0 || c.elevation != 0 {
            let v = (c.terrain as u64)
                | ((c.surface as u64) << 8)
                | ((c.flags as u64) << 16)
                | ((c.elevation as u64) << 24)
                | ((c.gfx as u64) << 32);
            mix(&mut h, v.wrapping_add(i as u64));
        }
    }
    h
}

fn analyze_siege(field: &Battlefield, siege: &SiegeState, stone: bool) -> SiegeAnalysis {
    let level = siege.castle_level.min(4);
    let mut intact_wall = vec![false; CELLS];
    let mut breached_wall = vec![false; CELLS];
    let mut rampart_walk = vec![false; CELLS];
    let mut stair_cell = vec![false; CELLS];
    let mut burning = vec![false; CELLS];
    let mut dock_ramp = vec![false; CELLS];
    let mut water_raw = vec![false; CELLS];
    let mut moat_fill_frac = vec![0.0f32; CELLS];
    let mut is_filled_moat = vec![false; CELLS];
    let mut keep_pos = None;

    let mut wx0 = DIM;
    let mut wy0 = DIM;
    let mut wx1 = 0usize;
    let mut wy1 = 0usize;
    let mut db_x0 = DIM;
    let mut db_x1 = 0usize;
    let mut db_y0 = DIM;
    let mut any_drawbridge_flag = false;

    for y in 0..DIM {
        for x in 0..DIM {
            let i = y * DIM + x;
            let c = field.cells[i];
            let is_fire = c.surface == fire::SURFACE_BURNING || c.surface == fire::SURFACE_WOOD_BURNING;
            if is_fire {
                burning[i] = true;
            }
            if c.flags & 1 != 0 && (64..=109).contains(&c.gfx) {
                dock_ramp[i] = true;
            }
            if c.flags & siege::FLAG_KEEP != 0 || c.surface == siege::SURFACE_KEEP {
                keep_pos = Some((x, y));
            }
            if c.flags & siege::FLAG_DRAWBRIDGE != 0 || c.surface == siege::SURFACE_DRAWBRIDGE {
                any_drawbridge_flag = true;
                db_x0 = db_x0.min(x);
                db_x1 = db_x1.max(x);
                db_y0 = db_y0.min(y);
            }

            let is_wall_cell = (c.flags & siege::FLAG_WALL != 0 || c.surface == siege::SURFACE_WALL)
                && c.surface != siege::SURFACE_COLLAPSED
                && !is_fire;
            let is_stair_cell = !is_wall_cell
                && !is_fire
                && !dock_ramp[i]
                && c.surface != siege::SURFACE_COLLAPSED
                && c.elevation == 1
                && (c.gfx == 176 || c.gfx == 37);
            let is_breach_cell = c.surface == siege::SURFACE_COLLAPSED
                || (c.surface == siege::SURFACE_BAILEY && c.elevation >= 1 && !dock_ramp[i] && !is_stair_cell);

            if is_wall_cell {
                intact_wall[i] = true;
                wx0 = wx0.min(x);
                wy0 = wy0.min(y);
                wx1 = wx1.max(x);
                wy1 = wy1.max(y);
            } else if is_stair_cell {
                stair_cell[i] = true;
            } else if is_breach_cell {
                breached_wall[i] = true;
                wx0 = wx0.min(x);
                wy0 = wy0.min(y);
                wx1 = wx1.max(x);
                wy1 = wy1.max(y);
            } else if c.surface == siege::SURFACE_RAMPART_WALK {
                rampart_walk[i] = true;
            } else if c.surface == siege::SURFACE_WATER || c.terrain == id::WATER {
                water_raw[i] = true;
                if c.terrain > id::WATER {
                    let loads = (c.terrain - id::WATER).min(4) as f32;
                    moat_fill_frac[i] = (loads / 4.0).clamp(0.0, 0.90);
                }
            }
        }
    }

    if any_drawbridge_flag && wx0 <= wx1 {
        wy1 = wy1.max(db_y0);
    }
    let wall_bbox = (wx0 <= wx1 && wy0 <= wy1).then_some((wx0, wy0, wx1, wy1));

    // Detect filled moat cells (`surface == SURFACE_FILLED == 1`) adjacent to water/walls
    if let Some((bx0, by0, bx1, by1)) = wall_bbox {
        let mx0 = bx0.saturating_sub(2);
        let my0 = by0.saturating_sub(2);
        let mx1 = (bx1 + 2).min(DIM - 1);
        let my1 = (by1 + 2).min(DIM - 1);
        for y in my0..=my1 {
            for x in mx0..=mx1 {
                let i = y * DIM + x;
                let c = field.cells[i];
                if c.surface == siege::SURFACE_FILLED && c.terrain == id::OPEN && !water_raw[i] {
                    let adj_water = (x > 0 && water_raw[i - 1])
                        || (x + 1 < DIM && water_raw[i + 1])
                        || (y > 0 && water_raw[i - DIM])
                        || (y + 1 < DIM && water_raw[i + DIM]);
                    let adj_wall = (x > 0 && intact_wall[i - 1])
                        || (x + 1 < DIM && intact_wall[i + 1])
                        || (y > 0 && intact_wall[i - DIM])
                        || (y + 1 < DIM && intact_wall[i + DIM]);
                    if adj_water && adj_wall {
                        is_filled_moat[i] = true;
                        moat_fill_frac[i] = 1.0;
                    }
                }
            }
        }
    }

    let mut gate_rect = None;
    let mut gate_state = GateState::None;
    if let Some((bx0, _by0, bx1, by1)) = wall_bbox {
        if any_drawbridge_flag || (level >= 3 && siege.gate_breached && stone) {
            let gx0 = if any_drawbridge_flag {
                db_x0
            } else {
                ((bx0 + bx1) / 2).saturating_sub(2)
            };
            let gcols = if any_drawbridge_flag {
                (db_x1 - db_x0 + 1).clamp(2, 4)
            } else {
                siege::DRAWBRIDGE_COLS
            };
            let gy = if any_drawbridge_flag { db_y0 } else { by1 };
            gate_rect = Some((gx0, gcols, gy));
            gate_state = if siege.drawbridge_down {
                GateState::DrawbridgeLowered
            } else if any_drawbridge_flag {
                GateState::DrawbridgeRaised
            } else {
                GateState::Breached
            };
        } else {
            let cx = (bx0 + bx1) / 2;
            let gx0 = cx.saturating_sub(1);
            gate_rect = Some((gx0, 2, by1));
            let center_intact = intact_wall[by1 * DIM + cx] || intact_wall[by1 * DIM + gx0];
            gate_state = if center_intact && !siege.gate_breached {
                GateState::IntactNoBridge
            } else {
                GateState::Breached
            };
        }
    }

    let mut tower_cells = vec![0u8; CELLS];
    for y in 0..DIM {
        for x in 0..DIM {
            let i = y * DIM + x;
            if !intact_wall[i] {
                continue;
            }
            let in_south_gate = gate_rect.is_some_and(|(gx0, gcols, gy)| {
                y == gy && x >= gx0 && x < gx0 + gcols
            });
            if in_south_gate {
                continue;
            }
            let gfx = field.cells[i].gfx;
            tower_cells[i] = if stone {
                match gfx {
                    174 => 2,
                    175 => 3,
                    _ => 0,
                }
            } else {
                match gfx {
                    120 => 1,
                    121 => 2,
                    _ => 0,
                }
            };
        }
    }

    SiegeAnalysis {
        level,
        stone,
        water_raw,
        moat_fill_frac,
        is_filled_moat,
        intact_wall,
        breached_wall,
        rampart_walk,
        stair_cell,
        burning,
        dock_ramp,
        tower_cells,
        keep_pos,
        gate_rect,
        gate_state,
    }
}

fn team_rgb(team: Colour) -> [u8; 3] {
    match team {
        Colour::Red => [206, 48, 44],
        Colour::Blue => [54, 118, 214],
        Colour::Yellow => [226, 184, 46],
        Colour::Purple => [152, 74, 194],
        Colour::White => [216, 220, 226],
        Colour::Black => [52, 54, 58],
    }
}

/// Clean, unmistakable solid color block for every castle terrain & structure cell.
fn cell_block_rgb(
    field: &Battlefield,
    a: &SiegeAnalysis,
    cx: usize,
    cy: usize,
    lx: usize,
    ly: usize,
    defender_team: Colour,
) -> [u8; 3] {
    let i = cy * DIM + cx;
    let c = field.cells[i];

    // Subtle 1px dark grid border on bottom & right edge of each 96x96 cell block
    let grid_edge = lx == CELL_PX - 1 || ly == CELL_PX - 1;
    let shade = |rgb: [u8; 3]| -> [u8; 3] {
        if grid_edge {
            [
                (rgb[0] as u16 * 86 / 100) as u8,
                (rgb[1] as u16 * 86 / 100) as u8,
                (rgb[2] as u16 * 86 / 100) as u8,
            ]
        } else {
            rgb
        }
    };

    // 1. Burning cell
    if a.burning[i] {
        let inner = (16..CELL_PX - 16).contains(&lx) && (16..CELL_PX - 16).contains(&ly);
        return shade(if inner { [244, 168, 38] } else { [224, 62, 26] });
    }

    // 2. Central Keep (bright royal gold block with defender banner stripe along top)
    if a.keep_pos == Some((cx, cy)) || c.flags & siege::FLAG_KEEP != 0 || c.surface == siege::SURFACE_KEEP {
        if ly < 14 && (10..CELL_PX - 10).contains(&lx) {
            return shade(team_rgb(defender_team));
        }
        let border = lx < 6 || lx >= CELL_PX - 6 || ly < 6 || ly >= CELL_PX - 6;
        return shade(if border { [148, 112, 24] } else { [234, 190, 48] });
    }

    // 3. Keep Door (`surface == 7`)
    if c.surface == 7 {
        return shade([224, 126, 40]);
    }

    // 4. Docked siege tower assault ramp
    if a.dock_ramp[i] {
        let stripe = (ly / 12) % 2 == 0;
        return shade(if stripe { [232, 168, 48] } else { [186, 124, 34] });
    }

    // 5. Gatehouse / Drawbridge cells (including lowered bridge span over moat row below!)
    if let Some((gx0, gcols, gy)) = a.gate_rect {
        if cx >= gx0 && cx < gx0 + gcols {
            if cy == gy {
                return shade(match a.gate_state {
                    GateState::DrawbridgeLowered => [222, 162, 74],
                    GateState::DrawbridgeRaised | GateState::IntactNoBridge => [194, 68, 56],
                    GateState::Breached => [96, 82, 72],
                    GateState::None => [194, 68, 56],
                });
            }
            if cy == gy + 1 && a.gate_state == GateState::DrawbridgeLowered {
                // Lowered oak drawbridge spanning over the moat channel
                let plank = (ly / 12) % 2 == 0;
                return shade(if plank { [222, 162, 74] } else { [188, 130, 54] });
            }
        }
    }
    if c.flags & siege::FLAG_DRAWBRIDGE != 0 || c.surface == siege::SURFACE_DRAWBRIDGE {
        return shade(if a.gate_state == GateState::DrawbridgeLowered {
            [222, 162, 74]
        } else {
            [194, 68, 56]
        });
    }

    // 6. Towers (explicit wood, stone square, and stone round bastions)
    let tk = a.tower_cells[i];
    if tk != 0 {
        let base = match tk {
            1 => [96, 56, 24],    // Wood watchtower
            2 => [124, 130, 140], // Stone square bastion
            _ => [94, 124, 164],  // Stone round bastion
        };
        let cap = match tk {
            1 => [126, 78, 36],
            2 => [156, 162, 172],
            _ => [126, 158, 198],
        };
        let in_cap = if tk == 3 {
            let dx = lx as i32 - CELL_PX as i32 / 2;
            let dy = ly as i32 - CELL_PX as i32 / 2;
            dx * dx + dy * dy <= 34 * 34
        } else {
            (14..CELL_PX - 14).contains(&lx) && (14..CELL_PX - 14).contains(&ly)
        };
        return shade(if in_cap { cap } else { base });
    }

    // 7. Intact Curtain Wall (distinct shade per tier + visible damage darkening!)
    if a.intact_wall[i] {
        let mut base = match (a.stone, a.level) {
            (false, 0) => [146, 94, 48],  // Timber Palisade
            (false, _) => [132, 84, 44],  // Motte & Bailey timber
            (true, 2) => [186, 188, 192], // Stone Keep cool limestone
            (true, 3) => [198, 184, 154], // Stone Castle warm stone
            (true, _) => [212, 194, 148], // Royal Castle golden stone
        };
        if c.terrain > id::OPEN {
            let dmg = (c.terrain - id::OPEN).min(16) as u16;
            let k = 100u16.saturating_sub(dmg * 3);
            base = [
                (base[0] as u16 * k / 100) as u8,
                (base[1] as u16 * k / 100) as u8,
                (base[2] as u16 * k / 100) as u8,
            ];
        }
        return shade(base);
    }

    // 8. Breached Wall / Rubble
    if a.breached_wall[i] {
        return shade([96, 82, 72]);
    }

    // 9. Courtyard Stairs (crisp cyan with clean step bands)
    if a.stair_cell[i] {
        let step = (ly / 16) % 2 == 0;
        return shade(if step { [74, 196, 208] } else { [54, 166, 178] });
    }

    // 10. Rampart Walkway (elev 2)
    if a.rampart_walk[i] {
        return shade(if a.stone { [148, 146, 138] } else { [174, 124, 74] });
    }

    // 11. Filled Moat Causeway
    if a.is_filled_moat[i] {
        return shade([168, 130, 80]);
    }

    // 12. Water Moat (with progressive fill bar from bottom when being shoveled!)
    if a.water_raw[i] {
        let frac = a.moat_fill_frac[i];
        if frac > 0.01 {
            let fill_h = (frac * CELL_PX as f32) as usize;
            if ly >= CELL_PX.saturating_sub(fill_h) {
                return shade([168, 130, 80]);
            }
        }
        return shade([42, 116, 172]);
    }

    // 13. Bailey Courtyard (distinct rich emerald grass vs tan road/bridge `gfx == 2`)
    if c.surface == siege::SURFACE_BAILEY {
        if c.gfx == 2 {
            return shade([182, 156, 110]);
        }
        return shade([58, 102, 50]);
    }

    // 14. Outer Apron / Glacis (`SURFACE_GROUND`)
    if c.surface == siege::SURFACE_GROUND {
        return shade([100, 128, 68]);
    }

    // 15. Open Field Meadow (`SURFACE_FIELD`)
    shade([78, 122, 62])
}

fn render_siege_rect(
    pix: &mut Pixmap,
    field: &Battlefield,
    a: &SiegeAnalysis,
    cam: Camera,
    defender_team: Colour,
    clip: (i32, i32, i32, i32),
) {
    let x0 = clip.0.max(0) as usize;
    let y0 = clip.1.max(0) as usize;
    let x1 = clip.2.min(VIEW_PW as i32).max(0) as usize;
    let y1 = clip.3.min(VIEW_PH as i32).max(0) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let data = pix.data_mut();
    for py in y0..y1 {
        let cy = (cam.y + py / CELL_PX).min(DIM - 1);
        let ly = py % CELL_PX;
        let row_off = py * VIEW_PW;
        for px in x0..x1 {
            let cx = (cam.x + px / CELL_PX).min(DIM - 1);
            let lx = px % CELL_PX;
            let rgb = cell_block_rgb(field, a, cx, cy, lx, ly, defender_team);
            let idx = (row_off + px) * 4;
            data[idx] = rgb[0];
            data[idx + 1] = rgb[1];
            data[idx + 2] = rgb[2];
            data[idx + 3] = 255;
        }
    }
}

fn shift_pixmap(pix: &mut Pixmap, dx: i32, dy: i32) {
    let w = pix.width() as i32;
    let h = pix.height() as i32;
    if dx == 0 && dy == 0 {
        return;
    }
    let data = pix.data_mut();
    let stride = w as usize * 4;
    if dy > 0 {
        for y in (dy..h).rev() {
            let src_y = (y - dy) as usize;
            let dst_y = y as usize;
            shift_row(data, src_y * stride, dst_y * stride, w, dx);
        }
    } else {
        for y in 0..(h + dy).max(0) {
            let src_y = (y - dy) as usize;
            let dst_y = y as usize;
            shift_row(data, src_y * stride, dst_y * stride, w, dx);
        }
    }
}

fn shift_row(data: &mut [u8], src_off: usize, dst_off: usize, w: i32, dx: i32) {
    let copy_w = (w - dx.abs()).max(0) as usize;
    if copy_w == 0 {
        return;
    }
    let bytes = copy_w * 4;
    let (s, d) = if dx >= 0 {
        (src_off, dst_off + dx as usize * 4)
    } else {
        (src_off + (-dx) as usize * 4, dst_off)
    };
    data.copy_within(s..s + bytes, d);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_to_buf(
        field: &Battlefield,
        siege: &SiegeState,
        cam: Camera,
        ground: Ground,
        team: Colour,
        tick: u32,
    ) -> Vec<u8> {
        let mut canvas = Canvas::new(640, 480);
        canvas.enable_detail();
        draw_siege_detail(&mut canvas, field, siege, cam, ground, team, tick);
        let w = 640 * SCALE;
        let h = 480 * SCALE;
        let pal = l2_formats::Palette::from_bytes(&[0u8; 768]).unwrap();
        let mut rgba = vec![0u8; w * h * 4];
        canvas.to_rgba_at(&pal, SCALE, &mut rgba);
        let mut rgb = Vec::with_capacity(VIEW_PW * VIEW_PH * 3);
        let ox = ORIGIN_X as usize * SCALE;
        let oy = ORIGIN_Y as usize * SCALE;
        for y in oy..oy + VIEW_PH {
            let row = y * w;
            for x in ox..ox + VIEW_PW {
                let i = (row + x) * 4;
                rgb.push(rgba[i]);
                rgb.push(rgba[i + 1]);
                rgb.push(rgba[i + 2]);
            }
        }
        rgb
    }

    fn diff_bytes(a: &[u8], b: &[u8]) -> usize {
        a.chunks_exact(3)
            .zip(b.chunks_exact(3))
            .filter(|(p, q)| p[0].abs_diff(q[0]) > 4 || p[1].abs_diff(q[1]) > 4 || p[2].abs_diff(q[2]) > 4)
            .count()
    }

    #[test]
    fn all_five_castle_tiers_and_dynamic_siege_states_render_distinctly() {
        let mut tier_frames = Vec::new();
        for level in 0..=4u8 {
            let field = siege::our_castle(level);
            let mut s = SiegeState::default();
            s.is_siege = true;
            s.castle_level = level;
            let ground = if level >= 2 { Ground::Stone } else { Ground::Wood };
            let half = 6 + level as i32 * 2;
            let cam = Camera::clamped(40 - 7, 24 + half - 10);
            let team = match level {
                0 => Colour::Red,
                1 => Colour::Blue,
                2 => Colour::Yellow,
                3 => Colour::Purple,
                _ => Colour::Red,
            };
            let rgb = render_to_buf(&field, &s, cam, ground, team, 12);
            tier_frames.push(rgb);
        }

        for w in tier_frames.windows(2) {
            let changed = diff_bytes(&w[0], &w[1]);
            assert!(changed > 50_000, "adjacent castle tiers too similar: {changed}");
        }

        let mut field = siege::our_castle(3);
        let mut s = SiegeState::default();
        s.is_siege = true;
        s.castle_level = 3;
        let cam = Camera::clamped(40 - 7, 24 + 12 - 10);
        let before = render_to_buf(&field, &s, cam, Ground::Stone, Colour::Blue, 10);

        assert!(siege::lower_drawbridge(&mut field, &mut s).is_some());
        let moat_y = 24 + 12 + 1;
        field.cells[moat_y * DIM + 33].terrain = id::WATER + 2;
        field.cells[moat_y * DIM + 34].terrain = id::WATER + 3;
        siege::fill_moat_cell(&mut field, &mut s, moat_y * DIM + 35);
        siege::fill_moat_cell(&mut field, &mut s, moat_y * DIM + 36);
        let wall_y = 24 + 12;
        field.cells[wall_y * DIM + 43].terrain = id::OPEN + 6;
        field.cells[wall_y * DIM + 44].terrain = id::OPEN + 12;
        siege::collapse_wall(&mut field, &mut s, wall_y * DIM + 45);
        siege::collapse_wall(&mut field, &mut s, wall_y * DIM + 46);
        field.cells[(wall_y + 2) * DIM + 45].surface = fire::SURFACE_BURNING;
        field.cells[(wall_y - 1) * DIM + 46].surface = fire::SURFACE_BURNING;

        let after = render_to_buf(&field, &s, cam, Ground::Stone, Colour::Blue, 24);
        assert!(
            diff_bytes(&before, &after) > 40_000,
            "dynamic siege state changes must visibly update terrain & fortifications"
        );

        let cam_corner = Camera::clamped(40 - 14, 24 + 12 - 10);
        let scrolled = render_to_buf(&field, &s, cam_corner, Ground::Stone, Colour::Blue, 24);
        CACHE.with(|slot| *slot.borrow_mut() = None);
        let fresh = render_to_buf(&field, &s, cam_corner, Ground::Stone, Colour::Blue, 24);
        let scroll_diff = diff_bytes(&scrolled, &fresh);
        assert!(
            scroll_diff < 128,
            "shift-panning scroll cache diverged by {scroll_diff} pixels from a fresh render"
        );
    }
}
