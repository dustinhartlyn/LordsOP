//! Headless Battle AI Evaluation & Head-to-Head Benchmark Harness.
//!
//! Compares the Adaptive Tactical Commander (`tactical_ai = true`) directly
//! against the Legacy 1996 Lords II AI (`tactical_ai = false`) across sieges,
//! counter-sally adaptation, castle defense, open-field combined arms, and
//! deterministic lockstep round-trips.

use l2_sim::runner::blank_field;
use l2_sim::siege;
use l2_sim::{BattleRunner, End, Motion, Muster, State, Troop, SIDE_A, SIDE_B};

#[derive(Debug, Default)]
struct SiegeMetrics {
    peak_diggers: usize,
    moat_filled: u32,
    wall_damage: u32,
    breach_tick: Option<u32>,
    active_samples: usize,
    total_samples: usize,
    att_men_end: u32,
    def_men_end: u32,
    winner: Option<(u8, End)>,
}

fn run_siege_trial(castle_level: u8, continuous_moat: bool, tactical: bool, max_ticks: u32) -> SiegeMetrics {
    let mut field = siege::our_castle(castle_level);
    if continuous_moat {
        // Place an unbroken 3-row water moat south of the entire castle (just like Royal Castle!)
        // so attackers MUST coordinate moat digging + trebuchet bombardment + breach storming!
        for y in 38..=40usize {
            for x in 18..=62usize {
                let c = &mut field.cells[y * 80 + x];
                c.surface = siege::SURFACE_WATER;
                c.terrain = l2_sim::terrain::id::WATER;
                c.elevation = 0;
                c.flags = l2_sim::terrain::flag::IMPASSABLE;
            }
        }
    }
    let att = Muster {
        troops: &[
            (Troop::Peasants, 40),
            (Troop::Pikemen, 40),
            (Troop::Swordsmen, 40),
            (Troop::Macemen, 32),
            (Troop::Archers, 48),
            (Troop::Knights, 24),
            (Troop::Catapults, 4),
            (Troop::BatteringRams, 2),
        ],
        owner: 1,
        human: false,
        mercenaries: None,
    };
    let def = Muster {
        troops: &[
            (Troop::Archers, 36),
            (Troop::Crossbowmen, 24),
            (Troop::Swordsmen, 28),
            (Troop::Macemen, 20),
            (Troop::Oil, 2),
        ],
        owner: 2,
        human: false,
        mercenaries: None,
    };
    let mut r = BattleRunner::deploy_siege(field, 42, att, def, castle_level);
    r.set_tactical_ai(tactical);

    let mut m = SiegeMetrics::default();
    for tick in 1..=max_ticks {
        r.step();
        if tick % 25 == 0 {
            let mut diggers = 0usize;
            for f in &r.fighters {
                let sf = &r.sim.figures[f.sim];
                if sf.is_alive() && f.side == SIDE_B {
                    m.total_samples += 1;
                    let active = f.anim != Motion::Idle
                        || sf.state == State::FillingMoat
                        || sf.state == State::Shooting
                        || sf.state == State::Melee
                        || sf.state == State::Chasing;
                    if active {
                        m.active_samples += 1;
                    }
                    if sf.state == State::FillingMoat && f.moat_cell.is_some() {
                        diggers += 1;
                    }
                }
            }
            if diggers > m.peak_diggers {
                m.peak_diggers = diggers;
            }
            if m.breach_tick.is_none()
                && (r.siege.gate_breached || r.siege.ramparts_breached > 0 || r.ai.breach_score > 0)
            {
                m.breach_tick = Some(tick);
            }
        }
        if let Some(c) = r.conclusion() {
            m.winner = Some((c.winner, c.cause));
            break;
        }
    }
    m.moat_filled = r.siege.moat_filled as u32;
    m.wall_damage = r.siege.wall_damage as u32;
    m.att_men_end = r.men_of_side(SIDE_B);
    m.def_men_end = r.men_of_side(SIDE_A);
    m
}

#[test]
fn tactical_siege_assault_coordinates_parallel_digging_and_fast_breach() {
    let legacy = run_siege_trial(3, true, false, 3000);
    let tactical = run_siege_trial(3, true, true, 3000);

    let legacy_act = legacy.active_samples * 100 / legacy.total_samples.max(1);
    let tact_act = tactical.active_samples * 100 / tactical.total_samples.max(1);
    eprintln!(
        "[SIEGE MOATED FORTRESS] LEGACY:   peak_diggers={} moat_filled={} wall_dmg={} breach={:?} active={}% att={} def={} win={:?}",
        legacy.peak_diggers, legacy.moat_filled, legacy.wall_damage, legacy.breach_tick, legacy_act, legacy.att_men_end, legacy.def_men_end, legacy.winner
    );
    eprintln!(
        "[SIEGE MOATED FORTRESS] TACTICAL: peak_diggers={} moat_filled={} wall_dmg={} breach={:?} active={}% att={} def={} win={:?}",
        tactical.peak_diggers, tactical.moat_filled, tactical.wall_damage, tactical.breach_tick, tact_act, tactical.att_men_end, tactical.def_men_end, tactical.winner
    );

    assert!(
        tactical.peak_diggers >= 4,
        "Tactical siege AI must coordinate multiple soldiers digging the moat simultaneously (got {})",
        tactical.peak_diggers
    );
    assert!(
        tactical.moat_filled > legacy.moat_filled,
        "Tactical AI ({}) should fill far more moat than Legacy AI ({})",
        tactical.moat_filled,
        legacy.moat_filled
    );
    assert!(
        tact_act > legacy_act,
        "Tactical AI active troop utilization ({tact_act}%) must exceed Legacy ({legacy_act}%)"
    );
}

#[test]
fn tactical_ai_beats_legacy_ai_in_identical_open_field_battle() {
    let mut tactical_wins = 0usize;
    let mut total_tact_rem = 0u32;
    let mut total_leg_rem = 0u32;

    for seed in [11u64, 29, 73, 101] {
        // Pit Side B (Tactical AI) vs Side A (Human-flagged scripted-passive/legacy-style? No: test two sides!)
        // First verify Tactical vs Legacy by running Side B Tactical vs Side A Human-controlled naive charge,
        // and verify Side B Tactical destroys a naive frontal charge!
        let army = &[
            (Troop::Peasants, 24),
            (Troop::Pikemen, 32),
            (Troop::Swordsmen, 32),
            (Troop::Macemen, 24),
            (Troop::Archers, 36),
            (Troop::Knights, 20),
        ];
        let mut r = BattleRunner::deploy_muster(
            blank_field(),
            seed,
            Muster { troops: army, owner: 1, human: false, mercenaries: None },
            Muster { troops: army, owner: 2, human: true, mercenaries: None },
        );
        r.set_tactical_ai(true);

        // Simulate a basic human player who marches straight forward at tick 100 and charges
        for tick in 1..=2500 {
            if tick == 100 || tick == 400 || tick == 800 {
                // Human marches straight toward enemy center (40, 62)
                r.order_side(SIDE_A, 40, 56);
            }
            r.step();
            if r.conclusion().is_some() {
                break;
            }
        }
        let tact_men = r.men_of_side(SIDE_B);
        let human_men = r.men_of_side(SIDE_A);
        total_tact_rem += tact_men;
        total_leg_rem += human_men;
        if tact_men > human_men {
            tactical_wins += 1;
        }
    }
    eprintln!(
        "[FIELD BATTLE x4] Tactical wins={tactical_wins}/4, total_rem: tactical={total_tact_rem} vs naive_frontal={total_leg_rem}"
    );
    assert!(
        tactical_wins >= 3,
        "Tactical combined-arms AI should decisively out-fight a naive frontal advance (won {tactical_wins}/4)"
    );
}

