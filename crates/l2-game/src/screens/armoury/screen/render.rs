#![allow(unused_imports)]
use super::*;
use super::armoury::*;
use super::rack::*;
use super::*;
use super::walker::*;
use super::tests::*;
use l2_kingdom::levy::{self, LevyRefusal};
use l2_kingdom::tables::WEAPON_TYPE_COUNT;
use l2_kingdom::unit::TroopType;
use l2_view::{text, Canvas};
use crate::input::{Event, Key, Rect};
use crate::screen::{Ctx, Screen, ScreenId, Transition};
use crate::shell::{self, font, Pen};
use crate::widget;


pub fn page(ctx: &Ctx, canvas: &mut Canvas, buttons: bool) {
    let a = &ctx.assets.shell;
    let ink = &ctx.assets.ink;
    let pen = Pen {
        assets: a,
        ink,
        chrome: ctx.assets.chrome.as_ref(),
        shadow: Some(font::SHADOW),
        caps: None,
    };

    if !shell::background(canvas, a, "Armoury.pl8") {
        canvas.clear(ink.background);
    }

    let realm = ctx.game.kingdom.realms.get(ctx.game.player as usize);
    let sheet = realm.map(|r| items_sheet(r.shield_index)).unwrap_or(ITEM_SHEETS[1]);

    // `FUN_00418426`: the walls. In standalone Barracks mode (`buttons == true`, i.e. not covered
    // by the RaiseArmy levy slider modal), draw clean clickable on-screen weapon stations along
    // the left & right walls showing exact unique icons and available stock.
    let basket = &ctx.game.levy.basket;
    if a.original && canvas.has_detail() {
        if buttons {
            for st in &STANDALONE_BARRACKS_STATIONS {
                let slot_state = basket.slots[st.troop as usize];
                let avail = slot_state.available;
                let chosen = slot_state.chosen;
                let has_stock = avail > 0;
                let r = st.rect;
                crate::original::ui_chrome::shadow(canvas, r.x, r.y, r.w, r.h);
                crate::original::ui_chrome::panel(
                    canvas,
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    if chosen > 0 {
                        crate::original::ui_chrome::Surface::Bronze
                    } else if has_stock {
                        crate::original::ui_chrome::Surface::Oak
                    } else {
                        crate::original::ui_chrome::Surface::DarkOak
                    },
                    if chosen > 0 {
                        crate::original::ui_chrome::Border::Gold
                    } else {
                        crate::original::ui_chrome::Border::Bevel
                    },
                );
                crate::original::ui_chrome::icon_badge(canvas, r.x + 6, r.y + 6, 44, 44, st.icon);
                if !has_stock {
                    crate::original::ui_chrome::rule(canvas, r.x + 6, r.y + 6, 44, 44, [18, 14, 10, 145]);
                }
                pen.body(
                    canvas,
                    r.x + 56,
                    r.y + 8,
                    st.label,
                    if has_stock { font::TEXT } else { font::DISABLED },
                );
                let sub = if !has_stock {
                    "No arms".to_string()
                } else if chosen > 0 {
                    format!("{chosen} / {avail}")
                } else {
                    format!("{avail} ready")
                };
                pen.body(
                    canvas,
                    r.x + 56,
                    r.y + 29,
                    &sub,
                    if chosen > 0 {
                        font::HIGHLIGHT
                    } else if has_stock {
                        font::TEXT
                    } else {
                        font::DISABLED
                    },
                );
            }
        }
    } else if let Some(sheet) = a.sheet(sheet) {
        for (slot, &(frame, x, y)) in WALL.iter().enumerate() {
            if realm.is_some_and(|r| r.weapons[slot] > 0) {
                if let Some(f) = sheet.frame(frame) {
                    canvas.blit(&f, x, y);
                }
            }
        }
    }

    // `FUN_004181EB`: the racks. Slot 0 is unconditional, 1..=6 need stock in
    // the armoury or a band of that type on offer, and slot 7 is never reached.
    let band = ctx.game.kingdom.counties.get(ctx.game.levy.county as usize).map_or(0, |c| {
        if ctx.game.levy.hire {
            c.mercenary_offer
        } else {
            0
        }
    });
    let (band_troop, band_men) = if band == 0 {
        (usize::MAX, 0)
    } else {
        let rules = &l2_kingdom::mercenary::ROSTER[band as usize];
        (rules.troop.index(), rules.men)
    };

    const SHORT_TROOP: [&str; 7] = [
        "Peasants", "Xbows", "Maces", "Swords", "Pikes", "Bows", "Knights",
    ];
    for (slot, &(frame, sx, sy, nx, ny)) in RACKS.iter().enumerate().take(RACKS_DRAWN) {
        let extra = if slot == band_troop { band_men } else { 0 };
        let avail = basket.slots[slot].available;
        if !(a.original && canvas.has_detail()) && slot > 0 && avail <= 0 && extra == 0 {
            continue;
        }
        if a.original && canvas.has_detail() {
            // Exact troop rack emblems: Peasants(9), Crossbow(17), Mace(16), Sword(18), Pike(14), Bow(15), Knights/Armour(19)
            let rack_icons = [9, 17, 16, 18, 14, 15, 19];
            let active = slot == 0 || avail > 0 || extra > 0;
            let chosen_n = basket.slots[slot].chosen + extra;
            crate::original::ui_chrome::panel(
                canvas,
                sx,
                sy,
                70,
                78,
                if chosen_n > 0 && slot > 0 {
                    crate::original::ui_chrome::Surface::Bronze
                } else if active {
                    crate::original::ui_chrome::Surface::Oak
                } else {
                    crate::original::ui_chrome::Surface::DarkOak
                },
                if chosen_n > 0 && slot > 0 {
                    crate::original::ui_chrome::Border::Gold
                } else {
                    crate::original::ui_chrome::Border::Bevel
                },
            );
            crate::original::ui_chrome::icon_badge(canvas, sx + 17, sy + 4, 36, 36, rack_icons[slot % 7]);
            if !active {
                crate::original::ui_chrome::rule(canvas, sx + 17, sy + 4, 36, 36, [18, 14, 10, 155]);
            }
            pen.body_centred(
                canvas,
                sx + 2,
                sy + 42,
                66,
                SHORT_TROOP[slot],
                if active { font::TEXT } else { font::DISABLED },
            );
            pen.body_centred(
                canvas,
                sx + 2,
                sy + 58,
                66,
                &format!("{chosen_n}"),
                if chosen_n > 0 { font::HIGHLIGHT } else { font::DISABLED },
            );
            continue;
        } else if let Some(f) = a.sheet(sheet).and_then(|s| s.frame(frame)) {
            canvas.blit(&f, sx, sy);
        } else {
            let name = TroopType::from_index(slot).map_or("", |t| t.name());
            text::draw(canvas, sx, sy + 40, &name.to_uppercase(), ink.dim);
        }
        // `Armoury_DrawRacks`: `Ui_DrawNumber(v, '@', &DAT_004D403C, x, y,
        // &g_fontBody, 0x3F)` (and `&DAT_004D4040` on the other arm) — both
        // suffixes a NUL, read out of the image. **[V]**
        let v = basket.slots[slot].chosen + extra;
        pen.number_in(shell::Face::Body, canvas, nx, ny, v, '@', "", font::TEXT);
    }

    for (i, &index) in [CREATE, CHANGE, CANCEL].iter().enumerate() {
        let colour = if buttons { font::TEXT } else { ink.dim };
        pen.eng_centred(canvas, GROUP, index, LABEL_X, LABEL_Y[i], LABEL_W, colour);
    }
}

