//! **`BattleMan_Step`'s blocked arm** (`0x0048F1DD`, the whole of
//! `local_10 == 2 || local_10 == 3`): a man whose step was refused side-steps
//! (`FUN_004904EC`), and only if he cannot, asks the pathfinder — then may
//! give up on the route he is handed (`Path_DetourTooLong`, `0x00472227`).

#![allow(unused_imports)]
use crate::pathfind::{self, Outcome, Pos};
use crate::runner::*;
use crate::*;

#[cfg(test)]
#[path = "tests_sidestep.rs"]
mod tests_sidestep;

/// The swap, its refusals and the wait, tested where they are written.
#[cfg(test)]
#[path = "tests_swap_arm.rs"]
mod tests_swap_arm;

impl BattleRunner {
    /// **`FUN_004904EC` (`0x004904EC`) — a blocked man side-steps.** He
    /// re-derives the direction to his target and tries it and its rotations,
    /// five each way ([`crate::movement::side_step_order`]), taking the first
    /// cell `Cell_TryEnter` would let him into. `true` means he moved and no
    /// search happens.
    ///
    /// **Siege engines are excluded**: the `isSiegeEngine` arm of
    /// `BattleMan_Step` goes to `FUN_00491492` and `FUN_004912EC` instead, and
    /// [`Self::tower_step`] is that arm.
    fn side_step(&mut self, i: usize) -> bool {
        let (x, y, target, troop) = {
            let f = &self.fighters[i];
            (f.x, f.y, f.target, f.troop)
        };
        if troop.is_siege() {
            return false;
        }
        if chebyshev(x as i16, y as i16, target.0 as i16, target.1 as i16)
            >= crate::movement::SIDE_STEP_RANGE
        {
            return false;
        }
        let Some(dir) = facing_from_delta(target.0 as i32 - x as i32, target.1 as i32 - y as i32)
        else {
            return false;
        };
        for d in crate::movement::side_step_order(dir) {
            let (dx, dy) = FACING_DELTA[d as usize];
            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
            if !(0..DIM as i32).contains(&nx) || !(0..DIM as i32).contains(&ny) {
                continue;
            }
            if !self.side_step_cell_is_free(i, nx as usize, ny as usize) {
                continue;
            }
            self.fighters[i].facing = d;
            self.enter(i, Pos::new(nx as u8, ny as u8));
            return true;
        }
        false
    }

    /// Answer 1 of **`BattleMan_TryStepDir` (`0x00490616`)** — the only answer
    /// the side-step accepts (`FUN_004904EC`, `00490000.c:114,118`) — with no
    /// side effects: in bounds, empty, passable, within one level. It is the
    /// direction-to-cell wrapper around `Cell_TryEnter` and clamps at the map
    /// edge.
    ///
    /// **A castle cell is refused.** `Cell_TryEnter` answers 5 or 6 there for
    /// the attacker and 1 for the garrison on its own walls; neither 5 nor 6
    /// is a step. `[D]`: it only narrows where a man may shuffle.
    fn side_step_cell_is_free(&self, i: usize, nx: usize, ny: usize) -> bool {
        let dst = ny * DIM + nx;
        if self.blocked[dst] || self.occupant[dst].is_some() {
            return false;
        }
        let src = self.fighters[i].y as usize * DIM + self.fighters[i].x as usize;
        if !self.can_step_cells(src, dst) {
            return false;
        }
        // In live battles, never side-step directly back onto the tile we just stepped off
        // (eliminates the classic 2-tile pacing oscillation loop!).
        if self.tactical_ai
            && (nx as u8, ny as u8) == self.fighters[i].prev_pos
            && (nx as u8, ny as u8) != self.fighters[i].target
        {
            return false;
        }
        let castle =
            crate::siege::FLAG_WALL | crate::siege::FLAG_DRAWBRIDGE | crate::siege::FLAG_KEEP;
        !(self.siege.is_siege && self.field.cells[dst].flags & castle != 0)
    }

