use super::*;
use crate::desktop::state::Connection;
use crate::desktop_common::contracts::{Command, SeaBattleView};
use neuromita::{character::CharacterId, games::seabattle::Orientation};
use rune::{Runtime, Env};

fn fixture() -> (State, tokio::sync::mpsc::Receiver<Command>) {
    let (mut state, commands) = State::fixture_with_command_channel();
    state.connection = Connection::Connected("fixture".into());
    state.settings = Some(crate::desktop::settings_state::fixture());
    state.games_ui.chess.character = Some(CharacterId::Crazy);
    state.games_ui.sea_battle.character = Some(CharacterId::Kind);
    state.games_ui.sea_battle.view = Some(SeaBattleView { key: None, board: None });
    Windows::attach_fixture(&mut state);
    (state, commands)
}
fn publication(s: &State, kind: Kind) -> Arc<Publication> {
    s.game_windows.as_ref().unwrap().slots[kind.index()].observation.last.as_ref().unwrap().clone()
}
fn revision(s: &State, kind: Kind) -> u64 { publication(s, kind).revision }

#[test]
fn per_game_projection_revisions_and_fences_are_independent() {
    let (mut state, mut commands) = fixture();
    let chess = publication(&state, Kind::Chess);
    let sea = publication(&state, Kind::SeaBattle);
    assert!(matches!(&chess.snapshot.game, GameView::Chess(_)));
    assert!(matches!(&sea.snapshot.game, GameView::SeaBattle(_)));
    assert_eq!(chess.revision, 1);
    assert_eq!(sea.revision, 1);
    state.sync_game_windows();
    assert!(Arc::ptr_eq(&chess, &publication(&state, Kind::Chess)));
    assert!(Arc::ptr_eq(&sea, &publication(&state, Kind::SeaBattle)));

    state.game_intent_fenced(Kind::Chess, chess.revision, Intent::White(false));
    assert!(!state.games_ui.chess.white);
    assert_eq!(revision(&state, Kind::Chess), chess.revision+1);
    assert!(Arc::ptr_eq(&sea, &publication(&state, Kind::SeaBattle)));
    // Same-game stale action must not run; a different game's old revision is still valid.
    state.game_intent_fenced(Kind::Chess, chess.revision, Intent::White(true));
    assert!(!state.games_ui.chess.white);
    state.game_intent_fenced(Kind::SeaBattle, sea.revision, Intent::Orientation(Orientation::Vertical));
    assert_eq!(state.games_ui.sea_battle.orientation, Orientation::Vertical);
    let sea_next = revision(&state, Kind::SeaBattle);
    let chess_next = revision(&state, Kind::Chess);
    state.game_intent_fenced(Kind::SeaBattle, sea.revision, Intent::Sea(UserGameCommand::Close));
    assert!(commands.try_recv().is_err());
    state.game_intent_fenced(Kind::SeaBattle, sea_next, Intent::Sea(UserGameCommand::Close));
    assert!(matches!(commands.try_recv().unwrap(), Command::SeaBattle(CharacterId::Kind, Some((None, UserGameCommand::Close)))));
    assert!(state.games_ui.sea_battle.pending);
    assert_eq!(revision(&state, Kind::Chess), chess_next);
    state.game_intent_fenced(Kind::Chess, chess_next, Intent::Chess(ChessAction::Close));
    assert!(matches!(commands.try_recv().unwrap(), Command::Chess(ChessAction::Close)));
    assert!(state.games_ui.chess.pending);
    println!("independent game revisions: cross-kind intent reaches actual typed command channel, stale same-kind intent rejected");
}

#[test]
fn game_policy_only_invalidates_the_affected_projection() {
    let (mut state, _) = fixture();
    let chess = publication(&state, Kind::Chess);
    let sea = publication(&state, Kind::SeaBattle);
    Arc::make_mut(state.settings.as_mut().unwrap()).values.minigames.chess = false;
    state.sync_game_windows();
    assert_eq!(revision(&state, Kind::Chess), chess.revision+1);
    assert!(!publication(&state, Kind::Chess).snapshot.policy.start);
    assert!(Arc::ptr_eq(&sea, &publication(&state, Kind::SeaBattle)));
    let chess = publication(&state, Kind::Chess);
    Arc::make_mut(state.settings.as_mut().unwrap()).values.minigames.allow_with_unity = false;
    state.games_ui.link_sessions = Some(1);
    state.sync_game_windows();
    // Already-blocked chess does not change policy; the previously enabled sea window does.
    assert!(Arc::ptr_eq(&chess, &publication(&state, Kind::Chess)));
    assert_eq!(revision(&state, Kind::SeaBattle), sea.revision+1);
    assert!(!publication(&state, Kind::SeaBattle).snapshot.policy.start);
    let sea = publication(&state, Kind::SeaBattle);
    state.locale = LocaleId::english();
    state.sync_game_windows();
    assert_eq!(revision(&state, Kind::Chess), chess.revision+1);
    assert_eq!(revision(&state, Kind::SeaBattle), sea.revision+1);
    let chess = publication(&state, Kind::Chess);
    let sea = publication(&state, Kind::SeaBattle);
    state.connection = Connection::Stopped;
    state.sync_game_windows();
    assert_eq!(revision(&state, Kind::Chess), chess.revision+1);
    assert_eq!(revision(&state, Kind::SeaBattle), sea.revision+1);
    assert!(!publication(&state, Kind::Chess).snapshot.policy.ready);
    assert!(!publication(&state, Kind::SeaBattle).snapshot.policy.ready);
}