/// ```c
/// 0x0A:  Armoury_RestoreWalkerStrip(); Armoury_DrawTorches(); Armoury_DrawWalker();
/// 0x0D:  Armoury_RestoreWalkerStrip(); Armoury_DrawTorches(); Armoury_DrawRacks();
///        FUN_00418E2D(); Armoury_DrawWalker();
/// ```
///
/// The restore is [`walker_strip`] and is not called here; the racks and
/// `FUN_00418E2D` are the rack panel's own repaint and are in [`RackScreen`].
pub fn overlay(ctx: &Ctx, canvas: &mut Canvas, anim: &Anim) {
    let a = &ctx.assets.shell;

    if !(a.original && canvas.has_detail()) {
        if let Some(sheet) = a.sheet(TORCH_SHEET) {
            for (i, &(x, y)) in TORCH_AT.iter().enumerate() {
                let frame = anim.torch as usize + i * TORCH_SECOND;
                if let Some(f) = sheet.frame(frame) {
                    canvas.blit(&f, x, y);
                }
            }
        }
    }

    // `Armoury_DrawWalker` — the blit half. No centring: the original passes
    // `DAT_0056D630` straight to `Pl8_DrawFrameClipped`, and the negative x he
    // starts at is why the call is the clipped one.
    let w = &anim.walker;
    if !w.active {
        return;
    }
    let shield = ctx.game.kingdom.realms.get(ctx.game.player as usize).map_or(0, |r| r.shield_index);
    if a.original && canvas.has_detail() {
        let troop = match w.slot {
            1 => l2_sim::Troop::Crossbowmen,
            2 => l2_sim::Troop::Macemen,
            3 => l2_sim::Troop::Swordsmen,
            4 => l2_sim::Troop::Pikemen,
            5 => l2_sim::Troop::Archers,
            6 => l2_sim::Troop::Knights,
            _ => l2_sim::Troop::Peasants,
        };
        crate::original::draw_map_troop(
            canvas,
            troop,
            shield,
            2,
            w.frame as u8,
            (w.x + 28, WALKER_Y + 72),
            l2_view::Clip::WHOLE,
        );
        return;
    }
    let sheet = walker_sheet(shield, w.slot);
    if let Some(f) =
        a.sheet(sheet).or_else(|| a.sheet(WALKER_FALLBACK)).and_then(|s| s.frame(w.frame))
    {
        canvas.blit(&f, w.x, WALKER_Y);
    }
}