    /// True iff a soldier may legally step from cell `src` to `dst`: standard elevation step rule
    /// (`|eb - ea| <= 1 || eb == 5`), PLUS collapsed castle rubble (`SURFACE_COLLAPSED`) counts as
    /// stairs (effective elevation `1`) bridging ground (`0`) and ramparts (`2`) so towers and
    /// walls are NEVER stranded if catapults destroy stairs!
    pub(crate) fn can_step_cells(&self, src: usize, dst: usize) -> bool {
        let ca = self.field.cells[src];
        let cb = self.field.cells[dst];
        if crate::movement::can_step_elevation(ca.elevation as i32, cb.elevation as i32) {
            return true;
        }
        let ea = if ca.surface == crate::siege::SURFACE_COLLAPSED {
            1
        } else {
            ca.elevation as i32
        };
        let eb = if cb.surface == crate::siege::SURFACE_COLLAPSED {
            1
        } else {
            cb.elevation as i32
        };
        crate::movement::can_step_elevation(ea, eb)
    }

    /// True iff friendly fighter `other` is actively moving through its current cell (transient
    /// blockage that is expected to clear momentarily, such as teammates crossing a bridge!).
    pub(crate) fn is_fighter_moving(&self, other: usize) -> bool {
        let o = &self.fighters[other];
        !o.at_target() && (o.anim == Motion::Walking || !o.progress.free || !o.path.is_empty())
    }

    pub(crate) fn request_path(&mut self, i: usize) {
        self.request_path_with(i, true)
    }

    /// Fast line-of-sight check along the EXACT octant walk (`facing_from_delta`) that `next_step`
    /// executes from `start` to `dest`, respecting BOTH `self.blocked` AND `can_step_cells`
    /// (including rubble-as-stairs!). Returns `true` iff `next_step` will walk cleanly to `dest`
    /// without hitting any river, boulder, wall, or cliff!
    pub(crate) fn direct_line_valid(&self, start: Pos, dest: Pos) -> bool {
        let mut x = start.x as i32;
        let mut y = start.y as i32;
        let tx = dest.x as i32;
        let ty = dest.y as i32;
        for _ in 0..80 {
            if x == tx && y == ty {
                return true;
            }
            let Some(fc) = facing_from_delta(tx - x, ty - y) else {
                return true;
            };
            let (sx, sy) = FACING_DELTA[fc as usize];
            let nx = x + sx;
            let ny = y + sy;
            if !(0..DIM as i32).contains(&nx) || !(0..DIM as i32).contains(&ny) {
                return false;
            }
            let cur_idx = y as usize * DIM + x as usize;
            let nxt_idx = ny as usize * DIM + nx as usize;
            if self.blocked[nxt_idx] || !self.can_step_cells(cur_idx, nxt_idx) {
                return false;
            }
            // Prevent squeezing diagonally past an impassable wall/water corner
            if nx != x && ny != y {
                let c1 = y as usize * DIM + nx as usize;
                let c2 = ny as usize * DIM + x as usize;
                let ok1 = !self.blocked[c1] && self.can_step_cells(cur_idx, c1);
                let ok2 = !self.blocked[c2] && self.can_step_cells(cur_idx, c2);
                if !ok1 && !ok2 {
                    return false;
                }
            }
            x = nx;
            y = ny;
        }
        false
    }

    /// Build a lightweight, 100% deterministic per-cell traffic density map of living friendly
    /// fighters' active routes so A* automatically spreads units across parallel bridge lanes,
    /// wide breaches, and nearby twin crossings instead of queueing single-file down one side!
    fn friendly_traffic_map(&self, i: usize) -> [u8; pathfind::CELLS] {
        let mut flow = [0u8; pathfind::CELLS];
        let side = self.fighters[i].side;
        for (j, f) in self.fighters.iter().enumerate() {
            if j == i || f.side != side || !self.is_alive(j) {
                continue;
            }
            let cur_idx = f.y as usize * DIM + f.x as usize;
            flow[cur_idx] = flow[cur_idx].saturating_add(1).min(8);

            // Trace along the teammate's active waypoint chain (or direct march segment) up to 16 cells
            let mut x = f.x as i32;
            let mut y = f.y as i32;
            let mut budget = 16usize;
            if !f.path.is_empty() {
                for wp in f.path.iter().rev() {
                    let (tx, ty) = (wp.x as i32, wp.y as i32);
                    while (x != tx || y != ty) && budget > 0 {
                        let Some(fc) = facing_from_delta(tx - x, ty - y) else {
                            break;
                        };
                        let (sx, sy) = FACING_DELTA[fc as usize];
                        x = (x + sx).clamp(0, DIM as i32 - 1);
                        y = (y + sy).clamp(0, DIM as i32 - 1);
                        let idx = y as usize * DIM + x as usize;
                        flow[idx] = flow[idx].saturating_add(1).min(8);
                        budget -= 1;
                    }
                    if budget == 0 {
                        break;
                    }
                }
            } else if self.is_fighter_moving(j) {
                let (tx, ty) = (f.target.0 as i32, f.target.1 as i32);
                let mut steps = 8usize;
                while (x != tx || y != ty) && steps > 0 {
                    let Some(fc) = facing_from_delta(tx - x, ty - y) else {
                        break;
                    };
                    let (sx, sy) = FACING_DELTA[fc as usize];
                    x = (x + sx).clamp(0, DIM as i32 - 1);
                    y = (y + sy).clamp(0, DIM as i32 - 1);
                    let idx = y as usize * DIM + x as usize;
                    flow[idx] = flow[idx].saturating_add(1).min(8);
                    steps -= 1;
                }
            }
        }
        flow
    }

