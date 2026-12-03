#![allow(unused_imports)]
use super::*;
use crate::screens::setup::skirmish::ROWS_SHOWN;

/// Page 12's own furniture, under the three captions `FUN_00420630` draws
/// first: the battle list, the four categories, the two sides and the
/// handicap.
impl SetupScreen {
    pub(crate) fn paint_skirmish_page(&self, ctx: &Ctx, canvas: &mut Canvas, pen: &Pen) {
        let s = &self.skirmish;
        let detail = pen.assets.original && canvas.has_detail();

        if detail {
            self.paint_skirmish_ledger_header(canvas, pen);
        }

        for n in 0..ROWS_SHOWN {
            if s.top + n >= s.rows {
                break;
            }
            let y = 0xB9 + n as i32 * 0x10;
            let lit = s.slot == n;
            if detail {
                crate::original::ui_chrome::panel(
                    canvas,
                    0x1D4,
                    y,
                    0x85,
                    0x10,
                    if lit {
                        crate::original::ui_chrome::Surface::Bronze
                    } else {
                        crate::original::ui_chrome::Surface::DarkOak
                    },
                    if lit {
                        crate::original::ui_chrome::Border::Gold
                    } else {
                        crate::original::ui_chrome::Border::None
                    },
                );
            } else {
                canvas.fill_rect(0x1D4, y, 0x85, 0x10, if lit { 0x3F } else { 0x66 });
            }
            let text = self.battle_text(ctx, s.top + n);
            let ink = if detail {
                if lit { font::HIGHLIGHT } else { font::TEXT }
            } else if lit {
                0x66
            } else {
                0x3F
            };
            pen.body_centred(canvas, 0x1D4, y + 1, 0x85, &text.name, ink);
        }

        let rows = s.rows.max(1) as i32;
        let seg = |n: i32| {
            let p = if rows == 0 { 0 } else { n * 100 / rows };
            p * 0x3C / 100
        };
        let above = seg(s.top as i32);
        let below = seg(rows - s.top as i32 - ROWS_SHOWN as i32);
        let thumb = 0x3C - above - below;
        if detail {
            crate::original::draw_scroll_arrow(canvas, 604, 181, 20, 20, true);
            crate::original::draw_scroll_arrow(canvas, 604, 266, 20, 20, false);
            crate::original::ui_chrome::panel(
                canvas,
                0x25C,
                0xCB,
                0x14,
                0x3C,
                crate::original::ui_chrome::Surface::DarkOak,
                crate::original::ui_chrome::Border::Bevel,
            );
            if thumb > 0 {
                crate::original::ui_chrome::panel(
                    canvas,
                    0x25D,
                    0xCB + above,
                    0x12,
                    thumb,
                    crate::original::ui_chrome::Surface::Gold,
                    crate::original::ui_chrome::Border::Bevel,
                );
            }
        } else {
            for (y, h, colour) in
                [(0xCB, above, 0x66), (0xCB + above, thumb, 0x3F), (0xCB + above + thumb, below, 0x66)]
            {
                if h != 0 {
                    canvas.fill_rect(0x25C, y, 0x14, h, colour);
                }
            }
        }

        // **`FUN_004207C3`** — the four categories, top to bottom: 2, 0, 1, 3.
        if detail {
            for (i, (kind, y)) in [(2usize, 291i32), (0, 322), (1, 353), (3, 384)].into_iter().enumerate() {
                let active = s.kind == kind;
                crate::original::ui_chrome::panel(
                    canvas,
                    463,
                    y,
                    167,
                    29,
                    if active {
                        crate::original::ui_chrome::Surface::Bronze
                    } else {
                        crate::original::ui_chrome::Surface::Stone
                    },
                    if active {
                        crate::original::ui_chrome::Border::Gold
                    } else {
                        crate::original::ui_chrome::Border::Bevel
                    },
                );
                crate::original::ui_chrome::icon_badge(canvas, 466, y + 3, 23, 23, [8, 7, 10, 9][i]);
                if kind == 3 {
                    match &s.file {
                        Some(name) => {
                            let ink = if active { font::HIGHLIGHT } else { font::TEXT };
                            pen.body_centred(canvas, 493, y + 8, 134, name, ink);
                        }
                        None => {
                            pen.eng_centred(canvas, GROUP, 0x23, 493, y + 8, 134, font::TEXT);
                        }
                    }
                } else {
                    let ink = if active { font::HIGHLIGHT } else { font::TEXT };
                    pen.eng_centred(canvas, GROUP, 0x14 + kind_caption(kind), 493, y + 8, 134, ink);
                }
            }
        } else {
            for (kind, y) in [(2usize, 299i32), (0, 0x14B), (1, 0x16B)] {
                let colour = if s.kind == kind { 0x20 } else { font::TEXT };
                pen.eng_centred(canvas, GROUP, 0x14 + kind_caption(kind), 0x1FC, y, 0x78, colour);
            }
            match &s.file {
                Some(name) => {
                    let colour = if s.kind == 3 { 0x20 } else { font::TEXT };
                    pen.body_centred(canvas, 0x1EF, 0x188, 0x8D, name, colour);
                }
                None => pen.eng_centred(canvas, GROUP, 0x23, 0x1EF, 0x188, 0x8D, 0xF9),
            }
        }

        if !detail {
            self.paint_skirmish_banner(canvas, pen);
        }

        if s.custom {
            self.paint_skirmish_custom(ctx, canvas, pen);
        } else if detail {
            self.paint_skirmish_main_detail(ctx, canvas, pen);
        } else {
            self.paint_skirmish_battle(ctx, canvas, pen);
            self.paint_skirmish_armies(canvas, pen);
        }
    }

