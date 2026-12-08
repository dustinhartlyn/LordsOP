#![allow(unused_imports)]
use super::*;
use crate::screens::setup::skirmish::STRENGTH_WEIGHT;
use l2_view::Clip;

const UNIT_SHORT_NAMES: [&str; 11] = [
    "Peasant",
    "X-bow",
    "Mace",
    "Sword",
    "Pike",
    "Archer",
    "Knight",
    "Catapult",
    "Tower",
    "Ram",
    "Boil Oil",
];

/// What page 12 draws in place of the battle description and the two army
/// boxes once `DAT_0056899C` is up — `FUN_0042051C` (`00420000.c:124-131`)
/// calls `FUN_0042130F` and `FUN_00420DE4` instead of `FUN_00421231` and
/// `FUN_004209C1`, and `FUN_0041E61D` swaps the background for `skircust.pl8`.
impl SetupScreen {
    /// **`FUN_00420D40` (`0x00420D40`, `00420000.c:296-325`)** — the
    /// twelve-frame animation, whose only state is
    /// [`SetupScreen::tick_banner`]'s counter.
    pub(crate) fn paint_skirmish_banner(&self, canvas: &mut Canvas, pen: &Pen) {
        let (x, y) = BANNER_AT[usize::from(self.skirmish.custom)];
        if pen.assets.original && canvas.has_detail() {
            return;
        }
        if let Some(f) =
            pen.assets.sheet(BATTLE_SHEET).and_then(|s| s.frame(BANNER_FRAME_BASE + self.banner))
        {
            canvas.blit(&f, x, y);
        }
    }

    /// **`FUN_0042130F` (`0x0042130F`, `00420000.c:448-499`) and
    /// `FUN_00420DE4` (`0x00420DE4`, `00420000.c:330-364`)**, in the painter's
    /// order.
    pub(crate) fn paint_skirmish_custom(&self, ctx: &Ctx, canvas: &mut Canvas, pen: &Pen) {
        if pen.assets.original && canvas.has_detail() {
            self.paint_custom_muster_detail(canvas, pen);
            self.paint_custom_sides_detail(ctx, canvas, pen);
            self.paint_custom_count_buttons(canvas, pen);
            return;
        }
        self.paint_custom_muster(canvas, pen);
        self.paint_custom_sides(ctx, canvas, pen);
        self.paint_custom_count_buttons(canvas, pen);
    }

