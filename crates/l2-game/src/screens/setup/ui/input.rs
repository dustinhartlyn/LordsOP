#![allow(unused_imports)]
use super::*;
use super::render::*;
use super::screen::*;
use super::*;
use super::helpers::*;
use super::constants::*;
use l2_view::Canvas;
use crate::input::{Event, Key, Rect};
use crate::screen::{Ctx, Screen, ScreenId, Transition};
use crate::setup::SetupOptions;
use crate::shell::{self, font, Pen};
use crate::text::{self, TextField};

impl SetupScreen {
    fn colour(&self, index: usize) -> u8 {
        if index == self.selected {
            font::HIGHLIGHT
        } else {
            font::TEXT
        }
    }

    fn draw_item(
        &self,
        canvas: &mut Canvas,
        pen: &Pen,
        index: usize,
        rect: Rect,
        original: bool,
        s: usize,
    ) {
        if original {
            let selected = index == self.selected;
            let fill = if selected { 10 } else { 9 };
            canvas.fill_rect(rect.x, rect.y, rect.w, rect.h, fill);
            let edge = if selected { 0xFB } else { 11 };
            canvas.fill_rect(rect.x, rect.y, 2, rect.h, edge);
            canvas.fill_rect(rect.x + 2, rect.y + rect.h - 1, rect.w - 2, 1, edge);
        } else {
            shell::button_recess(canvas, rect.x, rect.y, rect.w, rect.h);
        }
        pen.eng_centred(
            canvas,
            GROUP,
            s,
            rect.x,
            rect.y + ITEM_TEXT,
            rect.w,
            self.colour(index),
        );
    }

    fn draw_gateway_item(&self, canvas: &mut Canvas, pen: &Pen, index: usize, rect: Rect, s: usize) {
        let selected = index == self.selected;
        crate::original::draw_gateway_button(canvas, rect.x, rect.y, selected);
        let ink = if selected { 128 } else { font::TEXT };
        pen.eng_centred(canvas, GROUP, s, rect.x, rect.y + ITEM_TEXT, rect.w, ink);
    }

