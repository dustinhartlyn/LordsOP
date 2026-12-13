//! Difficulty-scaled Strategic Campaign AI for *OpenLords II*.
//!
//! Layers genuinely distinct strategic intelligence over the classic 1996
//! per-step AI handlers (`ai`, `ai_army`, `ai_farm`) without altering any
//! legacy reproduction tests.
//!
//! Four difficulty tiers match `Options::difficulty` (`0..=3`):
//! - **Easy (`0`)**: Relaxed expansion & raid cadence, forgiving diplomacy,
//!   classic unoptimized industry/taxation.
//! - **Standard (`1`)**: Anti-famine food balancing, anti-revolt tax relief,
//!   material-aware blacksmithing, basic homeland interception.
//! - **Hard (`2`)**: Active tax/ration growth optimization, barren-field
//!   reclamation, combined-arms blacksmith balancing, frontier castle
//!   fortification, garrison-aware conquest targeting, and immediate homeland
//!   defense convergence.
//! - **Expert (`3`)**: Full grand-strategy mastery — aggressive growth &
//!   war-economy optimization, rapid frontier castles & garrisons, coordinated
//!   multi-army homeland defense, decisive siege-odds evaluation, and focused
//!   strategic pressure against the leading rival realm.

use crate::ai_army::{
    action_allowed, aim_for_county, aim_tile, county_borders_realm, men_in_county,
    nearest_attackable_army_in_county, target_score, Aim, Mission, GARRISON_EQUIP_ORDER,
};
use crate::county::{MAX_COUNTIES, MAX_FIELDS};
use crate::field;
use crate::kingdom::Kingdom;
use crate::levy::{self, LevyBasket, Muster};
use crate::math::pct;
use crate::tables::{Commodity, JOB_FIELD_RECLAMATION};
use crate::unit::UnitKind;

/// Four-tier strategic AI difficulty setting, matching `Options::difficulty`.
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
}

impl Kingdom {
    /// Active campaign AI difficulty tier derived from `self.options.difficulty`.
    pub fn ai_difficulty(&self) -> AiDifficulty {
        AiDifficulty::from_u8(self.options.difficulty)
    }