    /// Top crest and category summary inside the right-hand Battle Ledger (`x = 444..638`, `y = 14..170`).
    fn paint_skirmish_ledger_header(&self, canvas: &mut Canvas, pen: &Pen) {
        let s = &self.skirmish;
        crate::original::ui_chrome::panel(
            canvas,
            458,
            24,
            166,
            34,
            crate::original::ui_chrome::Surface::Bronze,
            crate::original::ui_chrome::Border::Gold,
        );
        pen.heading_centred(canvas, 458, 30, 166, "Skirmish", font::HIGHLIGHT);

        crate::original::ui_chrome::panel(
            canvas,
            458,
            66,
            166,
            98,
            crate::original::ui_chrome::Surface::Stone,
            crate::original::ui_chrome::Border::Bevel,
        );
        let (icon, mode, detail_line) = match s.kind {
            2 => (8, "Castle Sieges", "All 5 Castle Tiers"),
            0 => (7, "Field Battles", "10 Tactical Fields"),
            1 => (10, "Grand Battles", "10 Large Mustering Fields"),
            _ => (9, "Custom Maps", "Imported .SKR Scenarios"),
        };
        crate::original::ui_chrome::icon_badge(canvas, 523, 74, 36, 36, icon);
        pen.body_centred(canvas, 462, 116, 158, mode, font::HIGHLIGHT);
        pen.body_centred(canvas, 462, 136, 158, detail_line, font::TEXT);
    }

    /// Render the live 3x map preview for the currently selected Skirmish scenario.
    pub(crate) fn paint_skirmish_preview_in(
        &self,
        ctx: &Ctx,
        canvas: &mut Canvas,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) {
        let s = &self.skirmish;
        let level = s.castle_level();
        let seed = s.seed();
        crate::original::draw_skirmish_preview(
            canvas,
            || match level {
                Some(lvl) => match crate::castle::sheet(lvl) {
                    Some(sheet) => l2_sim::castle::build(lvl, sheet),
                    None => l2_sim::siege::our_castle(lvl),
                },
                None => self.skirmish_field(ctx, seed),
            },
            s.kind,
            s.row,
            level,
            s.local_defends,
            self.shield % 5,
            s.file.as_deref(),
            x,
            y,
            w,
            h,
        );
    }

