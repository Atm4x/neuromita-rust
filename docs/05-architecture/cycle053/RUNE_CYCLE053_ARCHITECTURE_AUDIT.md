# Cycle 053 — архитектурный аудит NeuroMita Rust

## Scope and reproducibility

Historical baseline: `5713d0e3` (refactor: establish acyclic Rust core dependencies), compared with original December bundle `6c20454b51db43edb59aae9616c256f34fa5b84f` and cumulative application tree `e6358f998e4577e49baff7827d59f0ecd28b646e` (Cycle 048, with new Rune vendor from Cycle 052). `git diff --name-only -- src tests Cargo.toml` empty relative to restored index. No production edits or commits in this audit. No performance work.

Read original `future/current-model.md`, `root-primitives-and-client-contexts.md`, `minimal-contracts.md`, `dependency-direction-audit.md`, `generation-and-effects.md`, `lifecycles-and-ownership.md`, `presentation-and-settings.md`, implementation checklist and later contracts including generation presets, Timeline Chat API, post-DSL, tools continuation, regeneration, native worker architecture. Historical proposals are not treated as immutable requirements when a later decision explicitly supersedes them.

### Dependency audit

Scanner parses Rust with syn and visits explicit crate paths / grouped imports, excludes obvious test and legacy GUI files, and filters December Core files using the compiled library dep-info (`active-lib-files.txt`). Historical inventory uses historical source files. Excludes crate roots `lib` and `main`, self edges; normalizes `memory` reexport to `character` for graph analysis. This is source-level, not a fully resolved compiler dependency graph: no macro expansion or exhaustive cfg/reexport resolution. Counts concern Core modules, not vendor or GUI binaries. SCC means mutual reachability of source imports, not a runtime deadlock or proof of duplicate state.

| Snapshot | Modules | Edges | Largest cyclic SCC | Direct reciprocal pairs |
|---|---:|---:|---:|---:|
| Nov 1 | 15 | 47 | none | 0 |
| Dec 10 | 49 | 227 | 31 | 24 |
| Cycle 048 | 50 | 228 | 31 | 24 |

Only new intermodule edge in this scan since Dec 10: timeline -> radix_index. The core dependency problem predates the Rune refactoring. See graph-summary.json and raw TSVs in evidence.

## Findings and proposed changes

