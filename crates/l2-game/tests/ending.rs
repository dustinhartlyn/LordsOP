//! Each test here drives a whole turn through the real phase machine — no
//! reaching into the ending chain and calling it directly — and asserts on the
//! two things the original ends a game with: the outcome byte `DAT_0053F0C4`,
//! and which of screen `0x1C`'s three sentences the campaign asks for.

use l2_game::screen::{Ctx, Screen, ScreenId};
use l2_game::screens::conquest::{ConquestScreen, Outcome as Branch};
use l2_game::victory::{ConquestBranch, Track};
use l2_game::{turn, Game};
use l2_kingdom::victory::Outcome;

pub(crate) fn five_realms() -> Game {
    let mut g = Game::new(0x51EED);
    g.player = 1;
    g.kingdom.set_county_count(14);
    for id in 1..=14 {
        let c = &mut g.kingdom.counties[id];
        c.population = 417;
        c.pop_last = 417;
        c.happiness = 65;
        c.happiness_last = 65;
        c.health_meter = 65;
        c.health_band = l2_kingdom::tables::health_band(65);
        c.herd = 67;
        c.ration_wanted = 3;
        c.ration_split = 100;
    }
    for realm in 1..=5usize {
        g.kingdom.realms[realm].in_play = true;
        g.kingdom.realms[realm].strength = 3;
        g.kingdom.realms[realm].gold = 1000;
        g.kingdom.realms[realm].lord = realm as u8 - 1;
    }
    g.kingdom.realms[1].is_human = true;
    g.kingdom.realms[1].lord = 0;
    g
}

fn give(g: &mut Game, counties: std::ops::RangeInclusive<usize>, realm: u8) {
    for id in counties {
        g.kingdom.counties[id].owner = realm;
    }
    l2_kingdom::conquest::recount_realm_counties(&g.kingdom.counties, &mut g.kingdom.realms);
}


/// Four AI realms are recounted at zero and raise group 194 apiece; the last of
/// those leaves one realm standing, which is the human, so `Score_RankRealms`
/// crowns it and enqueues group 225. Showing 225 is `DAT_0053F0C4 = 10`.
#[test]
fn holding_every_county_wins_the_game() {
    let mut g = five_realms();
    give(&mut g, 1..=14, 1);

    let outcome = turn::end_turn(&mut g).expect("the machine comes round");

    assert_eq!(outcome.outcome, Outcome::Won);
    assert_eq!(outcome.outcome.value(), 10, "DAT_0053F0C4");
    assert_eq!(g.outcome(), Outcome::Won);
    for realm in 2..=5 {
        assert!(!g.kingdom.realms[realm].in_play, "realm {realm} is out");
        assert_eq!(g.kingdom.realms[realm].strength, 0);
    }
    assert!(g.kingdom.realms[1].in_play, "and the player is not");
    assert_eq!(g.campaign.ranking.opponents_remaining, 0);
    assert!(g.kingdom.realms[1].crowned_once, "realm +0xED, the one-shot guard");
}

#[test]
fn a_win_steps_the_campaign_on_to_the_next_map() {
    let mut g = five_realms();
    give(&mut g, 1..=14, 1);
    assert_eq!(g.campaign.map, 0);
    assert_eq!(g.campaign.current().map(|m| m.scenario), Some(17), "Quaintville");

    turn::end_turn(&mut g).expect("the machine comes round");
    assert_eq!(g.campaign.branch(), ConquestBranch::Won);
    assert_eq!(g.campaign.map, 1);
    assert_eq!(g.campaign.current().map(|m| m.scenario), Some(12), "Rose");
    // `FUN_00499E5D` takes the difficulty and the purse from the same row.
    assert_eq!(g.campaign.current().map(|m| (m.difficulty, m.gold)), Some((0, 2500)));
}

#[test]
fn the_last_win_of_a_campaign_asks_for_the_long_branch() {
    let mut g = five_realms();
    give(&mut g, 1..=14, 1);
    g.campaign.map = 7;

    turn::end_turn(&mut g).expect("the machine comes round");
    assert_eq!(g.outcome(), Outcome::Won);
    assert_eq!(g.campaign.branch(), ConquestBranch::Finished);
    assert!(g.campaign.is_complete());
}