    pub(super) fn paint(&self, ctx: &Ctx, canvas: &mut Canvas, pen: &Pen, head: &Pen, page: SetupPage) {
        let native = ctx.assets.has_native_art() && canvas.has_detail();
        match page {
            SetupPage::Title => {
                if native {
                    crate::original::draw_gateway_mark(canvas);
                    head.eng_heading_centred(canvas, GROUP, 0, TITLE_X, 24, TITLE_W, font::HIGHLIGHT);
                    pen.eng_centred(canvas, GROUP, 1, TITLE_X, 50, TITLE_W, font::TEXT);
                } else if ctx.assets.is_original() {
                    canvas.fill_rect(185, 14, 272, 220, 129);
                    canvas.fill_rect(185, 14, 272, 1, 12);
                    canvas.fill_rect(185, 233, 272, 1, 12);
                    pen.eng_heading_centred(canvas, GROUP, 0, TITLE_X, 29, TITLE_W, font::TEXT);
                    pen.eng_centred(canvas, GROUP, 1, TITLE_X, 61, TITLE_W, 14);
                } else {
                    pen.window_from(canvas, BOX_SHEET, 0xA0, 10, 0x14, 0xF);
                    head.eng_heading_centred(canvas, GROUP, 0, TITLE_X, TITLE_Y, TITLE_W, font::TEXT);
                    pen.eng_centred(canvas, GROUP, 1, TITLE_X, SUBTITLE_Y, TITLE_W, font::TEXT);
                }
                for (i, s) in TITLE_ITEMS.iter().enumerate() {
                    if native {
                        self.draw_gateway_item(canvas, pen, i, item_rect(i), *s);
                    } else {
                        self.draw_item(canvas, pen, i, item_rect(i), ctx.assets.is_original(), *s);
                    }
                }
                missing_fonts_banner(ctx, canvas);
                crate::build_id::draw(canvas, pen);
                // **Ours too, and a deliberate divergence: `FUN_0041EA14`
                // draws no clock.** A player asked for the time in MST on this
                // screen. Bottom-right, opposite the build stamp, below
                // everything the original's page-1 painter reaches (its window
                // ends at y 250). Do not "fix" it toward the binary and do not
                // count it as a reproduction — `crate::wallclock` carries the
                // reading of `FUN_0041EA14` that says there is nothing there.
                if let Some(now) = ctx.assets.wall_clock {
                    crate::wallclock::draw(canvas, pen, now);
                }
            }
            SetupPage::Options => {
                if native {
                    crate::original::draw_menu_frame(canvas, 0xB0, 10, 0x120, 0x120);
                } else {
                    pen.window_from(canvas, BOX_SHEET, 0xB0, 10, 0x12, 0x12);
                }
                head.eng_heading_centred(canvas, GROUP, 5, 0xB0, 0x2D, 0x120, font::TEXT);
                for (i, s) in OPTION_ITEMS.iter().enumerate() {
                    if native {
                        self.draw_gateway_item(canvas, pen, i, item_rect(i), *s);
                    } else {
                        self.draw_item(canvas, pen, i, item_rect(i), ctx.assets.is_original(), *s);
                    }
                }
            }
            SetupPage::Load => {
                if native {
                    crate::original::draw_menu_frame(canvas, 0x60, 10, 0x1C0, 0x150);
                    crate::original::ui_chrome::panel(
                        canvas,
                        0x70,
                        0x42,
                        400,
                        0x100,
                        crate::original::ui_chrome::Surface::Stone,
                        crate::original::ui_chrome::Border::Bevel,
                    );
                    for r in LOAD_OUTLINES {
                        crate::original::ui_chrome::panel(
                            canvas,
                            r.x,
                            r.y,
                            r.w,
                            r.h,
                            crate::original::ui_chrome::Surface::DarkOak,
                            crate::original::ui_chrome::Border::Gold,
                        );
                    }
                } else {
                    pen.window_from(canvas, BOX_SHEET, 0x60, 10, 0x1C, 0x15);
                    shell::button_recess(canvas, 0x70, 0x42, 400, 0x100);
                    for r in LOAD_OUTLINES {
                        outline_rect(canvas, r, font::TEXT);
                    }
                }
                head.eng_heading_centred(canvas, GROUP_FILE, 5, 0x60, 0x22, 0x1C0, font::TEXT);
            }
            SetupPage::Shield => {
                if native {
                    crate::original::draw_menu_frame(canvas, 76, 10, 488, 250);
                    crate::original::ui_chrome::rule(canvas, 96, 110, 448, 1, [196, 158, 92, 200]);
                } else {
                    pen.window_from(canvas, BOX_SHEET, 0x50, 10, 0x1E, 0x10);
                }
                head.eng_heading_centred(canvas, GROUP, 10, 0x50, 0x23, 0x1E0, font::HIGHLIGHT);
                self.paint_shields(canvas, pen, native);
                for (i, (x, y, s)) in SHIELD_BUTTONS.iter().enumerate() {
                    let rect = Rect::new(*x, *y, ITEM_W, ITEM_H);
                    if native {
                        self.draw_gateway_item(canvas, pen, i + 5, rect, *s);
                    } else {
                        self.draw_item(canvas, pen, i + 5, rect, ctx.assets.is_original(), *s);
                    }
                }
            }
            SetupPage::Campaign | SetupPage::GameType => {
                if native {
                    crate::original::draw_menu_frame(canvas, 0x40, 0x32, 0x200, 0x80);
                } else {
                    pen.window_from(canvas, BOX_SHEET, 0x40, 0x32, 0x20, 8);
                }
                head.eng_heading_centred(canvas, GROUP_EXPANSION, 0, 0x40, 0x50, 0x200, font::HIGHLIGHT);
                let items: [usize; 2] =
                    if page == SetupPage::Campaign { [4, 5] } else { [1, 2] };
                for i in 0..2 {
                    let selected = i == self.selected;
                    if native {
                        crate::original::ui_chrome::card(
                            canvas,
                            PAIR_X[i],
                            PAIR_Y,
                            PAIR_W,
                            ITEM_H,
                            if selected {
                                crate::original::ui_chrome::Surface::Gold
                            } else {
                                crate::original::ui_chrome::Surface::DarkOak
                            },
                            selected,
                            None,
                        );
                    } else {
                        shell::button_recess(canvas, PAIR_X[i], PAIR_Y, PAIR_W, ITEM_H);
                    }
                    let ink = if native && selected { 128 } else { self.colour(i) };
                    pen.eng_centred(
                        canvas,
                        GROUP_EXPANSION,
                        items[i],
                        PAIR_TEXT_X[i],
                        PAIR_Y + 6,
                        PAIR_TEXT_W,
                        ink,
                    );
                }
                if native && page == SetupPage::Campaign && canvas.has_detail() {
                    let is_second = self.selected == 1;
                    let track = if is_second {
                        crate::victory::Track::Second
                    } else {
                        crate::victory::Track::First
                    };
                    let start = track.first_map();
                    let maps = &track.table()[start..];
                    let first_slot = maps[0].scenario;

                    crate::original::ui_chrome::shadow(canvas, 64, 198, 512, 232);
                    crate::original::ui_chrome::panel(
                        canvas,
                        64,
                        198,
                        512,
                        232,
                        crate::original::ui_chrome::Surface::DarkOak,
                        crate::original::ui_chrome::Border::RivetedGold,
                    );

                    // Live cartographic minimap preview of the track's opening map
                    if let Some(m) = ctx.assets.minimap(first_slot) {
                        crate::original::ui_chrome::campaign_minimap(
                            canvas,
                            &m,
                            (84, 224),
                            0,
                            |c| {
                                if c == 0 {
                                    crate::original::ui_chrome::realm_minimap_rgb(0)
                                } else {
                                    const REGION_COLS: [[u8; 3]; 5] = [
                                        [146, 168, 108],
                                        [172, 152, 98],
                                        [134, 156, 128],
                                        [166, 138, 106],
                                        [128, 148, 112],
                                    ];
                                    REGION_COLS[c as usize % REGION_COLS.len()]
                                }
                            },
                        );
                    }
                    let first_name = pen.assets.text(GROUP_MAPS, first_slot).to_string();
                    pen.body_centred(canvas, 84, 360, 128, &format!("Starts: {first_name}"), font::HIGHLIGHT);

                    let track_title = if is_second {
                        "World Conquest Campaign (6 Maps)"
                    } else {
                        "Classic Conquest Campaign (8 Maps)"
                    };
                    pen.heading(canvas, 232, 212, track_title, font::HIGHLIGHT);
                    crate::original::ui_chrome::rule(canvas, 232, 238, 326, 1, [196, 158, 92, 180]);

                    for (idx, cm) in maps.iter().enumerate() {
                        let col = idx / 4;
                        let row = idx % 4;
                        let mx = 236 + col as i32 * 160;
                        let my = 248 + row as i32 * 24;
                        let mname = pen.assets.text(GROUP_MAPS, cm.scenario).to_string();
                        pen.body(canvas, mx, my, &format!("{}. {}", idx + 1, mname), font::TEXT);
                    }

                    crate::original::ui_chrome::rule(canvas, 232, 356, 326, 1, [168, 134, 78, 150]);
                    let browse_sel = self.selected == 2;
                    crate::original::ui_chrome::card(
                        canvas,
                        232,
                        376,
                        326,
                        34,
                        if browse_sel {
                            crate::original::ui_chrome::Surface::Gold
                        } else {
                            crate::original::ui_chrome::Surface::Bronze
                        },
                        browse_sel,
                        None,
                    );
                    pen.body_centred(
                        canvas,
                        232,
                        386,
                        326,
                        "Additional Maps",
                        if browse_sel { 128 } else { font::HIGHLIGHT },
                    );
                }
            }
            SetupPage::NoCd => {
                pen.window_from(canvas, BOX_SHEET, 0x50, 10, 0x1E, 0x13);
                head.eng_heading_centred(canvas, GROUP, 0x10, 0x50, 0x24, 0x1E0, font::TEXT);
                let a = pen.assets;
                for (i, y) in [(0x11usize, 0x48), (0x12, 0x78)] {
                    let t = a.text(GROUP, i).to_string();
                    pen.body_wrapped(canvas, 0x80, y, 0x180, &t, font::TEXT);
                }
                pen.eng(canvas, GROUP, 0x30, 0x80, 0xDC, 1);
                let t = a.text(GROUP, 0x31).to_string();
                pen.body_wrapped(canvas, 0x80, 0xF0, 0x180, &t, font::TEXT);
            }
            SetupPage::Custom | SetupPage::CustomMulti | SetupPage::Dropdown => {
                self.paint_custom(ctx, canvas, pen, page)
            }
            SetupPage::Skirmish | SetupPage::SkirmishMulti | SetupPage::SkirmishFile => {
                self.paint_skirmish(ctx, canvas, pen, head, page)
            }
        }
    }

