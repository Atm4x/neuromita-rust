//! A player may ask the character to choose ONE invitation. The same
//! finite set is used to check the prompt, verdict and Native proofs.
use super::{
    Intent,
    Interaction::{self, *},
    remove_prefix,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Choices([Option<Interaction>; 7]);

impl Choices {
    pub(crate) fn one(kind: Interaction) -> Self {
        Self([Some(kind), None, None, None, None, None, None])
    }

    pub(crate) fn iter(self) -> impl Iterator<Item = Interaction> {
        self.0.into_iter().flatten()
    }

    pub(crate) fn only(self) -> Option<Interaction> {
        let mut items = self.iter();
        let first = items.next()?;
        items.next().is_none().then_some(first)
    }

    pub(crate) fn contains(self, kind: Interaction) -> bool {
        self.0.contains(&Some(kind))
    }

    pub(crate) fn names(self) -> String {
        self.iter()
            .map(Interaction::label)
            .collect::<Vec<_>>()
            .join("、")
    }

    fn add(&mut self, kind: Interaction) -> Option<()> {
        if !self.contains(kind) {
            *self.0.iter_mut().find(|slot| slot.is_none())? = Some(kind);
        }
        Some(())
    }

    pub(crate) fn from_actions(mut items: impl Iterator<Item = Interaction>) -> Option<Self> {
        let mut set = Self::one(items.next()?);
        for kind in items {
            set.add(kind)?;
        }
        Some(set)
    }

    pub(crate) fn open() -> Self {
        Self([
            Some(Hug),
            Some(Head),
            Some(Face),
            Some(Hold),
            Some(Gaze),
            Some(Carry),
            Some(Kiss),
        ])
    }

    pub(crate) fn other_than(previous: Option<Interaction>) -> Self {
        Self::from_actions(Self::open().iter().filter(|k| Some(*k) != previous))
            .expect("one exclusion cannot exhaust seven invitations")
    }

    pub(super) fn instruction(self) -> String {
        let mut options = String::new();
        for kind in self.iter() {
            let description = match kind {
                Hug => "两个人原地拥抱，脚不离地",
                Head => "玩家摸你的头",
                Face => "玩家摸你的脸",
                Hold => "两人牵手",
                Gaze => "两人对视",
                Carry => "玩家把你抱起来",
                Kiss => "两人亲吻",
                CapOff | CapOn => unreachable!("a cap is never a paired invitation"),
            };
            options.push_str(&format!("\n[[allow:{}]] {}。", kind.code(), description));
        }
        format!(
            r#"玩家请你主动邀请他做一项游戏互动。按你的性格、关系和当下的意愿选择，也可以拒绝。可用动作如下。{options}
只返回 JSON，decision 填所选动作的完整标记，不邀请时填 [[none]]。line 是你要对玩家说的中文原话。用你的口吻自然接话，让对方知道你选了什么。邀请尚未执行。"#
        )
    }
}

fn paired(name: &str) -> Option<Interaction> {
    Interaction::parse(name).filter(|k| !matches!(k, CapOff | CapOn))
}

// Only a complete and explicitly addressed request can delegate a choice.
// Enumeration is allowed in examples, never in a sequence of commands.
pub(super) fn request(s: &str) -> Option<Intent> {
    if !s.contains("邀请") || s.starts_with('/') {
        return None;
    }
    let s = remove_prefix(s, &["那就", "那", "要不然", "要不"]).trim_start_matches(['，', ',']);
    let s = remove_prefix(s, &["现在", "这次", "接下来"]).trim_start_matches(['，', ',']);
    let s = remove_prefix(
        s,
        &["我想让你", "我希望你", "麻烦你", "请你", "请", "你来", "你"],
    );
    let s = remove_prefix(s, &["可不可以", "能不能", "愿不愿意", "愿意", "可以", "能"]);
    let s = remove_prefix(
        s,
        &[
            "再试着",
            "再尝试一下",
            "试着",
            "尝试一下",
            "尝试",
            "试试",
            "来",
        ],
    );
    // “做点什么” ends in 么. It is part of the object, not a question particle.
    let s = s.trim_end_matches(['吧', '吗', '呢', '呀', '啊', '嘛', '啦']);
    let s = if s.ends_with("什么") {
        s
    } else {
        s.trim_end_matches('么')
    };
    let s = s
        .strip_suffix("试试")
        .or_else(|| s.strip_suffix("试一下"))
        .unwrap_or(s);
    let s = s.trim_end_matches(['，', ',']);
    if matches!(
        s,
        "再邀请一次"
            | "再邀请我一次"
            | "再邀请一下"
            | "再邀请我一下"
            | "再邀请我"
            | "再主动邀请我"
            | "再主动邀请我一次"
            | "再邀请一回"
            | "再邀请我一回"
            | "重新邀请我"
            | "重新邀请一次"
            | "重新邀请我一次"
            | "重新邀请"
            | "再发一次邀请"
            | "再发个邀请"
            | "再发起一次邀请"
            | "重新发起邀请"
            | "再给我发一次邀请"
            | "再向我发一次邀请"
            | "再来一次邀请"
            | "再发一次刚才的邀请"
            | "再发一次刚刚的邀请"
            | "再来一次刚才的邀请"
    ) {
        return Some(Intent::Reinvite);
    }
    if matches!(
        s,
        "想邀请我做什么"
            | "发起一个邀请"
            | "主动发起一个邀请"
            | "给我发个邀请"
            | "向我发出邀请"
            | "向我发起邀请"
            | "发个邀请给我"
            | "发一次邀请"
    ) {
        return Some(Intent::Choose(Choices::open()));
    }
    let s = remove_prefix(s, &["再主动", "再", "主动", "重新"]);
    let rest = s.strip_prefix("邀请我")?;
    let (request, example) = rest
        .split_once("比如")
        .or_else(|| rest.split_once("例如"))
        .map_or((rest, None), |(a, b)| (a, Some(b)));
    let request = request
        .trim_end_matches(['，', ',', '？', '?', '。', '！', '!'])
        .trim_end_matches(['吧', '吗', '呢', '呀', '啊', '嘛', '啦']);
    let request = request
        .split_once(['，', ','])
        .filter(|(_, suffix)| matches!(*suffix, "你来选" | "你来挑" | "由你来选" | "由你来挑"))
        .map_or(request, |(main, _)| main.trim_end_matches('吧'));
    let request = remove_prefix(request, &["一起"]);
    let purpose = remove_prefix(request, &["进行", "做", "来", "玩"]);
    let target = remove_prefix(
        purpose,
        &[
            "一些", "一个", "一项", "点儿", "点", "些", "个", "一次", "一下",
        ],
    );
    if example.is_none()
        && matches!(
            target,
            "别的"
                | "其他的"
                | "其它的"
                | "别的事"
                | "其他事"
                | "其他事情"
                | "其他的事情"
                | "其他动作"
                | "其他的动作"
                | "其它动作"
                | "别的动作"
                | "别的互动"
                | "其他互动"
                | "别的事情"
                | "其他的互动"
                | "别的项目"
                | "不一样的"
                | "不同的动作"
        )
    {
        return Some(Intent::Different);
    }
    let open = matches!(
        target,
        "事" | "事情"
            | "互动"
            | "动作"
            | "互动动作"
            | "游戏互动"
            | "什么"
            | "什么事"
            | "什么事情"
            | "什么动作"
            | "什么互动"
    ) || matches!(
        request,
        "" | "一下" | "一次" | "互动一下" | "随便选一个" | "你来选"
    );
    let examples = match example {
        Some(part) if open => part
            .strip_prefix('说')
            .unwrap_or(part)
            .trim_start_matches(['，', ',', '：', ':']),
        Some(_) => return None,
        None if open => return Some(Intent::Choose(Choices::open())),
        None => {
            // A direct request naming a single supported action. Leave
            // pronouns and other grammar to the existing social parser.
            let action = remove_prefix(request, &["进行", "来", "做"]);
            if let Some(kind) = paired(action) {
                return Some(Intent::Suggest(kind));
            }
            if !action.contains('或') {
                return None;
            }
            action
        }
    };
    let names = examples
        .strip_suffix("之类的")
        .or_else(|| examples.strip_suffix("之类"))
        .or_else(|| examples.strip_suffix("等等"))
        .or_else(|| examples.strip_suffix('等'))
        .unwrap_or(examples)
        .trim_end_matches(['，', ',', '、']);
    let normalized = names.replace("或者", "或");
    let mut items = normalized.split(['，', ',', '、', '或']);
    let mut choices = Choices::one(paired(items.next()?)?);
    for item in items {
        choices.add(paired(item)?)?;
    }
    Some(
        choices
            .only()
            .map_or(Intent::Choose(choices), Intent::Suggest),
    )
}

#[cfg(test)]
mod tests {
    use super::super::{Decision, Intent, Interaction::*, intent};

    fn choose(text: &str) -> Decision {
        let Some(Intent::Choose(choices)) = intent(text) else {
            panic!("expected character choice: {text}")
        };
        Decision::for_choices(choices)
    }

    fn resolve(d: &Decision, code: &str, answer: &str) -> String {
        d.resolve(&serde_json::json!({"decision":code,"line":answer}).to_string())
    }

    const OPEN: &str = "你邀请我做一些事情吧。";
    const TWO: &str = "你试着邀请我做一些动作吧，比如拥抱，摸头之类的。";

    #[test]
    fn natural_player_words_keep_the_scope_and_touch_direction() {
        for text in [
            "要不你邀请我做点什么吧。",
            "那这次你试着邀请我做一些动作吧。",
            "你能邀请我做点动作吗？",
            "请你试着邀请我做一个动作，由你来挑吧。",
        ] {
            assert_eq!(choose(text).choices, choose(OPEN).choices, "{text}");
        }
        assert_eq!(
            intent("你再试着邀请我摸脸吧。"),
            Some(Intent::Suggest(Face))
        );
        assert_eq!(
            intent("那这次你试着邀请我摸头吧。"),
            Some(Intent::Suggest(Head))
        );
        for (code, kind, line) in [
            ("[[allow:headpat]]", Head, "你愿不愿意伸手摸摸我的头呀？"),
            ("[[allow:headpat]]", Head, "想再过来轻轻地揉揉我的头发吗？"),
            (
                "[[allow:facepat]]",
                Face,
                "你想不想伸出手轻轻摸摸我的脸颊？",
            ),
            ("[[allow:handhold]]", Hold, "那，可以把手递给我吗？"),
            (
                "[[allow:facepat]]",
                Face,
                "手还搁在那儿呢……要不要再摸一次我的脸颊？",
            ),
        ] {
            let d = choose(OPEN);
            assert_eq!(resolve(&d, code, line), line);
            assert_eq!(d.selected(), Some(kind));
        }
        for line in [
            "要不要我伸手摸摸你的头？",
            "要不要让我来摸摸你的头？",
            "我想伸手摸摸你的头，可以吗？",
            "那我再问一次——要不要让我摸一次你的头？",
            "愿意伸手摸摸她的头吗？",
            "想不想伸手摸摸我的脸呀？",
            "想不想伸手摸摸我的头再牵手？",
        ] {
            let d = choose(OPEN);
            assert_eq!(d.resolve(line), line);
            assert!(!d.approved());
            assert_eq!(d.unresolved_choice(), Some(d.choices));
        }
        let declined = choose(OPEN);
        resolve(&declined, "[[none]]", "我现在想休息一会儿。");
        assert!(declined.unresolved_choice().is_none());
    }

    #[test]
    fn cappie_live_request_accepts_asides_and_different_excludes_previous() {
        for line in [
            "来，帽子给你留着，可别把帽檐弄歪了。",
            "好呀。",
            "……",
            "先说好，摸完不许笑。\n来吧！",
            &"再靠过来一点嘛。".repeat(28),
        ] {
            let d = choose("你能邀请我做一个动作吗？");
            assert_eq!(resolve(&d, "[[allow:headpat]]", line), line);
            assert_eq!(d.selected(), Some(Head));
        }
        for words in ["你邀请我做其他的吧。", "你能邀请我做点别的事情吗"] {
            assert_eq!(intent(words), Some(Intent::Different), "{words}");
        }
        for last in super::Choices::open().iter() {
            let rest = super::Choices::other_than(Some(last));
            assert!(!rest.contains(last));
            assert_eq!(rest.iter().count(), 6);
        }
    }

    #[test]
    fn live_invite_prompts_allow_one_of_the_named_options() {
        let d = choose(OPEN);
        assert_eq!(
            d.choices.iter().collect::<Vec<_>>(),
            [Hug, Head, Face, Hold, Gaze, Carry, Kiss]
        );
        for text in [
            TWO,
            "你试着邀请我做一些动作吧，比如说拥抱、摸头之类的。",
            "邀请我拥抱或者摸头吧",
            "你可以主动邀请我做点事吗？例如拥抱，摸头。",
            "请你邀请我做一次互动，比如拥抱或摸头",
        ] {
            let d = choose(text);
            assert!(d.proactive);
            assert_eq!(d.choices.iter().collect::<Vec<_>>(), [Hug, Head]);
            let prompt = d.instruction();
            for kind in [Hug, Head, Face, Hold, Kiss, Carry, Gaze, CapOff, CapOn] {
                assert_eq!(
                    prompt.contains(&format!("[[allow:{}]]", kind.code())),
                    matches!(kind, Hug | Head)
                );
            }
            assert!(prompt.contains("[[none]]"));
            assert!(!d.approved());
        }
        assert_eq!(
            intent("你试着邀请我做一些动作吧，比如摸头之类的。"),
            Some(Intent::Suggest(Head))
        );
        assert_eq!(intent("再邀请我拥抱吧。"), Some(Intent::Suggest(Hug)));
        assert_eq!(intent("你可以主动邀请我"), Some(Intent::Automatic(true)));
    }

    #[test]
    fn live_invite_keeps_one_verdict_and_the_exact_role_line() {
        let line = "那……我想请你抱我一下。就站在这儿，抱一会儿。";
        let hug = choose(TWO);
        assert_eq!(resolve(&hug, "[[allow:hug]]", line), line);
        assert_eq!(hug.selected(), Some(Hug));
        let alternate = "今天看你这么认真，要不要摸摸我的头？";
        let head = choose(TWO);
        assert_eq!(resolve(&head, "[[allow:headpat]]", alternate), alternate);
        assert_eq!(head.selected(), Some(Head));
        assert_ne!(resolve(&hug, "[[allow:headpat]]", alternate), alternate);
        assert_eq!(hug.selected(), Some(Hug));
        let no = choose(OPEN);
        let reply = "今天想自己安静一会儿，先不了。";
        assert_eq!(resolve(&no, "[[none]]", reply), reply);
        assert!(!no.approved());
    }

    #[test]
    fn only_a_single_eligible_choice_can_publish_a_menu_item() {
        let d = choose(TWO);
        let line = "刚才那一下还没缓过来呢……好吧，再邀请你一次。过来，让我抱抱你。";
        assert_eq!(resolve(&d, "[[allow:hug]]", line), line);
        assert_eq!(d.selected(), Some(Hug));
        for (tag, spoken) in [
            ("[[allow:facepat]]", "要不要摸摸我的脸？"),
            ("[[allow:handhold]]", "要不要牵手？"),
            ("[[allow:kiss]]", "要不要亲亲我？"),
            ("[[none]]", "要不要抱抱？"),
            ("[[allow:hug]][[allow:headpat]]", "要不要抱抱？"),
        ] {
            let d = choose(TWO);
            assert_eq!(resolve(&d, tag, spoken), spoken, "{tag} {spoken}");
            assert_eq!(d.selected(), None);
        }
        let d = choose(TWO);
        d.resolve("来，让我抱抱你吧。");
        assert!(!d.approved());
    }

    #[test]
    fn live_invite_repeat_is_explicit_and_never_authorizes_a_sequence() {
        for text in [
            "你再邀请一次试试。",
            "再邀请我一次",
            "请你重新邀请我吧",
            "能再发一次邀请吗？",
            "请再邀请一次，试试吧。",
        ] {
            assert_eq!(intent(text), Some(Intent::Reinvite), "{text}");
        }
        for text in [
            "她说你再邀请一次试试。",
            "如果你再邀请一次呢",
            "别再邀请我一次了",
            "你再邀请一次了吗？",
            "你邀请我做一些事情吧，比如先拥抱再摸头。",
            "请你邀请我先拥抱再亲吻",
            "邀请我抱一下再牵手",
            "邀请我摸头，摸脸",
            "你邀请我做点事，比如摸头、摸脸，我不想了",
            "你邀请我做一些动作吧，比如拥抱，摸头，亲她",
            "我可以邀请你做一些事吗？比如说拥抱或者牵手。",
            "你刚才邀请我做什么了？",
            "你不想邀请我拥抱吗",
            "“你邀请我做一些动作吧，比如说拥抱，摸头。”",
            "你邀请我吃饭吧",
            "你们邀请我做点事吧",
        ] {
            assert!(
                !matches!(
                    intent(text),
                    Some(
                        Intent::Reinvite
                            | Intent::Choose(_)
                            | Intent::Suggest(_)
                            | Intent::Shortcut(_)
                            | Intent::Ask(_)
                    )
                ),
                "{text}"
            );
        }
    }
}