/// The human is recounted at zero at the top of phase 4 — `AI_RunTurnStep` runs
/// step 0 for every realm, the human included — and raises group 224 with
/// `from == g_localPlayer`, which is `DAT_0053F0C4 = 11`.
#[test]
fn holding_nothing_loses_the_game() {
    let mut g = five_realms();
    give(&mut g, 1..=14, 2);
    let outcome = turn::end_turn(&mut g).expect("the machine comes round");

    assert_eq!(outcome.outcome, Outcome::Lost);
    assert_eq!(outcome.outcome.value(), 11, "DAT_0053F0C4");
    assert!(!g.kingdom.realms[1].in_play);
    assert!(g.kingdom.realms[2].in_play, "somebody is still standing");
    assert!(g.campaign.ranking.opponents_remaining > 0, "or it would be scored a win");
}

/// A loss does not advance the campaign: `FUN_00497879` increments only on 10,
/// and `FUN_00499E5D` then reloads the same row.
#[test]
fn a_loss_replays_the_same_map() {
    let mut g = five_realms();
    give(&mut g, 1..=14, 2);
    g.campaign.map = 3;
    let before = g.campaign.current();

    turn::end_turn(&mut g).expect("the machine comes round");
    assert_eq!(g.campaign.branch(), ConquestBranch::Lost);
    assert_eq!(g.campaign.map, 3);
    assert_eq!(g.campaign.current(), before, "the same country, to be fought again");
}


#[test]
fn a_turn_in_which_nobody_dies_ends_nothing() {
    let mut g = five_realms();
    for realm in 1..=5usize {
        g.kingdom.counties[realm].owner = realm as u8;
    }
    l2_kingdom::conquest::recount_realm_counties(&g.kingdom.counties, &mut g.kingdom.realms);

    let outcome = turn::end_turn(&mut g).expect("the machine comes round");
    assert_eq!(outcome.outcome, Outcome::InPlay);
    assert_eq!(outcome.outcome.value(), 0);
    assert!(!outcome.outcome.is_over());
    assert!(g.messages.is_empty(), "the ring was drained by the headless turn");
    assert_eq!(g.campaign.ranking.realms_in_play, 5);
    assert_eq!(g.campaign.ranking.opponents_remaining, 4);
    for realm in 1..=5 {
        assert!(g.kingdom.realms[realm].in_play, "realm {realm} survived");
    }
}

#[test]
fn an_unfinished_game_stays_unfinished_over_several_turns() {
    let mut g = five_realms();
    for realm in 1..=5usize {
        g.kingdom.counties[realm].owner = realm as u8;
    }
    l2_kingdom::conquest::recount_realm_counties(&g.kingdom.counties, &mut g.kingdom.realms);

    for turn_no in 1..=5 {
        let outcome = turn::end_turn(&mut g).expect("the machine comes round");
        assert_eq!(outcome.outcome, Outcome::InPlay, "turn {turn_no}");
        assert_eq!(g.campaign.map, 0, "turn {turn_no}");
        assert!(g.messages.is_empty(), "turn {turn_no}");
    }
}


#[test]
fn the_conquest_screen_takes_its_branch_from_the_game() {
    for (owner, expected) in [(1u8, Branch::Won), (2u8, Branch::Lost)] {
        let mut g = five_realms();
        give(&mut g, 1..=14, owner);
        turn::end_turn(&mut g).expect("the machine comes round");

        let assets = l2_game::game::Assets::placeholder();
        let mut ctx = Ctx { game: &mut g, assets: &assets };
        let mut screen = ConquestScreen::new();
        assert_eq!(screen.id(), ScreenId::Conquest);
        screen.update(&mut ctx);
        assert_eq!(screen.outcome(), expected, "owner {owner}");
    }
}

#[test]
fn a_game_still_in_play_leaves_the_shell_cycling() {
    let mut g = five_realms();
    let assets = l2_game::game::Assets::placeholder();
    let mut ctx = Ctx { game: &mut g, assets: &assets };
    let mut screen = ConquestScreen::new();
    screen.update(&mut ctx);
    assert_eq!(screen.outcome(), Branch::Won, "the default the index screen walks");
}