    /// `FUN_0041F1DD` and `FUN_0041F321`: the name field and the five shields.
    ///
    /// **[V]** and worth writing down, because the obvious reading is wrong.
    ///
    /// The painter blits from `DAT_004EABEC` — the general scratch buffer,
    /// which on this page holds **`panels2.pl8`** — and *not* from
    /// `g_miscCtySheet`. `Misc_sel.pl8` has seventeen frames; the indices here
    /// run to 215, and `Panels2.pl8` has 216. The file settles it: frames
    /// 205 … 214 are five pairs of roughly 60 × 65 shields, one pair per realm
    /// colour, 204 is a 224 × 32 plate the size of a name field, and 215 is a
    /// 54 × 27 plaque. Nothing else in either file is that shape.
    fn paint_shields(&self, canvas: &mut Canvas, pen: &Pen, native: bool) {
        // `FUN_0041F321` is five statements and every one of them is here:
        //
        // ```c
        // g_caretPlaced = 0; g_caretX = 0; g_drawIndex = 0;
        // g_editDrawing = 1; g_penAdvance = 0;
        // Pl8_DrawFrameHere(panels2, 0xCC, 0xD0, 0x48);      /* the plate      */
        // Ui_DrawText(&g_options, 0xD6, 0x50, &g_fontBody, 0x3F);
        // if (!g_caretPlaced) { g_caretX = g_penAdvance; g_caretPlaced = 1; }
        // g_caretX += 0xD6;  g_caretY = 0x52;
        // Edit_DrawCaret(0x5AF8F0, 0x3F);                    /* the caret      */
        // ```
        let sheet = if native { None } else { pen.assets.sheet(BOX_SHEET) };
        if native {
            let plate = Rect::new(NAME_PLATE_X, NAME_PLATE_Y, 0xE0, 0x20);
            if canvas.has_detail() {
                crate::original::ui_chrome::panel(
                    canvas,
                    plate.x,
                    plate.y,
                    plate.w,
                    plate.h,
                    crate::original::ui_chrome::Surface::DarkOak,
                    crate::original::ui_chrome::Border::Gold,
                );
            } else {
                canvas.fill_rect(plate.x, plate.y, plate.w, plate.h, 9);
                outline_rect(canvas, plate, 0x24);
            }
            pen.body(canvas, 171, NAME_Y, "Name", font::TEXT);
        } else {
            match sheet.and_then(|s| s.frame(0xCC)) {
                Some(f) => canvas.blit(&f, NAME_PLATE_X, NAME_PLATE_Y),
                None => shell::button_recess(canvas, NAME_PLATE_X, NAME_PLATE_Y, 0xE0, 0x20),
            }
        }
        pen.body(canvas, NAME_X, NAME_Y, &self.name.text(), font::TEXT);
        let ink = if native {
            0xFF
        } else if pen.assets.body.is_some() {
            font::TEXT
        } else {
            pen.ink.text
        };
        self.name.draw_caret(canvas, NAME_X, NAME_Y, ink, &text::FontMetrics::of(pen.assets));
        if native {
            for i in 0..5 {
                let x = SHIELD_X + i as i32 * SHIELD_STEP;
                let selected = i == self.shield;
                crate::original::draw_shield(canvas, x, SHIELD_Y, i, selected);
            }
            return;
        }
        let Some(sheet) = sheet else { return };
        for i in 1..6usize {
            let x = SHIELD_X + (i as i32 - 1) * SHIELD_STEP;
            if i - 1 == self.shield {
                if let Some(f) = sheet.frame(0xD7) {
                    canvas.blit(&f, x + 4, 0x70);
                }
            }
            if let Some(f) = sheet.frame(i * 2 + 0xCB) {
                canvas.blit(&f, x, 0x8C);
            }
        }
    }

