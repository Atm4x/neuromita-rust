# Native installation: worker discovery, whole VoiceSet and legacy migration

Status: accepted architecture, 2026-12-01. This specification supersedes model-specific VoiceSet installation and the pre-download WorkerRecipe UI. See `voice-set-distribution.md` for the signed catalog and archive format.

## Ownership and invariants

- Release index lists downloadable worker package identities, versions, archive lengths and digests. It is not a model catalog. Core must not use a bundled copy of model manifests to predict contents of a worker it has not obtained.
- A verified worker archive owns its manifest, available models, installation plans, launch arguments and engine resources. Backend choice belongs to the execution policy, not the install popup. Silero defaults to CPU (Flex/Cpu); F5-TTS, Fish Speech and OmniVoice use a compatible advertised GPU backend (CubeCL or TensorRT). Do not silently downgrade these TTS families to CPU.
- VoiceSet is an independently installed, complete manifest revision. It owns every declared character representation: short WAV/TXT, long WAV/TXT, RVC PTH and optional INDEX. An author may omit characters or representations; a client may not install only a subset. VoiceSet does not own engine weights, executables or runtimes.
- Installing or removing a worker, changing a backend/model or toggling RVC does not mutate or trigger installation of VoiceSet. Runtime composition checks the resources needed for a request and reports missing author-supplied capabilities; it does not download anything implicitly.

## Worker installation session and presentation

One installation session is reserved at a time in the Rune desktop adapter; the native installation owner remains the only writer of packages, runtimes and receipts. The session key is the package ID and exact archive revision. Its lifetime is independent of the modal window and page navigation. The desktop runtime owns the async stage task and its cancellation token. Closing the window (including Escape) never cancels a task or abandons a review. The separate Later action releases a reviewed session without discarding already verified files. Simultaneous recipe downloads are not supported by the existing native owner.

1. **Information.** An uninstalled card has Install and a square Info action, not Settings. Info opens the modal with description and release-index version/archive size; it performs no writes or downloads. Install in the modal starts preparation with the modal visible. Install on the card starts the same preparation without opening it.
2. **Preparation.** Download and verify the worker archive through the native installation owner. The card displays preparation progress (percent for the current transfer when known, otherwise indeterminate), an animated loader inside the fixed-height card and a separate red Cancel action; no bottom progress bar or card reflow. The modal can be opened or dismissed at any time. No model list is predicted before verifying the archive. If a valid archive is already installed, preparation reuses it.
3. **Resource review.** On completion retain the Core-derived selection and plan even when the modal is closed. With the modal open, transition directly to review; otherwise the card displays Install resources and reopens the existing review when pressed. The Sandbox-style anchored scrollable checkbox menu has no search field. One default model is selected, may be unchecked, and multiple checks are edited without triggering a request per click. Closing the menu recomputes the Core plan once. No backend/GPU selector; engine dependencies cannot be deselected individually. Offer RVC for TTS, default checked only for Silero. Direct RVC requires the engine model. If the RVC manifest is unavailable, an explicit intermediate consent fetches only its verified archive to cache, then requires another review and confirmation of the complete plan. No weights are installed before full approval. Show the selected dependency tree, cached/installed state, known sizes and lower bounds where needed. Require at least one primary model for final installation; the user may retain just the worker using Later. Models needing user-supplied artifacts retain an explicit local-files workflow.
4. **Resource installation.** Confirm the exact review revision; revalidate model/package identity, inventory and settings before starting. Execute required runtime and model operations sequentially using the native installation owner. Both the card and optional modal display live progress. The session cancellation token is checked before each component and during the wait for its exact native operation ID. Cancellation waits for native finalization rather than abandoning a task; a completed atomic publication may remain, but the next component must not start. Do not send a generic cancellation for an unrelated operation. Every cancel action first shows an explicit warning; dismissing it sends no command and restores the previous modal or card. The modal presents only the current stage, not a numbered stepper. Completion uses a centered success icon and neutral text. No silent auto-selection of TTS/VoiceSet or conversion settings.
5. **Terminal state.** Present success only after the confirmed installation completes; the catalog's installed state is derived from verified package and weight receipts. Error and cancellation states are explicit, with retry using retained verified components. The settings action becomes available for an installed package with assets. If an authoritative release index advertises a different revision of an already installed family, mark that available revision as a new release and allow its normal review flow; do not silently replace active worker receipts. Historical revisions remain distinct. The popup may be dismissed at any stage.

## Whole VoiceSet protocol

AI Hub / VoiceSet is an independent catalog with refresh, complete-install review and TAR import; Local TTS settings only select installed sets. Catalog, archive import/export, legacy conversion and runtime selection use the same manifest identity. Online plans cover all declared files, independent of workers. Deduplicate transport by digest. Verify every staged asset (size, SHA-256, structural admission); publish a complete revision by rename. Existing incomplete revisions are excluded from installed inventory. Explicit repair may reuse verified files and publish the completed revision. A valid complete revision is immutable and reusable. The logical publication boundary is one set, not one representation. No automatic background completion or dependency race with a worker installation. An author may publish a new complete revision with fewer resources, but that is a different manifest, not a partial installation.

## Models -> VoiceSet migration

Scan the selected legacy Models directory using the established character-name map. For each recognized character read `<name>.wav` plus `<name>.txt` (long), `<name>_Cuts/<name>_default.wav` plus its `.txt` (short), `<name>.pth` plus optional `<name>.index` (RVC). `GhostMita` maps to Ghost and Creepy as before. Unsupported ONNX, incomplete WAV/TXT pairs and orphan indexes are reported; do not guess names or convert unknown files. Show the number of short/long/RVC representations, missing characters, bytes and diagnostics. Bind confirmation to source paths, lengths, digests and complete draft metadata. On confirmation copy all recognized representations to private staging, verify source stability, create a complete VoiceSet manifest, and use the same verified publication path as import. Keep original Models untouched. No installed worker is required. Repeating an unchanged migration reuses the same identity; changed input invalidates confirmation.

## Storage and publisher boundary

Desired physical layout uses readable package/model/set identities and immutable version directories with hashes in receipts/manifests, rather than digest directory names. The current native registry still uses digest directories for exact identity. Do not silently relocate existing installations without an explicit receipt/path migration and recovery tests. The GUI must not expose digest paths as normal installation information.

The existing Vendor-for-burn RVC archive lacks a complete engine-weight install plan. The currently shipped RVC adapter in Core still supplies HuBERT/RMVPE metadata. Target contract is to move this into the published RVC archive and remove the adapter after validating the new release. No claim is made that the external vendor release has changed. Similarly the official VoiceSet catalog/assets need configured publisher credentials and deployment. Windows execution and actual large downloads require separate production acceptance.

## Rune: installed model parameters

The installed package detail page is a single compact workspace with two tabs:
Parameters and Resources. The package header and selected model identity are shared.
The Parameters tab displays only applicable execution, activation, conversion and
inference controls. Backend, physical GPU, model, character and speaker selectors
use bounded anchored menus with a selected-item check and no search field. CPU
execution hides GPU selection. Re-selecting the same backend preserves the GPU;
a different backend clears it. Model and character switches retain the existing
unsaved-draft confirmation. Saving execution and individual inference edits uses
existing Core commands, with controls local to their scope rather than a misleading
page-wide Save button. The Resources tab owns local artifact selection, weights
review and download, and the isolated diagnostic worker start/stop actions. Tab
changes do not reset drafts or bypass validation. No installation-session or
VoiceSet ownership changes are introduced by this layout.