    /// Post-tax / post-farm strategic economic polish for `realm_id`.
    ///
    /// - `Easy`: No extra optimization (classic forgiving AI).
    /// - `Standard`: Prevents starvation & sudden peasant revolts.
    /// - `Hard` / `Expert`: Optimizes tax & rations for rapid population growth,
    ///   reclaims barren fields (`WASTE`) to expand arable land, and prevents
    ///   idle industry bottlenecks.
    pub fn run_strategic_economy(&mut self, realm_id: u8, diff: AiDifficulty) {
        if diff == AiDifficulty::Easy {
            return;
        }
        let max_c = self.county_count.min(MAX_COUNTIES - 1);
        let gold = self.realms.get(realm_id as usize).map_or(0, |r| r.gold);

        for id in 1..=max_c {
            if self.counties[id].owner != realm_id {
                continue;
            }
            let pop = self.counties[id].population;
            let food = crate::ration::food_available(&self.tables, &self.counties[id]);

            // 1. Anti-revolt & growth-optimal taxation
            let hap = self.counties[id].happiness;
            match diff {
                AiDifficulty::Standard => {
                    if hap < 42 && self.counties[id].tax_rate > 0 {
                        self.counties[id].tax_rate = (self.counties[id].tax_rate - 4).max(0);
                    }
                }
                AiDifficulty::Hard | AiDifficulty::Expert => {
                    let target_tax = if hap < 48 {
                        0
                    } else if hap < 60 {
                        3
                    } else if hap < 72 {
                        if gold < 400 { 8 } else { 5 }
                    } else if hap < 84 {
                        if gold < 800 { 12 } else { 9 }
                    } else {
                        if diff == AiDifficulty::Expert { 16 } else { 14 }
                    };
                    self.counties[id].tax_rate = target_tax;

                    // Boost rations in unhappy or growing counties when food surplus allows!
                    // (ration_wanted: 3 = Normal, 4 = Extra, 5 = Double)
                    if hap < 58 && food >= pop * 3 {
                        self.counties[id].ration_wanted = 4; // Extra rations
                    } else if hap >= 74 && food < pop * 3 {
                        self.counties[id].ration_wanted = 3; // Normal rations
                    }
                }
                AiDifficulty::Easy => {}
            }

            // 2. Anti-famine labour shift: if food reserve is low, prioritize farms over industry!
            if pop > 0 && food < pop * 2 {
                let cap = if diff >= AiDifficulty::Hard { 25 } else { 40 };
                if self.counties[id].industry_share > cap {
                    self.counties[id].industry_share = cap;
                    crate::labour::recompute_shares(&mut self.counties[id]);
                    crate::labour::allocate(&mut self.counties[id]);
                }
            } else if diff >= AiDifficulty::Hard && pop >= 350 && food >= pop * 4 {
                // Prosperous, well-fed county: allocate strong industry share for weapons/castles
                let desired = if diff == AiDifficulty::Expert { 55 } else { 45 };
                if self.counties[id].industry_share < desired {
                    self.counties[id].industry_share = desired;
                    crate::labour::recompute_shares(&mut self.counties[id]);
                    crate::labour::allocate(&mut self.counties[id]);
                }
            }

            // 3. Hard & Expert: actively reclaim barren (WASTE) fields to expand long-term food base!
            if diff >= AiDifficulty::Hard && pop >= 240 {
                let max_reclaiming = if diff == AiDifficulty::Expert { 2 } else { 1 };
                let already_reclaiming = self.counties[id].fields_reclaiming as usize;
                if already_reclaiming < max_reclaiming {
                    let mut started = 0usize;
                    let limit = max_reclaiming - already_reclaiming;
                    for slot in 0..MAX_FIELDS {
                        if started >= limit {
                            break;
                        }
                        let Some(tile) = self.counties[id].field_tile(slot) else { continue };
                        if self.campaign.map.terrain[tile] == field::terrain::WASTE {
                            field::paint_tile(&mut self.campaign.map, tile, field::terrain::RECLAIM_FIRST);
                            self.counties[id].field_progress[slot] = 0;
                            started += 1;
                        }
                    }
                    if started > 0 {
                        field::recount(&mut self.counties[id], &self.campaign.map);
                        crate::labour::toggle_share(&mut self.counties[id], JOB_FIELD_RECLAMATION, true, 3);
                        crate::labour::allocate(&mut self.counties[id]);
                    }
                }
            }
        }
    }