    fn paint_custom(&self, ctx: &Ctx, canvas: &mut Canvas, pen: &Pen, page: SetupPage) {
        let a = pen.assets;
        if a.original && canvas.has_detail() && page == SetupPage::Custom {
            // Redesigned native campaign/additional-maps setup header:
            // - No useless castle background image or title banner
            // - Enlarged 192x192 cartographic minimap on the center-left (x=158, y=12)
            // - Larger 8-row map browser window on the right (x=362, y=12, w=266, h=174)
            // - Only two larger primary buttons: "Begin" and "Defaults" (y=192, h=38)
            if let Some(m) = ctx.assets.minimap(self.map) {
                crate::original::ui_chrome::campaign_minimap_sized(
                    canvas,
                    &m,
                    (158, 12),
                    192,
                    0,
                    |c| {
                        if c == 0 {
                            crate::original::ui_chrome::realm_minimap_rgb(0)
                        } else {
                            const REGION_COLS: [[u8; 3]; 5] = [
                                [148, 170, 108],
                                [176, 154, 98],
                                [132, 158, 130],
                                [168, 138, 106],
                                [128, 148, 114],
                            ];
                            REGION_COLS[c as usize % REGION_COLS.len()]
                        }
                    },
                );
            }
            crate::original::ui_chrome::panel(
                canvas,
                158,
                210,
                192,
                22,
                crate::original::ui_chrome::Surface::DarkOak,
                crate::original::ui_chrome::Border::Gold,
            );
            let cur_map_name = a.text(GROUP_MAPS, self.map).to_string();
            pen.body_centred(canvas, 160, 214, 188, &cur_map_name, font::HIGHLIGHT);

            // Larger Map List Panel (8 visible rows!)
            let slots = self.listed_map_slots(ctx);
            let visible_rows = 8usize;
            crate::original::ui_chrome::panel(
                canvas,
                362,
                12,
                266,
                174,
                crate::original::ui_chrome::Surface::DarkOak,
                crate::original::ui_chrome::Border::RivetedGold,
            );
            let header = if self.campaign {
                match self.track {
                    crate::victory::Track::First => "Classic Campaign",
                    crate::victory::Track::Second => "World Campaign",
                }
            } else {
                "Additional Maps"
            };
            pen.body(canvas, 370, 16, header, font::HIGHLIGHT);
            let cur = (self.map_top + self.map_row + 1).min(slots.len());
            pen.body_centred(
                canvas,
                548,
                16,
                74,
                &format!("{cur} / {}", slots.len()),
                font::TEXT,
            );
            crate::original::ui_chrome::rule(canvas, 368, 33, 254, 1, [196, 158, 92, 175]);

            for row in 0..visible_rows {
                let y = 36 + row as i32 * 18;
                let Some(&slot) = slots.get(self.map_top + row) else {
                    continue;
                };
                let chosen = row == self.map_row;
                crate::original::ui_chrome::panel(
                    canvas,
                    368,
                    y,
                    232,
                    17,
                    if chosen {
                        crate::original::ui_chrome::Surface::Bronze
                    } else {
                        crate::original::ui_chrome::Surface::DarkOak
                    },
                    if chosen {
                        crate::original::ui_chrome::Border::Gold
                    } else {
                        crate::original::ui_chrome::Border::None
                    },
                );
                let name = a.text(GROUP_MAPS, slot).to_string();
                let label = if self.campaign {
                    format!("{}. {name}", self.map_top + row + 1)
                } else {
                    name
                };
                pen.body(
                    canvas,
                    374,
                    y + 1,
                    &label,
                    if chosen { font::HIGHLIGHT } else { font::TEXT },
                );
            }

            // Crisp right-side scroll arrows & thumb for the 8-row list
            let total = slots.len() as i32;
            let top = self.map_top as i32;
            let can_up = top > 0;
            let can_dn = top < (total - visible_rows as i32).max(0);
            for (y, enabled, glyph) in [(36, can_up, "^"), (160, can_dn, "v")] {
                crate::original::ui_chrome::panel(
                    canvas,
                    604,
                    y,
                    20,
                    20,
                    if enabled {
                        crate::original::ui_chrome::Surface::Bronze
                    } else {
                        crate::original::ui_chrome::Surface::DarkOak
                    },
                    if enabled {
                        crate::original::ui_chrome::Border::Gold
                    } else {
                        crate::original::ui_chrome::Border::Bevel
                    },
                );
                pen.body_centred(
                    canvas,
                    604,
                    y + 3,
                    20,
                    glyph,
                    if enabled { font::HIGHLIGHT } else { font::DISABLED },
                );
            }
            crate::original::ui_chrome::panel(
                canvas,
                604,
                58,
                20,
                100,
                crate::original::ui_chrome::Surface::DarkOak,
                crate::original::ui_chrome::Border::Bevel,
            );
            let track_h = 100i32;
            let thumb_h = if total <= visible_rows as i32 || total == 0 {
                track_h
            } else {
                (track_h * visible_rows as i32 / total).clamp(14, track_h)
            };
            let max_top = (total - visible_rows as i32).max(1);
            let thumb_y = 58 + ((track_h - thumb_h) * top / max_top).clamp(0, track_h - thumb_h);
            crate::original::ui_chrome::panel(
                canvas,
                605,
                thumb_y,
                18,
                thumb_h,
                crate::original::ui_chrome::Surface::Gold,
                crate::original::ui_chrome::Border::Bevel,
            );

            // Option grid (2-choice options alternate directly on click!)
            for (i, &(x, boxy, labely)) in OPTION_CELLS.iter().enumerate() {
                let label = a.text(GROUP_OPTIONS, i).to_string();
                pen.body_wrapped(canvas, x, labely, OPTION_LABEL_W, &label, font::TEXT);
                crate::original::ui_chrome::panel(
                    canvas,
                    x,
                    boxy,
                    OPTION_BOX_W,
                    OPTION_BOX_H,
                    crate::original::ui_chrome::Surface::Bronze,
                    crate::original::ui_chrome::Border::Gold,
                );
                let value = a.text(GROUP_VALUES, self.option_value(i)).to_string();
                pen.body_centred(canvas, x + 1, boxy + 16, 0x60, &value, font::HIGHLIGHT);
            }

            // ONLY two large primary buttons: "Begin" (hotspot idx 22) and "Defaults" (hotspot idx 23)
            let begin_idx = 12 + 2 + visible_rows;
            let defaults_idx = begin_idx + 1;
            for (idx, rect, label, primary) in [
                (begin_idx, Rect::new(362, 192, 146, 38), "Begin", true),
                (defaults_idx, Rect::new(516, 192, 112, 38), "Defaults", false),
            ] {
                let lit = self.selected == idx;
                crate::original::ui_chrome::card(
                    canvas,
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    if lit || primary {
                        crate::original::ui_chrome::Surface::Gold
                    } else {
                        crate::original::ui_chrome::Surface::Bronze
                    },
                    lit || primary,
                    None,
                );
                let ink = if lit || primary { 128 } else { font::HIGHLIGHT };
                pen.heading_centred(canvas, rect.x, rect.y + 8, rect.w, label, ink);
            }
        } else {
            if !(a.original && canvas.has_detail()) {
                if page == SetupPage::Custom {
                    if let Some(s) = a.sheet(ICON_SHEET) {
                        if let Some(f) = s.frame(0x0F) {
                            canvas.blit(&f, 0xA0, 0);
                        }
                    }
                }
                if let Some(s) = a.sheet(ICON_SHEET) {
                    if let Some(f) = s.frame(0x10) {
                        canvas.blit(&f, MAP_LIST_X, 9);
                    }
                }
            }
            if let Some(m) = ctx.assets.minimap(self.map) {
                let owner = |c: u8| ctx.game.kingdom.counties.get(c as usize).map_or(0, |c| c.owner);
                l2_view::chrome::draw_minimap_at(
                    canvas,
                    &m,
                    MAP_THUMB,
                    0,
                    &l2_view::chrome::MinimapTint::Owner(&owner),
                );
            }
            // ScenarioList_Draw 0x0041F98B: DAT_0050A460[DAT_0053E90C + n], lit on n == DAT_0057CACC. [V]
            let slots = ctx.assets.scenario_slots();
            for row in 0..MAP_LIST_ROWS {
                let slot = slots.get(self.map_top + row).copied().unwrap_or(0);
                let y = MAP_LIST_Y + row as i32 * MAP_LIST_ROW;
                let chosen = row == self.map_row;
                canvas.fill_rect(
                    MAP_LIST_X,
                    y,
                    MAP_LIST_W,
                    MAP_LIST_ROW,
                    if chosen { font::TEXT } else { font::DISABLED },
                );
                let name = a.text(GROUP_MAPS, slot).to_string();
                pen.body(
                    canvas,
                    MAP_LIST_TEXT_X,
                    y + 1,
                    &name,
                    if chosen { font::DISABLED } else { font::TEXT },
                );
            }
            self.paint_scrollbar(canvas, pen, a.original, slots.len() as i32);
            let chrome = pen.chrome;
            for (i, &(x, boxy, labely)) in OPTION_CELLS.iter().enumerate() {
                let label = a.text(GROUP_OPTIONS, i).to_string();
                pen.body_wrapped(canvas, x, labely, OPTION_LABEL_W, &label, font::TEXT);
                match chrome {
                    Some(c) => c.draw_box(canvas, x, boxy, 6, 3, 1),
                    None => shell::button_recess(canvas, x, boxy, OPTION_BOX_W, OPTION_BOX_H),
                }
                let value = a.text(GROUP_VALUES, self.option_value(i)).to_string();
                pen.body_centred(canvas, x + 1, boxy + 16, 0x60, &value, font::HIGHLIGHT);
            }
            let n = if page == SetupPage::Custom { 3 } else { 4 };
            for (i, (x, s)) in CUSTOM_BUTTONS.iter().take(n).enumerate() {
                let idx = 12 + MAP_LIST_ROWS + i;
                pen.eng_centred(
                    canvas,
                    GROUP,
                    *s,
                    *x,
                    CUSTOM_BUTTON_Y,
                    CUSTOM_BUTTON_W,
                    self.colour(idx),
                );
            }
        }
        // Populate the left noble-roster column in standalone mode with the player's
        // chosen heraldic shield, oil-painted portrait, and rival nobles!
        if a.original && canvas.has_detail() {
            let noble_count = (self.options.get(crate::setup::option::NOBLES) + 2)
                .clamp(2, 5)
                .min(self.player_starts.clamp(2, 5));
            let player_shield = self.shield % 5;
            let mut rival_shields = Vec::with_capacity(4);
            for s in 0..5 {
                if s != player_shield {
                    rival_shields.push(s);
                }
            }
            let rival_names = ["The Baron", "The Countess", "The Bishop", "The Knight"];
            for slot in 0..noble_count {
                let card_y = 8 + slot as i32 * 93;
                let is_player = slot == 0;
                crate::original::ui_chrome::panel(
                    canvas,
                    11,
                    card_y,
                    133,
                    87,
                    if is_player {
                        crate::original::ui_chrome::Surface::Bronze
                    } else {
                        crate::original::ui_chrome::Surface::Stone
                    },
                    if is_player {
                        crate::original::ui_chrome::Border::Gold
                    } else {
                        crate::original::ui_chrome::Border::Bevel
                    },
                );
                let sh = if is_player { player_shield } else { rival_shields[(slot - 1) % rival_shields.len()] };
                crate::original::ui_chrome::mini_shield(canvas, 17, card_y + 7, 50, 54, sh);
                crate::original::ui_chrome::lord_portrait(canvas, slot, 76, card_y + 7, 60, 54);
                let label = if is_player {
                    self.name()
                } else {
                    let from_eng = a.text(LORD_TITLE_GROUP, slot);
                    if from_eng.is_empty() {
                        rival_names[(slot - 1) % rival_names.len()].to_string()
                    } else {
                        from_eng.to_string()
                    }
                };
                pen.body_centred(
                    canvas,
                    13,
                    card_y + 66,
                    129,
                    &label,
                    if is_player { font::HIGHLIGHT } else { font::TEXT },
                );
            }
        }
        // This comment used to say page 8; `FUN_0041F6C7` — page 7's painter —
        // calls `FUN_0041FBCB` with no guard
        // The card is `misc_sel` frame `2 * shieldIndex - 2` at (10, 94n + 6),
        // the lord's portrait frame `lord + 9` (14 for a human) at (84, 94n +
        // 10), and the name centred in 160 pixels at y = 94n + 80 in the
        // realm's own palette byte. `Realms_AssignLords` runs *inside* the
        // painter, so the cards are the assignment as much as a picture of it.
        //
        // Not drawn: the front end has not assigned lords in this workspace and
        // a card built from `Realm::default()` would be five copies of one
        // face. The chat log (`FUN_0041FF75`) and the chat input line
        // (`FUN_00420147`) are **multiplayer only** — both open with
        // `if (g_multiplayer != 0)` — so on page 7 the original draws nothing
        // for them either, and that is four call sites correctly absent rather
        // than missing.
        self.paint_gaps(canvas, pen, ctx.game.prefs.debug_overlay);
    }

