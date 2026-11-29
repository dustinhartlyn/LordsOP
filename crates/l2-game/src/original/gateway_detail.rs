//! Start screen backdrop (`gateway.qoi` — the one original background kept behind
//! the start menu buttons), medieval menu plaques, and heraldic shields.

use std::sync::LazyLock;

use l2_view::{Canvas, Clip};

use super::art_pack::RgbaImage;
use super::ui_chrome::{self, Surface};

static COVER: LazyLock<RgbaImage> =
    LazyLock::new(|| RgbaImage::qoi(include_bytes!("art/gateway.qoi")));

pub(crate) fn draw_gateway(canvas: &mut Canvas) {
    canvas.blit_detail_opaque(&COVER.rgba, COVER.width, 0, 0, Clip::WHOLE);
}

pub(crate) fn draw_gateway_mark(_canvas: &mut Canvas) {
    // Old gateway-title.qoi deleted; clean title text is drawn directly by setup screen.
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

pub(crate) fn draw_shield(canvas: &mut Canvas, x: i32, y: i32, index: usize, selected: bool) {
    const WIDTH: i32 = 60;
    const HEIGHT: i32 = 65;
    ui_chrome::mini_shield(canvas, x, y, WIDTH, HEIGHT, index);
    if selected {
        ui_chrome::frame(canvas, x - 2, y - 2, WIDTH + 4, HEIGHT + 4, true);
    }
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
        ui_chrome::Border::RivetedGold,
    );
}
