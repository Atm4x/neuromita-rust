# Native speech UX and legacy Models migration

Baseline: `57331971c7c6aae2a968125ba2711ec003e1401e`. Branch: `codex/native-speech-ux-migration-20261130`.

- [x] GUI-01: Local speech settings show the installed model and character VoiceSet selectors; remove manual catalogue refresh and archive import/export from this page, retaining Core operations and pre-existing controls. Do not expose a redundant local-language selector unless inference requires it.
- [x] GUI-02: Display human-readable model names, never receipt digests or machine identifiers. Keep exact typed identities for selection.
- [x] GUI-03: Trace installed ASR receipts through the shared catalog, selection, settings, and capture lifecycle; allow initialization from a stopped worker, preserve explicit errors and runtime readiness semantics.
- [x] MIG-01: Convert the legacy Models directory into a native VoiceSet using the existing migration module, presenter and MCP. Scan first, map the nine known CharacterIds, preserve incomplete sets, report unsupported ONNX and incomplete resource pairs, copy resources into independent character paths (historical GhostMita mapping for Ghost and Creepy; no runtime alias), never modify the source. Reuse verified VoiceSet publication and installation progress, with no Python runtime or intermediate TAR.

Acceptance: Rust 1.100.0 offline, limited jobs and debug info; targeted tests and headless check, GUI check if memory permits. Real Windows/GPU acceptance remains separate. Publish only to the dedicated branch using the GitHub connector, no workflow dispatch/import runners.

Implementation status: all four code paths updated; Windows GUI and hardware acceptance are still open. Headless MCP check and the three migration tests, receipt readiness test and language catalog test passed on Rust 1.100.0. Migration is exposed via `presenter_legacy_models_plan` and `presenter_legacy_models_migrate`; poll `presenter_worker_install_status`. Use `--allow-content`, and `--allow-write` for publication. The GUI has no preexisting dedicated migration page; the presenter is shared and no new controls are added to voice settings.