    /// Maximum friendly traffic `flow` encountered along the exact octant line from `start` to `dest`
    /// (excluding `start` itself). Used so waypoint compression never collapses a less-congested
    /// parallel bridge lane back onto the crowded lane!
    fn direct_line_max_flow(&self, start: Pos, dest: Pos, flow: &[u8; pathfind::CELLS]) -> u8 {
        let mut x = start.x as i32;
        let mut y = start.y as i32;
        let tx = dest.x as i32;
        let ty = dest.y as i32;
        let mut peak = 0u8;
        for _ in 0..80 {
            if x == tx && y == ty {
                return peak;
            }
            let Some(fc) = facing_from_delta(tx - x, ty - y) else {
                return peak;
            };
            let (sx, sy) = FACING_DELTA[fc as usize];
            x = (x + sx).clamp(0, DIM as i32 - 1);
            y = (y + sy).clamp(0, DIM as i32 - 1);
            peak = peak.max(flow[y as usize * DIM + x as usize]);
        }
        peak
    }

    /// Compress a raw cell-by-cell shortest path (`start -> ... -> dest`) into minimal turning
    /// **waypoints** using line-of-sight pruning (`direct_line_valid`) while preserving parallel
    /// lane choices around traffic congestion (`flow`), then reverse so `pop()` yields the next
    /// waypoint cleanly!
    fn compress_waypoints(&self, start: Pos, cells_fwd: &[Pos], flow: &[u8; pathfind::CELLS]) -> Vec<Pos> {
        if cells_fwd.len() <= 1 {
            return cells_fwd.to_vec();
        }
        let mut waypoints: Vec<Pos> = Vec::new();
        let mut anchor = start;
        let mut idx = 0usize;
        while idx < cells_fwd.len() {
            // Walk forward as far as a clean direct line exists from `anchor` without cutting
            // into higher-congestion cells than the chosen lane!
            let mut farthest = idx;
            let mut path_peak = flow[cells_fwd[idx].y as usize * DIM + cells_fwd[idx].x as usize];
            let limit = (idx + 14).min(cells_fwd.len());
            for j in (idx + 1)..limit {
                path_peak = path_peak.max(flow[cells_fwd[j].y as usize * DIM + cells_fwd[j].x as usize]);
                if self.direct_line_valid(anchor, cells_fwd[j])
                    && self.direct_line_max_flow(anchor, cells_fwd[j], flow) <= path_peak
                {
                    farthest = j;
                } else {
                    break;
                }
            }
            waypoints.push(cells_fwd[farthest]);
            anchor = cells_fwd[farthest];
            idx = farthest + 1;
        }
        waypoints.reverse();
        waypoints
    }

    /// Fast, allocation-minimal 8-connected congestion-aware shortest-path A* over the 80x80
    /// battlefield producing compressed **waypoints**.
    /// - Strictly respects `self.blocked` AND `can_step_cells` (stairs + rubble-as-stairs!).
    /// - Accounts for **planned teammate traffic** (`friendly_traffic_map`) so units crossing
    ///   2-wide bridges, wide breaches, or twin crossings automatically spread double-file across
    ///   parallel lanes instead of queueing single-file down one side!
    /// - Distinguishes **moving** teammates (`+14`, encouraging adjacent parallel lanes while still
    ///   queueing cleanly across truly 1-wide chokes) from **stationary** teammates (`+32` normally,
    ///   `+95` when `avoid_stationary` is true so alternative routes are chosen around parked units).
    pub(crate) fn find_shortest_path(
        &self,
        i: usize,
        start: Pos,
        dest: Pos,
        avoid_stationary: bool,
    ) -> Option<Vec<Pos>> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;