    /// Opponent's shield index (guaranteed distinct from the player's chosen shield).
    pub(crate) fn skirmish_foe_shield(&self) -> usize {
        let mine = self.shield % 5;
        if mine == 4 { 0 } else { 4 }
    }

    /// Native 3x left-panel Skirmish briefing: compact title + description, large live map
    /// preview, clear Defender/Attacker role switcher, and compact army summary cards.
    fn paint_skirmish_main_detail(&self, ctx: &Ctx, canvas: &mut Canvas, pen: &Pen) {
        let s = &self.skirmish;
        let text = self.battle_text(ctx, s.row);

        // 1. Compact heading + description (y = 20..88)
        pen.drop_caps().heading_centred(canvas, 22, 20, 403, &text.title, font::HIGHLIGHT);
        crate::original::ui_chrome::rule(canvas, 26, 43, 395, 1, [196, 158, 92, 190]);
        pen.buffer_wrapped(canvas, 24, 48, 399, &text.description, font::TEXT);

        // 2. Large live 3x battlefield / castle preview (y = 92..258)
        self.paint_skirmish_preview_in(ctx, canvas, 22, 92, 403, 166);
        if let Some(level) = s.castle_level() {
            let tier_badge = match level.min(4) {
                0 => "Tier I: Wooden Palisade",
                1 => "Tier II: Motte & Bailey",
                2 => "Tier III: Stone Keep",
                3 => "Tier IV: Stone Castle",
                _ => "Tier V: Royal Castle",
            };
            crate::original::ui_chrome::panel(
                canvas,
                30,
                232,
                168,
                20,
                crate::original::ui_chrome::Surface::DarkOak,
                crate::original::ui_chrome::Border::Gold,
            );
            pen.body_centred(canvas, 32, 235, 164, tier_badge, font::HIGHLIGHT);
        }

        // 3. Prominent Defender / Attacker role switcher bar (y = 264..304)
        let my_role = if s.realm1_defends() { 0x17 } else { 0x18 };
        let foe_role = if s.realm1_defends() { 0x18 } else { 0x17 };

        crate::original::ui_chrome::panel(
            canvas,
            20,
            264,
            152,
            40,
            crate::original::ui_chrome::Surface::Bronze,
            crate::original::ui_chrome::Border::Gold,
        );
        pen.body_centred(canvas, 24, 267, 144, "You play as", font::TEXT);
        pen.eng_centred(canvas, GROUP, my_role, 24, 283, 144, font::HIGHLIGHT);

        crate::original::ui_chrome::panel(
            canvas,
            178,
            267,
            91,
            34,
            crate::original::ui_chrome::Surface::Gold,
            crate::original::ui_chrome::Border::RivetedGold,
        );
        pen.body_centred(canvas, 180, 277, 87, "Swap Side", 128);

        crate::original::ui_chrome::panel(
            canvas,
            275,
            264,
            152,
            40,
            crate::original::ui_chrome::Surface::DarkOak,
            crate::original::ui_chrome::Border::Gold,
        );
        pen.body_centred(canvas, 279, 267, 144, "Opponent", font::TEXT);
        pen.eng_centred(canvas, GROUP, foe_role, 279, 283, 144, font::TEXT);

        // 4. Compact Army Cards + Muster Balance (y = 314..460)
        let (mine, theirs) = s.fill_armies(&self.troops);
        let (realm1, realm2) = if s.local_realm() == 1 { (mine, theirs) } else { (theirs, mine) };
        let my_shield = self.shield % 5;
        let foe_shield = self.skirmish_foe_shield();

        let cards = [
            (20i32, my_shield, self.name(), realm1, s.difficulty[0], true),
            (241i32, foe_shield, "The Baron".to_string(), realm2, s.difficulty[1], false),
        ];
        for (x, sh, lord_name, army, diff, is_player) in cards {
            crate::original::ui_chrome::panel(
                canvas,
                x,
                314,
                186,
                114,
                crate::original::ui_chrome::Surface::DarkOak,
                crate::original::ui_chrome::Border::Gold,
            );
            crate::original::ui_chrome::mini_shield(canvas, x + 10, 332, 48, 54, sh);
            let tx = x + 64;
            let tw = 116;
            pen.body_centred(
                canvas,
                tx,
                322,
                tw,
                &lord_name,
                if is_player { font::HIGHLIGHT } else { font::TEXT },
            );
            let men_label = format!("{} {}", army.men, if army.men == 1 { "man" } else { "men" });
            pen.body_centred(canvas, tx, 342, tw, &men_label, font::TEXT);
            let str_label = format!("Strength {}", army.strength);
            pen.body_centred(canvas, tx, 360, tw, &str_label, font::TEXT);
            pen.eng_centred(canvas, GROUP, 0x2A + diff as usize, tx, 380, tw, font::HIGHLIGHT);
            pen.body_centred(canvas, x + 8, 406, 170, "Click to adjust balance", font::TEXT);
        }

        // Center VS medallion
        crate::original::ui_chrome::panel(
            canvas,
            209,
            356,
            29,
            26,
            crate::original::ui_chrome::Surface::Bronze,
            crate::original::ui_chrome::Border::Gold,
        );
        pen.body_centred(canvas, 209, 362, 29, "VS", font::HIGHLIGHT);

        // Balance summary footer
        crate::original::ui_chrome::panel(
            canvas,
            20,
            434,
            407,
            26,
            crate::original::ui_chrome::Surface::DarkOak,
            crate::original::ui_chrome::Border::Bevel,
        );
        let caption = if s.difficulty[0] == 2 { 0x29 } else { 0x28 };
        pen.eng_centred(canvas, GROUP, caption, 24, 440, 399, font::HIGHLIGHT);
    }

