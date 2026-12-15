#![allow(unused_imports)]
use super::*;
use super::types::*;
use l2_view::Canvas;
use l2_kingdom::realm::Realm;
use l2_kingdom::tables::SCORE_INPUT_CASTLES;
use crate::input::{Event, Key, Rect};
use crate::screen::{Ctx, Screen, ScreenId, Transition};
use crate::shell::{font, Pen};

pub struct NoblesScreen;

impl NoblesScreen {
    pub fn new() -> NoblesScreen {
        NoblesScreen
    }
}

impl Default for NoblesScreen {
    fn default() -> NoblesScreen {
        NoblesScreen::new()
    }
}

impl Screen for NoblesScreen {
    fn id(&self) -> ScreenId {
        ScreenId::Nobles
    }

    fn title(&self, _ctx: &Ctx) -> String {
        "The standings — screen 0x20".into()
    }

    fn palette(&self) -> Option<&'static str> {
        Some(PALETTE)
    }

    fn is_overlay(&self) -> bool {
        false
    }

    fn handle(&mut self, event: Event, ctx: &mut Ctx) -> Transition {
        match event {
            // arm: 0x0042FF10/minimap-under-the-standings left-press
            Event::Click { x, y } if l2_view::chrome::minimap_hit_area().contains(x, y) => {
                Transition::Pass
            }
            // **The seven tabs** — `Hotspot_Test(0, 0, &g_nobleTabs, 7)`, all
            // kind 1, all `FUN_0043524E`, which is
            // `g_nobleCategory = g_uiHotspotId; g_redrawRequest = 2;
            // FUN_004B3994(g_uiHotspotId);`.
            //
            // arm: 0x0043524E/standings-category left-press
            Event::Click { x, y } if TABS.iter().any(|t| t.contains(x, y)) => {
                let hit = TABS.iter().position(|t| t.contains(x, y)).unwrap_or(0);
                ctx.game.nobles_category = hit as u8;
                ctx.game.nobles_spoken = ctx.game.nobles_spoken.wrapping_add(1);
                Transition::Stay
            }
            // `Ui_OkButtonClicked()` (`0x0040E7E4`) — a left release in the
            // 24 x 24 corner box — then `g_screenId = 0`: **the map**, not the
            // court the button was pressed on, so the court goes with it.
            //
            // `docs/decisions.md` C190's `Goto` is that destination.
            //
            // arm: 0x0042FF10/standings-ok left-release
            Event::Click { x, y } if OK.contains(x, y) => {
                Transition::Goto(ScreenId::Campaign)
            }
            // arm: 0x0042FF10/standings-right right-release
            Event::RightClick { .. } => Transition::Goto(ScreenId::Campaign),
            Event::KeyDown(Key::Escape) if ctx.assets.has_native_art() => Transition::Pop,
            _ => Transition::Stay,
        }
    }

    fn draw(&mut self, ctx: &Ctx, canvas: &mut Canvas) {
        let a = &ctx.assets.shell;
        let ink = &ctx.assets.ink;
        let pen = Pen {
            assets: a,
            ink,
            chrome: ctx.assets.chrome.as_ref(),
            shadow: Some(font::SHADOW),
            caps: None,
        };
        if !crate::shell::background(canvas, a, BACKGROUND) {
            canvas.clear(ink.background);
        }

        let category = (ctx.game.nobles_category as usize).min(CATEGORIES - 1);
        let s = rank(&ctx.game.kingdom.realms, category, ctx.game.kingdom.year);

        for (slot, &realm) in COLUMN_REALM.iter().enumerate() {
            let Some(r) = ctx.game.kingdom.realms.get(realm as usize) else { continue };
            // Screen_GreatestNoble 0x0041593B: `if (g_realms[iVar1].strength != 0)` [V].
            if r.strength == 0 {
                continue;
            }
            let x = COLUMN_X[slot];
            let top = (100 - s.pct[realm as usize]) * PIXELS_PER_PERCENT;
            let frame = (r.shield_index as usize).wrapping_sub(1);
            if a.original && canvas.has_detail() {
                let y0 = top + FLAG_TOP + 46;
                let ph = (POLE_BOTTOM - y0 + 1).max(1);
                crate::original::ui_chrome::rule(canvas, x + 26, y0, 4, ph, [196, 158, 86, 255]);
                crate::original::ui_chrome::rule(canvas, x + 27, y0, 1, ph, [242, 214, 146, 255]);
                crate::original::ui_chrome::mini_shield(canvas, x + 4, top + FLAG_TOP, 48, 52, frame);
                // Show lord name and exact metric value clearly beneath each column
                let name = super::super::message::lord_name(ctx, realm);
                let val = value(r, category, ctx.game.kingdom.year);
                let stat = match category {
                    CROWNS => format!("{val}g"),
                    HAPPINESS => format!("{val}%"),
                    GREATEST_NOBLE if ctx.game.kingdom.year < GREATEST_NOBLE_YEAR => "-".into(),
                    _ => format!("{val}"),
                };
                pen.body_centred(canvas, x - 28, 358, 112, &name, font::TEXT);
                pen.body_centred(canvas, x - 20, 374, 96, &stat, font::TEXT);
            } else {
                if let Some(f) = a.sheet(FLAGS).and_then(|sheet| sheet.frame(frame)) {
                    canvas.blit(&f, x, top + FLAG_TOP);
                }
                for (dx, hue) in POLE {
                    let y0 = top + POLE_TOP;
                    canvas.fill_rect(x + dx, y0, 1, POLE_BOTTOM - y0 + 1, hue);
                }
            }
        }

        if a.original && canvas.has_detail() {
            const TAB_LABELS: [&str; CATEGORIES] =
                ["Land", "Keep", "Army", "Gold", "Mood", "Pop", "Rank"];
            for (i, tab) in TABS.iter().enumerate() {
                pen.body_centred(canvas, tab.x - 2, tab.y - 16, tab.w + 4, TAB_LABELS[i], font::TEXT);
            }
            let tab = TABS[category];
            crate::original::ui_chrome::frame(canvas, tab.x - 1, tab.y - 1, tab.w + 2, tab.h + 2, true);
        } else if let Some(f) = a.sheet(FLAGS).and_then(|sheet| sheet.frame(MARKER_FRAME)) {
            canvas.blit(&f, TAB_X[category], MARKER_Y);
        }

        let x = pen.eng(canvas, GROUP, category, LINE_AT.0, LINE_AT.1, font::TEXT);
        if s.decided() {
            let name = super::super::message::lord_name(ctx, s.leader);
            pen.body(canvas, x + NAME_DX, LINE_AT.1, &name, font::TEXT);
        } else {
            pen.eng(canvas, GROUP, UNDECIDED, x + NAME_DX, LINE_AT.1, font::TEXT);
        }

        pen.ok_button(canvas, OK.x, OK.y, OK_MODE);
    }
}