#[test]
fn the_second_campaign_starts_at_australia() {
    let g = {
        let mut g = five_realms();
        g.campaign = l2_game::victory::Campaign::new(Track::Second);
        g
    };
    assert_eq!(g.campaign.map, 2, "DAT_0053F258 = 2, from FUN_00433461");
    assert_eq!(g.campaign.current().map(|m| m.scenario), Some(52));
}

#[test]
fn replaying_after_a_campaign_loss_or_win_resets_outcome_to_in_play() {
    let platform = l2_mods::Platform::builder().build().unwrap();
    let assets = l2_game::game::Assets::load_original(&platform.vfs).unwrap();
    let tables = l2_kingdom::tables::Tables::default();

    for prior in [Outcome::Lost, Outcome::Won] {
        let settings = l2_game::victory::Campaign::new(Track::First)
            .current()
            .unwrap()
            .settings(Default::default());
        let mut g = l2_game::scenario::new_game(&assets, 0, &settings, 1, 1, 0x51EED, tables).unwrap();
        g.game_type = l2_game::victory::GameType::Campaign;
        g.campaign = l2_game::victory::Campaign::new(Track::First);
        g.campaign.outcome = prior;
        g.campaign.enter_conquest_screen();

        let mut screen = ConquestScreen::new();
        let mut ctx = Ctx { game: &mut g, assets: &assets };
        let tr = screen.handle(l2_game::input::Event::Release { x: 100, y: 100 }, &mut ctx);
        assert_eq!(tr, l2_game::screen::Transition::Replace(ScreenId::Campaign));
        assert_eq!(
            ctx.game.campaign.outcome,
            Outcome::InPlay,
            "fresh map after {prior:?} must reset outcome to InPlay"
        );
        let out = turn::end_turn(ctx.game).expect("turn 1 runs cleanly");
        assert_eq!(
            out.outcome,
            Outcome::InPlay,
            "turn 1 after {prior:?} must not trigger instant defeat or instant win"
        );
    }
}

#[test]
fn losing_a_custom_game_leaves_no_zombie_campaign_screen_under_title() {
    let platform = l2_mods::Platform::builder().build().unwrap();
    let assets = l2_game::game::Assets::load_original(&platform.vfs).unwrap();
    let tables = l2_kingdom::tables::Tables::default();
    let settings = l2_game::setup::SetupOptions::new().commit(1, Default::default());
    let mut g = l2_game::scenario::new_game(&assets, 0, &settings, 1, 1, 0x51EED, tables).unwrap();
    g.game_type = l2_game::victory::GameType::Custom;
    settings.apply_to(&mut g);
    let _ = g.kingdom.start_new_game();
    g.rank_realms();
    assert!(g.campaign.ranking.opponents_remaining > 0);

    let mut m = l2_game::screen::Machine::new(ScreenId::Setup(l2_game::screens::setup::SetupPage::Title));
    m.push(ScreenId::Campaign);
    // Enqueue a defeat notice and let the message/movie screen show & dismiss it.
    let defeat = l2_kingdom::victory::Ending {
        group: l2_kingdom::victory::MSG_DEFEAT,
        from: g.player,
        to: g.player,
        category: l2_kingdom::victory::CATEGORY_ENDING,
        variant: 0,
    };
    let player = g.player;
    g.messages.enqueue(l2_game::message::Record::from(defeat), player);

    let mut ctx = Ctx { game: &mut g, assets: &assets };
    m.update(&mut ctx);
    m.update(&mut ctx);
    // Dismiss the defeat letter or ending movie via release
    m.handle(l2_game::input::Event::Release { x: 100, y: 100 }, &mut ctx);
    // Let ConquestScreen bounce custom games cleanly back to Title
    m.update(&mut ctx);
    m.update(&mut ctx);
    assert_eq!(
        m.ids(),
        vec![ScreenId::Setup(l2_game::screens::setup::SetupPage::Title)],
        "custom-game defeat must clear the old Campaign screen from the stack"
    );
}
