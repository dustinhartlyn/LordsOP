//! Livestock visibility tracker (old procedural stick-figure cows deleted).

use l2_view::{Canvas, Clip, campaign::{self, Viewport, Zoom}};

pub(super) fn visible<'a>(screen: &'a super::MapScreen, ctx: &'a crate::screen::Ctx)
    -> impl Iterator<Item = ((usize, usize), u8)> + 'a
{
    let map = &ctx.game.kingdom.campaign.map;
    campaign::visible_cells(screen.view, &screen.zoom).filter_map(move |(row, col)| {
        let (x, y) = campaign::cell_to_tile(row, col)?;
        let i = l2_kingdom::map::index(x as u8, y as u8);
        let terrain = map.terrain[i];
        (matches!(terrain, 0x10..=0x12 | 0x14..=0x16)
            && map.flags[i] & l2_kingdom::map::flags::FARMLAND != 0
            && !ctx.game.hides_tile(i)).then_some(((x, y), terrain))
    })
}

pub(super) fn draw(
    _canvas: &mut Canvas,
    _view: Viewport,
    _zoom: &Zoom,
    _tile: (usize, usize),
    _terrain: u8,
    _tick: u32,
    _clip: Clip,
) {
    // Old procedural stick-figure cattle deleted; awaiting painted cattle sprites.
}
