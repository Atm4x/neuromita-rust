use super::*;
use crate::ai_runtime::install_operation::{InstallOperation, OperationStage};
use uuid::Uuid;

async fn journal(client: &mut McpClient, id: Uuid) -> Value {
    let response = client
        .call(
            "presenter_installation_journal",
            json!({"operation_id":id.simple().to_string()}),
        )
        .await;
    let operation = &response["snapshot"]["operation"];
    assert_eq!(operation["operation_id"], json!(id));
    assert_eq!(operation["needs_receipt_recheck"], true);
    operation.clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e1_http_mcp_tracks_import_and_reopens_only_repeatable_stages_by_uid() {
    let _serial = crate::runtime::CORE_TEST_MUTEX.lock().await;
    let (root, app, mut client) = start_worker_acceptance(true).await;
    let archive = root.join("fixture.tar");
    let checkpoint = root.join("fixture.pth");
    std::fs::write(&checkpoint, b"fixture checkpoint").unwrap();
    client
        .call(
            "presenter_speech_settings",
            json!({
                "action":"create_voice_set_archive","path":archive,
                "draft":{"id":"fixture","version":"1","name":"Fixture","locale":"ru",
                    "authors":["Test"],"license":"test",
                    "characters":[{"character":"Crazy","rvc_v2":{"checkpoint":checkpoint}}]}
            }),
        )
        .await;
    let imported = client
        .call(
            "presenter_speech_settings",
            json!({"action":"import_voice_set","path":archive}),
        )
        .await;
    let status = wait_for_native_install(&mut client, &imported, Duration::from_secs(30)).await;
    let completed = serde_json::from_value(status["operation_id"].clone()).unwrap();
    let receipt = journal(&mut client, completed).await;
    assert_eq!(receipt["execution"], "recorded_complete");
    assert_eq!(receipt["verified_stages"], 1);
    assert!(!receipt.to_string().contains("fixture"));

    let data = root.join("AIData");
    let open = |key: &str, repeatable| {
        InstallOperation::open(
            &data,
            key,
            vec![OperationStage {
                id: "private-stage".into(),
                repeatable,
            }],
        )
        .unwrap()
    };
    let first = "a".repeat(64);
    let second = "b".repeat(64);
    let mut repeatable = open(&first, true);
    let mut once = open(&second, false);
    repeatable.start(0).unwrap();
    once.start(0).unwrap();
    let retry_id = repeatable.operation_id();
    let manual_id = once.operation_id();
    assert_eq!(journal(&mut client, retry_id).await["execution"], "running");
    drop((repeatable, once, client));
    app.shutdown().await.unwrap();

    let (app, mut client) = open_worker_acceptance(&root, false).await;
    let expired = client
        .call_result(
            "presenter_worker_install_status",
            json!({"operation_id":completed}),
        )
        .await;
    assert_eq!(expired["isError"], true);
    let missing = Uuid::new_v4();
    let unknown = client
        .call_result(
            "presenter_installation_journal",
            json!({"operation_id":missing}),
        )
        .await;
    assert_eq!(unknown["isError"], true);
    assert_eq!(
        unknown["structuredContent"],
        json!({"code":"operation_not_found","operation_id":missing})
    );
    assert_eq!(journal(&mut client, completed).await, receipt);
    let retry = journal(&mut client, retry_id).await;
    assert_eq!(retry["execution"], "interrupted");
    assert_eq!(retry["recovery"], "reopen_same_plan");
    assert!(!retry.to_string().contains("private-stage"));
    let manual = journal(&mut client, manual_id).await;
    assert_eq!(manual["execution"], "needs_receipt_resolution");
    assert_eq!(manual["recovery"], "manual_receipt_resolution");

    let mut once = open(&second, false);
    assert_eq!(once.operation_id(), manual_id);
    assert!(once.start(0).is_err());
    let mut resumed = open(&first, true);
    assert_eq!(resumed.operation_id(), retry_id);
    resumed.start(0).unwrap();
    resumed.verified(0).unwrap();
    resumed.finish().unwrap();
    drop((once, resumed));
    let done = journal(&mut client, retry_id).await;
    assert_eq!(done["execution"], "recorded_complete");
    assert_eq!(journal(&mut client, manual_id).await, manual);
    drop(client);
    app.shutdown().await.unwrap();
    std::fs::remove_dir_all(root).unwrap();
}