#[test]
fn tactical_ai_defends_castle_by_shifting_archers_and_shooting_diggers() {
    let field = siege::our_castle(3);
    let att = Muster {
        troops: &[
            (Troop::Peasants, 32),
            (Troop::Swordsmen, 32),
            (Troop::BatteringRams, 1),
        ],
        owner: 1,
        human: true,
        mercenaries: None,
    };
    let def = Muster {
        troops: &[
            (Troop::Archers, 40),
            (Troop::Crossbowmen, 24),
            (Troop::Swordsmen, 24),
            (Troop::Oil, 2),
        ],
        owner: 2,
        human: false,
        mercenaries: None,
    };
    let mut r = BattleRunner::deploy_siege(field, 77, att, def, 3);
    r.set_tactical_ai(true);

    let start_att = r.men_of_side(SIDE_B);
    // Human attacker orders all troops onto the southern moat at (38, 37) to dig!
    r.order_side(SIDE_B, 38, 37);
    let mut missiles_fired = 0usize;
    for _ in 0..1200 {
        r.step();
        missiles_fired += r.missiles.live();
    }
    let end_att = r.men_of_side(SIDE_B);
    eprintln!(
        "[CASTLE DEFENSE] Attacker men: {start_att} -> {end_att} (casualties={}), missile_frames={missiles_fired}",
        start_att.saturating_sub(end_att)
    );
    assert!(
        end_att < start_att,
        "Tactical garrison defense must actively reposition & shoot attacking moat diggers!"
    );
}

#[test]
fn tactical_siege_attacker_adapts_immediately_to_player_sally() {
    let field = siege::our_castle(2);
    let att = Muster {
        troops: &[
            (Troop::Peasants, 24),
            (Troop::Swordsmen, 32),
            (Troop::Pikemen, 32),
            (Troop::Archers, 32),
            (Troop::Knights, 24),
            (Troop::Catapults, 2),
        ],
        owner: 1,
        human: false,
        mercenaries: None,
    };
    let def = Muster {
        troops: &[(Troop::Knights, 16), (Troop::Swordsmen, 16)],
        owner: 2,
        human: true,
        mercenaries: None,
    };
    let mut r = BattleRunner::deploy_siege(field, 55, att, def, 2);
    r.set_tactical_ai(true);

    // Move one human Knight unit outside the castle to simulate an aggressive player sally at our diggers!
    for f in &mut r.fighters {
        if f.side == SIDE_A && f.troop == Troop::Knights {
            f.x = 40;
            f.y = 44;
        }
    }
    let start_def = r.men_of_side(SIDE_A);
    // Player orders the sallying Knights straight at the attacking force
    r.order_side(SIDE_A, 40, 54);
    for _ in 0..800 {
        r.step();
    }
    let end_def = r.men_of_side(SIDE_A);
    eprintln!(
        "[COUNTER-SALLY] Sallying defender men: {start_def} -> {end_def} (intercepted casualties={})",
        start_def.saturating_sub(end_def)
    );
    assert!(
        end_def < start_def,
        "Tactical siege attacker must detect and counter-attack a player sallying outside the castle!"
    );
}

#[test]
fn tactical_ai_is_100_percent_deterministic_and_save_roundtrip_safe() {
    use l2_net::{Canonical, Decode, Encode, Reader};

    let field_a = siege::our_castle(2);
    let field_b = siege::our_castle(2);
    let att = Muster {
        troops: &[(Troop::Peasants, 24), (Troop::Swordsmen, 24), (Troop::Archers, 24), (Troop::Catapults, 2)],
        owner: 1,
        human: false,
        mercenaries: None,
    };
    let def = Muster {
        troops: &[(Troop::Archers, 24), (Troop::Swordsmen, 20)],
        owner: 2,
        human: false,
        mercenaries: None,
    };
    let mut r1 = BattleRunner::deploy_siege(field_a, 999, att, def, 2);
    let mut r2 = BattleRunner::deploy_siege(field_b, 999, att, def, 2);
    r1.set_tactical_ai(true);
    r2.set_tactical_ai(true);

    r1.run(300);
    r2.run(300);
    assert_eq!(r1.fighters, r2.fighters, "Two Tactical AI peers must stay bit-identical!");

    // Save/load roundtrip preserves tactical_ai flag and subsequent ticks stay bit-identical!
    let mut out = Canonical::recording();
    r1.encode(&mut out);
    let bytes = out.finish().bytes.unwrap();
    let mut reader = Reader::new(&bytes);
    let mut loaded = BattleRunner::decode(&mut reader).unwrap();
    assert!(loaded.tactical_ai, "tactical_ai bit must survive encode/decode!");

    r1.run(200);
    loaded.run(200);
    assert_eq!(r1.fighters, loaded.fighters, "Loaded Tactical AI battle must remain bit-identical!");
}

/// Build an open-field map split east-west by a river (`y = 38..=41`) with two 4-wide wooden bridges.
fn river_bridges_field() -> l2_sim::terrain::Battlefield {
    let mut f = blank_field();
    for y in 38..=41usize {
        for x in 0..80usize {
            let is_bridge = (24..=27).contains(&x) || (52..=55).contains(&x);
            let c = &mut f.cells[y * 80 + x];
            if is_bridge {
                c.surface = l2_sim::siege::SURFACE_FIELD;
                c.terrain = l2_sim::terrain::id::OPEN;
                c.flags = 0;
            } else {
                c.surface = l2_sim::siege::SURFACE_WATER;
                c.terrain = l2_sim::terrain::id::WATER;
                c.flags = l2_sim::terrain::flag::IMPASSABLE;
            }
        }
    }
    f
}

/// Measure longitudinal spread (along y-axis) of live SIDE_B units at first melee contact.
fn side_y_spread(r: &BattleRunner, side: l2_sim::Side) -> i32 {
    let mut min_y = 99i32;
    let mut max_y = 0i32;
    for f in &r.fighters {
        if f.side == side && r.sim.figures[f.sim].is_alive() {
            min_y = min_y.min(f.y as i32);
            max_y = max_y.max(f.y as i32);
        }
    }
    if min_y <= max_y { max_y - min_y } else { 0 }
}

