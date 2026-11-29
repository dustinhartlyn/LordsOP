//! Campaign map unit miniatures (old procedural vector wagon & banner deleted;
//! articulated painted army troops remain).

use l2_view::{Canvas, Clip};

pub(super) fn flag(_canvas: &mut Canvas, _at: (i32, i32), _frame: usize, _clip: Clip) -> bool {
    false
}

pub(super) fn cart(_canvas: &mut Canvas, _at: (i32, i32), _left: bool, _clip: Clip) {
    // Old procedural vector wagon deleted.
}

/// High-res AoE2 marching army / peasant mob miniature on the campaign map.
pub(super) fn army(
    canvas: &mut Canvas,
    (cx, cy): (i32, i32),
    shield: u8,
    peasant_mob: bool,
    facing: u8,
    phase: u8,
    clip: Clip,
) {
    use l2_sim::Troop;
    let left = facing >= 5;
    if peasant_mob {
        for (i, (dx, dy)) in [(-8, -3), (7, -2), (0, 3)].into_iter().enumerate() {
            crate::original::draw_map_troop(
                canvas,
                Troop::Peasants,
                shield,
                facing,
                phase.wrapping_add(i as u8 * 2),
                (cx + dx, cy + dy),
                clip,
            );
        }
    } else {
        crate::original::draw_map_troop(
            canvas,
            Troop::Pikemen,
            shield,
            facing,
            phase.wrapping_add(1),
            (cx + if left { 8 } else { -10 }, cy - 4),
            clip,
        );
        crate::original::draw_map_troop(
            canvas,
            Troop::Swordsmen,
            shield,
            facing,
            phase.wrapping_add(3),
            (cx + if left { -8 } else { 8 }, cy + 1),
            clip,
        );
        crate::original::draw_map_troop(
            canvas,
            Troop::Knights,
            shield,
            facing,
            phase,
            (cx, cy),
            clip,
        );
    }
}
