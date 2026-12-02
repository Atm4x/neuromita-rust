# Vendor-for-burn: single worker ownership

Status: target contract for radical development-format cutover, 2026-12-02.
This supersedes revision/receipt-based Vendor-for-burn installation contracts in older handoffs. No migration, aliases, fallback or retention of the old dev layout. Independent standalone native packages, VoiceSets and shared runtime libraries are not part of this cutover.

## Identity and ownership

- A worker is identified by its stable publisher `package_id`. At most one installed worker per package, independent of the number of models or updates. A model is an input resource declared and consumed by the worker, not a separately installed copy of the worker. A stable resource selection is `(package_id, model_id)`.
- Versions, archive SHA-256, file digests, signed-index pins and reviewed plan fingerprints verify content and admit operations. They must never identify persistent user configuration or multiply installed workers. Process generation/UUID and embedding-space fingerprints are separate runtime concerns.
- The Core native worker owner controls discovery, install, update, resource availability and process lifecycle. Rune, Slint while active, IPC/MCP, speech and knowledge consumers use the same owner/projection. No duplicate GUI inventory or settings owner.
- TTS conversion is a setting of the worker's speech-chain configuration for a stable model selection, not a property of a weight file or installation receipt. Execution, device, inference and selected speech/knowledge references are stable across updates. Updating a worker must not rewrite them.

## Storage

```
AIData/WorkerPackages/
  silero-tts/
    package.json             # current verified package descriptor
    runtime/                 # one executable, bundled libraries, manifest
    resources/
      v5_ru/                 # current resource pins and verified weights
      v3_en/
  rvc-v2/
    package.json
    runtime/
    resources/               # engine's HuBERT/RMVPE, not duplicated in TTS
  .staging/<package_id>/     # transient candidate/rollback/discovery only
```

Resource directories are worker-owned; their records contain only resource input pins, not copies of worker metadata. Shared VoiceSets/CUDA/TensorRT remain independently owned. The current verified publisher ZIP may be retained once as authentication evidence while the signed index pins archives rather than manifests; no old archive history. Reusing an unchanged artifact must not download or duplicate its bytes. Candidate data is never selectable. A candidate may exist while the user reviews a plan; completed or explicitly cancelled operations must remove transient data. No permanent A/B slots or hash-addressed copies.

## Update and concurrency

1. Prepare and verify one candidate for the exact release, preserve the current worker and resources during transfer/review. Match existing model IDs and verify their declared input pins. Retain identical files using same-filesystem links (not a second physical copy); download only changed/missing resources.
2. Validate the entire candidate and reject incompatible installed resource/service or execution changes. Stop relevant live processes and exclude concurrent starts/inference during the cutover. No changes to settings on a successful update.
3. Publish through a bounded filesystem transaction using temporary rollback data; recover or clean up interrupted replacement. No active pointer to historical versions. Restore on pre-commit failure; delete superseded data after commit. Cancellation before publication must not change the active worker. After publication report the actual result, not a fictitious rollback.
4. Restart/reconcile consumers using stable selections. Embedding cache identity must be derived from actual verified computing content, not the stable selection key. If a changed worker cannot start, report the failure explicitly.

## Acceptance

- Installing two models retains one runtime and one resource directory per model.
- Repeated updates do not increase persistent worker/runtime/settings/resource counts. No hash-addressed worker copies or per-receipt RVC state.
- Cancellation, failed transfer, invalid plans, incompatible release, stale commands, interruption of publication and cleanup tested independently. Exact verified release remains a precondition for package commands.
- Validate actual native launch, ASR/TTS/RVC and semantic selection/projection, embedding invalidation, UI and IPC contracts. Distinguish Linux fixtures from physical Windows acceptance.
