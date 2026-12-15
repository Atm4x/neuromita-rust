//! UI-only game projections and commands. The game rules and durable sessions stay in Core.
use crate::desktop_common::contracts::{Command, SeaBattleView};
use neuromita::{character::CharacterId, games::{UserGameCommand, chess::{ChessDifficulty, ChessProjection, ChessResult}, seabattle::Orientation}, presentation::ChessAction};
use super::State;

#[derive(Clone, PartialEq, Eq)]
pub(in crate::desktop) struct ChessUi {
    pub character:Option<CharacterId>, pub pending:bool, pub game:Option<Box<ChessProjection>>, pub error:Option<String>,
    pub white:bool,pub difficulty:ChessDifficulty,pub selected:Option<String>,pub promotion:String,
}
impl Default for ChessUi {fn default()->Self{Self{character:None,pending:false,game:None,error:None,white:true,difficulty:ChessDifficulty::Medium,selected:None,promotion:"q".into()}}}
#[derive(Clone, PartialEq, Eq)]
pub(in crate::desktop) struct SeaBattleUi {
    pub character: Option<CharacterId>,
    pub view: Option<SeaBattleView>,
    pub pending: bool,
    pub error: Option<String>,
    pub length: u8,
    pub orientation: Orientation,
    pub auto_reactions: bool,
}
impl Default for SeaBattleUi {
    fn default() -> Self {
        Self { character: None, view: None, pending: false, error: None, length: 4, orientation: Orientation::Horizontal, auto_reactions: true }
    }
}

#[derive(Default)]
pub(in crate::desktop) struct GameUi {
    pub link_sessions: Option<usize>,
    pub chess: ChessUi,
    pub sea_battle: SeaBattleUi,
}
impl GameUi {
    pub(in crate::desktop) fn interrupted(&mut self, error: &str) {
        self.link_sessions = None;
        if self.chess.pending { self.chess.error = Some(error.into()); }
        self.chess.pending = false;
        self.sea_battle = SeaBattleUi::default();
    }
    pub(in crate::desktop) fn observe_chess(&mut self, result: Result<Option<Box<ChessProjection>>, String>) -> bool {
        let ui = &mut self.chess;
        let changed = ui.pending || ui.selected.is_some() || match &result {
            Ok(game) => ui.game != *game || ui.error.is_some(),
            Err(error) => ui.error.as_ref() != Some(error),
        };
        ui.pending = false;
        ui.selected = None;
        match result {
            Ok(game) => { ui.game = game; ui.error = None; }
            Err(error) => ui.error = Some(error),
        }
        changed
    }
    pub(in crate::desktop) fn observe_sea_battle(&mut self, id: CharacterId, explicit: bool, result: Result<(SeaBattleView, Option<String>), String>) -> bool {
        let ui = &mut self.sea_battle;
        if ui.character != Some(id) { return false; }
        let completed = explicit && ui.pending;
        if explicit { ui.pending = false; }
        match result {
            Ok((view, warning)) => {
                let changed = completed || ui.view.as_ref() != Some(&view) || (explicit && ui.error != warning);
                if changed {
                    ui.view = Some(view);
                    if explicit { ui.error = warning; }
                }
                changed
            }
            Err(error) if explicit => {
                let changed = completed || ui.error.as_ref() != Some(&error);
                if changed { ui.error = Some(error); }
                changed
            }
            Err(_) => false,
        }
    }
}

impl State {
    pub fn sea_battle_action(&mut self, command: Option<UserGameCommand>) {
        if !self.engine_live() || self.games_ui.sea_battle.pending { return; }
        let id = if command.is_none() {
            let Some(selection) = self.selection else { return; };
            selection.character
        } else {
            let Some(id) = self.games_ui.sea_battle.character else { return; };
            id
        };
        let action = if let Some(command) = command {
            let Some(view) = &self.games_ui.sea_battle.view else { return; };
            Some((view.key, command))
        } else { None };
        if self.dispatch(Command::SeaBattle(id, action)) {
            let ui = &mut self.games_ui.sea_battle;
            if ui.character != Some(id) { ui.view = None; }
            ui.character = Some(id);
            ui.pending = true;
            ui.error = None;
        }
    }
    pub fn chess_action(&mut self,action:ChessAction){
        if !self.engine_live()||self.games_ui.chess.pending{return;}
        if matches!(action,ChessAction::Inspect){let Some(selection)=self.selection else{return;};self.games_ui.chess.character=Some(selection.character);self.games_ui.chess.game=None;}
        if self.games_ui.chess.character.is_none(){return;}
        if self.dispatch(Command::Chess(action)){self.games_ui.chess.pending=true;self.games_ui.chess.error=None;self.games_ui.chess.selected=None;}
    }
    pub fn chess_square(&mut self,square:String){
        let ui=&mut self.games_ui.chess;if ui.pending{return;}
        let Some(game)=&ui.game else{return;};if !game.player_turn()||game.view.result!=ChessResult::Ongoing{return;}
        if ui.selected.as_ref()==Some(&square){ui.selected=None;return;}
        if let Some(from)=ui.selected.clone(){let prefix=format!("{from}{square}");let promotion=ui.promotion.clone();if game.view.legal_uci.iter().any(|uci|uci==&prefix||uci==&format!("{prefix}{promotion}")){self.chess_action(ChessAction::Move{from,to:square,promotion});return;}}
        if game.view.legal_uci.iter().any(|uci|uci.starts_with(&square)){ui.selected=Some(square);}
    }
}
