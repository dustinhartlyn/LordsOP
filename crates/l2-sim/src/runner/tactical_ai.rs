//! Adaptive Tactical Commander AI for sieges and field battles.
//!
//! Replaces the sluggish 1996 script-counter AI (`THINK_INTERVAL = 200`, corner
//! idling, single-digger bottlenecks, passive garrison slots) with a fast
//! (40-tick), army-coordinated, 100% deterministic tactical commander that:
//!
//! - **Siege Assault:** Evaluates castle defenses, picks the weakest assault
//!   axis (and pivots flanks if the player stacks oil & archers to stall the
//!   primary lane), coordinates **parallel multi-unit moat digging** across a
//!   wide crossing, advances trebuchets immediately into range of destructible
//!   walls (`0 < elevation < 4`), protects diggers & engines against player
//!   sallies, focus-fires boiling oil and wall archers, and exploits breaches
//!   decisively to storm the Keep.
//! - **Castle Defense:** Dynamically shifts ALL garrison archers/crossbowmen
//!   (including previously idle wall slots) along ramparts overlooking the
//!   player's active attack vector, prioritizes shooting moat diggers and siege
//!   engines, reacts rapidly with boiling oil, plugs collapsed walls and broken
//!   gates immediately, and launches opportunistic counter-sallies against
//!   unguarded siege engines.
//! - **Field Battles:** Executes combined-arms counter-play — Pikemen screen
//!   against enemy Knights, Knights flank around pikes into exposed enemy
//!   archers, Archers focus-fire priority threats and kite closing melee, and
//!   heavy infantry advance as a cohesive battle line reacting live to player
//!   flanks and charges.

use super::*;
use crate::siege::{
    FLAG_DRAWBRIDGE, FLAG_KEEP, FLAG_WALL, SURFACE_BAILEY, SURFACE_COLLAPSED, SURFACE_DRAWBRIDGE,
    SURFACE_KEEP, SURFACE_RAMPART_WALK, SURFACE_WALL, SURFACE_WATER,
};

/// Four-tier tactical & strategic AI difficulty setting, matching the game's
/// `SetupOptions` difficulty dropdown (`0 = Easy`, `1 = Standard`, `2 = Hard`, `3 = Expert`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
#[repr(u8)]
pub enum AiDifficulty {
    Easy = 0,
    #[default]
    Standard = 1,
    Hard = 2,
    Expert = 3,
}