    /// **[V] with an empty list it is one full-length thumb**: `PctOf` returns
    /// 0 when the total is 0, so all three heights come out 0 and the
    /// correction hands the whole 44 to the middle segment.
    fn paint_scrollbar(&self, canvas: &mut Canvas, pen: &Pen, original: bool, total: i32) {
        // ScenarioList_Draw divides by DAT_00554018, FUN_0046A101's count. [V]
        let pct_of = |a: i32, b: i32| if b == 0 { 0 } else { a * 100 / b };
        let pct = |x: i32, p: i32| p * x / 100;
        let top = self.map_top as i32;
        let rows = MAP_LIST_ROWS as i32;
        let above = pct(SCROLLBAR_H, pct_of(top, total));
        let below = pct(SCROLLBAR_H, pct_of(total - top - rows, total));
        let thumb = SCROLLBAR_H - above - below;
        if original && canvas.has_detail() {
            // Crisp visible Up/Down scroll arrow buttons aligned over hits.rs (603, 140) & (603, 209)
            let can_up = top > 0;
            let can_dn = top < (total - rows).max(0);
            for (y, enabled, glyph) in [(140, can_up, "^"), (209, can_dn, "v")] {
                crate::original::ui_chrome::panel(
                    canvas,
                    603,
                    y,
                    21,
                    20,
                    if enabled {
                        crate::original::ui_chrome::Surface::Bronze
                    } else {
                        crate::original::ui_chrome::Surface::DarkOak
                    },
                    if enabled {
                        crate::original::ui_chrome::Border::Gold
                    } else {
                        crate::original::ui_chrome::Border::Bevel
                    },
                );
                pen.body_centred(
                    canvas,
                    603,
                    y + 3,
                    21,
                    glyph,
                    if enabled { font::HIGHLIGHT } else { font::DISABLED },
                );
            }
            crate::original::ui_chrome::panel(
                canvas,
                SCROLLBAR_X,
                SCROLLBAR_Y,
                SCROLLBAR_W,
                SCROLLBAR_H,
                crate::original::ui_chrome::Surface::DarkOak,
                crate::original::ui_chrome::Border::Bevel,
            );
            if thumb > 0 {
                let thumb_h = thumb.max(6).min(SCROLLBAR_H);
                let thumb_y = (SCROLLBAR_Y + above).min(SCROLLBAR_Y + SCROLLBAR_H - thumb_h);
                crate::original::ui_chrome::panel(
                    canvas,
                    SCROLLBAR_X + 1,
                    thumb_y,
                    SCROLLBAR_W - 2,
                    thumb_h,
                    crate::original::ui_chrome::Surface::Gold,
                    crate::original::ui_chrome::Border::Bevel,
                );
            }
            return;
        }
        for (y, h, colour) in [
            (SCROLLBAR_Y, above, font::DISABLED),
            (SCROLLBAR_Y + above, thumb, font::TEXT),
            (SCROLLBAR_Y + above + thumb, below, font::DISABLED),
        ] {
            if h != 0 {
                canvas.fill_rect(SCROLLBAR_X, y, SCROLLBAR_W, h, colour);
            }
        }
    }

