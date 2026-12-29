use crate::{
    ai_runtime::install_operation::{OperationExecution, OperationReadModel, StageState},
    presentation::AiInstallOperationPresenter,
};
use rmcp::model::CallToolResult;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;
use uuid::Uuid;

#[derive(Clone)]
pub(super) struct Reader {
    presenter: Arc<AiInstallOperationPresenter>,
    scan: Arc<Mutex<()>>,
}

impl Reader {
    pub(super) fn new(presenter: Arc<AiInstallOperationPresenter>) -> Self {
        Self {
            presenter,
            scan: Arc::new(Mutex::new(())),
        }
    }

    pub(super) async fn read(&self, id: Uuid) -> CallToolResult {
        // Concurrent readers probing the same journal lock could look like a running writer.
        let guard = self.scan.clone().lock_owned().await;
        let presenter = self.presenter.clone();
        let result = tokio::task::spawn_blocking(move || {
            let _guard = guard;
            let operations = presenter.list().map_err(|_| "journal_unavailable")?;
            let mut matching = operations.into_iter().filter(|op| op.operation_id == id);
            let operation = matching.next().ok_or("operation_not_found")?;
            if matching.next().is_some() {
                return Err("ambiguous_operation_id");
            }
            Ok(project(operation))
        })
        .await;
        match result.unwrap_or(Err("journal_unavailable")) {
            Ok(operation) => CallToolResult::structured(json!({
                "snapshot":{"schema_version":1,"operation":operation}
            })),
            Err(code) => CallToolResult::structured_error(json!({"code":code,"operation_id":id})),
        }
    }
}

fn project(operation: OperationReadModel) -> Value {
    let (execution, recovery) = match operation.execution {
        OperationExecution::Running => ("running", "observe"),
        OperationExecution::RecordedComplete => ("recorded_complete", "recheck_receipts"),
        OperationExecution::NeedsReceiptResolution => {
            ("needs_receipt_resolution", "manual_receipt_resolution")
        }
        OperationExecution::Interrupted => ("interrupted", "reopen_same_plan"),
    };
    let verified = operation
        .stages
        .iter()
        .filter(|stage| stage.state == StageState::Verified)
        .count();
    json!({
        "operation_id":operation.operation_id,
        "execution":execution,
        "recovery":recovery,
        "verified_stages":verified,
        "total_stages":operation.stages.len(),
        "last_failure":operation.last_failure,
        "needs_receipt_recheck":operation.needs_receipt_recheck,
        "journal_has_torn_tail":operation.journal_has_torn_tail
    })
}
