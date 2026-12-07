//! All 44 authentic Lords of the Realm II campaign & custom conquest world maps.
//!
//! Each map occupies its canonical slot (`0..=23`, `40..=59`) in the 60-slot
//! `L2_maps.dat` table, stored with lossless PackBits RLE in `world_maps.rle`,
//! paired with its authentic map and county names and live cartographic minimaps.

use super::data_sheets::{pack_pl8, Grid};
use super::{noise, WATER};
use l2_formats::maps::{MapSet, MapSlot, SLOT_LEN};
use l2_kingdom::map::flags;

const SLOT_COUNT: usize = 60;
const WORLD_MAPS_RLE: &[u8] = include_bytes!("world_maps.rle");

pub(crate) const MAP_NAMES: &[&str] = &[
    "England", // 0
    "Scotland", // 1
    "Ireland", // 2
    "France", // 3
    "Germany", // 4
    "Italy", // 5
    "Europe", // 6
    "Crusades", // 7
    "Africa", // 8
    "India", // 9
    "China", // 10
    "Jigsaw", // 11
    "Rose", // 12
    "Bullseye", // 13
    "Crossroads", // 14
    "Rorschach", // 15
    "Centreville", // 16
    "Quaintville", // 17
    "Pretzelland", // 18
    "N. England", // 19
    "Equalizer", // 20
    "RubixWorld", // 21
    "Pentagon", // 22
    "YinYang", // 23
    "", // 24
    "", // 25
    "", // 26
    "", // 27
    "", // 28
    "", // 29
    "", // 30
    "", // 31
    "", // 32
    "", // 33
    "", // 34
    "", // 35
    "", // 36
    "", // 37
    "", // 38
    "", // 39
    "Britain", // 40
    "Imperium", // 41
    "The World", // 42
    "Japan", // 43
    "U.S.A.", // 44
    "S. America", // 45
    "Butterfly", // 46
    "Deadlock", // 47
    "Torus", // 48
    "Vortex", // 49
    "Patches", // 50
    "The Snake", // 51
    "Australia", // 52
    "Central Am.", // 53
    "Waterworld", // 54
    "The Hub", // 55
    "Roundabout", // 56
    "Knotsville", // 57
    "Cubium", // 58
    "Snowflake", // 59
];

