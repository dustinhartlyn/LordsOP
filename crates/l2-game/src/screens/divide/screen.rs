#![allow(unused_imports)]
use super::*;
use super::constants::*;
use super::tests_part::*;
use l2_kingdom::divide::{SplitBasket, SplitInto, SplitRefusal};
use l2_kingdom::unit::{ALL_TROOP_TYPES, TroopType};
use l2_view::{text, Canvas};
use crate::press::{Press, Widget};
use crate::input::{Event, Key, Rect};
use crate::screen::{Ctx, Screen, ScreenId, Transition};
use crate::shell::{font, Face, Pen};

/// `Army_SplitConfirm` 0x00437AFB `00430000.c:4353`, `:4357`; the other
/// refusals are ours or silent there.
pub(super) fn split_scroll(no: SplitRefusal) -> Option<u16> {
    match no {
        SplitRefusal::TooFew => Some(crate::message::group::UNDER_FIFTY),
        SplitRefusal::GarrisonFull(_) => Some(crate::message::group::GARRISON_FULL),
        _ => None,
    }
}
use crate::widget;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Divided {
    None,
    Split(usize),
    Disbanded(u8, i32),
    Refused,
}

pub struct DivideScreen {
    /// `DAT_00553074` — the army being divided.
    unit: usize,
    /// `DAT_0053F080` / `DAT_00568D98`: 0 from `Panel_SplitButton`, the
    /// castle county and tile from `Msg_GarrisonSplitClicked` (`0x004376BB`).
    into: SplitInto,
    basket: SplitBasket,
    pub outcome: Divided,
    status: String,
    seeded: bool,
    /// Sixteen of this screen's eighteen widgets are `Widget_Test` **kind 4**
    /// — read out of `g_splitWidgets` (`0x004DD388`) in the player's own
    /// `Lords2.exe`, byte `+0x0F` of each record — which means the original
    /// repeats them while the button is down, on the ramp in
    /// [`crate::press::REPEAT_GATE`]. Ours fired once per click, which is the
    /// half of *"holding on a button doesn't seem to make it go up faster"*
    /// that lives on this screen.
    press: Press,
}

impl DivideScreen {
    pub fn new(unit: usize) -> DivideScreen {
        DivideScreen {
            unit,
            into: SplitInto::Field,
            basket: SplitBasket::default(),
            outcome: Divided::None,
            status: String::new(),
            seeded: false,
            press: Press::new(),
        }
    }

    pub fn into_castle(unit: usize, county: u8, tile: (u8, u8)) -> DivideScreen {
        DivideScreen { into: SplitInto::Castle { county, tile }, ..DivideScreen::new(unit) }
    }

    pub fn unit(&self) -> usize {
        self.unit
    }

    pub fn into(&self) -> SplitInto {
        self.into
    }

    pub(crate) fn fire(&mut self, ctx: &mut Ctx, widget: usize) -> Transition {
        if ctx.assets.has_native_art() {
            match widget {
                i if i < NATIVE_TICK_INDEX => {
                    let row = i / 4;
                    let col = i % 4;
                    match col {
                        0 => self.move_men(row, false, i32::MAX), // << Remove all from divided army
                        1 => self.move_men(row, false, 1),        // -  Remove 1 from divided army
                        2 => self.move_men(row, true, 1),         // +  Add 1 to divided army
                        _ => self.move_men(row, true, i32::MAX),  // >> Add all to divided army
                    }
                    Transition::Stay
                }
                NATIVE_TICK_INDEX => self.split(ctx),
                _ => Transition::Pop,
            }
        } else {
            match widget {
                // Legacy widget table for non-native tests (`0x004DD388`).
                i if i < TICK_INDEX => {
                    self.move_men(i / 2, i % 2 == 0, 1);
                    Transition::Stay
                }
                TICK_INDEX => self.split(ctx),
                _ => Transition::Pop,
            }
        }
    }

    pub fn basket(&self) -> &SplitBasket {
        &self.basket
    }

