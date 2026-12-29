//! Exact, player-directed appearance changes. Only these locally built
//! operations are passed to the Native adapter, never text from the provider.
use super::Direct;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Surface {
    Hair,
    Clothes(&'static str),
    Eye(&'static str),
}

pub(crate) struct Look {
    surface: Option<Surface>,
    pub(crate) command: Option<Value>,
    pub(crate) label: &'static str,
}

impl Look {
    fn request(
        surface: Option<Surface>,
        label: &'static str,
        fact: &str,
        cmd: Option<Value>,
    ) -> Direct {
        let mut d = Direct::explain(fact);
        d.look = Some(Self {
            surface,
            command: cmd,
            label,
        });
        d
    }
    fn apply(label: &'static str, fact: &str, cmd: Value) -> Direct {
        Self::request(None, label, fact, Some(cmd))
    }
}

// Labels match Native's MitaFaceBlendShape enum. Names can be entered
// exactly as printed in the console, or as one of the Chinese equivalents.
pub(crate) const SHAPES: &[(&str, &str)] = &[
    ("ManiacPupils", "瞳孔|疯狂瞳孔|缩瞳"),
    ("Blink", "眨眼|双眼闭合"),
    ("RightEyeBlink", "右眼眨眼|闭右眼|眨右眼"),
    ("LeftEyeBlink", "左眼眨眼|闭左眼|眨左眼"),
    ("CozyBlink", "放松闭眼"),
    ("EyesSquints", "眯眼"),
    ("YandereSquints", "病娇眯眼"),
    ("EyesWonder", "睁大眼|惊奇眼"),
    ("EyesAngry", "瞪眼|生气眼"),
    ("EyeBrowsUp", "抬眉|眉毛上抬"),
    ("EyeBrowsDown", "压眉|眉毛下压"),
    ("EyeBrowLeftUp", "挑左眉"),
    ("EyeBrowRightUp", "挑右眉"),
    ("SmileSmall", "浅笑"),
    ("SmileMiddle", "中笑"),
    ("SmileColon3", "猫嘴笑"),
    ("SmileColonGreater", "尖嘴笑"),
    ("SmileBig", "大笑|嘴角"),
    ("SmileStrange", "怪笑"),
    ("SmileManiac", "邪笑|狂笑"),
    ("SmileManiacBig", "大邪笑|疯狂大笑"),
    ("SmileTricky", "狡黠笑"),
    ("AkwardSmile", "尴尬笑"),
    ("AkwardSmile2", "尴尬笑2"),
    ("ASmile", "张嘴笑"),
    ("AnnoySmall", "轻微不满"),
    ("AnnoyMiddle", "中度不满"),
    ("AnnoyBig", "强烈不满"),
    ("Annoy8", "八字嘴"),
    ("A", "啊嘴型"),
    ("O", "哦嘴型"),
    ("Sniff", "吸鼻子"),
    ("PuffCheeks", "鼓腮|鼓起脸颊"),
    ("AnnoyToLeft", "歪嘴"),
    ("TongueA", "伸舌"),
    ("TongueSide", "侧吐舌"),
    ("TongueSmile", "吐舌笑"),
    ("TongueTricky", "调皮吐舌"),
    ("ScaryFace", "恐怖脸"),
];
const PARTS: &[(&str, &str)] = &[
    (
        "All",
        "衣服|衣服整体|全套衣服|全身衣服|整套衣服|服装|全部衣服|全部",
    ),
    ("Sweater", "毛衣|上衣"),
    ("Skirt", "裙子|裙装|裙"),
    ("Shoes", "鞋子|鞋"),
    ("Pantyhose", "连裤袜|丝袜|袜子"),
    ("Gloves", "手套"),
    ("Attribute", "配饰"),
    ("FullBody", "连体装"),
    ("Mask", "面具"),
    ("Clothes", "服装主体"),
];
const EYES: &[(&str, &str)] = &[
    ("Hearts", "爱心眼|桃心眼|心形眼|眼睛的爱心"),
    ("MagicEye", "魔法眼|魔眼"),
    ("MagicEyeInner", "内圈魔法眼|魔法眼内圈|内层魔眼"),
    ("MagicEyeLarge", "大魔法眼|大型魔眼|大魔眼"),
];

fn name(list: &[(&'static str, &str)], input: &str) -> Option<&'static str> {
    list.iter()
        .find(|(id, names)| id.eq_ignore_ascii_case(input) || names.split('|').any(|n| n == input))
        .map(|pair| pair.0)
}

fn strip<'a>(s: &'a str, prefixes: &[&str]) -> &'a str {
    prefixes
        .iter()
        .find_map(|p| s.strip_prefix(p))
        .unwrap_or(s)
        .trim_start()
}

fn color(s: &str) -> Option<[u8; 3]> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return Some([
            u8::from_str_radix(&hex[..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..], 16).ok()?,
        ]);
    }
    let channels = strip(s, &["RGB", "rgb"]).trim();
    let channels = channels
        .strip_prefix('(')
        .and_then(|n| n.strip_suffix(')'))
        .unwrap_or(channels);
    if channels.contains([',', '，']) {
        let mut it = channels.split([',', '，']).map(str::trim);
        let rgb = [
            it.next()?.parse().ok()?,
            it.next()?.parse().ok()?,
            it.next()?.parse().ok()?,
        ];
        return it.next().is_none().then_some(rgb);
    }
    let s = s
        .strip_suffix("色的")
        .or_else(|| s.strip_suffix('色'))
        .unwrap_or(s);
    Some(match s {
        "红" | "正红" | "大红" | "纯红" => [255, 0, 0],
        "黑" | "纯黑" | "墨黑" | "乌黑" => [0, 0, 0],
        "白" | "纯白" | "雪白" => [255, 255, 255],
        "蓝" | "纯蓝" => [0, 0, 255],
        "浅蓝" | "天蓝" => [135, 206, 235],
        "深蓝" => [0, 0, 139],
        "绿" | "纯绿" => [0, 255, 0],
        "浅绿" | "薄荷绿" => [144, 238, 144],
        "墨绿" => [0, 100, 70],
        "黄" => [255, 255, 0],
        "金" | "金黄" => [255, 215, 0],
        "银" | "银灰" => [192, 192, 192],
        "粉" | "粉红" => [255, 105, 180],
        "浅粉" | "樱花粉" => [255, 182, 193],
        "橙" | "橘" | "橘黄" => [255, 165, 0],
        "橘红" => [255, 69, 0],
        "紫" | "紫罗兰" => [150, 50, 200],
        "淡紫" | "浅紫" => [205, 170, 255],
        "深紫" => [75, 0, 130],
        "青" | "青蓝" => [0, 255, 255],
        "青绿" => [0, 206, 161],
        "品红" | "洋红" => [255, 0, 255],
        "棕" | "咖啡" | "褐" => [139, 69, 19],
        "深棕" => [80, 40, 26],
        "灰" => [128, 128, 128],
        "酒红" | "深红" => [139, 0, 0],
        "玫红" => [227, 0, 117],
        _ => return None,
    })
}

fn surface(s: &str) -> Option<Surface> {
    let s = strip(s, &["你自己的", "你的", "自己"]);
    if matches!(
        s,
        "发色" | "头发" | "头发的颜色" | "头发颜色" | "头发的发色" | "发丝" | "头发的色彩"
    ) {
        Some(Surface::Hair)
    } else {
        name(PARTS, s)
            .map(Surface::Clothes)
            .or_else(|| name(EYES, s).map(Surface::Eye))
    }
}

fn recolor(target: Surface, value: &str) -> Option<Direct> {
    let value = strip(
        value,
        &[
            "改成", "染成", "换成", "变成", "调成", "设为", "改为", "为", "成", "用",
        ],
    );
    if matches!(
        value,
        "原色"
            | "原来的颜色"
            | "原本的颜色"
            | "本来的颜色"
            | "默认颜色"
            | "默认"
            | "恢复"
            | "复原"
            | "还原"
            | "重置"
    ) {
        return match target {
            Surface::Hair => Some(Look::apply(
                "恢复发色",
                "恢复头发原色，同时关掉头发发光。",
                json!({"op":"hair_reset"}),
            )),
            Surface::Clothes("All") => Some(Look::apply(
                "恢复衣服颜色",
                "去掉自定义衣服染色，保留穿搭。",
                json!({"op":"tint_reset"}),
            )),
            _ => None,
        };
    }
    if matches!(
        value,
        "" | "颜色"
            | "其他颜色"
            | "别的颜色"
            | "一种颜色"
            | "个颜色"
            | "什么颜色"
            | "换个颜色"
            | "换个色"
            | "换颜色"
            | "换一种颜色"
            | "换一下颜色"
            | "换色"
            | "染色"
            | "染个色"
            | "染一下"
            | "变个颜色"
    ) {
        return Some(Look::request(
            Some(target),
            "选择颜色",
            "还没选定颜色，这次不改动。用自己的口气问他想看什么颜色，别说已经换好了。",
            None,
        ));
    }
    let [r, g, b] = color(value)?;
    let (op, part, label) = match target {
        Surface::Hair => ("hair", "", "头发染色"),
        Surface::Clothes(part) => ("tint", part, "衣服染色"),
        Surface::Eye("Hearts") => {
            return Some(Direct::explain("爱心眼的颜色固定，只能打开或关闭。"));
        }
        Surface::Eye(id) => ("eye_color", id, "魔法眼调色"),
    };
    let fact = format!(
        "玩家选的是{value}，准备尝试{label}。顺着这次选色聊，不要说已经成功，也不重复询问颜色。"
    );
    Some(Look::request(
        Some(target),
        label,
        &fact,
        Some(json!({"op":op,"name":part,"r":r,"g":g,"b":b})),
    ))
}

fn colors(s: &str, recent: Option<Surface>) -> Option<Direct> {
    let glow = match s {
        "开启头发发光"
        | "打开头发发光"
        | "让头发发光"
        | "头发发光"
        | "让你的头发发光"
        | "打开头发的发光效果"
        | "开启发光头发"
        | "头发发光开"
        | "/头发发光开"
        | "/头发发光 开" => true,
        "取消头发发光" | "关闭头发发光" | "头发别发光" | "头发别发光了" | "关掉头发发光"
        | "头发停止发光" | "头发发光关" | "/头发发光关" | "/头发发光 关" => {
            false
        }
        _ => return dye(s, recent),
    };
    Some(Look::request(
        Some(Surface::Hair),
        "头发发光",
        if glow {
            "试着让头发发光，保留发色。"
        } else {
            "关掉头发发光，保留发色。"
        },
        Some(json!({"op":"hair_glow","enabled":glow})),
    ))
}

fn dye(s: &str, recent: Option<Surface>) -> Option<Direct> {
    if matches!(
        s,
        "/恢复发色"
            | "恢复原来的发色"
            | "恢复原本的发色"
            | "恢复发色"
            | "还原发色"
            | "头发恢复原色"
            | "把头发恢复原色"
            | "恢复头发颜色"
            | "重置发色"
            | "取消染发"
            | "把头发变回原来的颜色"
            | "染回原色"
    ) {
        return recolor(Surface::Hair, "原色");
    }
    if matches!(
        s,
        "/恢复衣服颜色"
            | "取消衣服染色"
            | "恢复衣服颜色"
            | "恢复衣服原色"
            | "清除衣服染色"
            | "恢复服装原色"
    ) {
        return recolor(Surface::Clothes("All"), "原色");
    }
    if let Some(rest) = s
        .strip_prefix("/染衣")
        .or_else(|| s.strip_prefix("/衣服染色"))
    {
        let rest = rest.trim();
        // An RGB triplet can itself contain spaces, e.g. 8, 32, 240.
        let (part, v) = rest
            .split_once(' ')
            .and_then(|(part, v)| name(PARTS, part).map(|slot| (slot, v.trim_start())))
            .unwrap_or(("All", rest));
        return recolor(Surface::Clothes(part), v);
    }
    if let Some(v) = ["换成", "染成", "换个", "换一个", "试试"]
        .iter()
        .find_map(|prefix| s.strip_prefix(prefix))
        .and_then(|rest| {
            rest.strip_suffix("头发")
                .or_else(|| rest.strip_suffix("发色"))
        })
        && color(v).is_some()
    {
        // An explicit hair target wins over a previous clothing colour turn.
        return recolor(Surface::Hair, v);
    }
    if let Some(v) = s
        .strip_prefix("/染发")
        .or_else(|| s.strip_prefix("/发色"))
        .or_else(|| s.strip_prefix("染头发"))
        .or_else(|| s.strip_prefix("染发"))
    {
        return recolor(Surface::Hair, v.trim());
    }
    if matches!(
        s,
        "给你的头发换个颜色"
            | "给头发换个颜色"
            | "换个发色"
            | "换一下发色"
            | "换头发颜色"
            | "换发色"
            | "换个头发颜色"
            | "给你的头发染个色"
            | "给头发染个色"
            | "给你染个头发"
            | "给你染个发"
            | "换一下头发的颜色"
            | "换一下头发颜色"
            | "头发能染色"
            | "能染头发"
            | "可以染头发"
            | "给你染发"
            | "染个头发"
    ) {
        return recolor(Surface::Hair, "");
    }
    if let Some(p) = s
        .strip_prefix("染成")
        .or_else(|| s.strip_prefix("染个"))
        .or_else(|| s.strip_prefix("再染成"))
    {
        return recolor(recent.unwrap_or(Surface::Hair), p);
    }
    let noun = strip(s, &["帮我把", "试着把", "把", "给", "让"]);
    for sep in [
        "的颜色换成",
        "的颜色改成",
        "的颜色调成",
        "的颜色变成",
        "颜色换成",
        "的颜色改为",
        "的颜色变为",
        "的颜色换为",
        "重新染成",
        "染成",
        "染为",
        "染上",
        "改成",
        "改为",
        "变成",
        "变为",
        "换成",
        "换为",
        "调成",
        "换个颜色",
        "换颜色",
        "换一种颜色",
        "换个色",
        "换色",
        "染色",
        "染个色",
        "染个",
        "染一下",
        "染",
    ] {
        if let Some((first, value)) = noun.split_once(sep)
            && let Some(target) = surface(first)
        {
            // Never turn an outfit selection into a custom tint.
            if matches!(target, Surface::Clothes(_)) && !sep.contains('染') && !sep.contains("颜色")
            {
                return None;
            }
            return recolor(target, value);
        }
    }
    let target = recent?;
    if matches!(s, "染" | "染一下" | "换" | "换一下") {
        return Some(Look::request(
            Some(target),
            "确认颜色",
            "刚才的选色请求已提交，当前没有新的颜色。不重复操作，也别承诺已经变色。",
            None,
        ));
    }
    let next = strip(
        s,
        &[
            "没有成功，那",
            "没有成功，",
            "没成功，那",
            "那就",
            "那",
            "还是",
            "改用",
            "就用",
            "就",
            "再",
            "我要",
            "试试",
        ],
    );
    let next = strip(next, &["换个", "换一个", "换成", "改成", "试试", "用"]);
    recolor(target, next.trim_end_matches("试试"))
}
fn eyes(s: &str) -> Option<Direct> {
    if matches!(
        s,
        "关闭所有眼部特效"
            | "取消所有眼部特效"
            | "关闭眼睛特效"
            | "清除眼部特效"
            | "/眼效 关闭全部"
            | "/眼效 全关"
    ) {
        return Some(Look::apply(
            "清除眼效",
            "关掉所有眼睛特效。",
            json!({"op":"eyes_off"}),
        ));
    }
    let manual = s.strip_prefix("/眼效 ");
    let s = manual.unwrap_or(s);
    if let Some((id, v)) = s.split_once(' ') {
        let eye = name(EYES, id)?;
        if !matches!(v, "开" | "关") {
            return recolor(Surface::Eye(eye), v);
        }
    }
    let off = strip(s, &["关闭", "取消", "关掉", "清除", "停用"]);
    let (on, left) = if s != off {
        (false, off)
    } else {
        (
            true,
            strip(s, &["开启", "开一下", "打开", "来个", "使用", "显示"]),
        )
    };
    let left = left
        .strip_suffix("能使用")
        .or_else(|| left.strip_suffix("能用"))
        .or_else(|| left.strip_suffix("可以用"))
        .unwrap_or(left);
    let (id, on) = if let Some((key, switch)) = left.split_once(' ') {
        (key, switch == "开")
    } else {
        (left, on)
    };
    let eye = name(EYES, id)?;
    if eye == "Hearts" && manual.is_none() && !s.contains(' ') {
        return None;
    } // Spoken hearts use the existing LoveEyes path.
    Some(Look::request(
        Some(Surface::Eye(eye)),
        if eye == "Hearts" {
            "爱心眼"
        } else {
            "魔法眼"
        },
        if on {
            "打开玩家指定的眼睛特效。"
        } else {
            "关掉指定的眼睛特效。"
        },
        Some(json!({"op":if on {"eye_on"}else{"eye_off"},"name":eye})),
    ))
}

fn blend(s: &str) -> Option<Direct> {
    if matches!(
        s,
        "/捏脸 恢复"
            | "/捏脸 清除"
            | "/面部 清除"
            | "清除表情权重"
            | "取消捏脸"
            | "清除捏脸"
            | "恢复五官"
    ) {
        return Some(Look::apply(
            "清除面部微调",
            "清除手动调整的五官权重。",
            json!({"op":"blend_clear"}),
        ));
    }
    if matches!(
        s,
        "/表情 全部重置" | "重置整张脸" | "重置所有表情" | "清除全部表情和眼部特效"
    ) {
        return Some(Look::apply(
            "重置面部",
            "清除全部表情、面部微调、眼效和眼镜。",
            json!({"op":"face_reset"}),
        ));
    }
    let manual = s
        .strip_prefix("/捏脸 ")
        .or_else(|| s.strip_prefix("/面部 "));
    let (key, value) = if let Some(args) = manual {
        args.trim().split_once(' ')?
    } else {
        let body = strip(s, &["把", "将"]);
        body.split_once("调到")
            .or_else(|| body.split_once("调成"))
            .or_else(|| body.split_once("设为"))?
    };
    let id = name(SHAPES, key.trim())?;
    let value = value
        .trim()
        .trim_end_matches(['%', '％'])
        .parse::<u8>()
        .ok()?;
    if value > 100 {
        return None;
    }
    let fact = format!(
        "准备按玩家说的调节{}的幅度。回应他的想法，不报参数。",
        key.trim()
    );
    Some(Look::apply(
        "面部微调",
        &fact,
        json!({"op":"blend","name":id,"value":value}),
    ))
}

fn wide_smile(s: &str) -> Option<Direct> {
    let (shape, mood, label, fact) = match s {
        "要笑的很大" | "要笑得很大" | "笑的很大" | "笑得很大" | "笑的更大点" | "笑得更大点"
        | "笑得更大一点" | "笑得再大点" | "笑得再大一点" | "笑大一点" | "笑得更大"
        | "笑得很夸张" | "咧嘴大笑" | "大笑" | "大笑一个" => (
            "SmileBig",
            "smileteeth",
            "咧嘴大笑",
            "这次把嘴角咧得更大，顺着他想看夸张笑容的意思接话。",
        ),
        "还需要更大点，那种邪笑"
        | "还需要更大点,那种邪笑"
        | "夸张的邪笑"
        | "大邪笑"
        | "邪笑得更大一点"
        | "疯狂大笑" => (
            "SmileManiacBig",
            "smilestrange",
            "夸张的邪笑",
            "这次换成夸张的邪笑，按自己的性格回应他的玩笑。",
        ),
        _ => return None,
    };
    Some(Look::apply(
        label,
        fact,
        json!({"op":"wide_smile","name":shape,"mood":mood,"value":90}),
    ))
}

fn shape_present(ctx: &Value, id: &str) -> bool {
    ctx["face_shapes"]
        .as_str()
        .is_none_or(|names| names.split(',').any(|value| value == id))
}

fn parse_for(text: &str, recent: Option<Surface>, ctx: &Value) -> Option<Direct> {
    if text.len() > 220 || text.contains(['\n', '\r', '“', '”', '「', '」', '"', '[', ']']) {
        return None;
    }
    let s = text
        .trim()
        .trim_end_matches(['。', '！', '!', '？', '?', '～', '~']);
    if matches!(s, "/外观帮助" | "/外观列表") {
        return Some(Direct::explain(
            "用 /染发 粉色、/头发发光 开、/恢复发色、/染衣 裙子 紫色 或 /恢复衣服颜色。/眼效 魔法眼 开，也能指定颜色。/捏脸列表 可翻页，/捏脸 嘴角 60 调整数值。说「脸红20秒」「一直保持开心脸红」或「取消脸红」。",
        ));
    }
    if let Some(number) = s.strip_prefix("/捏脸列表") {
        let page = if number.trim().is_empty() {
            1
        } else {
            number.trim().parse::<usize>().unwrap_or(0)
        };
        let available = SHAPES
            .iter()
            .filter(|(id, _)| shape_present(ctx, id))
            .collect::<Vec<_>>();
        if available.is_empty() {
            return Some(Direct::explain("当前角色暂未开放五官微调。"));
        }
        let pages = available.len().div_ceil(10);
        let Some(items) = page
            .checked_sub(1)
            .and_then(|p| available.chunks(10).nth(p))
        else {
            return Some(Direct::explain(format!(
                "共 {pages} 页，用 /捏脸列表 加页码翻页。"
            )));
        };
        let names = items
            .iter()
            .filter_map(|(_, labels)| labels.split('|').next())
            .collect::<Vec<_>>()
            .join("、");
        return Some(Direct::explain(format!(
            "面部微调第 {page}/{pages} 页。{names}。用 /捏脸 名称 0–100 调整，0 恢复单项，/捏脸 清除 恢复全部。"
        )));
    }
    let s = strip(
        s,
        &[
            "行吧，",
            "行吧,",
            "不对，",
            "不对,",
            "好呀，",
            "好吧，",
            "那好，",
            "那你",
            "请你",
            "麻烦你",
            "请",
            "那",
        ],
    );
    let s = strip(
        s,
        &[
            "你能不能",
            "你可不可以",
            "你可以",
            "你能",
            "能不能",
            "可以",
            "能",
            "你",
        ],
    );
    let s = strip(s, &["现在", "先", "试着"]);
    let s = s
        .strip_suffix("可以吗")
        .or_else(|| s.strip_suffix("好吗"))
        .or_else(|| s.strip_suffix("行吗"))
        .unwrap_or(s)
        .trim_end_matches(['吗', '吧', '呀', '啊', '呢', '嘛'])
        .trim_end_matches(['，', ','])
        .trim_end();
    let s = s
        .strip_suffix("给我看看")
        .or_else(|| s.strip_suffix("看看"))
        .unwrap_or(s);
    if let Some(d) = wide_smile(s)
        .or_else(|| blend(s))
        .or_else(|| eyes(s))
        .or_else(|| colors(s, recent))
    {
        return Some(d);
    }
    if [
        "/染发",
        "/发色",
        "/头发发光",
        "/染衣",
        "/衣服染色",
        "/眼效",
        "/捏脸",
        "/面部",
    ]
    .iter()
    .any(|p| s.starts_with(p))
    {
        return Some(Direct::explain(
            "可以这样输入 /染发 红色、/染发 #3366FF、/染衣 裙子 紫色、/头发发光 关、/眼效 魔法眼 开、/捏脸 嘴角 60。",
        ));
    }
    None
}

fn sections(ctx: &Value) -> [&str; 5] {
    [
        "intent_rules",
        "runtime_rules",
        "world_state",
        "runtime_static_catalog",
        "runtime_capabilities",
    ]
    .map(|k| ctx[k].as_str().unwrap_or_default())
}

fn ready(ctx: &Value) -> bool {
    !super::restricted(ctx)
        && !super::outing::active(ctx)
        && !super::interacting(ctx)
        && ctx["world_state"]
            .as_str()
            .is_some_and(|s| s.contains("Posture: standing"))
}

fn enabled(sections: &[&str]) -> bool {
    let has = |needle: &str| sections.iter().any(|s| s.contains(needle));
    (has("Face/Eye controls") || has("Face/eye controls"))
        && !has("Face/Eye system is not available")
        && !has("Face/eye system is not available")
        && !has("Face/eye is not available")
}

pub(super) fn append_rows(ctx: &Value, rows: &mut Vec<crate::panel::model::ActionRow>) {
    use crate::panel::model::ActionRow;
    if !ready(ctx) {
        return;
    }
    let sections = sections(ctx);
    // Keep the available quick picks small. Typed colours and intermediate
    // weights use exactly the same parser and live capability checks.
    for (id, title, options) in [
        (
            "appearance.hair.recolor",
            "头发染色",
            &[
                ("红", "/染发 红色"),
                ("粉", "/染发 粉色"),
                ("黑", "/染发 黑色"),
            ][..],
        ),
        (
            "appearance.hair.glow",
            "头发发光",
            &[("开", "/头发发光 开"), ("关", "/头发发光 关")][..],
        ),
        (
            "appearance.hair.reset",
            "恢复发色",
            &[("恢复", "/恢复发色")][..],
        ),
        (
            "appearance.clothes.recolor",
            "衣服染色",
            &[
                ("紫", "/染衣 紫色"),
                ("蓝", "/染衣 蓝色"),
                ("粉", "/染衣 粉色"),
            ][..],
        ),
        (
            "appearance.clothes.reset",
            "恢复衣服颜色",
            &[("恢复", "/恢复衣服颜色")][..],
        ),
    ] {
        if sections.iter().any(|s| s.contains(id)) {
            let mut row = ActionRow::new("face", title, id, "外观");
            for (word, cmd) in options {
                row.add(word, (*cmd).into())
            }
            rows.push(row);
        }
    }
    if !enabled(&sections) {
        return;
    }
    for (id, labels) in EYES {
        // LoveEyesOn / Off are already in the regular face list.
        if *id == "Hearts" || !eye_available(&sections, id, false) {
            continue;
        }
        let label = labels.split('|').next().unwrap_or(id);
        let mut row = ActionRow::new("face", label, id, "眼效");
        row.add("开", format!("/眼效 {label} 开"));
        row.add("关", format!("/眼效 {label} 关"));
        if eye_available(&sections, id, true) {
            row.add("紫", format!("/眼效 {label} 紫色"));
        }
        rows.push(row);
    }
    for (label, code, command) in [
        ("关闭全部眼效", "eyes_off", "/眼效 全关"),
        ("清除五官微调", "blend_clear", "/捏脸 清除"),
        ("重置所有表情", "face_reset", "/表情 全部重置"),
    ] {
        let mut row = ActionRow::new("face", label, code, "清除");
        row.add("执行", command.into());
        rows.push(row);
    }
    for (id, names) in SHAPES {
        if !shape_present(ctx, id) {
            continue;
        }
        let label = names.split('|').next().unwrap_or(id);
        let mut row = ActionRow::new("face", label, id, "五官微调");
        for weight in ["0", "50", "100"] {
            row.add(weight, format!("/捏脸 {label} {weight}"));
        }
        rows.push(row);
    }
}

/// Use only the immediately preceding successful turn with the same actor
/// and room, checked by the caller. An isolated colour word does nothing.
pub(crate) fn plan(
    text: &str,
    ctx: &Value,
    previous: Option<&Look>,
    enhanced: bool,
) -> Option<Direct> {
    let mut d = parse_for(text, previous.and_then(|p| p.surface), ctx)?;
    let Some(look) = d.look.as_ref() else {
        return Some(d);
    };
    if !ready(ctx) {
        return Some(Direct::explain("等在同一场景站稳再试，刚才没有改变外观。"));
    }
    let Some(cmd) = &look.command else {
        return Some(d);
    };
    let op = cmd["op"].as_str()?;
    let sections = sections(ctx);
    let rules = |needle: &str| sections.iter().any(|s| s.contains(needle));
    if op == "wide_smile" && !enhanced {
        return None; // Fall back to the registered expression on older clients.
    }
    let native = match op {
        "hair" => Some("appearance.hair.recolor"),
        "hair_reset" => Some("appearance.hair.reset"),
        "hair_glow" => Some("appearance.hair.glow"),
        "tint" => Some("appearance.clothes.recolor"),
        "tint_reset" => Some("appearance.clothes.reset"),
        _ => None,
    };
    if let Some(kind) = native {
        if !rules(kind) {
            return Some(Direct::explain(
                "游戏没有开放这项染色操作，这次没有更改外观。",
            ));
        }
        if !enhanced {
            let payload = match op {
                "hair" => json!({"r":cmd["r"],"g":cmd["g"],"b":cmd["b"]}),
                "tint" => json!({"part":cmd["name"],"r":cmd["r"],"g":cmd["g"],"b":cmd["b"]}),
                "hair_glow" => json!({"enabled":cmd["enabled"]}),
                _ => json!({}),
            };
            d.segment.intents.push(crate::turn::SegmentIntent {
                kind: kind.into(),
                payload: payload.as_object()?.clone(),
            });
        }
    } else if !enhanced
        || !enabled(&sections)
        || (matches!(op, "blend" | "wide_smile") && !shape_present(ctx, cmd["name"].as_str()?))
        || (op.starts_with("eye_")
            && !eye_available(&sections, cmd["name"].as_str()?, op == "eye_color"))
    {
        return Some(Direct::explain("当前角色或客户端没有开放这项面部控制。"));
    }
    Some(d)
}

fn eye_available(sections: &[&str], name: &str, color: bool) -> bool {
    sections.iter().flat_map(|s| s.lines()).any(|line| {
        let Some((category, ids)) = line.trim().split_once(':') else {
            return false;
        };
        (category == "Eye effect IDs (runtime color supported)"
            || (!color && category == "Eye effect IDs (fixed color)"))
            && ids.split(',').any(|entry| {
                entry
                    .split(['(', '.'])
                    .next()
                    .is_some_and(|id| id.trim() == name)
            })
    })
}

pub(crate) fn inspect(text: &str) -> Option<String> {
    if let Some((name, seconds)) = blush_request(blush_text(text), None) {
        let how_long = if seconds == 0 {
            "直到手动取消".to_owned()
        } else {
            format!("{seconds} 秒")
        };
        return Some(format!("表情 · {name} · {how_long}"));
    }
    let d = parse_for(text, None, &Value::Null)?;
    match d.look {
        Some(look) => Some(format!("{} · 需游戏确认角色和场景条件", look.label)),
        None => d.local_reply,
    }
}

fn blush_text(input: &str) -> &str {
    let s = input
        .trim()
        .trim_end_matches(['！', '。', '？', '?', '!', '吧', '吗', '啊', '呀']);
    let s = s.strip_prefix("/表情 ").unwrap_or(s).trim_start();
    strip(
        s,
        &[
            "就是那种",
            "那种",
            "你可以",
            "你能",
            "请你",
            "你",
            "能",
            "可以",
        ],
    )
}

pub(crate) fn extend_blush(
    input: &str,
    scene: &crate::game_context::GameRuntimeContext,
    recent: Option<&Direct>,
    enhanced: bool,
) -> Option<Direct> {
    let (name, seconds) = blush_request(blush_text(input), recent)?;
    if !enhanced {
        return Some(Direct::explain("当前客户端只能显示短暂的脸红。"));
    }
    let mut order = super::direct(name, scene)?;
    order.blush_seconds = Some(seconds);
    Some(order)
}

fn blush_duration(s: &str) -> Option<(&str, u8)> {
    if let Some(prefix) = s.strip_suffix("半分钟") {
        return Some((prefix.trim_end(), 30));
    }
    if let Some(prefix) = s.strip_suffix("一分钟").or_else(|| s.strip_suffix("1分钟")) {
        return Some((prefix.trim_end(), 60));
    }
    let body = s
        .strip_suffix("秒")
        .or_else(|| s.strip_suffix("秒钟"))?
        .trim_end();
    let prefix =
        body.trim_end_matches(|c: char| c.is_ascii_digit() || "一二三四五六七八九十".contains(c));
    let number = &body[prefix.len()..];
    let digit = |s: &str| {
        ["一", "二", "三", "四", "五", "六", "七", "八", "九"]
            .iter()
            .position(|d| *d == s)
            .map(|n| n as u8 + 1)
    };
    let seconds = if let Some((tens, ones)) = number.split_once('十') {
        let tens = if tens.is_empty() { 1 } else { digit(tens)? };
        let ones = if ones.is_empty() { 0 } else { digit(ones)? };
        tens * 10 + ones
    } else {
        digit(number).or_else(|| number.parse::<u8>().ok())?
    };
    (3..=60)
        .contains(&seconds)
        .then_some((prefix.trim_end(), seconds))
}

fn blush_request(input: &str, recent: Option<&Direct>) -> Option<(&'static str, u8)> {
    let s = strip(input, &["再", "让"]);
    let long = [
        "久一点",
        "久点",
        "久一些",
        "长一点",
        "长点",
        "多一会儿",
        "多一会",
    ]
    .iter()
    .find_map(|suffix| s.strip_suffix(suffix));
    let explicit = blush_duration(s);
    let (base, seconds) = if let Some((prefix, duration)) = long.map(|p| (p, 25)).or(explicit) {
        let base = [
            "可以维持",
            "可以保持",
            "再保持",
            "再维持",
            "保持",
            "维持",
            "持续",
            "再",
        ]
        .iter()
        .find_map(|suffix| prefix.strip_suffix(suffix))
        .unwrap_or(prefix);
        (strip(base, &["保持", "维持", "持续"]), duration)
    } else if matches!(s, "保持住" | "一直保持" | "别自动消退") {
        ("", 0)
    } else {
        let base = ["一直保持", "一直维持", "一直", "保持", "持续"]
            .iter()
            .find_map(|p| s.strip_prefix(p))
            .filter(|s| !s.is_empty())?;
        (base, 0)
    };
    let name = match base.strip_suffix("的样子").unwrap_or(base) {
        "脸红" | "红着脸" => "脸红",
        "开心脸红" | "开心的脸红" | "开心地脸红" => "开心脸红",
        "满脸通红" | "非常害羞" => "满脸通红",
        "害羞" => "害羞",
        "" => {
            let segment = &recent?.segment;
            match segment.face_params.first().map(String::as_str) {
                Some("HappyBlush") => "开心脸红",
                Some("VeryShy") => "满脸通红",
                Some("Shy") => "脸红",
                None if segment.emotions == ["shy"] => "害羞",
                _ => return None,
            }
        }
        _ => return None,
    };
    Some((name, seconds))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(text: &str, recent: Option<Surface>) -> Option<Direct> {
        parse_for(text, recent, &Value::Null)
    }

    #[test]
    fn unsupported_mesh_shapes_are_absent_from_lists_buttons_and_commands() {
        let ctx = json!({"world_state":"Posture: standing.\nFace/Eye controls v4","face_shapes":"SmileBig,ManiacPupils"});
        let mut rows = vec![];
        append_rows(&ctx, &mut rows);
        assert_eq!(rows.iter().filter(|row| row.note == "五官微调").count(), 2);
        let menu = plan("/捏脸列表", &ctx, None, true)
            .unwrap()
            .local_reply
            .unwrap();
        assert!(menu.contains("瞳孔") && !menu.contains("恐怖脸"));
        assert!(
            plan("/捏脸 ScaryFace 60", &ctx, None, true)
                .unwrap()
                .look
                .is_none()
        );
        assert!(
            plan("/捏脸 瞳孔 60", &ctx, None, true)
                .unwrap()
                .look
                .is_some()
        );
    }
    fn result(s: &str, previous: Option<Surface>) -> Value {
        parse(s, previous)
            .and_then(|d| d.look?.command)
            .unwrap_or(Value::Null)
    }
    #[test]
    fn native_colour_turns_keep_the_requested_object() {
        let ask = parse("给你的头发换个颜色吧。", None).unwrap().look.unwrap();
        assert_eq!(ask.surface, Some(Surface::Hair));
        assert!(ask.command.is_none());
        let red = json!({"op":"hair","name":"","r":255,"g":0,"b":0});
        assert_eq!(result("红色", ask.surface), red);
        assert_eq!(result("行吧，你染成红色吧。", ask.surface), red);
        assert_eq!(result("把你的头发染成#ff0000", None), red);
        assert_eq!(result("/染发 255,0,0", None), red);
        assert_eq!(result("换成红色的头发", Some(Surface::Clothes("All"))), red);
        assert_eq!(result("给头发染个红色", None), red);
        assert_eq!(
            parse("头发染个色", None).unwrap().look.unwrap().surface,
            Some(Surface::Hair)
        );
        assert_eq!(result("你能把发色改为红色的吗？", None), red);
        assert_eq!(result("蓝色的", ask.surface)["b"], 255);
        assert_eq!(
            result("/染衣 8, 32, 240", None),
            json!({"op":"tint","name":"All","r":8,"g":32,"b":240})
        );
        let next = parse("没有成功，换成其他颜色可以吗？", ask.surface)
            .unwrap()
            .look
            .unwrap();
        assert_eq!(next.surface, ask.surface);
        assert_eq!(
            result("黑色。", next.surface),
            json!({"op":"hair","name":"","r":0,"g":0,"b":0})
        );
        assert_eq!(result("把裙子染成紫色", None)["name"], "Skirt");
        assert_eq!(result("把衣服染成紫色", None)["name"], "All");
        assert_eq!(result("关闭头发发光", None)["enabled"], false);
        assert_eq!(result("恢复发色", None)["op"], "hair_reset");
        assert_eq!(result("恢复衣服颜色", None)["op"], "tint_reset");
    }
    #[test]
    fn no_colour_guesses_or_unbounded_inputs() {
        assert!(result("红色", None).is_null());
        for s in [
            "我喜欢红色",
            "把我的头发染成红色",
            "她的头发染成红色",
            "头发是什么颜色",
            "不要染成红色",
            "别把你的头发染成红色",
            "如果头发染成红色",
            "她说，染成红色",
            "染吧。",
            "换成红色的裙子",
            "给衣服换成红色",
            "/染发 256,0,0",
            "/染发 -1,0,0",
            "/染发 #00aa",
            "/染发 红色色",
            "她换成红色的头发",
            "不要换成红色头发",
            "换成我喜欢的头发",
            "/染衣 未知 255, 0, 0",
            "/染发 0,0,0,0",
            "/捏脸 瞳孔 101",
            "/捏脸 随便 10",
            "/眼效 爱心眼 红色",
            "红色，然后抱我",
            "红色\n/染发 黑色",
        ] {
            assert!(result(s, Some(Surface::Hair)).is_null(), "{s}");
        }
    }
    #[test]
    fn face_catalog_and_bounds() {
        for (id, names) in SHAPES {
            for label in std::iter::once(*id).chain(names.split('|')) {
                for v in [0, 62, 100] {
                    assert_eq!(
                        result(&format!("/捏脸 {label} {v}"), None),
                        json!({"op":"blend","name":id,"value":v}),
                        "{label}"
                    );
                }
            }
        }
        assert_eq!(result("把嘴角调到80%", None)["name"], "SmileBig");
        assert_eq!(result("开启大魔法眼", None)["name"], "MagicEyeLarge");
        assert_eq!(result("魔法眼内圈调成蓝色", None)["b"], 255);
    }
    #[test]
    fn duration_requires_an_actual_request_or_previous_blush() {
        for (s, label, secs) in [
            ("一直保持开心脸红", "开心脸红", 0),
            ("保持满脸通红", "满脸通红", 0),
            ("就是那种脸红的样子可以维持久一点吗？", "脸红", 25),
            ("你能脸红20秒吗？", "脸红", 20),
            ("保持脸红 15 秒", "脸红", 15),
            ("保持脸红半分钟", "脸红", 30),
            ("害羞十秒", "害羞", 10),
            ("开心脸红再保持二十五秒钟", "开心脸红", 25),
            ("/表情 脸红 30秒", "脸红", 30),
            ("脸红保持一分钟", "脸红", 60),
            ("满脸通红三秒", "满脸通红", 3),
            ("害羞3秒", "害羞", 3),
            ("非常害羞60秒", "满脸通红", 60),
        ] {
            assert_eq!(
                blush_request(blush_text(s), None),
                Some((label, secs)),
                "{s}"
            );
        }
        for s in [
            "我会一直保持微笑",
            "一直保持",
            "久一点",
            "我能站久一点吗",
            "脸红0秒",
            "脸红2秒",
            "脸红61秒",
            "脸红两分钟",
            "脸红六十一秒",
            "脸红十十秒",
            "脸红十0秒",
            "脸红一二秒",
            "不要脸红20秒",
            "如果脸红保持20秒",
        ] {
            assert!(blush_request(blush_text(s), None).is_none(), "{s}");
        }
        let mut d = Direct::default();
        d.segment.face_params.push("HappyBlush".into());
        assert_eq!(
            blush_request("维持久一点", Some(&d)),
            Some(("开心脸红", 25))
        );
        assert_eq!(blush_request("再保持5秒", Some(&d)), Some(("开心脸红", 5)));
    }

    #[test]
    fn menu_buttons_round_trip_through_the_live_parser() {
        let mut ctx = json!({"world_state":"Posture: standing.\nFace/Eye controls v4\nEye effect IDs (fixed color): Hearts.\nEye effect IDs (runtime color supported): MagicEyeInner, MagicEyeLarge (large).\nSound system is not available",
            "intent_rules":"appearance.hair.recolor appearance.hair.reset appearance.hair.glow appearance.clothes.recolor appearance.clothes.reset"});
        let mut rows = vec![];
        append_rows(&ctx, &mut rows);
        assert_eq!(rows.len(), 5 + 2 + 3 + 39);
        for row in rows {
            assert!(!row.buttons.is_empty());
            for button in row.buttons {
                let d = plan(&button.text, &ctx, None, true).unwrap();
                assert!(
                    d.look.as_ref().and_then(|l| l.command.as_ref()).is_some(),
                    "{}",
                    button.text
                );
                assert!(
                    d.action_brief(&button.text, crate::character::CharacterId::Cappie)
                        .is_some()
                );
            }
        }
        for line in ["开启魔法眼", "魔法眼调成红色", "/眼效 爱心眼 粉色"] {
            assert!(
                plan(line, &ctx, None, true).unwrap().look.is_none(),
                "{line}"
            );
        }
        assert_eq!(
            plan("/眼效 爱心眼 关", &ctx, None, true)
                .unwrap()
                .look
                .unwrap()
                .command
                .unwrap()["name"],
            "Hearts"
        );
        assert!(
            parse("/捏脸列表 4", None)
                .unwrap()
                .local_reply
                .unwrap()
                .contains("恐怖脸")
        );
        assert!(
            parse("/捏脸列表 5", None)
                .unwrap()
                .local_reply
                .unwrap()
                .contains("4 页")
        );
        ctx["is_sitting"] = true.into();
        let mut rows = vec![];
        append_rows(&ctx, &mut rows);
        assert!(rows.is_empty());
    }
    #[test]
    fn native_fallback_and_scene_locks() {
        let mut ctx =
            json!({"world_state":"Posture: standing.","intent_rules":"appearance.hair.recolor"});
        let action = |ctx: &Value, rich| plan("把头发染成红色", ctx, None, rich).unwrap();
        assert_eq!(
            action(&ctx, false).segment.intents[0].kind,
            "appearance.hair.recolor"
        );
        assert!(action(&ctx, true).segment.intents.is_empty());
        assert!(action(&ctx, true).look.is_some());
        ctx["sequence_active"] = true.into();
        assert!(action(&ctx, true).look.is_none());
        ctx["sequence_active"] = false.into();
        ctx["worldPlayer"] = "KindHouse".into();
        ctx["worldMita"] = "CappieHouse".into();
        assert!(action(&ctx, false).segment.intents.is_empty());
    }
}