pub(crate) const COUNTY_NAMES: &[&[&str]] = &[
    &["Duchy of Cornwall", "Wiltshire", "Hampshire", "Kent", "Duchy of Norfolk", "Royal counties", "Gloucestershire", "Dyfed", "Caernarvon", "Staffordshire", "Lincolnshire", "Nottinghamshire", "Lancashire", "Yorkshire"], // 0: England
    &["Dumfries", "Berwick", "Argyll", "Lothian", "County of Fife", "Perth", "Angus", "Aberdeen", "Banff", "The Highlands"], // 1: Scotland
    &["Munster", "County Cork", "Kilkenny", "Leinster", "Limerick", "Meath", "Armagh", "Fermanagh", "Connacht", "Tirowen"], // 2: Ireland
    &["Toulouse", "Normandy", "Brittany", "Anjou", "Poitou", "Gascony", "Flanders", "Amiens", "Blois", "Royal Demesne", "Champagne", "Berry", "Burgundy", "Angouleme", "Perigord", "Auvergne"], // 3: France
    &["Arles", "Swabia", "Franconia", "Bavaria", "Carinthia", "Lombardy", "Bohemia", "Thuringia", "Silesia", "Meissen", "Brabant", "Lotharingia", "Frisia", "Brandenburg", "Lusatia", "Saxony"], // 4: Germany
    &["Sicily", "Calabria", "Basilica", "Campania", "Lazio", "Toscana", "Liguria", "Piemonte", "Veneto", "Abbruzzi", "Umbria", "Puglia"], // 5: Italy
    &["Italy", "Burgundy", "France", "Navarre", "Cordova", "Asturias", "Serbia", "England", "Germany", "Salerno", "Sicily", "Croatia", "Poland", "Zeirids", "Idrisids", "Hungary"], // 6: Europe
    &["Fatimids", "Jerusalem", "Antioch", "Latin Empire", "Nicaea", "Cilicia", "Trebizond", "Epirus", "Seljuks of Rum", "Artuqids", "Abasids", "Bulgars", "Mamluks", "Cyrainica", "Arabian Desert"], // 7: Crusades
    &["South Africa", "Belgian Congo", "Nigeria", "Kamerun", "Sudan", "Abyssinia", "Belgian E. Africa", "German E. Africa", "Mozambique", "Gold Coast", "Morocco", "Egypt", "Libya", "Angola", "S.W. Africa", "French N. Africa"], // 8: Africa
    &["Tribal Republics", "Gupta Empire", "Ujjayini", "Dasapura", "Forest Kingdoms", "Sinhala", "Western Ghats", "Vakatakas", "Eastern Ghats", "Kushans", "Frontier Kingdoms"], // 9: India
    &["Kuang-Nan Hsi", "Kuang-Nan Tung", "Fu-Chien", "Liang-Che", "Huai-Nan Hsi", "Ching-Hu Bei", "Huai-Nan Tung", "Ching-Tung", "Ho-Tung", "Ching-Hsi Tung", "Ching-Hsi Hsi", "K'uei Chou", "Ch'eng-Tu Fu", "Li-Chou", "Yung-Hsing", "Ch'in-Feng"], // 10: China
    &["The Prize", "Doug's Digs", "Pugs Place", "Safe Haven", "W. Interlock", "Spider's Lair", "E. Interlock", "East Pillar", "Jonstown", "Capstone", "West Pillar", "Joe's Joint", "Afterthought"], // 11: Jigsaw
    &["Zenda", "Waverly", "Poncapoag", "Houton", "Farlane", "Wampanoag"], // 12: Rose
    &["Avery", "Bloom County", "Carefield", "Dare", "Eckles", "Frozia", "Grogg", "Heckle", "Intersect"], // 13: Bullseye
    &["County Ecks", "Lands End", "Savannah", "Eastumber", "Sandwich"], // 14: Crossroads
    &["Cape Faith", "Cape Fear", "Cape Charity", "Cape Crusader", "Cape Hope", "Cape Despair", "Cape Sorrow", "Cape Cheer", "Cape Humility"], // 15: Rorschach
    &["Primus", "Secundus", "Tertia", "Quaternine", "Cinquum", "Sext", "Septum", "Octland"], // 16: Centreville
    &["Burnt Umber", "Raw Sienna", "Taup", "Periwinkle"], // 17: Quaintville
    &["Braidey", "Salted Land", "Softwhere", "Mustered", "The Sticks"], // 18: Pretzelland
    &["Maine", "New Hampshire", "Vermont", "Massachusetts", "Rhode Island", "Connecticut"], // 19: N. England
    &["NorthWest", "Southwest", "SouthEast", "Northeast"], // 20: Equalizer
    &["Midland", "Buffer State", "Swordmeat", "Insulation", "Tidbit", "Suthermost", "Easter", "Nor'most", "Westward Ho"], // 21: RubixWorld
    &["Warmonger", "Peacekeeper", "Enforcer", "Security", "Conqueror"], // 22: Pentagon
    &["Mind", "Body", "Spirit", "Water", "Fire", "Air", "Earth"], // 23: YinYang
    &[], // 24
    &[], // 25
    &[], // 26
    &[], // 27
    &[], // 28
    &[], // 29
    &[], // 30
    &[], // 31
    &[], // 32
    &[], // 33
    &[], // 34
    &[], // 35
    &[], // 36
    &[], // 37
    &[], // 38
    &[], // 39
    &["Duchy of Cornwall", "Wiltshire", "Hampshire", "Kent County", "Duchy of Norfolk", "Royal counties", "Gloucestershire", "Dyfed", "Caernarvon", "Staffordshire", "Lincolnshire", "Nottinghamshire", "Lancashire", "Yorkshire"], // 40: Britain
    &["Aegyptus", "Africa", "Italia", "Mauretania", "Hispania", "Gaul", "Brittania", "Noricum", "Moesia", "Macedonia", "Dacia", "Asia", "Syria"], // 41: Imperium
    &["Argentina", "Brazil", "Spanish Main", "Mexico", "Canada", "U.S.A.", "S. Africa", "W. Africa", "E. Africa", "Europe", "Asia", "China", "Middle East", "India"], // 42: The World
    &["Kyusyu", "Chugoku", "Shikoku", "Kinki", "Chubu", "Kanto", "Tohoku", "Hokkaido"], // 43: Japan
    &["Florida", "Dixie", "Cajun Delta", "Texarkana", "Desert States", "California", "Olympia", "Mid Atlantic", "Northeast", "New England", "Industrial Belt", "Heartland", "Great Lakes", "Breadbasket", "The Dakotas", "The Rockies"], // 44: U.S.A.
    &["Brasil", "Guyanas", "Venezuela", "Colombia", "Ecuador", "Peru", "Bolivia", "Chile", "Argentina", "Uruguay", "Paraguay"], // 45: S. America
    &["Lepidoptera", "Metamorph", "Cocoon", "Monarch", "Viceroy", "Swallowtail"], // 46: Butterfly
    &["Stalemate", "The Draw", "Standoff", "Quagmire"], // 47: Deadlock
    &["The Ring", "Bagelville", "Doughnutton", "Cheerio", "Tiara", "Bracelet"], // 48: Torus
    &["The Drain", "Flushing", "Swirl", "Tornado", "Hurricane", "Typhoon", "Whirlwind", "Eddy", "Maelstrom", "Helix", "Corkscrew", "Gyre", "Orbit", "The Loop", "Twister"], // 49: Vortex
    &["Apex", "Utmost", "The Rim", "Orient", "Palisades", "Crux", "Essence", "Precipice", "Extremis", "The Core", "Nucleus", "Border", "Occident", "Bounder", "The Brink", "Nadir"], // 50: Patches
    &["Rattler", "Cottonmouth", "Python", "Constrictor", "Viper", "Garter", "Copperhead", "Sidewinder", "Cobra", "Asp", "Blacksnake"], // 51: The Snake
    &["Victoria", "New S. Wales", "Queensland", "S. Australia", "N. Territory", "W. Australia"], // 52: Australia
    &["Panama", "Costa Rica", "Nicaragua", "Honduras", "El Salvador", "Guatemala", "Belize"], // 53: Central Am.
    &["Sierra", "Impressions", "Papyrus", "Blizzard", "Dynamix", "See-You Sea"], // 54: Waterworld
    &["Boston", "Roxbury", "Brookline", "Allston-Brighton", "Cambridge", "Somerville", "Medford", "Everett", "Chelsea"], // 55: The Hub
    &["Lakeland", "Big Marsh", "Hans Harbour", "Ken's Cove", "Jon's Jetty", "Port Pugs", "Douglas Deep", "The Abyss", "Miasma", "Moor Orless", "Lagoona", "Brinehaven"], // 56: Roundabout
    &["Knotsbury", "Tangleton", "Weaverburg", "Laceham"], // 57: Knotsville
    &["Boxboro", "Caseburg", "Cartonton", "Cube County", "Great Crate", "Blockbury"], // 58: Cubium
    &["Iceburg", "Cold Blood", "Shiver City", "Hypothermia", "Frostbite", "Fort Flurry", "Fort Frigid", "Deepfreeze"], // 59: Snowflake
];

