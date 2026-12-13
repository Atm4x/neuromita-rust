use super::super::{components::{header,button},state::{Page,State},theme::*};
use rune::{El,SurfaceFit,ScrollSpec,col,el,row};
fn local(s:&State,ru:&str,en:&str)->String{if s.locale.as_str()=="ru"{ru.into()}else{en.into()}}
fn picture(s:&State,image:&rune::Image)->El{
    let p=el().w_full().h_full().radius(8.0).clip_rounded(8.0).fill(c(CONTROL));
    if image.error().is_some(){p.center().child(body(local(s,"Не удалось прочитать изображение","Image could not be decoded")))}
    else if !image.is_ready(){p.center().child(body(local(s,"Загрузка…","Loading…")))}else{p.pixels_fit(image.pixels(),SurfaceFit::Fit)}
}
fn metadata(s:&State,photo:&super::super::gallery_state::Photo,image:&rune::Image)->String{
    let dimensions=image.size().map(|[w,h]|format!("{w} × {h} px")).unwrap_or_else(||local(s,"Размер неизвестен","Dimensions unavailable"));
    let date=if photo.modified==std::time::SystemTime::UNIX_EPOCH{"—".into()}else{chrono::DateTime::<chrono::Utc>::from(photo.modified).format("%d.%m.%Y %H:%M UTC").to_string()};
    format!("{dimensions} · {:.1} KiB · {}: {date}",photo.bytes as f64/1024.0,local(s,"Изменён","Modified"))
}
fn preview(s:&State,image:&rune::Image)->El{
    let u=&s.gallery_ui;
    let surface=if let Some(size)=image.size(){
        rune_kit::Stage::new(|s:&mut State|&mut s.gallery_ui.zoom,size.map(|v|v as f32),el().key("gallery-stage-image").pixels(image.pixels()))
            .grows(true).labels(local(s,"Увеличить","Zoom in"),local(s,"Уменьшить","Zoom out"),local(s,"Вписать","Fit"),local(s,"Масштаб","Zoom controls"))
            .build(&u.zoom,&super::super::settings_kit::form_kit(),rune::memo::layout_size("gallery-stage-viewport").unwrap_or([1.0,1.0]).map(|v|v.max(1.0))).key("gallery-stage")
    }else{picture(s,image).grow(1.0).min_h(0.0)};
    col().key("gallery-stage-viewport").w_full().grow(1.0).min_h(0.0).clip_rounded(8.0)
        .child(surface)
}
pub fn view(s:&State)->El{ view_impl(s,false) }
#[cfg(test)]
pub(super) const GALLERY_TEST_LAYER:rune::present::RetainedLayerId=rune::present::RetainedLayerId(0x4e4d_0002);
pub(super) fn view_impl(s:&State, _retained_probe:bool)->El{
    let u=&s.gallery_ui;
    let folder=u.directory.clone();let count=u.count();
    let epoch=s.navigation_epoch();
    let top=row().w_full().items_center().gap(8.0).child(header(s,Page::Gallery,local(s,"Снимки, сохранённые в игре","Photos saved in the game")).grow(1.0).min_w(0.0))
        .child(button("gallery-refresh",local(s,"Обновить","Refresh"), std::convert::identity).disabled(u.loading()||folder.is_none()).on_press(|s:&mut State,tx:&mut rune::Tx|if !s.refresh_resource(Page::Gallery){tx.live_only()}).build())
        .child(button("gallery-folder",local(s,"Открыть папку","Open folder"), std::convert::identity).disabled(folder.is_none()||u.folder.pending()).on_press(|s:&mut State,tx: &mut rune::Tx|s.open_gallery_folder(tx)).build());
    let mut content=col().key("page-gallery").w_full().h_full().padding(PAGE_PAD).gap(16.0).fill(c(BACKGROUND))
        .on_layout_tx(|s: &mut State, _, tx| {
            if s.page != Page::Gallery || !s.gallery_ui.set_scale(tx.scale()) { tx.live_only(); }
        }).child(top);
    if let Some(path)=&u.directory{content=content.child(label(path.display().to_string(),12.0,400.0,SUBTLE).wrap_anywhere().selectable(true));}
    if let Some((index,image))=&u.selected{
        let index=*index;
        let photo=u.photo(index).cloned();let filename=photo.as_ref().and_then(|p|p.path.file_name()).map(|p|p.to_string_lossy().into_owned()).unwrap_or_default();
        return content.child(row().gap(8.0).items_center().child(button("gallery-back",local(s,"Назад","Back"), std::convert::identity).on_press(move|s:&mut State,tx:&mut rune::Tx|if s.gallery_visible(epoch){s.gallery_ui.close_photo()}else{tx.live_only()}).build()).child(heading(filename).grow(1.0).truncate()).child(button("gallery-prev","‹".into(), std::convert::identity).disabled(if u.newest_first{index==0}else{index+1==count}).on_press(move|s:&mut State,tx:&mut rune::Tx|if s.gallery_visible(epoch){s.gallery_ui.step(-1)}else{tx.live_only()}).build()).child(button("gallery-next","›".into(), std::convert::identity).disabled(if u.newest_first{index+1==count}else{index==0}).on_press(move|s:&mut State,tx:&mut rune::Tx|if s.gallery_visible(epoch){s.gallery_ui.step(1)}else{tx.live_only()}).build()).child(button("gallery-open-file",local(s,"Открыть файл","Open file"), std::convert::identity).disabled(photo.is_none()).on_press(move|s:&mut State,tx: &mut rune::Tx|if let Some(photo)=&photo{s.open_gallery_photo(epoch,photo,tx)}else{tx.live_only()}).build()))
            .children(u.photo(index).map(|p|label(metadata(s,p,image),12.0,400.0,MUTED).key("gallery-metadata").wrap()))
            .child(preview(s,image));
    }
    content=content.child(row().w_full().gap(8.0).items_center().child(label(format!("{}: {count}",local(s,"Снимки","Photos")),13.0,600.0,MUTED).grow(1.0)).child(button("gallery-order",if u.newest_first{local(s,"Сначала новые","Newest first")}else{local(s,"Сначала старые","Oldest first")}, std::convert::identity).on_press(move|s:&mut State,tx:&mut rune::Tx|if s.gallery_visible(epoch){s.gallery_ui.newest_first=!s.gallery_ui.newest_first;s.gallery_ui.page_to(0);}else{tx.live_only()}).build()));
    let mut grid=row().w_full().gap(12.0).flex_wrap();
    for (index,image) in &u.thumbs {
        let Some(photo)=u.photo(*index)else{continue;};
        let name=photo.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let visual=col().key(photo.key()).w(196.0).gap(6.0).padding(7.0).radius(11.0)
            .fill(c(PANEL)).border(1.0,c(BORDER)).hover_fill(c(ACCENT_SOFT)).focus_ring(2.0,1.0,c(ACCENT_HOVER))
            .child(picture(s,image).h(126.0)).child(label(name.clone(),12.0,550.0,TEXT).truncate())
            .child(label(format!("{} KB",photo.bytes.div_ceil(1024)),11.0,400.0,SUBTLE));
        let expected=photo.clone();
        grid=grid.child(rune_kit::headless::Button::new(visual).label(name)
            .on_press(move|s:&mut State,tx:&mut rune::Tx|s.select_gallery_photo(epoch,&expected,tx)).build());
    }
    let body=match &u.photos{Err(e)=>label(e,13.0,400.0,DANGER).wrap(),Ok(_) if count==0=>panel().padding(24.0).child(body(if u.loading(){local(s,"Поиск снимков…","Scanning photos…")}else{local(s,"Здесь появятся снимки, сделанные в Unity.","Photos taken in Unity will appear here.")})),_=>grid};
    let viewport=col().key("gallery-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(body);
    #[cfg(test)]
    let viewport=if _retained_probe && !u.loading() && !u.thumbs.is_empty() && u.thumbs.iter().all(|(_,i)|i.is_ready()&&!i.is_animated()) {
        viewport.retained_layer(rune::present::RetainedLayerSpec::new(GALLERY_TEST_LAYER)
            .with_scroll(rune::present::ScrollConfig::vertical(rune::present::PopulatedRange::default(),0.0)))
    }else{viewport};
    content.child(viewport)
        .child(row().w_full().items_center().justify_end().gap(8.0).child(button("gallery-page-prev","‹".into(), std::convert::identity).disabled(u.page==0).on_press(move|s:&mut State,tx:&mut rune::Tx|if s.gallery_visible(epoch){s.gallery_ui.page_to(s.gallery_ui.page.saturating_sub(1))}else{tx.live_only()}).build()).child(label(format!("{} / {}",u.page+1,u.pages()),12.0,550.0,MUTED)).child(button("gallery-page-next","›".into(), std::convert::identity).disabled(u.page+1>=u.pages()).on_press(move|s:&mut State,tx:&mut rune::Tx|if s.gallery_visible(epoch){s.gallery_ui.page_to(s.gallery_ui.page+1)}else{tx.live_only()}).build()))
}
