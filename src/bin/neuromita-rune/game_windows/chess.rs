use super::{GameWindow, Intent, button, local, note, t, sk};
use super::super::theme::*;
use neuromita::{character::character_definition, games::chess::{ChessDifficulty,ChessResult,ChessSide}, presentation::ChessAction};
use rune::{El,col,el,row};

pub(super) fn view(s:&GameWindow)->El{
    let u=s.chess();let ready=s.policy().ready&&!u.pending;
    let mut body=col().key("chess-panel").w_full().gap(10.0);
    if let Some(id)=u.character{
        body=body.child(sk::value_row(local(s,"Персонаж","Character"),s.t(character_definition(id).name)).key("chess-character"))
        .child(row().key("chess-side").gap(8.0).children([(true,"chess.white","Белые"),(false,"chess.black","Чёрные")].into_iter().map(|(white,id,ru)|sk::button_enabled(&format!("game-chess-{white}"),t(s,id,ru),None,u.white==white,ready, std::convert::identity).on_press(move|s:&mut GameWindow|s.send(Intent::White(white))).build())))
        .child(row().key("chess-difficulty").gap(8.0).children([(ChessDifficulty::Easy,"chess.easy","Легко"),(ChessDifficulty::Medium,"chess.medium","Средне"),(ChessDifficulty::Hard,"chess.hard","Сложно")].into_iter().enumerate().map(|(i,(difficulty,id,ru))|sk::button_enabled(&format!("game-chess-difficulty-{i}"),t(s,id,ru),None,u.difficulty==difficulty,ready, std::convert::identity).on_press(move|s:&mut GameWindow|s.send(Intent::Difficulty(difficulty))).build())))
        .child(row().key("chess-actions").gap(8.0).child(button(s,"game-chess-new",t(s,"chess.new","Новая партия"),ready&&s.policy().start,|s|s.send(Intent::Chess(ChessAction::Start{player_white:s.chess().white,difficulty:s.chess().difficulty})))).children(u.game.is_some().then(||button(s,"game-chess-close",t(s,"chess.close","Завершить"),ready,|s|s.send(Intent::Chess(ChessAction::Close))))));
    }
    if !s.policy().start && s.policy().ready {body=body.child(note(s,"Новые партии запрещены настройками игр.","New matches are blocked by game settings.").key("chess-policy"));}
    if u.pending{body=body.child(note(s,"Ожидание владельца игры…","Waiting for game owner…").key("chess-pending"));}
    if let Some(e)=&u.error{body=body.child(label(e,12.0,400.0,DANGER).wrap().key("chess-error"));}
    if let Some(g)=&u.game{
        let status=match g.view.result{ChessResult::Ongoing if g.player_turn()=>t(s,"chess.player-turn","Ваш ход"),ChessResult::Ongoing=>t(s,"chess.engine-turn","Ход Миты"),ChessResult::Checkmate{winner} if (winner==ChessSide::White)==g.player_white=>t(s,"chess.win","Мат. Вы выиграли."),ChessResult::Checkmate{..}=>t(s,"chess.loss","Мат. Мита выиграла."),ChessResult::Draw(_)=>t(s,"chess.draw","Ничья")};
        body=body.child(sk::ink(status).key("chess-status"));
        let mut cells=col().gap(0.0);
        for y in 0..8{let mut line=row().gap(0.0);for x in 0..8{let (file,rank)=if g.player_white{(x,y)}else{(7-x,7-y)};let square=format!("{}{}",char::from(b'a'+file as u8),8-rank);let p=g.view.board[rank].as_bytes()[file] as char;let piece=match p{'K'=>"♔",'Q'=>"♕",'R'=>"♖",'B'=>"♗",'N'=>"♘",'P'=>"♙",'k'=>"♚",'q'=>"♛",'r'=>"♜",'b'=>"♝",'n'=>"♞",'p'=>"♟",_=>""};let selected=u.selected.as_ref()==Some(&square);let legal=u.selected.as_ref().is_some_and(|from|g.view.legal_uci.iter().any(|m|m.starts_with(&format!("{from}{square}"))));let active=ready&&g.player_turn()&&g.view.result==ChessResult::Ongoing;
            let title=format!("{square} {piece}");let revision=s.publication.revision;
            let tile=el().key(format!("game-square-{square}")).label(&title).size(48.0,48.0).center().fill(c(if selected{ACCENT}else if legal{"#8E657B"}else if (file+rank)%2==1{"#49415E"}else{"#D0B9CB"})).child(label(piece,28.0,400.0,if selected||(file+rank)%2==1{"#FFFFFF"}else{"#171320"}));
            line=line.child(if active{rune_kit::headless::Button::new(tile.focus_ring(2.0,1.0,c(ACCENT_HOVER))).label(title).on_press(move|s:&mut GameWindow|if s.publication.revision==revision{s.send(Intent::Square(square.clone()))}).build()}else{tile});
        }cells=cells.child(line);}
        body=body.child(row().key("chess-board").w_full().justify_center().child(cells)).child(row().key("chess-promotion").gap(8.0).items_center().child(sk::ink(t(s,"chess.promotion","Превращение пешки"))).children(["q","r","b","n"].into_iter().map(|p|sk::button_enabled(&format!("game-promotion-{p}"),p.to_uppercase(),None,u.promotion==p,ready, std::convert::identity).on_press(move|s:&mut GameWindow|s.send(Intent::Promotion(p.into()))).build()))).child(sk::hint(g.view.history.iter().rev().take(16).rev().map(|m|m.san.as_str()).collect::<Vec<_>>().join("  ")).key("chess-history"));
    }
    body
}