fn variant(x: i32, y: i32, seed: usize, count: u8) -> u8 {
    (noise(x, y, seed as u32) % u32::from(count)) as u8
}

fn decode_packbits(enc: &[u8], dst: &mut [u8]) {
    let mut i = 0usize;
    let mut out = 0usize;
    while i < enc.len() && out < dst.len() {
        let ctrl = enc[i];
        i += 1;
        if ctrl < 128 {
            let k = (ctrl as usize + 1).min(dst.len() - out).min(enc.len() - i);
            dst[out..out + k].copy_from_slice(&enc[i..i + k]);
            i += k;
            out += k;
        } else if i < enc.len() {
            let k = (ctrl as usize - 128 + 2).min(dst.len() - out);
            let val = enc[i];
            i += 1;
            dst[out..out + k].fill(val);
            out += k;
        }
    }
    debug_assert_eq!(out, dst.len());
}

pub(super) fn maps() -> Vec<u8> {
    let mut data = vec![0u8; SLOT_COUNT * SLOT_LEN];
    if WORLD_MAPS_RLE.len() < 2 {
        return data;
    }
    let count = u16::from_le_bytes([WORLD_MAPS_RLE[0], WORLD_MAPS_RLE[1]]) as usize;
    let mut pos = 2usize;
    for _ in 0..count {
        if pos + 5 > WORLD_MAPS_RLE.len() {
            break;
        }
        let slot = WORLD_MAPS_RLE[pos] as usize;
        let len = u32::from_le_bytes([
            WORLD_MAPS_RLE[pos + 1],
            WORLD_MAPS_RLE[pos + 2],
            WORLD_MAPS_RLE[pos + 3],
            WORLD_MAPS_RLE[pos + 4],
        ]) as usize;
        pos += 5;
        if pos + len > WORLD_MAPS_RLE.len() {
            break;
        }
        if slot < SLOT_COUNT {
            let start = slot * SLOT_LEN;
            decode_packbits(&WORLD_MAPS_RLE[pos..pos + len], &mut data[start..start + SLOT_LEN]);
        }
        pos += len;
    }
    data
}