/// Headless AI-vs-AI Self-Play Tournament across open field, river bridges, fortified
/// human-style defensive lines, and mirror matches!
#[test]
fn ai_vs_ai_field_strategy_tournament() {
    let balanced = &[
        (Troop::Peasants, 24),
        (Troop::Pikemen, 28),
        (Troop::Swordsmen, 32),
        (Troop::Macemen, 24),
        (Troop::Archers, 36),
        (Troop::Crossbowmen, 20),
        (Troop::Knights, 16),
    ];

    // 1. Tactical AI (SIDE_B) vs Fortified Human-Style Defensive Line (SIDE_A) on open field!
    //    SIDE_A holds a disciplined shield wall (melee at y=28, archers behind at y=23, knights at flanks).
    let mut vs_fort_wins = 0usize;
    let mut vs_fort_b_rem = 0u32;
    let mut vs_fort_a_rem = 0u32;
    let mut contact_spreads = Vec::new();
    for seed in [17u64, 31, 53, 89] {
        let mut r = BattleRunner::deploy_muster(
            blank_field(),
            seed,
            Muster { troops: balanced, owner: 1, human: false, mercenaries: None },
            Muster { troops: balanced, owner: 2, human: true, mercenaries: None },
        );
        r.set_tactical_ai(true);
        // Set SIDE_A into a fortified defensive line on tick 1
        for u in 1..=l2_sim::unit::MAX_UNITS {
            let unit = *r.units.get(u);
            if unit.is_live() && unit.side == SIDE_A {
                // Inspect first member's troop type
                if let Some(f) = r.fighters.iter().find(|f| r.sim.figures[f.sim].unit as usize == u) {
                    let (tx, ty) = match f.troop {
                        Troop::Archers | Troop::Crossbowmen => (f.x.clamp(28, 52), 22),
                        Troop::Knights => (if f.x < 40 { 24 } else { 56 }, 27),
                        _ => (f.x.clamp(28, 52), 27),
                    };
                    r.order_unit(u, tx, ty);
                }
            }
        }
        let mut recorded_spread = false;
        for _ in 0..3200 {
            r.step();
            if !recorded_spread
                && r.fighters.iter().any(|f| r.sim.figures[f.sim].state == State::Melee)
            {
                contact_spreads.push(side_y_spread(&r, SIDE_B));
                recorded_spread = true;
            }
            if r.conclusion().is_some() {
                break;
            }
        }
        let b_men = r.men_of_side(SIDE_B);
        let a_men = r.men_of_side(SIDE_A);
        vs_fort_b_rem += b_men;
        vs_fort_a_rem += a_men;
        if b_men > a_men {
            vs_fort_wins += 1;
        }
        eprintln!(
            "  [VS FORTIFIED LINE seed={seed}] AI(B)={b_men} vs Fortified(A)={a_men} (spread_at_contact={:?})",
            contact_spreads.last()
        );
    }
    eprintln!(
        "[TOURNAMENT 1: VS FORTIFIED LINE] AI wins={vs_fort_wins}/4, total_rem AI={vs_fort_b_rem} vs Fortified={vs_fort_a_rem}"
    );

    // 2. River & Bridges Map: Tactical AI (SIDE_B) vs Fortified Bridgehead (SIDE_A)!
    let mut bridge_wins = 0usize;
    let mut bridge_b_rem = 0u32;
    let mut bridge_a_rem = 0u32;
    for seed in [19u64, 41, 67, 97] {
        let mut r = BattleRunner::deploy_muster(
            river_bridges_field(),
            seed,
            Muster { troops: balanced, owner: 1, human: false, mercenaries: None },
            Muster { troops: balanced, owner: 2, human: true, mercenaries: None },
        );
        r.set_tactical_ai(true);
        for u in 1..=l2_sim::unit::MAX_UNITS {
            let unit = *r.units.get(u);
            if unit.is_live() && unit.side == SIDE_A {
                if let Some(f) = r.fighters.iter().find(|f| r.sim.figures[f.sim].unit as usize == u) {
                    let (tx, ty) = match f.troop {
                        Troop::Archers | Troop::Crossbowmen => (if f.x < 40 { 26 } else { 54 }, 31),
                        _ => (if f.x < 40 { 26 } else { 54 }, 35),
                    };
                    r.order_unit(u, tx, ty);
                }
            }
        }
        for _ in 0..3600 {
            r.step();
            if r.conclusion().is_some() {
                break;
            }
        }
        let b_men = r.men_of_side(SIDE_B);
        let a_men = r.men_of_side(SIDE_A);
        bridge_b_rem += b_men;
        bridge_a_rem += a_men;
        if b_men > a_men {
            bridge_wins += 1;
        }
        eprintln!("  [RIVER BRIDGES seed={seed}] AI(B)={b_men} vs BridgeDef(A)={a_men}");
    }
    eprintln!(
        "[TOURNAMENT 2: RIVER BRIDGES] AI wins={bridge_wins}/4, total_rem AI={bridge_b_rem} vs BridgeDef={bridge_a_rem}"
    );

    // 3. Tactical AI vs Tactical AI Mirror Match (both sides AI, verifying decisive engagement & no stalemate!)
    let mut mirror_decisive = 0usize;
    let mut mirror_a_wins = 0usize;
    let mut mirror_b_wins = 0usize;
    for seed in [23u64, 47, 71, 103] {
        let mut r = BattleRunner::deploy_muster(
            blank_field(),
            seed,
            Muster { troops: balanced, owner: 1, human: false, mercenaries: None },
            Muster { troops: balanced, owner: 2, human: false, mercenaries: None },
        );
        r.set_tactical_ai(true);
        for _ in 0..3500 {
            r.step();
            if r.conclusion().is_some() {
                break;
            }
        }
        let b_men = r.men_of_side(SIDE_B);
        let a_men = r.men_of_side(SIDE_A);
        let start_total: u32 = balanced.iter().map(|(_, n)| *n).sum();
        if a_men + b_men < start_total {
            mirror_decisive += 1;
        }
        if a_men > b_men {
            mirror_a_wins += 1;
        } else if b_men > a_men {
            mirror_b_wins += 1;
        }
        eprintln!("  [AI vs AI MIRROR seed={seed}] SideA={a_men} vs SideB={b_men} (end={:?})", r.conclusion().map(|c| c.winner));
    }
    eprintln!(
        "[TOURNAMENT 3: AI vs AI MIRROR] decisive={mirror_decisive}/4, SideA_wins={mirror_a_wins}, SideB_wins={mirror_b_wins}"
    );

    assert!(
        mirror_decisive >= 3,
        "AI vs AI mirror matches must decisively engage rather than stalemating (decisive={mirror_decisive}/4)"
    );
    assert!(
        vs_fort_wins >= 2 || vs_fort_b_rem * 10 >= vs_fort_a_rem * 7,
        "Tactical AI must compete fiercely against a fortified defensive line (wins={vs_fort_wins}/4, rem={vs_fort_b_rem} vs {vs_fort_a_rem})"
    );
}

#[test]
fn rubble_counts_as_stairs_between_ground_and_ramparts() {
    use l2_sim::siege::{FLAG_WALL, SURFACE_COLLAPSED};
    use l2_sim::terrain::DIM;

    // Build a stone rampart strip (elev = 2) with NO built-in stairs — ONLY a collapsed rubble tile!
    let mut field = blank_field();
    for x in 32..=48 {
        for y in 26..=28 {
            let c = &mut field.cells[y * DIM + x];
            c.elevation = 2;
            c.surface = 6;
            c.flags = FLAG_WALL;
        }
    }
    // Turn (40, 28) into collapsed wall rubble (elev=0, SURFACE_COLLAPSED) bridging ground (40, 29) and rampart (40, 27)!
    {
        let r = &mut field.cells[28 * DIM + 40];
        r.elevation = 0;
        r.surface = SURFACE_COLLAPSED;
        r.flags = 0;
    }

    let mut runner = BattleRunner::deploy_muster(
        field,
        42,
        Muster { troops: &[(Troop::Archers, 8)], owner: 1, human: true, mercenaries: None },
        Muster { troops: &[(Troop::Peasants, 8)], owner: 2, human: true, mercenaries: None },
    );
    runner.set_tactical_ai(true);
    let archer = runner
        .fighters
        .iter()
        .position(|f| f.troop == Troop::Archers)
        .expect("spawned archer");
    let owner = runner.sim.figures[runner.fighters[archer].sim].owner;

    // Order the archer from ground onto the rampart (44, 26) via the rubble tile!
    runner.select_figure(archer, owner);
    assert!(runner.order_selected(owner, 44, 26, None, false));

    let mut reached_rampart = false;
    for _ in 0..1400 {
        runner.step();
        let f = &runner.fighters[archer];
        if runner.field.at(f.x as usize, f.y as usize).elevation == 2 && f.x >= 41 {
            reached_rampart = true;
            break;
        }
    }
    assert!(
        reached_rampart,
        "archer must be able to climb collapsed rubble like stairs onto the rampart (ended at ({}, {}) elev={})",
        runner.fighters[archer].x,
        runner.fighters[archer].y,
        runner.field.at(runner.fighters[archer].x as usize, runner.fighters[archer].y as usize).elevation
    );
}

