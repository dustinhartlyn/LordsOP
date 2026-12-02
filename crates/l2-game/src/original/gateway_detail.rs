//! Start screen backdrop (`gateway.qoi`), royal title crest plaque, medieval
//! carved-oak menu frames, and sculpted heraldic shield pedestals.

use std::sync::LazyLock;

use l2_view::{Canvas, Clip};

use super::art_pack::RgbaImage;
use super::ui_chrome::{self, Border, Surface};

static COVER: LazyLock<RgbaImage> =
    LazyLock::new(|| RgbaImage::qoi(include_bytes!("art/gateway.qoi")));

pub(crate) fn draw_gateway(canvas: &mut Canvas) {
    canvas.blit_detail_opaque(&COVER.rgba, COVER.width, 0, 0, Clip::WHOLE);
}

/// Royal carved dark-oak & burnished-gold title crest + translucent button plinth
/// framing the Title screen cleanly over the golden-hour island castle backdrop.
pub(crate) fn draw_gateway_mark(canvas: &mut Canvas) {
    if !canvas.has_detail() {
        return;
    }
    // Royal top banner plaque for "Lords of the Realm II" & "The Siege Is On"
    ui_chrome::shadow(canvas, 152, 12, 336, 66);
    ui_chrome::panel(canvas, 152, 12, 336, 66, Surface::DarkOak, Border::RivetedGold);
    // Decorative burnished-gold filigree rules flanking the title
    ui_chrome::rule(canvas, 166, 20, 308, 1, [214, 174, 96, 180]);
    ui_chrome::rule(canvas, 166, 70, 308, 1, [164, 126, 64, 160]);
    // Flanking gilded crown/crest medallions inside the title plaque
    ui_chrome::icon_badge(canvas, 162, 26, 36, 36, 8); // Castle crest left
    ui_chrome::icon_badge(canvas, 442, 26, 36, 36, 7); // Crossed swords crest right

    // Subtle translucent dark-oak plinth framing the 4 menu buttons without hiding the castle
    ui_chrome::rule(canvas, 212, 84, 216, 154, [18, 13, 9, 156]);
    ui_chrome::rule(canvas, 212, 84, 216, 1, [202, 164, 92, 210]);
    ui_chrome::rule(canvas, 212, 237, 216, 1, [140, 108, 56, 200]);
    ui_chrome::rule(canvas, 212, 84, 1, 154, [176, 140, 76, 190]);
    ui_chrome::rule(canvas, 427, 84, 1, 154, [140, 108, 56, 190]);
}

pub(crate) fn draw_gateway_button(canvas: &mut Canvas, x: i32, y: i32, selected: bool) {
    ui_chrome::card(
        canvas,
        x,
        y,
        192,
        24,
        if selected { Surface::Gold } else { Surface::DarkOak },
        selected,
        None,
    );
}

/// Sculpted medieval oak niche + glowing burnished-gold pedestal halo & embossed
/// heraldic shield for the Shield Picker screen (`SetupPage::Shield`).
pub(crate) fn draw_shield(canvas: &mut Canvas, x: i32, y: i32, index: usize, selected: bool) {
    const WIDTH: i32 = 60;
    const HEIGHT: i32 = 65;
    // Recessed carved dark-oak / warm-bronze heraldic niche behind every shield
    ui_chrome::panel(
        canvas,
        x - 6,
        y - 6,
        WIDTH + 12,
        HEIGHT + 12,
        if selected { Surface::Bronze } else { Surface::DarkOak },
        if selected { Border::RivetedGold } else { Border::Bevel },
    );
    if selected {
        // Subtle dark velvet recessed inset inside the gilded frame so the shield's
        // cast shadow and metallic rim gleam naturally with high contrast
        ui_chrome::rule(canvas, x - 3, y - 3, WIDTH + 6, HEIGHT + 6, [24, 16, 10, 96]);
    }
    ui_chrome::mini_shield(canvas, x, y, WIDTH, HEIGHT, index);
}

/// Medieval dark-oak and burnished-gold modal panel for native setup menus.
pub(crate) fn draw_menu_frame(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    if !canvas.has_detail() || w <= 4 || h <= 4 {
        return;
    }
    ui_chrome::shadow(canvas, x, y, w, h);
    ui_chrome::panel(
        canvas,
        x,
        y,
        w,
        h,
        Surface::DarkOak,
        Border::RivetedGold,
    );
    // Warm top accent filigree stripe inside the frame
    ui_chrome::rule(canvas, x + 10, y + 6, w - 20, 1, [212, 174, 96, 175]);
    ui_chrome::rule(canvas, x + 10, y + h - 7, w - 20, 1, [146, 114, 60, 150]);
}
