//! `BattleMan_StateMelee` (`0x004831D8`) and `BattleMan_StateChase` (`0x00483E55`):
//! the duel's survivor pursues, and the pursuit ends with its target.

use crate::battle::Battle;
use crate::figure::{Role, State, SIDE_A, SIDE_B};
use crate::runner::*;
use crate::melee;
use crate::Troop;

fn duel() -> Battle {
    let mut bt = Battle::new();
    bt.add(Troop::Macemen, SIDE_A, 1).unwrap();
    bt.add(Troop::Peasants, SIDE_B, 1).unwrap();
    bt.engage(0, 1);
    bt
}

/// Melee_Tick 0x00494908 (00490000.c:1817-1825) tests and kills only the man whose tick it is;
/// the survivor reaches state 8 on his own tick (0x004831D8 :1390).
/// Ablation: `other.take_hits_from(heavy, idx)` for the heavy blow in `melee.rs` fails this.
#[test]
fn a_duel_is_lost_on_the_loser_s_own_tick() {
    let mut bt = duel();
    bt.figures[1].hits = bt.figures[1].hits_per_casualty - 1;
    bt.figures[0].recovery_counter = 50;
    melee::tick(&mut bt.figures, 0);
    assert!(bt.figures[1].is_alive(), "the heavy blow waits for the peasant's own tick");
    melee::tick(&mut bt.figures, 1);
    assert_eq!(bt.figures[1].state, State::Dead);
    assert_eq!(bt.figures[0].state, State::Melee, "not written inside the victim's tick");
    melee::tick(&mut bt.figures, 0);
    assert_eq!(bt.figures[0].state, State::Chasing);
}

/// 00490000.c:1795-1799 has no else: a man's own tick does not step his recovery down.
/// Ablation: restoring `else { me.recovery_counter -= 1 }` in `melee.rs` fails this.
#[test]
fn only_the_attacker_wears_down_recovery() {
    let mut bt = duel();
    bt.figures[1].recovery_counter = 5;
    melee::tick(&mut bt.figures, 1);
    assert_eq!(bt.figures[1].recovery_counter, 5);
}

/// `00480000.c:1387-1401`: opponent dead → `state = 8`.
/// Ablation: `melee.rs`'s prologue `State::Chasing` back to `State::Idle` fails this.
#[test]
fn the_survivor_of_a_duel_goes_on_to_pursue() {
    let mut bt = Battle::new();
    bt.add(Troop::Knights, SIDE_A, 1).unwrap();
    bt.add(Troop::Peasants, SIDE_B, 1).unwrap();
    bt.engage(0, 1);
    bt.run(2000);
    let (dead, alive) = if bt.figures[0].is_alive() { (1, 0) } else { (0, 1) };
    assert_eq!(bt.figures[dead].state, State::Dead);
    assert_eq!(bt.figures[alive].state, State::Chasing, "state 8, not 5");
}

/// `00480000.c:1668-1673`: `if (target.state == 2) target = 0; if (target == 0)
/// {Anim_Stand(); state = 5;}` — a dead target is not re-chosen.
/// Ablation: re-choosing on a dead target (the old `!alive` arm) fails this.
#[test]
fn a_chase_ends_when_its_target_dies() {
    let mut r = BattleRunner::deploy(blank_field(), &[(Troop::Swordsmen, 1)], &[(Troop::Pikemen, 2)]);
    let me = (0..r.fighters.len()).find(|&i| r.fighters[i].troop == Troop::Swordsmen).unwrap();
    let foes: Vec<usize> =
        (0..r.fighters.len()).filter(|&i| r.fighters[i].troop == Troop::Pikemen).collect();
    let (sim, dead) = (r.fighters[me].sim, r.fighters[foes[0]].sim);
    r.sim.figures[dead].state = State::Dead;
    r.sim.figures[sim].state = State::Chasing;
    r.sim.figures[sim].target = Some(dead);
    r.retarget(me);
    assert_eq!(r.sim.figures[sim].state, State::Idle);
    assert_eq!(r.sim.figures[sim].target, None);
}

/// `BattleUnit_JoinMelee` (`0x0048F079`, `00480000.c:6340`): `withdrawing = 0`.
/// Ablation: delete that line in `combat/melee.rs`.
#[test]
fn contact_calls_off_a_withdrawal() {
    let mut r = BattleRunner::deploy(blank_field(), &[(Troop::Swordsmen, 1)], &[(Troop::Pikemen, 1)]);
    let i = (0..r.fighters.len()).find(|&i| r.fighters[i].troop == Troop::Pikemen).unwrap();
    let unit = r.unit_of(i);
    r.units.get_mut(unit).human = false;
    r.units.get_mut(unit).withdrawing = true;
    r.join_melee(unit);
    assert!(!r.units.get(unit).withdrawing);
}

