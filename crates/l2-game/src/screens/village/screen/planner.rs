//! Standalone productivity-first Village Workforce Planner.
//!
//! Active stations show their live net production / output prominently with direct `[-]` / `[+]`
//! staffing controls and a one-click `Auto-Balance` button; inactive or unavailable stations are
//! visually minimized so redundant "0 workers" clutter stays out of the player's way.

use l2_kingdom::county::County;
use l2_kingdom::tables::{
    Commodity, JOB_CASTLE_BUILDING, JOB_CATTLE_FARMING, JOB_FIELD_RECLAMATION, JOB_GRAIN_FARMING,
    JOB_IDLE_TOWNSFOLK, JOB_IRON_MINING, JOB_STONE_QUARRYING, JOB_WOOD_CUTTING,
};
use l2_view::{village as vill, Canvas};
use super::{Phase, VillageScreen};
use crate::input::Rect;
use crate::screen::Ctx;
use crate::shell::{Face, Pen};

#[path = "panorama.rs"]
mod panorama;

const INK: u8 = 129;
const PANEL: u8 = 9;
const CARD: u8 = 10;
const EDGE: u8 = 12;
const MUTED: u8 = 15;
const PAPER: u8 = 127;
const TEAL: u8 = 38; // Warm burnished gold accent
const GOLD: u8 = 39;
const CORAL: u8 = 87;

use crate::original::ui_chrome::{self, Border, Surface};

const PANEL_RECT: Rect = Rect::new(16, 36, 448, 428);
const FIRST_X: i32 = 30;
const PITCH_X: i32 = 106;
const PITCH_Y: i32 = 81;
const CARD_W: i32 = 98;
const CARD_H: i32 = 73;
const FIRST_Y: i32 = 240;
const WORK_AREA: Rect = Rect::new(FIRST_X, FIRST_Y, 3 * PITCH_X + CARD_W, PITCH_Y + CARD_H);
const SCENE_TOP: i32 = 100;
const SCENE_BOTTOM: i32 = 219;
pub(super) const AUTO_BALANCE: Rect = Rect::new(266, 56, 102, 26);
pub(super) const CLOSE: Rect = Rect::new(376, 56, 72, 26);

const ORDER: [usize; vill::CLUSTER_COUNT] = [1, 2, 7, 6, 4, 0, 5, 3];
const RECTS: [Rect; vill::CLUSTER_COUNT] = {
    let mut rects = [Rect::new(0, 0, 0, 0); vill::CLUSTER_COUNT];
    let mut i = 0;
    while i < ORDER.len() {
        rects[ORDER[i]] = Rect::new(
            FIRST_X + (i % 4) as i32 * PITCH_X,
            FIRST_Y + (i / 4) as i32 * PITCH_Y,
            CARD_W,
            CARD_H,
        );
        i += 1;
    }
    rects
};

pub(super) fn site_at(x: i32, y: i32) -> Option<usize> {
    RECTS.iter().position(|r| r.contains(x, y))
}

pub(super) fn site_rect(cluster: usize) -> Rect {
    RECTS[cluster]
}

pub(super) fn in_work_area(x: i32, y: i32) -> bool {
    WORK_AREA.contains(x, y)
}

pub(super) fn group_point(cluster: usize, slot: usize) -> (i32, i32) {
    let r = RECTS[cluster];
    (r.x + 58 + 7 * (slot % 5) as i32, r.y + 27 + 5 * (slot / 5) as i32)
}

/// Direct `[-]` and `[+]` staffing buttons on the bottom row of each active station card.
pub(super) fn minus_rect(cluster: usize) -> Rect {
    let r = RECTS[cluster];
    Rect::new(r.x + 5, r.y + 51, 21, 17)
}

pub(super) fn plus_rect(cluster: usize) -> Rect {
    let r = RECTS[cluster];
    Rect::new(r.x + r.w - 26, r.y + 51, 21, 17)
}

