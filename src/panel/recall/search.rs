use super::{Hit, Recall, config::Options, encoder, store};
use crate::{
    identity::CharacterId,
    knowledge::retrieval_fusion::{
        self as fusion, FusionMode, RetrievalMethod as Method, RetrievalSource,
    },
    memory::{MemoryKind, MemoryPriority, MemoryRecord},
    timeline::domain::{EventKind, ProjectedMessage},
};
use ring::digest::{SHA256, digest};
use rusqlite::{Connection, params};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Source {
    Memory,
    History,
    Graph,
}
pub(super) struct Doc {
    fact_id: Option<crate::memory::MemoryId>,
    source: Source,
    text: String,
    tag: String,
    age: usize,
    pub archive: bool,
    pub vector: Option<Vec<f32>>,
}
impl Doc {
    pub fn new(source: Source, text: &str, tag: &str, age: usize) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() || text.contains("data:image/") || text.contains("[LIVE GAME SNAPSHOT]")
        {
            return None;
        }
        Some(Self {
            fact_id: None,
            source,
            text: text.chars().take(2000).collect(),
            tag: tag.into(),
            age,
            archive: false,
            vector: None,
        })
    }
    pub fn digest(&self) -> Vec<u8> {
        digest(
            &SHA256,
            format!("{}:query:512:v1:{}", encoder::MODEL, self.text).as_bytes(),
        )
        .as_ref()
        .to_vec()
    }
    fn label(&self) -> String {
        let origin = if self.archive { "原版 · " } else { "" };
        format!(
            "{origin}{}",
            match self.source {
                Source::Memory => "长期记忆",
                Source::Graph => "关系图谱",
                _ if self.tag == "user" => "玩家消息",
                _ => "角色回复",
            }
        )
    }
    fn bonus(&self, opt: &Options) -> f64 {
        match self.source {
            Source::Memory => {
                (match self.tag.as_str() {
                    "critical" => 1.,
                    "high" => 0.75,
                    "normal" => 0.5,
                    _ => 0.25,
                }) * f64::from(opt.priority)
                    / 100.
            }
            Source::History => {
                f64::from(opt.time) / 100. * (-f64::from(opt.aging) * self.age as f64 / 100.).exp()
            }
            _ => 0.,
        }
    }
}
pub(super) fn visible(actor: CharacterId, m: &ProjectedMessage) -> bool {
    (m.kind == EventKind::PlayerMessage
        || (m.kind == EventKind::CharacterMessage
            && m.speaker.as_deref().and_then(CharacterId::parse) == Some(actor)))
        && !m.content.trim().is_empty()
        && !m.content.contains("data:image/")
}
pub(super) fn local(
    actor: CharacterId,
    opts: &Options,
    memories: &[MemoryRecord],
    history: &[ProjectedMessage],
    skip: usize,
) -> Vec<Doc> {
    let mut out = Vec::new();
    let now = super::super::model::epoch_ms();
    if opts.memory != 0 {
        for m in memories
            .iter()
            .filter(|m| m.kind == MemoryKind::Fact && m.available_at(now))
        {
            let tag = match m.priority {
                MemoryPriority::Normal => "normal",
                MemoryPriority::Critical => "critical",
                MemoryPriority::Low => "low",
                MemoryPriority::High => "high",
            };
            if let Some(mut d) = Doc::new(Source::Memory, &m.content, tag, 0) {
                d.fact_id = Some(m.id);
                out.push(d);
            }
            if opts.graph != 0 && opts.extract != 0 {
                for relation in [
                    "最喜欢",
                    "不喜欢",
                    "喜欢",
                    "讨厌",
                    "住在",
                    "的名字是",
                    "叫",
                    "是我的",
                    "是",
                    "约定",
                ] {
                    if let Some((subject, object)) = m.content.split_once(relation)
                        && !subject.is_empty()
                        && !object.is_empty()
                        && subject.chars().count() < 28
                    {
                        let line = format!("{subject} · {relation} · {object}");
                        if let Some(doc) = Doc::new(Source::Graph, &line, "", 0) {
                            out.push(doc);
                        }
                        break;
                    }
                }
            }
        }
    }
    if opts.history != 0 {
        for (age, m) in history
            .iter()
            .rev()
            .filter(|m| visible(actor, m))
            .skip(skip)
            .enumerate()
        {
            let tag = if m.kind == EventKind::PlayerMessage {
                "user"
            } else {
                "assistant"
            };
            if let Some(doc) = Doc::new(Source::History, &m.content, tag, age) {
                out.push(doc)
            }
        }
    }
    out
}
fn cjk(ch: char) -> bool {
    matches!(ch,'\u{3400}'..='\u{9fff}'|'\u{3040}'..='\u{30ff}'|'\u{20000}'..='\u{3134f}')
}
pub(super) fn tokenize(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    let mut last = None;
    let mut pair = false;
    for ch in text.chars().chain([' ']) {
        if cjk(ch) {
            if !word.is_empty() {
                tokens.push(std::mem::take(&mut word))
            }
            if let Some(prev) = last {
                tokens.push(format!("{prev}{ch}"));
                pair = true
            }
            last = Some(ch);
        } else {
            if let Some(prev) = last.take()
                && !pair
            {
                tokens.push(String::from(prev))
            }
            pair = false;
            if ch.is_alphanumeric() {
                word.extend(ch.to_lowercase())
            } else if !word.is_empty() {
                tokens.push(std::mem::take(&mut word))
            }
        }
    }
    tokens
}
fn terms(text: &str, max: u32) -> Vec<String> {
    let mut seen = HashSet::new();
    tokenize(text)
        .into_iter()
        .filter(|t| {
            !matches!(
                t.as_str(),
                "记得"
                    | "还记"
                    | "什么"
                    | "你还"
                    | "请问"
                    | "了吗"
                    | "可以"
                    | "的"
                    | "吗"
                    | "我"
                    | "你"
                    | "了"
                    | "the"
                    | "do"
                    | "is"
                    | "of"
            ) && seen.insert(t.clone())
        })
        .take(max as usize)
        .collect()
}
fn fulltext(
    docs: &[Doc],
    tokens: &[Vec<String>],
    q: &[String],
    opt: &Options,
) -> rusqlite::Result<Vec<(usize, f64)>> {
    if q.is_empty() {
        return Ok(Vec::new());
    }
    // Transient FTS over the authorized snapshot only. No plaintext shadow history.
    let mut db = Connection::open_in_memory()?;
    db.execute_batch("PRAGMA temp_store=MEMORY;CREATE VIRTUAL TABLE corpus USING fts5(body, tokenize='unicode61');")?;
    let tx = db.transaction()?;
    {
        let mut insert = tx.prepare("INSERT INTO corpus(rowid,body) VALUES(?1,?2)")?;
        for (i, t) in tokens.iter().enumerate() {
            if docs[i].source != Source::Graph {
                insert.execute(params![i as i64 + 1, t.join(" ")])?;
            }
        }
    }
    tx.commit()?;
    let query = q
        .iter()
        .map(|s| format!("\"{s}\""))
        .collect::<Vec<_>>()
        .join(" OR ");
    let mut statement =
        db.prepare("SELECT rowid FROM corpus WHERE corpus MATCH ?1 ORDER BY rank, rowid")?;
    let mut history = 0;
    let mut memory = 0;
    let mut out = Vec::new();
    for row in statement.query_map([query], |r| r.get::<_, i64>(0))? {
        let i = row? as usize - 1;
        let (count, limit) = if docs[i].source == Source::History {
            (&mut history, opt.fts_hist)
        } else {
            (&mut memory, opt.fts_mem)
        };
        if *count < limit {
            *count += 1;
            out.push((i, 1. / f64::from(*count).sqrt()))
        }
    }
    Ok(out)
}
fn dot(v: &[f32], q: &[f32]) -> f64 {
    v.iter()
        .zip(q)
        .map(|(a, b)| a * b)
        .sum::<f32>()
        .clamp(-1., 1.) as f64
}
fn rank(
    actor: CharacterId,
    opt: &Options,
    docs: &[Doc],
    query: &str,
    vector: Option<Vec<f32>>,
    failed: bool,
) -> Result<Vec<Hit>, String> {
    let mut buckets = Vec::new();
    let mut collect = |method: Method, mut values: Vec<(usize, f64)>, limit: usize| {
        values.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let hits = values
            .into_iter()
            .take(limit)
            .map(|(i, score)| {
                let source = match docs[i].source {
                    Source::Memory => RetrievalSource::Memory,
                    Source::History => RetrievalSource::History,
                    Source::Graph => RetrievalSource::Graph,
                };
                fusion::RetrievalHit {
                    key: fusion::RetrievalKey {
                        character: actor,
                        source,
                        id: i.to_string(),
                    },
                    content: docs[i].text.clone(),
                    raw_score: Some(score),
                    metadata: BTreeMap::new(),
                }
            })
            .collect();
        buckets.push(fusion::RetrievalBucket { method, hits });
    };
    if let Some(q) = vector {
        let values = docs
            .iter()
            .enumerate()
            .filter_map(|(i, d)| {
                let score = dot(d.vector.as_ref()?, &q);
                (score >= f64::from(opt.threshold) / 100.).then_some((i, score))
            })
            .collect();
        collect(Method::Vector, values, opt.top as usize);
    }
    if opt.fts != 0 || opt.keyword != 0 || opt.graph != 0 || failed {
        let tokens: Vec<_> = docs.iter().map(|d| tokenize(&d.text)).collect();
        if opt.fts != 0 {
            collect(
                Method::Fts,
                fulltext(docs, &tokens, &terms(query, opt.fts_terms), opt)
                    .map_err(|_| "SQLite 全文索引不可用")?,
                1024,
            );
        }
        let keys = terms(query, opt.terms);
        if !keys.is_empty() {
            let mut keyword = Vec::new();
            let mut graph = Vec::new();
            for (i, t) in tokens.iter().enumerate() {
                let n = keys.iter().filter(|k| t.contains(k)).count();
                if n == 0 {
                    continue;
                }
                let coverage = n as f64 / keys.len() as f64;
                if docs[i].source == Source::Graph {
                    graph.push((i, coverage))
                } else if (opt.keyword != 0 || failed) && coverage >= f64::from(opt.minimum) / 100.
                {
                    keyword.push((i, coverage))
                }
            }
            collect(Method::Keyword, keyword, 512);
            collect(Method::Graph, graph, 128);
        }
    }
    let mode = if failed {
        FusionMode::Union
    } else {
        match opt.mode {
            1 => FusionMode::Intersect {
                min_methods: opt.methods as usize,
                require_vector: opt.require != 0,
            },
            2 => FusionMode::TwoStage,
            3 => FusionMode::Rrf { k: opt.k as usize },
            4 => FusionMode::VectorOnly,
            _ => FusionMode::Union,
        }
    };
    let fuse = |mode| {
        fusion::fuse(
            actor,
            &buckets,
            fusion::FusionConfig {
                mode,
                limit: 1024,
                minimum_graph: 0,
            },
        )
        .map_err(|e| e.to_string())
    };
    let mut hits = fuse(mode)?;
    if hits.is_empty() && ((opt.mode == 1 && opt.union != 0) || (opt.mode == 2 && opt.stage != 0)) {
        hits = fuse(FusionMode::Union)?;
    }
    let mut ranked = Vec::new();
    for hit in hits {
        let i = hit
            .key
            .id
            .parse::<usize>()
            .map_err(|_| "无效的本地检索编号")?;
        let doc = &docs[i];
        let mut score = doc.bonus(opt);
        let mut methods = Vec::new();
        for e in hit.evidence {
            let (label, weight) = match e.method {
                Method::Vector => ("向量", opt.sim),
                Method::Fts => ("全文", opt.lexical),
                Method::Keyword => ("关键词", opt.keywords),
                Method::Graph => ("图谱", opt.relation),
            };
            methods.push(label);
            let evidence = e.raw_score.unwrap_or(0.);
            score += f64::from(weight) / 100.
                * if !matches!(mode, FusionMode::Rrf { .. }) {
                    evidence
                } else {
                    f64::from(opt.k + 1) / (f64::from(opt.k) + 1. + e.rank as f64)
                };
        }
        ranked.push(Hit {
            fact_id: doc.fact_id,
            is_graph: doc.source == Source::Graph,
            source: doc.label(),
            text: doc.text.clone(),
            methods: methods.join(" + "),
            score,
        });
    }
    ranked.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut seen = HashSet::new();
    ranked.retain(|d| seen.insert(d.text.to_lowercase()));
    Ok(ranked)
}
pub(super) fn candidate_count(opt: &Options, len: usize) -> usize {
    if opt.rerank == 0 || opt.blend == 0 {
        return 0;
    }
    let mut n = len
        .min((opt.rank_top as usize).max(len * opt.rank_ratio as usize / 100))
        .min(512);
    if opt.rank_max > 0 {
        n = n.min(opt.rank_max as usize);
    }
    n
}
pub(super) fn blend_scores(hits: &mut [Hit], scores: &[f32], alpha: u32) {
    let a = f64::from(alpha) / 100.;
    let min = hits.iter().map(|h| h.score).fold(f64::INFINITY, f64::min);
    let max = hits
        .iter()
        .map(|h| h.score)
        .fold(f64::NEG_INFINITY, f64::max);
    for (item, p) in hits.iter_mut().zip(scores) {
        let linear = if max - min > 1e-9 {
            (item.score - min) / (max - min)
        } else {
            0.5
        };
        item.score = (1. - a) * linear + a * f64::from(*p);
        item.methods.push_str(" + Qwen3 重排");
    }
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
}
pub(super) fn finalize(hits: &mut Vec<Hit>, opt: &Options) {
    let count = hits.len().min(opt.limit as usize);
    if opt.graph != 0 && opt.graph_min != 0 && hits.len() > count {
        let required = (opt.graph_min as usize)
            .min(count)
            .min(hits.iter().filter(|h| h.is_graph).count());
        let mut regular = count - required;
        let mut kept = 0;
        hits.retain(|h| {
            if kept >= count || (!h.is_graph && regular == 0) {
                return false;
            }
            if !h.is_graph {
                regular -= 1;
            }
            kept += 1;
            true
        });
    }
    hits.truncate(count);
}
pub(super) struct Search {
    pub actor: CharacterId,
    pub opts: Options,
    pub docs: Vec<Doc>,
    pub query: String,
    pub tail: Vec<String>,
    pub index: bool,
    pub interactive: bool,
}
impl Recall {
    async fn vectors(&self, s: &mut Search) -> Result<(String, Option<Vec<f32>>), String> {
        let mut device = String::new();
        let mut query = None;
        if !s.index {
            let mut parts = vec![s.query.clone()];
            parts.extend(s.tail.iter().take(15).cloned());
            let (dev, rows) = self.encoder.run(&self.models, &parts).await?;
            device = dev;
            let mut mixed = vec![0.; encoder::DIM];
            let base = s.opts.decay as f32 / 100.;
            let normalizer = (0..rows.len() - 1)
                .map(|i| base.powi(i as i32))
                .sum::<f32>();
            for (i, v) in rows.iter().enumerate() {
                let weight = if i == 0 {
                    s.opts.weight as f32
                } else {
                    s.opts.previous as f32 * base.powi(i as i32 - 1) / normalizer
                };
                for (x, y) in mixed.iter_mut().zip(v) {
                    *x += *y * weight;
                }
            }
            let norm = mixed.iter().map(|x| x * x).sum::<f32>().sqrt();
            for n in &mut mixed {
                *n /= norm
            }
            if !encoder::valid(&mixed) {
                return Err("查询向量无效".into());
            }
            query = Some(mixed);
        }
        let missing: Vec<_> = s
            .docs
            .iter()
            .enumerate()
            .filter_map(|(i, d)| (d.vector.is_none() && !d.archive).then_some(i))
            .collect();
        for batch in missing.chunks(8).take(if s.index { usize::MAX } else { 2 }) {
            let texts = batch
                .iter()
                .map(|&i| s.docs[i].text.clone())
                .collect::<Vec<_>>();
            let (dev, rows) = self.encoder.run(&self.models, &texts).await?;
            device = dev;
            for (&i, vector) in batch.iter().zip(rows) {
                s.docs[i].vector = Some(vector);
            }
            let refs: Vec<_> = batch.iter().map(|&i| &s.docs[i]).collect();
            store::put(&self.path, s.actor, &refs).map_err(|_| store::ERROR)?;
        }
        if device.is_empty() {
            device = "缓存".into()
        }
        Ok((device, query))
    }