    /// Native 3x left-column Armies editor (`x = 11..236`, `y = 14..469`).
    fn paint_custom_muster_detail(&self, canvas: &mut Canvas, pen: &Pen) {
        let s = &self.skirmish;
        let (mine, _) = s.fill_armies(&self.troops);
        let spare = s.spare_strength(&self.troops);

        // Header + role subtitle
        pen.heading_centred(canvas, 15, 20, 217, "Your Army", font::HIGHLIGHT);
        let role_sub = if s.local_defends {
            "Defender Roster"
        } else {
            "Attacker Roster"
        };
        pen.body_centred(canvas, 15, 43, 217, role_sub, font::TEXT);
        crate::original::ui_chrome::rule(canvas, 20, 60, 207, 1, [196, 158, 92, 190]);

        // Unspent strength points + total head count bar (y = 64..84)
        crate::original::ui_chrome::panel(
            canvas,
            17,
            64,
            213,
            20,
            crate::original::ui_chrome::Surface::DarkOak,
            crate::original::ui_chrome::Border::Bevel,
        );
        let pts_str = format!("Points left: {spare}");
        let pts_ink = if spare > 0 { font::HIGHLIGHT } else { font::TEXT };
        pen.body(canvas, 23, 67, &pts_str, pts_ink);
        let men_str = format!("{} {}", mine.men, if mine.men == 1 { "man" } else { "men" });
        pen.body_centred(canvas, 152, 67, 74, &men_str, font::HIGHLIGHT);

        // Column labels (y = 88..101)
        pen.body(canvas, 20, 88, "Unit", font::TEXT);
        pen.body_centred(canvas, 95, 88, 70, "Adjust", font::TEXT);
        pen.body_centred(canvas, 168, 88, 32, "Qty", font::TEXT);
        pen.body_centred(canvas, 201, 88, 30, "Wt", font::TEXT);
        crate::original::ui_chrome::rule(canvas, 18, 101, 211, 1, [160, 134, 88, 160]);

        let rows = if s.kind == 2 { STRENGTH_WEIGHT.len() } else { 7 };
        let my_shield = (self.shield % 5 + 1) as u8;
        for slot in 0..rows {
            let row_y = COUNT_Y0 + slot as i32 * COUNT_PITCH;
            let role_allows = slot <= 6 || (s.kind == 2 && s.local_defends == (slot == 10));
            let count = mine.counts[slot] as i32;

            // Subtle row strip
            crate::original::ui_chrome::panel(
                canvas,
                16,
                row_y - 4,
                215,
                25,
                if !role_allows {
                    crate::original::ui_chrome::Surface::Stone
                } else if slot % 2 == 0 {
                    crate::original::ui_chrome::Surface::DarkOak
                } else {
                    crate::original::ui_chrome::Surface::Stone
                },
                crate::original::ui_chrome::Border::None,
            );

            // Real soldier sprite (slots 0..7) or medieval siege engine icon (slots 7..10)
            if slot < 7 {
                crate::original::ui_chrome::panel(
                    canvas,
                    18,
                    row_y - 3,
                    22,
                    22,
                    crate::original::ui_chrome::Surface::DarkOak,
                    crate::original::ui_chrome::Border::Bevel,
                );
                let troop = l2_sim::ALL_TROOPS[slot];
                let clip = Clip {
                    x0: 19,
                    y0: row_y - 2,
                    x1: 39,
                    y1: row_y + 18,
                };
                let cy = if slot == 6 { row_y + 21 } else { row_y + 23 };
                crate::original::draw_map_troop(
                    canvas,
                    troop,
                    my_shield,
                    4,
                    0,
                    (29, cy),
                    clip,
                );
            } else {
                crate::original::draw_siege_engine_badge(
                    canvas,
                    slot - 7,
                    18,
                    row_y - 3,
                    22,
                    role_allows,
                );
            }

            // Unit name
            let name_ink = if !role_allows {
                font::DISABLED
            } else if count > 0 {
                font::HIGHLIGHT
            } else {
                font::TEXT
            };
            pen.body(canvas, 43, row_y + 2, UNIT_SHORT_NAMES[slot], name_ink);

            // Quantity & Strength Weight (cleanly to the right of COUNT_X[3] + 16 = 166)
            let qty_ink = if !role_allows {
                font::DISABLED
            } else if count > 0 {
                font::HIGHLIGHT
            } else {
                font::TEXT
            };
            pen.number_centred(canvas, 168, row_y + 2, 32, count, ' ', "", qty_ink);
            pen.number_centred(
                canvas,
                201,
                row_y + 2,
                30,
                STRENGTH_WEIGHT[slot],
                ' ',
                "",
                if role_allows { font::TEXT } else { font::DISABLED },
            );
        }

        // Bottom hint strip
        let footer = if s.kind == 2 {
            if s.local_defends {
                "Defenders use Boiling Oil"
            } else {
                "Attackers use Siege Engines"
            }
        } else {
            "Sell troops to free points"
        };
        pen.body_centred(canvas, 16, 443, 215, footer, font::TEXT);
    }