/// Compact `[+]` activate button on a minimized-but-available ("Off") industry card.
pub(super) fn mini_plus_rect(cluster: usize) -> Rect {
    let r = RECTS[cluster];
    Rect::new(r.x + r.w - 24, r.y + 27, 19, 18)
}

/// Whether an inactive station can be switched ON right now by assigning workers to it.
fn can_activate_station(c: &County, cluster: usize, slot: usize) -> bool {
    industry(cluster, slot).is_some_and(|comm| {
        let s = &c.industry[comm.index()];
        s.has_resource && s.disabled_seasons == 0 && !s.enabled
    })
}

/// Hit-test a direct `[-]` (`delta = -1`) or `[+]` (`delta = 1`) staffing button.
pub(super) fn adjust_button_at(c: &County, x: i32, y: i32) -> Option<(usize, i32)> {
    let slots = VillageScreen::slots(c);
    for cluster in 0..vill::CLUSTER_COUNT {
        let slot = slots[cluster];
        if slot == JOB_IDLE_TOWNSFOLK {
            continue;
        }
        if is_station_active(c, cluster, slot) {
            if minus_rect(cluster).contains(x, y) {
                return Some((cluster, -1));
            }
            if plus_rect(cluster).contains(x, y) {
                return Some((cluster, 1));
            }
        } else if can_activate_station(c, cluster, slot) && mini_plus_rect(cluster).contains(x, y) {
            return Some((cluster, 1));
        }
    }
    None
}

fn industry(cluster: usize, slot: usize) -> Option<Commodity> {
    match cluster {
        0 if slot == JOB_IRON_MINING => Some(Commodity::Iron),
        0 => Some(Commodity::Stone),
        4 => Some(Commodity::Wood),
        5 => Some(Commodity::Weapons),
        _ => None,
    }
}

/// Whether a station is active & actionable right now (inactive ones are minimized so "0 workers" never clutters the UI).
pub(super) fn is_station_active(c: &County, cluster: usize, slot: usize) -> bool {
    if let Some(comm) = industry(cluster, slot) {
        let s = &c.industry[comm.index()];
        return s.has_resource && s.enabled && s.disabled_seasons == 0;
    }
    match slot {
        JOB_GRAIN_FARMING => c.fields_grain > 0 || c.grain > 0,
        JOB_CATTLE_FARMING => c.fields_cattle > 0 || c.herd > 0,
        JOB_FIELD_RECLAMATION => c.fields_reclaiming > 0,
        JOB_CASTLE_BUILDING => c.castle_degraded != 0 && c.castle_switch,
        JOB_IDLE_TOWNSFOLK => c.labour[JOB_IDLE_TOWNSFOLK] > 0,
        _ => false,
    }
}

fn station_icon(slot: usize) -> usize {
    match slot {
        JOB_GRAIN_FARMING => 0,
        JOB_CATTLE_FARMING => 1,
        JOB_FIELD_RECLAMATION => 12,
        JOB_CASTLE_BUILDING => 8,
        JOB_IRON_MINING => 4,
        JOB_STONE_QUARRYING => 3,
        JOB_WOOD_CUTTING => 2,
        7 => 5, // Blacksmith
        _ => 9, // Townspeople
    }
}

fn weapon_plural(weapon_type: usize) -> &'static str {
    match weapon_type {
        0 => "xbows",
        1 => "maces",
        2 => "swords",
        3 => "pikes",
        4 => "bows",
        _ => "armour",
    }
}

