#[cfg(feature = "rune-ui")]
pub use seabattle_core_acceptance::contracts::game as game_contract;
#[cfg(not(feature = "rune-ui"))]
#[allow(dead_code)]
#[path = "../../src/bin/desktop-common/contracts/game.rs"]
pub mod game_contract;
mod seabattle;
mod seabattle_core_acceptance;
mod seabattle_history_restart;
mod seabattle_reference_acceptance;
mod desktop_common {
    pub mod contracts {
        pub use crate::game_contract as game;
    }
}

mod rune_games_feature;

#[path = "../support/core_runtime.rs"]
mod core_runtime;
