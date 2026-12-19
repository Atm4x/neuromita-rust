pub use crate::request::GameOutcome;
use crate::{
    games::{
        GameError, GameKey, GameReceipt, UserGameCommand,
        seabattle::{Coordinate, Orientation},
    },
    identity::CharacterId,
};

/// Static entry point for the human side of the owned mini-game. It routes
/// typed commands to the character's mailbox and then submits an ordinary
/// reaction request for the committed match fact.
pub struct GameApi;

impl GameApi {
    pub async fn command(
        character: CharacterId,
        command: UserGameCommand,
    ) -> Result<GameOutcome, GameError> {
        let bindings = crate::runtime::current().map_err(|_| GameError::Unavailable)?;
        bindings.games.command(character, command).await
    }

    pub async fn command_at(
        character: CharacterId,
        expected: Option<GameKey>,
        command: UserGameCommand,
    ) -> Result<GameOutcome, GameError> {
        let bindings = crate::runtime::current().map_err(|_| GameError::Unavailable)?;
        bindings
            .games
            .command_at(character, expected, command)
            .await
    }

    pub async fn start(
        character: CharacterId,
        auto_reactions: bool,
    ) -> Result<GameOutcome, GameError> {
        Self::command(character, UserGameCommand::Start { auto_reactions }).await
    }

    pub async fn place_ship(
        character: CharacterId,
        coord: Coordinate,
        length: u8,
        orientation: Orientation,
    ) -> Result<GameOutcome, GameError> {
        Self::command(
            character,
            UserGameCommand::PlaceShip {
                coord,
                length,
                orientation,
            },
        )
        .await
    }

    pub async fn place_fleet_randomly(
        character: CharacterId,
        seed: u64,
    ) -> Result<GameOutcome, GameError> {
        Self::command(character, UserGameCommand::PlaceFleetRandomly { seed }).await
    }

    pub async fn fire(character: CharacterId, coord: Coordinate) -> Result<GameOutcome, GameError> {
        Self::command(character, UserGameCommand::Fire { coord }).await
    }

    pub async fn request_mita_turn(character: CharacterId) -> Result<GameOutcome, GameError> {
        Self::command(character, UserGameCommand::RequestMitaTurn).await
    }

    pub async fn set_auto_reactions(
        character: CharacterId,
        enabled: bool,
    ) -> Result<GameOutcome, GameError> {
        Self::command(character, UserGameCommand::SetAutoReactions(enabled)).await
    }

    pub async fn close(character: CharacterId) -> Result<GameOutcome, GameError> {
        Self::command(character, UserGameCommand::Close).await
    }

    pub async fn view(character: CharacterId) -> Result<GameReceipt, GameError> {
        let bindings = crate::runtime::current().map_err(|_| GameError::Unavailable)?;
        bindings.games.view(character).await
    }
}
