use super::contracts::{CharacterMemoryAction, GraphPreviewReport, Update};
use super::receipt_task::TicketTasks;
use neuromita::{
    character::{CharacterId, CharacterMemorySnapshot},
    knowledge::maintenance::GraphMaintenanceMode,
    memory::{MemoryCommand, MemoryId},
    presentation::GuiPresenter,
};
use std::future::Future;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

struct MemoryWatch {
    updates: mpsc::Receiver<Update>,
    task: tokio::task::JoinHandle<()>,
    closed: bool,
}
impl MemoryWatch {
    fn start(api: &GuiPresenter, character: CharacterId) -> Result<Self, String> {
        let mut observer = api
            .characters
            .observe_memories(character, Default::default())
            .map_err(|e| e.to_string())?;
        let (send, updates) = mpsc::channel(1);
        let task = tokio::spawn(async move {
            loop {
                let (update, failed) = match observer.next().await {
                    Ok(page) => (Update::Memory(Box::new(page)), false),
                    Err(error) => (Update::MemoryError(error.to_string()), true),
                };
                if send.send(update).await.is_err() || failed {
                    break;
                }
            }
        });
        Ok(Self {
            updates,
            task,
            closed: false,
        })
    }
}
impl Drop for MemoryWatch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

type RecallResult = Result<Option<String>, String>;

#[derive(Default)]
struct Recalls {
    tasks: TicketTasks<Uuid, Option<String>>,
}

impl Recalls {
    fn start(&mut self, ticket: Uuid, future: impl Future<Output = RecallResult> + Send + 'static) {
        self.tasks.start(ticket, future);
    }

    async fn next(&mut self) -> Option<Update> {
        let (ticket, result) = self.tasks.complete().await?;
        Some(Update::MemoryRecallResult(ticket, result))
    }

    fn busy(&self) -> bool {
        self.tasks.busy()
    }
}

pub(super) struct MemoryJobs<'a> {
    api: &'a GuiPresenter,
    watch: MemoryWatch,
    recalls: Recalls,
    stop: CancellationToken,
}

impl<'a> MemoryJobs<'a> {
    pub(super) fn new(api: &'a GuiPresenter, stop: &CancellationToken) -> Result<Self, String> {
        Ok(Self {
            api,
            watch: MemoryWatch::start(api, CharacterId::Crazy)?,
            recalls: Recalls::default(),
            stop: stop.child_token(),
        })
    }

    pub(super) async fn select(&mut self, character: CharacterId) -> Result<(), String> {
        self.api.graph.reset().await;
        self.watch = MemoryWatch::start(self.api, character)?;
        Ok(())
    }

    pub(super) async fn character_memory(
        &self,
        ticket: Uuid,
        character: CharacterId,
        action: CharacterMemoryAction,
        publish: &impl Fn(Update),
    ) {
        let result =
            super::administration::character_memory(self.api, character, action, &self.stop).await;
        publish(Update::CharacterMemory(ticket, character, result));
    }

    pub(super) async fn graph_preview(
        &self,
        request_id: Uuid,
        selected: CharacterId,
        memory_id: MemoryId,
        mode: GraphMaintenanceMode,
        publish: &impl Fn(Update),
    ) {
        let result = self
            .api
            .graph
            .preview(request_id, selected, memory_id, mode)
            .await
            .map(|review| GraphPreviewReport {
                count: review.relation_count,
                relations: review.relations,
            });
        publish(Update::GraphPreviewResult(request_id, result));
    }

    pub(super) async fn graph_apply(
        &self,
        request_id: Uuid,
        selected: CharacterId,
        publish: &impl Fn(Update),
    ) {
        publish(Update::GraphApplyResult(
            request_id,
            self.api.graph.apply(request_id, selected).await,
        ));
    }

    pub(super) async fn graph_abort(&self, request_id: Uuid) {
        self.api.graph.abort(request_id).await;
    }

    pub(super) async fn edit(
        &self,
        edit_id: Uuid,
        expected: CharacterMemorySnapshot,
        commands: Vec<MemoryCommand>,
        publish: &impl Fn(Update),
    ) {
        match self
            .api
            .characters
            .edit_memories(expected.character(), expected, commands)
            .await
        {
            Ok(_) => publish(Update::MemorySaved(edit_id)),
            Err(error) => publish(Update::MemoryEditError(edit_id, error.to_string())),
        }
    }

    pub(super) fn recall(
        &mut self,
        ticket: Uuid,
        character: CharacterId,
        memory_id: MemoryId,
        query: String,
    ) {
        let characters = self.api.characters.clone();
        let cancelled = self.stop.clone();
        self.recalls.start(ticket, async move {
            tokio::select! {
                _ = cancelled.cancelled() => Err("Memory recall cancelled".into()),
                result = characters.recall_forgotten(character, memory_id, &query) => result,
            }
        });
    }

    pub(super) async fn next(&mut self) -> Update {
        loop {
            tokio::select! {
                result = self.watch.updates.recv(), if !self.watch.closed => {
                    if let Some(update) = result { return update; }
                    self.watch.closed = true;
                }
                result = self.recalls.next(), if self.recalls.busy() => {
                    if let Some(update) = result { return update; }
                }
                else => std::future::pending::<()>().await,
            }
        }
    }
}

impl Drop for MemoryJobs<'_> {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn concurrent_recalls_report_original_ticket_even_on_panic() {
        let mut recalls = Recalls::default();
        let slow = Uuid::new_v4();
        let failed = Uuid::new_v4();
        let (send, receive) = tokio::sync::oneshot::channel();
        recalls.start(slow, async move { Ok(Some(receive.await.unwrap())) });
        recalls.start(failed, async { panic!("recall failure") });
        assert!(
            matches!(recalls.next().await, Some(Update::MemoryRecallResult(ticket, Err(e))) if ticket == failed && e.contains("panicked"))
        );
        assert!(recalls.busy());
        send.send("recall result".to_owned()).unwrap();
        assert!(
            matches!(recalls.next().await, Some(Update::MemoryRecallResult(ticket, Ok(Some(text)))) if ticket == slow && text == "recall result")
        );
        assert!(!recalls.busy());
        assert!(recalls.tasks.keys().next().is_none());
    }

    #[tokio::test]
    async fn recall_owner_drop_aborts_admitted_read() {
        struct Guard(Option<tokio::sync::oneshot::Sender<()>>);
        impl Drop for Guard {
            fn drop(&mut self) {
                if let Some(send) = self.0.take() {
                    let _ = send.send(());
                }
            }
        }
        let mut recalls = Recalls::default();
        let (send, done) = tokio::sync::oneshot::channel();
        let guard = Guard(Some(send));
        recalls.start(Uuid::new_v4(), async move {
            let _guard = guard;
            std::future::pending().await
        });
        drop(recalls);
        tokio::time::timeout(std::time::Duration::from_secs(2), done)
            .await
            .unwrap()
            .unwrap();
    }
}