        let si = start.y as usize * DIM + start.x as usize;
        let di = dest.y as usize * DIM + dest.x as usize;
        if si == di {
            return Some(Vec::new());
        }
        let side = self.fighters[i].side;
        let troop = self.fighters[i].troop;
        let sim = self.fighters[i].sim;
        let filling_water_dest = self.sim.figures[sim].state == State::FillingMoat
            && self.field.cells[di].surface == crate::siege::SURFACE_WATER;
        let ram_gate_dest = troop == Troop::BatteringRams
            && self.field.cells[di].flags
                & (crate::siege::FLAG_WALL | crate::siege::FLAG_DRAWBRIDGE)
                != 0;
        let allow_blocked_dest = filling_water_dest || ram_gate_dest;

        if self.blocked[di] && !allow_blocked_dest {
            return None;
        }

        let flow = self.friendly_traffic_map(i);

        const INF: u16 = u16::MAX;
        const NONE: u16 = u16::MAX;
        let mut g_cost = [INF; pathfind::CELLS];
        let mut parent = [NONE; pathfind::CELLS];
        let mut heap: BinaryHeap<Reverse<(u32, u16)>> = BinaryHeap::with_capacity(256);

        let tx = dest.x as i32;
        let ty = dest.y as i32;
        let heuristic = |idx: usize| -> u32 {
            let cx = (idx % DIM) as i32;
            let cy = (idx / DIM) as i32;
            let dx = (cx - tx).unsigned_abs();
            let dy = (cy - ty).unsigned_abs();
            let diag = dx.min(dy);
            let straight = dx.max(dy) - diag;
            diag * 14 + straight * 10
        };

        g_cost[si] = 0;
        heap.push(Reverse((heuristic(si), si as u16)));

        const DIRS: [(i32, i32, u16); 8] = [
            (0, -1, 10),
            (1, 0, 10),
            (0, 1, 10),
            (-1, 0, 10),
            (-1, -1, 14),
            (1, -1, 14),
            (-1, 1, 14),
            (1, 1, 14),
        ];

        let mut reached = false;
        while let Some(Reverse((_f, cur_u16))) = heap.pop() {
            let cur = cur_u16 as usize;
            if cur == di {
                reached = true;
                break;
            }
            let cur_g = g_cost[cur];
            let cx = (cur % DIM) as i32;
            let cy = (cur / DIM) as i32;

            for &(dx, dy, base_step) in &DIRS {
                let nx = cx + dx;
                let ny = cy + dy;
                if nx < 0 || ny < 0 || nx >= DIM as i32 || ny >= DIM as i32 {
                    continue;
                }
                let n = ny as usize * DIM + nx as usize;
                let is_goal = n == di;
                if self.blocked[n] && !(allow_blocked_dest && is_goal) {
                    continue;
                }
                if !(is_goal && allow_blocked_dest) && !self.can_step_cells(cur, n) {
                    continue;
                }
                // Corner-cutting prevention on diagonal steps
                if dx != 0 && dy != 0 {
                    let c1 = cy as usize * DIM + nx as usize;
                    let c2 = ny as usize * DIM + cx as usize;
                    let ok1 = !self.blocked[c1] && self.can_step_cells(cur, c1);
                    let ok2 = !self.blocked[c2] && self.can_step_cells(cur, c2);
                    if !ok1 && !ok2 {
                        continue;
                    }
                }
                let occ_pen = if !is_goal {
                    let direct_occ = match self.occupant[n] {
                        Some(o) if self.fighters[o as usize].side == side && o as usize != i => {
                            if self.is_fighter_moving(o as usize) {
                                // Encourage shifting into an adjacent open parallel lane (`+8`)
                                // while still queuing across a truly 1-wide choke!
                                14u16
                            } else if avoid_stationary {
                                // Expected to remain blocked -> strongly prefer alternative route!
                                95u16
                            } else {
                                32u16
                            }
                        }
                        _ => 0,
                    };
                    // Planned traffic congestion along teammates' waypoints (`+8` per planned
                    // teammate, capped at `+40`), naturally load-balancing double-file bridges!
                    let flow_pen = (flow[n] as u16).saturating_mul(8).min(40);
                    direct_occ.max(flow_pen)
                } else {
                    0
                };
                let ng = cur_g.saturating_add(base_step).saturating_add(occ_pen);
                if ng < g_cost[n] {
                    g_cost[n] = ng;
                    parent[n] = cur as u16;
                    heap.push(Reverse((ng as u32 + heuristic(n), n as u16)));
                }
            }
        }