| ID | Priority | Finding | Source and proposed change |
|---|---|---|---|
| A01 | P0 | Acyclicity lost; most severe architectural debt | `future/dependency-direction-audit.md`; `request/handler.rs:637–647` calls public `ChatApi` from inside handler after acceptance; auto follow-up marked Presenter. `api.rs` delegates back to request. Route typed follow-up through existing instance-bound ingress, validate origin and policy. `timeline/mod.rs:207–208,1920–2060` imports character state/projection; `turn.rs`, `timeline/domain/model.rs`, settings and runtime cross-boundary types. Extract specific shared immutable values where necessary, separate owner operations; static API implementations at outer boundary. No EventBus or service locator. |
| A02 | P0 | Configuration snapshot contract inconsistent | `generation/PRESETS.md:51–60`, `timeline/CHAT_API.md:18` describe resolution after dequeue, later post-DSL/tools and regenerate docs describe freeze at admission. `request/admission.rs:380` always supplies settings/preset, `record.rs:26` makes them optional, `handler.rs:137–143,211–222` falls back to live lookup. `registry.rs:193–218` missing configuration is exposed through test-only helpers. Not evidence of production fallback on ordinary ingress. Decide operative freeze contract, make mandatory fields nonoptional and fixtures explicit, update docs. |
| A03 | P0 | Duplicate character-profile validation in two adapters | `bin/desktop-common/administration.rs:107–145` and `presentation/ipc_admin.rs:476–496`: both resolve prompt and require three assigned presets; `presentation/settings.rs:297–320` commits profile but lacks shared catalog checks. Move assignment validation into common typed profile operation with revision CAS; GUI/IPC delegate. Verify concurrency and deletion policy separately. |
| A04 | P1 | Persistent redundant speech identities | `settings/speech.rs:200–205,226–251,290–303`: typed `tts_model/asr_model` plus `tts.local_model_id/asr.recognizer_id`; validate checks equality when typed reference present. Active consumers: `presentation/ipc.rs:849–856`, `bin/desktop-common/administration.rs:260–267`, Rune `settings_state.rs:164`, `pages/asr.rs:570`, `pages/sandbox/inspector.rs:287`. One canonical typed reference; derive wire/UI IDs; migrate persisted compatibility fields once, retain importer if needed. No proven mismatch in accepted valid settings. |
| A05 | P1 | Runtime projection composition and observation split | `presentation/runtime.rs:67–90`: merges runtime/live speech/native auxiliary/knowledge failures, observe returns only underlying updates plus separate speech watcher. `bin/desktop-common/runtime.rs` periodically reconciles liveness. Keep external OS/worker polling where necessary; design complete composed snapshot + coherent observation for internal changes. No proof of two process owners. |
| A06 | P1 | Active dual Timeline read contracts | `character/model.rs:147` holds both `HistoryView` and `MitaView`; `timeline/legacy.rs:13`, `timeline/mod.rs:2038,2429`, `request/diagnostics.rs` consume legacy projection. Both derive from same canonical facts, not two mutable histories. Inventory consumers; move lossy legacy view to explicit diagnostics/client projection or remove after migration, preserve visibility/fences. |
| A07 | P1 | GUI projection and orchestration maintenance burden | `bin/desktop-common/runtime.rs:138,699,1250` command/update and large observer; `bin/neuromita-rune/state.rs:156,264` separate UiUpdate projection; `state/administration.rs:21` manual section equality. Distinct GUI drafts and immutable snapshots are legitimate, not a second Core. Consolidate per-domain read models and typed receipts, remove duplicated field comparison where derivable, split coordinator by actual ownership; keep Rune native Tracked/Live. |
| A08 | P2 | API/contract/documentation drift | static facade naming inconsistent (instance NativeHubApi, PresetsApi trait); `GuiPresenter` exposes prompt catalog and prompt-folder facade. Some active GUI uses CharacterId::ALL and definition alongside CharacterCatalog updates. Normalize actual authority and public API naming; don't split mechanically. Current native worker replaces initial Python plan by later explicit decision. Legacy Slint is not default Rune target; do not edit obsolete files merely for cleanup. |

## Preserved guarantees (source inspection)

- One process-level runtime slot and lease; `runtime.rs` contains explicit typed `ApiBindings`, not a dynamic generic service locator.
- Per-character admission/queue and handler ownership; `request/admission.rs`, `request/handler.rs`, `character/handler.rs`. No second CharacterHandler owner identified.
- Canonical Timeline facts and revision/selection/context fences; subjective character view remains. Old projection is a derived view, not independent mutable truth.
- Request acceptance/effects before terminal successful outcome, typed voice failure/cancellation, `request/record.rs` and `request/handler.rs`.
- Core / Presenter / DesktopRuntime / Rune adapter separation remains at composition level, with local drafts/observation rather than a second domain store. Worker lifecycle is native by later explicit design. No evidence that legacy Slint is a live fallback in default build.

## Target architecture

Acyclic value contracts and storage/owner modules; use-case-specific ingress and coordinators above them; explicit outer composition root; typed presenters/read models and API adapters above domain. No generic event bus, universal Context, duplicate global registry, or parallel architecture. Keep external compatibility at explicitly owned boundaries. Restore graph fitness checks with exact imports/reexports and feature scope; test one operation across GUI/IPC, settings snapshots across queue, timeline visibility and lifecycle, migration and stale receipts. Ratchet cycles down to zero, then enforce. Do not equate imported type with ownership or split every module into crates prematurely.

## Verification limits

Source-level audit; no exhaustive functional parity, cross-platform or crash injection verification. Full-feature Cycle 052 test binary reused: 13 selected tests; 7 observed PASS, one ignored (FFmpeg required), five not completed before tool timeout (including in-flight editor test). No new full test suite/build in this audit. Raw log included. No claim of production runtime failures from static findings. Source changes: none. New Rune remains as integrated in prior cycle; whole upstream Git identity not reverified here. Future scope: audit remaining operations (memory/knowledge/game/worker lifecycle), enforce a canonical current specification, repair A01–A03 before optional GUI cleanup.