/// Concise, decision-relevant production / net-change summary for any job slot.
/// Shared by both the Village Workforce Planner and the Campaign Right-Hand Sidebar.
pub(crate) fn station_production(c: &County, slot: usize) -> (String, bool) {
    match slot {
        JOB_GRAIN_FARMING => {
            let net = c.grain_change_expected - c.grain_eaten;
            if c.grain_change_expected != 0 {
                (format!("{:+} grain", net), net < 0)
            } else if c.grain_grown_expected > 0 {
                (format!("{} crop", c.grain_grown_expected), false)
            } else if c.grain_sown_expected > 0 {
                (format!("{} to sow", c.grain_sown_expected), false)
            } else if c.grain_eaten > 0 {
                (format!("-{} eaten", c.grain_eaten), true)
            } else {
                (format!("{} stored", c.grain), false)
            }
        }
        JOB_CATTLE_FARMING => {
            let net = c.herd_change_expected - c.herd_eaten;
            (format!("{:+} herd", net), net < 0)
        }
        JOB_FIELD_RECLAMATION => {
            if c.fields_reclaiming == 0 {
                ("Idle".into(), false)
            } else if c.reclaim_fields_finishing > 0 {
                (
                    format!(
                        "+{} field{}",
                        c.reclaim_fields_finishing,
                        if c.reclaim_fields_finishing == 1 { "" } else { "s" }
                    ),
                    false,
                )
            } else if c.reclaim_seasons_to_next > 0 {
                (format!("{} szn left", c.reclaim_seasons_to_next), false)
            } else {
                ("Stalled".into(), true)
            }
        }
        JOB_CASTLE_BUILDING => {
            if c.castle_degraded == 0 {
                ("None".into(), false)
            } else if c.castle_stone_owed > 0 || c.castle_wood_owed > 0 {
                ("Need mat.".into(), true)
            } else {
                (format!("{}% built", c.castle_percent), false)
            }
        }
        JOB_WOOD_CUTTING => {
            let s = &c.industry[Commodity::Wood.index()];
            if !s.enabled || s.disabled_seasons > 0 {
                ("Paused".into(), false)
            } else {
                (format!("+{} wood", s.next_season), s.next_season == 0)
            }
        }
        JOB_IRON_MINING => {
            let s = &c.industry[Commodity::Iron.index()];
            if !s.enabled || s.disabled_seasons > 0 {
                ("Paused".into(), false)
            } else {
                (format!("+{} iron", s.next_season), s.next_season == 0)
            }
        }
        JOB_STONE_QUARRYING => {
            let s = &c.industry[Commodity::Stone.index()];
            if !s.enabled || s.disabled_seasons > 0 {
                ("Paused".into(), false)
            } else {
                (format!("+{} stone", s.next_season), s.next_season == 0)
            }
        }
        7 => {
            let s = &c.industry[Commodity::Weapons.index()];
            if !s.enabled || s.disabled_seasons > 0 {
                ("Paused".into(), false)
            } else {
                (format!("+{} {}", s.next_season, weapon_plural(c.weapon_type)), s.next_season == 0)
            }
        }
        _ => (format!("{} free", c.labour[JOB_IDLE_TOWNSFOLK]), false),
    }
}

fn short_name(c: &County, cluster: usize, slot: usize) -> &'static str {
    match cluster {
        0 if slot == JOB_IRON_MINING => "Iron Mine",
        0 if c.industry[Commodity::Stone.index()].has_resource => "Quarry",
        0 => "Minerals",
        1 => "Grain",
        2 => "Cattle",
        3 => "Castle",
        4 => "Forest",
        5 => "Smithy",
        6 => "Idle Pool",
        _ => "Reclaim",
    }
}

fn inactive_reason(c: &County, cluster: usize, slot: usize) -> &'static str {
    if let Some(comm) = industry(cluster, slot) {
        let s = &c.industry[comm.index()];
        if !s.has_resource {
            return "None";
        }
        if s.disabled_seasons > 0 {
            return "Damaged";
        }
        if !s.enabled {
            return "Off";
        }
    }
    match slot {
        JOB_FIELD_RECLAMATION => "No work",
        JOB_CASTLE_BUILDING => "No build",
        JOB_IDLE_TOWNSFOLK => "All busy",
        _ => "Inactive",
    }
}

fn fill(canvas: &mut Canvas, r: Rect, color: u8) {
    canvas.fill_rect(r.x, r.y, r.w, r.h, color);
}

