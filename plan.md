You are implementing a new Rust project named `imusic-sync`. Build the working tool, not just a proposal. Extract the necessary native iPhone Music synchronization mechanisms from `fbiba/rustunes` and the necessary device transport from `jkcoxson/idevice`, then replace their broad application/runtime surfaces with a small implementation suited to this task.

## 1. Product contract

One folder on my Mac is authoritative. Recursively mirror its music into the iPhone’s built-in Music app. Add new albums, replace changed files, and remove local synced tracks absent from the folder. Repeating an unchanged sync must upload zero audio bytes and perform zero Music-library mutations. Never copy music or phone-side edits back into my source folder.

Optimize for a small, understandable program and fast repeat runs. This is a personal tool for one Mac and one phone at a time. Use USB initially. Reuse the Mac’s existing trust/pairing relationship. No iTunes/Finder automation, device backup, jailbreak, companion iOS app, cloud service, subscription, or background daemon.

The source files are already prepared. Preserve their bytes. No audio decoding, transcoding, normalization, tag rewriting, playback, or equivalence matching across encodings. A retagged file may be retransferred individually; avoiding that transfer is not worth importing a sophisticated audio-identity subsystem.

No playlist authoring or play-count/rating synchronization. Replacing a changed track need not preserve its playback statistics or playlist memberships. Leave nonmusic content untouched.

The destination scope is **all supported host-synced local music**, including tracks previously transferred by another tool. Do not inherit rustunes’ default policy of pruning only tracks its journal owns. Account/cloud/subscription/purchase items that the local protocol cannot safely manage are outside this scope: identify them, explain the boundary, and stop on an incompatible library mode or ambiguous classification. Never claim to mirror the entire Apple account library.

## 2. Inspect and pin the reference implementations

Start from these inspected references, verify them, and record the source revisions used:

- [fbiba/rustunes](https://github.com/fbiba/rustunes), commit `70345d15f4727179c43d4e5a17d633825ccbd4dd`.
- [jkcoxson/idevice](https://github.com/jkcoxson/idevice), released `v0.1.68`, tag commit `d32c8189c51c2789496b0768039419c3705498c3`, matching rustunes’ dependency version. Check its released package against `Cargo.lock` when necessary.

Do not substitute idevice main just because its package still says 0.1.68: the inspected main already changes the service trait. Review relevant newer fixes deliberately; do not expand scope merely to follow main.

Read rustunes’ protocol, transport, catalogue, receiver, format, batching, and initialization documentation. Its current `crates/music-protocol` split is useful source material, but that crate still unconditionally depends on Tokio, Symphonia, and image-processing dependencies. Depending on it wholesale will not satisfy this project.

Likewise, idevice’s `default-features = false` does **not** remove Tokio. The narrow reference feature set is approximately `usbmuxd`, `afc`, and one TLS backend such as `ring`; Tokio remains unconditional. Extract/adapt the small required implementation instead of hiding the full dependency behind an adapter.

Preserve both projects’ MIT notices, mark adapted code, and keep a short `UPSTREAM.md` with revision, source path, purpose, and substantive adaptation. Use permissively licensed code already present in these projects; do not pull code from an unlicensed predecessor.

## 3. Architecture and dependency discipline

Prefer one binary crate with private modules such as `device`, `atc`, `catalogue`, `source`, `plan`, and `state`. A second local crate is justified only by a concrete boundary that simplifies this implementation. Do not build a general iOS SDK, generic synchronization framework, plugin architecture, or miniature replacement async runtime.

Use synchronous `std::io` and Unix sockets by default. Keep one owner per protocol connection. Use a small bounded worker/poll arrangement where ATC messages must be serviced during AFC uploads. A blocking design must still answer pings and receive completion while transfers proceed; do not mechanically remove `.await` or hold a TLS mutex during an indefinite read. If an existing small smol-based stack produces a demonstrably simpler implementation, document that choice. Tokio and Tokio adapters must remain absent.

Hard exclusions from the shipped dependency graph: `tokio`, `tokio-util`, `tokio-rustls`, all `symphonia-*`, FFmpeg/libav dependencies or subprocesses, playback engines, bundled broad image-codec stacks, Wi-Fi discovery, HTTP servers, telemetry, and backup/restore services. Avoid those dependencies in the project’s test graph too; upstream reference tools can be built separately.

Keep small proven libraries where they avoid substantial handwritten parsing. Plists, a focused tag reader, SQLite access, hashing, TLS, and the cryptographic primitives needed by ATC each have a real job. Explain dependencies by function and measure their transitive cost. Do not write new TLS, cryptography, SQLite, ID3, or MP4 implementations merely to reduce a crate count.

Prefer the system SQLite library on macOS if it meets the required query/hooks/limits behavior. Validate that choice rather than blindly removing `bundled`. For artwork conversion, consider a small macOS ImageIO wrapper instead of carrying rustunes’ image stack. Keep any unsafe FFI narrowly contained. Do not turn these choices into separate framework projects.

## 4. Exact device surface

Extract only the reachable operations needed for this workflow:

| Layer | Required behavior |
| --- | --- |
| usbmuxd | Connect to Apple’s existing Unix socket, normally `/var/run/usbmuxd`; `ListDevices`, `ReadPairRecord`, and `Connect`. |
| Pair record | Parse the existing host/device identity and certificate/key material needed for an authenticated session. |
| Lockdown | Read the required device/library/capability values, start/stop the paired session, start AFC and ATC, and honor their TLS requirements. |
| AFC | Correct framing/status/sequence handling; the necessary directory, stat, open/read/write/close, rename, and staging-cleanup operations; narrowly scoped lock/unlock if coordination requires it. |
| ATC | The native Music handshake, signing, metadata deltas, asset exchange, completion, and interruption handling extracted from rustunes. |

In idevice, start with `idevice/src/usbmuxd/{mod,raw_packet}.rs`, the minimal response types, `pairing_file.rs`, `services/lockdown.rs`, core stream/TLS code, and the selected parts of `services/afc/`.

Do not import usbmuxd’s server/listener APIs, a full AFC filesystem abstraction, fresh-pairing certificate generation, syslog relay, mDNS, Wi-Fi heartbeat, remote pairing, RSD, XPC, DVT, tunnels, application installation, screenshots, house arrest, or mobilebackup2. Do not install a second usbmuxd daemon or raw USB driver.

If pairing is absent, give the standard connect/unlock/Trust instruction. Do not require a preliminary music sync or backup. Validate actual macOS access early; Linux compilation does not prove Mac pairing works.

Use an established TLS implementation with client authentication from the pair record. Inspect idevice’s permissive verifier before adapting it: preserve pairing-based peer identity and real handshake-signature checks where supported; do not introduce a generic accept-any-certificate helper. Keep pairing secrets out of logs.

Bound message lengths before allocation, validate AFC header relationships and sequence numbers, handle partial reads/writes and deadlines, and discard a connection whose framing became uncertain.

## 5. Keep the native Music transaction

File copying alone does not populate the native library. Extract the small required parts of `crates/music-protocol/src/protocol/{framing,session,signing,templates,alac,mpeg,batch,transfer}.rs`, relevant session helpers, and `catalogue/{sqlite,prefs,mutation}.rs`. Trace each extracted path to the operations this tool actually performs.

Preserve the demonstrated sequence and byte-level behavior:

1. Read a coherent device catalogue and the necessary library identity/preferences; inspect whether Music sync is allowed.
2. Connect to `com.apple.atc`, process startup messages, request the Media session, and check its returned anchor against the observation used to plan.
3. Derive the supported Grappa signer from that session. Serialize the exact operation bytes, retaining required `update_db_info`/library identities and selected track operations.
4. Stage the operation and its `.cig` signature through AFC, then finish the metadata phase as a **Delta**.
5. Honor asset requests; stage/rename audio and artwork according to the protocol, send the required `FileComplete` messages, service ancillary traffic, and wait for completion.
6. Observe the resulting catalogue and installed assets before recording successful convergence.

Deletes must use signed `delete_track` operations. Never implement pruning as unlinking permanent music files or replacing the phone’s SQLite database. Account for delayed physical deletion after a catalogue row disappears.

Use `MediaLibrary.sqlitedb` with its WAL as the current catalogue, not `iTunesCDB` as a complete current inventory. Capture bounded stable copies and query them locally. Distinguish SQLite row IDs from wire synchronization IDs. Use companion files only for facts that genuinely require them.

For a genuinely new library, adapt the necessary initialization from rustunes’ `engine/execution/init.rs` and `catalogue::mutation::first_session`. Establish stable IDs once. An unreadable/damaged catalogue is not proof of an empty phone.

An anchor mismatch means observe and replan. Never fall back automatically to a global `Reset`. The signer implements a particular recovered host profile, not a universally established Apple algorithm: preserve its fixtures and report unsupported responses honestly.

## 6. Source files, metadata, and artwork

Inventory actual formats early when a source folder is available. Start with MP3 and unprotected M4A AAC/ALAC; retain FLAC/WAV/AIFF pass-through when present and supported by the target’s advertised capabilities and the verified protocol. Read the relevant `AudioCodecs` capability. Do not silently restrict the user’s existing library to whatever format was easiest to implement.

Preflight the entire source selection before device mutation. Unsupported/protected audio, unreadable music files, malformed required metadata, or an incomplete traversal must produce actionable errors. Do not silently skip an album and then prune its previous phone copy. Ignore unrelated nonaudio files deterministically. Do not follow symlinks out of the source root.

Read the tags and header/container facts needed to construct Music records: title, artist, album, album artist, compilation, track/disc order, provided sort fields, duration, codec, sample rate/channels, and appropriate bit depth. Carry additional existing tags when cheap. Preserve the library’s values; do not build a tag-cleaning product.

A focused parser such as the already-used Lofty may be appropriate; measure before replacing it. Existing source metadata still needs projection into ATC records.

Symphonia’s current use is the MP3-tail gapless heuristic in `media/mpeg/gapless.rs`. Remove that decoding path. Keep trustworthy `iTunSMPB`/LAME/header-derived timing. Where gapless trim is unknown, use a qualified coded-duration path and omit unsupported gapless fields; `protocol/mpeg.rs` already distinguishes `Timing::Coded` and optional `AvFormat.gapless`. Do not fabricate zero padding or promise exact Apple-equivalent gapless analysis. Verify fallback playback on hardware.

Keep embedded album artwork. Pass usable JPEG through; perform required conversion through a narrowly scoped implementation. Preserve the protocol’s artwork asset/checksum/grouping rules, which are separate from file hashes. Cache derived cover bytes so unchanged art is not reconverted or resent. Do not import full artwork rendition verification machinery.

Stream files with bounded buffers. Investigate rustunes’ 64 MiB transfer cap as an implementation limit, not an established universal device limit. Keep actual protocol-frame/batch limits, and qualify larger audio files rather than inheriting arbitrary whole-file assumptions.

## 7. A simple authoritative diff

Use a whole-file cryptographic digest plus a persisted source-to-device mapping. Scope it to the stable phone UDID, actual library identity, and source root. An ephemeral usbmuxd device number is not identity.

Store only useful facts: relative path, strong file-stat key, digest, metadata/cover projection, device synchronization ID and installed path, and pending transaction state. Reuse cached hashes/tags when inode, size, nanosecond modification/change times and other relevant identity agree. Provide an explicit full-verification path for content checking beyond that fast-path assumption.

Plan inserts, changed-file replacements, and removals across the entire supported local music scope. Matching is byte-based, not title/artist guessing. Preserve IDs for unchanged tracks. Recognize unambiguous renames by digest if straightforward. Handle duplicate content with explicit deterministic occurrence semantics; never accidentally collapse two source entries through a hash-map key.

First-run reconciliation may compare existing phone bytes once to retain exact matches. Losing the local cache must not silently wipe the phone or create duplicates: reconstruct from a fresh catalogue and content comparison, or report the unresolved case. No bidirectional import command is needed.

Plan the whole diff before mutation. Prefer adding and validating replacements before removing the superseded content where the protocol and free space permit. Never clear the library up front to make incremental sync easier. A deliberately empty source requires `--allow-empty`; a missing/unreadable root always fails.

If phone rows/files have disappeared since the last run, restore the desired source content. Read-only device observation is required even though the synchronization direction is one-way.

Compare relevant catalogue metadata with the authoritative source projection too. An unchanged source digest does not excuse device-only tag drift: restore the projection through a supported metadata delta or single-file replacement. Do not compare unrelated playback counters or incidental database housekeeping as if they were desired source metadata.

## 8. Minimal durable recovery

Use one compact transactional state store or atomically replaced manifest with a pending-session record. Do not transplant rustunes’ evidence framework, historical journal migrations, saved-plan system, or 45-table verification machinery.

Keep the minimum that prevents duplicate or destructive retries: reserve IDs/paths and persist the operation, target list, source identities, and session information before the first mutation; mark the attempt started durably; record completion only after observing it. Retain required pending data until settled, then compact it.

Metadata may commit before audio finishes. The next ordinary `sync` must reconcile installed targets, missing targets, and locationless/incomplete rows from an interrupted attempt. Do not blindly replay the old signed request after a timeout or disconnect. Resolve only this tool’s known pending objects; do not remove unknown staging files.

Hold a local per-UDID process lock. This is not proof that Finder or another host is excluded. Inspect the narrow AFC `com.apple.itunes.lock_sync` and sync-notification sequence documented in upstream transport section 7.9; qualify it on macOS and retain only the operations needed, with bounded acquisition/cleanup. Do not import a general notification subsystem or claim untested Finder exclusion. Keep freshness checks and stop/replan on unexpected concurrent changes. Do not kill Apple’s services.

Recheck source identity around transfer and detect a file changing while read. Preserve bounded progress/deadlines during long uploads. Recovery must converge when conditions recover; do not label a permanently blocking journal as successful crash safety.

No full-device backup, media backup, or backup-service call belongs in this path.

## 9. Keep the CLI small

Implement this shape, with recursive source traversal by default:

```sh
imusic-sync devices
imusic-sync sync "$HOME/Music" --device <UDID> --dry-run
imusic-sync sync "$HOME/Music" --device <UDID>
imusic-sync sync "$HOME/Music" --device <UDID> --verify
```

Allow selection of the single attached/bound phone without `--device`; refuse ambiguous targets and unexpected identity changes. Put persistent state in the standard macOS application-support location with private permissions.

`sync` explicitly means authoritative mirroring and performs planned removals without repeated interactive confirmation. Print the counts/bytes being added, replaced, removed, and left unchanged. `--dry-run` must perform no Music catalogue, media, staging, or ownership mutations; ordinary read-only discovery and paired service/session setup are allowed. `--verify` forces content checking and repairs through the same planner; it is not the normal no-op path. Add `--allow-empty` for intentional clearing.

Initialization and recovery should occur inside the normal workflow when their preconditions are established. Avoid config wizards, a mandatory sequence of init/pull/plan/apply/resume commands, a TUI, and options unrelated to this contract. Use meaningful exit codes; never report a complete mirror after skipped required files.

## 10. Performance requirements

Make the following observable with counters and representative measurements:

- Unchanged warm run: zero audio uploads, zero artwork uploads, zero catalogue mutation operations, no full-library audio readback, and no full source rehash. Fresh catalogue reads are allowed. No ATC mutation session merely to find out nothing changed.
- Add one album: upload only its files/required covers; do not touch unrelated tracks.
- Delete one album: issue only the required native deletions; do not retransfer the rest.
- Change one file: replace only that file and its dependent metadata/artwork.
- Memory: bounded transfer buffers and compact inventory/state, not proportional to audio-library byte size.
- Batch metadata operations within the known verified envelope. Do not create a session per song unnecessarily or copy a tested batch bound as an immutable protocol law.

Avoid AFC `GetFileHash`/`GetFileHashWithRange`; upstream reports device resource leaks. When content verification is necessary, stream and hash host-side. Verify newly written content proportionately and keep exhaustive auditing explicit.

Report warm/cold scan time, sync time, bytes sent/read, sessions, peak RSS, stripped release size, and direct/transitive production dependencies. Establish a baseline and fix concrete bottlenecks. Crate count alone is not a performance result.

## 11. Implement and validate in useful increments

First prove read-only macOS discovery, pair-record reuse, paired services, capabilities, and catalogue access. Then implement one tagged album insertion with correct artwork/order/playback, and immediately prove its second run is a no-op. Add batching, whole-scope pruning, changed-file replacement, and interruption recovery next. Finish by removing unused extracted code and measuring the final dependency graph.

Use focused protocol fixtures, parser tests, and fault injection rather than a sprawling generic test framework. Cover:

- Exact signing/serialization vectors and separate Lockdown versus ATC framing.
- Partial reads/writes, bounded/malformed lengths, timeouts, disconnects, and ATC responsiveness during a stalled upload.
- Empty/missing/incomplete source scans, unsupported inputs, file mutation, duplicate files, and stable rename behavior.
- Repeated no-op, one-album add/remove, one-file replacement, and stale device state.
- Interruptions before metadata commit, during an upload, after phone commit but before host-state commit, and during deletion; rerun to convergence without duplicates.
- Existing local-library takeover, genuinely empty-library initialization, incomplete rows, and unchanged out-of-scope content.

Use synthetic/licensed audio fixtures. Keep destructive tests on the designated test target and within the stated music scope. On real hardware verify stock Music visibility, album grouping, track/disc order, artwork, playback, and a larger-than-64-MiB compatible file where available. Record Mac architecture/macOS, phone/iOS, formats, and observed results.

If a Mac or phone is unavailable, finish the implementation and offline checks, provide the exact small hardware-validation procedure, and mark hardware status unverified. Do not invent a successful sync or equate Linux mocks with macOS qualification.

## 12. Finish criteria

Deliver the source, locked dependencies, license/provenance notes, concise usage README, and validation/performance results. Commit coherent working increments. Explain any unsupported formats, gapless limitations, and device-version boundaries precisely.

The result must be a small usable `imusic-sync` executable whose ordinary operation is: inspect the authoritative folder and selected phone, transfer only the necessary changes, update the native Music library correctly, and safely do nothing on the next unchanged run.

Proceed autonomously on routine implementation choices. Do not stop after researching, scaffolding, or extracting files. Do not broaden the product to justify carrying dependencies. If an actual access or hardware blocker remains, finish all independent work and leave a concrete, reproducible handoff.