# GameLink protocol — runtime-origin command and push channel

Unity-клиент: [полная спецификация JSON-команд, push-событий и последовательностей интеграции](unity-game-link-integration.md).

GameLink is a newline-delimited JSON TCP protocol enabled by `ApplicationConfig::game_link`. Each request frame has `command_id` (UUID) and `command` (tag). `ServerLifecycle` remains an independent local administrative endpoint; both use one Application Core, Chat API, Timeline, SettingsOwner and generation backend.

GameLink binds to loopback. The default limits are 32 concurrent connections, 16 retained game sessions, 64 KiB input frames, 64 semantic events per batch, 4096 receipts per session, 64 queued outbound frames and a ten-second handshake deadline. A disconnected session remains resumable for 30 minutes by default. A session token acts as a bearer credential within this local transport.

## Session and delivery

- `hello` creates a session and returns `hello_ack` with `session_id` and `session_token`.
- `resume` submits both credentials. The new connection owns the session and the old socket closes. The server pushes `session_resumed`, a `session_state` containing current GameContext revision, PTT and playback, then current request snapshots.
- `ping` returns `pong`.
- The game connection receives `request_accepted`, `request_updated`, and terminal `request_completed`, `request_failed`, or `request_cancelled` automatically. Request snapshots carry `request_id`, a monotonically increasing `revision`, and the actual state. The client reconciles snapshots by identity and revision. No polling or subscription command is needed.

The client applies structured result segments locally and filters repeated snapshots by request ID and revision. A successful result contains `text`, `event_id`, and validated `segments`. A voice synthesis failure preserves the already accepted text and event ID.

`segments[].hint` carries optional player-facing HUD text for Unity to display. Core normalizes a model's `hint.show` intent into this field before accepting the reply. An intent must carry one nonempty string in `payload.text`, `payload.message` or `payload.value`. Conflicting hints in one segment reject the response. The field uses ordinary segment delivery, independently of the `update_context` capability strings.

## Canonical event ingress

- `publish_message` takes `event_id`, `occurred_at_unix_ms`, `character` and `content` and publishes a player message addressed to that character.
- `publish_events` takes an ordered array with `event_id`, `kind`, `occurred_at_unix_ms`, `actor?`, `observers` and `payload`. Allowed kinds: `unity_event`, `game_started`, `game_action`, `game_ended`, `character_joined`, `character_left`, `player_inactive`, `proactive_opportunity`. The batch enters Timeline atomically through `SemanticBatch`.
- `reply(character,message_id)`, `react(character,event_id,instruction?)` and `initiate(character,instruction?)` start generation through ChatApi. They use `RequestSource::Game(session_id)` and choose `VoiceSettings.in_game`. `cancel(request_id)` is restricted to the current game session.

The persistent `game_link.ignore_requests` setting (default false) rejects new Game-origin generation at ChatApi admission with `request_rejected`. It covers Reply, React and Initiate, not message/event publication, camera ingress, context, cancellation, connection or already admitted requests. Admission samples the current setting before acquiring the preset and again before Timeline admission; changing it is not cancellation or an atomic transaction spanning settings and Timeline. A replay of an already accepted command ID still returns its receipt. Idle-only filtering requires an explicit request classification contract from Unity and is not inferred from free-form instructions.

The desktop mini-game permissions (`minigames.enabled`, `chess`, `sea_battle`, `allow_with_unity`) are persisted separately from request admission. The character owner checks all new desktop match starts, including supported model-proposed starts, against the current settings and actual live GameLink session count. Disabling a permission does not end an existing match, disable its moves, or cancel accepted reactions. Defaults preserve the previously available desktop games. The connection and settings checks are admission snapshots, not a transaction spanning the GameLink registry, SettingsOwner and Timeline. A disconnected retained session is not an active Unity connection. The desktop launcher explicitly targets the selected Sandbox character; `GameRuntimeContext` has no typed current Unity interlocutor, so it must not infer that target from arbitrary world data.

The producer supplies canonical event identities and observers. Core validates event semantics at Timeline ingress; the Unity-to-actor observer authorization policy remains a separate integration boundary.

## In-game camera observations (FrameRecorder receiver)

The `game_camera` policy is `{enabled, continuous, on_demand, frames_to_send}`. It defaults to disabled, continuous denied, on-demand allowed when enabled, and at most four frames per transfer. These are receiver permissions, not camera activation acknowledgments. The producer must use the current `game_settings.revision`, also pushed in `game_settings_updated`.

1. `begin_camera_observation` takes a `descriptor` object: `event_id` (UUID), `character`, `mode` (`continuous` or `on_demand`), `occurred_at_unix_ms`, `settings_revision`, and `frames` (ordered array of `{captured_at_unix_ms,size_bytes,sha256}`). Frame timestamps must not decrease or exceed the observation timestamp. SHA-256 is lowercase hex of the raw JPEG bytes. The response `camera_observation_ready` contains a connection-owned `upload_id` and `max_chunk_bytes`.
2. `camera_observation_chunk` takes `upload_id`, zero-based `frame_index`, `offset` (decoded byte offset), and `data_base64`. `camera_chunk_accepted` returns `next_offset`. Each frame must advance contiguously; an exact already received range may be replayed. A different payload at an old offset is rejected. Chunks are at most 32 KiB decoded and must fit the configured JSON line limit.
3. `commit_camera_observation` takes `upload_id`. All frames must be complete, hash-valid and decodable JPEGs. Limits: four frames or the smaller configured limit, 2 MiB per JPEG, 4096 pixels per dimension, 8,388,608 pixels per frame, and 64 JPEG scans. Two concurrent validations are permitted globally. A busy validator rejects commit without consuming the upload; retry before its 30-second absolute deadline. Other validation failures after consuming the upload require a fresh begin.
4. `camera_observation_published` contains `event_id` and `replayed`. Commit publishes one private `CharacterObservation` with actor and observer equal to the selected character, typed image references owned by Timeline Assets, and `provenance.source=mita_camera`, mode, game session and frame timestamps. This is not a player message. Receiving frames never starts generation. Use the existing explicit `react` command if a response is required.
5. `abort_camera_observation` discards a pending `upload_id` and returns `camera_observation_aborted`. One upload per connection; an identical begin can return the same pending ID. Timeout produces `camera_upload_expired`; disconnect or ownership transfer discards unfinished uploads. Resume cannot resume binary transfer. A successful commit receipt remains session-scoped, and replaying the same event with identical observation content in the same game session is idempotent on the selected Timeline branch. Reusing an event ID with changed content is rejected.

