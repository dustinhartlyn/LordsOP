//! Native high-resolution AoE2/EE artwork, worlds, and pure simulation data sheets.
//! All legacy indexed artwork generators have been removed.

pub(crate) mod art_pack;
pub(crate) mod ui_chrome;
mod castle_blueprints;
mod data_sheets;
mod field_blueprints;
mod field_detail;
mod figures_detail;
mod gateway_detail;
mod missiles_detail;
mod siege_detail;
mod siege_engines_detail;
mod skirmish_preview;
mod world;

pub(crate) fn pictures(_palette: &l2_formats::Palette) -> Vec<l2_formats::cursors::Picture> {
    // Old pre-overhaul 24x24 pixel-art cursors deleted; native OS cursors are used.
    Vec::new()
}
pub(crate) use data_sheets::tableau_rect;
pub(crate) use field_detail::draw_field_detail;
pub(crate) use figures_detail::{draw_map_troop, draw_map_troop_posed, draw_troop};
pub(crate) use siege_engines_detail::draw_siege_engine;
pub(crate) use gateway_detail::{
    draw_gateway, draw_gateway_button, draw_gateway_mark, draw_menu_frame, draw_shield,
};
pub(crate) use missiles_detail::{draw_missile, is_wood_impact_cell};
pub(crate) use siege_detail::draw_siege_detail;
pub(crate) use skirmish_preview::{
    draw_count_button, draw_scroll_arrow, draw_siege_engine_badge, draw_skirmish_preview,
    draw_swap_icon,
};
pub(crate) use world::{minimaps, COUNTY_NAMES, MAP_NAMES};

pub(crate) fn asset(name: &str) -> Option<Vec<u8>> {
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "l2_maps.dat" => Some(world::maps()),
        "base01.256" => Some(palette()),
        name if crate::shell::PALETTES.iter().any(|file| file.eq_ignore_ascii_case(name)) => {
            Some(palette())
        }
        name => data_sheets::asset(name),
    }
}

const SLATE: u8 = 8;
const STONE: u8 = 16;
const PARCHMENT: u8 = 24;
const GOLD: u8 = 32;
const WOOD: u8 = 40;
const GRASS: u8 = 48;
const PINE: u8 = 56;
const WATER: u8 = 64;
const ICE: u8 = 72;
const RED: u8 = 80;
const BLUE: u8 = 88;
const VIOLET: u8 = 96;
const COPPER: u8 = 104;
const IRON: u8 = 112;
const CREAM: u8 = 120;
const INK: u8 = 128;
const MOSS: u8 = 136;

fn palette() -> Vec<u8> {
    let mut bytes = vec![0; 256 * 3];
    for (i, rgb) in bytes.chunks_exact_mut(3).enumerate() {
        rgb.fill((i / 4) as u8);
    }
    let ramps = [
        (SLATE, [32, 24, 18], [176, 158, 128]),
        (STONE, [34, 30, 26], [196, 188, 162]),
        (PARCHMENT, [72, 54, 34], [246, 228, 180]),
        (GOLD, [72, 42, 14], [255, 218, 114]),
        (WOOD, [34, 18, 11], [170, 116, 66]),
        (GRASS, [26, 52, 32], [150, 170, 82]),
        (PINE, [12, 34, 24], [96, 142, 88]),
        (WATER, [16, 38, 58], [122, 174, 192]),
        (ICE, [48, 72, 86], [236, 244, 240]),
        (RED, [56, 14, 18], [238, 108, 82]),
        (BLUE, [18, 34, 62], [104, 168, 238]),
        (VIOLET, [38, 20, 52], [194, 126, 198]),
        (COPPER, [68, 28, 18], [238, 158, 92]),
        (IRON, [32, 28, 24], [222, 216, 202]),
        (CREAM, [84, 62, 42], [255, 246, 216]),
        (INK, [14, 10, 7], [76, 64, 52]),
        (MOSS, [32, 42, 24], [172, 178, 98]),
    ];
    for (base, low, high) in ramps {
        for shade in 0..8 {
            let at = (base as usize + shade) * 3;
            for c in 0..3 {
                bytes[at + c] = ((low[c] * (7 - shade) + high[c] * shade) / 28) as u8;
            }
        }
    }
    for (i, source) in [
        (1, RED + 4),
        (3, GOLD + 3),
        (4, BLUE + 3),
        (5, VIOLET + 4),
        (0xF0, BLUE + 7),
        (0xF1, BLUE + 5),
        (0xF2, GOLD + 4),
        (0xF3, GOLD + 6),
        (0xF4, VIOLET + 5),
        (0xF5, VIOLET + 6),
        (0xF9, RED + 7),
        (0xFB, GOLD + 7),
        (0xFC, BLUE + 4),
        (0xFD, VIOLET + 7),
        (0xFE, INK),
        (0xFF, CREAM + 7),
    ] {
        let dst = i * 3;
        let src = source as usize * 3;
        bytes.copy_within(src..src + 3, dst);
    }
    bytes
}

pub(super) fn noise(x: i32, y: i32, seed: u32) -> u32 {
    let mut n = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca6b) ^ seed;
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846c_a68b);
    n ^ (n >> 16)
}
