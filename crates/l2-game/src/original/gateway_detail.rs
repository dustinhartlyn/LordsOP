//! Native-resolution intro backdrop, medieval menu plaques, and heraldic shields.

use std::sync::LazyLock;

use l2_view::{Canvas, Clip, detail::SCALE};

use super::art_pack::RgbaImage;

static COVER: LazyLock<RgbaImage> =
    LazyLock::new(|| RgbaImage::qoi(include_bytes!("art/gateway.qoi")));
static TITLE: LazyLock<RgbaImage> =
    LazyLock::new(|| RgbaImage::qoi(include_bytes!("art/gateway-title.qoi")));
static BUTTONS: LazyLock<RgbaImage> =
    LazyLock::new(|| RgbaImage::qoi(include_bytes!("art/gateway-buttons.qoi")));
static SHIELDS: LazyLock<RgbaImage> =
    LazyLock::new(|| RgbaImage::qoi(include_bytes!("art/shields.qoi")));

pub(crate) fn draw_gateway(canvas: &mut Canvas) {
    canvas.blit_detail_opaque(&COVER.rgba, COVER.width, 0, 0, Clip::WHOLE);
}

pub(crate) fn draw_gateway_mark(canvas: &mut Canvas) {
    canvas.blit_detail(&TITLE.rgba, TITLE.width, 140, 15, Clip::WHOLE);
}

pub(crate) fn draw_gateway_button(canvas: &mut Canvas, x: i32, y: i32, selected: bool) {
    let width = (BUTTONS.width / SCALE) as i32;
    let height = (BUTTONS.height / (2 * SCALE)) as i32;
    canvas.blit_detail(
        &BUTTONS.rgba,
        BUTTONS.width,
        x,
        y - i32::from(selected) * height,
        Clip::new(x, y, x + width, y + height),
    );
}

pub(crate) fn draw_shield(canvas: &mut Canvas, x: i32, y: i32, index: usize, selected: bool) {
    // The atlas keeps the setup's 88 pixel column spacing and two 65 pixel rows.
    const WIDTH: i32 = 60;
    const HEIGHT: i32 = 65;
    const STEP: i32 = 88;
    canvas.blit_detail(
        &SHIELDS.rgba,
        SHIELDS.width,
        x - index as i32 * STEP,
        y - i32::from(selected) * HEIGHT,
        Clip::new(x, y, x + WIDTH, y + HEIGHT),
    );
}

/// Medieval dark-oak and burnished-gold modal panel for native setup menus.
pub(crate) fn draw_menu_frame(canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    if !canvas.has_detail() || w <= 4 || h <= 4 {
        return;
    }
    super::ui_chrome::shadow(canvas, x, y, w, h);
    super::ui_chrome::panel(
        canvas,
        x,
        y,
        w,
        h,
        super::ui_chrome::Surface::DarkOak,
        super::ui_chrome::Border::RivetedGold,
    );
}
