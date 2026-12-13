//! The model catalog dialog projects only metadata returned by the provider.
use super::{settings_kit as sk, state::State, strings as tr, theme::*};
use neuromita::generation::preset_probe::ProbeModel;
use rune::{Align, El, TextEdit, TextStyle, col, el, row};
use rune_kit::{Cell, Dialog, SortDir, Table, TableColumn, TableState, TableStyle, TextInput};
use serde_json::Value;
use std::{cmp::Ordering, collections::BTreeSet};

const ROW_PREFIX: &str = "api-model-option-";
const PRICES: [&str; 4] = ["prompt", "completion", "input_cache_read", "input_cache_write"];
const LIMITS: [&str; 6] = ["requests_per_minute", "requests_per_day", "tokens_per_minute", "tokens_per_day", "images_per_minute", "images_per_day"];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Column { Model, Type, Context, Price(&'static str), Limit(String), Latency, Speed }
impl Column {
    fn key(&self) -> String {
        match self { Self::Model => "model".into(), Self::Type => "type".into(), Self::Context => "context".into(), Self::Price(k) => format!("price-{k}"), Self::Limit(k) => format!("limit-{k}"), Self::Latency => "latency".into(), Self::Speed => "speed".into() }
    }
    fn title(&self, s: &State, currency: &str) -> String {
        match self {
            Self::Model => s.t(tr::models_id()), Self::Type => s.t(tr::models_type()), Self::Context => s.t(tr::api_context_length()),
            Self::Price(k) => format!("{} {currency}/1M",s.t(match *k { "prompt" => tr::models_input(), "completion" => tr::models_output(), "input_cache_read" => tr::models_cache_read(), _ => tr::models_cache_write() })),
            Self::Limit(k) => humanize(k), Self::Latency => s.t(tr::models_latency()), Self::Speed => s.t(tr::models_speed()),
        }
    }
    fn value(&self, s: &State, m: &ProbeModel) -> String {
        match self {
            Self::Model => m.id.clone(),
            Self::Type => match m.free { Some(true)=>s.t(tr::models_free()), Some(false)=>s.t(tr::models_paid()), None=>"—".into() },
            Self::Context => m.context_length.map(grouped).unwrap_or_else(missing),
            Self::Price(k) => m.pricing.get(*k).map(|v| format!("{}{}",currency_symbol(m.currency.as_deref()),price(*v))).unwrap_or_else(missing),
            Self::Limit(k) => m.rate_limits.get(k).map(limit_text).unwrap_or_else(missing),
            Self::Latency => m.latency.map(metric).unwrap_or_else(missing), Self::Speed => m.tokens_per_second.map(metric).unwrap_or_else(missing),
        }
    }
    fn compare(&self, a: &ProbeModel, b: &ProbeModel, dir: SortDir) -> Ordering {
        match self {
            Self::Model => dir.apply(a.id.cmp(&b.id)),
            Self::Type => compare_some(a.free.map(|f|!f),b.free.map(|f|!f),dir,Ord::cmp),
            Self::Context => compare_some(a.context_length,b.context_length,dir,Ord::cmp),
            Self::Price(k) => compare_some(a.pricing.get(*k).map(|p| (a.currency.as_deref().unwrap_or(""),*p)),b.pricing.get(*k).map(|p| (b.currency.as_deref().unwrap_or(""),*p)),dir,|(ca,a),(cb,b)|ca.cmp(cb).then_with(||a.total_cmp(b))),
            Self::Limit(k) => compare_some(a.rate_limits.get(k),b.rate_limits.get(k),dir,|a,b|compare_limits(a,b)),
            Self::Latency => compare_some(a.latency,b.latency,dir,f64::total_cmp), Self::Speed => compare_some(a.tokens_per_second,b.tokens_per_second,dir,f64::total_cmp),
        }
    }
}
fn compare_some<T>(a: Option<T>,b: Option<T>,dir: SortDir,cmp: impl FnOnce(&T,&T)->Ordering) -> Ordering {
    match (a,b) { (Some(a),Some(b))=>dir.apply(cmp(&a,&b)), (None,Some(_))=>Ordering::Greater, (Some(_),None)=>Ordering::Less, _=>Ordering::Equal }
}
fn number(v: &Value) -> Option<f64> { v.as_f64().or_else(||v.as_str()?.parse().ok()).or_else(||v.as_bool().map(|b|if b {1.0}else{0.0})).filter(|n|n.is_finite()) }
fn compare_limits(a:&Value,b:&Value)->Ordering {
    match (number(a),number(b)) { (Some(a),Some(b))=>a.total_cmp(&b), (Some(_),None)=>Ordering::Less,(None,Some(_))=>Ordering::Greater,_=>limit_text(a).cmp(&limit_text(b)) }
}
fn missing()->String { "—".into() }
fn grouped(n:u64)->String { let text=n.to_string(); let mut out=String::new();for (i,c) in text.chars().enumerate(){if i>0&&(text.len()-i)%3==0{out.push(' ');}out.push(c);}out }
fn trimmed(s:String)->String { if s.contains('.') {s.trim_end_matches('0').trim_end_matches('.').into()}else{s} }
fn metric(n:f64)->String { trimmed(if n>=100.0 {format!("{n:.0}")}else if n>=10.0 {format!("{n:.1}")}else{format!("{n:.2}")}) }
fn price(n:f64)->String { let n=n*1_000_000.0;trimmed(if n>=100.0{format!("{n:.2}")}else if n>=1.0{format!("{n:.3}")}else if n>=0.01{format!("{n:.4}")}else{format!("{n:.6}")}) }
fn currency_symbol(currency:Option<&str>)->String { match currency { Some("RUB")=>"₽".into(),Some("USD")=>"$".into(),Some("EUR")=>"€".into(),Some(other)=>format!("{other} "),None=>String::new() } }
fn limit_text(v:&Value)->String { if let Some(n)=v.as_u64(){grouped(n)}else if let Some(n)=v.as_f64(){metric(n)}else if let Some(b)=v.as_bool(){if b{"yes"}else{"no"}.into()}else{v.as_str().unwrap_or("—").into()} }
fn humanize(k:&str)->String { k.split(['_','-']).filter(|p|!p.is_empty()).map(|p|if p.len()<=3{p.to_uppercase()}else{let mut chars=p.chars();chars.next().map(|c|c.to_uppercase().collect::<String>()+chars.as_str()).unwrap_or_default()}).collect::<Vec<_>>().join(" ") }

pub(super) struct ModelsUi {
    pub table: TableState,
    pub search: TextEdit,
    pub include_paid: bool,
    mixed: bool,
    indices: Vec<usize>,
    columns: Vec<Column>,
    currency: String,
}
impl Default for ModelsUi {
    fn default() -> Self { Self { table:TableState::new().key("api-models-list"),search:TextEdit::new(""),include_paid:false,mixed:false,indices:Vec::new(),columns:Vec::new(),currency:String::new() } }
}
impl ModelsUi {
    pub fn rebuild(&mut self, models:&[ProbeModel]) {
        self.mixed=models.iter().any(|m|m.free==Some(true))&&models.iter().any(|m|m.free==Some(false));
        let query=self.search.text.trim().to_lowercase();
        let hide=self.mixed&&!self.include_paid;
        self.indices=models.iter().enumerate().filter(|(_,m)|(!hide||m.free!=Some(false))&&(query.is_empty()||format!("{} {} {}",m.id,m.name,m.canonical_slug.as_deref().unwrap_or_default()).to_lowercase().contains(&query))).map(|(i,_)|i).collect();
        let visible=||self.indices.iter().map(|&i|&models[i]);
        let mut columns=vec![Column::Model];
        if self.mixed { columns.push(Column::Type); }
        if visible().any(|m|m.context_length.is_some()) {columns.push(Column::Context);}
        let mut limit_keys=BTreeSet::new();
        if self.include_paid {for m in visible(){limit_keys.extend(m.rate_limits.keys().cloned());}}
        if !limit_keys.is_empty(){
            let mut keys=Vec::new();for k in LIMITS {if limit_keys.remove(k){keys.push(k.to_owned());}}keys.extend(limit_keys);
            columns.extend(keys.into_iter().take(4).map(Column::Limit));
        }else{
            for k in PRICES {if visible().any(|m|m.pricing.contains_key(k)){columns.push(Column::Price(k));}}
        }
        if visible().any(|m|m.latency.is_some()){columns.push(Column::Latency);}
        if visible().any(|m|m.tokens_per_second.is_some()){columns.push(Column::Speed);}
        let currencies:BTreeSet<_>=visible().filter(|m|!m.pricing.is_empty()).map(|m|currency_symbol(m.currency.as_deref())).collect();
        self.currency=if currencies.len()==1{currencies.into_iter().next().unwrap()}else{String::new()};
        self.columns=columns;
        self.table=TableState::new().key("api-models-list");
        self.table.set_sort("model",SortDir::Ascending);
        self.sort(models,"model",SortDir::Ascending);
        if let Some(&i)=self.indices.first(){self.table.select(row_key(&models[i].id));}
    }
    pub fn sort(&mut self,models:&[ProbeModel],key:&str,dir:SortDir) {
        if let Some(col)=self.columns.iter().find(|c|c.key()==key){self.indices.sort_by(|&a,&b|col.compare(&models[a],&models[b],dir).then_with(||models[a].id.cmp(&models[b].id)));}
    }
    fn model<'a>(&self,models:&'a[ProbeModel],index:usize)->&'a ProbeModel {&models[self.indices[index]]}
    pub fn selected<'a>(&self,models:&'a[ProbeModel])->Option<&'a str> {
        let key=self.table.selected().next()?.strip_prefix(ROW_PREFIX)?;
        self.indices.iter().map(|&i|&models[i]).find(|m|m.id==key).map(|m|m.id.as_str())
    }
    fn copy(&self,s:&State,models:&[ProbeModel])->String {
        let mut lines=vec![self.columns.iter().map(|c|c.title(s,&self.currency)).collect::<Vec<_>>().join("\t")];
        for &i in &self.indices{lines.push(self.columns.iter().map(|c|c.value(s,&models[i])).collect::<Vec<_>>().join("\t"));}
        lines.join("\n")
    }
}
fn row_key(id:&str)->String {format!("{ROW_PREFIX}{id}")}
fn data(s:&State)->&[ProbeModel] {s.api_ui.probe_result.as_ref().and_then(|r|r.as_ref().ok()).map(Vec::as_slice).unwrap_or_default()}