fn chase(r: &mut BattleRunner, troop: Troop) -> (usize, usize) {
    let me = (0..r.fighters.len()).find(|&i| r.fighters[i].troop == troop).unwrap();
    let sim = r.fighters[me].sim;
    r.sim.figures[sim].state = State::Chasing;
    (me, sim)
}

/// 00480000.c:1658 `if (6 < troopType) state = 0xb;`. Ablation: drop the is_siege arm.
#[test]
fn a_siege_engine_does_not_chase() {
    let mut r = BattleRunner::deploy(blank_field(), &[(Troop::Catapults, 1)], &[(Troop::Pikemen, 1)]);
    let (me, sim) = chase(&mut r, Troop::Catapults);
    r.retarget(me);
    assert_ne!(r.sim.figures[sim].state, State::Chasing);
}

/// 00480000.c:1661 `target.owner == 0` re-chooses. Ablation: test `target.is_none()` only.
#[test]
fn an_ownerless_target_is_chosen_again() {
    let mut r = BattleRunner::deploy(blank_field(), &[(Troop::Swordsmen, 1)], &[(Troop::Pikemen, 2)]);
    let (me, sim) = chase(&mut r, Troop::Swordsmen);
    let foes: Vec<usize> =
        (0..r.fighters.len()).filter(|&i| r.fighters[i].troop == Troop::Pikemen).map(|i| r.fighters[i].sim).collect();
    r.sim.figures[foes[0]].owner = 0;
    r.sim.figures[sim].target = Some(foes[0]);
    assert!(!r.retarget(me));
    assert_eq!(r.sim.figures[sim].target, Some(foes[1]));
}

/// 00480000.c:1667-1669: state 5 writes no tgX/tgY. Ablation: rewrite the target to own cell.
#[test]
fn a_dropped_chase_keeps_its_point() {
    let mut r = BattleRunner::deploy(blank_field(), &[(Troop::Swordsmen, 1)], &[(Troop::Pikemen, 1)]);
    let (me, sim) = chase(&mut r, Troop::Swordsmen);
    let foe = (0..r.fighters.len()).find(|&i| r.fighters[i].troop == Troop::Pikemen).unwrap();
    r.sim.figures[r.fighters[foe].sim].state = State::Dead;
    r.sim.figures[sim].target = Some(r.fighters[foe].sim);
    r.fighters[me].target = (40, 40);
    assert!(r.retarget(me), "state 5 returns");
    assert_eq!(r.fighters[me].target, (40, 40));
}

/// Formation_SendFigure 0x00489B8D (00480000.c:3884-3887) has no state-4 guard.
/// Ablation: `if state == State::Melee { return; }` in send_figure fails this.
#[test]
fn an_order_reaches_a_man_in_melee() {
    let mut r = BattleRunner::deploy(blank_field(), &[(Troop::Swordsmen, 1)], &[(Troop::Pikemen, 1)]);
    let me = (0..r.fighters.len()).find(|&i| r.fighters[i].troop == Troop::Swordsmen).unwrap();
    let sim = r.fighters[me].sim;
    r.sim.figures[sim].state = State::Melee;
    let unit = r.unit_of(me);
    r.send_figure(unit, me, 10, 10, false);
    assert_eq!(r.sim.figures[sim].state, State::Idle);
    assert_eq!(r.fighters[me].target, (10, 10));
}

/// BattleMan_StateMelee 0x004831D8 (00480000.c:1395) runs Melee_Tick in the man's own step.
/// Ablation: dropping `self.sim.duel(sim)` from step_one fails this.
#[test]
fn a_man_dies_in_melee_on_his_own_step() {
    let mut r = BattleRunner::deploy(blank_field(), &[(Troop::Swordsmen, 1)], &[(Troop::Pikemen, 1)]);
    let find = |r: &BattleRunner, t| (0..r.fighters.len()).find(|&i| r.fighters[i].troop == t).unwrap();
    let (me, foe) = (find(&r, Troop::Pikemen), find(&r, Troop::Swordsmen));
    let (sim, fsim) = (r.fighters[me].sim, r.fighters[foe].sim);
    r.sim.engage(fsim, sim);
    let f = &mut r.sim.figures[sim];
    f.men = 1;
    f.hits = f.hits_per_casualty - 1;
    f.recovery_counter = 0;
    r.step_one(me);
    assert_eq!(r.sim.figures[sim].state, State::Dead);
}