        if !reached {
            return None;
        }
        let mut cells_rev = Vec::new();
        let mut cur = di;
        while cur != si && cells_rev.len() < pathfind::MAX_WAYPOINTS {
            cells_rev.push(Pos::new((cur % DIM) as u8, (cur / DIM) as u8));
            let p = parent[cur];
            if p == NONE {
                return None;
            }
            cur = p as usize;
        }
        cells_rev.reverse();
        Some(self.compress_waypoints(start, &cells_rev, &flow))
    }

    /// As above, with the side-step withheld when `may_side_step` is false. No
    /// caller passes `false` now that the swap arm's refusal is the wait
    /// (`00480000.c:6459-6463`).
    pub(crate) fn request_path_with(&mut self, i: usize, may_side_step: bool) {
        // **`onRoute = 0`, at the head of the arm.** `BattleMan_Step`
        // (`0x0048F1DD`) clears it as the first statement under `local_10 == 2
        // || local_10 == 3`, before `FUN_004904EC`, and again before
        // `BattleMen_SwapPlaces` in the friendly arm. **[V]**, decompiled.
        self.fighters[i].path.clear();

        // Live battles (`tactical_ai == true`): ALWAYS plot the true shortest valid waypoint path
        // across castle stairs/rubble/towers and open-field rivers/bridges before side-stepping!
        if self.tactical_ai {
            let (start, dest, hold, barred, side) = {
                let f = &self.fighters[i];
                (f.pos(), Pos::new(f.target.0, f.target.1), f.hold, f.barred, f.side)
            };
            // Anti-2-tile-pacing check: if right beside our destination (`<= 2` tiles) and the
            // destination itself is occupied by a STATIONARY ally or permanently blocked (and not
            // water-filling / gate-ramming), settle cleanly right here instead of pacing forever!
            let dist = chebyshev(start.x as i16, start.y as i16, dest.x as i16, dest.y as i16);
            let di = dest.y as usize * DIM + dest.x as usize;
            let special_goal = self.sim.figures[self.fighters[i].sim].state == State::FillingMoat
                || (self.fighters[i].troop == Troop::BatteringRams
                    && self.field.cells[di].flags
                        & (crate::siege::FLAG_WALL | crate::siege::FLAG_DRAWBRIDGE)
                        != 0);
            if !special_goal && dist <= 2 {
                let dest_stationary = self.blocked[di]
                    || self.occupant[di].is_some_and(|o| {
                        let o = o as usize;
                        o != i && self.fighters[o].side == side && !self.is_fighter_moving(o)
                    });
                if dest_stationary {
                    let pos = (start.x, start.y);
                    self.fighters[i].target = pos;
                    self.fighters[i].path.clear();
                    self.fighters[i].barred = 0;
                    self.stand(i);
                    return;
                }
            }
            if hold == 0 && barred < 6 {
                let found = self.find_shortest_path(i, start, dest, true);
                let f = &mut self.fighters[i];
                f.hold = 16;
                f.reroutes = f.reroutes.saturating_add(1);
                if let Some(path) = found {
                    if !path.is_empty() {
                        f.path = path;
                        f.barred = 0;
                        return;
                    }
                }
                f.barred = f.barred.saturating_add(1);
            }
            if may_side_step && self.side_step(i) {
                return;
            }
            self.fighters[i].delay = 14;
            return;
        }

        // **The side-step comes first** — before the cooldown, before `barred`,
        // before any search: `DAT_00554474 = FUN_004904EC(); if (DAT_00554474
        // != 8) local_10 = 1;`, and `local_10 == 1` is the tail that moves him.
        if may_side_step && self.side_step(i) {
            return;
        }
        {
            let f = &self.fighters[i];
            if f.hold > 0 || f.barred >= 4 {
                return;
            }
        }
        let (start, dest, side) = {
            let f = &self.fighters[i];
            (f.pos(), Pos::new(f.target.0, f.target.1), f.side)
        };

        let dest_idx = dest.y as usize * DIM + dest.x as usize;
        let filling_water_dest = self.sim.figures[self.fighters[i].sim].state == State::FillingMoat
            && self.field.cells[dest_idx].surface == crate::siege::SURFACE_WATER;
        let mut grid = Grid::open();
        for (c, blocked) in self.blocked.iter().enumerate() {
            if *blocked && !(filling_water_dest && c == dest_idx) {
                grid.blocked[c] = true;
            }
            grid.elevation[c] = self.field.cells[c].elevation;
        }
        for (c, occ) in self.occupant.iter().enumerate() {
            if let Some(o) = occ {
                if self.fighters[*o as usize].side == side && *o as usize != i {
                    grid.occupied[c] = true;
                }
            }
        }

        let search = pathfind::search(&grid, start, dest);
        let is_siege = self.siege.is_siege;
        let human = self.sim.figures[self.fighters[i].sim].owner_is_human;
        let f = &mut self.fighters[i];
        f.hold = 64;
        f.reroutes = f.reroutes.saturating_add(1);
        // **`Path_DetourTooLong` (`0x00472227`), where the original asks it**:
        //
        // `Outcome::NoSearchNeeded` returns an empty cost field, and the
        // original's skipped search leaves `g_pathCost` holding the last
        // search's. Reading 0 there is "not too long", the only reading that
        // does not depend on another figure's leftovers. `[D]`.
        let cost = search.cost.get(dest.y as usize * DIM + dest.x as usize).copied().unwrap_or(0);
        let straight = chebyshev(f.x as i16, f.y as i16, dest.x as i16, dest.y as i16);
        if crate::movement::detour_too_long(human, is_siege, f.side, cost, straight) {
            // `00480000.c:6525-6529`: `tgX = mapX; tgY = mapY; return 0` —
            // ahead of the tail, so no `state = 1` and no `delay`; the
            // `holdIt = 64` above is what holds him. **[V]**.
            f.target = (f.x, f.y);
            f.path.clear();
            return;
        }
        match search.outcome {
            Outcome::Found => {
                let mut path = pathfind::extract(&grid, &search, start, dest);
                path.reverse(); // consumed from the end
                if path.is_empty() {
                    f.barred = f.barred.saturating_add(1);
                } else {
                    f.path = path;
                    f.barred = 0;
                }
            }
            // `BattleMan_Step` runs `Path_Extract` on it whether or not the
            // flood fill ran. [`pathfind::Grid::walk_line`] is that walk, out
            // of `0x004710F2`. Applied only here.
            Outcome::NoSearchNeeded => {
                if let Some(cost) = grid.walk_line(start, dest) {
                    let walked = pathfind::Search { outcome: Outcome::Found, cost };
                    let mut path = pathfind::extract(&grid, &walked, start, dest);
                    path.reverse();
                    let f = &mut self.fighters[i];
                    if !path.is_empty() {
                        f.path = path;
                        f.barred = 0;
                    }
                }
            }
            Outcome::Unreachable => f.barred = f.barred.saturating_add(1),
        }
        // **`00480000.c:6583-6586`, the tail of the blocked arm**: `local_10`
        // still 2 or 3 — `FUN_004904EC` answered 8 and no route came back — is
        // `delayState = state; state = 1; delay = 100`. **[V]**, decompiled.
        //
        // The two early returns above — `hold > 0`, `barred >= 4` — are left
        // out: they stand for `holdIt`'s own cooldown, which the original
        // reloads on the way through this arm rather than at its tail. `[D]`.
        if self.fighters[i].path.is_empty() {
            self.fighters[i].delay = PARK;
        }
    }

    /// **`BattleMan_Step`'s friendly arm** (`0x0048F1DD`,
    /// `00480000.c:6441-6463`) — `local_10 == 0` and not a siege engine:
    ///
    /// ```c
    /// if (other.state != 2 && cur.unit == other.unit) {           /* :6442-6443 */
    ///     cur.onRoute = 0;                                        /* :6444 */
    ///     iVar2 = BattleMen_SwapPlaces();                         /* :6445 */
    ///     if (iVar2 == 2) { other.state = 1; other.delayState = 3;
    ///         other.delay = ((byte)other & 1) + 1;
    ///         other.barred = 0; cur.barred = 0;      return 0; }  /* :6446-6454 */
    ///     if (iVar2 == 0) { cur.delayState = cur.state; cur.state = 1;
    ///         cur.delay = ((byte)other & 1) + 1;     return 0; }  /* :6456-6460 */
    /// }
    /// local_10 = 3;                                               /* :6463 */
    /// ```
    ///
    /// The **wait** is what makes the refusals mean anything: a man whose swap
    /// his own unit refuses stands a frame or two in formation and asks for no
    /// route.
    /// Try stepping immediately into an open adjacent parallel lane (`dir ± 1` octant) when a
    /// moving teammate is directly ahead (e.g. shifting into the open second lane of a 2-wide
    /// bridge so soldiers cross double-file instead of waiting single-file!).
    /// Re-plans congestion-aware waypoints from the new lane if our old waypoint sat on the
    /// crowded lane right ahead so we keep marching straight down the open lane.
    fn parallel_lane_step(&mut self, i: usize) -> bool {
        let (x, y, troop, final_target, step_goal) = {
            let f = &self.fighters[i];
            let sg = f.path.last().map_or(f.target, |p| (p.x, p.y));
            (f.x, f.y, f.troop, f.target, sg)
        };
        if troop.is_siege() {
            return false;
        }
        let Some(dir) = facing_from_delta(step_goal.0 as i32 - x as i32, step_goal.1 as i32 - y as i32)
        else {
            return false;
        };
        let cur_dist = chebyshev(x as i16, y as i16, step_goal.0 as i16, step_goal.1 as i16);
        let cur_idx = y as usize * DIM + x as usize;
        let alt_dirs = if (i & 1) == 0 {
            [(dir + 1) & 7, (dir + 7) & 7]
        } else {
            [(dir + 7) & 7, (dir + 1) & 7]
        };
        for d in alt_dirs {
            let (dx, dy) = FACING_DELTA[d as usize];
            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
            if !(0..DIM as i32).contains(&nx) || !(0..DIM as i32).contains(&ny) {
                continue;
            }
            if !self.side_step_cell_is_free(i, nx as usize, ny as usize) {
                continue;
            }
            // Corner-cutting prevention on diagonal shifts
            if dx != 0 && dy != 0 {
                let c1 = y as usize * DIM + nx as usize;
                let c2 = ny as usize * DIM + x as usize;
                let ok1 = !self.blocked[c1] && self.can_step_cells(cur_idx, c1);
                let ok2 = !self.blocked[c2] && self.can_step_cells(cur_idx, c2);
                if !ok1 && !ok2 {
                    continue;
                }
            }
            let new_dist = chebyshev(nx as i16, ny as i16, step_goal.0 as i16, step_goal.1 as i16);
            if new_dist > cur_dist {
                continue;
            }
            let new_pos = Pos::new(nx as u8, ny as u8);
            self.fighters[i].facing = d;
            self.fighters[i].barred = 0;
            self.enter(i, new_pos);
            // If our remaining waypoint was right on the crowded lane (`<= 4` tiles away),
            // re-plot from our new parallel lane so we glide straight down it instead of
            // cutting back into the single-file queue!
            let dest_pos = Pos::new(final_target.0, final_target.1);
            if new_pos != dest_pos && !self.fighters[i].path.is_empty() && cur_dist <= 4 {
                if let Some(replan) = self.find_shortest_path(i, new_pos, dest_pos, false) {
                    if !replan.is_empty() {
                        self.fighters[i].path = replan;
                    }
                }
            }
            return true;
        }
        false
    }

    pub(crate) fn friendly_step(&mut self, i: usize, other: usize) {
        if self.tactical_ai && self.is_alive(other) {
            // 1. Moving teammate directly ahead: FIRST check if an open adjacent parallel lane
            //    exists (e.g. the second lane of a 2-wide bridge!) and slide into it immediately
            //    to cross double-file! Only wait briefly if both parallel lanes are busy/walled.
            if self.is_fighter_moving(other) {
                if self.parallel_lane_step(i) {
                    return;
                }
                if self.fighters[i].barred < 3 {
                    self.fighters[i].anim = Motion::Idle;
                    self.fighters[i].delay = 4 + ((i as u8) & 3);
                    self.fighters[i].barred = self.fighters[i].barred.saturating_add(1);
                    return;
                }
            }
            // 2. Stationary teammate occupying our immediate destination (`<= 2` tiles away):
            //    settle cleanly in place so the soldier NEVER enters a 2-tile pacing loop!
            let (fx, fy) = (self.fighters[i].x, self.fighters[i].y);
            let (tx, ty) = self.fighters[i].target;
            let dist = chebyshev(fx as i16, fy as i16, tx as i16, ty as i16);
            let special_goal = self.sim.figures[self.fighters[i].sim].state == State::FillingMoat
                || (self.fighters[i].troop == Troop::BatteringRams
                    && self.field.cells[ty as usize * DIM + tx as usize].flags
                        & (crate::siege::FLAG_WALL | crate::siege::FLAG_DRAWBRIDGE)
                        != 0);
            if !special_goal && dist <= 2 && !self.is_fighter_moving(other) {
                let di = ty as usize * DIM + tx as usize;
                let dest_taken = self.blocked[di]
                    || (self.fighters[other].x == tx && self.fighters[other].y == ty)
                    || self.occupant[di].is_some_and(|o| {
                        let o = o as usize;
                        o != i && self.fighters[o].side == self.fighters[i].side && !self.is_fighter_moving(o)
                    });
                if dest_taken {
                    self.fighters[i].target = (fx, fy);
                    self.fighters[i].path.clear();
                    self.fighters[i].barred = 0;
                    self.stand(i);
                    return;
                }
            }
        }
        if self.is_alive(other) && self.unit_of(i) == self.unit_of(other) {
            // `cur.onRoute = 0`, `00480000.c:6444`, ahead of the call.
            self.fighters[i].path.clear();
            match self.swap_verdict(i, other) {
                2 => return self.swap_places(i, other),
                0 => {
                    // `cur.state = 1` (`00480000.c:6458`) is [`Fighter::delay`]
                    // here, and `BattleMan_StateDelay` (`0x00482F91`) opens on
                    // `Anim_Stand` — the write `step_one` makes on every later
                    // tick of the wait, made on this one too.
                    self.fighters[i].anim = Motion::Idle;
                    self.fighters[i].delay = (other & 1) as u8 + 1;
                    return;
                }
                _ => {}
            }
        }
        // `local_10 = 3`, `00480000.c:6463`: the side-step, then the search.
        self.request_path(i)
    }

    /// **`BattleMen_SwapPlaces` (`0x0049005F`) as its answer**: 2 exchange, 0
    /// stand and wait, 1 fall through to the side-step. The refusals in the
    /// original's order.
    fn swap_verdict(&self, i: usize, other: usize) -> u8 {
        // `00490000.c:21-31`: an **AI-owned** blocker is swapped with only
        // inside a siege, and there not by the garrison (`cur.side == 4`) and
        // not by a melee man (`cur.weaponClass == 0`). **[V]**, decompiled.
        if !self.sim.figures[self.fighters[other].sim].owner_is_human
            && (!self.siege.is_siege
                || self.fighters[i].side == SIDE_B
                || WEAPON_CLASS[self.fighters[i].troop.index()] == 0)
        {
            return 1;
        }
        // `00490000.c:32-34`: `cur.troopType == other.troopType &&
        // other.troopType < 7 && cur.troopType < 7`, each failure answering 0.
        let (cur, oth) = (self.fighters[i].troop, self.fighters[other].troop);
        if cur != oth || cur.index() >= 7 || oth.index() >= 7 {
            return 0;
        }
        let state = self.sim.figures[self.fighters[other].sim].state;
        // `00490000.c:35-42`: **states 2, 3 and 8 answer 0.** 2 is the corpse;
        // 3 is `BattleMan_StateWalk` and `progress.free` is our reading of a
        // man half-way into a cell (`[D]` on the reading, **[V]** on the
        // refusal); 8 is `BattleMan_StateChase` (`0x00483E55`, `docs/battle.md`
        // §14.2).
        if state == State::Dead || !self.fighters[other].progress.free || state == State::Chasing {
            return 0;
        }
        // `00490000.c:44-51`: **states 4, 9 and 6 answer 1** — stepped around,
        // never pulled off the cell. 4 is `BattleMan_StateMelee`, 9
        // `BattleMan_StateFillMoat`; 6 is `BattleMan_StateAttackWall`
        // (`0x00483A88`), which no fighter of ours holds as a state. `[D]` on
        // that one missing row.
        if matches!(state, State::Melee | State::FillingMoat)
            || (self.tactical_ai
                && state == State::Shooting
                && self.fighters[other].target == (self.fighters[other].x, self.fighters[other].y))
        {
            return 1;
        }
        // `00490000.c:53-56`: `if (cur.tgX == other.tgX && cur.tgY ==
        // other.tgY) { FUN_004928a3(); return 0; }` — two men with one
        // destination are never swapped, and a marching unit is all one
        // target. Ours had this test the other way round: 294 drawn jumps of
        // 32 px in `no_drawn_man_ever_jumps_half_a_cell_in_one_tick`, and the
        // jitter `no_man_alternates_between_two_cells` names. **[V]**.
        if self.fighters[i].target == self.fighters[other].target {
            return 0;
        }
        2
    }
}

/// `delay = 100`, `00480000.c:6585`.
const PARK: u8 = 100;
