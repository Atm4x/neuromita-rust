use super::super::{components::{header,button},state::{Page,State},theme::*};
use rune::{El,SurfaceFit,ScrollSpec,col,el,row};
fn local(s:&State,ru:&str,en:&str)->String{if s.locale.as_str()=="ru"{ru.into()}else{en.into()}}
fn picture(s:&State,image:&rune::Image)->El{
    let p=el().w_full().h_full().radius(8.0).clip_rounded(8.0).fill(c(CONTROL));
    if image.error().is_some(){p.center().child(body(local(s,"Не удалось прочитать изображение","Image could not be decoded")))}
    else if !image.is_ready(){p.center().child(body(local(s,"Загрузка…","Loading…")))}else{p.pixels_fit(image.pixels(),SurfaceFit::Fit)}
}
fn metadata(s:&State,photo:&super::super::resource_state::Photo,image:&rune::Image)->String{
    let dimensions=image.size().map(|[w,h]|format!("{w} × {h} px")).unwrap_or_else(||local(s,"Размер неизвестен","Dimensions unavailable"));
    let date=if photo.modified==std::time::SystemTime::UNIX_EPOCH{"—".into()}else{chrono::DateTime::<chrono::Utc>::from(photo.modified).format("%d.%m.%Y %H:%M UTC").to_string()};
    format!("{dimensions} · {:.1} KiB · {}: {date}",photo.bytes as f64/1024.0,local(s,"Изменён","Modified"))
}
fn preview(s:&State,index:usize,image:&rune::Image)->El{
    let u=&s.resources;
    let surface=if let Some(size)=image.size(){
        rune_kit::Stage::new(|s:&mut State|&mut s.resources.gallery_zoom,size.map(|v|v as f32),el().key("gallery-stage-image").pixels(image.pixels()))
            .grows(true).labels(local(s,"Увеличить","Zoom in"),local(s,"Уменьшить","Zoom out"),local(s,"Вписать","Fit"),local(s,"Масштаб","Zoom controls"))
            .build(&u.gallery_zoom,&super::super::settings_kit::form_kit(),u.gallery_stage_size).key("gallery-stage")
    }else{picture(s,image).grow(1.0).min_h(0.0)};
    col().key("gallery-stage-viewport").w_full().grow(1.0).min_h(0.0).clip_rounded(8.0)
        .on_layout_tx(move|s:&mut State,r,tx|{
            let size=[r[2].max(1.0),r[3].max(1.0)];
            if s.page==Page::Gallery&&s.resources.selected.as_ref().is_some_and(|(i,_)|*i==index)&&size.iter().zip(s.resources.gallery_stage_size).any(|(a,b)|(*a-b).abs()>0.5){s.resources.gallery_stage_size=size;}else{tx.live_only();}
        }).child(surface)
}
pub fn view(s:&State)->El{
    let u=&s.resources;
    let folder=u.gallery_dir.clone();let count=u.count();
    let top=row().w_full().items_center().gap(8.0).child(header(s,Page::Gallery,local(s,"Снимки, сохранённые в игре","Photos saved in the game")).grow(1.0).min_w(0.0))
        .child(button("gallery-refresh",local(s,"Обновить","Refresh")).disabled(u.gallery_loading||folder.is_none()).on_press(|s:&mut State|s.refresh_resource(Page::Gallery)))
        .child(button("gallery-folder",local(s,"Открыть папку","Open folder")).disabled(folder.is_none()).on_press(move|s:&mut State,tx: &mut rune::Tx|if let Some(path)=&folder{match std::fs::create_dir(path){Ok(())=>{},Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{},Err(e)=>{s.resources.gallery=Err(e.to_string());return;}}if let Err(e)=tx.open_path(path){s.resources.gallery=Err(e.to_string());}}));
    let mut content=col().key("page-gallery").w_full().h_full().padding(PAGE_PAD).gap(16.0).fill(c(BACKGROUND)).child(top);
    if let Some(path)=&u.gallery_dir{content=content.child(label(path.display().to_string(),12.0,400.0,SUBTLE).wrap_anywhere().selectable(true));}
    if let Some((index,image))=&u.selected{
        let index=*index;
        let path=u.photo(index).map(|p|p.path.clone());let filename=path.as_ref().and_then(|p|p.file_name()).map(|p|p.to_string_lossy().into_owned()).unwrap_or_default();
        return content.child(row().gap(8.0).items_center().child(button("gallery-back",local(s,"Назад","Back")).on_press(|s:&mut State|s.resources.close_photo())).child(heading(filename).grow(1.0).truncate()).child(button("gallery-prev","‹".into()).disabled(if u.newest_first{index==0}else{index+1==count}).on_press(|s:&mut State|s.resources.step(-1))).child(button("gallery-next","›".into()).disabled(if u.newest_first{index+1==count}else{index==0}).on_press(|s:&mut State|s.resources.step(1))).child(button("gallery-open-file",local(s,"Открыть файл","Open file")).on_press(move|s:&mut State,tx: &mut rune::Tx|if let Some(path)=&path{if let Err(e)=tx.open_path(path){s.error=Some(e.to_string());}})))
            .children(u.photo(index).map(|p|label(metadata(s,p,image),12.0,400.0,MUTED).key("gallery-metadata").wrap()))
            .child(preview(s,index,image));
    }
    content=content.child(row().w_full().gap(8.0).items_center().child(label(format!("{}: {count}",local(s,"Снимки","Photos")),13.0,600.0,MUTED).grow(1.0)).child(button("gallery-order",if u.newest_first{local(s,"Сначала новые","Newest first")}else{local(s,"Сначала старые","Oldest first")}).on_press(|s:&mut State|{s.resources.newest_first=!s.resources.newest_first;s.resources.page_to(0);})));
    let mut grid=row().w_full().gap(12.0).flex_wrap();
    for (index,image) in &u.thumbs {let index=*index;let Some(photo)=u.photo(index)else{continue;};let name=photo.path.file_name().unwrap_or_default().to_string_lossy().into_owned();grid=grid.child(col().key(format!("gallery-photo-{index}")).w(196.0).gap(6.0).padding(7.0).radius(11.0).fill(c(PANEL)).border(1.0,c(BORDER)).hover_fill(c(ACCENT_SOFT)).role("button").label(&name).focusable(true).child(picture(s,image).h(126.0)).child(label(name,12.0,550.0,TEXT).truncate()).child(label(format!("{} KB",photo.bytes.div_ceil(1024)),11.0,400.0,SUBTLE)).on_press(move|s:&mut State|s.resources.show(index)));}
    let body=match &u.gallery{Err(e)=>label(e,13.0,400.0,DANGER).wrap(),Ok(_) if count==0=>panel().padding(24.0).child(body(if u.gallery_loading{local(s,"Поиск снимков…","Scanning photos…")}else{local(s,"Здесь появятся снимки, сделанные в Unity.","Photos taken in Unity will appear here.")})),_=>grid};
    content.child(col().key("gallery-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(body))
        .child(row().w_full().items_center().justify_end().gap(8.0).child(button("gallery-page-prev","‹".into()).disabled(u.page==0).on_press(|s:&mut State|s.resources.page_to(s.resources.page.saturating_sub(1)))).child(label(format!("{} / {}",u.page+1,u.pages()),12.0,550.0,MUTED)).child(button("gallery-page-next","›".into()).disabled(u.page+1>=u.pages()).on_press(|s:&mut State|s.resources.page_to(s.resources.page+1))))
}
