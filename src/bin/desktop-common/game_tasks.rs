#[cfg(feature = "rune-ui")]
use super::contracts::SeaBattleView;
use super::contracts::Update;
use neuromita::{
    character::CharacterId,
    game_link::GameLinkHandle,
    presentation::{CharactersPresenter, ChessAction, GuiPresenter},
    request::GameActions,
};

pub(super) struct GameTasks<'a> {
    characters: &'a CharactersPresenter,
    #[cfg(feature = "rune-ui")]
    actions: &'a GameActions,
    chess_character: CharacterId,
    #[cfg(feature = "rune-ui")]
    sea_battle: Option<(CharacterId, SeaBattleView)>,
    #[cfg(feature = "rune-ui")]
    link: Option<GameLinkHandle>,
    #[cfg(feature = "rune-ui")]
    link_updates: Option<tokio::sync::watch::Receiver<()>>,
    #[cfg(feature = "rune-ui")]
    sessions: Option<usize>,
}
impl<'a> GameTasks<'a> {
    pub(super) fn new(
        api: &'a GuiPresenter,
        character: CharacterId,
        link: Option<GameLinkHandle>,
    ) -> Self {
        #[cfg(feature = "rune-ui")]
        let link_updates = link.as_ref().map(GameLinkHandle::observe_connections);
        #[cfg(feature = "rune-ui")]
        let sessions = link.as_ref().map(GameLinkHandle::connected_sessions);
        #[cfg(not(feature = "rune-ui"))]
        let _ = link;
        Self {
            characters: &api.characters,
            #[cfg(feature = "rune-ui")]
            actions: &api.games,
            chess_character: character,
            #[cfg(feature = "rune-ui")]
            sea_battle: None,
            #[cfg(feature = "rune-ui")]
            link,
            #[cfg(feature = "rune-ui")]
            link_updates,
            #[cfg(feature = "rune-ui")]
            sessions,
        }
    }
    pub(super) fn initial(&mut self, publish: &impl Fn(Update)) {
        #[cfg(feature = "rune-ui")]
        {
            self.sessions = self.link.as_ref().map(GameLinkHandle::connected_sessions);
            publish(Update::GameLinkSessions(self.sessions));
        }
        #[cfg(not(feature = "rune-ui"))]
        let _ = publish;
    }
    pub(super) async fn chess(
        &mut self,
        character: CharacterId,
        action: ChessAction,
        publish: &impl Fn(Update),
    ) {
        if matches!(action, ChessAction::Inspect) {
            self.chess_character = character;
        }
        let result = self
            .characters
            .chess_action(self.chess_character, action)
            .await
            .map(|p| p.map(Box::new))
            .map_err(|e| e.to_string());
        publish(Update::Chess(result));
    }
    #[cfg(feature = "rune-ui")]
    pub(super) async fn sea_battle(
        &mut self,
        id: CharacterId,
        action: Option<(
            Option<neuromita::games::GameKey>,
            neuromita::games::UserGameCommand,
        )>,
        publish: &impl Fn(Update),
    ) {
        if self
            .sea_battle
            .as_ref()
            .is_none_or(|(current, _)| *current != id)
            && action.is_some()
        {
            publish(Update::SeaBattle(
                id,
                true,
                Err("Sea Battle selection changed".into()),
            ));
            return;
        }
        let result = match action {
            None => self
                .actions
                .view(id)
                .await
                .map(|receipt| (SeaBattleView::from(receipt), None)),
            Some((key, command)) => {
                self.actions
                    .command_at(id, key, command)
                    .await
                    .map(|outcome| {
                        let error = outcome
                            .reaction
                            .and_then(Result::err)
                            .map(|error| error.to_string());
                        (SeaBattleView::from(outcome.receipt), error)
                    })
            }
        }
        .map_err(|error| error.to_string());
        if let Ok((view, _)) = &result {
            self.sea_battle = Some((id, view.clone()));
        }
        publish(Update::SeaBattle(id, true, result));
    }
    #[cfg(feature = "rune-ui")]
    pub(super) async fn refresh(&mut self, publish: &impl Fn(Update)) {
        if let Some((id, previous)) = self.sea_battle.as_mut()
            && let Ok(receipt) = self.actions.view(*id).await
        {
            let view = SeaBattleView::from(receipt);
            if *previous != view {
                *previous = view.clone();
                publish(Update::SeaBattle(*id, false, Ok((view, None))));
            }
        }
    }
    pub(super) async fn connections_changed(
        &mut self,
    ) -> Result<(), tokio::sync::watch::error::RecvError> {
        #[cfg(feature = "rune-ui")]
        if let Some(updates) = self.link_updates.as_mut() {
            return updates.changed().await;
        }
        std::future::pending().await
    }
    pub(super) fn publish_connections(
        &mut self,
        changed: Result<(), tokio::sync::watch::error::RecvError>,
        publish: &impl Fn(Update),
    ) -> Result<(), String> {
        changed.map_err(|_| "GameLink observation closed")?;
        #[cfg(feature = "rune-ui")]
        {
            let sessions = self.link.as_ref().map(GameLinkHandle::connected_sessions);
            if sessions != self.sessions {
                self.sessions = sessions;
                publish(Update::GameLinkSessions(sessions));
            }
        }
        #[cfg(not(feature = "rune-ui"))]
        let _ = publish;
        Ok(())
    }
}
