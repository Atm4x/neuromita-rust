# NeuroMita — AI Hub lifecycle / ASR / ComboBox specification

Date: 2026-12-02 UTC. Scope: isolated work from `codex/rune-gui-cutover-20261130`, not the primary agent's GUI migration. This specification describes acceptance requirements, not completed implementation.

## 1. Stable identity and release projection

- Use the existing stable worker/package family identity, not display name, version, backend, receipt digest or release artifact ID, for the logical catalog row. Preserve physical release identities, verified hashes and receipts.
- Project one logical card per worker. Select the newest compatible published version by the project's canonical version ordering, not lexicographic strings or release insertion order. An installed newer version must never offer an older version as an update.
- Retain the installed version, available update, physical receipt, model inventory and selected backend distinctly. Historical releases remain available to the installation owner, not duplicate catalog rows. Do not remove historical artifacts or receipts merely to hide duplicate rows.
- Refresh and operation completion must replace the projection without duplicate rows. Explicit downgrade is not part of this feature.

## 2. Update is not model installation

- Separate intent: initial worker installation, worker update, install additional models. The existing native installation owner remains authoritative. Never infer additional-model intent from a release update.
- Update requires no selection of new models. Preserve installed model identities and compatible settings. Compute the required resources of existing installations against the target package; reuse only verified compatible artifacts. New optional models/resources default to unselected on update.
- If no additional required download or unresolved license/resource decision exists, skip resource review/selection and proceed with the worker update. Do not show a mandatory empty second-stage selection. Optional models can be added later via the existing action.
- If mandatory resources for retained installed models change, review only the required changes. Declining must not activate a broken target. Never silently replace the user's model choice. Missing/removed model identities must be reported before activation.
- Activate the target only after complete validation; failed/cancelled update preserves prior usable receipt, models, backend/device and settings. Do not delete the old installation while a runtime lease is active. Use the existing resource/receipt owners rather than a second storage mechanism.
- Modal close does not cancel; a closed modal must not reopen on completion. Cancellation remains explicit. Operations must be fenced against stale plan/session/receipt/release selection.

## 3. Universal ASR capability and session contract

- Normalize per-model IPC capabilities at the native worker adapter boundary into a typed ASR capability (batch, stateful streaming, supported PCM transport/format and limits if declared). Absence/null means no advertised streaming; malformed capability is an error, not an invented guarantee. No model-name/version heuristic in Core or GUI. Capability must refer to the selected package/model and be invalidated on model/receipt change.
- GigaAM adapter: use `gigaam_capability.streaming` from `capabilities`, handle `stream_start`, `stream_push`, `stream_finish`, `stream_cancel`. GigaAM reports streaming for registered Zapformer CTC/RNNT packages, not SSL or older Conformer packages. The current capability does not advertise allowed future-context values; use checkpoint default unless validated values are available. See Vendor-for-burn `models/gigaam/src/ipc_worker.rs` and `IPC_STDIO_WORKER.md`.
- Preserve existing host audio/VAD/utterance ownership. Route compatible ASR models through a stateful session and send contiguous PCM packets as captured, not replayed accumulated waveforms. Preserve bounded packet sizes, ordering, cancellation, stale-session fencing, and one active stream where required. Normalize publication deltas into progressive display; finish flushes remaining text exactly once; final event is committed once. Do not automatically submit partial text as a chat message. Do not silently downgrade after a streaming failure.
- Rune has an opt-in streaming transcript review setting, off by default. In that mode the completed utterance is kept apart from the normal composer and bypasses automatic sending even if that is enabled. Confirm submits the edited result to the owning conversation; Escape in the field discards it. Batch results and the default streaming path retain their original draft/send policy. In-flight and pending results are scoped to the current chat selection; changing the roster drops old reviews rather than moving them between chats.
- Nonstreaming models continue using existing batch inference on completed utterances. No duplicated pipeline, no model-specific protocol in generic Core, no speculative support for Whisper streaming. Do not claim streaming integration if only capability decoding is implemented.

## 4. Search placeholders

- Generic UINKIT searchable ComboBox default: localized `Search…` / `Поиск…`.
- Support an explicit localized contextual placeholder without cloning the control. Model selectors use `Search models…` / `Поиск моделей…`; devices, voices and languages use their own labels where appropriate. Backend and other generic selectors use the neutral default. Keep existing filtering/navigation/focus behavior and visual style.

## 5. Acceptance checklist

- [ ] One logical GigaAM card for v1.0.1 and v1.0.2; installed v1.0.2 never shows an update to v1.0.1.
- [ ] Older installed v1.0.1 offers v1.0.2 once; version ordering covers 1.0.9 vs 1.0.10.
- [ ] Update with zero new models succeeds; unchanged verified resources reused; optional new models not selected/downloaded.
- [ ] Unchanged resource plan skips resource selection/review; mandatory changes and license requirements remain reviewable.
- [ ] Failed/cancelled update preserves old usable installation and selections; refresh/operation races do not duplicate or reopen cards/modal.
- [ ] Capability fixtures: non-null, null/absent, malformed; model changes invalidate prior capability. GigaAM IPC details isolated to adapter.
- [ ] Native streaming fixture emits partials before utterance end and exactly one final result; batch fixture still works; cancel/stale packet handling verified.
- [ ] Generic and contextual placeholders in both languages; no global model search string for non-model controls.
- [ ] Local Rust 1.100 offline tests, no Unity dotnet, no obsolete files, no CI import or remote diff/compare. Record exact base and tests/failures. Commit via GitHub Connector to isolated branch, never overwrite concurrent primary agent work. Update actual `RUNE_CUTOVER_HANDOFF.md` with completed work and residuals, not merely this planned contract.

## Initial state

Observed primary branch HEAD `84b54ce94185da641e493f92277c41906f6de736`; export-only workflow comment commit `a260b344a823c51abd6f7c0e8dcb659560f44355` successfully advanced the primary branch using expected HEAD. Implementation is pending verified bundle and local clone.