fn map_card(slot: &MapSlot<'_>) -> (Grid, Grid) {
    let mut owners = Grid::new(128, 128);
    let mut relief = Grid::new(128, 128);
    for y in 0..128 {
        for x in 0..128 {
            let county = slot.county_at((x / 2) as usize, (y / 2) as usize);
            let f = slot.flags_at((x / 2) as usize, (y / 2) as usize);
            if f & flags::NO_COUNTY == 0 {
                owners.set(x, y, county);
            }
            let pen = if f & flags::NO_COUNTY != 0 {
                WATER + 2 + variant(x / 3, y / 2, 2, 2)
            } else if f & flags::CASTLE != 0 {
                13
            } else if f & flags::BOUNDARY != 0 {
                10
            } else if f & flags::ROUGH != 0 {
                11
            } else {
                12
            };
            relief.set(x, y, pen);
        }
    }
    (owners, relief)
}

pub(crate) fn minimaps(maps: &MapSet<'_>, group: usize) -> Option<Vec<u8>> {
    let slots = group * 4..group * 4 + 4;
    if !slots.clone().any(|s| maps.slot(s).is_ok_and(|map| !map.is_empty())) {
        return None;
    }
    let mut frames = Vec::with_capacity(20);
    for s in slots {
        let (owners, relief) = match maps.slot(s).ok().filter(|map| !map.is_empty()) {
            Some(map) => map_card(&map),
            None => (Grid::new(128, 128), Grid::new(128, 128)),
        };
        frames.extend([owners, relief]);
        // The format reserves five frames per map; the current minimap uses two.
        frames.extend((0..3).map(|_| Grid::new(1, 1)));
    }
    Some(pack_pl8(frames))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::victory::{TRACK_FIRST, TRACK_SECOND};
    use l2_scenario::newgame::{self, NewGame};
    use l2_view::chrome::Minimap;

    #[test]
    fn all_forty_four_campaign_and_custom_world_maps_load_cleanly() {
        let raw = maps();
        let map_set = MapSet::parse(&raw).unwrap();
        let used = map_set.used_slots();
        assert_eq!(used.len(), 44, "expected all 44 Lords II world maps");

        for &s in &used {
            let slot = map_set.slot(s).unwrap();
            let name = MAP_NAMES[s];
            assert!(!name.is_empty(), "slot {s} missing map name");
            assert!(slot.county_count() >= 4, "{name} (slot {s}): too few counties");
            let setup = NewGame {
                slot: s,
                lords: 2,
                campaign: false,
                ..NewGame::default()
            };
            let world = newgame::build(&slot, &setup).unwrap();
            assert!(world.player_start_count >= 2, "{name} (slot {s}): needs >= 2 starts");
            let cards = minimaps(&map_set, s / 4).unwrap();
            let card = Minimap::load(&cards, s).unwrap();
            for c in 1..=world.county_count {
                let (x, y) = (world.anchor[c].0 as usize, world.anchor[c].1 as usize);
                assert!(world.town_tile[c] != 0, "{name}: county {c} missing town");
                assert!(world.castle_tile[c] != 0, "{name}: county {c} missing castle");
                assert_eq!(card.counties[(y * 2) * 128 + (x * 2)], c as u8, "{name}: bad minimap in county {c}");
            }
        }

        // Verify every campaign ladder chapter has enough starting seats for its AI lords
        for chapter in TRACK_FIRST.iter().chain(&TRACK_SECOND[2..]) {
            let slot = map_set.slot(chapter.scenario).unwrap();
            let name = MAP_NAMES[chapter.scenario];
            let setup = NewGame {
                slot: chapter.scenario,
                lords: 1 + chapter.ai_lords() as usize,
                campaign: true,
                ..NewGame::default()
            };
            let world = newgame::build(&slot, &setup).unwrap();
            assert!(
                world.player_start_count >= setup.lords,
                "{name} (slot {}): only {} starts, needs {}",
                chapter.scenario,
                world.player_start_count,
                setup.lords
            );
        }
    }
}
