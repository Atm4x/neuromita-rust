//! Independent native windows render projections from the single desktop game owner.
mod chess;
mod sea_battle;
use super::{settings_kit as sk, standard_state::{ChessUi, SeaBattleUi}, state::State, theme::*};
use neuromita::{games::{GameId, UserGameCommand, chess::ChessDifficulty, seabattle::Orientation}, localization::{LocaleId, LocalizedText, Localizer, i18n}, presentation::ChessAction};
use rune::{App, AppHandle, AppSpec, Cx, El, ScrollSpec, WindowOptions, WindowSpec, col, row};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind { Chess, SeaBattle }
impl Kind {
    fn index(self) -> usize { match self { Self::Chess => 0, Self::SeaBattle => 1 } }
    fn title(self) -> (&'static str, &'static str) { match self { Self::Chess => ("Шахматы", "Chess"), Self::SeaBattle => ("Морской бой", "Sea Battle") } }
}

pub(super) enum Intent {
    Chess(ChessAction), Square(String), White(bool), Difficulty(ChessDifficulty), Promotion(String),
    Sea(UserGameCommand), Length(u8), Orientation(Orientation), Auto,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Snapshot {
    locale: LocaleId,
    ready: bool,
    chess_start: bool,
    sea_start: bool,
    chess: ChessUi,
    sea_battle: SeaBattleUi,
}
impl Snapshot {
    pub(super) fn from_state(s: &State) -> Self {
        Self { locale: s.locale.clone(), ready: s.engine_live(), chess_start: s.permits_game_start(GameId::Chess), sea_start: s.permits_game_start(GameId::SeaBattle), chess: s.standard_ui.chess.clone(), sea_battle: s.standard_ui.sea_battle.clone() }
    }
}

pub(super) struct GameWindow {
    kind: Kind,
    snapshot: Snapshot,
    catalog: Localizer,
    revision: u64,
    sink: Option<Arc<dyn Fn(Kind, u64, Intent) + Send + Sync>>,
}
impl GameWindow {
    fn empty(kind: Kind) -> Self {
        Self { kind, snapshot: Snapshot { locale: LocaleId::russian(), ready:false, chess_start:false, sea_start:false, chess:Default::default(), sea_battle:Default::default() }, catalog:Localizer::bundled(neuromita::localization::FallbackPolicy::EnglishThenSource).expect("bundled locales"), revision:0, sink:None }
    }
    pub(super) fn send(&self, intent: Intent) { if let Some(sink) = &self.sink { sink(self.kind,self.revision,intent); } }
    fn t(&self, text: LocalizedText) -> String { self.catalog.resolve(&self.snapshot.locale,&text).unwrap_or_else(|_|text.source().to_owned()) }
    #[cfg(test)]
    pub(super) fn test(kind: Kind, s: &State, sink: impl Fn(Kind,u64,Intent)+Send+Sync+'static) -> Self {
        Self { kind, snapshot:Snapshot::from_state(s),catalog:s.catalog.clone(),revision:0,sink:Some(Arc::new(sink)) }
    }
    #[cfg(test)]
    pub(super) fn observe(&mut self, snapshot: Snapshot) { self.snapshot=snapshot; }
}
fn local(s:&GameWindow,ru:&str,en:&str)->String{if s.snapshot.locale.as_str()=="ru"{ru.into()}else{en.into()}}
fn t(s:&GameWindow,id:&str,ru:&str)->String{s.t(i18n(id,ru))}
fn note(s:&GameWindow,ru:&str,en:&str)->El{sk::hint(local(s,ru,en))}
fn button(_: &GameWindow,key:&str,title:String,enabled:bool,action:impl Fn(&mut GameWindow)+'static)->El{
    sk::button_enabled(key,title,None,false,enabled).on_press(move|s:&mut GameWindow|if enabled{action(s)})
}

pub(super) fn view(s:&GameWindow,_:&mut Cx<GameWindow>)->El {
    let (ru,en)=s.kind.title();
    let body=match s.kind {Kind::Chess=>chess::view(s),Kind::SeaBattle=>sea_battle::view(s)};
    col().key("native-game-window").w_full().h_full().padding(20.0).gap(12.0).fill(c(BACKGROUND))
        .child(row().w_full().items_center().gap(10.0).child(label(local(s,ru,en),24.0,750.0,TEXT).grow(1.0)).child(sk::button_enabled("game-window-hide",local(s,"Закрыть окно","Close window"),None,false,true).on_press(|_:&mut GameWindow,tx: &mut rune::Tx|tx.close_window())))
        .child(divider())
        .child(col().key("native-game-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(body))
}

pub(super) struct Windows {
    handles: [AppHandle<GameWindow>;2],
    last: Option<Snapshot>,
    revision: u64,
}
impl Windows {
    pub(super) fn register(app:&mut App<State>,main:AppHandle<State>,fonts:&'static [&'static [u8]])->Self {
        let mut create=|kind:Kind,key:&str,title:&'static str,size:(f32,f32),minimum:(f32,f32)| {
            let init:fn()->GameWindow=match kind {Kind::Chess=>||GameWindow::empty(Kind::Chess),Kind::SeaBattle=>||GameWindow::empty(Kind::SeaBattle)};
            let mut spec=AppSpec::new(title,size,init,view);
            spec.fonts=fonts;spec.min_size=Some(minimum);
            spec.families=("Segoe UI Variable, Segoe UI, Arial, Arimo, Liberation Sans, Inter","ui-monospace");
            let (handle,_)=app.window(WindowSpec::new(key,spec).options(WindowOptions::default().visible(false)));
            let main=main.clone();
            handle.update(move|window,_|window.sink=Some(Arc::new(move|kind,revision,intent|main.update(move|s,_|s.game_intent_fenced(kind,revision,intent)))));
            handle
        };
        Self{handles:[create(Kind::Chess,"chess","NeuroMita · Chess",(620.0,730.0),(520.0,550.0)),create(Kind::SeaBattle,"sea-battle","NeuroMita · Sea Battle",(800.0,650.0),(730.0,490.0))],last:None,revision:0}
    }
    fn sync(&mut self,snapshot:Snapshot) {
        if self.last.as_ref()==Some(&snapshot){return;}
        self.revision=self.revision.wrapping_add(1);
        self.last=Some(snapshot.clone());
        for handle in &self.handles {let snapshot=snapshot.clone();let revision=self.revision;handle.update(move|window,_|{window.snapshot=snapshot;window.revision=revision;});}
    }
}
impl State {
    pub(super) fn permits_game_start(&self, game: GameId) -> bool {
        self.engine_live() && self.settings.as_ref().is_some_and(|settings| {
            settings.values.minigames.permits_start(game, self.game_sessions.is_some_and(|n| n != 0))
        })
    }
    pub(super) fn sync_game_windows(&mut self) {
        if self.game_windows.is_none(){return;}
        let snapshot=Snapshot::from_state(self);
        self.game_windows.as_mut().unwrap().sync(snapshot);
    }
    pub(super) fn open_game(&mut self,kind:Kind) {
        if !self.engine_live()||self.selection.is_none(){return;}
        match kind {Kind::Chess=>self.chess_action(ChessAction::Inspect),Kind::SeaBattle=>self.sea_battle_action(None)};
        self.sync_game_windows();
        if let Some(windows)=&self.game_windows {windows.handles[kind.index()].open();}
    }
    fn game_intent_fenced(&mut self,kind:Kind,revision:u64,intent:Intent) {
        if self.game_windows.as_ref().is_some_and(|w|w.revision==revision){self.game_intent(kind,intent);}
        self.sync_game_windows();
    }
    pub(super) fn game_intent(&mut self,kind:Kind,intent:Intent) {
        if !self.engine_live(){return;}
        match kind {
            Kind::Chess if !self.standard_ui.chess.pending=>match intent {
                Intent::Chess(action)=>self.chess_action(action),Intent::Square(square)=>self.chess_square(square),
                Intent::White(value)=>self.standard_ui.chess.white=value,Intent::Difficulty(value)=>self.standard_ui.chess.difficulty=value,
                Intent::Promotion(value)=>self.standard_ui.chess.promotion=value,_=>{},
            },
            Kind::SeaBattle if !self.standard_ui.sea_battle.pending=>match intent {
                Intent::Sea(action)=>self.sea_battle_action(Some(action)),Intent::Length(length)=>self.standard_ui.sea_battle.length=length,
                Intent::Orientation(value)=>self.standard_ui.sea_battle.orientation=value,Intent::Auto=>self.standard_ui.sea_battle.auto_reactions=!self.standard_ui.sea_battle.auto_reactions,_=>{},
            },_=>{},
        }
    }
}