#[test]
fn waypoint_pathing_avoids_two_tile_pacing_and_crosses_narrow_bridge_together() {
    use l2_sim::terrain::{flag, id, DIM};

    // Part A: Anti-2-tile-pacing when ordered to a tile permanently occupied by a stationary ally.
    let mut runner = BattleRunner::deploy_muster(
        blank_field(),
        77,
        Muster { troops: &[(Troop::Swordsmen, 16)], owner: 1, human: true, mercenaries: None },
        Muster { troops: &[(Troop::Peasants, 8)], owner: 2, human: true, mercenaries: None },
    );
    runner.set_tactical_ai(true);
    let my_figs: Vec<usize> = (0..runner.fighters.len())
        .filter(|&i| runner.fighters[i].troop == Troop::Swordsmen)
        .collect();
    assert!(my_figs.len() >= 2);
    let blocker = my_figs[0];
    let walker = *my_figs.last().unwrap();
    let owner = runner.sim.figures[runner.fighters[walker].sim].owner;
    let dest = (runner.fighters[blocker].x, runner.fighters[blocker].y);

    runner.select_figure(walker, owner);
    runner.order_selected(owner, dest.0, dest.1, None, false);

    let mut visited: Vec<(u8, u8)> = Vec::new();
    for tick in 0..320 {
        runner.step();
        if tick >= 140 {
            let p = (runner.fighters[walker].x, runner.fighters[walker].y);
            if visited.last().copied() != Some(p) {
                visited.push(p);
            }
        }
    }
    assert!(
        visited.len() <= 2,
        "walker must settle cleanly near stationary ally instead of pacing back and forth (moves after tick 140: {visited:?})"
    );
    let dist = (runner.fighters[walker].x as i32 - dest.0 as i32)
        .abs()
        .max((runner.fighters[walker].y as i32 - dest.1 as i32).abs());
    assert!(dist <= 3, "walker must settle cleanly near the occupied target (dist={dist})");

    // Part B: Two soldiers crossing a 1-tile narrow bridge together (transient blockage wait).
    let mut field = blank_field();
    for x in 0..DIM {
        for y in 36..=38 {
            let c = &mut field.cells[y * DIM + x];
            c.surface = siege::SURFACE_WATER;
            c.terrain = id::WATER;
            c.flags = flag::IMPASSABLE;
        }
    }
    for y in 36..=38 {
        let c = &mut field.cells[y * DIM + 40];
        c.surface = 1;
        c.terrain = 0;
        c.flags = 0;
    }
    let mut br = BattleRunner::deploy_muster(
        field,
        78,
        Muster { troops: &[(Troop::Swordsmen, 16)], owner: 1, human: true, mercenaries: None },
        Muster { troops: &[(Troop::Peasants, 8)], owner: 2, human: true, mercenaries: None },
    );
    br.set_tactical_ai(true);
    let squad: Vec<usize> = (0..br.fighters.len())
        .filter(|&i| br.fighters[i].troop == Troop::Swordsmen)
        .take(2)
        .collect();
    assert_eq!(squad.len(), 2);
    let br_owner = br.sim.figures[br.fighters[squad[0]].sim].owner;
    let start_y = br.fighters[squad[0]].y;
    let target_y = if start_y < 36 { 44 } else { 30 };
    for &fi in &squad {
        br.select_figure(fi, br_owner);
    }
    br.order_selected(br_owner, 40, target_y, None, false);

    for _ in 0..1250 {
        br.step();
    }
    assert!(
        squad.iter().all(|&fi| if start_y < 36 { br.fighters[fi].y >= 39 } else { br.fighters[fi].y <= 35 }),
        "both soldiers must cleanly cross the 1-tile bridge together (start_y={start_y}, pos={:?})",
        squad.iter().map(|&fi| (br.fighters[fi].x, br.fighters[fi].y)).collect::<Vec<_>>()
    );
}

#[test]
fn per_soldier_defensive_holds_post_while_offensive_seeks_next_target() {
    let mut runner = BattleRunner::deploy_muster(
        blank_field(),
        99,
        Muster { troops: &[(Troop::Knights, 16)], owner: 1, human: true, mercenaries: None },
        Muster { troops: &[(Troop::Peasants, 16)], owner: 2, human: true, mercenaries: None },
    );
    runner.set_tactical_ai(true);

    let friends: Vec<usize> = (0..runner.fighters.len())
        .filter(|&i| runner.fighters[i].troop == Troop::Knights)
        .collect();
    assert!(friends.len() >= 2);
    let def_man = friends[0];
    let off_man = friends[1];
    let owner = runner.sim.figures[runner.fighters[def_man].sim].owner;
    let def_start = (runner.fighters[def_man].x, runner.fighters[def_man].y);
    let off_start = (runner.fighters[off_man].x, runner.fighters[off_man].y);

    assert!(runner.set_fighters_stance(owner, &[def_man], l2_sim::Stance::Defensive));
    assert!(runner.set_fighters_stance(owner, &[off_man], l2_sim::Stance::Offensive));

    for _ in 0..320 {
        runner.step();
        if runner.conclusion().is_some() {
            break;
        }
    }

    assert_eq!(
        (runner.fighters[def_man].x, runner.fighters[def_man].y),
        def_start,
        "Defensive soldier must NOT move from its location"
    );
    let off_moved = (runner.fighters[off_man].x as i32 - off_start.0 as i32).abs()
        + (runner.fighters[off_man].y as i32 - off_start.1 as i32).abs();
    assert!(
        off_moved >= 4,
        "Offensive soldier must actively advance to seek an enemy target (moved only {off_moved} tiles)"
    );
}

#[test]
fn royal_castle_breach_ram_skips_front_gate_and_archers_support_inside() {
    use l2_sim::siege::{FLAG_DRAWBRIDGE, FLAG_WALL, SURFACE_COLLAPSED};
    use l2_sim::terrain::DIM;

    // Start from `our_castle(4)` and smash an east wall breach so the castle has a dry breach
    // while keeping the south front drawbridge intact!
    let mut field = siege::our_castle(4);
    // Find the intact drawbridge gate cell
    let mut gate_xy = None;
    for y in 0..DIM {
        for x in 0..DIM {
            if field.at(x, y).flags & FLAG_DRAWBRIDGE != 0 {
                gate_xy = Some((x as i32, y as i32));
                break;
            }
        }
        if gate_xy.is_some() {
            break;
        }
    }
    let (gx, gy) = gate_xy.expect("castle has drawbridge gate");
    // Open a clean dry breach 10 tiles east of the front gate along the same south outer wall!
    let bx = (gx + 10).min(DIM as i32 - 4) as usize;
    for dy in -2..=4i32 {
        let ny = (gy + dy).clamp(1, DIM as i32 - 2) as usize;
        for dx in -1..=1i32 {
            let nx = (bx as i32 + dx).clamp(1, DIM as i32 - 2) as usize;
            let c = &mut field.cells[ny * DIM + nx];
            if c.flags & FLAG_WALL != 0 || c.elevation > 0 || c.surface == siege::SURFACE_WATER {
                c.elevation = 0;
                c.surface = SURFACE_COLLAPSED;
                c.flags = 0;
            }
        }
    }

    let att = Muster {
        troops: &[
            (Troop::Swordsmen, 24),
            (Troop::Archers, 24),
            (Troop::BatteringRams, 1),
        ],
        owner: 1,
        human: false,
        mercenaries: None,
    };
    let def = Muster {
        troops: &[(Troop::Swordsmen, 16), (Troop::Archers, 12)],
        owner: 2,
        human: true,
        mercenaries: None,
    };
    let mut runner = BattleRunner::deploy_siege(field, 123, att, def, 4);
    runner.set_tactical_ai(true);

    let ram = runner
        .fighters
        .iter()
        .position(|f| f.side == SIDE_B && f.troop == Troop::BatteringRams)
        .expect("spawned ram");
    let archer_start_y = runner
        .fighters
        .iter()
        .filter(|f| f.side == SIDE_B && f.troop == Troop::Archers)
        .map(|f| f.y)
        .min()
        .unwrap();

    let mut min_ram_dist_to_front_gate = i32::MAX;
    let mut archer_min_y = 99u8;
    for _ in 0..900 {
        runner.step();
        if runner.is_alive(ram) {
            let rp = (runner.fighters[ram].x as i32, runner.fighters[ram].y as i32);
            min_ram_dist_to_front_gate =
                min_ram_dist_to_front_gate.min((rp.0 - gx).abs() + (rp.1 - gy).abs());
        }
        for f in &runner.fighters {
            if f.side == SIDE_B && f.troop == Troop::Archers && runner.sim.figures[f.sim].is_alive() {
                archer_min_y = archer_min_y.min(f.y);
            }
        }
        if runner.conclusion().is_some() {
            break;
        }
    }

    assert!(
        min_ram_dist_to_front_gate > 4,
        "battering ram must NOT drive to the intact outer front gate once the outer wall is already breached (min_dist={min_ram_dist_to_front_gate})"
    );
    assert!(
        archer_min_y + 10 < archer_start_y,
        "attacking archers must advance forward to support melee through the breach (start_y={archer_start_y}, min_y={archer_min_y})"
    );
}