    pub(super) async fn search(
        self: &Arc<Self>,
        mut s: Search,
    ) -> Result<(Vec<Hit>, String), String> {
        let this = self.clone();
        let (mut s, mut status) = tokio::task::spawn_blocking(move || {
            let mut status = String::new();
            if s.opts.vector != 0 {
                store::cached(&this.path, s.actor, &mut s.docs).map_err(|_| store::ERROR)?;
            }
            if s.opts.archive != 0 && !s.index {
                match store::legacy(&this.root, s.actor, &s.opts) {
                    Ok(rows) => s.docs.extend(rows),
                    Err(_) => status.push_str("原版只读库不可用或正在写入 · "),
                }
            }
            Ok::<_, String>((s, status))
        })
        .await
        .map_err(|_| "索引进程中断")??;
        if s.docs.is_empty() {
            return Ok((Vec::new(), format!("{status}暂无可检索的记录")));
        }
        let mut q = None;
        let mut failed = false;
        if s.opts.vector != 0 {
            let result = if s.interactive {
                self.vectors(&mut s).await
            } else {
                self.encoder.preload(&self.models);
                if s.opts.fallback != 0 && !s.index && !self.encoder.ready().await {
                    tracing::info!(
                        "Native memory worker not ready; using configured text retrieval"
                    );
                    Err("本机语义模型预热中、正忙或不可用".into())
                } else {
                    // Keep the original inference budget for actual work
                    // and for users who explicitly disabled text fallback.
                    tokio::time::timeout(std::time::Duration::from_secs(22), self.vectors(&mut s))
                        .await
                        .unwrap_or_else(|_| Err("模型加载超时，请在面板预热".into()))
                }
            };
            match result {
                Ok((device, vector)) => {
                    q = vector;
                    let n = s.docs.iter().filter(|d| d.vector.is_some()).count();
                    status.push_str(&format!("Qwen3 · {device} · 向量 {n}/{} · ", s.docs.len()));
                }
                Err(e) if s.opts.fallback != 0 && !s.index => {
                    failed = true;
                    status.push_str(&format!("{e} · 文字检索 · "));
                }
                Err(e) => return Err(e),
            }
        } else {
            status.push_str("文字检索 · ")
        }
        if s.index {
            return Ok((Vec::new(), format!("{status}索引完成")));
        }
        let opt = s.opts.clone();
        let query = s.query.clone();
        let interactive = s.interactive;
        let mut hits = tokio::task::spawn_blocking(move || {
            rank(s.actor, &s.opts, &s.docs, &s.query, q, failed)
        })
        .await
        .map_err(|_| "排序中断")??;
        let n = candidate_count(&opt, hits.len());
        if n >= 2 {
            let budget = match (opt.rank_timeout, interactive) {
                (0, true) => 90,
                (0, false) => 12,
                (n, false) => n.min(22),
                (n, true) => n,
            };
            let docs: Vec<_> = hits[..n].iter().map(|h| h.text.as_str()).collect();
            let realtime = !interactive && opt.rank_timeout == 0;
            if realtime {
                self.reranker.preload(&self.models);
            }
            let result = if realtime && !self.reranker.ready().await {
                Err("本机重排模型预热中、正忙或不可用".into())
            } else {
                self.reranker
                    .score(&self.models, &query, &docs, u64::from(budget))
                    .await
            };
            match result {
                Ok((dev, scores)) => {
                    blend_scores(&mut hits[..n], &scores, opt.blend);
                    status.push_str(&format!("Qwen3 重排 {n} 条 · {dev} · "));
                }
                Err(e) => status.push_str(&format!("重排未完成，保留初排（{e}） · ")),
            }
        }
        finalize(&mut hits, &opt);
        status.push_str(&format!("命中 {} 条", hits.len()));
        Ok((hits, status))
    }
}
