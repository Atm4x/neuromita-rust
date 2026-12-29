//! Native20 player-home desktop and Pocket chat. Use the same typed core
//! request and timeline as the game. Never feed these messages into the
//! physical shortcut, camera or invitation dispatchers.
use super::{
    ApiBindings, CharacterId, Duration, GameLinkConfig, GameRuntimeContext, Instant, JoinSet,
    RequestOutcome, RequestSource, RequestState, Uuid, game_reply, io,
};
use crate::{game_context::RemoteDevice, panel::Hub};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};
use tokio::{
    sync::Mutex,
    time::{MissedTickBehavior, interval, timeout},
};
mod mailbox;
use mailbox::{Letter, Mailbox};

pub(super) fn configuration(config: &GameLinkConfig) -> Option<(&Arc<Hub>, &Path)> {
    if !config.local_shortcuts
        || config.launch_id.is_none()
        || (!config.force_silent
            && !config
                .desktop
                .as_ref()
                .is_some_and(|h| h.speech_configured()))
    {
        return None;
    }
    Some((
        config.desktop.as_ref()?,
        config.native_transfer.as_ref()?.directory(),
    ))
}

fn context(device: RemoteDevice) -> GameRuntimeContext {
    let mut runtime = GameRuntimeContext {
        scene: Some(
            match device {
                RemoteDevice::HomePc => "玩家的家 · 电脑文字聊天",
                RemoteDevice::Pocket => "袖珍米塔 · 手机文字聊天",
                RemoteDevice::Pocket07 => {
                    "袖珍米塔 · 手机文字聊天 · 当前是你穿着 07 号运动装的假小子米塔形象"
                }
            }
            .to_owned(),
        ),
        ..Default::default()
    };
    runtime.native.remote = Some(device);
    runtime
}

async fn reply(
    api: &ApiBindings,
    session: Uuid,
    letter: &Letter,
    actor: Arc<Mutex<()>>,
) -> Option<String> {
    if letter.body.starts_with(['/', '／']) {
        return Some("这里是远程文字聊天。现场指令请在游戏里见面时使用。".into());
    }
    // Pocket 07 and ShortHair share a handler and the same F-side history.
    // Serialize their events, including publication, to avoid cross-replies.
    let _turn = timeout(Duration::from_secs(72), actor.lock()).await.ok()?;
    let request = game_reply(
        api,
        letter.actor,
        &letter.body,
        RequestSource::Game(session),
        Some(context(letter.device)),
    )
    .ok()?;
    let Ok(Ok(snapshot)) = timeout(Duration::from_secs(85), request.wait()).await else {
        let _ = request.cancel();
        return None;
    };
    match &snapshot.state {
        RequestState::Finished(
            RequestOutcome::Success(answer)
            | RequestOutcome::VoiceGenerationFailed {
                response: answer, ..
            },
        ) => Some(answer.text.to_string()),
        _ => None,
    }
}

pub(super) struct Service {
    boxes: [Mailbox; 2],
    hub: Arc<Hub>,
}

impl Service {
    pub fn open(root: &Path, hub: Arc<Hub>) -> io::Result<Self> {
        Ok(Self {
            boxes: [Mailbox::open(root, false)?, Mailbox::open(root, true)?],
            hub,
        })
    }

    pub async fn run(mut self, api: Arc<ApiBindings>) {
        let mut clock = interval(Duration::from_millis(300));
        clock.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut jobs = JoinSet::new();
        let mut actors = HashMap::<CharacterId, Arc<Mutex<()>>>::new();
        let mut pending = HashSet::new();
        let mut errors = [false; 2];
        loop {
            tokio::select! {
                _ = clock.tick() => {
                    for (i, mailbox) in self.boxes.iter_mut().enumerate() {
                        let Ok(letters) = mailbox.poll() else {
                            if !errors[i] { tracing::warn!(device=i,"Native text mailbox unavailable"); }
                            errors[i] = true;
                            continue;
                        };
                        errors[i] = false;
                        for letter in letters {
                            // HomeChat has exactly one outstanding slot per device and recipient.
                            let Some(lease) = self.hub.remote_turn()
                                .filter(|_|pending.insert((i,letter.recipient))) else {
                                let _ = mailbox.finish(&letter, "");
                                continue;
                            };
                            let actor = actors.entry(letter.actor).or_default().clone();
                            let api = Arc::clone(&api);
                            let session = mailbox.session;
                            jobs.spawn(async move {
                                let answer = reply(&api, session, &letter, actor).await;
                                (i, letter, answer, lease)
                            });
                        }
                    }
                }
                Some(result) = jobs.join_next(), if !jobs.is_empty() => {
                    let Ok((i, letter, answer, _lease)) = result else {
                        tracing::warn!("Native text task interrupted");
                        continue;
                    };
                    pending.remove(&(i,letter.recipient));
                    let delivered = self.boxes[i].finish(&letter, answer.as_deref().unwrap_or("")).is_ok();
                    tracing::info!(device=i, actor=letter.recipient, answered=answer.is_some(), delivered,"Native text reply");
                }
            }
        }
    }
}
