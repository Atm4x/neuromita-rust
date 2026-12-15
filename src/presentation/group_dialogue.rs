//! One bounded, selection-fenced desktop group turn. Timeline remains the only message owner.
use std::sync::{Arc, Mutex};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use crate::{character::CharacterId, identity::{EventId,RequestId}, request::{RequestHandle,RequestOutcome,RequestState,TimelineFence}, timeline::selection::TimelineSelection};
use super::{ChatPresenter,ChatScope,ChatSelection,ChatSelectionPresenter,ConversationPresenter};

#[derive(Debug,Clone,PartialEq,Eq)]
pub enum GroupPhase { Waiting, Running, Completed, Cancelled, Failed(String) }

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct GroupTurn {
    pub scope:ChatScope,
    pub timeline:TimelineSelection,
    pub input:EventId,
    pub speaker:CharacterId,
    pub request:Option<RequestId>,
    pub phase:GroupPhase,
    pub retryable: bool,
}

impl GroupTurn {
    pub fn busy(&self)->bool { matches!(self.phase,GroupPhase::Waiting|GroupPhase::Running) }
}

#[derive(Clone)]
pub(super) struct GroupDialogue {
    updates:watch::Sender<Option<GroupTurn>>,
    active:Arc<Mutex<Option<CancellationToken>>>,
}

impl GroupDialogue {
    pub fn new()->Self { Self{updates:watch::channel(None).0,active:Arc::new(Mutex::new(None))} }
    pub fn snapshot(&self)->Option<GroupTurn> { self.updates.borrow().clone() }
    pub fn observe(&self)->watch::Receiver<Option<GroupTurn>> { self.updates.subscribe() }
    pub fn cancel(&self,expected:ChatSelection)->Result<(),String> {
        let active=self.active.lock().expect("group turn mutex poisoned");
        if !self.snapshot().is_some_and(|turn|turn.scope.selection==expected && turn.busy()) {return Err("No active group turn for this selection".into());}
        active.as_ref().ok_or("Group turn is no longer active")?.cancel();
        Ok(())
    }
    /// Called within the selection owner's mutation gate. Reserve the turn before
    /// publishing input, so rejection cannot leave an accidental duplicate message.
    pub fn start(&self, scope: ChatScope, chat: ChatPresenter, conversation: ConversationPresenter,
        selection: Arc<ChatSelectionPresenter>, stop: CancellationToken,
        playback: tokio::sync::mpsc::Sender<(ChatSelection, RequestHandle)>,
        publish: impl FnOnce() -> Result<(EventId, TimelineFence), String>,
    ) -> Result<EventId, String> {
        if !scope.roster.is_group() { return Err("Group dialogue requires multiple characters".into()); }
        let mut active = self.active.lock().expect("group turn mutex poisoned");
        if active.is_some() { return Err("Previous group turn is still finishing".into()); }
        let members: Vec<_> = scope.roster.members().collect();
        let (input, fence) = publish()?;
        self.launch(&mut active, scope, input, fence, members, chat, conversation, selection, stop, playback);
        Ok(input)
    }

    pub fn retry(&self, scope: ChatScope, chat: ChatPresenter, conversation: ConversationPresenter,
        selection: Arc<ChatSelectionPresenter>, stop: CancellationToken,
        playback: tokio::sync::mpsc::Sender<(ChatSelection, RequestHandle)>,
    ) -> Result<(), String> {
        let mut active = self.active.lock().expect("group turn mutex poisoned");
        if active.is_some() { return Err("Previous group turn is still finishing".into()); }
        let previous = self.snapshot().filter(|turn| turn.scope == scope && turn.retryable && !turn.busy())
            .ok_or("No failed group turn to retry")?;
        let (fence, members) = conversation.group_retry_plan(&previous)?;
        self.launch(&mut active, scope, previous.input, fence, members, chat, conversation, selection, stop, playback);
        Ok(())
    }