    /// `docs/decisions.md` C21: a switch wired to nothing must not look
    /// finished. Two things go here — an option whose behaviour does not exist
    /// (*Exploration*), and the map, which the list can select and the world
    /// builder cannot yet build.
    fn paint_gaps(&self, canvas: &mut Canvas, pen: &Pen, debug: bool) {
        let mut y = 462;
        let mut say = |line: &str| {
            l2_view::text::draw(canvas, MAP_LIST_X - 180, y, line, font::HIGHLIGHT);
            y += 9;
        };
        for &i in self.unhonoured.iter().filter(|_| debug) {
            let label = pen.assets.text(GROUP_OPTIONS, i).to_string();
            say(&format!("NOT IMPLEMENTED: {}", label.to_uppercase()));
        }
        if let Some(why) = &self.failure {
            say(&format!("CANNOT START THIS MAP: {}", why.to_uppercase()));
        }
    }

    pub(super) fn paint_dropdown(&self, canvas: &mut Canvas, pen: &Pen, _ctx: &Ctx) {
        // `DAT_00553FB4` is the item count and the box is that plus the two
        // border cells — the painter and the hit test read the one number, so a
        // *Nobles* list shortened to the map cannot draw four rows and accept
        // three.
        let n = self.rows(self.open);
        let (x, y, _) = OPTION_LIST[self.open];
        let y = self.dropdown_y(y, n);
        pen.window(canvas, x, y, 6, n as i32 + 2, 1);
        for i in 0..n {
            let s = pen.assets.text(GROUP_VALUES, OPTION_BASE[self.open] + i).to_string();
            let colour = if i == self.selected { font::HIGHLIGHT } else { font::TEXT };
            pen.body_centred(canvas, x + 1, y + 16 + i as i32 * 16, 0x60, &s, colour);
        }
    }