#[test]
fn real_headless_windows_rebuild_only_for_their_own_publication() {
    let (mut state, _) = fixture();
    let (send, receive) = std::sync::mpsc::channel();
    let sender = send.clone();
    let mut chess = Runtime::new(GameWindow::test(Kind::Chess, &state, move |k,r,i| {sender.send((k,r,i)).unwrap();}), view, (620.0,730.0), Env::new(true,1.0));
    let mut sea = Runtime::new(GameWindow::test(Kind::SeaBattle, &state, move |k,r,i| {send.send((k,r,i)).unwrap();}), view, (800.0,650.0), Env::new(true,1.0));
    for rt in [&mut chess, &mut sea] {
        rt.add_font(include_bytes!("../../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
    }
    let old = [chess.stats.rebuilds, sea.stats.rebuilds];
    let sea_before = publication(&state, Kind::SeaBattle);
    let chess_before = publication(&state, Kind::Chess);
    for i in 0..4 {
        assert!(state.games_ui.observe_chess(Err(format!("fixture {i}"))));
        state.sync_game_window(Kind::Chess);
        let next = publication(&state, Kind::Chess);
        chess.update_if(|s,_|s.receive(next)); chess.frame(0.016);
        sea.update_if(|s,_|s.observe_state(&state)); sea.frame(0.016);
    }
    assert_eq!(chess.stats.rebuilds-old[0], 4);
    assert_eq!(sea.stats.rebuilds-old[1], 0);
    assert!(Arc::ptr_eq(&sea.state.publication, &sea_before));
    let current = publication(&state, Kind::Chess);
    assert!(Arc::ptr_eq(&chess.state.publication, &current));
    chess.update_if(|s,_|s.receive(chess_before)); chess.frame(0.016);
    chess.update_if(|s,_|s.receive(sea_before.clone())); chess.frame(0.016);
    assert!(Arc::ptr_eq(&chess.state.publication, &current));
    assert_eq!(chess.stats.rebuilds-old[0], 4);
    // A real native control in the untouched game sends the same still-current revision.
    let (x,y) = sea.find("sea-auto").unwrap();
    sea.pointer_down(x,y); sea.pointer_up(x,y); sea.frame(0.016);
    let (kind,revision,intent) = receive.try_recv().unwrap();
    assert_eq!(kind, Kind::SeaBattle); assert_eq!(revision, sea_before.revision);
    assert!(matches!(intent, Intent::Auto));
    state.game_intent_fenced(kind,revision,intent);
    assert!(!state.games_ui.sea_battle.auto_reactions);
    let old = [chess.stats.rebuilds, sea.stats.rebuilds];
    chess.update_if(|s,_|s.observe_state(&state)); chess.frame(0.016);
    sea.update_if(|s,_|s.observe_state(&state)); sea.frame(0.016);
    assert_eq!(chess.stats.rebuilds-old[0], 0);
    assert_eq!(sea.stats.rebuilds-old[1], 1);
    println!("4 chess changes -> 4 chess / 0 sea root rebuilds; 1 sea intent -> 0 chess / 1 sea rebuild; stale and wrong-kind publications rejected");
}

#[test]
fn game_receipt_completion_and_shared_error_remain_observable() {
    let (mut state, commands) = fixture();
    let view = state.games_ui.sea_battle.view.clone().unwrap();
    let before = publication(&state, Kind::SeaBattle);
    state.games_ui.sea_battle.pending = true;
    state.sync_game_window(Kind::SeaBattle);
    assert!(!state.games_ui.observe_sea_battle(CharacterId::Crazy, true, Ok((view.clone(), None))));
    assert!(state.games_ui.sea_battle.pending);
    assert!(!state.games_ui.observe_sea_battle(CharacterId::Kind, false, Ok((view.clone(), None))));
    assert!(state.games_ui.sea_battle.pending);
    assert!(state.games_ui.observe_sea_battle(CharacterId::Kind, true, Ok((view.clone(), None))));
    assert!(!state.games_ui.sea_battle.pending);
    state.sync_game_window(Kind::SeaBattle);
    assert_eq!(revision(&state, Kind::SeaBattle), before.revision+2);
    assert!(!state.games_ui.observe_sea_battle(CharacterId::Kind, true, Ok((view, None))));
    drop(commands);
    let current = revision(&state, Kind::Chess);
    assert!(state.game_intent_fenced(Kind::Chess,current,Intent::Chess(ChessAction::Close)));
    assert!(state.error.is_some());
    assert!(!state.games_ui.chess.pending);
    assert_eq!(revision(&state, Kind::Chess),current);
    assert!(!state.game_intent_fenced(Kind::Chess,current,Intent::Chess(ChessAction::Close)),"identical dispatch error should not invalidate the main view again");
    assert_eq!(revision(&state, Kind::Chess),current);
}