    fn launch(&self, active: &mut Option<CancellationToken>, scope: ChatScope, input: EventId,
        fence: TimelineFence, members: Vec<CharacterId>, chat: ChatPresenter,
        conversation: ConversationPresenter, selection: Arc<ChatSelectionPresenter>, stop: CancellationToken,
        playback: tokio::sync::mpsc::Sender<(ChatSelection, RequestHandle)>,
    ) {
        let cancel = stop.child_token();
        *active = Some(cancel.clone());
        let turn = GroupTurn { scope, timeline: fence.selection, input, speaker: members[0],
            request: None, phase: GroupPhase::Waiting, retryable: false };
        self.updates.send_replace(Some(turn.clone()));
        let owner = self.clone();
        tokio::spawn(async move { owner.run(turn, members, chat, conversation, selection, cancel, playback).await; });
    }

    async fn run(&self, mut turn: GroupTurn, members: Vec<CharacterId>, chat: ChatPresenter,
        conversation: ConversationPresenter, selection: Arc<ChatSelectionPresenter>, cancel: CancellationToken,
        playback: tokio::sync::mpsc::Sender<(ChatSelection, RequestHandle)>,
    ) {
        let mut selected=selection.observe();
        selected.borrow_and_update();
        let mut phase=GroupPhase::Completed;
        for speaker in members {
            if cancel.is_cancelled() || selection.scope()!=turn.scope {phase=GroupPhase::Cancelled;break;}
            turn.speaker=speaker;turn.request=None;turn.phase=GroupPhase::Waiting;
            self.updates.send_replace(Some(turn.clone()));
            let admitted=selection.run_fenced(turn.scope.selection,||{
                if cancel.is_cancelled(){return Err("Group turn cancelled".into());}
                let fence=conversation.current_fence()?;
                if fence.selection!=turn.timeline{return Err("Timeline selection changed during group turn".into());}
                chat.reply_in_group(speaker,turn.input,turn.scope.roster,fence).map_err(|e|e.to_string())
            }).await;
            let handle=match admitted {Ok(handle)=>handle,Err(error)=>{phase=if cancel.is_cancelled()||selection.scope()!=turn.scope{GroupPhase::Cancelled}else{GroupPhase::Failed(error)};break;}};
            turn.request=Some(handle.id());turn.phase=GroupPhase::Running;
            if let Err(error)=playback.try_send((turn.scope.selection,handle.clone())){tracing::warn!(%error,"group playback queue rejected request");}
            self.updates.send_replace(Some(turn.clone()));
            // A cancellation stops remaining speakers, but an already accepting request must
            // reach its real terminal state rather than being presented as rolled back.
            let outcome=tokio::select!{biased;
                _=cancel.cancelled()=>{handle.cancel();let _=handle.wait().await;phase=GroupPhase::Cancelled;break;},
                _=selected.changed()=>{if selection.scope()!=turn.scope{handle.cancel_with_reason(crate::request::CancelReason::SelectionChanged);let _=handle.wait().await;phase=GroupPhase::Cancelled;break;}else{handle.wait().await}},
                result=handle.wait()=>result,
            };
            match outcome {
                Ok(snapshot) if matches!(snapshot.state,RequestState::Finished(RequestOutcome::Success(_)))=>{},
                Ok(snapshot) if matches!(snapshot.state,RequestState::Cancelled)=>{phase=GroupPhase::Cancelled;break;},
                Ok(snapshot)=>{phase=GroupPhase::Failed(match &snapshot.state {
                    RequestState::Finished(RequestOutcome::TextGenerationFailed(e))=>e.to_string(),
                    RequestState::Finished(RequestOutcome::VoiceGenerationFailed{error,..})=>error.to_string(),
                    RequestState::Finished(RequestOutcome::InternalError(e))=>e.to_string(),
                    _=>"Group reply did not complete".into(),
                });break;},
                Err(error)=>{phase=GroupPhase::Failed(error.to_string());break;},
            }
        }
        let mut active=self.active.lock().expect("group turn mutex poisoned");
        turn.retryable = matches!(phase, GroupPhase::Cancelled | GroupPhase::Failed(_))
            && selection.scope() == turn.scope && conversation.group_retry_plan(&turn).is_ok();
        turn.phase=phase;self.updates.send_replace(Some(turn));*active=None;
    }
}