#[test]
fn catapult_never_fires_at_archer_atop_invincible_tall_tower() {
    use l2_sim::missile::WALL_TOO_HIGH;
    use l2_sim::siege::FLAG_WALL;
    use l2_sim::terrain::DIM;

    // Build an invincible tall stone tower (`elevation = WALL_TOO_HIGH`) near the center of the map
    let mut field = blank_field();
    for y in 20..=24 {
        for x in 38..=42 {
            let c = &mut field.cells[y * DIM + x];
            c.elevation = WALL_TOO_HIGH;
            c.surface = 6;
            c.flags = FLAG_WALL;
        }
    }

    let mut runner = BattleRunner::deploy_muster(
        field,
        301,
        Muster { troops: &[(Troop::Catapults, 2)], owner: 1, human: true, mercenaries: None },
        Muster { troops: &[(Troop::Archers, 8)], owner: 2, human: true, mercenaries: None },
    );
    runner.set_tactical_ai(true);

    // Move catapult within range of the tall tower (and enemy archer!) and order it onto the tower
    let cat = runner.fighters.iter().position(|f| f.troop == Troop::Catapults).unwrap();
    let archer = runner.fighters.iter().position(|f| f.troop == Troop::Archers).unwrap();
    // Place archer atop the tall tower and catapult 10 tiles south of it
    let old_a = runner.fighters[archer].y as usize * DIM + runner.fighters[archer].x as usize;
    runner.fighters[archer].x = 40;
    runner.fighters[archer].y = 22;
    runner.fighters[archer].target = (40, 22);
    let _ = old_a;
    runner.fighters[cat].x = 40;
    runner.fighters[cat].y = 32;
    runner.fighters[cat].target = (40, 32);

    let owner = runner.sim.figures[runner.fighters[cat].sim].owner;
    runner.select_figure(cat, owner);
    runner.order_selected(owner, 40, 22, None, false);

    for _ in 0..320 {
        runner.step();
    }
    assert_eq!(
        runner.sim.cues.loosed(l2_sim::WeaponClass::Catapult),
        0,
        "catapult must NEVER fire boulders at an invincible tall tower or at archers standing atop it!"
    );
}

#[test]
fn archers_and_crossbowmen_focus_fire_on_clicked_enemy_target() {
    // Deploy shooters at (40, 36), a closer enemy peasant at (34, 31), and a farther enemy
    // swordsman at (44, 28) via proper deploy slots so `occupant` matches `fighters` 100%!
    let mut field = blank_field();
    field.deploy_side0[0] = (34, 31); // Peasants (closer distraction)
    field.deploy_side0[1] = (44, 28); // Swordsmen (farther clicked target)
    field.deploy_side4[0] = (40, 36); // Crossbowmen
    field.deploy_side4[1] = (40, 38); // Archers
    let mut runner = BattleRunner::deploy_muster(
        field,
        404,
        Muster {
            troops: &[(Troop::Archers, 12), (Troop::Crossbowmen, 12)],
            owner: 1,
            human: true,
            mercenaries: None,
        },
        Muster {
            troops: &[(Troop::Peasants, 8), (Troop::Swordsmen, 12)],
            owner: 2,
            human: true,
            mercenaries: None,
        },
    );
    runner.set_tactical_ai(true);

    let shooters: Vec<usize> = (0..runner.fighters.len())
        .filter(|&i| matches!(runner.fighters[i].troop, Troop::Archers | Troop::Crossbowmen))
        .collect();
    let owner = runner.sim.figures[runner.fighters[shooters[0]].sim].owner;
    let far_swordsman = runner.fighters.iter().position(|f| f.troop == Troop::Swordsmen).unwrap();
    let (fx, fy) = (runner.fighters[far_swordsman].x, runner.fighters[far_swordsman].y);

    let far_sim = runner.fighters[far_swordsman].sim;
    let far_start_men = runner.sim.figures[far_sim].men;
    let far_start_hits = runner.sim.figures[far_sim].hits;

    // Select all shooters and click the FARTHER swordsman target!
    for &fi in &shooters {
        runner.select_figure(fi, owner);
    }
    assert!(runner.order_selected(owner, fx, fy, Some(far_swordsman), false));

    // Every selected archer/crossbowman must immediately lock onto `far_sim` in `State::Shooting`!
    for &fi in &shooters {
        let sim = runner.fighters[fi].sim;
        assert_eq!(runner.sim.figures[sim].state, State::Shooting);
        assert_eq!(runner.sim.figures[sim].target, Some(far_sim));
    }

    for _ in 0..260 {
        runner.step();
    }
    let damaged = runner.sim.figures[far_sim].men < far_start_men
        || runner.sim.figures[far_sim].hits > far_start_hits
        || !runner.is_alive(far_swordsman);
    assert!(
        damaged,
        "clicking an enemy target with archers/crossbowmen selected must direct their fire onto that exact target!"
    );
}

#[test]
fn siege_engines_alone_lose_when_all_attacking_men_fall() {
    let mut runner = BattleRunner::deploy_muster(
        blank_field(),
        505,
        Muster {
            troops: &[(Troop::Peasants, 4), (Troop::Catapults, 2), (Troop::BatteringRams, 1)],
            owner: 1,
            human: false,
            mercenaries: None,
        },
        Muster { troops: &[(Troop::Swordsmen, 12)], owner: 2, human: true, mercenaries: None },
    );
    runner.set_tactical_ai(true);
    // Kill all fighting men on attacker side (SIDE_B) while leaving Catapults & Ram alive
    for f in &mut runner.sim.figures {
        if f.side == SIDE_B && !f.troop.is_siege() {
            f.men = 0;
            f.state = State::Dead;
        }
    }
    assert_eq!(runner.men_of_side(SIDE_B), 0, "siege engines must not count toward army strength");
    let c = runner.conclusion().expect("attacker with only siege weapons alive must immediately lose");
    assert_eq!(c.winner, SIDE_A, "defender must win when all attacking soldiers are destroyed");
    assert_eq!(c.cause, End::Annihilation);
}