impl VillageScreen {
    pub(super) fn draw_planner(&self, ctx: &Ctx, canvas: &mut Canvas) {
        let pen = Pen {
            assets: &ctx.assets.shell,
            ink: &ctx.assets.ink,
            chrome: ctx.assets.chrome.as_ref(),
            shadow: None,
            caps: None,
        };
        let r = PANEL_RECT;
        if canvas.has_detail() {
            ui_chrome::shadow(canvas, r.x, r.y, r.w, r.h);
            ui_chrome::panel(canvas, r.x, r.y, r.w, r.h, Surface::Stone, Border::RivetedGold);
        } else {
            fill(canvas, Rect::new(r.x + 3, r.y + 4, r.w, r.h), INK);
            fill(canvas, r, PANEL);
        }
        let owned = ctx.game.is_players(self.county);
        let county = self.county_ref(ctx);
        let has_grid = ctx.assets.is_original()
            || ctx.assets.village.as_ref().is_some_and(vill::VillageArt::has_grid);
        if let Some(c) = county.filter(|_| canvas.has_detail()) {
            let weather = ctx.game.kingdom.options.advanced_farming.then_some(c.weather);
            panorama::draw(
                canvas,
                SCENE_TOP,
                ctx.game.kingdom.season,
                weather,
                Self::resource_flags(c),
            );
            // Left and right dark-oak rails framing the painted valley panorama
            ui_chrome::panel(
                canvas,
                FIRST_X,
                SCENE_TOP,
                vill::SCENE_X - FIRST_X,
                SCENE_BOTTOM - SCENE_TOP,
                Surface::DarkOak,
                Border::None,
            );
            ui_chrome::panel(
                canvas,
                vill::SCENE_X + vill::SCENE_W,
                SCENE_TOP,
                21,
                SCENE_BOTTOM - SCENE_TOP,
                Surface::DarkOak,
                Border::None,
            );
            pen.body(canvas, 44, 121, "N", GOLD);
            ui_chrome::rule(canvas, 46, 140, 1, 24, [168, 134, 78, 220]);
            ui_chrome::rule(canvas, 37, 152, 19, 1, [168, 134, 78, 220]);
            ui_chrome::rule(canvas, 45, 148, 3, 9, [228, 186, 98, 255]);
            ui_chrome::rule(canvas, 42, 151, 9, 3, [228, 186, 98, 255]);
            ui_chrome::rule(canvas, 46, 152, 1, 1, [255, 245, 216, 255]);
            ui_chrome::frame(
                canvas,
                FIRST_X - 1,
                SCENE_TOP - 1,
                WORK_AREA.w + 2,
                SCENE_BOTTOM - SCENE_TOP + 2,
                true,
            );
        }

        pen.body(
            canvas,
            FIRST_X,
            47,
            if owned { "TOWN PRODUCTION" } else { "TOWN / VIEW ONLY" },
            TEAL,
        );
        let title = crate::screens::county::county_name(ctx, self.county);
        pen.heading(canvas, FIRST_X, 65, &title, PAPER);

        // One-click Auto-Balance button beside Close (only for player-owned counties)
        if owned {
            let bal_hot = AUTO_BALANCE.contains(self.pointer.0, self.pointer.1);
            if canvas.has_detail() {
                ui_chrome::card(
                    canvas,
                    AUTO_BALANCE.x,
                    AUTO_BALANCE.y,
                    AUTO_BALANCE.w,
                    AUTO_BALANCE.h,
                    if bal_hot { Surface::Gold } else { Surface::Oak },
                    bal_hot,
                    None,
                );
            } else {
                fill(canvas, AUTO_BALANCE, if bal_hot { GOLD } else { CARD });
            }
            pen.body_centred(
                canvas,
                AUTO_BALANCE.x,
                AUTO_BALANCE.y + 7,
                AUTO_BALANCE.w,
                "Auto-Balance",
                if bal_hot { INK } else { PAPER },
            );
        }

        let hovered = CLOSE.contains(self.pointer.0, self.pointer.1);
        if canvas.has_detail() {
            ui_chrome::card(
                canvas,
                CLOSE.x,
                CLOSE.y,
                CLOSE.w,
                CLOSE.h,
                if hovered { Surface::Gold } else { Surface::Bronze },
                hovered,
                None,
            );
        } else {
            fill(canvas, CLOSE, if hovered { GOLD } else { EDGE });
        }
        pen.body_centred(
            canvas,
            CLOSE.x,
            CLOSE.y + 7,
            CLOSE.w,
            "Close",
            if hovered { INK } else { PAPER },
        );

        if let Some(c) = county {
            pen.body(canvas, FIRST_X, 224, "Production & Staffing", PAPER);
            let idle = c.labour[JOB_IDLE_TOWNSFOLK];
            pen.body(
                canvas,
                298,
                224,
                &format!("Unassigned: {idle}"),
                if idle > 0 { GOLD } else { MUTED },
            );
            if canvas.has_detail() {
                ui_chrome::panel(
                    canvas,
                    vill::SCENE_X + 7,
                    186,
                    128,
                    24,
                    Surface::DarkOak,
                    Border::Gold,
                );
            } else {
                fill(canvas, Rect::new(vill::SCENE_X + 7, 186, 128, 24), INK);
            }
            pen.number_in(
                Face::Body,
                canvas,
                vill::SCENE_X + 11,
                193,
                c.population,
                ' ',
                " residents",
                PAPER,
            );
            if ctx.game.kingdom.options.advanced_farming {
                if canvas.has_detail() {
                    ui_chrome::panel(canvas, 323, 186, 97, 24, Surface::DarkOak, Border::Gold);
                } else {
                    fill(canvas, Rect::new(323, 186, 97, 24), INK);
                }
                pen.body_centred(canvas, 323, 193, 97, c.weather.name(), PAPER);
            }
            self.draw_sites(canvas, &pen, c, owned, has_grid);
        }
        if self.phase == Phase::Band {
            if let Some((x0, y0, x1, y1)) = self.band() {
                let x = x0.max(WORK_AREA.x);
                let y = y0.max(WORK_AREA.y);
                let right = x1.min(WORK_AREA.x + WORK_AREA.w - 1);
                let bottom = y1.min(WORK_AREA.y + WORK_AREA.h - 1);
                pen.outline(canvas, x, y, right - x + 1, bottom - y + 1, GOLD);
            }
        }
        self.draw_planner_help(canvas, &pen, county, owned, has_grid);
    }

