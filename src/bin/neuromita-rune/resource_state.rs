//! Read-only launcher resources; no additional log or game data owner.
use super::state::{Page, State};
use rune::{AppHandle, Image, ImageCache};
use std::{io::{Read, Seek, SeekFrom}, path::{Path,PathBuf}, sync::Arc, time::{Duration,SystemTime}};

const PAGE_SIZE:usize=16;
const LOG_REFRESH_SECONDS:f64=2.0;
#[derive(Debug,Clone,PartialEq,Eq)]
pub(super) struct Photo { pub path:PathBuf, pub modified: SystemTime, pub bytes:u64 }
fn scan(directory:&Path)->Result<Vec<Photo>,String>{
    let entries=match std::fs::read_dir(directory){Ok(entries)=>entries,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(Vec::new()),Err(e)=>return Err(e.to_string())};
    let mut photos=Vec::new();
    for entry in entries {
        let entry=entry.map_err(|e|e.to_string())?;
        let path=entry.path();
        if !matches!(path.extension().and_then(|v|v.to_str()).map(str::to_ascii_lowercase).as_deref(),Some("png"|"jpg"|"jpeg"|"webp"|"bmp")){continue;}
        if !entry.file_type().map_err(|e|e.to_string())?.is_file(){continue;}
        let metadata=match entry.metadata(){Ok(v)=>v,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>continue,Err(e)=>return Err(e.to_string())};
        photos.push(Photo{path,modified:metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),bytes:metadata.len()});
    }
    photos.sort_by(|a,b|b.modified.cmp(&a.modified).then_with(||b.path.cmp(&a.path)));
    Ok(photos)
}
fn tail(path:&Path)->Result<String,String>{
    let mut file=std::fs::File::open(path).map_err(|e|e.to_string())?;
    let size=file.metadata().map_err(|e|e.to_string())?.len();let start=size.saturating_sub(64*1024);
    file.seek(SeekFrom::Start(start)).map_err(|e|e.to_string())?;
    let mut bytes=Vec::new();file.take(64*1024).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    let text=String::from_utf8_lossy(&bytes);let mut lines:Vec<_>=text.lines().collect();
    if start>0&&!lines.is_empty(){lines.remove(0);}
    Ok(lines[lines.len().saturating_sub(500)..].join("\n"))
}