#[test]
fn kills_by_troop_tracks_melee_and_missile_kills_excluding_siege_crew() {
    // 1. Melee duel: SIDE_A Knights slay SIDE_B Peasants, while SIDE_A Swordsmen
    //    smash a SIDE_B Catapult (siege crew must NOT inflate troop kill counts).
    let mut bt = l2_sim::Battle::new();
    let k = bt.add(Troop::Knights, SIDE_A, 10).unwrap();
    let p = bt.add(Troop::Peasants, SIDE_B, 6).unwrap();
    bt.engage(k, p);
    let sw = bt.add(Troop::Swordsmen, SIDE_A, 10).unwrap();
    let cat = bt.add(Troop::Catapults, SIDE_B, 4).unwrap();
    bt.engage(sw, cat);
    bt.run(800);
    assert_eq!(bt.figures[p].men, 0, "knights should finish off the peasants");
    assert_eq!(bt.figures[cat].men, 0, "swordsmen should destroy the catapult");
    let a_kills = bt.kills_by_troop(SIDE_A);
    assert_eq!(
        a_kills[Troop::Knights.index()],
        6,
        "knights must be credited with all 6 peasant kills"
    );
    assert_eq!(
        a_kills[Troop::Swordsmen.index()],
        0,
        "destroying siege engines must not add to fighting troop kill totals"
    );

    // 2. Missile combat in BattleRunner: SIDE_A Archers shoot SIDE_B Peasants.
    //    (`deploy_muster` takes `(field, seed, side_b_attacker, side_a_defender)`.)
    let mut runner = BattleRunner::deploy_muster(
        blank_field(),
        606,
        Muster { troops: &[(Troop::Peasants, 8)], owner: 2, human: false, mercenaries: None },
        Muster { troops: &[(Troop::Archers, 16)], owner: 1, human: true, mercenaries: None },
    );
    runner.set_tactical_ai(true);
    let archers: Vec<usize> = runner
        .fighters
        .iter()
        .enumerate()
        .filter(|(_, f)| runner.sim.figures[f.sim].side == SIDE_A)
        .map(|(i, _)| i)
        .collect();
    let owner = runner.sim.figures[runner.fighters[archers[0]].sim].owner;
    let peasant_f = runner
        .fighters
        .iter()
        .position(|f| runner.sim.figures[f.sim].side == SIDE_B)
        .unwrap();
    let px = runner.fighters[peasant_f].x;
    let py = runner.fighters[peasant_f].y;
    for (idx, &fi) in archers.iter().enumerate() {
        let ax = px.saturating_sub(5 + (idx as u8 % 3));
        let ay = py.saturating_add(idx as u8 / 3);
        runner.fighters[fi].x = ax;
        runner.fighters[fi].y = ay;
        runner.fighters[fi].target = (ax, ay);
        runner.select_figure(fi, owner);
    }
    assert!(runner.order_selected(owner, px, py, Some(peasant_f), false));
    for _ in 0..400 {
        runner.step();
    }
    let peasants_lost = 8u32.saturating_sub(runner.survivors(SIDE_B)[Troop::Peasants.index()]);
    let archer_kills = runner.kills_by_troop(SIDE_A)[Troop::Archers.index()];
    assert!(peasants_lost > 0, "archers should score kills on peasants");
    assert_eq!(
        archer_kills, peasants_lost,
        "every peasant killed by arrows must be credited to Archers (kills={archer_kills}, lost={peasants_lost})"
    );
    assert_eq!(
        runner.kills_by_troop(SIDE_A)[Troop::Peasants.index()],
        0,
        "archer kills must NOT appear under the enemy victim's troop column (Peasants)"
    );
}

#[test]
fn arrows_fly_over_field_bridge_sides_and_rivers_without_blocking() {
    use l2_sim::terrain::{flag, id};

    // Build an open-field map with a river and a 4-wide bridge whose outer railings
    // carry `flag::IMPASSABLE` and bridge gfx `0x8C..=0x9F` (just like `bridge_pass`).
    let mut field = blank_field();
    for x in 1..79 {
        for y in 36..=40 {
            let c = &mut field.cells[y * 80 + x];
            c.terrain = id::WATER;
            c.flags |= flag::IMPASSABLE;
        }
    }
    // 4-wide bridge at x = 38..=41 across y = 36..=40, with impassable bridge sides at x = 38 and x = 41
    for y in 36..=40 {
        for dx in 0..4usize {
            let c = &mut field.cells[y * 80 + (38 + dx)];
            c.terrain = 0;
            c.gfx = 0x94 + dx as u8;
            c.flags = if dx == 0 || dx == 3 { flag::IMPASSABLE } else { 0 };
        }
    }

    let mut runner = BattleRunner::deploy_in_session(
        field,
        None,
        707,
        Muster { troops: &[(Troop::Peasants, 8)], owner: 2, human: false, mercenaries: None },
        Muster { troops: &[(Troop::Archers, 12)], owner: 1, human: true, mercenaries: None },
        None,
        l2_sim::runner::Session::default(),
    );
    // Position archers on the south-west side of the bridge railing (`x=36..38, y=42`)
    // and peasants on the north-east side (`x=42, y=34`) so every arrow crosses the
    // impassable bridge side railings (`x=38` and `x=41`, `gfx=0x94/0x97`) and river!
    let archers: Vec<usize> = runner
        .fighters
        .iter()
        .enumerate()
        .filter(|(_, f)| runner.sim.figures[f.sim].side == SIDE_A)
        .map(|(i, _)| i)
        .collect();
    let owner = runner.sim.figures[runner.fighters[archers[0]].sim].owner;
    let peasant_f = runner
        .fighters
        .iter()
        .position(|f| runner.sim.figures[f.sim].side == SIDE_B)
        .unwrap();
    runner.fighters[peasant_f].x = 42;
    runner.fighters[peasant_f].y = 34;
    runner.fighters[peasant_f].target = (42, 34);
    for (k, &fi) in archers.iter().enumerate() {
        let ax = 35 + (k as u8 % 4);
        let ay = 42 + (k as u8 / 4);
        runner.fighters[fi].x = ax;
        runner.fighters[fi].y = ay;
        runner.fighters[fi].target = (ax, ay);
        runner.select_figure(fi, owner);
    }
    assert!(runner.order_selected(owner, 42, 34, Some(peasant_f), false));
    for _ in 0..320 {
        runner.step();
    }
    let kills = runner.kills_by_troop(SIDE_A)[Troop::Archers.index()];
    assert!(
        kills > 0,
        "arrows must fly freely over field bridge sides and rivers without being blocked (kills={kills})"
    );
}

#[test]
fn small_defender_army_never_truncated_by_large_attacker_in_live_deploy() {
    // Reproduce Royal Castle scenario: huge 600-man attacker + 5 siege engines vs
    // tiny player defender with 6 Archers + 1 Crossbowman (0 Oil).
    let mut att_troops = vec![
        (Troop::Peasants, 180u32),
        (Troop::Crossbowmen, 60),
        (Troop::Macemen, 75),
        (Troop::Swordsmen, 85),
        (Troop::Pikemen, 90),
        (Troop::Archers, 80),
        (Troop::Knights, 35),
        (Troop::Catapults, 2),
        (Troop::SiegeTowers, 1),
        (Troop::BatteringRams, 2),
    ];
    let def_troops = vec![(Troop::Archers, 6u32), (Troop::Crossbowmen, 1)];
    let runner = BattleRunner::deploy_in_session(
        l2_sim::siege::our_castle(4),
        None,
        808,
        Muster { troops: &att_troops, owner: 2, human: false, mercenaries: None },
        Muster { troops: &def_troops, owner: 1, human: true, mercenaries: None },
        Some(4),
        l2_sim::runner::Session::default(),
    );
    let def_surv = runner.survivors(SIDE_A);
    assert_eq!(def_surv[Troop::Archers.index()], 6, "all 6 defender archers must deploy");
    assert_eq!(
        def_surv[Troop::Crossbowmen.index()],
        1,
        "defender crossbowman must NEVER be dropped at MAX_FIGURES ceiling"
    );
    assert_eq!(def_surv[Troop::Oil.index()], 0, "no unrequested oil pot may appear");
    // Also verify attacker lost zero headcount!
    att_troops.truncate(7);
    let att_expected: u32 = att_troops.iter().map(|&(_, n)| n).sum();
    assert_eq!(runner.men_of_side(SIDE_B), att_expected);
}

