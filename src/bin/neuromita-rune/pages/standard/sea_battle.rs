use super::{button, local, note, sk, State, El, col, el, row, character_definition};
use super::super::super::theme::*;
use neuromita::games::{GameProjection, UserGameCommand, seabattle::{Coordinate, Orientation, Phase, Side}};

fn board(s: &State, game: &GameProjection, own: bool, ready: bool) -> El {
    let ui = &s.standard_ui.sea_battle;
    let cells = if own { &game.own_board } else { &game.opponent_board };
    let title = if own { local(s,"Ваше поле","Your board") } else { local(s,"Поле Миты","Mita's board") };
    let key = if own { "own" } else { "opponent" };
    let mut grid = col().gap(2.0).child(row().gap(2.0).child(el().size(22.0,22.0)).children(('A'..='J').map(|letter|el().size(23.0,22.0).center().child(label(letter.to_string(),11.0,500.0,MUTED)))));
    for (y, line) in cells.iter().enumerate() {
        let mut r = row().gap(2.0).child(el().size(22.0,23.0).center().child(label((y+1).to_string(),11.0,500.0,MUTED)));
        for (x, cell) in line.chars().enumerate() {
            let Some(coord) = Coordinate::new(x as u8,y as u8) else { continue; };
            let (fill, mark) = match cell { 'S' => ("#586683", ""), 'H' => ("#974B6C", "×"), 'X' => ("#703347", "×"), 'M' => (CONTROL,"·"), _ => ("#242B42", "") };
            let active = ready && cell == '.' && if own { game.phase == Phase::Placement && game.remaining.contains(&ui.length) } else { game.phase == Phase::Battle && game.your_turn };
            let command = if own { UserGameCommand::PlaceShip { coord, length: ui.length, orientation: ui.orientation } } else { UserGameCommand::Fire { coord } };
            r = r.child(el().key(format!("sea-{key}-{coord}")).size(23.0,23.0).radius(3.0).fill(c(fill)).border(1.0,c(BORDER)).center()
                .role("button").label(format!("{title} {coord} {cell}")).focusable(active).disabled(!active).hover_fill(c(if active {ACCENT_SOFT} else {fill}))
                .child(label(mark,15.0,700.0,TEXT)).on_press(move |s:&mut State| if active {s.sea_battle_action(Some(command.clone()));}));
        }
        grid = grid.child(r);
    }
    col().key(format!("sea-board-{key}")).gap(6.0).child(sk::ink(title)).child(grid)
}

pub(super) fn view(s: &State) -> El {
    let ui = &s.standard_ui.sea_battle;
    let ready = s.engine_live() && !ui.pending;
    let mut body = col().key("sea-battle-panel").w_full().gap(10.0)
        .child(button(s,"sea-open",local(s,"Открыть морской бой","Open Sea Battle"),ready && s.selection.is_some(),|s|s.sea_battle_action(None)));
    if let Some(id) = ui.character {
        body = body.child(sk::value_row(local(s,"Персонаж","Character"),s.t(character_definition(id).name)));
    }
    if ui.pending {body = body.child(note(s,"Ожидание владельца игры…","Waiting for game owner…"));}
    if let Some(error) = &ui.error {body = body.child(label(error,12.0,400.0,DANGER).wrap());}
    let Some(view) = &ui.view else {return body;};
    let Some(game) = &view.board else {
        if view.key.is_some() {return body.child(note(s,"Сначала завершите шахматную партию этого персонажа.","Close this character's chess match first."));}
        return body.child(row().w_full().items_center().gap(8.0)
            .child(sk::ink(local(s,"Автоматический ход Миты","Automatically request Mita's turn")).grow(1.0).wrap())
            .child(sk::switch_control("sea-auto",local(s,"Автоматический ход Миты","Automatically request Mita's turn"),ui.auto_reactions,ready,|s|s.standard_ui.sea_battle.auto_reactions=!s.standard_ui.sea_battle.auto_reactions)))
            .child(button(s,"sea-start",local(s,"Новая партия","New match"),ready,|s|s.sea_battle_action(Some(UserGameCommand::Start{auto_reactions:s.standard_ui.sea_battle.auto_reactions}))));
    };
    let status = match game.phase {
        Phase::Placement => local(s,"Расстановка кораблей","Ship placement"),
        Phase::Battle if game.your_turn => local(s,"Ваш ход","Your turn"),
        Phase::Battle => local(s,"Ход Миты","Mita's turn"),
        Phase::GameOver if game.winner==Some(Side::Player) => local(s,"Вы выиграли","You won"),
        Phase::GameOver => local(s,"Мита выиграла","Mita won"),
    };
    body = body.child(sk::status_pill("sea-phase",status,if game.your_turn {SUCCESS}else{MUTED}));
    if let Some(status) = &game.status {body=body.child(sk::hint(status));}
    body=body.child(row().w_full().gap(16.0).scroll_x().child(board(s,game,true,ready)).child(board(s,game,false,ready)));
    if game.phase==Phase::Placement && !game.remaining.is_empty() {
        body=body.child(sk::ink(local(s,"Ваши корабли","Your ships")))
            .child(row().gap(6.0).children((1..=4u8).rev().map(|length| {
                let count=game.remaining.iter().filter(|v|**v==length).count();
                sk::button_enabled(&format!("sea-length-{length}"),format!("{length} × {count}"),None,ui.length==length,ready&&count>0)
                    .on_press(move |s:&mut State|s.standard_ui.sea_battle.length=length)
            })))
            .child(row().gap(6.0).children([(Orientation::Horizontal,"H","Горизонтально","Horizontal"),(Orientation::Vertical,"V","Вертикально","Vertical")].into_iter().map(|(orientation,key,ru,en)| {
                sk::button_enabled(&format!("sea-orientation-{key}"),local(s,ru,en),None,ui.orientation==orientation,ready)
                    .on_press(move |s:&mut State|s.standard_ui.sea_battle.orientation=orientation)
            })))
            .child(button(s,"sea-random",local(s,"Случайная расстановка","Random placement"),ready,|s|s.sea_battle_action(Some(UserGameCommand::PlaceFleetRandomly{seed:uuid::Uuid::new_v4().as_u128() as u64}))));
    }
    let manual=game.phase==Phase::Placement && game.remaining.is_empty() || game.phase==Phase::Battle && !game.your_turn;
    body.child(row().w_full().gap(8.0).items_center().child(sk::ink(local(s,"Автоматический ход Миты","Automatically request Mita's turn")).grow(1.0).wrap())
        .child(sk::switch_control("sea-auto",local(s,"Автоматический ход Миты","Automatically request Mita's turn"),game.auto_reactions,ready&&game.phase!=Phase::GameOver,|s|if let Some(game)=s.standard_ui.sea_battle.view.as_ref().and_then(|v|v.board.as_ref()){s.sea_battle_action(Some(UserGameCommand::SetAutoReactions(!game.auto_reactions)));})))
        .child(row().gap(8.0)
            .children(manual.then(||button(s,"sea-request-mita",local(s,"Ходи, Мита","Mita, your move"),ready,|s|s.sea_battle_action(Some(UserGameCommand::RequestMitaTurn)))))
            .child(button(s,"sea-close",local(s,"Завершить партию","Close match"),ready,|s|s.sea_battle_action(Some(UserGameCommand::Close)))))
}