    /// Post-industry material-aware & combined-arms blacksmith planner for `realm_id`.
    ///
    /// Replaces blind unbuildable weapon rotations on `Standard+` and crafts a
    /// balanced combined-arms arsenal (ranged missiles for castles + swords/pikes/armour
    /// for field armies) on `Hard`/`Expert`.
    pub fn run_strategic_industry(&mut self, realm_id: u8, diff: AiDifficulty) {
        if diff == AiDifficulty::Easy {
            return;
        }
        let Some(realm) = self.realms.get(realm_id as usize) else { return };
        let wood = realm.wood;
        let iron = realm.iron;
        let weapons = realm.weapons; // [0: xbow, 1: mace, 2: sword, 3: pike, 4: bow, 5: armour]
        let max_c = self.county_count.min(MAX_COUNTIES - 1);

        // Count how many owned castles still need missile garrisons
        let castles_needing_garrison = (1..=max_c)
            .filter(|&id| {
                let c = &self.counties[id];
                if c.owner != realm_id || c.castle_type == 0 || c.castle_ruined {
                    return false;
                }
                let sitting = self.campaign.units.get(c.garrison_unit).map_or(0, |u| u.men);
                let cap = crate::industry::garrison_cap(&self.tables, c.castle_type);
                sitting + 40 < cap
            })
            .count();

        let can_forge = |wtype: usize| -> bool {
            let row = self.tables.weapon[wtype.min(self.tables.weapon.len() - 1)];
            row.wood <= wood && row.iron <= iron
        };

        // Combined-arms target stock ratios for Hard/Expert:
        // prioritize bows/crossbows if castles need garrisons, otherwise fill lowest stock category!
        let desired_order = |slot_idx: usize| -> [usize; 6] {
            if castles_needing_garrison > 0 && weapons[4] + weapons[0] < 120 {
                [4, 0, 2, 3, 5, 1] // Bows -> Crossbows -> Swords -> Pikes -> Armour -> Maces
            } else {
                // Sort weapon types by current stock ascending with combined-arms priority weights
                let mut scored: [(i32, usize); 6] = [
                    (weapons[4] * 10, 4),      // Bows (essential ranged)
                    (weapons[2] * 10 + 5, 2),  // Swords (heavy line infantry)
                    (weapons[3] * 11 + 10, 3), // Pikes (anti-cavalry screen)
                    (weapons[0] * 12 + 15, 0), // Crossbows (armour-piercing ranged)
                    (weapons[5] * 14 + 25, 5), // Armour/Knights (shock cavalry)
                    (weapons[1] * 13 + 20, 1), // Maces (anti-armour melee)
                ];
                scored.sort_by_key(|&(s, idx)| (s + (slot_idx as i32 * 3), idx));
                [scored[0].1, scored[1].1, scored[2].1, scored[3].1, scored[4].1, scored[5].1]
            }
        };

        let mut smith_idx = 0usize;
        for id in 1..=max_c {
            if self.counties[id].owner != realm_id {
                continue;
            }
            let building = self.counties[id].castle_degraded != 0;
            if building {
                continue;
            }
            let cur = self.counties[id].weapon_type.min(self.tables.weapon.len() - 1);
            let chosen = if diff >= AiDifficulty::Hard {
                let order = desired_order(smith_idx);
                order.into_iter().find(|&w| can_forge(w)).unwrap_or(cur)
            } else if can_forge(cur) {
                cur
            } else {
                // Standard: never stall a blacksmith when an affordable weapon exists!
                [4, 3, 1, 2, 0, 5].into_iter().find(|&w| can_forge(w)).unwrap_or(cur)
            };
            smith_idx += 1;

            self.counties[id].weapon_type = chosen;
            let affordable = can_forge(chosen);
            let wslot = Commodity::Weapons as usize;
            self.counties[id].industry[wslot].has_resource = affordable;
            if affordable && self.counties[id].industry[wslot].disabled_seasons == 0 {
                self.counties[id].industry[wslot].enabled = true;
            }
            // Hard/Expert: make sure iron mines and lumber mills stay enabled if resources are running low!
            if diff >= AiDifficulty::Hard {
                if wood < 120 {
                    let s = Commodity::Wood as usize;
                    if self.counties[id].industry[s].has_resource && self.counties[id].industry[s].disabled_seasons == 0 {
                        self.counties[id].industry[s].enabled = true;
                    }
                }
                if iron < 100 {
                    let s = Commodity::Iron as usize;
                    if self.counties[id].industry[s].has_resource && self.counties[id].industry[s].disabled_seasons == 0 {
                        self.counties[id].industry[s].enabled = true;
                    }
                }
            }
        }
    }

