# Timeline binary attachments: current contract

`timeline::storage::assets::TimelineAssetStore` stores binary objects by SHA-256 of `media_type + NUL + bytes`. The digest binds a declared MIME type to the bytes; it does not sniff or decode the file. This is deliberately different from the AI model artifact store. The application supplies an explicit **absolute** directory and maximum per-object size; the store rejects relative or empty directory paths rather than implicitly using `cwd`, AppData or XDG. Until the shared portable-root composition is available, no parallel path resolver is introduced here.

Visual ingress is deliberately separate from the byte store. `vision` validates image format, decoded limits, source-specific byte limits and the entire frame batch without any storage dependency; `timeline::visual_assets` supplies the configured store limit and imports original bytes only after that batch has passed validation. Local files, screen/webcam captures and in-game camera observations share this pipeline. A rejected image in a batch leaves no newly imported objects. An I/O failure during a subsequent multi-object import or a rejected event append may still leave unreferenced objects, as described below; this is not a multi-object transaction.

A canonical message stores ordered JSON content parts containing `{"type":"image"|"audio"|"file", "asset": {"digest":"...", "size": n, "media_type":"..."}}`. Raw bytes never go into Timeline events or receipts. `append_checked` validates every binary reference and its integrity before asking `TimelineRepository` to append. Timeline remains the sole authority for identity, observers, branch history and receipts.

Staging uses bounded streaming and random private filenames, followed by a hard link that cannot replace an existing content-addressed object. A concurrent duplicate is accepted only after checking the existing object's integrity. Failure while writing deletes the staged file. Successful asset import followed by failed Timeline append may leave an unreferenced object, **not** a falsely accepted event. A future reachability sweep must consult all branches, snapshots and portable archives; deleting on message hide/reset or a single-branch scan is unsafe. Accordingly the store intentionally has no eager or live destructive GC API. Explicit offline image maintenance is described below.

`read_visible` requires a `MitaView` fixed at the requested branch/context prefix and an event ID whose current visible content contains that exact attachment reference. A wrong observer, hidden message, revised-away attachment, or an asset in an unrelated branch returns `NotVisible`, without touching the file. Once visibility is proved, the read verifies size and digest. `verify` checks presence/corruption without exposing the bytes and is intended for controlled ingress/archive maintenance, not for application UI or provider authorization. Integrity-only checks now hash the file through a fixed 64 KiB buffer without allocating its full content; authorized `read_visible` and archive export still materialize verified bytes because their callers need the payload. These operations share the same size, media-type-bound digest, and filesystem checks.

Open boundaries for #7 and #8: the production chat ingress must adopt `append_checked`; the provider layer must receive a current `MitaView` and injected, authorized asset reader and must reject unsupported MIME types before remote calls. There is no general multi-store commit: an OS file and an SQLite transaction cannot commit atomically by virtue of sharing a method. Automatic orphan deletion remains prohibited. Existing Timeline messages without binary content continue to work unchanged.

Tests in `tests/timeline_files/timeline_assets.rs` cover deduplication, concurrent import, bounded/failing I/O, corruption, missing files, invalid references, in-memory and SQLite visibility, fork/historical reads, hide, import-before-receipt, and SQLite restart. These are local fixtures and do not prove end-to-end chat attachment UI or provider uploads.

For newly published objects, Unix imports synchronize the parent AssetStore directory, the `objects/` directory, and the final shard after the hard-link publication. The same directory synchronization applies to deduplicated concurrent imports before returning success. This closes the gap where a blob file and shard were synced but the newly created shard's parent entry had not been persisted. It does **not** certify full power-loss resilience across every OS/filesystem or a newly created external installation-root ancestor, nor does it solve the documented hostile concurrent path-swap race. On non-Unix platforms the standard library offers no equivalent directory-sync guarantee through this implementation; platform-specific durability remains a separate task.

### Revision content identity

`MessageRevised` has exactly one replacement content source:
`payload.message.content`. A top-level `payload.content` on the same event
is rejected by domain validation, even if its bytes are identical. Asset
verification (`append_checked`) and SessionArchive reference collection use
the same canonical resolver, so a shadow field cannot mask an unavailable
replacement or cause the archive to omit the replacement's binary.

### Pinned on-disk archives (B42 read-only retention boundary)

`archive::PinnedExternalArchive` binds an explicit absolute archive path to the
SHA-256 of its **serialized archive bytes**. `inventory_pinned_memory` and
`inventory_pinned_sqlite` re-open every pin, reject symlinks and non-regular
files, bound the read to the existing native archive limit, recheck the byte
fingerprint, then validate its full `SessionArchive` structure and binary
closure before inventorying all canonical local branches and the pinned roots.
A missing or replaced pin fails the entire inventory; an archive that existed
when a prior inventory ran is **never** trusted from that prior result. These
APIs never load private assets into the user's MitaView, and never delete
anything. Pin paths are caller-owned; there is no implicit `cwd` lookup.

**Automatic/live GC remains blocked:** these checked pins do *not* certify
that the caller knows all external archives, that in-progress imports are
settled, or that other processes cannot append an asset after the read.
The returned `orphan_candidates` are inspection diagnostics, not a deletion
plan.

### Confirmed offline image maintenance

The `timeline-assets inspect` / `apply` operator commands acquire the same
exclusive profile lifecycle lease as persistent Core, and hold an SQLite
`BEGIN IMMEDIATE` reservation during retention enumeration and application.
They do not initialize/migrate a database. Stop all other writers and offline
maintenance tools. An operator must explicitly attest that the supplied set
of retained external roots is complete; the tool cannot discover unknown
backups. If unsupported or incomplete legacy recovery roots exist, do not apply.

Local canonical history includes all sessions, all branches, hidden/revised
messages and receipts. `--archive PATH SHA256` pins an integrity-checked,
self-contained SessionArchive. `--backup PATH FINGERPRINT` pins a verified
SQLite snapshot (the fingerprint is from `timeline-backup inspect`); it must
still have all referenced binaries in the local asset store. No pin may be
inside the asset store. Missing/corrupt pins or missing required local binaries
fail closed. A self-contained archive need not have an additional local copy.

Inspection emits the exact proposed JPEG, PNG, WebP and GIF objects, byte
count and plan fingerprint. Classification is by recomputing the original
MIME-bound digest, not by guessing from file contents or names. Other formats,
non-image data, oversized or unidentifiable objects, and staging files are not
eligible. `apply` recomputes the complete plan under the same leases and rejects
a changed confirmation. Each image is verified before unlink; partial filesystem
failure is reported and requires reinspection. The canonical DB is not rewritten.
Unix synchronizes each affected shard after unlink; Windows durability and
hostile external filesystem swaps are outside this trusted offline contract.
There is no background deletion and no live Rune delete button. A managed live
collector would still require an authoritative root registry and an admission
lease covering every asset import/commit/export/restore producer.

```text
neuromita timeline-assets inspect --root ABSOLUTE_PROFILE --complete-roots [--archive PATH SHA256]... [--backup PATH FINGERPRINT]... [--report NEW_ABSOLUTE_JSON]
neuromita timeline-assets apply --root ABSOLUTE_PROFILE --complete-roots [same pins] --confirm FINGERPRINT [--report NEW_ABSOLUTE_JSON]
```

Use `--report` to write the exact review/receipt to a new file without replacing
an existing file (also useful for Windows GUI-subsystem executables). If apply
reports a publication error after processing files, inspect again; receipt
publication is not an atomic transaction with unlink.