Every upload captures the Timeline selection and character knowledge epoch. Commit rechecks these and the settings revision after validation. The settings check is a snapshot, not an atomic transaction spanning SettingsOwner and Timeline. A rejected publication can leave unreferenced assets for future archive-aware cleanup. No client file paths are accepted. Actual Unity capture, ring buffering, quality/interval settings, on-demand request integration and producer reconnect behavior require the active Unity implementation; the Rust receiver alone does not implement these.

## Transient runtime context

`update_context` accepts a complete `GameRuntimeContext` object with `revision`, `scene?`, `world` (JSON object) and `capabilities` (string list). Revisions must increase, and all fields have size limits. `context_applied` acknowledges acceptance. Retrying an identical command ID replays its receipt. Replaying an older revision with a different command ID is rejected.

GameLink copies the most recent immutable snapshot at **request admission**. It is carried in the request to generation as `CharacterContext.runtime_context`; the provider receives it as a separate `[LIVE GAME SNAPSHOT]` message containing data from this specific game session. Timeline knowledge and CharacterState are still captured through the canonical ContextCapture. Launcher requests have no GameRuntimeContext. The session's current context survives reconnect and is replaced by the next accepted revision.

## Voice, playback and ASR feedback

`get_game_settings` returns a scoped projection (`game_settings`) with revision, game voice enablement, volume, profile, `game_camera` receiver policy and `requests.ignore_requests`. Every SettingsOwner change pushes `game_settings_updated` to connected game sessions.

For a successful TTS response, `request_completed.audio_asset` contains the generating `request_id`, `format: wave`, `size_bytes` and a SHA-256 checksum. `read_audio_chunk(request_id,offset,length)` returns an `audio_chunk` with Base64 audio data, a byte offset and `next_offset`. Length is bounded to 16 KiB. The audio remains owned by the accepted request; bytes are read from the existing response, with no second asset store. A session can access only its own request's audio. Assets remain available while the request is retained by the game session.

- `report_playback(request_id,playback_id,phase)` accepts `started`, `completed` or `failed` for an owned completed audio response. It validates state transitions and returns `playback_accepted`.
- `report_ptt(capture_id,generation,active,cancelled?)` tracks Unity's microphone capture state and rejects stale generation and inconsistent cancellation. It returns `ptt_accepted`.
- Both feedback states are retained in the session and included in `session_state` after resume. Unity performs game-side microphone capture and suppresses local playback echo. The Rust desktop ASR pipeline has its own independent audio controller for launcher-origin speech.

## Capacity, retries and safety

Frames are bounded while reading, before the complete line is accumulated. A slow consumer whose outbound channel fills is disconnected and can resume. At receipt capacity, new side-effecting commands are rejected before admission. `command_id` collisions with different payloads are rejected. Read-only commands can be repeated. Request and audio lookup are session-scoped; a new TCP socket without the session credential cannot obtain the previous session's results.

The in-process session registry is intentionally transient. Restoring active network state following a full Core restart belongs to the deferred durable recovery work (#54). Transport-level `resume` restores state during the same application process lifetime.

World-event receipts have a separate lifetime. The selected Timeline branch identifies a `publish_events` batch by its ordered list of event IDs. After opening a new GameLink session or restarting Core with the same branch, a client can resend the same batch and get `events_published` with `replayed: true`. An event's observers form a set. Ordering and repeated observers do not affect identity. Reusing the event identities with different semantic content is rejected. The GameLink request registry follows the session lifetime above.

### Dialogue audience

`publish_message`, `reply`, `react` and `initiate` can carry an explicit `audience` with `targets`, `participants` and `seen_by`. The first two are sets of speaker identities (`"player"` or `{"character":"Kind"}`); `seen_by` is the set of character IDs that heard the utterance. Only `seen_by` grants knowledge. For `publish_message`, the selected respondent must be among its witnesses. A client omitting `audience` uses the single-character command semantics. Set order and repeated members do not change the command fingerprint.

Unity captures player witnesses at submission, using local hearing for group input and an explicit private audience for a named recipient. The response has its own witnesses around the actual speaker at dispatch. An explicit `@все` asks Unity to continue the group dialogue through its existing speaker order and turn limits. Each next speaker must have heard the last reply. Unity sends its canonical `event_id` as `message_id` in `reply`; Core does not append a second player message. A model segment can name a known `target`; this addressing does not extend who witnessed the response.

## Integration boundary

The Rust contract tests cover framing, reconnect, ownership, event publication, retry, admission-time GameContext, voice origin, playback/PTT feedback and chunked audio transfer. Unity owns physical gameplay execution and the presentation of result segments.