    /// Frontier-aware castle fortification for `Hard` and `Expert` AI lords.
    ///
    /// Prioritizes building castles on unfortified counties bordering hostile realms
    /// while preserving a treasury reserve for army wages.
    pub fn run_strategic_fortify(&mut self, realm_id: u8, diff: AiDifficulty) -> Vec<u8> {
        let mut started = Vec::new();
        if diff < AiDifficulty::Hard {
            return started;
        }
        let max_c = self.county_count.min(MAX_COUNTIES - 1);
        let in_progress = (1..=max_c)
            .filter(|&id| self.counties[id].owner == realm_id && self.counties[id].castle_degraded != 0)
            .count();
        let max_concurrent = if diff == AiDifficulty::Expert { 2 } else { 1 };
        if in_progress >= max_concurrent {
            return started;
        }

        let reserve_gold = if diff == AiDifficulty::Expert { 250 } else { 400 };
        let min_pop = if diff == AiDifficulty::Expert { 240 } else { 300 };

        // Rank unfortified owned counties: exposed frontier counties bordering hostile realms first!
        let mut candidates: Vec<(i32, usize)> = Vec::new();
        for id in 1..=max_c {
            let c = &self.counties[id];
            if c.owner != realm_id || c.castle_type != 0 || c.population < min_pop {
                continue;
            }
            let mut threat_score = 0i32;
            for &nb in c.neighbours() {
                if nb == 0 || nb as usize > max_c {
                    continue;
                }
                let nb_owner = self.counties[nb as usize].owner;
                if nb_owner != realm_id && nb_owner != 0 {
                    let is_ally = self.realms.get(realm_id as usize).is_some_and(|r| r.ally == nb_owner);
                    if !is_ally {
                        threat_score += 50;
                        if self.realms.get(nb_owner as usize).is_some_and(|r| r.is_human) {
                            threat_score += 25;
                        }
                    }
                }
            }
            if threat_score > 0 {
                candidates.push((threat_score + c.population / 20, id));
            }
        }
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        for (_, cid) in candidates {
            if in_progress + started.len() >= max_concurrent {
                break;
            }
            let gold = self.realms[realm_id as usize].gold;
            if gold <= reserve_gold {
                break;
            }
            let avail = gold - reserve_gold;
            // Pick strongest castle type affordable within available budget (4=Stone Castle, 3=Keep, 2=Motte, 1=Palisade)
            let tier = [4u8, 3, 2, 1].into_iter().find(|&lvl| {
                let (cost_gold, _stone) = crate::industry::castle_cost(&self.tables, lvl);
                avail >= cost_gold
            });
            if let Some(castle_type) = tier {
                let (county, realm) = (&mut self.counties[cid], &mut self.realms[realm_id as usize]);
                if crate::industry::order_castle(&self.tables, county, realm, castle_type) {
                    started.push(cid as u8);
                }
            }
        }
        started
    }

