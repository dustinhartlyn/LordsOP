//! Settings and musters for the built-in skirmish roster.

use l2_formats::{troops, Battles, Troops};

const FIELDS: [(&str, &str, &str); troops::ROWS] = [
    ("Three Bridges", "A Bridge Too Far", "A broad river cuts across the field with three crossings. Hold the right crossing and catch the enemy mid-span."),
    ("Isthmus", "The Isthmus", "Water narrows the field into tight causeways; choose your route carefully and remember archers can shoot across the channel."),
    ("Two Lakes", "Twin Lakes", "Two wide lakes divide the approaches while boulder outcrops break up organized ranks."),
    ("Guerrilla War", "Guerrilla Warfare", "Dense irregular patches of woodland favor close-quarters melee companies over open-field archery."),
    ("Squigglewood", "An Impasse", "Winding woods and narrow defiles force hard choices over which passes to defend and which to storm."),
    ("Inland Sea", "The Inland Sea", "A broad expanse of open water splits the battlefield far beyond bowshot, channeling both armies around the shores."),
    ("The Hump", "Camel River", "A crooked landmass and mixed woods, hills, and water turn the clash into a shifting struggle for ground."),
    ("The Arena", "The Arena", "Fighting converges on the broad central island while both hosts keep defensible fallback banks."),
    ("Convergence", "Out of the Woods", "Your companies emerge from separate forest clearings and must unite swiftly before the foe strikes."),
    ("Mob Scene", "The Mob Scene", "Large armies and broken defensive ridges can split the battle into several simultaneous fronts."),
    ("Baffled", "The Maze", "Twisting barriers and chokepoints make terrain as decisive as steel for the defending host."),
    ("Great Woods", "Wildlife Sanctuary", "Vast impenetrable forests leave narrow clearings and natural archer corrals across the field."),
    ("Field Stockade", "Almost a Castle", "The defender holds a fortified field perimeter that plays like a timber stronghold if the gaps hold."),
    ("Beach Ball", "A Day at the Beach", "Wide sandy water edges and unavoidable hazards reward swift movement and careful flanking."),
    ("The Bog", "Bogged Down", "Across the river and through dense woods, outnumbered defenders rely on treacherous ground to stall the advance."),
    ("Flame Bridges", "Bridge to Inferno", "Crossing the river spans under fire is only half the battle before the defenders pull back into the trees."),
    ("Fire Island", "The Burning Isle", "Water surrounds a contested central landmass where every patch of firm open ground matters."),
    ("Hourglass", "Hourglass Bridge", "Two wide approaches pinch down to a single decisive central choke point."),
    ("Pitch Ditch", "Ditch of Pitch", "Prepared defensive trenches across the field turn a frontal charge into a costly gamble."),
    ("Reservoir", "A Secluded Lake", "A broad central reservoir forces both armies to duel for control of the narrow flanking banks."),
    ("Wooden Palisade", "Wooden Palisade", "A rounded timber stockade with twin wooden gate towers and a grassy bailey around the central wooden keep."),
    ("Motte & Bailey", "Motte & Bailey", "An iconic figure-eight timber fortress: a round northern motte ringed by a wide lake moat, linked by a narrow bridge to the lower bailey."),
    ("Stone Keep", "Stone Keep", "A towering square Norman stone keep joined by narrow twin curtain walls to a fortified southern stone barbican gatehouse."),
    ("Stone Castle", "Stone Castle", "A classic square limestone fortress encircled by an organic water moat, four corner bastions, and a twin-tower drawbridge gatehouse."),
    ("Royal Castle", "Royal Castle", "A massive eight-bastion royal citadel surrounded by a wide curved moat, protruding twin-tower barbican drawbridge, and central royal keep."),
    ("Leeds Castle", "Leeds Castle", "An island keep perched in a broad lake and connected by a long narrow stone causeway to the lower island bailey."),
    ("Curtain Wall", "Curtain Wall", "Doubled concentric stone curtain walls anchored by massive round bastions command the entire breadth of the field."),
    ("Chambers", "Chambers", "An L-shaped lakeside fortress divided into twin fortified wards, with a heavily defended northeastern keep ward."),
    ("The Ell", "The Ell", "An angled lakeside stone fortress whose recessed southern drawbridge sits in a deadly flanking kill-zone."),
    ("Island Castle", "Island Castle", "A square bastioned fortress with a central keep rising out of the widest organic water moat in the realm."),
    ("Goodrich", "Goodrich", "A sprawling multi-bailey hill citadel with an outer eastern curtain wall and a protruding southeastern barbican."),
    ("Portchester", "Portchester", "A twin-court Roman fort split by an interior cross-wall and central keep, ringed by water with an eastern drawbridge."),
    ("Expanded Keep", "Expanded Keep", "An elongated Norman tower house fronted by a long narrow stone barbican alley and encircling water moat."),
    ("Double Bailey", "Double Bailey", "A grand figure-eight stone fortress with two nested fortified rings connected across a lake by a single bridge."),
    ("River Island", "River Island", "A fortified island stronghold nestled in the fork of a wide river, reachable only by a single southern bridge."),
];

