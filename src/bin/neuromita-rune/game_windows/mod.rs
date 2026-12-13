//! Independent native windows render projections from the single desktop game owner.
mod chess;
mod owner;
pub(super) use owner::GameUi;
use owner::{ChessUi, SeaBattleUi};
mod sea_battle;
#[cfg(test)]
mod tests;
use super::{settings_kit as sk, state::State, theme::*};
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
pub(super) struct WindowPolicy {
    locale: LocaleId,
    ready: bool,
    chess_start: bool,
    sea_start: bool,
}
impl WindowPolicy {
    pub(super) fn from_state(s: &State) -> Self {
        Self {
            locale: s.locale.clone(),
            ready: s.engine_live(),
            chess_start: s.permits_game_start(GameId::Chess),
            sea_start: s.permits_game_start(GameId::SeaBattle),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct GamePolicy {
    locale: LocaleId,
    ready: bool,
    start: bool,
}
impl WindowPolicy {
    fn for_kind(&self, kind: Kind) -> GamePolicy {
        GamePolicy { locale: self.locale.clone(), ready: self.ready, start: match kind {
            Kind::Chess => self.chess_start, Kind::SeaBattle => self.sea_start,
        }}
    }
}

#[derive(PartialEq, Eq)]
enum GameView {
    Chess(ChessUi),
    SeaBattle(SeaBattleUi),
}
struct Snapshot {
    policy: GamePolicy,
    game: GameView,
}
impl Snapshot {
    fn kind(&self) -> Kind {
        match &self.game { GameView::Chess(_) => Kind::Chess, GameView::SeaBattle(_) => Kind::SeaBattle }
    }
    fn matches(&self, policy: &GamePolicy, chess: &ChessUi, sea: &SeaBattleUi) -> bool {
        &self.policy == policy && match &self.game {
            GameView::Chess(current) => current == chess,
            GameView::SeaBattle(current) => current == sea,
        }
    }
    fn new(kind: Kind, policy: GamePolicy, chess: &ChessUi, sea: &SeaBattleUi) -> Self {
        Self { policy, game: match kind {
            Kind::Chess => GameView::Chess(chess.clone()), Kind::SeaBattle => GameView::SeaBattle(sea.clone()),
        }}
    }
}
struct Publication {
    revision: u64,
    snapshot: Snapshot,
}

// A revision belongs to one native window, not to the aggregate desktop game state.
struct Observation {
    kind: Kind,
    last: Option<Arc<Publication>>,
}
impl Observation {
    fn new(kind: Kind) -> Self { Self { kind, last: None } }
    fn publish(&mut self, policy: &WindowPolicy, chess: &ChessUi, sea: &SeaBattleUi) -> Option<Arc<Publication>> {
        let policy = policy.for_kind(self.kind);
        if self.last.as_ref().is_some_and(|p| p.snapshot.matches(&policy, chess, sea)) { return None; }
        let revision = self.last.as_ref().map_or(1, |p| p.revision.checked_add(1).expect("game projection revision exhausted"));
        let next = Arc::new(Publication { revision, snapshot: Snapshot::new(self.kind, policy, chess, sea) });
        self.last = Some(next.clone());
        Some(next)
    }
    fn accepts(&self, revision: u64) -> bool {
        self.last.as_ref().is_some_and(|p| p.revision == revision)
    }
}

pub(super) struct GameWindow {
    publication: Arc<Publication>,
    catalog: Localizer,
    sink: Option<Arc<dyn Fn(Kind, u64, Intent) + Send + Sync>>,
}
impl GameWindow {
    fn empty(kind: Kind) -> Self {
        let snapshot = Snapshot::new(kind, GamePolicy { locale: LocaleId::russian(), ready: false, start: false }, &ChessUi::default(), &SeaBattleUi::default());
        Self { publication: Arc::new(Publication { revision: 0, snapshot }), catalog: Localizer::bundled(neuromita::localization::FallbackPolicy::EnglishThenSource).expect("bundled locales"), sink: None }
    }
    fn kind(&self) -> Kind { self.publication.snapshot.kind() }
    fn policy(&self) -> &GamePolicy { &self.publication.snapshot.policy }
    fn chess(&self) -> &ChessUi {
        let GameView::Chess(ui) = &self.publication.snapshot.game else { unreachable!("chess view on sea-battle window") }; ui
    }
    fn sea_battle(&self) -> &SeaBattleUi {
        let GameView::SeaBattle(ui) = &self.publication.snapshot.game else { unreachable!("sea-battle view on chess window") }; ui
    }
    pub(super) fn send(&self, intent: Intent) {
        if let Some(sink) = &self.sink { sink(self.kind(), self.publication.revision, intent); }
    }
    fn receive(&mut self, next: Arc<Publication>) -> bool {
        if next.snapshot.kind() != self.kind() || next.revision <= self.publication.revision { return false; }
        self.publication = next;
        true
    }
    fn t(&self, text: LocalizedText) -> String { self.catalog.resolve(&self.policy().locale, &text).unwrap_or_else(|_|text.source().to_owned()) }
    #[cfg(test)]
    pub(super) fn test(kind: Kind, s: &State, sink: impl Fn(Kind,u64,Intent)+Send+Sync+'static) -> Self {
        let mut window = Self::empty(kind);
        window.catalog = s.catalog.clone();
        window.sink = Some(Arc::new(sink));
        window.observe_state(s);
        window
    }
    #[cfg(test)]
    pub(super) fn observe_state(&mut self, s: &State) -> bool {
        let kind = self.kind();
        let next = s.game_windows.as_ref().expect("test must register game windows").slots[kind.index()].observation.last.clone().expect("test must publish initial game observation");
        self.receive(next)
    }
}
fn local(s:&GameWindow,ru:&str,en:&str)->String{if s.policy().locale.as_str()=="ru"{ru.into()}else{en.into()}}
fn t(s:&GameWindow,id:&str,ru:&str)->String{s.t(i18n(id,ru))}
fn note(s:&GameWindow,ru:&str,en:&str)->El{sk::hint(local(s,ru,en))}
fn button(_: &GameWindow,key:&str,title:String,enabled:bool,action:impl Fn(&mut GameWindow)+'static)->El{
    sk::button_enabled(key,title,None,false,enabled, std::convert::identity).on_press(move|s:&mut GameWindow|if enabled{action(s)}).build()
}

pub(super) fn view(s:&GameWindow,_:&mut Cx<GameWindow>)->El {
    let (ru,en)=s.kind().title();
    let body=match s.kind() {Kind::Chess=>chess::view(s),Kind::SeaBattle=>sea_battle::view(s)};
    col().key("native-game-window").w_full().h_full().padding(20.0).gap(12.0).fill(c(BACKGROUND))
        .child(row().w_full().items_center().gap(10.0).child(label(local(s,ru,en),24.0,750.0,TEXT).grow(1.0)).child(sk::button_enabled("game-window-hide",local(s,"Закрыть окно","Close window"),None,false,true, std::convert::identity).on_press(|_:&mut GameWindow,tx: &mut rune::Tx|tx.close_window()).build()))
        .child(divider())
        .child(col().key("native-game-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(body))
}

struct WindowSlot {
    handle: AppHandle<GameWindow>,
    observation: Observation,
}
pub(super) struct Windows {
    slots: [WindowSlot; 2],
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
            handle.update_if(move|window,_|{
                window.sink=Some(Arc::new(move|kind,revision,intent|main.update_if(move|s,_|s.game_intent_fenced(kind,revision,intent))));
                false
            });
            WindowSlot { handle, observation: Observation::new(kind) }
        };
        Self{slots:[create(Kind::Chess,"chess","NeuroMita · Chess",(620.0,730.0),(520.0,550.0)),create(Kind::SeaBattle,"sea-battle","NeuroMita · Sea Battle",(800.0,650.0),(730.0,490.0))]}
    }
    fn sync(&mut self, kind: Option<Kind>, policy: &WindowPolicy, chess: &ChessUi, sea: &SeaBattleUi) {
        for slot in &mut self.slots {
            if kind.is_some_and(|kind| kind != slot.observation.kind) { continue; }
            if let Some(next) = slot.observation.publish(policy, chess, sea) {
                slot.handle.update_if(move |window, _| window.receive(next));
            }
        }
    }
    fn accepts(&self, kind: Kind, revision: u64) -> bool {
        self.slots[kind.index()].observation.accepts(revision)
    }
    #[cfg(test)]
    pub(super) fn revision(&self, kind: Kind) -> u64 {
        self.slots[kind.index()].observation.last.as_ref().map_or(0, |p| p.revision)
    }
    #[cfg(test)]
    pub(super) fn attach_fixture(state: &mut State) {
        let mut app = App::new(AppSpec::new("Game test", (1000.0, 800.0), State::fixture, super::view));
        let main = app.handle();
        state.game_windows = Some(Self::register(&mut app, main, &[]));
        state.sync_game_windows();
    }
}
impl State {
    pub(super) fn permits_game_start(&self, game: GameId) -> bool {
        self.engine_live() && self.settings.as_ref().is_some_and(|settings| {
            settings.values.minigames.permits_start(game, self.games_ui.link_sessions.is_some_and(|n| n != 0))
        })
    }
    pub(super) fn sync_game_windows(&mut self) { self.sync_game_projection(None); }
    pub(super) fn sync_game_window(&mut self, kind: Kind) { self.sync_game_projection(Some(kind)); }
    fn sync_game_projection(&mut self, kind: Option<Kind>) {
        if self.game_windows.is_none() { return; }
        let policy = WindowPolicy::from_state(self);
        self.game_windows.as_mut().unwrap().sync(kind, &policy, &self.games_ui.chess, &self.games_ui.sea_battle);
    }
    pub(super) fn open_game(&mut self,kind:Kind) {
        if !self.engine_live()||self.selection.is_none(){return;}
        match kind {Kind::Chess=>self.chess_action(ChessAction::Inspect),Kind::SeaBattle=>self.sea_battle_action(None)};
        self.sync_game_window(kind);
        if let Some(windows)=&self.game_windows {windows.slots[kind.index()].handle.open();}
    }
    pub(super) fn game_intent_fenced(&mut self,kind:Kind,revision:u64,intent:Intent) -> bool {
        if !self.game_windows.as_ref().is_some_and(|w|w.accepts(kind,revision)) { return false; }
        let previous_error = self.error.clone();
        self.game_intent(kind,intent);
        self.sync_game_window(kind);
        // Only dispatch failure/clearing of the shared error is visible to the main window.
        previous_error != self.error
    }
    fn game_intent(&mut self,kind:Kind,intent:Intent) {
        if !self.engine_live(){return;}
        match kind {
            Kind::Chess if !self.games_ui.chess.pending=>match intent {
                Intent::Chess(action)=>self.chess_action(action),Intent::Square(square)=>self.chess_square(square),
                Intent::White(value)=>self.games_ui.chess.white=value,Intent::Difficulty(value)=>self.games_ui.chess.difficulty=value,
                Intent::Promotion(value)=>self.games_ui.chess.promotion=value,_=>{},
            },
            Kind::SeaBattle if !self.games_ui.sea_battle.pending=>match intent {
                Intent::Sea(action)=>self.sea_battle_action(Some(action)),Intent::Length(length)=>self.games_ui.sea_battle.length=length,
                Intent::Orientation(value)=>self.games_ui.sea_battle.orientation=value,Intent::Auto=>self.games_ui.sea_battle.auto_reactions=!self.games_ui.sea_battle.auto_reactions,_=>{},
            },_=>{},
        }
    }
}