    /// `FUN_004378B3`'s seeding: everyone in the parent's column, the band with
    /// them.
    fn seed(&mut self, ctx: &Ctx) {
        if self.seeded {
            return;
        }
        self.seeded = true;
        let Some(unit) = ctx.game.kingdom.campaign.units.get(self.unit) else {
            self.status = "NO SUCH ARMY".into();
            return;
        };
        self.basket = SplitBasket::seed(unit);
        // The Readme's rule, and message 0x95 = group 149 in the original;
        // `Msg_GarrisonSplitClicked` seeds without that test.
        let castle = matches!(self.into, SplitInto::Castle { .. });
        self.status = if unit.moves_used >= 1 && !castle {
            "THIS ARMY HAS ALREADY MARCHED THIS SEASON".into()
        } else {
            format!("{} MEN. MOVE THEM RIGHT TO SPLIT THEM OFF", unit.men)
        };
    }

    fn move_men(&mut self, row: usize, to_daughter: bool, n: i32) {
        if row == MERC_ROW {
            if self.basket.move_mercenaries(to_daughter) {
                self.status = "THE BAND MARCHES WHOLE OR NOT AT ALL".into();
            }
            return;
        }
        let Some(troop) = TroopType::from_index(row) else { return };
        let moved = if to_daughter {
            self.basket.to_daughter(troop, n)
        } else {
            self.basket.to_parent(troop, n)
        };
        if moved > 0 {
            self.status =
                format!("{} / {}", self.basket.parent_total(), self.basket.daughter_total());
        }
    }

    /// `Army_SplitConfirm` (`0x00437AFB`): `Army_Split(g_localPlayer, DAT_00553074,
    /// DAT_0053F080, DAT_00568D98)`, the destination being [`DivideScreen::into`].
    fn split(&mut self, ctx: &mut Ctx) -> Transition {
        let order = crate::command::SplitArmy { army: self.unit, basket: self.basket, into: self.into };
        match ctx.issue(order) {
            Ok(id) => {
                self.outcome = Divided::Split(id);
                Transition::Pop
            }
            Err(no) => {
                self.outcome = Divided::Refused;
                if let Some(g) = split_scroll(no) {
                    crate::message::tell_player(ctx.game, g);
                }
                self.status = match no {
                    SplitRefusal::NotAnArmy => "THAT IS NOT YOUR ARMY".into(),
                    SplitRefusal::AlreadyMoved => "IT HAS ALREADY MARCHED THIS SEASON".into(),
                    SplitRefusal::Empty => "ONE SIDE IS EMPTY - NOTHING TO SPLIT".into(),
                    SplitRefusal::TooFew => "BOTH HALVES NEED 50 MEN".into(),
                    SplitRefusal::GarrisonFull(n) => format!("ONLY {n} WOULD FIT"),
                    SplitRefusal::NowhereToStand => "NOWHERE NEARBY TO STAND".into(),
                };
                // Army_SplitConfirm 0x00437AFB 00430000.c:4318 `g_screenId = 0` first: every path closes.
                Transition::Pop
            }
        }
    }

}

pub(crate) fn arrows(pen: &Pen, canvas: &mut Canvas, row: usize, press: &Press) {
    // `Widget_Draw` adds one to the frame while the press timer at `+0x0D`
    // runs. The index is [`widgets`]`: `row * 2` parent, `+ 1` daughter.
    for (half, (rect, frame)) in
        [(parent_button(row), TO_PARENT_FRAME), (daughter_button(row), TO_DAUGHTER_FRAME)]
            .into_iter()
            .enumerate()
    {
        let frame = if press.is_pressed(row * 2 + half) { frame + 1 } else { frame };
        if !pen.system_frame(canvas, frame, rect.x, rect.y) {
            crate::widget::frame(canvas, rect, pen.ink.border);
        }
    }
}

impl Screen for DivideScreen {
    fn id(&self) -> ScreenId {
        match self.into {
            SplitInto::Field => ScreenId::Divide(self.unit),
            SplitInto::Castle { county, tile } => ScreenId::DivideCastle(self.unit, county, tile),
        }
    }

    fn take_clicks(&mut self) -> u8 {
        self.press.take_clicks()
    }

    fn take_redraw(&mut self) -> bool {
        self.press.take_redraw()
    }

    fn title(&self, _ctx: &Ctx) -> String {
        "Army division".to_string()
    }

    fn is_overlay(&self) -> bool {
        true
    }