    /// Strategic army command layer run right after `MoveArmies` (step 11).
    ///
    /// - `Easy`: Softens early aggression (cancels nuisance raids when realm already has armies out).
    /// - `Standard`: Converges idle home armies onto active invaders in owned counties.
    /// - `Hard` / `Expert`:
    ///   1. Immediate multi-army homeland defense against invaders,
    ///   2. Smart target re-evaluation (never slams tiny armies into heavily garrisoned Stone/Royal castles;
    ///      takes weak/neutral counties first and presses the leading rival on Expert!),
    ///   3. Rapid frontier castle garrisoning after conquest.
    pub fn run_strategic_armies(&mut self, realm_id: u8, diff: AiDifficulty) {
        let max_c = self.county_count.min(MAX_COUNTIES - 1);
        let ally = self.realms.get(realm_id as usize).map_or(0, |r| r.ally);

        // Easy: tone down relentless early crop-raiding spam against beginners
        if diff == AiDifficulty::Easy {
            if let Some(r) = self.realms.get_mut(realm_id as usize) {
                if r.raid_timer < 4 {
                    r.raid_timer = r.raid_timer.saturating_add(2);
                }
            }
            return;
        }

        // 1. Identify any owned counties currently invaded by a hostile army!
        let mut invaded: Vec<(u8, i32)> = Vec::new();
        for id in 1..=max_c {
            if self.counties[id].owner != realm_id {
                continue;
            }
            let enemy_men = men_in_county(&self.campaign.units, &self.realms, id as u8, realm_id, true);
            if enemy_men > 0 {
                invaded.push((id as u8, enemy_men));
            }
        }
        invaded.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        // Collect all non-garrisoned, non-besieging armies of this realm
        let field_armies: Vec<usize> = self
            .campaign
            .units
            .iter()
            .filter(|(_, u)| {
                u.kind == UnitKind::Army
                    && u.owner == realm_id
                    && u.garrison_county == 0
                    && u.besieging_county == 0
            })
            .map(|(id, _)| id)
            .collect();

        // 2. HOMELAND DEFENSE CONVERGENCE:
        //    Standard intercepts invaders in the same county; Hard/Expert converge nearby
        //    unengaged field armies from neighbouring counties to crush invaders in force!
        if !invaded.is_empty() {
            let (threat_county, threat_men) = invaded[0];
            let mut committed_men = 0i32;
            let target_men = if diff == AiDifficulty::Expert {
                (threat_men * 3) / 2
            } else {
                (threat_men * 5) / 4
            };
            for &uid in &field_armies {
                if committed_men >= target_men {
                    break;
                }
                let Some(u) = self.campaign.units.get(uid) else { continue };
                if u.mission == Mission::RAID || u.mission == Mission::JOIN_GARRISON {
                    continue;
                }
                let in_threat = u.county == threat_county;
                let adjacent = diff >= AiDifficulty::Hard
                    && self
                        .counties
                        .get(u.county as usize)
                        .is_some_and(|c| c.neighbours().contains(&threat_county));
                if !in_threat && !adjacent {
                    continue;
                }
                let (_, nearest) = nearest_attackable_army_in_county(
                    &self.campaign.units,
                    &mut self.realms,
                    uid,
                    threat_county,
                );
                if let Some(enemy_id) = nearest {
                    if let Some(tile) = self.campaign.units.get(enemy_id).map(|e| e.tile()) {
                        committed_men += self.campaign.units.get(uid).map_or(0, |x| x.men);
                        if let Some(um) = self.campaign.units.get_mut(uid) {
                            um.mission = Mission::HOLD_HOME;
                            um.home_county = threat_county;
                            um.dest_county = threat_county;
                            um.dest = Some(tile);
                            um.needs_destination = false;
                        }
                        if crate::movement::repath(
                            &self.campaign.move_cost,
                            &self.campaign.map,
                            &mut self.campaign.units,
                            uid,
                            tile,
                            crate::movement::Routing::Direct,
                        )
                        .is_some()
                        {
                            if let Some(um) = self.campaign.units.get_mut(uid) {
                                um.ordered = true;
                            }
                        }
                    }
                }
            }
        }

        if diff < AiDifficulty::Hard {
            return;
        }

        // 3. SMART CONQUEST TARGET RE-EVALUATION (Hard & Expert):
        //    Avoid smashing under-strength armies into heavily garrisoned Stone/Royal castles;
        //    prefer neutral/weakly-defended border counties (and press the rank leader on Expert!).
        let leader = crate::ai::rank_leader(&self.realms);
        for &uid in &field_armies {
            let Some((mission, my_men, my_county, from_tile, cur_dest)) = self
                .campaign
                .units
                .get(uid)
                .map(|u| (u.mission, u.men, u.county, u.tile(), u.dest_county))
            else {
                continue;
            };
            if mission != Mission::SEEK_ENEMY {
                continue;
            }
            if let Some(best_target) =
                self.pick_strategic_target(realm_id, my_county, my_men, ally, leader, diff)
            {
                if best_target != cur_dest {
                    let aim = aim_for_county(&self.counties, best_target);
                    let tile = aim_tile(&self.campaign.map, &self.counties, from_tile, best_target, aim);
                    if let Some(um) = self.campaign.units.get_mut(uid) {
                        um.dest_county = best_target;
                        um.dest = Some(tile);
                        um.needs_destination = false;
                    }
                    if crate::movement::repath(
                        &self.campaign.move_cost,
                        &self.campaign.map,
                        &mut self.campaign.units,
                        uid,
                        tile,
                        crate::movement::Routing::Direct,
                    )
                    .is_some()
                    {
                        if let Some(um) = self.campaign.units.get_mut(uid) {
                            um.ordered = true;
                        }
                    }
                }
            }
        }

        // 4. RAPID BORDER CASTLE GARRISONING (Hard & Expert):
        //    If a frontier castle is completely empty and we have weapons + people, reinforce it now!
        let year = self.year;
        for id in 1..=max_c {
            let c = &self.counties[id];
            if c.owner != realm_id
                || c.castle_type == 0
                || c.castle_degraded == crate::siege::CASTLE_DEGRADED_BUILDING
                || c.castle_ruined
                || c.garrison_unit != 0
                || c.population < 220
            {
                continue;
            }
            // Check if any army is already en route to garrison this castle
            let en_route = self.campaign.units.iter().any(|(_, u)| {
                u.owner == realm_id && u.mission == Mission::JOIN_GARRISON && u.dest_county == id as u8
            });
            if en_route {
                continue;
            }
            let missile_stock = self.realms[realm_id as usize].weapons[4]
                + self.realms[realm_id as usize].weapons[0];
            if missile_stock < 25 {
                continue;
            }
            let cap = crate::industry::garrison_cap(&self.tables, c.castle_type);
            let want = (cap / 2).min(c.population / 4).min(missile_stock).max(20);
            let percent = crate::industry::pct_of(want, c.population).clamp(5, 35);
            let men = pct(c.population, percent);
            if men < 15 {
                continue;
            }
            let happiness_cost = self.tables.army_happiness_cost(percent);
            let mut basket = LevyBasket::seed(&self.realms[realm_id as usize], men);
            for troop in GARRISON_EQUIP_ORDER {
                basket.equip(troop, i32::MAX);
            }
            let Kingdom { tables, counties, realms, campaign, .. } = self;
            if let Ok(unit) = levy::create_army(
                tables,
                &campaign.map,
                counties,
                realms,
                &mut campaign.units,
                &mut campaign.names,
                &basket,
                Muster { realm: realm_id, county: id as u8, happiness_cost, year },
                &mut campaign.explored,
            ) {
                let from = campaign.units.get(unit).map_or((0, 0), |u| u.tile());
                let tile = aim_tile(&campaign.map, counties, from, id as u8, Aim::Castle);
                if let Some(um) = campaign.units.get_mut(unit) {
                    um.mission = Mission::JOIN_GARRISON;
                    um.dest_county = id as u8;
                    um.dest = Some(tile);
                    um.needs_destination = false;
                }
                if crate::movement::repath(
                    &campaign.move_cost,
                    &campaign.map,
                    &mut campaign.units,
                    unit,
                    tile,
                    crate::movement::Routing::Direct,
                )
                .is_some()
                {
                    if let Some(um) = campaign.units.get_mut(unit) {
                        um.ordered = true;
                    }
                }
                break; // At most one emergency border garrison raised per turn
            }
        }
    }

