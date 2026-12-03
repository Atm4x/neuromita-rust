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

## Publication boundary and consumer reconciliation

- Resource-plan review for an update first resolves and verifies the previous worker's complete input set. Local-only models must supply all required inputs together. A publisher download plan remains authoritative; only exact or explicitly compatible local pins may substitute for published downloads. In particular, local RVC engine files never bypass the built-in HuBERT/RMVPE pins. Review byte totals exclude accepted retained inputs.
- Worker package transfer, weight transfer and resource metadata temporary files use the same per-family `.staging/<package_id>/` area. Startup recovery discards unfinished transfer data; it must not discard rollback data when the canonical descriptor is missing or invalid. No staging directory may be selectable as an installed worker.
- Acquire the existing knowledge and service transition/inference fences before stopping a consumer; acquiring those fences is cancellable. Recheck the reviewed settings revision and cancellation immediately before teardown and again before publication. Verify the archive even for a package-only update. Resume ASR/TTS sessions actually retired by the transition, resolving the canonical package after publication or the previous package after pre-publication failure. If selection changed, do not resurrect a deselected/disabled service. RVC is recreated lazily on the next conversion; an explicitly opened diagnostic process is not automatically reopened. The knowledge owner rebuilds selected native retrieval after teardown, including on failure.
- Execution preference lookup is exact `(package_id, model_id)`, not a scan of all families with the same model name. The speech watcher must not retire a newly restored process just because its content pin differs from a pre-cutover observation.
- Publication success and runtime initialization success are distinct outcomes. Once the canonical worker directory is replaced, a cleanup or restart failure is an installed result with a warning, not a cancelled or rolled-back installation. GUI adapters must preserve this distinction. No settings rewrite on update.
- Direct resource installation is a single directory publication: materialize and verify weights inside a private per-worker transfer stage, write and sync `resource.json` there, revalidate the canonical worker and destination, check cancellation, then rename the complete directory to `resources/<model_id>`. A failed or interrupted transfer does not publish an incomplete resource. Existing resources are verified before reuse; a directory missing its record is an integrity error, not a legacy import path. Startup recovery removes abandoned transfer stages. This is process-interruption atomicity, not a certified physical power-loss guarantee.
- The installation owner distinguishes a successful committed Vendor publication from a cancellation request that arrives afterward. Standalone legacy installation semantics remain unchanged. Generic Vendor launches must resolve a canonical installed resource with matching archive and local input pins; a prepared archive alone is not a launchable model.
- The existing Core `worker_transaction` owns one current review capability, not a persistent installation identity. Package preparation, initial resource selection and review issue execute under that gate. Every successful review (including an identical selection and archive pin) receives a fresh in-memory UUID included in the confirmation fingerprint. New review issuance supersedes the old one; matching candidate/discovery pins transfer ownership without copying files, while no-longer-selected staging is discarded. Confirm consumes only the exact current capability before revalidation and execution; stale confirmations fail and stale discard is an idempotent no-op. The GUI sends the capability to defer, not caller-chosen package/archive or discovery paths. Core owns cleanup even on pre-admission failure and reports cleanup errors separately. Closing the modal does not cancel. Direct package install cannot stage an update without explicit replacement preparation. A failed fresh resource review after successful package publication explicitly reports that the package remains installed. A review remains usable until superseded, confirmed, explicitly discarded or session shutdown; no periodic expiry timer or persistent review registry. Normal idle shutdown cleans the current review; startup recovery covers interrupted shutdown/transfer. Arbitrary task-abort and physical power-loss acceptance remain separate.
- Vendor package/discovery, model-resource and shared GPU-runtime operation admission uses the existing InstallationOwner with session-only accounting. The canonical filesystem transaction remains the recovery authority; completed or interrupted operations do not create production `.jsonl` or `.lock` records. The latest status, existing bounded 16-result download buffer, cancellation, admission, and inventory notifications remain available. Independent standalone package and VoiceSet journal semantics remain unchanged; no migration/deletion of pre-cutover journals.
- A reviewed multi-resource recipe has separate admission, execution and configuration outcomes. Reject stale or incomplete review before execution. During execution, record only newly published canonical components (shared runtime, worker, model resource, replacement); candidate-only transfers and existing verified files are not publications. If subsequent execution fails or is cancelled, keep committed components and report the interruption with the actual publication list. This list is invocation-local, never a persistent installation identity or another inventory.
- When all requested fresh resources are canonical, a late cancellation, settings CAS conflict or persistence failure is a configuration warning, not a resource rollback. Fill only missing execution defaults under the reviewed settings revision. Successful canonical publication must remain successful after late cancellation or inventory-observation failure; release the existing operation admission and notify the inventory projection. Standalone legacy installers retain their own journal and completion semantics.
- A fresh recipe retry re-reviews the original `(package_id, model_id)` selection including requested RVC, not a new default model. Resolve already-installed inputs from the canonical resource record; revalidate its pins and reuse its weights without the original source or duplicate bytes. A missing local-only resource still needs explicit artifact input. Match every request by worker and model. A shared RVC worker already installed is the dependency target; installing another TTS consumer must not implicitly upgrade RVC. Updates reprepare their exact staged replacement when required.
- Rune shows partial installation and committed components separately from error/cancellation; retry asks Core for a new review. Ordinary closure stays closed. Slint while active projects the same Core result. Settings and activation remain separate from resource readiness.
- Remaining acceptance: live signed publisher downloads and Windows process stop/restart, RVC/semantic reactivation, full preparation/confirmation on a signed publisher archive, arbitrary task-abort cleanup and cancellation across every recipe boundary and physical power-loss durability still require targeted acceptance.