    fn update(&mut self, ctx: &mut Ctx) -> Transition {
        {
            let read = Ctx { game: ctx.game, assets: ctx.assets };
            self.seed(&read);
        }
        for widget in self.press.tick() {
            let t = self.fire(ctx, widget);
            if t != Transition::Stay {
                return t;
            }
        }
        Transition::Stay
    }

    fn handle(&mut self, event: Event, ctx: &mut Ctx) -> Transition {
        {
            let read = Ctx { game: ctx.game, assets: ctx.assets };
            self.seed(&read);
        }
        let active_widgets = if ctx.assets.has_native_art() {
            native_widgets()
        } else {
            widgets()
        };
        match event {
            // arm: 0x0042FF10/back-one-rather-than-to-the-map right-release
            Event::RightClick { .. } | Event::KeyDown(Key::Escape) => Transition::Pop,
            Event::Click { .. } | Event::DoubleClick { .. } => {
                match self.press.event(&active_widgets, event) {
                    Some(i) => self.fire(ctx, i),
                    None => Transition::Stay,
                }
            }
            Event::Release { x, y } => {
                self.press.release();
                // arm: 0x0040E7E4/divide-ok left-release
                if OK.contains(x, y) {
                    return Transition::Pop;
                }
                Transition::Stay
            }
            Event::Pointer { .. } | Event::PointerLeft => {
                let fired = self.press.event(&active_widgets, event);
                debug_assert!(fired.is_none(), "no divide widget is a release widget");
                Transition::Stay
            }
            _ => Transition::Stay,
        }
    }