    fn draw_sites(&self, canvas: &mut Canvas, pen: &Pen<'_>, c: &County, owned: bool, has_grid: bool) {
        let slots = Self::slots(c);
        let (quarry, mine) = Self::resources(c);
        for (cluster, &r) in RECTS.iter().enumerate() {
            let slot = slots[cluster];
            let active = is_station_active(c, cluster, slot);
            let available = vill::cluster_is_clickable(cluster, quarry, mine);
            let hot = r.contains(self.pointer.0, self.pointer.1)
                && has_grid
                && (self.phase == Phase::Carry || self.phase == Phase::Idle && available);
            let selected = self.drag_cluster == cluster + 1;
            let title = short_name(c, cluster, slot);

            if !active {
                // Visually minimize inactive/unavailable stations — compact muted card with NO "0 workers" clutter!
                let mini = Rect::new(r.x, r.y + 18, r.w, 36);
                let activatable = owned && can_activate_station(c, cluster, slot);
                if canvas.has_detail() {
                    ui_chrome::panel(
                        canvas,
                        mini.x,
                        mini.y,
                        mini.w,
                        mini.h,
                        Surface::DarkOak,
                        if hot { Border::Gold } else { Border::Bevel },
                    );
                } else {
                    fill(canvas, mini, INK);
                    pen.outline(canvas, mini.x, mini.y, mini.w, mini.h, EDGE);
                }
                pen.body(canvas, mini.x + 8, mini.y + 5, title, MUTED);
                pen.body(canvas, mini.x + 8, mini.y + 20, inactive_reason(c, cluster, slot), MUTED);
                if activatable {
                    let p_r = mini_plus_rect(cluster);
                    let p_hot = p_r.contains(self.pointer.0, self.pointer.1);
                    if canvas.has_detail() {
                        ui_chrome::card(
                            canvas,
                            p_r.x,
                            p_r.y,
                            p_r.w,
                            p_r.h,
                            if p_hot { Surface::Gold } else { Surface::Oak },
                            p_hot,
                            None,
                        );
                    }
                    pen.body_centred(
                        canvas,
                        p_r.x,
                        p_r.y + 3,
                        p_r.w,
                        "+",
                        if p_hot { INK } else { PAPER },
                    );
                }
                continue;
            }

            // Active station card: prominent productivity headline + direct [-] / [+] staffing controls!
            let (prod_text, warn) = station_production(c, slot);
            let workers = c.labour[slot];
            let short_staffed = workers < c.labour_wanted[slot];
            let accent = if warn || short_staffed {
                Some([238, 118, 92])
            } else {
                Some([218, 178, 96])
            };
            if canvas.has_detail() {
                ui_chrome::card(canvas, r.x, r.y, r.w, r.h, Surface::Oak, selected || hot, accent);
                ui_chrome::icon_badge(canvas, r.x + 6, r.y + 5, 16, 16, station_icon(slot));
            } else {
                fill(canvas, r, CARD);
                pen.outline(canvas, r.x, r.y, r.w, r.h, if selected || hot { GOLD } else { EDGE });
            }
            pen.body(canvas, r.x + 25, r.y + 6, title, PAPER);

            // Prominent decision-making metric: live production / net change
            let prod_ink = if warn { CORAL } else { GOLD };
            pen.body_centred(canvas, r.x + 4, r.y + 27, r.w - 8, &prod_text, prod_ink);

            if canvas.has_detail() {
                ui_chrome::rule(canvas, r.x + 6, r.y + 46, r.w - 12, 1, [146, 114, 68, 165]);
            }

            // Direct [-] / [+] controls for owned active stations (excluding Idle Pool)
            if owned && slot != JOB_IDLE_TOWNSFOLK {
                let m_r = minus_rect(cluster);
                let p_r = plus_rect(cluster);
                let m_hot = m_r.contains(self.pointer.0, self.pointer.1);
                let p_hot = p_r.contains(self.pointer.0, self.pointer.1);
                if canvas.has_detail() {
                    ui_chrome::card(
                        canvas,
                        m_r.x,
                        m_r.y,
                        m_r.w,
                        m_r.h,
                        if m_hot { Surface::Gold } else { Surface::DarkOak },
                        m_hot,
                        None,
                    );
                    ui_chrome::card(
                        canvas,
                        p_r.x,
                        p_r.y,
                        p_r.w,
                        p_r.h,
                        if p_hot { Surface::Gold } else { Surface::DarkOak },
                        p_hot,
                        None,
                    );
                }
                pen.body_centred(canvas, m_r.x, m_r.y + 2, m_r.w, "-", if m_hot { INK } else { PAPER });
                pen.body_centred(canvas, p_r.x, p_r.y + 2, p_r.w, "+", if p_hot { INK } else { PAPER });
                pen.body_centred(
                    canvas,
                    r.x + 27,
                    r.y + 53,
                    r.w - 54,
                    &format!("{workers}"),
                    if short_staffed { CORAL } else { MUTED },
                );
            } else {
                pen.body_centred(
                    canvas,
                    r.x + 6,
                    r.y + 53,
                    r.w - 12,
                    if slot == JOB_IDLE_TOWNSFOLK { "Unassigned" } else { "View only" },
                    MUTED,
                );
            }
        }
    }

