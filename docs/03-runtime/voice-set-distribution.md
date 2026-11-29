# VoiceSet distribution

VoiceSet data is independent of native worker packages. An official set contains the existing `VoiceSetManifest` JSON; its identity is the SHA-256 of the exact UTF-8 bytes. No executable or launch argument is part of this format.

## Publisher deployment

Build NeuroMita with `NEUROMITA_VOICE_SET_ORIGIN` (HTTPS base URL ending in `/`), `NEUROMITA_VOICE_SET_PUBLISHER` (an ID in the independently provisioned publisher policy) and the existing `NEUROMITA_NATIVE_PUBLISHER_POLICY_SHA256`. Provision the matching `Config/native-publisher-keys.json` in the application data root. No publisher or endpoint is fabricated when these are absent. For GitHub Releases the base may be `https://github.com/<owner>/<voice-set-repository>/releases/download/`.

Publish each manifest under its digest as a release tag. Each file is an independent release asset whose filename is its lowercase SHA-256, with the exact bytes and length declared by the manifest. Identical digests within a release need only one asset. A single release therefore serves Silero/RVC, Fish Speech, F5-TTS and OmniVoice; no per-engine duplicate releases are needed. The current layout is uncompressed individual assets, not ZIP bundles. This avoids requiring additional archive extraction or downloading unrelated RVC weights.

Publish `index/voice-set-index.json` at the configured origin. The envelope has three fields: `publisher_id`, `payload` (a JSON string), and `signature_base64` (canonical standard Base64 Ed25519 signature). The exact signature preimage is UTF-8 `neuromita.voice-set-index.v1\n` followed by the exact UTF-8 payload string. The payload JSON has `schema_version: 1`, a positive monotonic `generation`, and `sets`, an array of JSON strings containing the exact VoiceSet manifests. Preserve manifest bytes and bump the version whenever content changes. The complete envelope is bounded to 2 MiB, individual manifests to 256 KiB. The client verifies the envelope against the pinned policy, rejects rollback and same-generation equivocation against its cached index, and retains the previous index on failure. Local installed revisions remain available independently of network discovery.

Only publish voice resources with appropriate rights. This change does not provision publisher credentials, publish real voice sets, or create a repository.

## Installation

Select an installed native TTS, refresh the VoiceSet catalog explicitly, then preview the desired exact set revision. The plan derives requirements from the same function used by inference, lists missing character coverage, and gives the actual number of bytes needed (deduplicated by digest). The confirmation digest identifies the entire plan. Core recalculates it before download and again under storage admission; a stale plan fails rather than silently changing the download. A new revision is staged and published as a directory; additions to an existing revision publish complete verified files without overwriting previously installed content. A crash during the latter may leave a valid partial set, never a ready resource with missing bytes. Invalid existing files require explicit repair; there is no destructive automatic replacement.

GUI exposes preview/confirmation in Local TTS settings. MCP: `presenter_speech_settings` with `refresh_voice_sets`, `presenter_worker_packages` (installed and available sets), `presenter_voice_set_plan` (`id`, `revision`), and `presenter_speech_settings` with `install_voice_set` (`selection`, `confirmation`). Download status and cancellation use the existing native operation APIs. Installation does not automatically change the selected VoiceSet. After installation select the exact installed revision.

VoiceSet import/export and actual publisher release assets are separate remaining work. WAV/transcript structure and digest are verified; model-specific acceptance, including RVC checkpoint parsing, remains the native worker's responsibility.