pub(super) fn view(s:&State,layer:&mut Vec<El>){
    let Some(result)=&s.api_ui.probe_result else{return;};
    let mut content=col().w_full().min_h(0.0).shrink().padding(16.0).gap(10.0);
    let title=match result {
        Err(error)=>{content=content.child(label(error,12.0,400.0,DANGER).wrap()).child(sk::button("api-models-close",s.t(tr::api_close()),None,false, std::convert::identity).on_press(|s:&mut State|s.api_ui.close_probe()).build());s.t(tr::api_check_failed())}
        Ok(models)=>{
            let ui=&s.api_ui.models_ui;
            content=content.child(sk::ink(if s.preview {s.t(tr::models_preview())}else{format!("{} — {}",s.t(tr::api_check_success()),models.len())}));
            let search=TextInput::new(&ui.search).label(s.t(tr::models_search())).placeholder(s.t(tr::models_search())).height(40.0).width(None)
                .leading_icon(&rune_kit::glyphs::SEARCH).on_edit(|s:&mut State|&mut s.api_ui.models_ui.search).on_change(|s:&mut State,_|s.api_ui.refresh_model_table()).build(&sk::form_kit()).key("api-models-search");
            let mut controls=row().w_full().gap(12.0).items_center().child(col().grow(1.0).min_w(0.0).child(search));
            if ui.mixed {let visual = row().key("api-models-paid").gap(6.0).items_center()
                .child(el().size(18.0,18.0).radius(4.0).border(1.0,c(SETTINGS_FIELD_BORDER)).fill(c(if ui.include_paid{ACCENT}else{SETTINGS_FIELD})).center().children(ui.include_paid.then(||sk::glyph('\u{f00c}',11.0,TEXT))))
                .child(sk::ink(s.t(tr::api_include_paid())));
                controls=controls.child(rune_kit::headless::Checkbox::new(ui.include_paid, visual).label(s.t(tr::api_include_paid())).on_toggle(|s:&mut State|{s.api_ui.models_ui.include_paid=!s.api_ui.models_ui.include_paid;s.api_ui.refresh_model_table();}).build());}
            let count=ui.indices.len();
            let mut table=Table::new(|s:&State|&s.api_ui.models_ui.table,|s:&mut State|&mut s.api_ui.models_ui.table,|s:&State|s.api_ui.models_ui.indices.len(),|s:&State,i|row_key(&s.api_ui.models_ui.model(data(s),i).id).into())
                .name(s.t(tr::api_models_loaded())).scroll_wide(true).zebra(true)
                .cell(|s:&State,i,key|{let ui=&s.api_ui.models_ui;let m=ui.model(data(s),i);let Some(col)=ui.columns.iter().find(|c|c.key()==key)else{return Cell::text("");};let value=col.value(s,m);if matches!(col,Column::Model)&&m.name!=m.id{Cell::el(label(value,12.0,400.0,TEXT).truncate().help(m.name.clone()).min_w(0.0))}else{Cell::text(value)}})
                .on_sort(|s:&mut State,key,dir,_|{if let Some(Ok(models))=&s.api_ui.probe_result{s.api_ui.models_ui.sort(models,key,dir);}})
                .on_open(|s:&mut State,id,_|{s.api_ui.models_ui.table.select(id.to_owned());s.api_ui.choose_checked_model();});
            for col in &ui.columns {let title=col.title(s,&ui.currency);let column=TableColumn::new(col.key(),title.clone()).sortable();let column=if matches!(col,Column::Model){column.flex(1.0).min(255.0)}else{let width=(title.chars().count() as f32*7.0+34.0).clamp(74.0,185.0);column.width(width).min(64.0).align(Align::End)};table=table.column(column);}
            let mut kit=sk::form_kit();kit.c.bg_base=c(SETTINGS_FIELD);
            let style=TableStyle {row_height:30.0,header_height:32.0,cell_pad:8.0,font:TextStyle::new(12.0,400.0),header_font:TextStyle::new(12.0,600.0),header_text:c(TEXT),text:c(TEXT),selected:c(ACCENT_SOFT),stripe:c(SETTINGS_PANEL),rule:c(SETTINGS_BORDER),..TableStyle::from_kit(&kit)};
            let status=s.t(tr::models_showing().arg("shown",count.to_string()).arg("total",models.len().to_string()));
            content=content.child(controls).child(sk::hint(status)).child(table.style(style).build(s,&kit).h(410.0).min_h(0.0).shrink().fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_BORDER)))
                .child(row().w_full().gap(8.0).child(sk::button_enabled("api-models-use",s.t(tr::api_model_use()),None,true,ui.selected(models).is_some(), std::convert::identity).on_press(|s:&mut State|s.api_ui.choose_checked_model()).build())
                .child(sk::button_enabled("api-models-copy",s.t(tr::api_models_copy()),None,false,count>0, std::convert::identity).on_press(|s:&mut State,tx: &mut rune::Tx|tx.copy(s.api_ui.models_ui.copy(s,data(s)))).build())
                .child(spacer()).child(sk::button("api-models-close",s.t(tr::api_close()),None,false, std::convert::identity).on_press(|s:&mut State|s.api_ui.close_probe()).build()));
            s.t(tr::api_models_loaded())
        }
    };
    Dialog::new("api-probe",title).width(if result.is_ok(){1100.0}else{480.0}).fit().open(true).close_label(s.t(tr::api_close())).on_close(|s:&mut State|s.api_ui.close_probe()).child(content).build(&sk::form_kit(),layer);
}