    /// Evaluate all eligible border counties by conquest value vs garrison/defender odds!
    fn pick_strategic_target(
        &mut self,
        realm_id: u8,
        from: u8,
        my_men: i32,
        ally: u8,
        leader: u8,
        diff: AiDifficulty,
    ) -> Option<u8> {
        let max_c = self.county_count.min(MAX_COUNTIES - 1);
        let from_county = self.counties.get(from as usize)?.clone();
        let mut best_score = i32::MAX;
        let mut best_id = None;

        for id in 1..=max_c {
            let owner = self.counties[id].owner;
            if owner == realm_id || (owner != 0 && owner == ally) {
                continue;
            }
            if !action_allowed(&mut self.realms, realm_id, owner) {
                continue;
            }
            if !county_borders_realm(&self.counties, id as u8, realm_id) {
                continue;
            }
            let c = &self.counties[id];
            // Lower score = more desirable target
            let mut score = target_score(&from_county, c, true);

            // Estimate total defensive power in the target county (castle multiplier + garrison + field armies)
            let garrison_men = self.campaign.units.get(c.garrison_unit).map_or(0, |u| u.men);
            let field_defenders = men_in_county(&self.campaign.units, &self.realms, id as u8, realm_id, true);
            let castle_mult = if c.castle_type > 0 && garrison_men > 0 && !c.castle_ruined {
                match c.castle_type {
                    1 => 13,
                    2 => 16,
                    3 => 20,
                    4 => 24,
                    _ => 28,
                }
            } else {
                10
            };
            let effective_def = (garrison_men * castle_mult) / 10 + (field_defenders - garrison_men).max(0);

            // Strongly prefer neutral / undefended counties for rapid safe expansion
            if owner == 0 && effective_def == 0 {
                score -= 45;
            }
            // Penalize suicidal attacks against strongly fortified castles we cannot crack yet!
            let required_ratio = if diff == AiDifficulty::Expert { 13 } else { 12 }; // 1.3x / 1.2x
            if effective_def > 0 && my_men * 10 < effective_def * required_ratio {
                score += 140 + (effective_def - my_men).max(0) / 4;
            } else if effective_def > 0 {
                // Winnable assault: mild preference for softer targets first
                score += effective_def / 12;
            }

            // Reward rich, populous counties
            score -= (c.population / 120).min(20);

            // Expert: apply strategic pressure onto the leading rival realm!
            if diff == AiDifficulty::Expert && owner != 0 && owner == leader {
                score -= 22;
            }

            if score < best_score {
                best_score = score;
                best_id = Some(id as u8);
            }
        }
        best_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::county::County;
    use crate::map::flags;
    use crate::unit::Unit;

    fn mini_kingdom(difficulty: u8) -> Kingdom {
        let mut k = Kingdom::new(42);
        k.options.difficulty = difficulty;
        k.county_count = 4;
        k.year = 1270;
        for r in 1..=2usize {
            k.realms[r].in_play = true;
            k.realms[r].lord = r as u8;
            k.realms[r].strength = 6;
            k.realms[r].gold = 1200;
            k.realms[r].wood = 180;
            k.realms[r].iron = 140;
            k.realms[r].stone = 160;
            k.realms[r].weapons = [0, 0, 10, 0, 0, 0];
            k.realms[r].county_count = 1;
        }
        k.realms[2].is_human = true;

        // County 1 (AI Realm 1): borders County 2 (neutral undefended), County 3 (human Royal Castle), County 4 (human open)
        let setup_county = |c: &mut County, id: u8, owner: u8, pop: i32, ax: u8, ay: u8, nbs: &[u8]| {
            c.owner = owner;
            c.population = pop;
            c.happiness = 65;
            c.health_meter = 70;
            c.grain = 200;
            c.herd = 80;
            c.anchor_x = ax;
            c.anchor_y = ay;
            for &n in nbs {
                c.add_neighbour(n);
            }
            let _ = id;
        };
        setup_county(&mut k.counties[1], 1, 1, 450, 10, 10, &[2, 3, 4]);
        setup_county(&mut k.counties[2], 2, 0, 350, 14, 10, &[1]);
        setup_county(&mut k.counties[3], 3, 2, 400, 10, 14, &[1]);
        setup_county(&mut k.counties[4], 4, 2, 380, 14, 14, &[1]);
        for id in 1..=4usize {
            let ax = k.counties[id].anchor_x as usize;
            let ay = k.counties[id].anchor_y as usize;
            let idx = ay * crate::map::MAP_DIM + ax;
            k.campaign.map.county[idx] = id as u8;
            k.campaign.map.flags[idx] |= flags::CASTLE;
        }

        // Put a heavily garrisoned Royal Castle in County 3
        k.counties[3].castle_type = 5;
        let mut gar = Unit::new(UnitKind::Army, 2, 10, 14);
        gar.county = 3;
        gar.garrison_county = 3;
        gar.men = 250;
        let gid = k.campaign.units.spawn(gar).unwrap();
        k.counties[3].garrison_unit = gid;

        // Give County 1 two barren WASTE field tiles and enable blacksmith/mine/lumber
        for slot in 0..4usize {
            let tx = 8 + slot as u8;
            let ty = 9u8;
            let idx = ty as usize * crate::map::MAP_DIM + tx as usize;
            k.campaign.map.county[idx] = 1;
            k.campaign.map.flags[idx] |= flags::FARMLAND;
            k.campaign.map.terrain[idx] = if slot < 2 {
                field::terrain::WASTE
            } else {
                field::terrain::FALLOW
            };
            k.counties[1].field_tiles[slot] = idx as u16;
        }
        field::recount(&mut k.counties[1], &k.campaign.map);
        for slot in 0..4 {
            k.counties[1].industry[slot].has_resource = true;
            k.counties[1].industry[slot].enabled = true;
        }
        k
    }

    #[test]
    fn hard_and_expert_reclaim_barren_fields_and_optimize_economy_unlike_easy() {
        let mut easy = mini_kingdom(0);
        easy.counties[1].happiness = 38;
        easy.counties[1].tax_rate = 15;
        easy.run_strategic_economy(1, AiDifficulty::Easy);
        assert_eq!(easy.counties[1].fields_reclaiming, 0, "Easy does not auto-reclaim barren fields");
        assert_eq!(easy.counties[1].tax_rate, 15, "Easy keeps legacy tax rate");

        let mut expert = mini_kingdom(3);
        expert.counties[1].happiness = 38;
        expert.counties[1].tax_rate = 15;
        expert.run_strategic_economy(1, AiDifficulty::Expert);
        assert_eq!(expert.counties[1].fields_reclaiming, 2, "Expert actively reclaims up to 2 barren fields");
        assert_eq!(expert.counties[1].tax_rate, 0, "Expert immediately cuts taxes to prevent revolt");
    }

    #[test]
    fn hard_and_expert_switch_unaffordable_blacksmith_and_fortify_frontier() {
        let mut k = mini_kingdom(3);
        k.realms[1].iron = 0; // No iron -> cannot forge Armour (5) or Swords (2)
        k.realms[1].wood = 100;
        k.counties[1].weapon_type = 5; // Armour (needs iron!)
        k.run_strategic_industry(1, AiDifficulty::Expert);
        assert_eq!(
            k.counties[1].weapon_type, 4,
            "Expert must pivot unaffordable Armour smithy to affordable Bows when wood is available"
        );
        assert!(k.counties[1].industry[Commodity::Weapons as usize].enabled);

        let built = k.run_strategic_fortify(1, AiDifficulty::Expert);
        assert_eq!(built, vec![1], "Expert must fortify exposed frontier county bordering human realm");
        assert!(k.counties[1].castle_type > 0);
    }

    #[test]
    fn hard_and_expert_avoid_suicidal_castle_smash_and_converge_to_defend_homeland() {
        let mut k = mini_kingdom(3);
        // Spawn a modest 140-man AI army in County 1 initially aimed at County 3's 250-man Royal Castle
        let mut army = Unit::new(UnitKind::Army, 1, 10, 10);
        army.county = 1;
        army.men = 140;
        army.mission = Mission::SEEK_ENEMY;
        army.dest_county = 3;
        let aid = k.campaign.units.spawn(army).unwrap();

        k.run_strategic_armies(1, AiDifficulty::Expert);
        let chosen = k.campaign.units.get(aid).unwrap().dest_county;
        assert_ne!(
            chosen, 3,
            "Expert must NOT smash a 140-man army into a 250-man Royal Castle when undefended targets exist"
        );
        assert_eq!(chosen, 2, "Expert should expand into undefended neutral County 2 first");

        // Now spawn a human invader inside County 1 -> Expert army immediately pivots to intercept!
        let mut invader = Unit::new(UnitKind::Army, 2, 11, 10);
        invader.county = 1;
        invader.men = 100;
        k.campaign.units.spawn(invader).unwrap();

        k.run_strategic_armies(1, AiDifficulty::Expert);
        let u = k.campaign.units.get(aid).unwrap();
        assert_eq!(u.mission, Mission::HOLD_HOME, "Expert army must pivot immediately to defend invaded homeland");
        assert_eq!(u.dest, Some((11, 10)), "Expert army must target the invading enemy army's exact tile");
    }
}