/// 00490000.c:1834-1842: the exchange ends with a swap only when other.opponent == cur.
/// Ablation: the old unconditional swap in `melee.rs` fails this.
#[test]
fn a_third_man_s_exchange_resets_without_a_swap() {
    let mut bt = duel();
    bt.add(Troop::Swordsmen, SIDE_A, 1).unwrap();
    let c = &mut bt.figures[2];
    c.state = State::Melee;
    c.opponent = Some(1);
    c.role = Role::Attacking;
    c.exchange = 1;
    melee::tick(&mut bt.figures, 2);
    assert_eq!(bt.figures[2].role, Role::Attacking);
    assert_eq!(bt.figures[2].exchange, bt.figures[2].stats().exchange as i32);
    assert_eq!(bt.figures[1].role, Role::Defending);
}

/// 00490000.c:1791: `if (scan == cur && other.role == 1) cur.role = 2`.
/// Ablation: removing the demotion in `melee.rs` fails this.
#[test]
fn of_two_attackers_the_one_whose_tick_it_is_gives_way() {
    let mut bt = duel();
    bt.figures[1].role = Role::Attacking;
    bt.figures[0].recovery_counter = 5;
    melee::tick(&mut bt.figures, 1);
    assert_eq!(bt.figures[1].role, Role::Defending);
    assert_eq!(bt.figures[0].recovery_counter, 5, "a defender does not wear the other down");
}

fn place(r: &mut BattleRunner, idx: usize, x: u8, y: u8) {
    let old = r.fighters[idx].y as usize * DIM + r.fighters[idx].x as usize;
    if r.occupant[old] == Some(idx as u16) {
        r.occupant[old] = None;
    }
    let f = &mut r.fighters[idx];
    f.x = x;
    f.y = y;
    f.target = (x, y);
    f.path.clear();
    f.progress = Progress::default();
    r.occupant[y as usize * DIM + x as usize] = Some(idx as u16);
}

#[test]
fn flanking_an_engaged_enemy_keeps_both_allies_fighting() {
    let mut r = BattleRunner::deploy_armies(
        blank_field(),
        DEFAULT_SEED,
        Army { troops: &[(Troop::Swordsmen, 16)], owner: 2, human: true },
        Army { troops: &[(Troop::Knights, 16)], owner: 1, human: true },
    );
    let allies: Vec<usize> = (0..r.fighters.len()).filter(|&i| r.fighters[i].side == SIDE_A).collect();
    let enemy = (0..r.fighters.len()).find(|&i| r.fighters[i].side == SIDE_B).unwrap();
    let (a, b) = (allies[0], allies[1]);
    place(&mut r, enemy, 20, 20);
    place(&mut r, a, 21, 20);
    place(&mut r, b, 20, 21);

    let (asim, bsim, esim) = (r.fighters[a].sim, r.fighters[b].sim, r.fighters[enemy].sim);
    r.sim.engage(esim, asim);
    assert_eq!(r.sim.figures[asim].role, Role::Defending);
    assert_eq!(r.sim.figures[esim].opponent, Some(asim));

    // Flanker B steps adjacent to E: must join as Attacking without stealing E's mutual duel from A.
    r.step_one(b);
    assert_eq!(r.sim.figures[bsim].state, State::Melee);
    assert_eq!(r.sim.figures[bsim].opponent, Some(esim));
    assert_eq!(r.sim.figures[bsim].role, Role::Attacking);
    assert_eq!(
        r.sim.figures[esim].opponent,
        Some(asim),
        "flanker must not steal the duel and strand A in Defending"
    );

    // Over subsequent ticks, A swaps into Attacking normally and B stays Attacking.
    let mut a_attacked = false;
    for _ in 0..80 {
        r.step_one(enemy);
        r.step_one(a);
        r.step_one(b);
        if r.sim.figures[asim].role == Role::Attacking {
            a_attacked = true;
        }
        if r.sim.figures[bsim].state == State::Melee {
            assert_eq!(r.sim.figures[bsim].role, Role::Attacking);
        }
    }
    assert!(a_attacked, "first defender A must swap back to Attacking during 2v1 melee");
}

#[test]
fn delayed_soldier_immediately_fights_adjacent_enemy() {
    let mut r = BattleRunner::deploy_armies(
        blank_field(),
        DEFAULT_SEED,
        Army { troops: &[(Troop::Swordsmen, 1)], owner: 2, human: true },
        Army { troops: &[(Troop::Pikemen, 1)], owner: 1, human: true },
    );
    let a = (0..r.fighters.len()).find(|&i| r.fighters[i].side == SIDE_A).unwrap();
    let e = (0..r.fighters.len()).find(|&i| r.fighters[i].side == SIDE_B).unwrap();
    place(&mut r, e, 20, 20);
    place(&mut r, a, 21, 20);
    r.fighters[a].delay = 50;

    r.step_one(a);
    assert_eq!(r.fighters[a].delay, 0, "adjacent enemy must cancel bump/path delay");
    assert_eq!(r.sim.figures[r.fighters[a].sim].state, State::Melee);
    assert_eq!(r.sim.figures[r.fighters[a].sim].opponent, Some(r.fighters[e].sim));
}