    fn draw(&mut self, ctx: &Ctx, canvas: &mut Canvas) {
        let ink = &ctx.assets.ink;
        let pen = Pen {
            assets: &ctx.assets.shell,
            ink,
            chrome: ctx.assets.chrome.as_ref(),
            shadow: Some(font::SHADOW),
            caps: None,
        };
        let w = window();
        pen.window(canvas, w.x, w.y, BOX_COLS, BOX_ROWS, 0);
        pen.eng(canvas, GROUP, 0, 0x68, 0x44, font::TEXT);
        pen.eng(canvas, GROUP, 1, 0x78, 0x1AE, font::TEXT);

        // It used to be `fill_rect(ink.background)` with an outline of ours over
        // it, which is `docs/decisions.md` C61's armoury hole exactly: under our
        // own palette `ink.background` reads as a dark plate and looks
        // deliberate, and under `Panels.pl8`'s it is a black rectangle in the
        // middle of the window. The border half is right to be missing — this
        // primitive has none.
        let well = rows_well();
        pen.box_interior(canvas, well.x, well.y, ROWS_WELL_COLS, ROWS_WELL_ROWS);
        let native = ctx.assets.has_native_art() && canvas.has_detail();
        if native {
            pen.body(canvas, 28, 108, "Troop", font::HIGHLIGHT);
            pen.body_centred(canvas, 144, 108, 66, "Original", font::HIGHLIGHT);
            pen.body_centred(canvas, 214, 108, 98, "Split", font::HIGHLIGHT);
            pen.body_centred(canvas, 336, 108, 86, "Divided", font::HIGHLIGHT);
        }

        let draw_native_strip = |canvas: &mut Canvas, row: usize, left: i32, right: i32| {
            // [col 3 = <<, col 1 = -, col 0 = +, col 2 = >>] identical to Skirmish setup!
            let specs = [
                (0usize, 3usize, right > 0), // << Remove all from divided army
                (1usize, 1usize, right > 0), // -  Remove 1 from divided army
                (2usize, 0usize, left > 0),  // +  Add 1 to divided army
                (3usize, 2usize, left > 0),  // >> Add all to divided army
            ];
            for (slot, btn_col, enabled) in specs {
                let r = native_row_button(row, slot);
                crate::original::draw_count_button(canvas, r.x, r.y, NATIVE_BTN_SIZE, btn_col, enabled);
            }
        };

        let band = self.basket.mercenaries;
        for (row, troop) in ALL_TROOP_TYPES.iter().enumerate() {
            let y = row_y(row);
            let (left, right) =
                (self.basket.parent[troop.index()], self.basket.daughter[troop.index()]);
            let noun = ctx.assets.shell.text(NOUN_GROUP, NOUN_BASE + row * 2 + 1).to_string();
            let label = if noun.is_empty() { format!("{}s", troop.name()) } else { noun };
            pen.body(canvas, NOUN_X, y, &label, font::TEXT);
            if native {
                pen.body_centred(canvas, 144, y, 66, &left.to_string(), font::TEXT);
                draw_native_strip(canvas, row, left, right);
                pen.body_centred(
                    canvas,
                    336,
                    y,
                    86,
                    &right.to_string(),
                    if right > 0 { font::HIGHLIGHT } else { font::TEXT },
                );
            } else {
                arrows(&pen, canvas, row, &self.press);
                pen.number_in(Face::Body, canvas, PARENT_NUMBER_X, y, left, '@', "", font::TEXT);
                pen.number_in(Face::Body, canvas, DAUGHTER_NUMBER_X, y, right, '@', "", font::TEXT);
            }
        }

        if let Some(m) = band {
            let y = row_y(MERC_ROW);
            let nationality = ctx.assets.shell.text(GROUP_NATIONALITY, m.band as usize).to_string();
            let label = if nationality.is_empty() {
                l2_kingdom::mercenary::ROSTER[m.band as usize].nationality.to_string()
            } else {
                nationality
            };
            pen.body(canvas, NOUN_X, y, &label, font::TEXT);
            let troop_noun = ctx
                .assets
                .shell
                .text(NOUN_GROUP, NOUN_BASE + m.troop.index() * 2 + 1)
                .to_string();
            let troop_noun =
                if troop_noun.is_empty() { format!("{}s", m.troop.name()) } else { troop_noun };
            pen.body(canvas, NOUN_X + 0x40, y + 0x10, &troop_noun, font::TEXT);
            let (left, right) = if self.basket.mercenaries_leave {
                (0, m.men())
            } else {
                (m.men(), 0)
            };
            if native {
                pen.body_centred(canvas, 144, y, 66, &left.to_string(), font::TEXT);
                draw_native_strip(canvas, MERC_ROW, left, right);
                pen.body_centred(
                    canvas,
                    336,
                    y,
                    86,
                    &right.to_string(),
                    if right > 0 { font::HIGHLIGHT } else { font::TEXT },
                );
            } else {
                arrows(&pen, canvas, MERC_ROW, &self.press);
                pen.number_in(Face::Body, canvas, PARENT_NUMBER_X, y, left, '@', "", font::TEXT);
                pen.number_in(Face::Body, canvas, DAUGHTER_NUMBER_X, y, right, '@', "", font::TEXT);
            }
        }

        let ty = totals_y(band.is_some());
        let total = ctx.assets.shell.text(NOUN_GROUP, TOTAL_MEN_NOUN).to_string();
        let total = if total.is_empty() { "Total men".to_string() } else { total };
        pen.body(canvas, NOUN_X, ty, &total, font::TEXT);
        let (parent, daughter) = (self.basket.parent_total(), self.basket.daughter_total());
        if native {
            pen.body_centred(canvas, 144, ty, 66, &parent.to_string(), font::HIGHLIGHT);
            pen.body_centred(canvas, 336, ty, 86, &daughter.to_string(), font::HIGHLIGHT);
        } else {
            pen.number_in(Face::Body, canvas, PARENT_NUMBER_X, ty, parent, '@', "", font::TEXT);
            pen.number_in(Face::Body, canvas, DAUGHTER_NUMBER_X, ty, daughter, '@', "", font::TEXT);
        }

        if !pen.system_frame(canvas, OK_FRAME, OK.x, OK.y) {
            widget::frame(canvas, OK, ink.border);
        }

        let tick_idx = if native { NATIVE_TICK_INDEX } else { TICK_INDEX };
        let tick = if self.press.is_pressed(tick_idx) { 30 } else { 29 };
        let cross = if self.press.is_pressed(tick_idx + 1) { 32 } else { 31 };
        if !pen.system_frame(canvas, tick, SPLIT_TICK.x, SPLIT_TICK.y) {
            widget::frame(canvas, SPLIT_TICK, ink.highlight);
        }
        if !pen.system_frame(canvas, cross, SPLIT_CROSS.x, SPLIT_CROSS.y) {
            widget::frame(canvas, SPLIT_CROSS, ink.border);
        }
        if ctx.game.prefs.debug_overlay {
            text::draw(canvas, 16, 452, &self.status, ink.dim);
        }
    }
}