    /// Native 3x middle-column Square Map Preview & Forces panel (`x = 242..436`, `y = 14..469`).
    fn paint_custom_sides_detail(&self, ctx: &Ctx, canvas: &mut Canvas, pen: &Pen) {
        let s = &self.skirmish;
        let (mine, theirs) = s.fill_armies(&self.troops);
        let (realm1, realm2) = if s.local_realm() == 1 { (mine, theirs) } else { (theirs, mine) };

        // 1. True 1:1 square live 3x map preview + title (y = 20..216)
        self.paint_skirmish_preview_in(ctx, canvas, 251, 20, 176, 176);
        let text = self.battle_text(ctx, s.row);
        pen.body_centred(canvas, 248, 200, 182, &text.name, font::HIGHLIGHT);

        // 2. Two stacked Force cards moved down cleanly to the bottom (y = 220..463)
        let my_role = if s.realm1_defends() { "Defender" } else { "Attacker" };
        let foe_role = if s.realm1_defends() { "Attacker" } else { "Defender" };
        let my_shield = self.shield % 5;
        let foe_shield = self.skirmish_foe_shield();

        let cards = [
            (220i32, 247i32, 303i32, my_shield, self.name(), my_role, realm1, s.budget_for(&self.troops, 0), true),
            (345i32, 372i32, 428i32, foe_shield, "The Baron".to_string(), foe_role, realm2, s.budget_for(&self.troops, 1), false),
        ];
        for (card_y, role_y, btn_y, sh, lord_name, role_label, army, budget, is_player) in cards {
            crate::original::ui_chrome::panel(
                canvas,
                250,
                card_y,
                178,
                118,
                crate::original::ui_chrome::Surface::DarkOak,
                crate::original::ui_chrome::Border::Gold,
            );
            crate::original::ui_chrome::mini_shield(canvas, 257, card_y + 10, 40, 44, sh);
            pen.body(
                canvas,
                302,
                card_y + 7,
                &lord_name,
                if is_player { font::HIGHLIGHT } else { font::TEXT },
            );

            // Inline clickable Defender / Attacker toggle button with switch icon (⇄)
            if is_player {
                crate::original::ui_chrome::panel(
                    canvas,
                    302,
                    role_y,
                    118,
                    26,
                    crate::original::ui_chrome::Surface::Gold,
                    crate::original::ui_chrome::Border::RivetedGold,
                );
                pen.body(canvas, 310, role_y + 6, role_label, 128);
                crate::original::draw_swap_icon(canvas, 396, role_y + 4, 18, true);
            } else {
                crate::original::ui_chrome::panel(
                    canvas,
                    302,
                    role_y,
                    118,
                    26,
                    crate::original::ui_chrome::Surface::Bronze,
                    crate::original::ui_chrome::Border::Gold,
                );
                pen.body(canvas, 310, role_y + 6, role_label, font::HIGHLIGHT);
                crate::original::draw_swap_icon(canvas, 396, role_y + 4, 18, false);
            }

            let stats = format!("{} men  |  {} pts", army.men, army.strength);
            pen.body_centred(canvas, 254, card_y + 61, 170, &stats, font::TEXT);

            // Per-player Army Points adjuster: [<<] [-]  {budget} pts  [+] [>>]
            let can_dec = budget > 200;
            let can_inc = budget < 25_000;
            for (bx, bw, lbl, enabled) in [
                (255i32, 22i32, "<<", can_dec),
                (279, 20, "-", can_dec),
                (379, 20, "+", can_inc),
                (401, 22, ">>", can_inc),
            ] {
                crate::original::ui_chrome::panel(
                    canvas,
                    bx,
                    btn_y,
                    bw,
                    24,
                    if enabled {
                        crate::original::ui_chrome::Surface::Bronze
                    } else {
                        crate::original::ui_chrome::Surface::Stone
                    },
                    if enabled {
                        crate::original::ui_chrome::Border::Gold
                    } else {
                        crate::original::ui_chrome::Border::Bevel
                    },
                );
                pen.body_centred(
                    canvas,
                    bx,
                    btn_y + 5,
                    bw,
                    lbl,
                    if enabled { font::HIGHLIGHT } else { font::DISABLED },
                );
            }
            crate::original::ui_chrome::panel(
                canvas,
                301,
                btn_y,
                76,
                24,
                crate::original::ui_chrome::Surface::Stone,
                crate::original::ui_chrome::Border::Bevel,
            );
            let pts_lbl = format!("{budget} pts");
            pen.body_centred(canvas, 301, btn_y + 5, 76, &pts_lbl, font::HIGHLIGHT);
        }
    }