#[test]
fn idle_melee_neighbor_flanks_enemy_attacking_adjacent_comrade() {
    let mut r = BattleRunner::deploy_armies(
        blank_field(),
        DEFAULT_SEED,
        Army { troops: &[(Troop::Swordsmen, 16)], owner: 2, human: true },
        Army { troops: &[(Troop::Knights, 16)], owner: 1, human: true },
    );
    let allies: Vec<usize> = (0..r.fighters.len()).filter(|&i| r.fighters[i].side == SIDE_A).collect();
    let enemy = (0..r.fighters.len()).find(|&i| r.fighters[i].side == SIDE_B).unwrap();
    let (a, b) = (allies[0], allies[1]);
    place(&mut r, enemy, 20, 20);
    place(&mut r, a, 21, 20);
    place(&mut r, b, 22, 20);
    // Keep any extra deployed figures well out of the way.
    for (k, &idx) in allies.iter().skip(2).enumerate() {
        place(&mut r, idx, 60 + k as u8, 60);
    }

    let (asim, bsim, esim) = (r.fighters[a].sim, r.fighters[b].sim, r.fighters[enemy].sim);
    r.sim.engage(esim, asim);

    let mut saw_chasing = false;
    for _ in 0..80 {
        r.step_one(enemy);
        r.step_one(a);
        r.step_one(b);
        if r.sim.figures[bsim].state == State::Chasing {
            saw_chasing = true;
        }
        if r.sim.figures[bsim].state == State::Melee {
            break;
        }
    }
    assert!(!saw_chasing, "flank assist must not dissolve the player unit into Chasing");
    assert!(r.is_alive(a), "comrade A should still be alive when B flanks in");
    assert_eq!(r.sim.figures[bsim].state, State::Melee, "neighbor B should step in and attack E");
    assert_eq!(r.sim.figures[bsim].opponent, Some(esim));
}

#[test]
fn passive_hold_unit_and_archers_do_not_auto_flank_from_two_cells() {
    // Hold-ordered melee soldier does not auto-flank from 2 cells away.
    let mut r = BattleRunner::deploy_armies(
        blank_field(),
        DEFAULT_SEED,
        Army { troops: &[(Troop::Swordsmen, 16)], owner: 2, human: true },
        Army { troops: &[(Troop::Knights, 16)], owner: 1, human: true },
    );
    r.settle();
    let allies: Vec<usize> = (0..r.fighters.len()).filter(|&i| r.fighters[i].side == SIDE_A).collect();
    let enemy = (0..r.fighters.len()).find(|&i| r.fighters[i].side == SIDE_B).unwrap();
    let (a, b) = (allies[0], allies[1]);
    place(&mut r, enemy, 20, 20);
    place(&mut r, a, 21, 20);
    place(&mut r, b, 22, 20);
    r.settle();
    let u = r.unit_of(b);
    let owner = r.sim.figures[r.fighters[b].sim].owner;
    assert!(r.command(owner, &[u as u8], Verb::Hold, (22, 20), None, false).is_some());
    r.sim.engage(r.fighters[enemy].sim, r.fighters[a].sim);
    assert_eq!(r.nearby_ally_flank_cell(b), None, "Verb::Hold must suppress auto-flank");

    // Archer standing 2 cells away behind a friendly swordsman does not rush into melee.
    let mut r2 = BattleRunner::deploy_armies(
        blank_field(),
        DEFAULT_SEED,
        Army { troops: &[(Troop::Swordsmen, 1), (Troop::Archers, 1)], owner: 2, human: true },
        Army { troops: &[(Troop::Knights, 1)], owner: 1, human: true },
    );
    let sword = (0..r2.fighters.len()).find(|&i| r2.fighters[i].troop == Troop::Swordsmen).unwrap();
    let archer = (0..r2.fighters.len()).find(|&i| r2.fighters[i].troop == Troop::Archers).unwrap();
    let foe = (0..r2.fighters.len()).find(|&i| r2.fighters[i].troop == Troop::Knights).unwrap();
    place(&mut r2, foe, 20, 20);
    place(&mut r2, sword, 21, 20);
    place(&mut r2, archer, 22, 20);
    r2.sim.engage(r2.fighters[foe].sim, r2.fighters[sword].sim);
    assert_eq!(r2.nearby_ally_flank_cell(archer), None, "archers must not charge in from 2 cells");
}