pub(super) struct Resources {
    pub gallery_dir:Option<PathBuf>,pub log_file:Option<PathBuf>,
    pub gallery_loading:bool,pub logs_loading:bool,
    pub gallery:Result<Vec<Photo>,String>,pub logs:Result<String,String>,
    pub page:usize,pub newest_first:bool,pub thumbs:Vec<(usize,Image)>,pub selected:Option<(usize,Image)>,
    pub gallery_zoom:rune_kit::StageZoom, pub gallery_stage_size:[f32;2],
    pub release_expanded:Option<String>,
    cache:ImageCache, gallery_ticket:u64,log_ticket:u64, log_deadline:Option<f64>,
}
impl Default for Resources {
    fn default()->Self {Self{gallery_dir:None,log_file:None,gallery_loading:false,logs_loading:false,gallery:Ok(Vec::new()),logs:Ok(String::new()),page:0,newest_first:true,thumbs:Vec::new(),selected:None,gallery_zoom:Default::default(),gallery_stage_size:[1.0,1.0],release_expanded:None,cache:ImageCache::new(Arc::new(||{})),gallery_ticket:0,log_ticket:0,log_deadline:None}}
}
impl Resources {
    pub fn bind(&mut self, gallery:PathBuf, log:PathBuf, handle:AppHandle<State>){
        self.gallery_dir=Some(gallery);self.log_file=Some(log);
        self.cache=ImageCache::new(Arc::new(move||handle.update(|_,_|{})));
    }
    fn log_tick(&mut self,active:bool,now:f64)->(bool,Option<Duration>){
        if !active {self.log_deadline=None;return (false,None);}
        let deadline=self.log_deadline.get_or_insert(now+LOG_REFRESH_SECONDS);
        let refresh=now>=*deadline;
        if refresh{*deadline=now+LOG_REFRESH_SECONDS;}
        (refresh,Some(Duration::from_secs_f64((*deadline-now).max(0.0))))
    }
    pub fn count(&self)->usize {self.gallery.as_ref().map_or(0,Vec::len)}
    pub fn pages(&self)->usize {self.count().div_ceil(PAGE_SIZE).max(1)}
    pub fn photo(&self,index:usize)->Option<&Photo>{self.gallery.as_ref().ok()?.get(index)}
    pub fn page_to(&mut self,page:usize){
        self.page=page.min(self.pages()-1);self.close_photo();self.thumbs.clear();
        let start=self.page*PAGE_SIZE;let end=(start+PAGE_SIZE).min(self.count());
        for position in start..end {let index=if self.newest_first{position}else{self.count()-1-position};
            if let Some(photo)=self.photo(index){self.thumbs.push((index,self.cache.file(&photo.path,240.0,1.0)));}}
    }
    pub fn close_photo(&mut self){self.selected=None;self.gallery_zoom=Default::default();}
    pub fn show(&mut self,index:usize){if let Some(photo)=self.photo(index){
        let image=self.cache.file(&photo.path,240.0,1.0);
        self.gallery_zoom=Default::default();self.selected=Some((index,image));
    }}
    pub fn step(&mut self,step:i32){if let Some((index,_))=&self.selected{let delta=if self.newest_first{step}else{-step};if let Some(next)=index.checked_add_signed(delta as isize).filter(|i|*i<self.count()){self.show(next);}}}
    fn replace_gallery(&mut self,result:Result<Vec<Photo>,String>){self.selected=None;self.thumbs.clear();self.gallery=result;self.page_to(self.page);}
}
impl State {
    pub(super) fn poll_resources(&mut self,now:f64,tx:&mut rune::Tx)->bool{
        let active=self.page==Page::Logs&&self.resources.log_file.is_some()&&!self.onboarding.requires_consent&&!self.onboarding.requires_guide;
        let (refresh,wake)=self.resources.log_tick(active,now);
        if let Some(duration)=wake{tx.wake_after(duration);}
        if !refresh||self.resources.logs_loading{return false;}
        self.refresh_resource(Page::Logs);
        self.resources.logs_loading
    }
    pub fn refresh_resource(&mut self,page:Page){
        let Some(handle)=self.resource_handle() else{return;};
        let u=&mut self.resources;
        match page{
            Page::Gallery if !u.gallery_loading=>{let Some(path)=u.gallery_dir.clone()else{return;};u.gallery_loading=true;u.gallery_ticket=u.gallery_ticket.wrapping_add(1);let ticket=u.gallery_ticket;
                std::thread::spawn(move||{let result=scan(&path);handle.update(move|s,_|{let u=&mut s.resources;if u.gallery_ticket==ticket{u.gallery_loading=false;u.replace_gallery(result);}});});},
            Page::Logs if !u.logs_loading=>{let Some(path)=u.log_file.clone()else{return;};u.logs_loading=true;u.log_ticket=u.log_ticket.wrapping_add(1);let ticket=u.log_ticket;
                std::thread::spawn(move||{let result=tail(&path);handle.update(move|s,_|{let u=&mut s.resources;if u.log_ticket==ticket{u.logs_loading=false;u.logs=result;}});});},
            _=>{},
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn log_poll_is_page_scoped_and_does_not_catch_up_after_a_stall(){
        let mut r=Resources::default();
        assert_eq!(r.log_tick(false,0.0),(false,None));
        assert_eq!(r.log_tick(true,0.0),(false,Some(Duration::from_secs(2))));
        assert_eq!(r.log_tick(true,0.5),(false,Some(Duration::from_millis(1500))));
        assert_eq!(r.log_tick(true,2.0),(true,Some(Duration::from_secs(2))));
        assert_eq!(r.log_tick(true,9.0),(true,Some(Duration::from_secs(2))));
        assert_eq!(r.log_tick(true,9.0),(false,Some(Duration::from_secs(2))));
        assert_eq!(r.log_tick(false,9.5),(false,None));
        assert_eq!(r.log_tick(false,20.0),(false,None));
        assert_eq!(r.log_tick(true,20.0),(false,Some(Duration::from_secs(2))));
    }
    #[test]
    fn gallery_and_log_tail_are_bounded_and_use_exact_sources(){
        let root=std::env::temp_dir().join(format!("rune-resources-{}",uuid::Uuid::new_v4()));std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("selfie.jpg"),b"fixture").unwrap();std::fs::write(root.join("not-photo.txt"),b"not an image").unwrap();std::fs::create_dir(root.join("folder.png")).unwrap();
        let photos=scan(&root).unwrap();assert_eq!(photos.len(),1);assert_eq!(photos[0].path.file_name().unwrap(),"selfie.jpg");assert_eq!(photos[0].bytes,7);
        let path=root.join("session.log");std::fs::write(&path,(0..1000).map(|i|format!("line {i} {}\n","x".repeat(150))).collect::<String>()).unwrap();
        let text=tail(&path).unwrap();assert!(text.lines().count()<=500);assert!(text.len()<=65536);assert!(text.lines().last().unwrap().starts_with("line 999 "));assert!(text.lines().next().unwrap().starts_with("line "));
        std::fs::remove_dir_all(root).unwrap();
    }
}