    /// **`FUN_00421231` (`0x00421231`, `00420000.c:422-447`)** — legacy non-native layout.
    fn paint_skirmish_battle(&self, ctx: &Ctx, canvas: &mut Canvas, pen: &Pen) {
        let text = self.battle_text(ctx, self.skirmish.row);
        pen.drop_caps().heading_centred(canvas, 0x25, 0x78, 0x179, &text.title, 0x3F);
        pen.buffer_wrapped(canvas, 0x28, 0x98, 0x172, &text.description, 0x3F);
    }

    /// **`FUN_004209C1`** — legacy non-native layout.
    fn paint_skirmish_armies(&self, canvas: &mut Canvas, pen: &Pen) {
        let s = &self.skirmish;
        pen.body_centred(canvas, 0xE, 0x140, 0x96, &self.name(), font::TEXT);
        let (left, right) = if s.realm1_defends() { (0x17, 0x18) } else { (0x18, 0x17) };
        pen.eng_centred(canvas, GROUP, left, 0xB, 0x112, 0x78, font::TEXT);
        pen.eng_centred(canvas, GROUP, right, 0x116, 0x112, 0x78, font::TEXT);

        let caption = if s.difficulty[0] == 2 { 0x29 } else { 0x28 };
        pen.eng_centred(canvas, GROUP, caption, 0xA0, 0x1C8, 0x8C, font::TEXT);

        let (mine, theirs) = s.fill_armies(&self.troops);
        let (realm1, realm2) = if s.local_realm() == 1 { (mine, theirs) } else { (theirs, mine) };
        for (x, army) in [(0x34, realm1), (0x148, realm2)] {
            let w = pen.eng(canvas, GROUP, 0x1C, x, 0x1C6, font::TEXT);
            pen.number_in(Face::Body, canvas, w, 0x1C6, army.strength, ' ', " ", font::TEXT);
        }
    }
}

/// `L2.eng` 11/0x14 … 0x16 are in the order the painter draws them — castle,
/// then the two field categories — so the caption of category `k` is not `k`.
fn kind_caption(kind: usize) -> usize {
    match kind {
        2 => 0,
        0 => 1,
        _ => 2,
    }
}
