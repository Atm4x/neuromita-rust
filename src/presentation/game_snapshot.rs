use crate::games::{GamePosition, GameProjection, GameReceipt, chess::ChessProjection};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSnapshot {
    pub position: GamePosition,
    pub chess: Option<Box<ChessProjection>>,
    pub sea_battle: Option<GameProjection>,
}

impl From<GameReceipt> for GameSnapshot {
    fn from(receipt: GameReceipt) -> Self {
        Self {
            position: receipt.position(),
            chess: receipt.chess.map(Box::new),
            sea_battle: receipt.view,
        }
    }
}