impl AiDifficulty {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => AiDifficulty::Easy,
            1 => AiDifficulty::Standard,
            2 => AiDifficulty::Hard,
            _ => AiDifficulty::Expert,
        }
    }

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn label(self) -> &'static str {
        match self {
            AiDifficulty::Easy => "Easy",
            AiDifficulty::Standard => "Standard",
            AiDifficulty::Hard => "Hard",
            AiDifficulty::Expert => "Expert",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            AiDifficulty::Easy => AiDifficulty::Standard,
            AiDifficulty::Standard => AiDifficulty::Hard,
            AiDifficulty::Hard => AiDifficulty::Expert,
            AiDifficulty::Expert => AiDifficulty::Easy,
        }
    }

    /// Army-wide tactical evaluation cadence in simulation ticks (62.5 FPS).
    pub const fn cadence(self) -> u32 {
        match self {
            AiDifficulty::Easy => 110,
            AiDifficulty::Standard => 40,
            AiDifficulty::Hard => 28,
            AiDifficulty::Expert => 16,
        }
    }

    /// Opening order tick near battle start.
    const fn opening_tick(self) -> u32 {
        match self {
            AiDifficulty::Easy => 30,
            AiDifficulty::Standard | AiDifficulty::Hard | AiDifficulty::Expert => 10,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Ranged,
    AntiCav,
    HeavyMelee,
    Peasant,
    Cavalry,
    Catapult,
    Ram,
    Tower,
    Oil,
}

#[derive(Debug, Clone, Copy)]
struct UnitInfo {
    id: usize,
    side: Side,
    role: Role,
    troop: Troop,
    x: i32,
    y: i32,
    figures: u8,
    in_melee: bool,
    digging: bool,
    target: (i16, i16),
}

impl BattleRunner {
    /// Enable or disable the Adaptive Tactical Commander for non-human sides.
    pub fn set_tactical_ai(&mut self, enabled: bool) {
        self.tactical_ai = enabled;
    }

    /// Set the tactical AI difficulty tier (`Easy`, `Standard`, `Hard`, `Expert`).
    pub fn set_ai_difficulty(&mut self, difficulty: AiDifficulty) {
        self.ai_difficulty = difficulty;
    }

    /// Return the active tactical AI difficulty tier.
    pub fn ai_difficulty(&self) -> AiDifficulty {
        self.ai_difficulty
    }

    /// Override tactical AI difficulty for one specific side (`SIDE_A` or `SIDE_B`),
    /// useful for head-to-head AI-vs-AI difficulty benchmarks.
    pub fn set_side_ai_difficulty(&mut self, side: Side, difficulty: AiDifficulty) {
        let idx = if side == SIDE_A { 0 } else { 1 };
        self.side_ai_difficulty[idx] = Some(difficulty);
    }

    /// Effective difficulty tier for a given side.
    pub fn ai_difficulty_for(&self, side: Side) -> AiDifficulty {
        let idx = if side == SIDE_A { 0 } else { 1 };
        self.side_ai_difficulty[idx].unwrap_or(self.ai_difficulty)
    }

    /// Returns whether the given side is AI-controlled (has live non-human units).
    pub(crate) fn side_is_ai(&self, side: Side) -> bool {
        (1..=MAX_UNITS).any(|u| {
            let unit = self.units.get(u);
            unit.is_live() && unit.side == side && !unit.human
        })
    }

    /// Run one deterministic tick of the Adaptive Tactical Commander.
    pub(crate) fn tactical_ai_step(&mut self) {
        if !self.tactical_ai {
            return;
        }
        for side in [SIDE_A, SIDE_B] {
            if !self.side_is_ai(side) {
                continue;
            }
            let diff = self.ai_difficulty_for(side);
            let cadence = diff.cadence();
            let opening = diff.opening_tick();
            if self.tick != opening && (self.tick == 0 || self.tick % cadence != 0) {
                continue;
            }
            if self.siege.is_siege {
                if side == SIDE_B {
                    self.tactical_siege_attack(side, diff);
                } else {
                    self.tactical_siege_defend(side, diff);
                }
            } else {
                self.tactical_field_battle(side, diff);
            }
        }
    }

    fn classify_unit(&self, u: usize) -> Option<UnitInfo> {
        let unit = self.units.get(u);
        if !unit.is_live() {
            return None;
        }
        let mut counts = [0u16; 11];
        let mut digging = false;
        let mut sum_x = 0i32;
        let mut sum_y = 0i32;
        let mut live_n = 0i32;
        let first = unit.first as usize;
        let last = (unit.last as usize).min(self.fighters.len().saturating_sub(1));
        for fi in first..=last {
            let f = &self.fighters[fi];
            let sf = &self.sim.figures[f.sim];
            if !sf.is_alive() || sf.unit as usize != u {
                continue;
            }
            counts[f.troop.index()] += 1;
            sum_x += f.x as i32;
            sum_y += f.y as i32;
            live_n += 1;
            if sf.state == State::FillingMoat && f.moat_cell.is_some() {
                if let Some(mc) = f.moat_cell {
                    if self.field.cells[mc as usize].surface == SURFACE_WATER {
                        digging = true;
                    }
                }
            }
        }
        if live_n == 0 {
            return None;
        }
        let mut best_troop = Troop::Peasants;
        let mut best_c = 0u16;
        for fi in first..=last {
            let f = &self.fighters[fi];
            let sf = &self.sim.figures[f.sim];
            if !sf.is_alive() || sf.unit as usize != u {
                continue;
            }
            let c = counts[f.troop.index()];
            if c > best_c {
                best_c = c;
                best_troop = f.troop;
            }
        }
        let troop = best_troop;
        let role = match troop {
            Troop::Archers | Troop::Crossbowmen => Role::Ranged,
            Troop::Pikemen => Role::AntiCav,
            Troop::Swordsmen | Troop::Macemen => Role::HeavyMelee,
            Troop::Peasants => Role::Peasant,
            Troop::Knights => Role::Cavalry,
            Troop::Catapults => Role::Catapult,
            Troop::BatteringRams => Role::Ram,
            Troop::SiegeTowers => Role::Tower,
            Troop::Oil => Role::Oil,
        };
        Some(UnitInfo {
            id: u,
            side: unit.side,
            role,
            troop,
            x: sum_x / live_n,
            y: sum_y / live_n,
            figures: unit.figures,
            in_melee: unit.in_melee,
            digging,
            target: (unit.target_x, unit.target_y),
        })
    }

    fn collect_units(&self, my_side: Side) -> (Vec<UnitInfo>, Vec<UnitInfo>) {
        let mut friends = Vec::new();
        let mut enemies = Vec::new();
        for u in 1..=MAX_UNITS {
            if let Some(info) = self.classify_unit(u) {
                if info.side == my_side {
                    friends.push(info);
                } else {
                    enemies.push(info);
                }
            }
        }
        (friends, enemies)
    }

    fn keep_cell(&self) -> (i32, i32) {
        let mut sx = 0i32;
        let mut sy = 0i32;
        let mut n = 0i32;
        for (i, c) in self.field.cells.iter().enumerate() {
            if c.flags & FLAG_KEEP != 0 {
                sx += (i % DIM) as i32;
                sy += (i / DIM) as i32;
                n += 1;
            }
        }
        if n > 0 {
            return (sx / n, sy / n);
        }
        let obj = self.ai_field.castle_objective[0];
        if obj > 0 && obj < DIM * DIM {
            ((obj % DIM) as i32, (obj / DIM) as i32)
        } else {
            (40, 24)
        }
    }

    /// Issue a clean movement order only when the unit's current destination differs
    /// meaningfully (prevents jitter/reform thrashing while remaining snappy!).
    fn issue_move(&mut self, unit: usize, tx: i32, ty: i32, min_delta: i32) {
        let tx = tx.clamp(2, DIM as i32 - 3) as u8;
        let ty = ty.clamp(2, DIM as i32 - 3) as u8;
        let u = self.units.get(unit);
        let dx = (u.target_x as i32 - tx as i32).abs();
        let dy = (u.target_y as i32 - ty as i32).abs();
        // Also check if unit members are stuck idle far from destination
        let members_idle = self.members(unit).iter().all(|&m| {
            let sf = &self.sim.figures[self.fighters[m].sim];
            sf.state == State::Idle && self.fighters[m].path.is_empty()
        });
        let dist_now = (u.x as i32 - tx as i32).abs().max((u.y as i32 - ty as i32).abs());
        if dx.max(dy) >= min_delta || (members_idle && dist_now > 2) {
            self.units.get_mut(unit).halted = false;
            self.order_unit(unit, tx, ty);
        }
    }

    /// Fan out EVERY non-latched figure of a digging unit shoulder-to-shoulder across
    /// distinct adjacent moat water cells (`water_cells`) so an entire regiment digs in
    /// parallel instead of queuing behind one single man! Never interrupts figures already
    /// latched onto a live water cell.
    fn issue_dig_spread(&mut self, unit: usize, water_cells: &[(i32, i32)], slot_offset: usize) {
        if water_cells.is_empty() {
            return;
        }
        let anchor = water_cells[slot_offset % water_cells.len()];
        let members = self.members(unit);
        if members.is_empty() {
            return;
        }
        let already_filling = members
            .iter()
            .filter(|&&m| self.sim.figures[self.fighters[m].sim].state == State::FillingMoat)
            .count();
        if already_filling * 2 < members.len() {
            // Put the whole unit cleanly into moat-filling mode aimed at the anchor water cell
            self.units.get_mut(unit).halted = false;
            self.order_unit(
                unit,
                anchor.0.clamp(1, DIM as i32 - 2) as u8,
                anchor.1.clamp(1, DIM as i32 - 2) as u8,
            );
        }
        // Now spread every UNLATCHED figure across distinct reachable frontier water cells
        // so all figures step up to the bank side-by-side and shovel relentlessly all the way
        // to the wall/breach without ever stalling on already-filled or unreachable mid-moat cells!
        for (k, &m) in members.iter().enumerate() {
            let sim = self.fighters[m].sim;
            let latched_on_water = self.fighters[m].moat_cell.is_some_and(|mc| {
                self.field.cells[mc as usize].surface == SURFACE_WATER
            });
            if latched_on_water {
                continue;
            }
            let cur_t = self.fighters[m].target;
            let cur_is_active_frontier = self
                .field
                .at(cur_t.0 as usize, cur_t.1 as usize)
                .surface
                == SURFACE_WATER
                && water_cells
                    .iter()
                    .any(|&(wx, wy)| wx == cur_t.0 as i32 && wy == cur_t.1 as i32);
            self.sim.figures[sim].state = State::FillingMoat;
            if !cur_is_active_frontier || self.fighters[m].barred >= 2 {
                let (wx, wy) = water_cells[(slot_offset + k) % water_cells.len()];
                let tgt = (
                    wx.clamp(1, DIM as i32 - 2) as u8,
                    wy.clamp(1, DIM as i32 - 2) as u8,
                );
                if self.fighters[m].target != tgt || self.fighters[m].barred >= 2 {
                    self.fighters[m].target = tgt;
                    self.fighters[m].path.clear();
                    self.fighters[m].barred = 0;
                    self.fighters[m].hold = 0;
                }
            }
        }
    }

    /// Focus-fire a ranged unit onto a priority target unit (or any in-range enemy
    /// if the priority unit is dead/out of range), without interrupting mid-draw shots!
    fn issue_focus_fire(&mut self, unit: usize, target_unit: usize, max_range: i32) -> bool {
        let members = self.members(unit);
        if members.is_empty() {
            return false;
        }
        let my_owner = self.units.get(unit).owner;
        let mut target_figs: Vec<usize> = Vec::new();
        for (fi, f) in self.fighters.iter().enumerate() {
            let sf = &self.sim.figures[f.sim];
            if sf.is_alive() && sf.owner != my_owner && sf.owner != 0 {
                if target_unit == 0 || sf.unit as usize == target_unit {
                    target_figs.push(fi);
                }
            }
        }
        if target_figs.is_empty() {
            return false;
        }

        // Check if most archers in this unit are already firing at a live enemy in range
        let already_shooting_live = members
            .iter()
            .filter(|&&m| {
                let sf = &self.sim.figures[self.fighters[m].sim];
                if sf.state != State::Shooting {
                    return false;
                }
                sf.target.is_some_and(|t| {
                    self.sim.figures.get(t).is_some_and(|tf| {
                        tf.is_alive() && (target_unit == 0 || tf.unit as usize == target_unit)
                    })
                })
            })
            .count();
        if already_shooting_live * 2 >= members.len() {
            return true;
        }

        let mut assigned = 0usize;
        for &m in &members {
            let fx = self.fighters[m].x as i32;
            let fy = self.fighters[m].y as i32;
            let mut best: Option<(i32, usize)> = None;
            for &tfi in &target_figs {
                let tx = self.fighters[tfi].x as i32;
                let ty = self.fighters[tfi].y as i32;
                let d = (tx - fx).abs().max((ty - fy).abs());
                if d <= max_range && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, self.fighters[tfi].sim));
                }
            }
            if let Some((_, tsim)) = best {
                let sim = self.fighters[m].sim;
                let here_s = self.field.at(fx as usize, fy as usize).surface;
                let tf = &self.fighters[tsim];
                let there_s = self.field.at(tf.x as usize, tf.y as usize).surface;
                if !(here_s == 1 && there_s == 5) {
                    self.sim.figures[sim].state = State::Shooting;
                    self.sim.figures[sim].target = Some(tsim);
                    assigned += 1;
                }
            }
        }
        assigned > 0
    }

    /// Order a melee unit to charge freely into combat.
    fn issue_charge(&mut self, unit: usize) {
        self.units.get_mut(unit).withdrawing = false;
        self.units.get_mut(unit).halted = true;
        for m in self.members(unit) {
            let sim = self.fighters[m].sim;
            if self.sim.figures[sim].state != State::Melee {
                self.sim.figures[sim].state = State::Chasing;
                self.sim.figures[sim].target = None;
            }
        }
    }

    /// Order a melee unit directly onto a specific enemy unit (re-chasing live enemies).
    fn issue_attack_unit(&mut self, unit: usize, enemy: &UnitInfo) {
        let u = self.units.get(unit);
        let dist = (u.x as i32 - enemy.x).abs().max((u.y as i32 - enemy.y).abs());
        if dist <= 6 {
            self.units.get_mut(unit).halted = true;
            // Assign live figures from `enemy.id` as direct chase targets!
            let enemy_sims: Vec<usize> = self
                .fighters
                .iter()
                .filter(|f| {
                    let sf = &self.sim.figures[f.sim];
                    sf.is_alive() && sf.unit as usize == enemy.id
                })
                .map(|f| f.sim)
                .collect();
            if !enemy_sims.is_empty() {
                for (k, m) in self.members(unit).into_iter().enumerate() {
                    let sim = self.fighters[m].sim;
                    if self.sim.figures[sim].state != State::Melee {
                        self.sim.figures[sim].state = State::Chasing;
                        self.sim.figures[sim].target = Some(enemy_sims[k % enemy_sims.len()]);
                    }
                }
                return;
            }
        }
        self.issue_move(unit, enemy.x, enemy.y, 2);
    }

    // =========================================================================
    // 1. ADAPTIVE SIEGE ASSAULT COMMANDER (SIDE_B ATTACKING A CASTLE)
    // =========================================================================
    fn tactical_siege_attack(&mut self, my_side: Side, diff: AiDifficulty) {
        let (friends, enemies) = self.collect_units(my_side);
        if friends.is_empty() {
            return;
        }

        // Canonical Lords II withdrawal: force whose only fighting men are knights, facing an unbreached wall
        let all_knights = self.ai.men_total > 0 && self.ai.men_total <= self.ai.men_knight;
        let has_breach = self.siege.gate_breached
            || self.ai.drawbridge_down
            || self.siege.ramparts_breached > 0
            || self.ai.breach_score > 0
            || self.find_breach_cells().is_some();
        if all_knights && !has_breach {
            self.ai.withdrawal = Some(my_side);
            self.withdrawn = Some(my_side);
            return;
        }

        let keep = self.keep_cell();
        let (army_cx, army_cy) = centroid(&friends);

        // 1) Detect sallying enemy units outside the castle (threat to our diggers/trebuchets!)
        let sallies: Vec<&UnitInfo> = enemies
            .iter()
            .filter(|e| {
                let c = self.field.at(e.x.clamp(0, 79) as usize, e.y.clamp(0, 79) as usize);
                c.surface != SURFACE_BAILEY
                    && c.surface != SURFACE_RAMPART_WALK
                    && c.surface != SURFACE_KEEP
                    && c.elevation == 0
                    && ((e.x - army_cx).abs().max((e.y - army_cy).abs()) <= 26)
            })
            .collect();

        // 2) Locate castle structural landmarks:
        //    - Intact gate / drawbridge cells
        //    - Open breach / lowered gate cells
        //    - Destructible outer walls (0 < elevation < 4)
        let intact_gates = self.find_intact_gate_cells();
        let breach_cells = self.find_all_breach_cells();
        let has_open_entry = !breach_cells.is_empty() || self.siege.gate_breached || self.ai.drawbridge_down;

        // 3) Choose ADAPTIVE ASSAULT AXIS:
        //    Evaluate candidate wall/gate target sectors along the attacker-facing perimeter.
        //    Score each candidate by:
        //      - Lower defender archer + oil density near that sector (COUNTER-DEPLOYMENT!)
        //      - Fewer remaining water moat cells blocking the approach
        //      - Proximity to our army & trebuchets
        //      - Dynamic flank rotation if primary lane is heavily defended after tick > 900 with no breach!
        let primary_target = self.pick_adaptive_assault_target(
            army_cx,
            army_cy,
            keep,
            &intact_gates,
            &breach_cells,
            &enemies,
            diff,
        );

        // 4) Compute true dry-ground reachability from our outside attackers' positions!
        //    This mathematically guarantees we NEVER falsely declare a moat crossed when water
        //    still blocks the actual breach/gate, and every dig target is 100% reachable right now!
        let outside_seeds: Vec<(i32, i32)> = friends
            .iter()
            .filter(|u| !self.is_inside_castle(u.x, u.y))
            .map(|u| (u.x, u.y))
            .collect();
        let attacker_reach = if !outside_seeds.is_empty() {
            self.dry_reachable_grid(&outside_seeds)
        } else {
            self.dry_reachable_grid(&[(army_cx, army_cy)])
        };

        // Find reachable shoreline moat water cells directly blocking dry access to `primary_target`
        let moat_cells = self.find_moat_frontier_cells(&attacker_reach, primary_target);
        let moat_blocking = !moat_cells.is_empty();

        // Discover ALL distinct dry-accessible entry points (broken gate + trebuchet wall breaches!)
        // spaced at least 6 cells apart so the army exploits EVERY breach instead of clogging one doorway!
        let distinct_entries = self.find_distinct_entries(&breach_cells, army_cx, army_cy);
        let dry_entries: Vec<(i32, i32)> = distinct_entries
            .iter()
            .copied()
            .filter(|&(bx, by)| self.dry_reaches_adjacent(&attacker_reach, (bx, by)))
            .collect();
        let entry_point = dry_entries
            .first()
            .or_else(|| distinct_entries.first())
            .copied()
            .unwrap_or(primary_target);
        let has_dry_entry = !dry_entries.is_empty()
            || (has_open_entry
                && !moat_blocking
                && self.dry_reaches_adjacent(&attacker_reach, entry_point));
        let rampart_stairs = self.find_accessible_stairs(entry_point);

        // Remember gate center for pulling Battering Rams cleanly out of the doorway once breached
        let gate_ref = if !intact_gates.is_empty() {
            (
                intact_gates.iter().map(|&(x, _)| x).sum::<i32>() / intact_gates.len() as i32,
                intact_gates.iter().map(|&(_, y)| y).sum::<i32>() / intact_gates.len() as i32,
            )
        } else {
            entry_point
        };

        // 5) Compute UNIFIED ARMY STRATEGY for inside-castle & trebuchet re-evaluation!
        let inside_friends: Vec<&UnitInfo> = friends
            .iter()
            .filter(|u| self.is_inside_castle(u.x, u.y))
            .collect();
        let outside_stormers: Vec<&UnitInfo> = friends
            .iter()
            .filter(|u| {
                matches!(u.role, Role::Peasant | Role::AntiCav | Role::HeavyMelee | Role::Cavalry)
                    && !self.is_inside_castle(u.x, u.y)
            })
            .collect();
        let all_outside_trapped = inside_friends.is_empty()
            && outside_stormers.len() >= 2
            && self.tick >= 400
            && outside_stormers.iter().all(|u| self.is_unit_stuck_in_choke(u.id));
        // Re-evaluate whether trebuchets still need to break walls:
        // Once a valid dry entry exists (and outside troops aren't completely trapped with zero troops inside),
        // STOP demolishing walls!
        let trebuchets_need_breach = !has_dry_entry || all_outside_trapped;

        // Locate any inner keep/citadel doorway (e.g. Royal Castle's NORTH inner rampart door)
        // so the unified army marches AROUND the inner rampart to the door instead of banging into its back wall!
        let inner_door = self.find_inner_keep_door(keep);

        // Unified inside-castle decision: either WIPE OUT threatening defenders TOGETHER as one army,
        // or ALL-OUT UNIFIED PUSH around to the inner door & Keep flag!
        let inside_enemies: Vec<&UnitInfo> = enemies
            .iter()
            .filter(|e| self.is_inside_castle(e.x, e.y))
            .collect();
        let vanguard = if !inside_friends.is_empty() {
            let sx: i32 = inside_friends.iter().map(|u| u.x).sum();
            let sy: i32 = inside_friends.iter().map(|u| u.y).sum();
            (sx / inside_friends.len() as i32, sy / inside_friends.len() as i32)
        } else {
            entry_point
        };
        // Pick ONE shared army focus enemy inside the castle when defenders threaten our troops or block the route!
        let unified_focus_enemy: Option<UnitInfo> = inside_enemies
            .iter()
            .copied()
            .filter(|e| {
                let d_van = (e.x - vanguard.0).abs().max((e.y - vanguard.1).abs());
                let d_keep = (e.x - keep.0).abs().max((e.y - keep.1).abs());
                let d_door = inner_door
                    .map(|(dx, dy)| (e.x - dx).abs().max((e.y - dy).abs()))
                    .unwrap_or(99);
                // Any enemy threatening our inside column, guarding the inner door, or defending the keep
                d_van <= 16 || d_door <= 10 || d_keep <= 10
            })
            .min_by_key(|e| {
                let d_van = (e.x - vanguard.0).abs() + (e.y - vanguard.1).abs();
                // Prioritize eliminating enemy melee & ranged actively fighting our inside vanguard first
                let role_pri = match e.role {
                    Role::HeavyMelee | Role::AntiCav | Role::Cavalry => 0,
                    Role::Ranged | Role::Oil => 4,
                    _ => 8,
                };
                d_van + role_pri
            })
            .copied();

        let max_sally_interceptors = match diff {
            AiDifficulty::Easy => 1,
            AiDifficulty::Standard => 2,
            AiDifficulty::Hard => 3,
            AiDifficulty::Expert => 4,
        };
        let max_parallel_diggers = match diff {
            AiDifficulty::Easy => 2,
            AiDifficulty::Standard => 4,
            AiDifficulty::Hard => 6,
            AiDifficulty::Expert => usize::MAX,
        };
        let mut sally_interceptors_needed = if sallies.is_empty() {
            0
        } else {
            sallies.len().min(max_sally_interceptors)
        };
        let mut digger_slot = 0usize;
        let mut assault_slot = 0usize;
        let has_peasants_or_pikes = friends
            .iter()
            .any(|u| matches!(u.role, Role::Peasant | Role::AntiCav));

        // Sort friends deterministically by unit id
        for f in &friends {
            match f.role {
                // --- TREBUCHETS: Strictly stone curtain walls (`0 < elev < 4`, NEVER wooden doors
                //     or tall towers!), and STOP destroying walls once a valid entry path is open! ---
                Role::Catapult => {
                    if !trebuchets_need_breach {
                        // Castle is already breached and troops have a valid path in: CEASE wall fire!
                        let cur_t = (f.target.0 as i32, f.target.1 as i32);
                        if (cur_t.0 - f.x).abs().max((cur_t.1 - f.y).abs()) > 1 {
                            self.order_unit(f.id, f.x as u8, f.y as u8);
                        }
                        continue;
                    }

                    let cur_t = (
                        (f.target.0 as i32).clamp(0, DIM as i32 - 1),
                        (f.target.1 as i32).clamp(0, DIM as i32 - 1),
                    );
                    let cur_clear_shot = self.trebuchet_has_clear_shot((f.x, f.y), cur_t);
                    let dist_cur = (f.x - cur_t.0).abs().max((f.y - cur_t.1).abs());
                    let moving = self.members(f.id).iter().any(|&m| !self.fighters[m].path.is_empty());

                    // Keep firing ONLY if the currently ordered cell is STILL an intact destructible
                    // low stone wall with a 100% clear flight corridor (zero tall towers on or ±1 near ray!)
                    if cur_clear_shot && dist_cur <= 19 {
                        continue;
                    }
                    let wall_target = self.pick_strategic_trebuchet_target(
                        (f.x, f.y),
                        primary_target,
                        keep,
                        &dry_entries,
                    );
                    if let Some((wx, wy)) = wall_target {
                        let dist_new = (f.x - wx).abs().max((f.y - wy).abs());
                        let clear_now = self.trebuchet_has_clear_shot((f.x, f.y), (wx, wy));
                        if clear_now && dist_new <= 19 {
                            self.units.get_mut(f.id).halted = false;
                            self.order_unit(f.id, wx as u8, wy as u8);
                        } else if !clear_now && !moving {
                            // Tall tower sits near flight line — reposition straight south of the
                            // destructible curtain wall for an unobstructed shot!
                            let lane_x = wx.clamp(5, DIM as i32 - 6);
                            let lane_y = (wy + 15).min(DIM as i32 - 5);
                            self.issue_move(f.id, lane_x, lane_y, 2);
                        } else if !moving || (cur_t != (wx, wy)) {
                            self.units.get_mut(f.id).halted = false;
                            self.order_unit(f.id, wx as u8, wy as u8);
                        }
                    } else {
                        // No valid unobstructed destructible wall needs breaching — hold safely
                        self.order_unit(f.id, f.x as u8, f.y as u8);
                    }
                }

                // --- BATTERING RAMS: Smash intact outer gates ONLY when no dry breach exists yet,
                //     and inner citadel doors ONLY when they still block access to the Keep!
                //     Never pointlessly drive from inside a breached wall back to the front gate;
                //     when no useful reachable gate remains, pull cleanly back to start! ---
                Role::Ram => {
                    // Battering rams are wheeled ground engines: compute ground-only reachability
                    // (cannot climb stairs/ramparts or pass closed doors!) so we know exactly which
                    // gates the ram can reach and whether breaking a gate actually opens new ground!
                    let ram_reach = self.dry_reachable_grid_ex(&[(f.x, f.y)], true);
                    let keep_already_reachable = self.dry_reaches_adjacent(&ram_reach, keep);
                    let reachable_gate = if keep_already_reachable {
                        None
                    } else {
                        intact_gates
                            .iter()
                            .copied()
                            .filter(|&(gx, gy)| {
                                if !self.dry_reaches_adjacent(&ram_reach, (gx, gy)) {
                                    return false;
                                }
                                // Topological usefulness check: a gate is ONLY worth smashing if
                                // at least one passable ground/courtyard cell right behind it is
                                // NOT already reachable in `ram_reach`!
                                // - If the outer wall is already breached, both sides of the outer
                                //   front gate are already in `ram_reach` -> SKIP the pointless front gate!
                                // - An intact inner gate (Motte & Bailey 2nd door, Royal Castle inner
                                //   citadel door) still guards unreachable space -> SMASH it!
                                let mut opens_new_space = false;
                                for dy in -2..=2i32 {
                                    for dx in -2..=2i32 {
                                        let nx = gx + dx;
                                        let ny = gy + dy;
                                        if !(1..DIM as i32 - 1).contains(&nx)
                                            || !(1..DIM as i32 - 1).contains(&ny)
                                        {
                                            continue;
                                        }
                                        let ni = ny as usize * DIM + nx as usize;
                                        let c = self.field.cells[ni];
                                        if !self.blocked[ni]
                                            && c.flags & (FLAG_WALL | FLAG_DRAWBRIDGE) == 0
                                            && c.elevation <= 1
                                            && c.surface != SURFACE_WATER
                                            && !ram_reach[ni]
                                        {
                                            opens_new_space = true;
                                            break;
                                        }
                                    }
                                    if opens_new_space {
                                        break;
                                    }
                                }
                                opens_new_space
                            })
                            .min_by_key(|&(gx, gy)| (gx - f.x).abs() + (gy - f.y).abs())
                    };

                    if let Some((gx, gy)) = reachable_gate {
                        // Route around inner citadel walls if targeting an opposite-side inner door!
                        let wp = self.unified_castle_waypoint((f.x, f.y), (gx, gy), keep, inner_door);
                        self.issue_move(f.id, wp.0, wp.1, 1);
                    } else {
                        // No useful breakable gate is currently reachable -> pull cleanly back to
                        // the ram's starting position so it never blocks friendly troops!
                        let (home_x, home_y) = self.ram_start_pos(f.id, gate_ref);
                        self.issue_move(f.id, home_x, home_y, 2);
                    }
                }

                // --- SIEGE TOWERS: Roll up to a destructible outer rampart once moat is crossed! ---
                Role::Tower => {
                    if !moat_blocking {
                        if let Some((wx, wy)) = self.best_rampart_dock_near(primary_target, &enemies) {
                            self.issue_move(f.id, wx, wy, 1);
                        }
                    } else {
                        let stand_y = (primary_target.1 + 9).min(DIM as i32 - 4);
                        self.issue_move(f.id, primary_target.0, stand_y, 2);
                    }
                }

                // --- ARCHERS & CROSSBOWMEN: Covering fire! Kill Oil -> Wall Archers -> Sallies,
                //     AND once breached, MOVE INSIDE with the unified army to focus-fire threats! ---
                Role::Ranged => {
                    let range = if f.troop == Troop::Archers { 16 } else { 14 };
                    let here_surface = self
                        .field
                        .at(f.x.clamp(0, 79) as usize, f.y.clamp(0, 79) as usize)
                        .surface;
                    let inside = self.is_inside_castle(f.x, f.y);

                    // Kite back if enemy melee rushed right onto our archers (Standard+)
                    let kite_radius = match diff {
                        AiDifficulty::Easy => 0,
                        AiDifficulty::Standard => 4,
                        AiDifficulty::Hard => 5,
                        AiDifficulty::Expert => 6,
                    };
                    let close_melee = if kite_radius > 0 {
                        enemies.iter().find(|e| {
                            !matches!(e.role, Role::Ranged | Role::Oil)
                                && (e.x - f.x).abs().max((e.y - f.y).abs()) <= kite_radius
                                && (self.field.at(e.x.clamp(0, 79) as usize, e.y.clamp(0, 79) as usize).elevation == 0
                                    || inside)
                        })
                    } else {
                        None
                    };
                    if let Some(threat) = close_melee {
                        let kx = (f.x + (f.x - threat.x).signum() * 5).clamp(4, DIM as i32 - 5);
                        let ky = (f.y + (f.y - threat.y).signum() * 5).clamp(4, DIM as i32 - 5);
                        self.issue_move(f.id, kx, ky, 2);
                        continue;
                    }

                    // Exterior grass (`surface == 1`) cannot shoot bailey defenders (`surface == 5`)
                    let can_shoot_from_here = |e: &UnitInfo| -> bool {
                        let es = self
                            .field
                            .at(e.x.clamp(0, 79) as usize, e.y.clamp(0, 79) as usize)
                            .surface;
                        let blocked = here_surface == 1 && es == SURFACE_BAILEY;
                        !blocked && (e.x - f.x).abs().max((e.y - f.y).abs()) <= range
                    };

                    if inside {
                        // Inside the castle: support the UNIFIED ARMY focus target or advance with vanguard!
                        if let Some(focus) = unified_focus_enemy {
                            if can_shoot_from_here(&focus) {
                                let _ = self.issue_focus_fire(f.id, focus.id, range);
                            } else {
                                let wp = self.unified_castle_waypoint((f.x, f.y), (focus.x, focus.y), keep, inner_door);
                                self.issue_move(f.id, wp.0, wp.1, 2);
                            }
                        } else if let Some(target_e) = enemies.iter().find(|e| can_shoot_from_here(e)) {
                            let _ = self.issue_focus_fire(f.id, target_e.id, range);
                        } else {
                            let wp = self.unified_castle_waypoint((f.x, f.y), keep, keep, inner_door);
                            self.issue_move(f.id, wp.0, wp.1, 2);
                        }
                    } else {
                        let shootable_e = enemies
                            .iter()
                            .filter(|e| can_shoot_from_here(e))
                            .max_by_key(|e| {
                                let d = (e.x - f.x).abs().max((e.y - f.y).abs());
                                let mut score = 140 - d * 3;
                                match e.role {
                                    Role::Oil => score += if diff >= AiDifficulty::Hard { 125 } else { 95 },
                                    Role::Ranged => score += if diff >= AiDifficulty::Hard { 85 } else { 70 },
                                    Role::Cavalry => score += 50,
                                    _ => {}
                                }
                                // Hard/Expert finish off weakened high-value defenders rapidly!
                                if diff >= AiDifficulty::Hard {
                                    score += (16 - i32::from(e.figures).min(16)) * 3;
                                }
                                if sallies.iter().any(|s| s.id == e.id) {
                                    score += 80;
                                }
                                score
                            });

                        // Once a dry breach exists, archers MUST advance up to and THROUGH the
                        // breach with the melee force instead of lingering far outside trading
                        // distant shots with wall defenders! Only stop outside for sallies or
                        // immediate close threats (`<= 8`).
                        let urgent_outside_shot = shootable_e.filter(|e| {
                            !has_dry_entry
                                || sallies.iter().any(|s| s.id == e.id)
                                || (e.x - f.x).abs().max((e.y - f.y).abs()) <= 8
                        });

                        if let Some(target_e) = urgent_outside_shot {
                            let _ = self.issue_focus_fire(f.id, target_e.id, range);
                        } else if has_dry_entry {
                            let my_entry = if !dry_entries.is_empty() {
                                dry_entries[f.id % dry_entries.len()]
                            } else {
                                entry_point
                            };
                            let dist_entry = (f.x - my_entry.0).abs().max((f.y - my_entry.1).abs());
                            if dist_entry > 3 {
                                self.issue_move(f.id, my_entry.0, my_entry.1, 2);
                            } else if let Some((ix, iy)) = self.nearest_interior_cell(my_entry.0, my_entry.1 - 4) {
                                self.issue_move(f.id, ix, iy, 2);
                            } else {
                                let wp = self.unified_castle_waypoint((f.x, f.y), keep, keep, inner_door);
                                self.issue_move(f.id, wp.0, wp.1, 2);
                            }
                        } else {
                            let desired_y = (primary_target.1 + 11).min(DIM as i32 - 5);
                            let desired_x = (primary_target.0 + ((f.id as i32 % 3) - 1) * 4).clamp(5, DIM as i32 - 6);
                            self.issue_move(f.id, desired_x, desired_y, 2);
                        }
                    }
                }

                // --- KNIGHTS: Counter-sally protectors, then UNIFIED ASSAULT inside castle! ---
                Role::Cavalry => {
                    if let Some(sally) = sallies.first() {
                        self.issue_attack_unit(f.id, sally);
                    } else if has_dry_entry {
                        let my_entry = if !dry_entries.is_empty() {
                            dry_entries[assault_slot % dry_entries.len()]
                        } else {
                            entry_point
                        };
                        assault_slot += 1;
                        let inside = self.is_inside_castle(f.x, f.y);
                        if inside {
                            if let Some(focus) = unified_focus_enemy {
                                self.issue_attack_unit(f.id, &focus);
                            } else {
                                let wp = self.unified_castle_waypoint((f.x, f.y), keep, keep, inner_door);
                                self.issue_move(f.id, wp.0, wp.1, 1);
                            }
                        } else {
                            let dist_entry = (f.x - my_entry.0).abs().max((f.y - my_entry.1).abs());
                            if dist_entry > 3 {
                                self.issue_move(f.id, my_entry.0, my_entry.1, 2);
                            } else {
                                let wp = self.unified_castle_waypoint((f.x, f.y), keep, keep, inner_door);
                                self.issue_move(f.id, wp.0, wp.1, 2);
                            }
                        }
                    } else {
                        let stage_x = (primary_target.0 + 7).clamp(5, DIM as i32 - 6);
                        let stage_y = (primary_target.1 + 12).min(DIM as i32 - 5);
                        self.issue_move(f.id, stage_x, stage_y, 3);
                    }
                }

                // --- INFANTRY (Peasants, Pikemen, Swordsmen, Macemen):
                //     COORDINATED PARALLEL MOAT DIGGING + UNIFIED INSIDE-CASTLE ARMY EXECUTION! ---
                Role::Peasant | Role::AntiCav | Role::HeavyMelee => {
                    // 1. Intercept any enemy sallying out to kill our diggers/engines!
                    if sally_interceptors_needed > 0 && f.role != Role::Peasant {
                        if let Some(sally) = sallies.first() {
                            sally_interceptors_needed -= 1;
                            self.issue_attack_unit(f.id, sally);
                            continue;
                        }
                    }

                    // 2. If already fighting in melee, stay committed!
                    if f.in_melee {
                        continue;
                    }

                    // 3. If NO dry entry exists yet AND a moat blocks the corridor, dig in parallel!
                    let should_dig = !has_dry_entry
                        && moat_blocking
                        && digger_slot < max_parallel_diggers
                        && (matches!(f.role, Role::Peasant | Role::AntiCav)
                            || !has_peasants_or_pikes
                            || digger_slot < max_parallel_diggers);
                    if should_dig {
                        self.issue_dig_spread(f.id, &moat_cells, digger_slot * 2);
                        digger_slot += 1;
                        continue;
                    }

                    // Drop shovels immediately once a dry breach/crossing is open!
                    if has_dry_entry && f.digging {
                        self.units.get_mut(f.id).reform_gate = true;
                        for m in self.members(f.id) {
                            let sim = self.fighters[m].sim;
                            if self.sim.figures[sim].state == State::FillingMoat {
                                self.sim.figures[sim].state = State::Idle;
                                self.fighters[m].moat_cell = None;
                                self.fighters[m].moat_load = 0;
                            }
                        }
                    }

                    // 4. Once breached: ACT AS ONE UNIFIED ARMY (either wipe out `unified_focus_enemy`
                    //    together, or march together around to the inner door & Keep flag — ZERO idle waiting!)
                    if has_dry_entry {
                        let my_entry = if !dry_entries.is_empty() {
                            dry_entries[assault_slot % dry_entries.len()]
                        } else {
                            entry_point
                        };
                        assault_slot += 1;
                        let inside = self.is_inside_castle(f.x, f.y);
                        let stuck = self.is_unit_stuck_in_choke(f.id);

                        if inside {
                            if let Some(focus) = unified_focus_enemy {
                                // Unified army cleanup: EVERYONE converges on `focus` together!
                                self.issue_attack_unit(f.id, &focus);
                            } else {
                                // Unified flag push: march cleanly around inner citadel to north door -> Keep!
                                let wp = self.unified_castle_waypoint((f.x, f.y), keep, keep, inner_door);
                                self.issue_move(f.id, wp.0, wp.1, 1);
                            }
                        } else if stuck && dry_entries.len() > 1 {
                            let alt = dry_entries[(assault_slot) % dry_entries.len()];
                            self.issue_move(f.id, alt.0, alt.1, 1);
                        } else if stuck && !rampart_stairs.is_empty() {
                            let (sx, sy) = rampart_stairs[f.id % rampart_stairs.len()];
                            self.issue_move(f.id, sx, sy, 1);
                        } else {
                            let dist_entry = (f.x - my_entry.0).abs().max((f.y - my_entry.1).abs());
                            if dist_entry > 3 {
                                self.issue_move(f.id, my_entry.0, my_entry.1, 2);
                            } else {
                                let wp = self.unified_castle_waypoint((f.x, f.y), keep, keep, inner_door);
                                self.issue_move(f.id, wp.0, wp.1, 2);
                            }
                        }
                    } else if !moat_blocking && !intact_gates.is_empty() {
                        let &(gx, gy) = intact_gates
                            .iter()
                            .min_by_key(|&&(gx, gy)| (gx - f.x).abs() + (gy - f.y).abs())
                            .unwrap();
                        self.issue_move(f.id, gx, (gy + 2).min(DIM as i32 - 3), 2);
                    } else {
                        let offset = ((f.id as i32 % 3) - 1) * 3;
                        let sx = (primary_target.0 + offset).clamp(4, DIM as i32 - 5);
                        let sy = (primary_target.1 + 9).min(DIM as i32 - 5);
                        self.issue_move(f.id, sx, sy, 2);
                    }
                }

                Role::Oil => {}
            }
        }
    }

    // =========================================================================
    // 2. ADAPTIVE CASTLE DEFENSE COMMANDER (SIDE_A DEFENDING A CASTLE)
    // =========================================================================
    fn tactical_siege_defend(&mut self, my_side: Side, diff: AiDifficulty) {
        let (friends, enemies) = self.collect_units(my_side);
        if friends.is_empty() || enemies.is_empty() {
            return;
        }

        let keep = self.keep_cell();
        let (threat_x, threat_y) = self.attacker_threat_centroid(&enemies);
        let breach_cells = self.find_all_breach_cells();
        // Hard & Expert defenders monitor cracking outer walls and pre-position heavy melee
        // right behind them BEFORE the wall collapses!
        let weakening_walls = if diff >= AiDifficulty::Hard {
            self.find_weakening_wall_cells()
        } else {
            Vec::new()
        };

        // Detect attackers who have already penetrated inside the castle or onto the ramparts!
        let intruders: Vec<&UnitInfo> = enemies
            .iter()
            .filter(|e| self.is_inside_castle(e.x, e.y))
            .collect();

        // Detect attackers dangerously close to the Keep!
        let keep_threat = intruders
            .iter()
            .copied()
            .min_by_key(|e| (e.x - keep.0).abs() + (e.y - keep.1).abs())
            .filter(|e| (e.x - keep.0).abs().max((e.y - keep.1).abs()) <= 12);

        // Precompute best passable rampart cells overlooking the player's active attack vector.
        // Expert spreads archers cleanly across flanking bastions for crossfire!
        let vantage_spacing = if diff >= AiDifficulty::Expert { 4 } else { 3 };
        let wall_vantages = self.best_rampart_vantages((threat_x, threat_y), 8, vantage_spacing);
        let mut vantage_cursor = 0usize;

        let oil_radius = match diff {
            AiDifficulty::Easy => 3,
            AiDifficulty::Standard => 5,
            AiDifficulty::Hard => 6,
            AiDifficulty::Expert => 8,
        };

        // Check opportunistic counter-sally: open gate/drawbridge + defender strength surplus + exposed engine/archer outside
        let gate_open = self.siege.gate_breached || self.ai.drawbridge_down;
        let sally_adv_min = match diff {
            AiDifficulty::Easy => i32::MAX, // Easy never launches risky counter-sallies
            AiDifficulty::Standard => 35,
            AiDifficulty::Hard => 15,
            AiDifficulty::Expert => 5,
        };
        let can_sally = gate_open
            && intruders.is_empty()
            && self.ai.strength_advantage > sally_adv_min
            && enemies.iter().any(|e| matches!(e.role, Role::Catapult | Role::Ranged));
        let mut sally_sent = false;

        for f in &friends {
            match f.role {
                // --- BOILING OIL: Rapidly intercept densest attacker clusters right at walls/gate! ---
                Role::Oil => {
                    if let Some((ox, oy)) = self.find_best_oil_pour_cell(&enemies, oil_radius) {
                        self.issue_move(f.id, ox, oy, 1);
                    } else if diff >= AiDifficulty::Standard {
                        if let Some(&(vx, vy)) = wall_vantages.first() {
                            self.issue_move(f.id, vx, vy, 2);
                        }
                    }
                }

                // --- GARRISON ARCHERS & CROSSBOWMEN: Dynamically shift along walls & snipe diggers/rams! ---
                Role::Ranged => {
                    let range = if f.troop == Troop::Archers { 17 } else { 15 };
                    // Priority focus-fire:
                    //   1) Intruders near keep
                    //   2) Active moat diggers (`digging == true`)
                    //   3) Battering Rams / Siege Towers / Trebuchets
                    //   4) Weakened priority targets (Hard/Expert execution bonus)
                    let best_e = enemies.iter().max_by_key(|e| {
                        let d = (e.x - f.x).abs().max((e.y - f.y).abs());
                        let mut score = 120 - d * 3;
                        if d <= range {
                            score += 130;
                        }
                        if e.digging {
                            score += if diff >= AiDifficulty::Hard { 145 } else { 110 };
                        }
                        if self.is_inside_castle(e.x, e.y) {
                            score += 95;
                        }
                        match e.role {
                            Role::Ram | Role::Tower => score += if diff >= AiDifficulty::Hard { 105 } else { 85 },
                            Role::Catapult => score += 70,
                            Role::Ranged => score += 45,
                            _ => {}
                        }
                        if diff >= AiDifficulty::Hard {
                            score += (16 - i32::from(e.figures).min(16)) * 4;
                        }
                        score
                    });

                    // Reposition onto a rampart cell overlooking the live attack if out of range
                    // (Easy only shifts if enemies are far away; Standard+ shifts immediately!)
                    let shift_range = if diff == AiDifficulty::Easy { range + 6 } else { range };
                    let in_range_now = best_e
                        .is_some_and(|e| (e.x - f.x).abs().max((e.y - f.y).abs()) <= shift_range);
                    if !in_range_now && !wall_vantages.is_empty() {
                        let (vx, vy) = wall_vantages[vantage_cursor % wall_vantages.len()];
                        vantage_cursor += 1;
                        self.issue_move(f.id, vx, vy, 2);
                    } else if let Some(target_e) = best_e {
                        let _ = self.issue_focus_fire(f.id, target_e.id, range);
                    }
                }

                // --- GARRISON MELEE & KNIGHTS: Plug breaches, pre-stage at cracking walls, crush intruders! ---
                Role::HeavyMelee | Role::AntiCav | Role::Peasant | Role::Cavalry => {
                    if f.in_melee {
                        continue;
                    }
                    // 1. Keep emergency: immediately intercept anyone threatening the Keep!
                    if let Some(kt) = keep_threat {
                        self.issue_attack_unit(f.id, kt);
                        continue;
                    }
                    // 2. Crush any attackers who broke inside the castle!
                    if !intruders.is_empty() {
                        let target = *intruders
                            .iter()
                            .min_by_key(|e| (e.x - f.x).abs() + (e.y - f.y).abs())
                            .unwrap();
                        self.issue_attack_unit(f.id, target);
                        continue;
                    }
                    // 3. Opportunistic counter-sally by cavalry/heavy melee against exposed siege engines!
                    if can_sally && !sally_sent && matches!(f.role, Role::Cavalry | Role::HeavyMelee) {
                        if let Some(e) = enemies
                            .iter()
                            .filter(|e| matches!(e.role, Role::Catapult | Role::Ranged))
                            .min_by_key(|e| (e.x - f.x).abs() + (e.y - f.y).abs())
                        {
                            sally_sent = true;
                            self.issue_attack_unit(f.id, e);
                            continue;
                        }
                    }
                    // 4. Plug any newly collapsed wall or smashed gate choke point from the inside! (Standard+)
                    if diff >= AiDifficulty::Standard && !breach_cells.is_empty() {
                        let &(bx, by) = breach_cells
                            .iter()
                            .min_by_key(|&&(bx, by)| (bx - threat_x).abs() + (by - threat_y).abs())
                            .unwrap();
                        if let Some((px, py)) = self.nearest_interior_cell(bx, by) {
                            self.issue_move(f.id, px, py, 2);
                            continue;
                        }
                    }
                    // 4b. Hard/Expert: pre-stage melee right behind cracking walls BEFORE they collapse!
                    if !weakening_walls.is_empty() {
                        let &(wx, wy) = weakening_walls
                            .iter()
                            .min_by_key(|&&(wx, wy)| (wx - threat_x).abs() + (wy - threat_y).abs())
                            .unwrap();
                        if let Some((px, py)) = self.nearest_interior_cell(wx, wy) {
                            self.issue_move(f.id, px, py, 2);
                            continue;
                        }
                    }
                    // 5. Hold ready inside the bailey directly behind the player's active attack sector!
                    if diff >= AiDifficulty::Standard {
                        let ideal_x = (keep.0 + threat_x) / 2;
                        let ideal_y = (keep.1 + threat_y) / 2;
                        if let Some((px, py)) = self.nearest_interior_cell(ideal_x, ideal_y) {
                            self.issue_move(f.id, px, py, 3);
                        }
                    }
                }

                Role::Catapult | Role::Ram | Role::Tower => {}
            }
        }
    }

    // =========================================================================
    // 3. ADAPTIVE COMBINED-ARMS FIELD BATTLE COMMANDER
    // =========================================================================
    fn tactical_field_battle(&mut self, my_side: Side, diff: AiDifficulty) {
        let (friends, enemies) = self.collect_units(my_side);
        if friends.is_empty() || enemies.is_empty() {
            return;
        }

        let role_weight = |r: Role| -> i32 {
            match r {
                Role::Cavalry => 22,
                Role::Ranged => 14,
                Role::HeavyMelee => 13,
                Role::AntiCav => 10,
                Role::Peasant => 3,
                _ => 8,
            }
        };
        let unit_men = |u: &UnitInfo| -> i32 {
            u.figures as i32 * self.men_per_figure(u.side).max(1) as i32
        };
        let my_power: i32 = friends.iter().map(|u| unit_men(u) * role_weight(u.role)).sum();
        let en_power: i32 = enemies.iter().map(|u| unit_men(u) * role_weight(u.role)).sum();
        let my_ranged_power: i32 = friends
            .iter()
            .filter(|u| u.role == Role::Ranged)
            .map(|u| unit_men(u) * 14)
            .sum();
        let en_ranged_power: i32 = enemies
            .iter()
            .filter(|u| u.role == Role::Ranged)
            .map(|u| unit_men(u) * 14)
            .sum();
        let my_cav_power: i32 = friends
            .iter()
            .filter(|u| u.role == Role::Cavalry)
            .map(|u| unit_men(u) * 22)
            .sum();

        // Only launch an immediate aggressive cavalry blitz when we vastly outnumber the foe!
        let overwhelming_blitz = my_power * 10 >= en_power * 16 && my_cav_power * 4 >= my_power;

        let (my_cx, my_cy) = centroid(&friends);
        let (en_cx, en_cy) = centroid(&enemies);

        // Anchor the battle line on our main foot army (infantry + ranged) so fast cavalry
        // can NEVER pull the formation anchor forward ahead of the shield wall!
        let foot_units: Vec<&UnitInfo> = friends
            .iter()
            .filter(|u| {
                matches!(
                    u.role,
                    Role::HeavyMelee | Role::AntiCav | Role::Peasant | Role::Ranged
                )
            })
            .collect();
        let melee_infantry: Vec<&UnitInfo> = friends
            .iter()
            .filter(|u| matches!(u.role, Role::HeavyMelee | Role::AntiCav | Role::Peasant))
            .collect();
        let (anchor_cx, anchor_cy) = if !melee_infantry.is_empty() {
            let sx: i32 = melee_infantry.iter().map(|u| u.x).sum();
            let sy: i32 = melee_infantry.iter().map(|u| u.y).sum();
            (sx / melee_infantry.len() as i32, sy / melee_infantry.len() as i32)
        } else if !foot_units.is_empty() {
            let sx: i32 = foot_units.iter().map(|u| u.x).sum();
            let sy: i32 = foot_units.iter().map(|u| u.y).sum();
            (sx / foot_units.len() as i32, sy / foot_units.len() as i32)
        } else {
            (my_cx, my_cy)
        };

        // Terrain-aware unified crossing/corridor selection: if rivers, lakes, or barriers
        // sit between our army and the enemy, steer the ENTIRE army through ONE shared
        // bridge/pass instead of splitting into disorganized trickles across separate crossings!
        let (nav_tx, nav_ty, via_chokepoint) =
            self.field_advance_waypoint((anchor_cx, anchor_cy), (en_cx, en_cy));
        let nav_dx = (nav_tx - anchor_cx) as f32;
        let nav_dy = (nav_ty - anchor_cy) as f32;
        let nav_dist = (nav_dx * nav_dx + nav_dy * nav_dy).sqrt().max(1.0);
        let ux = nav_dx / nav_dist;
        let uy = nav_dy / nav_dist;
        let px = -uy;
        let py = ux;

        let direct_dx = (en_cx - anchor_cx) as f32;
        let direct_dy = (en_cy - anchor_cy) as f32;
        let direct_dist = (direct_dx * direct_dx + direct_dy * direct_dy).sqrt().max(1.0);

        // Detect live engagement of our main battle line! Do NOT trigger early on a single
        // stray long-range arrow (`was_hit` is permanent) or Knights will break formation and
        // sprint 16 tiles ahead of the infantry into fortified Pikemen!
        let any_melee = friends.iter().any(|u| u.in_melee);
        let min_enemy_to_anchor = enemies
            .iter()
            .map(|e| (e.x - anchor_cx).abs().max((e.y - anchor_cy).abs()))
            .min()
            .unwrap_or(99);
        let min_enemy_to_any_friend = friends
            .iter()
            .flat_map(|f| enemies.iter().map(move |e| (e.x - f.x).abs().max((e.y - f.y).abs())))
            .min()
            .unwrap_or(99);

        // Measure army cohesion around our formation anchor using axis-aligned bounds
        // (tight longitudinal depth `<= 8` tiles, generous lateral frontage `<= 16` tiles so
        // wide shield walls with flanking Pikemen always register cleanly as formed!).
        let is_in_formation = |u: &UnitInfo| -> bool {
            let rx = (u.x - anchor_cx) as f32;
            let ry = (u.y - anchor_cy) as f32;
            let fwd = (rx * ux + ry * uy).abs();
            let lat = (rx * px + ry * py).abs();
            fwd <= 8.0 && lat <= 16.0
        };
        let grouped_count = if !foot_units.is_empty() {
            foot_units.iter().filter(|u| is_in_formation(u)).count()
        } else {
            friends.iter().filter(|u| is_in_formation(u)).count()
        };
        let total_core = if !foot_units.is_empty() {
            foot_units.len()
        } else {
            friends.len()
        };
        // Also check longitudinal spread of ALL units along our advance axis `(ux, uy)`
        let mut projs: Vec<f32> = friends
            .iter()
            .map(|u| (u.x - anchor_cx) as f32 * ux + (u.y - anchor_cy) as f32 * uy)
            .collect();
        projs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let line_spread = if projs.len() >= 2 {
            (projs[projs.len() - 1] - projs[0]).max(0.0)
        } else {
            0.0
        };
        // Paced advance reference: 30th-percentile of melee infantry (or all units) along `(ux, uy)`
        // so fast Knights & Peasants automatically match Heavy Infantry marching pace!
        let mut pace_projs: Vec<f32> = if !melee_infantry.is_empty() {
            melee_infantry
                .iter()
                .map(|u| (u.x - anchor_cx) as f32 * ux + (u.y - anchor_cy) as f32 * uy)
                .collect()
        } else {
            projs.clone()
        };
        pace_projs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let rear_pace_proj = pace_projs[pace_projs.len() * 3 / 10];

        // Phase transitions:
        // 1. ENGAGED: Any unit in melee, under enemy fire, within close assault range (`<= 12`),
        //    or overwhelming blitz -> ALL-OUT SYNCHRONIZED COMBINED-ARMS STRIKE! Nobody waits!
        // 2. FORMING UP: Scattered start (`< 75%` grouped or `line_spread > 10.5`) while safely
        //    outside enemy bow range (`min_enemy_to_any_friend > 14`) -> snap cleanly into a
        //    unified combined-arms battle line BEFORE advancing!
        // 3. SYNCHRONIZED ADVANCE: Entire battle line marches forward in lockstep at infantry
        //    speed (or holds a tight ranged shield-wall if we decisively out-range the foe).
        let engaged = any_melee
            || min_enemy_to_anchor <= if diff == AiDifficulty::Expert { 10 } else { 12 }
            || direct_dist <= if diff == AiDifficulty::Expert { 11.0 } else { 13.0 }
            || overwhelming_blitz
            || (diff == AiDifficulty::Easy && direct_dist <= 26.0);
        let army_formed = grouped_count * 4 >= total_core * 3 && line_spread <= 10.5;
        let forming_up = diff >= AiDifficulty::Standard
            && !engaged
            && !army_formed
            && min_enemy_to_any_friend > 15;

        let my_ranged: Vec<&UnitInfo> = friends.iter().filter(|u| u.role == Role::Ranged).collect();
        let en_cavalry: Vec<&UnitInfo> = enemies.iter().filter(|u| u.role == Role::Cavalry).collect();
        let en_ranged: Vec<&UnitInfo> = enemies.iter().filter(|u| u.role == Role::Ranged).collect();
        let en_pikes: Vec<&UnitInfo> = enemies.iter().filter(|u| u.role == Role::AntiCav).collect();

        // Shared focus target for archers so ranged volleys delete one enemy unit at a time!
        // Hard & Expert aggressively finish off wounded high-DPS squads to collapse enemy firepower!
        let shared_ranged_focus = if diff == AiDifficulty::Easy {
            None
        } else {
            enemies.iter().max_by_key(|e| {
                let d = (e.x - anchor_cx).abs().max((e.y - anchor_cy).abs());
                let mut score = 150 - d * 3;
                match e.role {
                    Role::Ranged => score += 80,
                    Role::Cavalry => score += 65,
                    Role::HeavyMelee => score += 40,
                    _ => {}
                }
                if diff >= AiDifficulty::Hard {
                    // Bonus for deleting low-figure squads rapidly
                    score += (16 - i32::from(e.figures).min(16)) * 5;
                }
                score
            })
        };

        // Hold a ranged standoff when ALL our ranged units are shooting in range and we out-range the foe
        // (Easy skips standoff; Expert holds down to 1.15x ranged advantage to maximize free volleys!)
        let standoff_ratio = match diff {
            AiDifficulty::Easy => 999,
            AiDifficulty::Standard => 135,
            AiDifficulty::Hard => 125,
            AiDifficulty::Expert => 115,
        };
        let standoff_min_dist = match diff {
            AiDifficulty::Expert => 9,
            AiDifficulty::Hard => 10,
            _ => 12,
        };
        let all_ranged_in_range = !my_ranged.is_empty()
            && my_ranged.iter().all(|r| {
                let rng = if r.troop == Troop::Archers { 16 } else { 14 };
                enemies
                    .iter()
                    .any(|e| (e.x - r.x).abs().max((e.y - r.y).abs()) <= rng)
            });
        let ranged_standoff = diff >= AiDifficulty::Standard
            && !engaged
            && !forming_up
            && all_ranged_in_range
            && my_ranged_power * 100 >= en_ranged_power * standoff_ratio
            && min_enemy_to_any_friend >= standoff_min_dist;

        let archer_kite_radius = match diff {
            AiDifficulty::Easy => 0,
            AiDifficulty::Standard => 4,
            AiDifficulty::Hard => 5,
            AiDifficulty::Expert => 6,
        };
        let peel_radius = match diff {
            AiDifficulty::Easy => 6,
            AiDifficulty::Standard => 9,
            AiDifficulty::Hard => 11,
            AiDifficulty::Expert => 13,
        };
        let cav_intercept_radius = match diff {
            AiDifficulty::Easy => 10,
            AiDifficulty::Standard => 16,
            AiDifficulty::Hard => 20,
            AiDifficulty::Expert => 24,
        };

        // Compute the unified battle-line forward reference point!
        // - Forming up: rally slightly ahead of the rear/center so rear units catch up cleanly
        //   without forward units walking into enemy bow range!
        // - Chokepoint crossing: narrow the lateral spread so units stream cleanly over the
        //   bridge/pass shoulder-to-shoulder without getting snagged on riverbanks!
        let advance_fwd: f32 = if forming_up {
            (rear_pace_proj + 1.5).clamp(-1.0, 2.5)
        } else if ranged_standoff {
            0.5
        } else {
            let step = if via_chokepoint { 8.5 } else { 8.0 };
            (rear_pace_proj + step).min((nav_dist - 2.0).max(2.0))
        };
        let lat_scale: f32 = if via_chokepoint && !engaged { 0.45 } else { 1.0 };

        let formation_raw = |forward: f32, lateral: f32| -> (i32, i32) {
            let fx = (anchor_cx as f32 + ux * forward + px * (lateral * lat_scale)).round() as i32;
            let fy = (anchor_cy as f32 + uy * forward + py * (lateral * lat_scale)).round() as i32;
            (fx.clamp(4, DIM as i32 - 5), fy.clamp(4, DIM as i32 - 5))
        };

        let mut front_idx = 0i32;
        let mut pike_idx = 0i32;
        let mut ranged_idx = 0i32;
        let mut cav_idx = 0i32;
        let heavy_count = friends
            .iter()
            .filter(|u| matches!(u.role, Role::HeavyMelee | Role::Peasant))
            .count() as i32;
        let front_half_w = ((heavy_count + 1) / 2 * 3).clamp(3, 9);

        for f in &friends {
            match f.role {
                // --- ARCHERS & CROSSBOWMEN: Tight second rank behind shields, coordinated focus fire! ---
                Role::Ranged => {
                    let range = if f.troop == Troop::Archers { 16 } else { 14 };
                    let lat = ((ranged_idx % 2) * 2 - 1) * ((ranged_idx / 2 + 1) * 3 - 1);
                    ranged_idx += 1;

                    // Kite back behind friendly shields when enemy melee/cav closes in (Standard+)
                    let urgent_threat = if archer_kite_radius > 0 {
                        enemies
                            .iter()
                            .filter(|e| !matches!(e.role, Role::Ranged | Role::Catapult))
                            .min_by_key(|e| (e.x - f.x).abs().max((e.y - f.y).abs()))
                            .filter(|e| (e.x - f.x).abs().max((e.y - f.y).abs()) <= archer_kite_radius)
                    } else {
                        None
                    };
                    if let Some(threat) = urgent_threat {
                        // Hard & Expert kite straight behind the nearest friendly melee/pike screen!
                        let shelter = if diff >= AiDifficulty::Hard {
                            melee_infantry
                                .iter()
                                .min_by_key(|m| (m.x - f.x).abs() + (m.y - f.y).abs())
                                .map(|m| {
                                    let sx = (m.x + (m.x - threat.x).signum() * 3).clamp(4, DIM as i32 - 5);
                                    let sy = (m.y + (m.y - threat.y).signum() * 3).clamp(4, DIM as i32 - 5);
                                    self.nearest_passable_field_cell(sx, sy)
                                })
                        } else {
                            None
                        };
                        let b = formation_raw(advance_fwd - 6.0, lat as f32);
                        let back = shelter.unwrap_or_else(|| self.nearest_passable_field_cell(b.0, b.1));
                        let rx = (f.x + (f.x - threat.x).signum() * 5).clamp(4, DIM as i32 - 5);
                        let ry = (f.y + (f.y - threat.y).signum() * 5).clamp(4, DIM as i32 - 5);
                        let rx_cell = self.nearest_passable_field_cell(rx, ry);
                        let dest = if (back.0 - threat.x).abs() + (back.1 - threat.y).abs()
                            > (rx_cell.0 - threat.x).abs() + (rx_cell.1 - threat.y).abs()
                        {
                            back
                        } else {
                            rx_cell
                        };
                        self.issue_move(f.id, dest.0, dest.1, 2);
                        continue;
                    }

                    // Shoot priority focus target immediately if within range!
                    let in_range_target = shared_ranged_focus
                        .filter(|e| (e.x - f.x).abs().max((e.y - f.y).abs()) <= range)
                        .or_else(|| {
                            enemies
                                .iter()
                                .filter(|e| (e.x - f.x).abs().max((e.y - f.y).abs()) <= range)
                                .max_by_key(|e| {
                                    let d = (e.x - f.x).abs().max((e.y - f.y).abs());
                                    let bonus = match e.role {
                                        Role::Ranged => 75,
                                        Role::Cavalry => 60,
                                        Role::HeavyMelee => 35,
                                        _ => 10,
                                    };
                                    100 - d * 2 + bonus
                                })
                        });
                    if let Some(target_e) = in_range_target {
                        let _ = self.issue_focus_fire(f.id, target_e.id, range);
                    } else if engaged {
                        // Our main line is engaged and this archer unit is still out of range:
                        // advance directly behind our engaged line to firing range immediately!
                        let aim = shared_ranged_focus.or_else(|| nearest_enemy(f, &enemies));
                        if let Some(te) = aim {
                            let stand = (range - 3) as f32;
                            let dx_e = (f.x - te.x) as f32;
                            let dy_e = (f.y - te.y) as f32;
                            let d_e = (dx_e * dx_e + dy_e * dy_e).sqrt().max(1.0);
                            let gx = (te.x as f32 + dx_e / d_e * stand).round() as i32;
                            let gy = (te.y as f32 + dy_e / d_e * stand).round() as i32;
                            let dest = self.nearest_passable_field_cell(
                                gx.clamp(4, DIM as i32 - 5),
                                gy.clamp(4, DIM as i32 - 5),
                            );
                            self.issue_move(f.id, dest.0, dest.1, 2);
                        }
                    } else {
                        // March tightly 2.5 tiles behind the shield wall!
                        let a = formation_raw(advance_fwd - 2.5, lat as f32);
                        let (ax, ay) = self.nearest_passable_field_cell(a.0, a.1);
                        self.issue_move(f.id, ax, ay, 4);
                    }
                }

                // --- PIKEMEN: Guard the battle line's flanks, counter enemy cavalry, commit in unison! ---
                Role::AntiCav => {
                    let side_sign = if pike_idx % 2 == 0 { -1 } else { 1 };
                    let lat = side_sign * (front_half_w + 2 + (pike_idx / 2) * 3);
                    pike_idx += 1;
                    if f.in_melee {
                        continue;
                    }
                    // 1. Peel enemy melee/cavalry actively diving our archers
                    if let Some(threat) = enemy_threatening_archers(&my_ranged, &enemies, peel_radius) {
                        if (threat.x - f.x).abs().max((threat.y - f.y).abs()) <= 16 {
                            self.issue_attack_unit(f.id, threat);
                            continue;
                        }
                    }
                    // 2. When ENGAGED (or proactive anti-cav screen on Hard/Expert): intercept enemy Knights!
                    if engaged || diff >= AiDifficulty::Hard {
                        if let Some(cav) = en_cavalry
                            .iter()
                            .copied()
                            .min_by_key(|c| (c.x - f.x).abs() + (c.y - f.y).abs())
                        {
                            let d = (cav.x - f.x).abs().max((cav.y - f.y).abs());
                            if d <= cav_intercept_radius && (engaged || d <= 14) {
                                self.issue_attack_unit(f.id, cav);
                                continue;
                            }
                        }
                    }
                    if engaged {
                        if let Some(e) = nearest_enemy(f, &enemies) {
                            let d = (e.x - f.x).abs().max((e.y - f.y).abs());
                            if d <= 10 {
                                self.issue_charge(f.id);
                            } else {
                                self.issue_attack_unit(f.id, e);
                            }
                        }
                    } else {
                        // Hold disciplined flank position aligned with the shield wall!
                        let s = formation_raw(advance_fwd + 1.0, lat as f32);
                        let (sx, sy) = self.nearest_passable_field_cell(s.0, s.1);
                        self.issue_move(f.id, sx, sy, 4);
                    }
                }

                // --- KNIGHTS: Hold strictly on the outer wing until the infantry commits, then
                //     launch a synchronized hammer-and-anvil flank smash around Pikemen! ---
                Role::Cavalry => {
                    let side_sign = if cav_idx % 2 == 0 { 1 } else { -1 };
                    let lat = side_sign * (front_half_w + 6 + (cav_idx / 2) * 3);
                    cav_idx += 1;
                    if f.in_melee {
                        continue;
                    }
                    // 1. Peel enemy non-pike troops diving our archers!
                    if diff >= AiDifficulty::Standard {
                        if let Some(threat) = enemy_threatening_archers(&my_ranged, &enemies, peel_radius) {
                            if threat.role != Role::AntiCav {
                                self.issue_attack_unit(f.id, threat);
                                continue;
                            }
                        }
                    }
                    // 2. NEVER charge solo ahead of the infantry line! Hold wing formation until engaged!
                    if !engaged {
                        let fl = formation_raw(advance_fwd - 1.0, lat as f32);
                        let (fx, fy) = self.nearest_passable_field_cell(fl.0, fl.1);
                        self.issue_move(f.id, fx, fy, 4);
                        continue;
                    }
                    // 3. Synchronized hammer-and-anvil flank strike onto enemy Archers or exposed flank!
                    let best_target = if diff == AiDifficulty::Easy {
                        nearest_enemy(f, &enemies)
                    } else {
                        en_ranged
                            .iter()
                            .copied()
                            .min_by_key(|e| (e.x - f.x).abs() + (e.y - f.y).abs())
                            .or_else(|| {
                                enemies
                                    .iter()
                                    .filter(|e| e.role != Role::AntiCav)
                                    .min_by_key(|e| (e.x - f.x).abs() + (e.y - f.y).abs())
                            })
                            .or_else(|| nearest_enemy(f, &enemies))
                    };
                    if let Some(target) = best_target {
                        let d = (target.x - f.x).abs().max((target.y - f.y).abs());
                        let pikes_in_way = diff >= AiDifficulty::Standard
                            && en_pikes.iter().any(|p| {
                                let mid_x = (f.x + target.x) / 2;
                                let mid_y = (f.y + target.y) / 2;
                                (p.x - mid_x).abs().max((p.y - mid_y).abs())
                                    <= if diff >= AiDifficulty::Hard { 7 } else { 5 }
                            });
                        if pikes_in_way && d > 8 {
                            // Hard & Expert dynamically pick the flank with FEWER enemy Pikemen!
                            let flank_dir = if diff >= AiDifficulty::Hard {
                                let mut left_pikes = 0i32;
                                let mut right_pikes = 0i32;
                                for p in &en_pikes {
                                    let rx = (p.x - anchor_cx) as f32;
                                    let ry = (p.y - anchor_cy) as f32;
                                    if rx * px + ry * py >= 0.0 {
                                        right_pikes += 1;
                                    } else {
                                        left_pikes += 1;
                                    }
                                }
                                if left_pikes < right_pikes { -1.0 } else if right_pikes < left_pikes { 1.0 } else { side_sign as f32 }
                            } else {
                                side_sign as f32
                            };
                            let swing = if diff >= AiDifficulty::Expert { 10.0 } else { 7.5 };
                            let fx = ((f.x + target.x) as f32 * 0.5 + px * (swing * flank_dir))
                                .round() as i32;
                            let fy = ((f.y + target.y) as f32 * 0.5 + py * (swing * flank_dir))
                                .round() as i32;
                            let dest = self.nearest_passable_field_cell(
                                fx.clamp(4, DIM as i32 - 5),
                                fy.clamp(4, DIM as i32 - 5),
                            );
                            self.issue_move(f.id, dest.0, dest.1, 2);
                        } else if d <= 9 {
                            self.issue_charge(f.id);
                        } else {
                            self.issue_attack_unit(f.id, target);
                        }
                    }
                }

                // --- HEAVY MELEE & PEASANTS: Unified shield wall marching shoulder-to-shoulder,
                //     smashing into the enemy line TOGETHER on engagement! ---
                Role::HeavyMelee | Role::Peasant => {
                    let lat = if front_idx == 0 {
                        0
                    } else {
                        let sign = if front_idx % 2 == 1 { -1 } else { 1 };
                        sign * (((front_idx + 1) / 2) * 3)
                    };
                    front_idx += 1;
                    if f.in_melee {
                        continue;
                    }
                    // Peel enemies diving our archers
                    if diff >= AiDifficulty::Standard {
                        if let Some(threat) = enemy_threatening_archers(&my_ranged, &enemies, peel_radius) {
                            if (threat.x - f.x).abs().max((threat.y - f.y).abs()) <= 12 {
                                self.issue_attack_unit(f.id, threat);
                                continue;
                            }
                        }
                    }
                    if engaged {
                        // Everyone commits together — NEVER hold back once battle is joined!
                        if let Some(e) = nearest_enemy(f, &enemies) {
                            let d = (e.x - f.x).abs().max((e.y - f.y).abs());
                            if d <= 10 {
                                self.issue_charge(f.id);
                            } else {
                                self.issue_attack_unit(f.id, e);
                            }
                        }
                    } else {
                        // Advance shoulder-to-shoulder in one disciplined battle line!
                        let fwd_off = if f.role == Role::HeavyMelee { 2.0 } else { 0.5 };
                        let s = formation_raw(advance_fwd + fwd_off, lat as f32);
                        let (sx, sy) = self.nearest_passable_field_cell(s.0, s.1);
                        self.issue_move(f.id, sx, sy, 4);
                    }
                }

                Role::Catapult => {
                    if let Some(e) = nearest_enemy(f, &enemies) {
                        let _ = self.issue_focus_fire(f.id, e.id, 20);
                    }
                }
                Role::Ram | Role::Tower | Role::Oil => {}
            }
        }
    }

    /// Determine whether the direct line from `from` to `to` is open, or whether rivers/lakes/
    /// barriers require routing the whole army through one shared bridge or pass.
    /// Returns `(waypoint_x, waypoint_y, via_chokepoint)`.
    fn field_advance_waypoint(&self, from: (i32, i32), to: (i32, i32)) -> (i32, i32, bool) {
        let dx = to.0 - from.0;
        let dy = to.1 - from.1;
        let steps = dx.abs().max(dy.abs()).max(1);
        let mut line_blocked = false;
        for s in 1..steps {
            let cx = (from.0 + dx * s / steps).clamp(1, DIM as i32 - 2) as usize;
            let cy = (from.1 + dy * s / steps).clamp(1, DIM as i32 - 2) as usize;
            let c = self.field.at(cx, cy);
            if c.impassable()
                || c.surface == SURFACE_WATER
                || c.terrain == crate::terrain::id::WATER
            {
                line_blocked = true;
                break;
            }
        }
        if !line_blocked {
            return (to.0, to.1, false);
        }

        // Fast 4-connected BFS from `to` over passable dry field cells to find the shortest
        // unified bridge/pass corridor from `from` to `to`!
        let start = self.nearest_passable_field_cell(from.0, from.1);
        let goal = self.nearest_passable_field_cell(to.0, to.1);
        let start_idx = start.1 as usize * DIM + start.0 as usize;
        let goal_idx = goal.1 as usize * DIM + goal.0 as usize;
        let mut dist = vec![u16::MAX; DIM * DIM];
        let mut q = std::collections::VecDeque::new();
        dist[goal_idx] = 0;
        q.push_back(goal_idx);
        while let Some(cur) = q.pop_front() {
            if cur == start_idx {
                break;
            }
            let d = dist[cur].saturating_add(1);
            let cx = (cur % DIM) as i32;
            let cy = (cur / DIM) as i32;
            for (ox, oy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let nx = cx + ox;
                let ny = cy + oy;
                if nx <= 1 || ny <= 1 || nx >= DIM as i32 - 2 || ny >= DIM as i32 - 2 {
                    continue;
                }
                let ni = ny as usize * DIM + nx as usize;
                if dist[ni] != u16::MAX {
                    continue;
                }
                let c = self.field.cells[ni];
                if c.impassable()
                    || c.surface == SURFACE_WATER
                    || c.terrain == crate::terrain::id::WATER
                {
                    continue;
                }
                dist[ni] = d;
                q.push_back(ni);
            }
        }
        if dist[start_idx] == u16::MAX {
            return (to.0, to.1, false);
        }
        // Step ~12 cells down the shortest path gradient so every unit marches cleanly toward
        // the exact same bridgehead/pass!
        let mut cur = start_idx;
        for _ in 0..12 {
            if cur == goal_idx {
                break;
            }
            let cx = (cur % DIM) as i32;
            let cy = (cur / DIM) as i32;
            let mut best = cur;
            let mut best_d = dist[cur];
            for (ox, oy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let nx = cx + ox;
                let ny = cy + oy;
                if nx <= 1 || ny <= 1 || nx >= DIM as i32 - 2 || ny >= DIM as i32 - 2 {
                    continue;
                }
                let ni = ny as usize * DIM + nx as usize;
                if dist[ni] < best_d {
                    best_d = dist[ni];
                    best = ni;
                }
            }
            if best == cur {
                break;
            }
            cur = best;
        }
        ((cur % DIM) as i32, (cur / DIM) as i32, true)
    }

    /// Snap a formation waypoint to the nearest passable non-water cell so formation slots
    /// never point into a river, lake, or boulder outcrop!
    fn nearest_passable_field_cell(&self, x: i32, y: i32) -> (i32, i32) {
        for r in 0..=8i32 {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dy.abs() != r {
                        continue;
                    }
                    let nx = (x + dx).clamp(2, DIM as i32 - 3) as usize;
                    let ny = (y + dy).clamp(2, DIM as i32 - 3) as usize;
                    let c = self.field.at(nx, ny);
                    if !c.impassable()
                        && c.surface != SURFACE_WATER
                        && c.terrain != crate::terrain::id::WATER
                    {
                        return (nx as i32, ny as i32);
                    }
                }
            }
        }
        (x.clamp(2, DIM as i32 - 3), y.clamp(2, DIM as i32 - 3))
    }

    // =========================================================================
    // SPATIAL & TACTICAL GEOMETRY HELPERS (100% DETERMINISTIC)
    // =========================================================================

    fn is_inside_castle(&self, x: i32, y: i32) -> bool {
        let c = self.field.at(x.clamp(0, 79) as usize, y.clamp(0, 79) as usize);
        matches!(c.surface, SURFACE_BAILEY | SURFACE_RAMPART_WALK | SURFACE_KEEP)
            || c.elevation >= 2
    }

    fn find_intact_gate_cells(&self) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        for y in 2..DIM - 2 {
            for x in 2..DIM - 2 {
                let c = self.field.at(x, y);
                let is_gate = (c.flags & (FLAG_WALL | FLAG_DRAWBRIDGE) != 0
                    || c.surface == SURFACE_WALL
                    || c.surface == SURFACE_DRAWBRIDGE)
                    && c.surface != SURFACE_COLLAPSED
                    && c.surface != SURFACE_BAILEY;
                if is_gate {
                    out.push((x as i32, y as i32));
                }
            }
        }
        out
    }

    fn find_breach_cells(&self) -> Option<(i32, i32)> {
        self.find_all_breach_cells().into_iter().next()
    }

    fn find_all_breach_cells(&self) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        for y in 2..DIM - 2 {
            for x in 2..DIM - 2 {
                let c = self.field.at(x, y);
                if c.surface == SURFACE_COLLAPSED {
                    out.push((x as i32, y as i32));
                }
            }
        }
        // If gate was smashed or drawbridge lowered, include the gate entrance corridor!
        if self.siege.gate_breached || self.ai.drawbridge_down {
            // Find passable bailey/drawbridge tiles bordering open field on the south side
            let keep = self.keep_cell();
            for y in (keep.1 as usize + 2)..(DIM - 3) {
                for x in 4..DIM - 4 {
                    let c = self.field.at(x, y);
                    if !c.impassable() && (c.surface == SURFACE_BAILEY || c.flags & FLAG_DRAWBRIDGE != 0) {
                        let south = self.field.at(x, y + 1);
                        if !south.impassable() && south.surface != SURFACE_BAILEY && south.surface != SURFACE_WATER {
                            out.push((x as i32, y as i32));
                        }
                    }
                }
            }
        }
        out
    }

    /// Pick an adaptive assault target cell along the castle's outer perimeter.
    /// Avoids sectors stacked with enemy archers/oil and pivots flanks over time if stalled!
    fn pick_adaptive_assault_target(
        &self,
        army_cx: i32,
        army_cy: i32,
        keep: (i32, i32),
        intact_gates: &[(i32, i32)],
        breach_cells: &[(i32, i32)],
        enemies: &[UnitInfo],
        diff: AiDifficulty,
    ) -> (i32, i32) {
        if !breach_cells.is_empty() {
            return *breach_cells
                .iter()
                .min_by_key(|&&(bx, by)| (bx - army_cx).abs() + (by - army_cy).abs())
                .unwrap();
        }

        // Gather candidate targets: gate center + outer destructible walls facing attackers
        let mut candidates: Vec<(i32, i32)> = Vec::new();
        if !intact_gates.is_empty() {
            let gx = intact_gates.iter().map(|&(x, _)| x).sum::<i32>() / intact_gates.len() as i32;
            let gy = intact_gates.iter().map(|&(_, y)| y).sum::<i32>() / intact_gates.len() as i32;
            candidates.push((gx, gy));
        }

        // Sample outer destructible walls every 4 cells along the castle's south/west/east outer walls
        for y in (keep.1 as usize).min(DIM - 5)..(DIM - 4) {
            for x in (4..DIM - 4).step_by(4) {
                let c = self.field.at(x, y);
                if (1..4).contains(&c.elevation) && c.surface == SURFACE_RAMPART_WALK {
                    // Must face exterior (grass or water within 2 cells south/east/west)
                    let outer = self.field.at(x, (y + 1).min(DIM - 1)).elevation == 0
                        || self.field.at(x, (y + 2).min(DIM - 1)).elevation == 0;
                    if outer {
                        candidates.push((x as i32, y as i32));
                    }
                }
            }
        }
        if candidates.is_empty() {
            return (keep.0, (keep.1 + 10).min(DIM as i32 - 5));
        }

        // Adaptive flank pivot: if battle stalls with zero breach AND we haven't already
        // invested in digging a moat causeway, bias toward an alternate flank!
        let pivot_interval = match diff {
            AiDifficulty::Easy => 2400,
            AiDifficulty::Standard => 1000,
            AiDifficulty::Hard => 750,
            AiDifficulty::Expert => 550,
        };
        let pivot_phase = if self.siege.moat_filled > 0 { 0 } else { (self.tick / pivot_interval) % 3 };
        let (oil_weight, archer_weight) = match diff {
            AiDifficulty::Easy => (0, 0),
            AiDifficulty::Standard => (45, 18),
            AiDifficulty::Hard => (70, 28),
            AiDifficulty::Expert => (95, 38),
        };

        *candidates
            .iter()
            .min_by_key(|&&(cx, cy)| {
                let dist = (cx - army_cx).abs() + (cy - army_cy).abs();
                // Count defender archer & oil threat covering this candidate
                let mut def_threat = 0i32;
                for e in enemies {
                    let ed = (e.x - cx).abs().max((e.y - cy).abs());
                    if e.role == Role::Oil && ed <= 6 {
                        def_threat += oil_weight;
                    } else if e.role == Role::Ranged && ed <= 14 {
                        def_threat += archer_weight;
                    }
                }
                // Count water depth directly south of candidate
                let mut water_depth = 0i32;
                for dy in 1..=8 {
                    let sy = (cy + dy).min(DIM as i32 - 1) as usize;
                    if self.field.at(cx as usize, sy).surface == SURFACE_WATER {
                        water_depth += 5;
                    }
                }
                // Prefer intact gate when we have rams or low threat, otherwise allow flank pivot
                let pivot_bias = match pivot_phase {
                    1 => (cx - (keep.0 - 12)).abs(),
                    2 => (cx - (keep.0 + 12)).abs(),
                    _ => 0,
                };
                dist + def_threat + water_depth + pivot_bias
            })
            .unwrap()
    }

    /// Fast 4-connected BFS over dry, passable ground (`!impassable() && surface != SURFACE_WATER`,
    /// respecting `can_step_elevation`) starting from `seeds`. Ignores transient friendly figures so
    /// moving teammates never falsely look like permanent walls or water!
    fn dry_reachable_grid(&self, seeds: &[(i32, i32)]) -> Vec<bool> {
        self.dry_reachable_grid_ex(seeds, false)
    }

    fn dry_reachable_grid_ex(&self, seeds: &[(i32, i32)], ground_only: bool) -> Vec<bool> {
        let mut visited = vec![false; DIM * DIM];
        let mut queue = std::collections::VecDeque::new();
        for &(sx, sy) in seeds {
            // Find exact seed or nearest dry passable tile within radius 3
            let mut found = None;
            'ring: for r in 0..=3i32 {
                for dy in -r..=r {
                    for dx in -r..=r {
                        let x = (sx + dx).clamp(1, DIM as i32 - 2) as usize;
                        let y = (sy + dy).clamp(1, DIM as i32 - 2) as usize;
                        let c = self.field.at(x, y);
                        if !c.impassable()
                            && c.surface != SURFACE_WATER
                            && (!ground_only || c.elevation <= 1)
                        {
                            found = Some(y * DIM + x);
                            break 'ring;
                        }
                    }
                }
            }
            if let Some(idx) = found {
                if !visited[idx] {
                    visited[idx] = true;
                    queue.push_back(idx);
                }
            }
        }
        while let Some(cur) = queue.pop_front() {
            let cx = (cur % DIM) as i32;
            let cy = (cur / DIM) as i32;
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let nx = cx + dx;
                let ny = cy + dy;
                if nx <= 0 || ny <= 0 || nx >= DIM as i32 - 1 || ny >= DIM as i32 - 1 {
                    continue;
                }
                let nidx = ny as usize * DIM + nx as usize;
                if visited[nidx] {
                    continue;
                }
                let nc = self.field.cells[nidx];
                if nc.impassable() || nc.surface == SURFACE_WATER {
                    continue;
                }
                if ground_only && nc.elevation >= 2 {
                    continue;
                }
                // Closed gates and drawbridges (`elevation <= 1` with `FLAG_WALL`/`FLAG_DRAWBRIDGE`)
                // block attacker movement until smashed open!
                if nc.elevation <= 1
                    && nc.surface != SURFACE_COLLAPSED
                    && nc.flags & (FLAG_WALL | FLAG_DRAWBRIDGE) != 0
                {
                    continue;
                }
                if !self.can_step_cells(cur, nidx) {
                    continue;
                }
                visited[nidx] = true;
                queue.push_back(nidx);
            }
        }
        visited
    }

    /// True iff `reach` reaches `target` itself (when passable) OR a ground-level (`elevation <= 1`)
    /// dry cell orthogonally adjacent to `target` (e.g. standing right outside a gate/breach!).
    fn dry_reaches_adjacent(&self, reach: &[bool], target: (i32, i32)) -> bool {
        let tx = target.0.clamp(1, DIM as i32 - 2) as usize;
        let ty = target.1.clamp(1, DIM as i32 - 2) as usize;
        if reach[ty * DIM + tx] {
            return true;
        }
        let target_elev = self.field.at(tx, ty).elevation;
        for (dx, dy) in [(-1i32, 0), (1, 0), (0, -1), (0, 1)] {
            let nx = (tx as i32 + dx).clamp(1, DIM as i32 - 2) as usize;
            let ny = (ty as i32 + dy).clamp(1, DIM as i32 - 2) as usize;
            if reach[ny * DIM + nx] {
                let ne = self.field.at(nx, ny).elevation;
                if ne <= target_elev.saturating_add(1) && ne <= 1 {
                    return true;
                }
            }
        }
        false
    }

    /// Find moat water cells on the **reachable dry shoreline frontier** blocking dry passage to
    /// `target`. Returns empty iff `reach` ALREADY connects on dry passable land all the way to
    /// `target` (zero false positives from side towers or off-axis dry columns!).
    /// Frontier cells are sorted closest to `target` first so diggers relentlessly push a straight
    /// causeway all the way to the breached wall/gate without ever stopping partway across!
    fn find_moat_frontier_cells(&self, reach: &[bool], target: (i32, i32)) -> Vec<(i32, i32)> {
        if self.dry_reaches_adjacent(reach, target) {
            return Vec::new();
        }
        let (tx, ty) = target;
        let mut all_frontier: Vec<(i32, i32)> = Vec::new();
        for y in 2..DIM - 2 {
            for x in 2..DIM - 2 {
                if self.field.at(x, y).surface != SURFACE_WATER {
                    continue;
                }
                let touches_dry = [(-1i32, 0), (1, 0), (0, -1), (0, 1)].iter().any(|&(dx, dy)| {
                    let nx = (x as i32 + dx) as usize;
                    let ny = (y as i32 + dy) as usize;
                    reach[ny * DIM + nx] && self.field.at(nx, ny).elevation == 0
                });
                if touches_dry {
                    all_frontier.push((x as i32, y as i32));
                }
            }
        }
        if all_frontier.is_empty() {
            return Vec::new();
        }
        // Prefer frontier cells directly in the assault corridor toward `target` (±3, then ±7, then all)
        let mut corridor: Vec<(i32, i32)> = all_frontier
            .iter()
            .copied()
            .filter(|&(wx, wy)| (wx - tx).abs() <= 3 && (wy - ty).abs() <= 16)
            .collect();
        if corridor.is_empty() {
            corridor = all_frontier
                .iter()
                .copied()
                .filter(|&(wx, wy)| (wx - tx).abs() <= 7 && (wy - ty).abs() <= 20)
                .collect();
        }
        if corridor.is_empty() {
            corridor = all_frontier;
        }
        // Sort closest to `target` FIRST (heavier horizontal penalty keeps the trench straight!)
        corridor.sort_by_key(|&(wx, wy)| ((wx - tx).abs() * 2 + (wy - ty).abs(), (wx - tx).abs()));
        corridor.truncate(8);
        corridor
    }

    /// Return the starting deployment position for a Battering Ram unit so when no valid reachable
    /// breakable gate remains it retreats cleanly to its starting position clear of friendly troops.
    fn ram_start_pos(&self, unit_id: usize, fallback_gate: (i32, i32)) -> (i32, i32) {
        let valid_slots: Vec<(i32, i32)> = self
            .field
            .deploy_side4
            .iter()
            .copied()
            .filter(|&(x, y)| x > 2 && y > 2 && (x as usize) < DIM - 2 && (y as usize) < DIM - 2)
            .map(|(x, y)| (x as i32, y as i32))
            .collect();
        if !valid_slots.is_empty() {
            return valid_slots[unit_id % valid_slots.len()];
        }
        let flank_sign = if unit_id % 2 == 0 { 1 } else { -1 };
        (
            (fallback_gate.0 + flank_sign * 10).clamp(5, DIM as i32 - 6),
            (fallback_gate.1 + 16).max(62).min(DIM as i32 - 5),
        )
    }

    fn moat_blocks_point(&self, bx: i32, by: i32, army_cy: i32) -> bool {
        let reach = self.dry_reachable_grid(&[(bx, army_cy)]);
        !self.dry_reaches_adjacent(&reach, (bx, by))
    }

    /// Return true iff a rock fired from `from` toward `to` hits a still-intact destructible
    /// stone curtain wall (`0 < elevation < 4`, NEVER wooden doors/drawbridges!) WITHOUT clipping
    /// any unbreakable tall tower (`elevation >= 4`) along or ±1 laterally adjacent to the flight ray!
    fn trebuchet_has_clear_shot(&self, from: (i32, i32), to: (i32, i32)) -> bool {
        let tx = to.0.clamp(0, DIM as i32 - 1) as usize;
        let ty = to.1.clamp(0, DIM as i32 - 1) as usize;
        let target_cell = self.field.at(tx, ty);
        if !crate::siege::shot_damages_wall(&target_cell)
            || target_cell.elevation == 0
            || target_cell.elevation >= crate::missile::WALL_TOO_HIGH
            || target_cell.flags & FLAG_DRAWBRIDGE != 0
            || target_cell.surface == SURFACE_COLLAPSED
            || target_cell.surface == SURFACE_BAILEY
        {
            return false;
        }
        let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()).max(1);
        for s in 1..=steps {
            let sx = (from.0 + (to.0 - from.0) * s / steps).clamp(0, DIM as i32 - 1);
            let sy = (from.1 + (to.1 - from.1) * s / steps).clamp(0, DIM as i32 - 1);
            let c = self.field.at(sx as usize, sy as usize);
            if crate::siege::shot_damages_wall(&c) {
                return c.elevation > 0
                    && c.elevation < crate::missile::WALL_TOO_HIGH
                    && c.surface != SURFACE_COLLAPSED
                    && c.surface != SURFACE_BAILEY;
            }
            if s < steps {
                for oy in -1..=1i32 {
                    for ox in -1..=1i32 {
                        let nx = (sx + ox).clamp(0, DIM as i32 - 1) as usize;
                        let ny = (sy + oy).clamp(0, DIM as i32 - 1) as usize;
                        if self.field.at(nx, ny).elevation >= crate::missile::WALL_TOO_HIGH {
                            return false;
                        }
                    }
                }
            }
        }
        false
    }

    /// Strategic trebuchet stone-wall selector:
    /// - Strictly destructible masonry walls (`0 < elevation < 4`) — NEVER wooden doors/drawbridges
    ///   and NEVER tall unbreakable towers (`elevation >= 4`) or any wall within ±1 cell behind one!
    fn pick_strategic_trebuchet_target(
        &self,
        shooter: (i32, i32),
        anchor: (i32, i32),
        keep: (i32, i32),
        dry_entries: &[(i32, i32)],
    ) -> Option<(i32, i32)> {
        let mut best: Option<(i32, (i32, i32))> = None;

        // Scan all destructible outer stone curtain walls (`0 < elevation < 4`)
        for y in 2..DIM - 2 {
            for x in 2..DIM - 2 {
                let c = self.field.at(x, y);
                if c.elevation == 0
                    || c.elevation >= 4
                    || c.flags & FLAG_DRAWBRIDGE != 0
                    || c.surface == SURFACE_COLLAPSED
                    || c.surface == SURFACE_BAILEY
                {
                    continue;
                }
                if c.surface != SURFACE_RAMPART_WALK && c.surface != SURFACE_WALL {
                    continue;
                }
                // Must face exterior (bordering low ground/water/collapsed)
                let outer = [(-1i32, 0), (1, 0), (0, -1), (0, 1)].iter().any(|&(dx, dy)| {
                    let nc = self.field.at((x as i32 + dx) as usize, (y as i32 + dy) as usize);
                    nc.elevation == 0 && nc.surface != SURFACE_BAILEY
                });
                if !outer {
                    continue;
                }
                // Strict ±1 lateral safety corridor south of this wall: reject if ANY tall
                // `elevation >= 4` barbican/corner tower stands in front or immediately beside the shot lane!
                let tall_in_corridor = (1..=10i32).any(|dy| {
                    let sy = (y as i32 + dy).min(DIM as i32 - 1) as usize;
                    (-1..=1i32).any(|dx| {
                        let sx = (x as i32 + dx).clamp(0, DIM as i32 - 1) as usize;
                        self.field.at(sx, sy).elevation >= 4
                    })
                });
                if tall_in_corridor {
                    continue;
                }
                // Check if punching through here actually leads into the bailey within 4 tiles!
                let leads_to_bailey = (1..=4i32).any(|dy| {
                    let ny = (y as i32 - dy).max(0) as usize;
                    self.field.at(x, ny).surface == SURFACE_BAILEY
                });

                let mut score = (x as i32 - anchor.0).abs() + (y as i32 - anchor.1).abs();
                if !leads_to_bailey {
                    score += 24;
                }
                if !self.trebuchet_has_clear_shot(shooter, (x as i32, y as i32)) {
                    score += 18;
                }
                if c.terrain > 1 {
                    score -= (c.terrain as i32) * 3;
                }
                if !dry_entries.is_empty() {
                    let min_d_entry = dry_entries
                        .iter()
                        .map(|&(ex, ey)| (ex - x as i32).abs() + (ey - y as i32).abs())
                        .min()
                        .unwrap_or(0);
                    if min_d_entry < 5 {
                        score += 40;
                    } else if (8..=18).contains(&min_d_entry) {
                        score -= 12;
                    }
                }
                let keep_bias = ((y as i32 - keep.1).abs() < 2) as i32 * 8;
                score += keep_bias;
                if best.is_none_or(|(bs, _)| score < bs) {
                    best = Some((score, (x as i32, y as i32)));
                }
            }
        }
        best.map(|(_, p)| p)
    }

    /// Locate an inner keep/citadel doorway (`G` door or `U` raised inner walk `gfx == 224`)
    /// close to `keep` (e.g. Royal Castle's north inner rampart door on the opposite side of the Keep!).
    fn find_inner_keep_door(&self, keep: (i32, i32)) -> Option<(i32, i32)> {
        let mut sx = 0i32;
        let mut sy = 0i32;
        let mut n = 0i32;
        for y in (keep.1 - 16).max(2)..=(keep.1 + 16).min(DIM as i32 - 3) {
            for x in (keep.0 - 12).max(2)..=(keep.0 + 12).min(DIM as i32 - 3) {
                let c = self.field.at(x as usize, y as usize);
                // Match inner raised entry (`gfx == 224` `U` walk) or inner keep door (`FLAG_WALL` near keep)
                if c.gfx == 224 || (c.flags & FLAG_WALL != 0 && (y - keep.1).abs() <= 14) {
                    sx += x;
                    sy += y;
                    n += 1;
                }
            }
        }
        (n > 0).then(|| (sx / n, sy / n))
    }

    /// Route the unified army cleanly AROUND an inner citadel wall to its opposite-side doorway
    /// (e.g. Royal Castle's north inner door -> stairs -> south Keep flag) instead of letting units
    /// get stuck against the solid south face of the inner rampart!
    fn unified_castle_waypoint(
        &self,
        from: (i32, i32),
        goal: (i32, i32),
        keep: (i32, i32),
        inner_door: Option<(i32, i32)>,
    ) -> (i32, i32) {
        let Some((dx, dy)) = inner_door else {
            return goal;
        };
        // Only apply citadel wrap-around routing when heading toward the Keep (`goal == keep`)
        // AND the inner doorway sits NORTH of the Keep (`dy < keep.1 - 3`) while this unit is still
        // on low bailey ground south of the inner doorway!
        let from_elev = self
            .field
            .at(from.0.clamp(0, 79) as usize, from.1.clamp(0, 79) as usize)
            .elevation;
        let heading_north_citadel =
            goal == keep || (goal.0 - dx).abs().max((goal.1 - dy).abs()) <= 4;
        if heading_north_citadel && dy < keep.1 - 3 && from_elev < 2 {
            // Stage 1: If still south of the inner door (`from.1 > dy + 1`), swing cleanly around the
            // west or east bailey aisle (`keep.0 ± 11`) to reach the north courtyard outside the door!
            if from.1 > dy + 1 && (from.0 - keep.0).abs() < 9 {
                let side = if from.0 <= keep.0 { -11 } else { 11 };
                let flank_x = (keep.0 + side).clamp(6, DIM as i32 - 7);
                let flank_y = (dy - 2).max(6);
                return self
                    .nearest_interior_cell(flank_x, flank_y)
                    .unwrap_or((flank_x, flank_y));
            }
            // Stage 2: Once north/beside the inner door, drive straight into the inner door (`dx, dy`)!
            if (from.0 - dx).abs().max((from.1 - dy).abs()) > 3 {
                return (dx, dy);
            }
        }
        goal
    }

    /// Group all breach/smashed-gate cells into distinct assault entry points spaced >= 6 cells apart.
    fn find_distinct_entries(&self, breach_cells: &[(i32, i32)], army_cx: i32, army_cy: i32) -> Vec<(i32, i32)> {
        let mut sorted: Vec<(i32, i32)> = breach_cells.to_vec();
        sorted.sort_by_key(|&(bx, by)| {
            let moat_pen = if self.moat_blocks_point(bx, by, army_cy) { 80 } else { 0 };
            (bx - army_cx).abs() + (by - army_cy).abs() + moat_pen
        });
        let mut distinct: Vec<(i32, i32)> = Vec::new();
        for p in sorted {
            if distinct.iter().all(|&(dx, dy)| (dx - p.0).abs().max((dy - p.1).abs()) >= 6) {
                distinct.push(p);
            }
        }
        distinct
    }

    /// Find passable rampart stairs (`elevation == 1 && !impassable` adjacent to `elevation == 2`)
    /// near the assault sector so stuck/flanking infantry climb onto the walls instead of stalling!
    fn find_accessible_stairs(&self, anchor: (i32, i32)) -> Vec<(i32, i32)> {
        let mut stairs: Vec<(i32, (i32, i32))> = Vec::new();
        for y in 2..DIM - 2 {
            for x in 2..DIM - 2 {
                let c = self.field.at(x, y);
                if (c.elevation == 1 || c.surface == SURFACE_COLLAPSED) && !c.impassable() {
                    let touches_wall = [(-1i32, 0), (1, 0), (0, -1), (0, 1)].iter().any(|&(dx, dy)| {
                        let nc = self.field.at((x as i32 + dx) as usize, (y as i32 + dy) as usize);
                        nc.elevation == 2 && !nc.impassable()
                    });
                    if touches_wall {
                        let d = (x as i32 - anchor.0).abs() + (y as i32 - anchor.1).abs();
                        stairs.push((d, (x as i32, y as i32)));
                    }
                }
            }
        }
        stairs.sort_by_key(|&(d, p)| (d, p.0, p.1));
        stairs.into_iter().take(6).map(|(_, p)| p).collect()
    }

    /// Detect whether a unit is jammed/stalled in a doorway bottleneck (most figures barred/idle
    /// while packed behind friendly figures instead of advancing toward their target).
    fn is_unit_stuck_in_choke(&self, unit: usize) -> bool {
        let members = self.members(unit);
        if members.is_empty() {
            return false;
        }
        let u = self.units.get(unit);
        let dist_tgt = (u.x as i32 - u.target_x as i32)
            .abs()
            .max((u.y as i32 - u.target_y as i32).abs());
        if dist_tgt <= 3 {
            return false;
        }
        let stalled = members
            .iter()
            .filter(|&&m| {
                let f = &self.fighters[m];
                let sf = &self.sim.figures[f.sim];
                f.barred >= 2 || (sf.state == State::Idle && f.path.is_empty())
            })
            .count();
        stalled * 2 >= members.len()
    }

    fn best_rampart_dock_near(&self, anchor: (i32, i32), enemies: &[UnitInfo]) -> Option<(i32, i32)> {
        let mut best: Option<(i32, (i32, i32))> = None;
        for y in 2..DIM - 2 {
            for x in 2..DIM - 2 {
                let c = self.field.at(x, y);
                if c.surface != SURFACE_RAMPART_WALK || c.elevation < 2 || c.elevation >= 4 {
                    continue;
                }
                let d = (x as i32 - anchor.0).abs() + (y as i32 - anchor.1).abs();
                let oil_pen: i32 = enemies
                    .iter()
                    .filter(|e| e.role == Role::Oil && (e.x - x as i32).abs().max((e.y - y as i32).abs()) <= 5)
                    .count() as i32
                    * 30;
                let score = d + oil_pen;
                if best.is_none_or(|(bs, _)| score < bs) {
                    best = Some((score, (x as i32, y as i32)));
                }
            }
        }
        best.map(|(_, p)| p)
    }

    fn attacker_threat_centroid(&self, enemies: &[UnitInfo]) -> (i32, i32) {
        let mut sx = 0i32;
        let mut sy = 0i32;
        let mut wsum = 0i32;
        for e in enemies {
            let w = if e.digging {
                6
            } else if matches!(e.role, Role::Ram | Role::Tower) {
                5
            } else if self.is_inside_castle(e.x, e.y) {
                8
            } else {
                2
            };
            sx += e.x * w;
            sy += e.y * w;
            wsum += w;
        }
        if wsum > 0 {
            (sx / wsum, sy / wsum)
        } else {
            (40, 60)
        }
    }

    /// Find passable elevated rampart cells (`elevation >= 2 && !impassable`) closest to `threat`,
    /// spaced out slightly so multiple defender archer units spread nicely along the threatened wall!
    fn best_rampart_vantages(
        &self,
        threat: (i32, i32),
        max_count: usize,
        min_spacing: i32,
    ) -> Vec<(i32, i32)> {
        let mut cand: Vec<(i32, (i32, i32))> = Vec::new();
        for y in 2..DIM - 2 {
            for x in 2..DIM - 2 {
                let c = self.field.at(x, y);
                if c.elevation >= 2 && !c.impassable() && c.surface == SURFACE_RAMPART_WALK {
                    let d = (x as i32 - threat.0).abs() + (y as i32 - threat.1).abs();
                    cand.push((d, (x as i32, y as i32)));
                }
            }
        }
        cand.sort_by_key(|&(d, p)| (d, p.0, p.1));
        let mut chosen: Vec<(i32, i32)> = Vec::new();
        for (_, p) in cand {
            if chosen.iter().all(|&(cx, cy)| (cx - p.0).abs().max((cy - p.1).abs()) >= min_spacing) {
                chosen.push(p);
                if chosen.len() >= max_count {
                    break;
                }
            }
        }
        chosen
    }

    /// Find damaged outer wall cells nearing collapse (`damage >= WALL_DAMAGE_MAX / 2`)
    /// so Hard & Expert garrison defenders pre-position melee behind them before the breach opens!
    fn find_weakening_wall_cells(&self) -> Vec<(i32, i32)> {
        let threshold = (crate::missile::WALL_DAMAGE_MAX / 2).max(1);
        let mut out = Vec::new();
        for y in 2..DIM - 2 {
            for x in 2..DIM - 2 {
                let c = self.field.at(x, y);
                if c.elevation > 0
                    && c.elevation < 4
                    && (c.surface == SURFACE_RAMPART_WALK || c.surface == SURFACE_WALL)
                    && c.terrain >= threshold
                {
                    out.push((x as i32, y as i32));
                }
            }
        }
        out
    }

    /// Find the high-wall cell (`elevation >= 2 && !impassable`) with the densest enemy cluster
    /// directly below it (within `radius` cells) for immediate Boiling Oil pouring!
    fn find_best_oil_pour_cell(&self, enemies: &[UnitInfo], radius: i32) -> Option<(i32, i32)> {
        let mut best: Option<(i32, (i32, i32))> = None;
        for y in 2..DIM - 2 {
            for x in 2..DIM - 2 {
                let c = self.field.at(x, y);
                if c.elevation < 2 || c.impassable() || c.surface != SURFACE_RAMPART_WALK {
                    continue;
                }
                let mut near_enemies = 0i32;
                for e in enemies {
                    let d = (e.x - x as i32).abs().max((e.y - y as i32).abs());
                    if d <= radius {
                        near_enemies += e.figures as i32
                            + if matches!(e.role, Role::Ram | Role::Tower) { 10 } else { 0 }
                            + if e.digging { 6 } else { 0 };
                    }
                }
                if near_enemies >= 2 && best.is_none_or(|(bn, _)| near_enemies > bn) {
                    best = Some((near_enemies, (x as i32, y as i32)));
                }
            }
        }
        best.map(|(_, p)| p)
    }

    fn nearest_interior_cell(&self, x: i32, y: i32) -> Option<(i32, i32)> {
        let mut best: Option<(i32, (i32, i32))> = None;
        for r in 0..16i32 {
            for cy in (y - r).max(2)..=(y + r).min(DIM as i32 - 3) {
                for cx in (x - r).max(2)..=(x + r).min(DIM as i32 - 3) {
                    let c = self.field.at(cx as usize, cy as usize);
                    if !c.impassable() && (c.surface == SURFACE_BAILEY || c.surface == SURFACE_KEEP) {
                        let d = (cx - x).abs() + (cy - y).abs();
                        if best.is_none_or(|(bd, _)| d < bd) {
                            best = Some((d, (cx, cy)));
                        }
                    }
                }
            }
            if best.is_some() {
                break;
            }
        }
        best.map(|(_, p)| p)
    }
}

fn centroid(units: &[UnitInfo]) -> (i32, i32) {
    if units.is_empty() {
        return (40, 40);
    }
    let sx: i32 = units.iter().map(|u| u.x).sum();
    let sy: i32 = units.iter().map(|u| u.y).sum();
    (sx / units.len() as i32, sy / units.len() as i32)
}

fn nearest_enemy<'a>(me: &UnitInfo, enemies: &'a [UnitInfo]) -> Option<&'a UnitInfo> {
    enemies
        .iter()
        .min_by_key(|e| (e.x - me.x).abs() + (e.y - me.y).abs())
}

fn enemy_threatening_archers<'a>(
    my_ranged: &[&UnitInfo],
    enemies: &'a [UnitInfo],
    radius: i32,
) -> Option<&'a UnitInfo> {
    let mut best: Option<(i32, &'a UnitInfo)> = None;
    for &r in my_ranged {
        for e in enemies {
            if matches!(e.role, Role::Ranged | Role::Catapult) {
                continue;
            }
            let d = (e.x - r.x).abs().max((e.y - r.y).abs());
            if d <= radius && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, e));
            }
        }
    }
    best.map(|(_, e)| e)
}
