//! A read-only preview of one utterance, with no player session, disk or model.
use super::{cappie, lead};
use crate::{
    character::CharacterId,
    panel::{model::label, roles},
};
use cappie::social::{self, Intent};

pub fn inspect_draft(who: CharacterId, text: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        return "输入一句话，实时查看本地识别结果。不会发送或写入记忆。".into();
    }
    if !who.in_native_scene() {
        return "该角色仅支持沙盒对话。".into();
    }
    if text.len() > 1024 || text.contains(['\r', '\n']) {
        return "请用单行短句测试。".into();
    }
    let Some(line) = roles::address(who, text) else {
        return "称呼与当前角色不一致。".into();
    };
    let who_name = label(who);
    let spoken = line.replace(who_name, "你");
    let summary = if let Some(query) = cappie::outing::Inquiry::command(line) {
        query.preview().into()
    } else if let Some(label) = cappie::garments::inspect(who, line) {
        label
    } else if let Some(follow) = cappie::walk_request(&spoken) {
        if follow {
            "紧跟玩家 · 需要同场景且状态允许".into()
        } else {
            "停止跟随 · 原地等候".into()
        }
    } else if cappie::movement_question(&spoken) {
        "查询移动状态 · 不改变跟随设置".into()
    } else if cappie::halt(&spoken) {
        "取消本轮互动".into()
    } else if let Some(intent) = social::intent(&spoken) {
        match intent {
            Intent::Ask(kind) => format!("{}请求 · 需要角色同意及游戏条件允许", kind.label()),
            Intent::Suggest(kind) => format!("请角色发起{}邀请 · 由角色决定", kind.label()),
            Intent::Choose(choices) => {
                format!("请角色从{}中选择一项邀请 · 也可拒绝", choices.names())
            }
            Intent::Different => "换一项邀请 · 由角色从其他可用互动中选择".into(),
            Intent::Reinvite => {
                "再次邀请 · 根据同角色、同地点的上一项邀请重新核对，待选时不重复发送".into()
            }
            Intent::Shortcut(kind) => format!("{}邀请 · 由角色决定，游戏确认", kind.label()),
            Intent::Stand => "请求起身".into(),
            Intent::EndCurrent => "结束当前互动 · 离座或撤回待选邀请".into(),
            Intent::Posture => "查询姿势".into(),
            Intent::Automatic(on) => format!("{}自动邀请", if on { "开启" } else { "关闭" }),
            Intent::Cancel => "撤回互动".into(),
            Intent::List | Intent::Usage | Intent::Help(_) | Intent::Status => {
                "查看互动许可或状态".into()
            }
            Intent::Reverse => "动作方向不支持，可尝试互相拥抱".into(),
        }
    } else if let Some(room) = lead::destination(line, None).and_then(lead::name) {
        format!("带路到{room} · 需要同一住宅及角色同意")
    } else if let Some(control) = cappie::appearance::inspect(line) {
        control
    } else if let Some(id) = cappie::objects::furniture(line) {
        format!("场景互动 · {id} · 需要游戏回报位置可用")
    } else if let Some(cue) = cappie::face_request(line)
        .or_else(|| cappie::motion_request(line))
        .or_else(|| cappie::Gesture::shortcut(line))
    {
        format!(
            "{} · {} · 以当前场景支持的动作为准",
            if cue.facial() { "表情" } else { "动作" },
            cue.label()
        )
    } else if cappie::wants_camera(line) {
        "请求查看画面 · 需游戏镜头".into()
    } else if let Some(topic) = cappie::garments::inspect_topic(line) {
        topic
    } else if let Some(query) = cappie::outing::Inquiry::question(line) {
        format!("{} · 角色对话", query.preview())
    } else if let Some(kind) = social::opportunity(line) {
        format!("可触发{}提议 · 需开启自动邀请", kind.label())
    } else if social::affirmative(line) {
        "答应邀请 · 游戏内按上一轮的角色、地点和有效邀请判断".into()
    } else {
        "未匹配单句规则 · 上下文和模型选择仅在实际对话中处理".into()
    };
    format!("{who_name} · {summary}")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_uses_live_rules_without_granting_an_action() {
        for (text, expected) in [
            ("卡皮，能给我个抱抱吗", "拥抱请求"),
            ("你能对我笑一个吗？", "表情 · 微笑"),
            ("带我去你的房间看看", "带路到卧室"),
            ("我能牵着你的手走走吗", "牵手请求"),
            ("我可以邀请你做一些事吗？比如说拥抱之类的。", "拥抱请求"),
            ("你愿意邀请我拥抱吗", "请角色发起拥抱邀请"),
            ("请你邀请我摸头", "请角色发起摸头邀请"),
            ("可以邀请我摸一下你的脑袋吗", "请角色发起摸头邀请"),
            ("抱起你", "公主抱请求"),
            ("把你抱起来", "公主抱请求"),
            ("抱着你走", "公主抱请求"),
            ("公主抱", "公主抱请求"),
            ("我能抱着你吗", "拥抱请求"),
            ("手给我，我想牵你去一个地方再抱你", "未匹配"),
            ("跟紧我", "紧跟玩家"),
            ("换上粉色水手校服吧", "粉色校服"),
            ("/换装 夜祷", "换装请求 · 夜祷"),
            ("/换装 绯心蔷薇", "当前角色不可穿"),
            ("给我换上冬日莓果", "手机袖珍衣橱"),
            ("/同行记录", "查询最近同行活动"),
            ("我和你分别在哪个街区？", "查询地点"),
            ("这是你家还是我家？", "查询地点"),
            ("刚才是谁在弹琴？", "查询最近同行活动"),
            ("我们玩了什么？", "查询最近同行活动"),
            ("粉色校服是什么样的？", "服装话题"),
            ("冬日莓果在哪儿换？", "手机袖珍衣橱"),
            ("跟在我后面好吗？", "紧跟玩家"),
            ("你取消跟随了吗？", "查询移动状态"),
            ("你先停止跟随吧", "停止跟随"),
            ("行吧，让我抱起你吧。", "公主抱请求"),
            ("把头发染成粉色", "头发染色"),
            ("戴眼镜", "戴眼镜"),
            ("不对，要笑的很大。", "咧嘴大笑"),
            ("/表情 SmileTeeth", "露齿笑"),
            ("别跟了", "停止跟随"),
            ("在这里等我", "停止跟随"),
            ("我跟你走", "未匹配"),
            ("米拉，抱抱我", "称呼与当前角色不一致"),
            ("昨天你带我去了厨房", "未匹配"),
        ] {
            assert!(
                inspect_draft(CharacterId::Cappie, text).contains(expected),
                "{text}"
            );
        }
    }
}
