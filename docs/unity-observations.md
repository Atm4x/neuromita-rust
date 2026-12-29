# Unity observations v1

The Timeline catalog advertises `unity_observations_version = 1`. A client submits an
`action=timeline` command named `unity_observations`. Use a fresh operation UUID for each
batch and one distinct event UUID per observation. Each batch targets a single observer
in the selected Sandbox session and branch. No text generation is required.

```json
{
  "action": "timeline",
  "command": "unity_observations",
  "operation_id": "6f3a5bf68f904bb897343f70bd0f415e",
  "session_id": "cfb5ab86154c4efa878fc350d937224d",
  "expected_branch_id": "d852647edb1848189ff493b07852d1be",
  "observer_character_id": "Kind",
  "events": [{
    "event_id": "b2384d8445344d6599eff4a1ddc2b525",
    "occurred_at_unix_ms": 123,
    "text": "You explored Floodline with ShortHair.",
    "activity": {
      "kind": "outing.completed",
      "game_day": 17,
      "minute": 875,
      "location": "InfinityHub",
      "participants": ["kind-instance", "short-instance"],
      "owner_actor_id": "kind-instance",
      "peer": {"actor_id": "short-instance", "character": "ShortHair", "epoch": null},
      "plan_id": "walk-17",
      "series": "Drift",
      "route": "Floodline"
    }
  }]
}
```

The example shows the command body. Use the usual game-link envelope with request ID
and protocol version. Send 1–24 events of up to 400 UTF-16 code units each. Game day
and minute are optional together. Route, series and plan ID may be absent.
Participants are descriptive IDs. Only the addressed observer learns the fact.
Send a separate first-person observation with separate IDs to every other witness.
Hardcore still requires its own instance-bound dialogue path.

Send `owner_actor_id` and `peer` only with catalog capability
`unity_activity_actors_version = 1`. The owner belongs to the participants.
A solo trip omits the peer. On a joint trip the peer uses the existing relationship
identity and must be the other participant. Freeze the negotiated fields for each
operation. A retry sent to a newer server retains its original shape. Suspend a
pending operation if the receiving server lacks a required capability.

Persist the operation before sending. On a lost acknowledgement replay the same
content, including timestamps. On success match the operation, branch, session,
observer and ordered event IDs before removing entries. The old
`sandbox_observations` spelling remains an alias with the same receipt namespace.
Older clients may send text-only events. An old server cannot accept activity data.

The Timeline stores a UnityEvent per observation. Typed activities enter the recent
conversation as event data. The history window bounds them separately from messages.
Older activities are eligible for scoped history search when enabled, and evidence
is checked against the selected character view before rendering. Plain observations
retain the previous history policy. Only a structured `outing.completed` with a plan ID,
owner and fully identified participants can also create a private `RagOnly` record.
The record describes the route (or series) and optional companion. Retained
matching content prevents another insertion, including after forgetting. Repeated
trips still contribute individual events. The observation and its linked memory
change share one SQLite transaction. The receipt acknowledges only client event IDs.

## Personal history at dialogue time

Send integers `context.game_day` and `context.game_minute` (0–1439) from the
same game clock used to record the activities. Rust groups identical descriptions
in the observer's Timeline view, showing the latest six distinct entries each
for today and yesterday. Without the clock, dated summaries are omitted.
The raw event history and long-term retrieval remain available independently.

On eligible relationship turns, a nearby peer with the same actor ID and character
also gets a count of completed trips together in the observer's context.
The count comes from the observer's history. No other character receives an event
through this lookup. Labels, permissions and invitations still follow the existing
relationship rules.

Run the SQLite tests with `cargo +1.100.0 test --locked --offline --no-default-features --features sqlite-system -p neuromita --lib -j 1 unity_observations`.
The ignored exchange test is launched from the UnityPlayground life profile with
`-RustRoot` pointing to this checkout. The `unity_directed_reply` integration target
checks the outgoing provider payload and privacy across a restart.