pub(super) fn preview_models()->Vec<ProbeModel>{
    [("example/compact:free",Some(true),8192,0.0,0.0,120,21.0),("example/medium",Some(false),32768,0.25,0.7,60,55.0),("example/large",Some(false),131072,2.4,8.0,15,12.0),("example/unknown",None,16384,0.0,0.0,0,0.0)].into_iter().map(|(id,free,context,input,output,rpm,speed)|{
        let mut m=ProbeModel {id:id.into(),name:id.into(),free,context_length:Some(context),canonical_slug:Some(id.replace("example/","")),..Default::default()};
        if free.is_some(){m.currency=Some("USD".into());m.pricing=std::collections::BTreeMap::from([("prompt".into(),input/1_000_000.0),("completion".into(),output/1_000_000.0)]);m.rate_limits.insert("requests_per_minute".into(),Value::from(rpm));m.tokens_per_second=Some(speed);}
        m
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dynamic_columns_filter_sort_and_copy_order() {
        let models=preview_models();let mut ui=ModelsUi::default();ui.rebuild(&models);
        assert_eq!(ui.indices,[0,3]);assert!(ui.columns.contains(&Column::Price("prompt")));assert!(!ui.columns.iter().any(|c|matches!(c,Column::Limit(_))));
        ui.include_paid=true;ui.rebuild(&models);assert!(ui.columns.contains(&Column::Limit("requests_per_minute".into())));assert!(!ui.columns.contains(&Column::Price("prompt")));
        ui.sort(&models,"context",SortDir::Descending);assert_eq!(ui.indices,[2,1,3,0]);
        ui.sort(&models,"limit-requests_per_minute",SortDir::Descending);assert_eq!(ui.indices,[0,1,2,3]);
        ui.search.replace_text("medium");ui.rebuild(&models);assert_eq!(ui.indices,[1]);assert_eq!(ui.selected(&models),Some("example/medium"));
        ui.search.replace_text("missing");ui.rebuild(&models);assert!(ui.selected(&models).is_none());
        assert_eq!(metric(100.0),"100");assert_eq!(price(0.0),"0");assert_eq!(grouped(1_000_000),"1 000 000");
    }
}