pub(super) fn battles() -> Battles {
    let mut text = String::new();
    for (name, heading, briefing) in FIELDS {
        text.push_str(name);
        text.push('\n');
        text.push_str(heading);
        text.push('\n');
        text.push_str(briefing);
        text.push('\n');
    }
    Battles::parse(text.as_bytes())
}

pub(super) fn troops() -> Troops {
    let mut out = Troops {
        advantage: [0; troops::ROWS],
        rows: Box::new([[[[0; troops::SLOTS]; troops::DIFFS]; troops::SIDES]; troops::ROWS]),
    };
    for (row, sides) in out.rows.iter_mut().enumerate() {
        let variant = row % 5;
        let scale = (row / 5 + 1) as i16;
        let mut attack = match variant {
            0 => [64, 13, 20, 12, 18, 16, 4, 0, 0, 0, 0],
            1 => [42, 20, 16, 18, 27, 9, 6, 0, 0, 0, 0],
            2 => [80, 8, 30, 10, 18, 14, 5, 0, 0, 0, 0],
            3 => [38, 20, 21, 26, 11, 8, 7, 0, 0, 0, 0],
            _ => [46, 17, 15, 12, 21, 18, 10, 0, 0, 0, 0],
        };
        let mut defend = match variant {
            0 => [58, 12, 15, 11, 30, 17, 4, 0, 0, 0, 0],
            1 => [49, 13, 21, 19, 13, 19, 6, 0, 0, 0, 0],
            2 => [55, 11, 15, 11, 32, 15, 6, 0, 0, 0, 0],
            3 => [44, 20, 15, 10, 24, 15, 8, 0, 0, 0, 0],
            _ => [54, 12, 20, 17, 14, 16, 10, 0, 0, 0, 0],
        };
        for n in 0..troops::SIEGE_SLOT {
            attack[n] += scale * (5 - n.min(4) as i16);
            defend[n] += scale * (4 - n.min(3) as i16);
        }
        if row >= 20 {
            let tier = row - 20;
            // Sensible siege engine counts so the attacking AI invests the vast majority of its
            // points in fighting troops instead of spamming excessive siege engines!
            attack[7] = if tier >= 2 { 2 } else { 1 };
            attack[8] = if tier >= 3 { 1 } else { 0 };
            attack[9] = if tier >= 4 { 2 } else { 1 };
            defend[5] += 18;
            defend[10] = 1 + (tier as i16 / 3).min(2);
            // Offset the castle defender's substantial fortification advantage with a
            // castle-tier attacker point multiplier so every siege starts as a Fair fight!
            let defend_pts = crate::screens::setup::skirmish::strength_of(&defend);
            let mult_pct = crate::screens::setup::skirmish::castle_defense_multiplier_pct(Some(tier as u8));
            let target_attack_pts = (defend_pts * mult_pct / 100).clamp(600, 20_000);
            attack = crate::screens::setup::skirmish::scale_roster_to_points(
                attack,
                target_attack_pts,
                true,
                false,
            );
            out.advantage[row] = 2 + (tier as i16) / 4;
        }
        for (side, normal) in [attack, defend].into_iter().enumerate() {
            for (diff, p) in troops::SCALE_PERCENT.into_iter().enumerate() {
                for (slot, n) in normal.into_iter().enumerate() {
                    let delta = (n as i32 * (p - 100) / 100) as i16;
                    sides[side][diff][slot] = if slot < troops::SIEGE_SLOT { n + delta } else { n };
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_rosters_cover_all_field_and_siege_presets() {
        let battles = battles();
        let roster = troops();
        assert_eq!(battles.count(), troops::ROWS);
        for row in 0..troops::ROWS {
            assert!(!battles.entry(row * 3 + 2).is_empty());
            for side in 0..troops::SIDES {
                let counts = roster.counts(row, side, troops::NORMAL);
                assert!(counts[..troops::SIEGE_SLOT].iter().sum::<i16>() > 0);
                assert!(counts[troops::SIEGE_SLOT..].iter().all(|&n| n <= troops::SIEGE_MAX));
            }
        }
        assert_eq!(roster.counts(0, 0, troops::NORMAL)[7..], [0; 4]);
        assert!(roster.counts(20, 0, troops::NORMAL)[7] > 0);
    }
}
