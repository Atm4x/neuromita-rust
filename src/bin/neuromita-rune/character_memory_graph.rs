//! Read-only graph browser over the character-owned snapshot.
use super::{settings_kit as sk, state::State, theme::*};
use neuromita::{character::CharacterMemorySnapshot, presentation::memory_graph::{GraphEdge, GraphPage, PAGE_EDGES}};
use rune::{El, Shape, ScrollSpec, TextEdit, col, el, row};
use std::collections::{BTreeMap, BTreeSet};

const WIDTH: f32 = 560.0;
const HEIGHT: f32 = 284.0;
const NODE_W: f32 = 120.0;
const NODE_H: f32 = 32.0;

pub(super) struct GraphBrowser {
    page: GraphPage,
    query: TextEdit,
    applied: String,
    focus: Option<String>,
    selected: Option<String>,
    edge: Option<usize>,
    zoom: f32,
    as_of: u64,
}
impl GraphBrowser {
    pub fn new(snapshot: &CharacterMemorySnapshot) -> Self {
        let as_of = now();
        Self { page: GraphPage::from_snapshot(snapshot, as_of, "", None, 0), query: TextEdit::new(""), applied: String::new(), focus: None, selected: None, edge: None, zoom: 1.0, as_of }
    }
    pub fn refresh(&mut self, snapshot: &CharacterMemorySnapshot) {
        self.as_of = now();
        self.rebuild(snapshot, 0);
    }
    fn rebuild(&mut self, snapshot: &CharacterMemorySnapshot, offset: usize) {
        self.page = GraphPage::from_snapshot(snapshot, self.as_of, &self.applied, self.focus.as_deref(), offset);
        self.edge = None;
        self.selected = None;
    }
    #[cfg(test)]
    pub fn page(&self) -> &GraphPage { &self.page }
}
fn now() -> u64 { chrono::Utc::now().timestamp_millis().max(0) as u64 }
fn local(s: &State, ru: &str, en: &str) -> String { if s.locale.as_str() == "ru" { ru.into() } else { en.into() } }
fn change(s: &mut State, f: impl FnOnce(&mut GraphBrowser, &CharacterMemorySnapshot)) {
    let Some(d) = s.characters_ui.memory.as_mut().filter(|d| d.browse()) else { return; };
    if let (Some(graph), Some(page)) = (&mut d.graph, &d.page) { f(graph, page.snapshot()); }
}
fn nodes(page: &GraphPage) -> Vec<String> {
    page.edges.iter().flat_map(|e| [&e.relation.subject, &e.relation.object]).collect::<BTreeSet<_>>().into_iter().cloned().collect()
}
fn layout(page: &GraphPage, names: &[String]) -> Vec<[f32; 2]> {
    let n = names.len();
    if n == 0 { return vec![]; }
    if n == 1 { return vec![[WIDTH / 2.0, HEIGHT / 2.0]]; }
    if n <= 6 {
        return (0..n).map(|i| {
            let a = std::f32::consts::TAU * i as f32 / n as f32 - std::f32::consts::FRAC_PI_2;
            [WIDTH / 2.0 + a.cos() * 188.0, HEIGHT / 2.0 + a.sin() * 100.0]
        }).collect();
    }
    let columns = n.min(4);
    let rows = n.div_ceil(columns);
    let mut positions = (0..n).map(|i| [70.0 + (WIDTH-140.0)*(i%columns) as f32/(columns-1) as f32, 35.0+(HEIGHT-92.0)*(i/columns) as f32/(rows-1) as f32]).collect::<Vec<_>>();
    let pairs = page.edges.iter().map(|e| (names.binary_search(&e.relation.subject).unwrap(), names.binary_search(&e.relation.object).unwrap())).collect::<Vec<_>>();
    let cost = |p: &[[f32;2]]| pairs.iter().map(|&(i,j)| (p[i][0]-p[j][0]).powi(2)+(p[i][1]-p[j][1]).powi(2)).sum::<f32>();
    for _ in 0..3 {
        for i in 0..n { for j in i+1..n {
            let before = cost(&positions); positions.swap(i,j);
            if cost(&positions) >= before { positions.swap(i,j); }
        }}
    }
    positions
}
fn boundary(from: [f32;2], toward: [f32;2]) -> [f32;2] {
    let dx = toward[0]-from[0]; let dy = toward[1]-from[1];
    let factor = (dx.abs()/(NODE_W/2.0+2.0)).max(dy.abs()/(NODE_H/2.0+2.0)).max(0.001).recip();
    [from[0]+dx*factor,from[1]+dy*factor]
}
fn edge_color(edge: &GraphEdge) -> &'static str { if edge.explicit { SUCCESS } else { ACCENT_HOVER } }
fn arrows(graph: &GraphBrowser, names: &[String], positions: &[[f32;2]]) -> Shape {
    let mut shape = Shape::new();
    let mut pairs = BTreeMap::<(&str,&str),usize>::new();
    for (i,e) in graph.page.edges.iter().enumerate() {
        let r = &e.relation;
        let a = positions[names.binary_search(&r.subject).unwrap()];
        let b = positions[names.binary_search(&r.object).unwrap()];
        let lane = pairs.entry((&r.subject,&r.object)).or_default();
        let bend = 9.0+*lane as f32*6.0; *lane += 1;
        let points = if r.subject == r.object {
            let sign = if a[1] > HEIGHT/2.0 { -1.0 } else { 1.0 };
            vec![[a[0]-36.0,a[1]+sign*18.0],[a[0]-43.0,a[1]+sign*(35.0+bend)],[a[0]+43.0,a[1]+sign*(35.0+bend)],[a[0]+36.0,a[1]+sign*18.0]]
        } else {
            let d = [b[0]-a[0],b[1]-a[1]]; let length = d[0].hypot(d[1]).max(1.0);
            let mid = [(a[0]+b[0])/2.0-d[1]/length*bend,(a[1]+b[1])/2.0+d[0]/length*bend];
            vec![boundary(a,mid),mid,boundary(b,mid)]
        };
        let active = graph.edge == Some(i); let color = c(if active { TEXT } else { edge_color(e) }); let z=graph.zoom;
        let scaled=points.iter().map(|p| [p[0]*z,p[1]*z]).collect::<Vec<_>>();
        let end=scaled[scaled.len()-1]; let previous=scaled[scaled.len()-2];
        let dx=end[0]-previous[0]; let dy=end[1]-previous[1]; let length=dx.hypot(dy).max(0.1);
        let u=[dx/length,dy/length]; let base=[end[0]-u[0]*9.0*z,end[1]-u[1]*9.0*z];
        shape=shape.stroke(scaled,if active {2.5}else{1.5},color).fill(vec![end,[base[0]-u[1]*4.5*z,base[1]+u[0]*4.5*z],[base[0]+u[1]*4.5*z,base[1]-u[0]*4.5*z]],color);
    }
    shape
}
fn graph_canvas(s: &State, graph: &GraphBrowser, enabled: bool) -> El {
    let names=nodes(&graph.page); let positions=layout(&graph.page,&names); let z=graph.zoom;
    let mut surface=el().size(WIDTH*z,HEIGHT*z).child(rune::canvas(arrows(graph,&names,&positions)).absolute(0.0,0.0).size(WIDTH*z,HEIGHT*z).a11y_hidden());
    for (i,name) in names.into_iter().enumerate() {
        let [x,y]=positions[i]; let selected=graph.selected.as_ref()==Some(&name);
        let related=graph.edge.and_then(|i|graph.page.edges.get(i)).is_some_and(|e|e.relation.subject==name||e.relation.object==name);
        surface=surface.child(el().key(format!("memory-graph-node-{i}")).absolute((x-NODE_W/2.0)*z,(y-NODE_H/2.0)*z).size(NODE_W*z,NODE_H*z).px(6.0).radius(9.0).border(1.0,c(if selected||related{ACCENT_HOVER}else{SETTINGS_BORDER})).fill(c(if selected{ACCENT_SOFT}else{SETTINGS_FIELD})).hover_fill(c(ACCENT_SOFT)).center().role("button").label(&name).focusable(enabled).disabled(!enabled).child(label(name.clone(),(11.0*z).clamp(10.0,14.0),600.0,TEXT).truncate()).on_press(move|s:&mut State|change(s,|g,_|{g.selected=Some(name.clone());g.edge=None;})));
    }
    if graph.page.edges.is_empty() { surface=surface.child(col().absolute(0.0,0.0).size(WIDTH*z,HEIGHT*z).center().child(sk::hint(local(s,"Нет доступных связей","No available relations")))); }
    col().key("memory-graph-canvas").grow(1.0).min_w(0.0).h(HEIGHT).radius(9.0).fill(c(BACKGROUND)).border(1.0,c(SETTINGS_BORDER)).scroll_xy().child(surface)
}
fn evidence(s:&State, edge:&GraphEdge, snapshot:&CharacterMemorySnapshot)->El {
    let r=&edge.relation;
    let mut details=col().w_full().gap(6.0).child(label(format!("{} → {}",r.subject,r.object),13.0,650.0,TEXT).wrap_anywhere()).child(sk::ink(r.predicate.clone()).wrap_anywhere());
    if edge.explicit { details=details.child(label(local(s,"Явная связь","Explicit relation"),11.0,600.0,SUCCESS)); }
    if edge.source_count>0 {
        details=details.child(label(format!("{}: {}",local(s,"Извлечено из записей","Extracted from records"),edge.source_count),11.0,600.0,ACCENT_HOVER));
        for source in &edge.sources {
            if let Some(record)=snapshot.records().iter().find(|r|r.id==source.id) {
                details=details.child(col().w_full().padding(7.0).gap(3.0).radius(6.0).fill(c(SETTINGS_FIELD)).child(label(format!("{} · rev {}",source.id.0,source.revision),10.0,400.0,SUBTLE).wrap_anywhere().selectable(true)).child(label(record.content.clone(),11.0,400.0,TEXT).wrap_anywhere().selectable(true)));
            }
        }
        if edge.source_count>edge.sources.len(){details=details.child(sk::hint(format!("{} {} / {}",local(s,"Показано","Shown"),edge.sources.len(),edge.source_count)));}
    }
    details
}
pub(super) fn view(s:&State, graph:&GraphBrowser, snapshot:&CharacterMemorySnapshot, enabled:bool)->El {
    let p=&graph.page; let mut list=col().w_full().gap(6.0);
    if let Some(i)=graph.edge {
        if let Some(edge)=p.edges.get(i){list=list.child(evidence(s,edge,snapshot));}
        list=list.child(sk::button_enabled("memory-graph-edge-back",local(s,"К списку связей","Back to relations"),None,false,enabled).on_press(|s:&mut State|change(s,|g,_|g.edge=None)));
    } else {
        if let Some(name)=&graph.selected {
            list=list.child(label(name.clone(),13.0,650.0,TEXT).wrap_anywhere()).child(sk::button_enabled("memory-graph-focus",local(s,"Все соседи","All neighbours"),None,false,enabled).on_press(|s:&mut State|change(s,|g,snapshot|{g.focus=g.selected.clone();g.query.replace_text("");g.applied.clear();g.rebuild(snapshot,0);})));
        }
        for (i,edge) in p.edges.iter().enumerate() {
            let r=&edge.relation;
            if graph.selected.as_ref().is_some_and(|n|n!=&r.subject&&n!=&r.object){continue;}
            list=list.child(col().key(format!("memory-graph-edge-{i}")).w_full().padding(7.0).gap(3.0).radius(7.0).fill(c(SETTINGS_FIELD)).hover_fill(c(ACCENT_SOFT)).role("button").label(format!("{} {} {}",r.subject,r.predicate,r.object)).focusable(enabled).disabled(!enabled).child(label(format!("{} → {}",r.subject,r.object),11.0,650.0,TEXT).wrap_anywhere()).child(label(format!("{} · {}{}",r.predicate,if edge.explicit{local(s,"явная","explicit")}else{local(s,"извлечена","extracted")},if edge.source_count>0{format!(" · {}",edge.source_count)}else{String::new()}),11.0,400.0,edge_color(edge)).wrap_anywhere()).on_press(move|s:&mut State|change(s,|g,_|g.edge=Some(i))));
        }
    }
    let search=local(s,"Сущность или связь","Entity or relation"); let prev=p.offset.saturating_sub(PAGE_EDGES); let next=p.next_offset;
    col().key("memory-graph-view").w_full().gap(9.0)
        .child(row().w_full().items_center().gap(8.0).child(sk::button_enabled("memory-graph-back",local(s,"Записи памяти","Memory records"),None,false,enabled).on_press(|s:&mut State|{if let Some(d)=s.characters_ui.memory.as_mut().filter(|d|d.browse()){d.graph=None;}})).child(label(local(s,"Граф связей","Relation graph"),15.0,700.0,TEXT).grow(1.0)).child(sk::hint(local(s,"Только чтение","Read only"))))
        .child(row().w_full().gap(6.0).items_center().child(col().grow(1.0).min_w(0.0).child(sk::line_edit(&graph.query,"memory-graph-search",&search,search.clone(),enabled,false,false,|s:&mut State|&mut s.characters_ui.memory.as_mut().unwrap().graph.as_mut().unwrap().query))).child(sk::button_enabled("memory-graph-submit",local(s,"Найти","Search"),None,false,enabled).on_press(|s:&mut State|change(s,|g,snapshot|{g.applied=g.query.text.trim().to_owned();g.rebuild(snapshot,0);}))).child(sk::button_enabled("memory-graph-all",local(s,"Все связи","All relations"),None,false,enabled&&(graph.focus.is_some()||graph.selected.is_some()||!graph.applied.is_empty()||!graph.query.text.is_empty())).on_press(|s:&mut State|change(s,|g,snapshot|{g.focus=None;g.query.replace_text("");g.applied.clear();g.rebuild(snapshot,0);}))))
        .child(sk::hint(format!("{}: {} · {}: {} · {}: {}{}",local(s,"Сущностей в связях","Linked entities"),p.total_nodes,local(s,"Связей","Relations"),p.total_edges,local(s,"Найдено","Matching"),p.matching_edges,graph.focus.as_ref().map(|f|format!(" · {}: {f}",local(s,"Соседи","Neighbours"))).unwrap_or_default())))
        .child(row().w_full().items_center().gap(8.0).child(label(local(s,"● Явные","● Explicit"),11.0,500.0,SUCCESS)).child(label(local(s,"● Извлечённые","● Extracted"),11.0,500.0,ACCENT_HOVER)).child(spacer()).child(sk::button_enabled("memory-graph-zoom-out","−".into(),None,false,enabled&&graph.zoom>0.75).on_press(|s:&mut State|change(s,|g,_|g.zoom=(g.zoom-0.25).max(0.75)))).child(sk::button_enabled("memory-graph-zoom-reset",format!("{}%",(graph.zoom*100.0) as u32),None,false,enabled).on_press(|s:&mut State|change(s,|g,_|g.zoom=1.0))).child(sk::button_enabled("memory-graph-zoom-in","+".into(),None,false,enabled&&graph.zoom<2.0).on_press(|s:&mut State|change(s,|g,_|g.zoom=(g.zoom+0.25).min(2.0)))))
        .child(row().w_full().gap(10.0).child(graph_canvas(s,graph,enabled)).child(col().key("memory-graph-details").w(245.0).shrink().h(HEIGHT).padding(7.0).radius(9.0).border(1.0,c(SETTINGS_BORDER)).scroll(ScrollSpec::default()).child(list)))
        .child(row().w_full().items_center().gap(8.0).child(sk::button_enabled("memory-graph-prev","‹".into(),None,false,enabled&&p.offset>0).on_press(move|s:&mut State|change(s,|g,snapshot|g.rebuild(snapshot,prev)))).child(sk::hint(format!("{}–{} / {}",if p.edges.is_empty(){0}else{p.offset+1},p.offset+p.edges.len(),p.matching_edges))).child(sk::button_enabled("memory-graph-next","›".into(),None,false,enabled&&next.is_some()).on_press(move|s:&mut State|change(s,|g,snapshot|if let Some(next)=next{g.rebuild(snapshot,next)}))).child(sk::hint(local(s,"Снимок памяти · обновление по кнопке","Memory snapshot · refresh on demand"))))
}