    /// Pages 11, 12 and 13. The battlefield itself is `l2-sim`'s, and the
    /// skirmish editor's palette of tools is `L2.eng` group 41; neither is
    /// drawn here. What is drawn is the page's own furniture: the background,
    /// and the three captions at `y = 0x1B8` that `FUN_0042051C` and
    /// `FUN_00420630` put there.
    fn paint_skirmish(&self, ctx: &Ctx, canvas: &mut Canvas, pen: &Pen, head: &Pen, page: SetupPage) {
        let items: [usize; 3] = match page {
            SetupPage::SkirmishFile => [0x24, 0x25, 0x26],
            _ => [0x25, 0x26, 0x24],
        };
        let detail = pen.assets.original && canvas.has_detail();
        if detail && page == SetupPage::Skirmish {
            // Single unified Skirmish screen: clean two-button bar (Fight | Back).
            let buttons = [
                (463i32, 2usize, true),
                (550i32, 0usize, false),
            ];
            for (x, idx, is_fight) in buttons {
                let selected = idx == self.selected;
                let (surface, border, ink) = if is_fight {
                    (
                        if selected {
                            crate::original::ui_chrome::Surface::Gold
                        } else {
                            crate::original::ui_chrome::Surface::Bronze
                        },
                        crate::original::ui_chrome::Border::RivetedGold,
                        if selected { 128 } else { font::HIGHLIGHT },
                    )
                } else {
                    (
                        if selected {
                            crate::original::ui_chrome::Surface::Bronze
                        } else {
                            crate::original::ui_chrome::Surface::DarkOak
                        },
                        crate::original::ui_chrome::Border::Gold,
                        if selected { font::HIGHLIGHT } else { font::TEXT },
                    )
                };
                crate::original::ui_chrome::panel(canvas, x, 422, 80, 40, surface, border);
                pen.eng_centred(canvas, GROUP, items[idx], x, 435, 80, ink);
            }
        } else {
            for (i, x) in [0x241, 0x207, 0x1CD].iter().enumerate() {
                if detail {
                    crate::original::ui_chrome::panel(
                        canvas,
                        *x,
                        422,
                        56,
                        40,
                        crate::original::ui_chrome::Surface::DarkOak,
                        crate::original::ui_chrome::Border::Gold,
                    );
                    pen.eng_centred(canvas, GROUP, items[i], *x, 435, 56, self.colour(i));
                } else {
                    pen.eng_centred(canvas, GROUP, items[i], *x, 0x1B8, 0x38, self.colour(i));
                }
            }
        }
        if page == SetupPage::Skirmish {
            self.paint_skirmish_page(ctx, canvas, pen);
        }
        if page == SetupPage::SkirmishFile {
            // `FUN_0042150B` opens `Ui_DrawBox(0x60, 100, 0x1C, 0x12)` — border
            // set **0**, the only window on any of these pages that is not set
            // 1 — over the skirmish page, and draws group 40's file captions
            // into it. The rest is `FUN_00414E06(999)`: a parchment plate, the
            // same outline again, and up to ten `.skr` names at (128, 176 + 16n).
            pen.window(canvas, 0x60, 100, 0x1C, 0x12, 0);
            head.eng_heading_centred(canvas, GROUP_FILE, 6, 0x60, 0x84, 0x1C0, font::TEXT);
            outline_rect(canvas, SKIRMISH_FILE_LIST, font::TEXT);
            pen.eng_centred(canvas, GROUP_FILE, 8, 0x60, 0x164, 0x1C0, font::TEXT);
            // `FUN_00414E06`'s own two, in its order: the parchment first and
            // **the same outline again** over it. The plate is 336 x 176 and
            // the outline 352 x 165, so the plate overhangs the bottom edge and
            // the second draw puts it back — the original's overdraw, kept.
            pen.box_interior(canvas, 0x7E, 0xAE, 0x15, 0xB);
            outline_rect(canvas, SKIRMISH_FILE_LIST, font::TEXT);
            // `FUN_00414E06`'s ten rows, `g_fileListTop` first, at
            // `(0x80, 0xB0 + 16n)` — and page 13 passes **999** as the
            // selected index (`00420000.c:513`), so the `0x3F` bar and the
            // `0x66` text of its `local_8 == param_1` arm never draw here.
            for row in 0..SKIRMISH_FILE_ROWS {
                let Some(name) = self.skirmish_files.get(self.skirmish_file_top + row) else {
                    break;
                };
                pen.body(canvas, 0x80, 0xB0 + row as i32 * 0x10, name, font::TEXT);
            }
            pen.ok_button(canvas, SKIRMISH_FILE_OK.0, SKIRMISH_FILE_OK.1, 0);
            self.paint_skirmish_file_arrows(canvas, pen);
        }
    }
}


