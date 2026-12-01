//! Dataset administration over the existing live collector and its startup configuration.
use neuromita::finetune::{ClearConfirmation, DeliveryStatus, FineTuneCollector, FineTuneSettings, ListOutcome, Rating, SampleId, Stats};
use std::path::{Path,PathBuf};

pub struct ActiveDataset {
    pub enabled:bool,pub directory:PathBuf,pub stats:Stats,pub delivery:DeliveryStatus,pub samples:ListOutcome,
}
pub struct DatasetView {
    pub config:Option<FineTuneSettings>,pub default_directory:PathBuf,pub active:Option<ActiveDataset>,
}
#[derive(Debug)]
pub enum Action {
    Refresh,
    Save{expected:Option<FineTuneSettings>,next:FineTuneSettings},
    Rate{directory:PathBuf,id:SampleId,rating:Rating},
    Clear{directory:PathBuf,total:usize},
}
fn read(path:&Path)->Result<Option<FineTuneSettings>,String>{
    match FineTuneSettings::load(path){Ok(v)=>Ok(Some(v)),Err(neuromita::finetune::FineTuneError::SettingsNotFound(_))=>Ok(None),Err(e)=>Err(e.to_string())}
}
pub fn execute(profile:&Path,collector:Option<&FineTuneCollector>,action:Action)->Result<Box<DatasetView>,String>{
    let path=profile.join("finetune.json");
    match action {
        Action::Refresh=>{},
        Action::Save{expected,next}=>{
            next.validate().map_err(|e|e.to_string())?;
            if read(&path)?!=expected{return Err("Dataset configuration changed; refresh before saving".into());}
            if expected.is_some(){next.save(&path)}else{FineTuneSettings::create_new(&path,&next)}.map_err(|e|e.to_string())?;
        },
        Action::Rate{directory,id,rating}=>{
            let owner=collector.filter(|o|o.data_dir()==directory).ok_or("The active collector changed")?;
            owner.rate(id,rating).map_err(|e|e.to_string())?;
        },
        Action::Clear{directory,total}=>{
            let owner=collector.filter(|o|o.data_dir()==directory).ok_or("The active collector changed")?;
            if owner.enabled()||owner.delivery_status().pending!=0{return Err("Disable collection and restart Core before clearing the dataset".into());}
            if owner.store().stats().map_err(|e|e.to_string())?.total!=total{return Err("Dataset changed; refresh and confirm again".into());}
            let result=owner.store().clear(ClearConfirmation::confirmed()).map_err(|e|e.to_string())?;
            if !result.failures.is_empty(){return Err(result.failures.iter().map(|f|format!("{}: {}",f.path.display(),f.message)).collect::<Vec<_>>().join("\n"));}
        },
    }
    let config=read(&path)?;
    let active=collector.map(|o|->Result<ActiveDataset,String>{Ok(ActiveDataset{enabled:o.enabled(),directory:o.data_dir().to_owned(),stats:o.store().stats().map_err(|e|e.to_string())?,delivery:o.delivery_status(),samples:o.store().list(&Default::default(),100).map_err(|e|e.to_string())?})}).transpose()?;
    Ok(Box::new(DatasetView{config,default_directory:profile.join("datasets"),active}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuromita::finetune::{FineTuneSample, UtcTimestamp, SampleMessage, MessageRole, Retention, ExportFormat};
    #[test]
    fn configuration_and_active_collector_operations() {
        let root=std::env::temp_dir().join(format!("rune-dataset-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let directory=root.join("records");
        let config=FineTuneSettings::new(directory.clone(),false,Retention::Unlimited).unwrap();
        assert!(execute(&root,None,Action::Refresh).unwrap().config.is_none());
        let saved=execute(&root,None,Action::Save{expected:None,next:config.clone()}).unwrap();
        assert_eq!(saved.config,Some(config.clone()));assert!(saved.active.is_none());
        assert!(execute(&root,None,Action::Save{expected:None,next:config.clone()}).is_err());
        let collector=FineTuneCollector::from_settings(&config).unwrap();
        let sample=FineTuneSample::new(UtcTimestamp::now(),"Crazy",Some("fixture".into()),vec![SampleMessage::text(MessageRole::User,"input")],"output");
        collector.store().append_sample(&sample,Retention::Unlimited).unwrap();
        let view=execute(&root,Some(&collector),Action::Refresh).unwrap().active.unwrap();assert_eq!(view.stats.total,1);
        let rated=execute(&root,Some(&collector),Action::Rate{directory:directory.clone(),id:sample.id,rating:Rating::Positive}).unwrap().active.unwrap();assert_eq!(rated.stats.rated,1);
        let output=root.join("export.jsonl");assert_eq!(collector.store().export(&Default::default(),ExportFormat::ShareGpt,&output).unwrap().written,1);
        assert!(execute(&root,Some(&collector),Action::Clear{directory:directory.clone(),total:2}).is_err());
        assert_eq!(execute(&root,Some(&collector),Action::Clear{directory,total:1}).unwrap().active.unwrap().stats.total,0);
        drop(collector);std::fs::remove_dir_all(root).unwrap();
    }
}