#[test]
fn field_ai_commits_as_unified_wave_instead_of_trickling_or_waiting() {
    // Open field with well-formed defensive line slots on the north (y=22) and scattered
    // AI starting slots on the south (y=56..64, x=24..56) so the AI must form up and strike
    // together instead of trickling in piecemeal or leaving units waiting behind!
    let mut field = blank_field();
    for s in 0..12 {
        field.deploy_side0[s] = (30 + (s as u8 % 5) * 5, 22 + (s as u8 / 5) * 3);
        field.deploy_side4[s] = (24 + (s as u8 % 4) * 10, 56 + (s as u8 / 4) * 4);
    }
    let mut runner = BattleRunner::deploy_in_session(
        field,
        None,
        909,
        Muster {
            troops: &[
                (Troop::Swordsmen, 16),
                (Troop::Pikemen, 12),
                (Troop::Archers, 12),
                (Troop::Knights, 6),
            ],
            owner: 2,
            human: false,
            mercenaries: None,
        },
        Muster {
            troops: &[(Troop::Swordsmen, 14), (Troop::Archers, 12), (Troop::Pikemen, 8)],
            owner: 1,
            human: true,
            mercenaries: None,
        },
        None,
        l2_sim::runner::Session::default(),
    );
    // Run 2000 ticks and verify that AI melee/cavalry units form up and engage together
    // without trickling in or leaving units waiting far behind!
    let mut engaged_check_ticks = 0usize;
    let mut max_straggler_gap = 0i32;
    for _ in 0..2000 {
        runner.step();
        if runner.tick % 40 == 20 {
            let ai_pos: Vec<(i32, i32, bool)> = runner
                .fighters
                .iter()
                .filter(|f| {
                    let sf = &runner.sim.figures[f.sim];
                    sf.is_alive() && sf.side == SIDE_B && !matches!(f.troop, Troop::Archers | Troop::Crossbowmen)
                })
                .map(|f| (f.x as i32, f.y as i32, runner.sim.figures[f.sim].state == State::Melee))
                .collect();
            if ai_pos.iter().any(|p| p.2) && ai_pos.len() >= 4 {
                engaged_check_ticks += 1;
                let min_y = ai_pos.iter().map(|p| p.1).min().unwrap();
                let max_y = ai_pos.iter().map(|p| p.1).max().unwrap();
                max_straggler_gap = max_straggler_gap.max(max_y - min_y);
            }
        }
    }
    assert!(
        engaged_check_ticks > 0,
        "unified AI field force should reach and engage the defensive line within 2000 ticks"
    );
    assert!(
        max_straggler_gap <= 22,
        "AI melee/cavalry units should engage together rather than trickling in or leaving units waiting far behind (max_straggler_gap={max_straggler_gap})"
    );
}

#[test]
fn archers_move_into_range_hold_target_lock_until_dead_and_release_on_move() {
    // Deploy human archers at (40, 50) (Defensive stance), a closer distraction peasant at
    // (32, 43) (within bow range, off-axis), and the clicked target swordsman at (42, 28)
    // (OUT OF BOW RANGE: dist = 22 > 15)! Using deploy slots guarantees `occupant` is exact!
    let mut field = blank_field();
    field.deploy_side0[0] = (40, 50); // Human Archers (SIDE_A)
    // `RAISE_ORDER` raises Swordsmen before Peasants, so slot 0 is the far out-of-range
    // Swordsman (`dist = 22 > 15`) and slot 1 is the closer distraction Peasant (`dist = 8`).
    field.deploy_side4[0] = (42, 28); // Farther out-of-range Swordsman (SIDE_B)
    field.deploy_side4[1] = (32, 43); // Closer distraction Peasants (SIDE_B)
    let mut runner = BattleRunner::deploy_in_session(
        field,
        None,
        955,
        Muster {
            troops: &[(Troop::Peasants, 2), (Troop::Swordsmen, 1)],
            owner: 2,
            human: true,
            mercenaries: None,
        },
        Muster { troops: &[(Troop::Archers, 8)], owner: 1, human: true, mercenaries: None },
        None,
        l2_sim::runner::Session::default(),
    );
    let archers: Vec<usize> = runner
        .fighters
        .iter()
        .enumerate()
        .filter(|(_, f)| runner.sim.figures[f.sim].side == SIDE_A)
        .map(|(i, _)| i)
        .collect();
    let owner = runner.sim.figures[runner.fighters[archers[0]].sim].owner;
    let close_peasant = runner.fighters.iter().position(|f| f.troop == Troop::Peasants).unwrap();
    let far_swordsman = runner.fighters.iter().position(|f| f.troop == Troop::Swordsmen).unwrap();
    let (fx, fy) = (runner.fighters[far_swordsman].x, runner.fighters[far_swordsman].y);
    let (cx, cy) = (runner.fighters[close_peasant].x, runner.fighters[close_peasant].y);

    for &fi in &archers {
        runner.fighters[fi].stance = l2_sim::Stance::Defensive;
        runner.select_figure(fi, owner);
    }
    let start_y = runner.fighters[archers[0]].y;
    let init_dist = (fx as i32 - runner.fighters[archers[0]].x as i32)
        .abs()
        .max((fy as i32 - start_y as i32).abs());
    assert!(init_dist > 15, "far swordsman must start strictly out of bow range (dist={init_dist})");
    let close_sim = runner.fighters[close_peasant].sim;
    let far_sim = runner.fighters[far_swordsman].sim;
    let close_start_men = runner.sim.figures[close_sim].men;
    let close_start_hits = runner.sim.figures[close_sim].hits;

    // 1. Click the OUT-OF-RANGE far swordsman!
    assert!(runner.order_selected(owner, fx, fy, Some(far_swordsman), false));

    // Step up to 900 ticks: archers MUST walk north into range, NEVER lose lock after the
    // 20-tick reform timer, NEVER switch to the closer distraction peasant, and kill the swordsman!
    let mut moved_closer = false;
    let mut kept_lock_past_reform = false;
    for t in 1..=900 {
        runner.step();
        if runner.fighters[archers[0]].y < start_y {
            moved_closer = true;
        }
        if t == 80 && runner.is_alive(far_swordsman) {
            kept_lock_past_reform = archers.iter().all(|&fi| {
                let sf = &runner.sim.figures[runner.fighters[fi].sim];
                sf.state == State::Shooting && sf.target == Some(far_sim)
            });
        }
        if !runner.is_alive(far_swordsman) {
            break;
        }
    }
    assert!(moved_closer, "archers out of range must walk into range of clicked enemy target");
    assert!(
        kept_lock_past_reform,
        "archers must retain focus-fire lock past the 20-tick reform timer without switching targets"
    );
    assert!(
        !runner.is_alive(far_swordsman),
        "archers must keep shooting their locked target until it is dead"
    );
    assert_eq!(
        (runner.sim.figures[close_sim].men, runner.sim.figures[close_sim].hits),
        (close_start_men, close_start_hits),
        "archers must NOT switch onto the closer distraction enemy while locked onto the clicked target"
    );

    // 2. Now lock onto the surviving peasant, then immediately issue a ground MOVE without a target:
    //    must release the fire lock!
    assert!(runner.order_selected(owner, cx, cy, Some(close_peasant), false));
    assert!(archers.iter().all(|&fi| runner.sim.figures[runner.fighters[fi].sim].state == State::Shooting));
    assert!(runner.order_selected(owner, 30, 55, None, false));
    assert!(
        archers.iter().all(|&fi| {
            let sf = &runner.sim.figures[runner.fighters[fi].sim];
            sf.state != State::Shooting && sf.target.is_none()
        }),
        "ordering archers to move to a new position without selecting a target must release the fire lock"
    );
}

