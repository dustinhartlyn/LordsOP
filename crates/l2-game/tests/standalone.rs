use l2_game::Assets;
use l2_mods::Platform;

#[test]
fn standalone_uses_native_art_only_with_zero_legacy_pl8_fallbacks() {
    let platform = Platform::builder().build().unwrap();
    let assets = Assets::load_original(&platform.vfs).unwrap();
    assert!(assets.is_original());
    assert!(assets.has_native_art());
    assert!(assets.shell.has_artwork());
    assert!(assets.shell.missing_fonts().is_empty());
    // Zero legacy indexed .pl8 artwork sheets are bundled in standalone mode.
    assert!(assets.battle.is_none(), "legacy indexed battle sheets must be deleted");
    assert!(assets.chrome.is_none(), "legacy indexed chrome sheets must be deleted");
    assert!(assets.village.is_none(), "legacy indexed village sheets must be deleted");
    // Pure non-artwork simulation layouts and hit-test grids remain intact.
    assert!(l2_game::castle::sheet(3).is_some(), "a stone siege needs a bundled layout");
    assert!(assets.shell.has_merchant_grid(), "merchant hit grid must remain intact");
    assert!(assets.shell.has_armoury_grid(), "armoury hit grid must remain intact");
}
