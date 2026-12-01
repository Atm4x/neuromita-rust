//! PyQt ImageWidget and ImageSeriesWidget counterparts.
use super::local;
use crate::desktop::{sandbox_thumbnails::ThumbnailKey, settings_kit as sk, state::State, theme::*};
use neuromita::{presentation::ConversationSnapshot, timeline::domain::{MessageRole, ProjectedMessage, TimelineMessagePart, parse_message_content}};
use rune::{El, SurfaceFit, col, el, row};

pub(super) fn images(message: &ProjectedMessage) -> Vec<ThumbnailKey> {
    message.fields.get("content").and_then(|v| parse_message_content(v).ok()).unwrap_or_default()
        .into_iter().enumerate().filter_map(|(part,value)| match value {
            TimelineMessagePart::Image{asset} => Some(ThumbnailKey{event:message.event_id,part,asset}),
            _ => None,
        }).collect()
}

pub(super) fn tile(s:&State,snapshot:&ConversationSnapshot,key:ThumbnailKey,series:bool) -> El {
    let cached=s.sandbox_ui.messages.thumbnails.get(&key);
    let image=cached.and_then(|v|v.as_ref().ok());
    let dimensions=if series { [128.0,80.0] } else if let Some([w,h])=image.and_then(|img|img.intrinsic_size()) {
        let scale=(360.0/w).min(400.0/h).min(1.0);
        [(w*scale).max(1.0),(h*scale).max(1.0)]
    } else {[240.0,140.0]};
    let id=key.event;let part=key.part;let origin=s.origin();let selection=snapshot.selection;
    let failed=cached.is_some_and(|v|v.is_err()) || image.is_some_and(|img|img.error().is_some());
    let mut tile=el().key(format!("sandbox-attachment-{}-{part}",id.0)).size(dimensions[0],dimensions[1])
        .min_w(0.0).shrink().radius(6.0).clip_rounded(6.0).fill(c("#00000026")).center()
        .role("button").focusable(s.sandbox_live()).help(local(s,"Открыть изображение","Open image"))
        .on_visible(move |s:&mut State,visible,_|s.sandbox_thumbnail_visibility(origin,selection,key.clone(),visible))
        .on_press(move |s:&mut State|if s.origin()==origin && s.conversation.as_ref().is_some_and(|v|v.selection==selection) {s.sandbox_open_image(id,part)});
    if let Some(image)=image.filter(|img|img.is_ready()&&img.error().is_none()) {
        tile=tile.pixels_fit(image.pixels(),SurfaceFit::Fit);
    } else {
        tile=tile.child(col().gap(4.0).items_center().padding(4.0)
            .child(sk::glyph(if failed {'\u{f071}'}else{'\u{f03e}'},18.0,if failed{DANGER}else{MUTED}))
            .child(label(if failed{local(s,"Ошибка загрузки","Load error")}else{local(s,"Загрузка…","Loading…")},11.0,550.0,if failed{DANGER}else{MUTED}).wrap()));
    }
    tile
}

pub(super) fn series_card(s:&State,snapshot:&ConversationSnapshot,message:&ProjectedMessage,keys:Vec<ThumbnailKey>) -> El {
    let id=message.event_id;let origin=s.origin();let selection=snapshot.selection;
    let expanded=s.sandbox_ui.messages.series_expanded(id);
    let title=format!("{} · {} {}",local(s,"Серия изображений","Image sequence"),keys.len(),local(s,"кадров","frames"));
    let header=row().key(format!("sandbox-image-series-toggle-{}",id.0)).w_full().min_h(24.0).gap(6.0).items_center()
        .role("button").focusable(true).expanded(expanded).label(&title)
        .child(sk::glyph(if expanded{'\u{f0d7}'}else{'\u{f0da}'},11.0,"#e0cbe9"))
        .child(label(title,12.0,700.0,"#e0cbe9").wrap())
        .on_press_tx(move|s:&mut State,tx|{
            if s.origin()==origin && s.conversation.as_ref().is_some_and(|v|v.selection==selection&&v.messages.iter().any(|m|m.event_id==id)) {
                tx.keep_on_screen(&format!("sandbox-image-series-toggle-{}",id.0));
                s.sandbox_ui.messages.toggle_series(id);
                s.queue_thumbnail();
            }
        });
    let mut card=col().key(format!("sandbox-image-series-{}",id.0)).w_full().max_w(600.0).min_w(0.0).shrink()
        .padding(10.0).gap(6.0).radius(10.0).fill(c("#292431")).border(1.0,c("#665878")).child(header);
    if expanded {
        let frames=row().gap(8.0).children(keys.into_iter().enumerate().map(|(i,key)|{
            col().w(128.0).gap(4.0).items_center().child(tile(s,snapshot,key,true))
                .child(label((i+1).to_string(),11.0,500.0,"#e4dce9"))
        }));
        card=card.child(col().key(format!("sandbox-image-series-strip-{}",id.0)).w_full().min_w(0.0).h(110.0).scroll_x().child(frames));
    }
    card
}

pub(super) fn series(s:&State,snapshot:&ConversationSnapshot,message:&ProjectedMessage,keys:Vec<ThumbnailKey>) -> El {
    let card=series_card(s,snapshot,message,keys);
    let line=row().w_full().gap(8.0).py(4.0);
    match message.role {
        MessageRole::User=>line.pr(44.0).child(spacer()).child(card),
        MessageRole::Assistant=>line.pl(44.0).child(card).child(spacer()),
        MessageRole::System=>line.child(spacer()).child(card).child(spacer()),
    }
}