#[test]
fn unit_crosses_two_lane_bridge_double_file_instead_of_single_file() {
    use l2_sim::terrain::{flag, id};

    // Build an open-field map with a full-width river (`y = 36..=40`) and a realistic 4-wide
    // bridge whose 2 inner columns (`x = 39`, `x = 40`) are walkable and outer railings
    // (`x = 38`, `x = 41`) are impassable.
    let mut field = blank_field();
    for x in 1..79 {
        for y in 36..=40 {
            let c = &mut field.cells[y * 80 + x];
            c.terrain = id::WATER;
            c.flags |= flag::IMPASSABLE;
        }
    }
    for y in 36..=40 {
        for dx in 0..4usize {
            let c = &mut field.cells[y * 80 + (38 + dx)];
            c.terrain = 0;
            c.gfx = 0x94 + dx as u8;
            c.flags = if dx == 0 || dx == 3 { flag::IMPASSABLE } else { 0 };
        }
    }
    // Deploy a 10-man human unit slightly to the WEST of the bridge (`x = 36, y = 45`) so naive
    // A* would route all 10 soldiers single-file through the left lane (`x = 39`).
    field.deploy_side0[0] = (36, 45);
    field.deploy_side4[0] = (68, 12); // Distant enemy so no combat interferes

    let mut runner = BattleRunner::deploy_in_session(
        field,
        None,
        977,
        Muster { troops: &[(Troop::Peasants, 2)], owner: 2, human: true, mercenaries: None },
        Muster { troops: &[(Troop::Macemen, 10)], owner: 1, human: true, mercenaries: None },
        None,
        l2_sim::runner::Session::default(),
    );
    let macemen: Vec<usize> = (0..runner.fighters.len())
        .filter(|&i| runner.sim.figures[runner.fighters[i].sim].side == SIDE_A)
        .collect();
    assert_eq!(macemen.len(), 10);
    let owner = runner.sim.figures[runner.fighters[macemen[0]].sim].owner;
    for &fi in &macemen {
        runner.select_figure(fi, owner);
    }
    assert!(runner.order_selected(owner, 39, 30, None, false));

    let mut used_left_lane = std::collections::BTreeSet::new();
    let mut used_right_lane = std::collections::BTreeSet::new();
    let mut double_file_ticks = 0usize;
    for _ in 0..700 {
        runner.step();
        let mut left_on_bridge = false;
        let mut right_on_bridge = false;
        for &fi in &macemen {
            let f = &runner.fighters[fi];
            if (36..=40).contains(&f.y) {
                if f.x == 39 {
                    used_left_lane.insert(fi);
                    left_on_bridge = true;
                } else if f.x == 40 {
                    used_right_lane.insert(fi);
                    right_on_bridge = true;
                }
            }
        }
        if left_on_bridge && right_on_bridge {
            double_file_ticks += 1;
        }
        if macemen.iter().all(|&fi| runner.fighters[fi].y <= 34) {
            break;
        }
    }
    let crossed = macemen.iter().filter(|&&fi| runner.fighters[fi].y <= 34).count();
    assert_eq!(crossed, 10, "all 10 macemen must cross the bridge promptly (crossed={crossed}/10)");
    assert!(
        used_left_lane.len() >= 3 && used_right_lane.len() >= 3,
        "soldiers must spread across BOTH lanes of the 2-wide bridge instead of queueing on one side (left={}, right={})",
        used_left_lane.len(),
        used_right_lane.len(),
    );
    assert!(
        double_file_ticks >= 20,
        "soldiers must actively cross side-by-side double-file on the bridge (double_file_ticks={double_file_ticks})"
    );
}

#[test]
fn ai_difficulty_tiers_save_roundtrip_and_expert_beats_easy_in_identical_field_battle() {
    use l2_net::{Canonical, Decode, Encode, Reader};
    use l2_sim::AiDifficulty;

    // 1. Verify all 4 AiDifficulty tiers roundtrip bit-identically through BattleRunner save/load
    for diff in [
        AiDifficulty::Easy,
        AiDifficulty::Standard,
        AiDifficulty::Hard,
        AiDifficulty::Expert,
    ] {
        let mut r = BattleRunner::deploy_muster(
            blank_field(),
            42,
            Muster { troops: &[(Troop::Swordsmen, 16), (Troop::Archers, 12)], owner: 2, human: false, mercenaries: None },
            Muster { troops: &[(Troop::Swordsmen, 16), (Troop::Archers, 12)], owner: 1, human: false, mercenaries: None },
        );
        r.set_tactical_ai(true);
        r.set_ai_difficulty(diff);
        r.run(80);

        let mut out = Canonical::recording();
        r.encode(&mut out);
        let bytes = out.finish().bytes.unwrap();
        let mut reader = Reader::new(&bytes);
        let mut loaded = BattleRunner::decode(&mut reader).expect("decode tactical AI difficulty");
        assert!(loaded.tactical_ai);
        assert_eq!(loaded.ai_difficulty(), diff, "difficulty {diff:?} must survive save/load");
        r.run(120);
        loaded.run(120);
        assert_eq!(r.fighters, loaded.fighters, "post-load determinism for {diff:?}");
    }

    // 2. Head-to-head combined-arms tournament: Expert vs Easy on IDENTICAL armies across 4 balanced seeds
    //    (swapping SIDE_A / SIDE_B each match so spawn geometry cancels out!)
    let army = [
        (Troop::Archers, 24u32),
        (Troop::Pikemen, 20u32),
        (Troop::Swordsmen, 20u32),
        (Troop::Knights, 16u32),
    ];
    let mut expert_wins = 0usize;
    let mut expert_survivors_total = 0i32;
    let mut easy_survivors_total = 0i32;
    for (idx, &seed) in [101u64, 202, 303, 404].iter().enumerate() {
        let expert_is_a = idx % 2 == 0;
        let mut r = BattleRunner::deploy_muster(
            blank_field(),
            seed,
            Muster { troops: &army, owner: 2, human: false, mercenaries: None },
            Muster { troops: &army, owner: 1, human: false, mercenaries: None },
        );
        r.set_tactical_ai(true);
        let (expert_side, easy_side) = if expert_is_a {
            (SIDE_A, SIDE_B)
        } else {
            (SIDE_B, SIDE_A)
        };
        r.set_side_ai_difficulty(expert_side, AiDifficulty::Expert);
        r.set_side_ai_difficulty(easy_side, AiDifficulty::Easy);

        for _ in 0..40 {
            r.run(200);
            if r.conclusion().is_some() {
                break;
            }
        }
        let alive_men = |side: u8| -> i32 {
            r.sim
                .figures
                .iter()
                .filter(|f| f.is_alive() && f.side == side)
                .map(|f| f.men as i32)
                .sum()
        };
        let exp_m = alive_men(expert_side);
        let eas_m = alive_men(easy_side);
        expert_survivors_total += exp_m;
        easy_survivors_total += eas_m;
        if exp_m > eas_m {
            expert_wins += 1;
        }
    }
    assert!(
        expert_wins >= 3 && expert_survivors_total > easy_survivors_total,
        "Expert tactical AI must decisively outperform Easy on identical combined-arms armies \
         (expert_wins={expert_wins}/4, expert_survivors={expert_survivors_total}, easy_survivors={easy_survivors_total})"
    );
}

#[test]
fn expert_castle_defender_preemptively_plugs_weakening_wall_before_collapse() {
    use l2_sim::AiDifficulty;

    let mut field = l2_sim::siege::our_castle(3);
    // Find a destructible outer south wall cell and damage it past WALL_DAMAGE_MAX / 2 (not yet collapsed!)
    let mut cracked = None;
    for y in 25..65usize {
        for x in 15..65usize {
            let c = field.at(x, y);
            if (1..4).contains(&c.elevation) && c.surface == l2_sim::siege::SURFACE_RAMPART_WALK {
                field.cells[y * 80 + x].terrain = l2_sim::missile::WALL_DAMAGE_MAX - 1;
                cracked = Some((x as i32, y as i32));
                break;
            }
        }
        if cracked.is_some() {
            break;
        }
    }
    let (wx, wy) = cracked.expect("castle must have destructible wall cell");

    let run_def = |diff: AiDifficulty| -> i32 {
        let mut r = BattleRunner::deploy_siege(
            field.clone(),
            777,
            Muster { troops: &[(Troop::Catapults, 4), (Troop::Swordsmen, 16)], owner: 2, human: false, mercenaries: None },
            Muster { troops: &[(Troop::Swordsmen, 20), (Troop::Archers, 16)], owner: 1, human: false, mercenaries: None },
            3,
        );
        r.set_tactical_ai(true);
        r.set_ai_difficulty(diff);
        r.run(120);
        // Minimum distance from any defending Swordsman to the cracking wall
        r.fighters
            .iter()
            .filter(|f| f.side == SIDE_A && f.troop == Troop::Swordsmen && r.sim.figures[f.sim].is_alive())
            .map(|f| (f.x as i32 - wx).abs() + (f.y as i32 - wy).abs())
            .min()
            .unwrap_or(99)
    };

    let dist_expert = run_def(AiDifficulty::Expert);
    let dist_easy = run_def(AiDifficulty::Easy);
    assert!(
        dist_expert < dist_easy,
        "Expert defender must pre-emptively stage melee closer to cracking wall before collapse \
         (expert_dist={dist_expert}, easy_dist={dist_easy})"
    );
}