    /// `FUN_0042130F` — legacy non-native layout.
    fn paint_custom_muster(&self, canvas: &mut Canvas, pen: &Pen) {
        let s = &self.skirmish;
        let (mine, _) = s.fill_armies(&self.troops);
        let w = pen.eng(canvas, GROUP, 0x1C, 0x3C, 0x1B0, font::TEXT);
        pen.number_in(
            Face::Body,
            canvas,
            w,
            0x1B0,
            s.spare_strength(&self.troops),
            ' ',
            SUFFIX,
            font::TEXT,
        );

        let men = mine.men;
        let end = pen.number_in(Face::Body, canvas, 0x2B, 0x1C5, men, ' ', SUFFIX, font::TEXT);
        let noun = if men == 1 { 0x21 } else { 0x1B };
        pen.eng(canvas, GROUP, noun, 0x35 + (end - 0x2B), 0x1C5, font::TEXT);

        let rows = if s.kind == 2 { STRENGTH_WEIGHT.len() } else { 7 };
        for slot in 0..rows {
            let y = 0x6C + slot as i32 * 0x1E;
            let count = mine.counts[slot] as i32;
            let colour = if count == 0 { 0x3F } else { 0x20 };
            pen.number_centred(canvas, 0xA6, y, 0x14, count, ' ', SUFFIX, colour);
            pen.number_centred(canvas, 0x37, y, 0x14, STRENGTH_WEIGHT[slot], ' ', SUFFIX, 0x3F);
        }
    }

    /// `FUN_00420DE4` — legacy non-native layout.
    fn paint_custom_sides(&self, ctx: &Ctx, canvas: &mut Canvas, pen: &Pen) {
        let s = &self.skirmish;
        let (mine, theirs) = s.fill_armies(&self.troops);
        let (realm1, realm2) = if s.local_realm() == 1 { (mine, theirs) } else { (theirs, mine) };
        self.shield_frame(ctx, canvas, pen, 1, 0xD, 0xE6, 0x73);
        pen.body(canvas, 0x113, 0x6E, &self.name(), font::TEXT);
        self.shield_frame(ctx, canvas, pen, 2, 0xD, 0xE6, 0x152);
        pen.body(canvas, 0x113, 0x14D, "", font::TEXT);
        for (y, army) in [(0x82, realm1), (0x161, realm2)] {
            let w = pen.eng(canvas, GROUP, 0x1C, 0x113, y, font::TEXT);
            pen.number_in(Face::Body, canvas, w, y, army.strength, ' ', SUFFIX, font::TEXT);
        }
        pen.eng_centred(canvas, GROUP, 0x17, 300, 0x1AE, 0x78, font::TEXT);
        for (y, diff) in [(0x9C, s.difficulty[0]), (0x17B, s.difficulty[1])] {
            pen.eng_centred(canvas, GROUP, 0x2A + diff as usize, 0x108, y, 0x81, font::TEXT);
        }
        let attacker = if s.realm1_defends() { 1 } else { 2 };
        self.shield_frame(ctx, canvas, pen, attacker, 0x12, 0x114, 0x1AF);
    }

    /// `Pl8_DrawFrame(g_miscCtySheet, g_realms[realm].shieldIndex + base, x, y)`.
    fn shield_frame(
        &self,
        ctx: &Ctx,
        canvas: &mut Canvas,
        pen: &Pen,
        realm: usize,
        base: usize,
        x: i32,
        y: i32,
    ) {
        let Some(r) = ctx.game.kingdom.realms.get(realm) else { return };
        if pen.assets.original && canvas.has_detail() {
            crate::original::ui_chrome::mini_shield(canvas, x, y, 28, 30, (r.shield_index as usize).saturating_sub(1));
            return;
        }
        let frame = r.shield_index as usize + base;
        if let Some(f) = pen.assets.sheet(BATTLE_SHEET).and_then(|s| s.frame(frame)) {
            canvas.blit(&f, x, y);
        }
    }
}

/// Every suffix these two painters pass — `DAT_004D4384` … `DAT_004D4398`,
/// six pointers — is the one-space string, read out of `Lords2.exe` at file
/// offsets `0xD2584` … `0xD2598`. `docs/decisions.md` C140.
const SUFFIX: &str = " ";