    fn draw_planner_help(
        &self,
        canvas: &mut Canvas,
        pen: &Pen<'_>,
        _county: Option<&County>,
        owned: bool,
        has_grid: bool,
    ) {
        let r = Rect::new(FIRST_X, 403, WORK_AREA.w, 48);
        if canvas.has_detail() {
            ui_chrome::panel(canvas, r.x, r.y, r.w, r.h, Surface::DarkOak, Border::Bevel);
            ui_chrome::rule(canvas, r.x + 2, r.y + 2, 2, r.h - 4, [214, 174, 92, 255]);
        } else {
            fill(canvas, r, INK);
        }
        let x = r.x + 10;
        if !has_grid {
            pen.body(canvas, x, 410, "Work site controls unavailable", GOLD);
        } else if !owned {
            pen.body(canvas, x, 410, "Viewing foreign county — click any station to inspect.", PAPER);
        } else {
            let line1 = if self.status.is_empty() {
                "Click - / + on any station to shift workers, or click Auto-Balance."
            } else {
                &self.status
            };
            pen.body(canvas, x, 410, line1, if self.status.is_empty() { PAPER } else { TEAL });
            pen.body(
                canvas,
                x,
                429,
                "Click a station title to inspect full details, weapons, or forecasts.",
                MUTED,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Assets;
    use crate::input::Event;
    use crate::screen::{Screen, ScreenId, Transition};
    use l2_kingdom::tables::{JOB_CATTLE_FARMING, JOB_GRAIN_FARMING, JOB_WOOD_CUTTING};
    use l2_mods::vfs::Vfs;

    #[test]
    fn all_painted_groups_hit_their_own_cards() {
        for (cluster, r) in RECTS.iter().enumerate() {
            assert_eq!(site_at(r.x, r.y), Some(cluster));
            for group in 0..vill::ICONS_PER_CLUSTER {
                let (x, y) = group_point(cluster, group);
                assert!(in_work_area(x, y));
                assert_eq!(site_at(x, y), Some(cluster));
            }
        }
        assert!(site_at(CLOSE.x, CLOSE.y).is_none());
        assert!(site_at(FIRST_X + CARD_W, FIRST_Y).is_none(), "the gutter isn't a site");
    }

    #[test]
    fn standalone_card_clicks_and_bands_dispatch_existing_village_actions() {
        let (mut game, _) = crate::screens::village::tests::world();
        let assets = Assets::load_original(&Vfs::new()).unwrap();
        let mut ctx = Ctx { game: &mut game, assets: &assets };
        let mut screen = VillageScreen::new(1);

        let grain = (55, 252);
        screen.handle(Event::Click { x: grain.0, y: grain.1 }, &mut ctx);
        screen.handle(Event::Release { x: grain.0, y: grain.1 }, &mut ctx);
        for _ in 1..VillageScreen::CLICK_SETTLE_TICKS {
            assert_eq!(screen.update(&mut ctx), Transition::Stay);
        }
        assert_eq!(screen.update(&mut ctx), Transition::Push(ScreenId::Job(1, JOB_GRAIN_FARMING)));

        screen.handle(Event::Click { x: 189, y: 264 }, &mut ctx);
        screen.handle(Event::Pointer { x: 229, y: 291 }, &mut ctx);
        assert_eq!(screen.phase(), Phase::Band);
        screen.handle(Event::Release { x: 229, y: 291 }, &mut ctx);
        assert_eq!(screen.phase(), Phase::Carry);
        assert_eq!(ctx.game.kingdom.counties[1].labour[JOB_CATTLE_FARMING], 218);

        screen.handle(Event::Click { x: 54, y: 333 }, &mut ctx);
        assert_eq!(screen.phase(), Phase::Idle);
        assert_eq!(ctx.game.kingdom.counties[1].labour[JOB_CATTLE_FARMING], 0);
        assert_eq!(ctx.game.kingdom.counties[1].labour[JOB_WOOD_CUTTING], 435);
        assert_eq!(screen.handle(Event::Release { x: 412, y: 69 }, &mut ctx), Transition::Pop);
    }
}
