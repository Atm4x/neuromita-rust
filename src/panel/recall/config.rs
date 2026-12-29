use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[derive(Clone, Serialize, Deserialize)]
pub struct Control {
    pub key: String,
    pub title: String,
    pub hint: String,
    pub display: String,
    pub toggle: bool,
    pub on: bool,
    pub minus: bool,
    pub plus: bool,
}

// The Core owns the editable ranges, units, Python mappings and display metadata.
// Decimal settings are stored as hundredths, including when changed from Slint.
macro_rules! controls {
    ($($(#[$attr:meta])* $name:ident: $default:expr, $min:expr, $max:expr, $step:expr, $python:literal, $title:literal, $hint:literal, $unit:literal;)*) => {
        #[derive(Debug,Clone,Serialize,Deserialize)]
        #[serde(deny_unknown_fields)]
        pub(super) struct Options { $($(#[$attr])* pub $name:u32,)* }
        impl Default for Options {
            fn default()->Self { Self { $($name:$default,)* } }
        }
        impl Options {
            pub fn from_source(root:&Path)->Result<Self,String>{
                let path=root.join("Settings/settings.json");
                if !path.exists(){return Ok(Self::default())}
                let json=std::fs::read_to_string(path).map_err(|_|"无法读取原版检索设置")?;
                let settings:Value=serde_json::from_str(json.trim_start_matches('\u{feff}')).map_err(|_|"原版设置格式错误")?;
                let mut v=Self::default();
                $(if !$python.is_empty() && let Some(raw)=settings.get($python) {
                    v.$name=read(raw,$unit).ok_or_else(||format!("原版设置 {} 不兼容",$python))?;
                })*
                if settings["RAG_USE_RRF"]==true { v.mode=3; }
                v.validate()?;
                Ok(v)
            }
            pub fn validate(&self)->Result<(),String>{
                $(if !($min..=$max).contains(&self.$name){return Err(format!("{} 超出范围",$title))})*
                Ok(())
            }
            pub fn edit(&mut self,key:&str,delta:i32)->Result<(),String>{
                if !(-1..=1).contains(&delta) {return Err("无效操作".into())}
                match key {
                    $(stringify!($name)=>{
                        let v=&mut self.$name;
                        *v=if $unit=="bool" {1-*v} else {v.saturating_add_signed(delta*$step).clamp($min,$max)};
                    })*
                    _=>return Err("没有这项检索设置".into())
                }
                self.validate()
            }
            pub fn rows(&self)->Vec<Control>{
                vec![$(Control{
                    key:stringify!($name).into(),title:$title.into(),hint:$hint.into(),
                    display:show(self.$name,$unit),toggle:$unit=="bool",on:self.$name!=0,
                    minus:self.$name!=$min,plus:self.$name!=$max,
                }),*]
            }
        }
    }
}
fn read(v: &Value, unit: &str) -> Option<u32> {
    if unit == "ttl" {
        return ["date_created", "access_weighted", "last_accessed"]
            .iter()
            .position(|&s| v == s)
            .map(|i| i as u32);
    }
    if unit == "mode" {
        return ["union", "intersect", "two_stage", "rrf", "vector"]
            .iter()
            .position(|&name| v == name)
            .map(|i| i as u32);
    }
    if let Some(b) = v.as_bool() {
        return Some(u32::from(b));
    }
    let value = v.as_f64().or_else(|| v.as_str()?.parse().ok())?;
    let scaled = value * if unit == "%" { 100. } else { 1. };
    (scaled.is_finite() && scaled >= 0. && scaled <= u32::MAX as f64).then(|| scaled.round() as u32)
}
fn show(v: u32, unit: &str) -> String {
    match unit {
        "bool" => String::new(),
        "ttl" => ["按创建时间", "按命中加权", "按最近命中"][v as usize].into(),
        "mode" => ["并集", "交集", "两阶段", "RRF", "纯向量"][v as usize].into(),
        "%" => format!("{:.2}", v as f32 / 100.),
        _ => format!("{v}{unit}"),
    }
}
fn enabled_default() -> u32 {
    1
}
fn weight_default() -> u32 {
    50
}
fn rank_default() -> u32 {
    30
}
fn blend_default() -> u32 {
    68
}
fn ratio_default() -> u32 {
    40
}
controls! {
    enabled:1,0,1,1,"RAG_ENABLED","RAG 检索","将相关片段交给当前对话模型","bool";
    memory:1,0,1,1,"RAG_SEARCH_MEMORY","长期记忆","只检索本角色有效的事实","bool";
    history:1,0,1,1,"RAG_SEARCH_HISTORY","历史对话","检索近期上下文以外的消息","bool";
    vector:1,0,1,1,"RAG_VECTOR_SEARCH_ENABLED","本地语义向量","Qwen3 0.6B · 1024 维 · 首次加载较慢","bool";
    #[serde(default)]
    rerank:0,0,1,1,"RAG_CROSS_ENCODER_ENABLED","本地语义重排","Qwen3 Reranker 0.6B · 额外占用内存或显存","bool";
    #[serde(default="rank_default")]
    rank_top:30,1,512,5,"RAG_CROSS_ENCODER_TOP_K","重排基础数量","与按比例计算的数量取较大值"," 条";
    #[serde(default="ratio_default")]
    rank_ratio:40,0,100,5,"RAG_CE_TOP_K_RATIO","重排比例","按命中总数计算，0 时仅使用基础数量","%";
    #[serde(default)]
    rank_max:0,0,512,5,"RAG_CE_MAX_ITEMS","重排条数限制","0 时不额外限制"," 条";
    #[serde(default="blend_default")]
    blend:68,0,100,5,"RAG_CROSS_ENCODER_ALPHA","重排权重","0 保留初排，1 仅使用重排相关度","%";
    #[serde(default)]
    rank_timeout:0,0,300,5,"RAG_RERANK_TIMEOUT_SEC","重排超时","0 使用面板或游戏的等待时间，超时保留原排序"," 秒";
    fts:1,0,1,1,"RAG_USE_FTS","全文检索","SQLite FTS5 · BM25 · 中文分词","bool";
    keyword:1,0,1,1,"RAG_KEYWORD_SEARCH","关键词检索","按查询词的覆盖率打分","bool";
    fallback:1,0,1,1,"RAG_FALLBACK_KEYWORD","向量故障时使用文字","故障会显示在检索状态中","bool";
    archive:0,0,1,1,"","原版记忆与对话","只读。开启后命中片段会发给当前对话模型","bool";
    graph:0,0,1,1,"RAG_SEARCH_GRAPH","关系图谱","本机事实及原版库中的实体关系","bool";
    #[serde(default)]
    graph_min:0,0,64,1,"RAG_GRAPH_MIN_RESULTS","图谱保留数","有命中时为关系图谱预留结果名额"," 条";
    extract:1,0,1,1,"GRAPH_EXTRACTION_ENABLED","关系提取","从当前可见事实提取偏好和人物关系","bool";
    automatic:1,0,1,1,"","自动记忆","回复成功后记下明确嘱托、称呼和个人偏好","bool";
    dedup:1,0,1,1,"MEMORY_DEDUP_ENABLED","记忆去重","自动记忆跳过近似的已有事实","bool";
    duplicate:80,50,100,5,"MEMORY_DEDUP_THRESHOLD","去重阈值","词项重叠度，越高越严格","%";
    capacity:50,2,256,5,"MEMORY_CAPACITY","活跃记忆容量","自动记忆达到上限时，优先保留重要和受保护的事实"," 条";
    maintain:1,0,1,1,"MEMORY_MAINTENANCE_ENABLED","容量维护","满额时允许遗忘一条低优先级事实，可恢复","bool";
    ttl:1,0,1,1,"MEMORY_TTL_ENABLED","自动记忆有效期","自动生成的事实可设到期日，手动记录默认永久","bool";
    #[serde(default="enabled_default")]
    ttl_mode:1,0,2,1,"MEMORY_TTL_MODE","遗忘计时方式","命中加权会递减延长有效期，最近命中会重计时间","ttl";
    #[serde(default="weight_default")]
    access_weight:50,0,500,5,"MEMORY_TTL_ACCESS_WEIGHT","命中权重","按命中次数的自然对数延长自动记忆有效期","%";
    #[serde(default="enabled_default")]
    use_access:1,0,1,1,"MEMORY_FORGET_USE_RETRIEVAL","容量维护参考命中次数","同一优先级先遗忘使用较少的记忆","bool";
    low:15,1,3650,1,"MEMORY_TTL_LOW_DAYS","低优先级","自动记忆有效期"," 天";
    normal:30,1,3650,1,"MEMORY_TTL_NORMAL_DAYS","普通优先级","自动记忆有效期"," 天";
    high:90,1,3650,5,"MEMORY_TTL_HIGH_DAYS","高优先级","明确嘱托的有效期，关键记忆永久保留"," 天";
    window:24,4,120,2,"","近期上下文","保留最近消息，更早的对话可通过检索找回"," 条";
    compress:1,0,1,1,"ENABLE_HISTORY_COMPRESSION_ON_LIMIT","历史压缩","超过窗口时提取早期对话要点，原文保留","bool";
    segments:6,1,24,1,"HISTORY_COMPRESSION_LAYERED_MAX_SEGMENTS","早期对话要点","按历史区间提取的片段数"," 段";
    limit:11,1,64,1,"RAG_MAX_RESULTS","最大返回数","对话还受 6000 字符总预算限制"," 条";
    threshold:40,0,100,5,"RAG_SIM_THRESHOLD","向量阈值","余弦相似度下限","%";
    top:20,1,512,5,"RAG_VECTOR_TOP_K","向量候选","按相似度保留的候选数"," 条";
    mode:0,0,4,1,"RAG_COMBINE_MODE","结果融合","并集、交集、向量再排序、倒数排名融合或纯向量","mode";
    k:60,1,500,5,"RAG_RRF_K","RRF 常数","数值越大，各排名的权重越接近","";
    methods:2,1,4,1,"RAG_INTERSECT_MIN_METHODS","交集路数","至少被几种检索方式同时命中","";
    require:1,0,1,1,"RAG_INTERSECT_REQUIRE_VECTOR","交集需要向量命中","只在交集模式下使用","bool";
    union:1,0,1,1,"RAG_INTERSECT_FALLBACK_UNION","交集为空时用并集","允许保留单路命中的结果","bool";
    stage:1,0,1,1,"RAG_TWO_STAGE_FALLBACK_UNION","两阶段为空时用并集","向量无候选时保留文本命中","bool";
    tail:1,0,15,1,"RAG_QUERY_TAIL_MESSAGES","查询上下文","加入前几条玩家消息"," 条";
    weight:85,1,100,5,"RAG_QUERY_WEIGHT_LAST_USER","当前消息权重","与前文的向量加权合并","%";
    previous:15,0,100,5,"RAG_QUERY_WEIGHT_PREV_CONTEXT","前文权重","仅在查询上下文非空时生效","%";
    decay:60,0,100,5,"RAG_QUERY_TAIL_EXP_DECAY","前文衰减","越远的玩家消息权重越小","%";
    chars:1200,64,8000,100,"RAG_QUERY_TAIL_MAX_CHARS","查询长度","限制检索上下文的总字符数"," 字";
    terms:8,1,48,1,"RAG_KEYWORDS_MAX_TERMS","关键词数量","中文二元词和外文单词"," 个";
    minimum:34,0,100,5,"RAG_KEYWORD_MIN_SCORE","关键词阈值","查询词覆盖率下限","%";
    fts_terms:8,1,48,1,"RAG_FTS_MAX_TERMS","全文检索词数","全文检索的查询长度限制"," 个";
    fts_mem:50,1,256,5,"RAG_FTS_TOP_K_MEMORIES","全文记忆候选","保留匹配度最高的长期记忆"," 条";
    fts_hist:50,1,512,5,"RAG_FTS_TOP_K_HISTORY","全文对话候选","保留匹配度最高的历史消息"," 条";
    sim:100,0,500,5,"RAG_WEIGHT_SIMILARITY","语义权重","融合时的向量分值","%";
    lexical:30,0,500,5,"RAG_WEIGHT_LEXICAL","全文权重","融合时的全文排名分值","%";
    keywords:60,0,500,5,"RAG_WEIGHT_KEYWORDS","关键词权重","融合时的覆盖率分值","%";
    priority:25,0,500,5,"RAG_WEIGHT_PRIORITY","记忆优先级权重","优先级高的命中获得额外分值","%";
    relation:150,0,500,5,"RAG_WEIGHT_GRAPH","图谱权重","关系匹配的分值","%";
    time:30,0,500,5,"RAG_WEIGHT_TIME","近期权重","提高近期历史命中的排名","%";
    aging:4,0,100,1,"RAG_TIME_DECAY_RATE","时间衰减","按历史次序衰减近期加分","%";
}
