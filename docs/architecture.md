# Architecture

One binary crate with private modules: `device` (usbmuxd, pairing, lockdown,
AFC, sync lock), `atc` (framing, signing, templates, metadata), `catalogue`,
`source`, `plan`, `state` and `engine` (CLI and transaction). Synchronous
`std::io` and Unix sockets are used throughout.

## Observation

The catalogue is a bounded, private copy of `MediaLibrary.sqlitedb` with its
WAL and SHM, read only through SQLite. The Media anchor, database PID and
primary container PID come from that copy; the library identity comes from
`iTunesPrefs`. Rows with sync ID zero are skipped. A row whose location is not
a local `iTunes_Control/Music/Fnnn` path is in scope even when the phone flags
its asset non-purgeable. Placeholder rows and non-local locations are left
untouched. A placeholder with a local Music asset is ambiguous and stops the
sync. Incomplete rows with no location stay in scope so a later run
can repair or delete them.

## Photos export

`sync photos export` is the opposite direction: the phone is read-only and the
Mac destination is an archive, not an authoritative source. Enumeration walks
the AFC `DCIM` tree recursively and reports each file as a resource identified
by its source-relative path plus size, mtime and birthtime. No logical Photos
asset ID, album, caption, favorite, edit history or rendered effect is claimed.
Live Photo and RAW/JPEG companions are exported as separate resources; a known
pairing is never inferred from matching basenames.

The exporter has no ATC session, staging write, delete or database access. Its
read-only source trait exposes only enumeration, stat and streaming reads, so
tests cannot issue mutations. Exports stream in bounded chunks to a uniquely
owned temporary file in the destination directory, hash the received bytes on
the host, check authoritative source size and identity before and after the
read, and publish by rename only when complete. State is keyed by UDID and
canonical destination root and is committed after publication; a published
file whose state write was lost is adopted by hash on the next run. Existing
unrelated or locally edited files are preserved and reported as conflicts.

## Planning

The source tree is preflighted before any mutation. Whole-file SHA-256 digests,
plus inode, size and nanosecond mtime/ctime, drive a stat cache; `--verify`
bypasses the fast path. Matching is byte-based, never title-based. A renamed
file is adopted from a cached digest when exactly one source file has that
digest; duplicate content is handled as distinct occurrences. The plan covers
adds, changed-file replacements, full metadata projection repairs and removals,
and is computed before the first mutation.

An unchanged source digest does not excuse tag drift: the planner sends a full
`update_track` item for text metadata, but a change in size or duration forces
a single-file replacement so audio facts stay truthful. Playback counters and
incidental database housekeeping are never compared.

## Transaction

Each bounded batch reserves a pending session in an atomically replaced state
file before mutating the phone. A batch holds at most 400 operation slots; one
slot is reserved for `update_db_info`, a replacement costs two slots, and
additions and repairs precede removals across batches. The loop re-observes and
replans after each batch and stops when no mutations remain; a plan that does
not shrink fails instead of replaying signed bytes.

Within a batch, ATC performs the Ping/Pong and capability handshake, checks the
Media anchor against the observation, derives the signer from the Grappa reply,
stages the metadata and `.cig` through AFC, announces completion, serves asset
requests and waits for `SyncFinished`. The phone gets an owning ATC worker
thread: it answers Pings while AFC uploads occupy the caller, with bounded
command and reply channels and a bounded ancillary-frame queue. Deletes are
signed `delete_track` operations, never file unlinks or database replacement.

Success is recorded only after a fresh catalogue read and installed-asset size
check confirm the batch; the read is retried three times. Metadata may commit
before audio finishes, so the next ordinary run reconciles installed targets,
missing targets and locationless rows from the pending session. Only this tool's
known staging files are cleaned up. A per-UDID `flock` and the narrow AFC
`com.apple.itunes.lock_sync` sequence serialize this tool; they do not exclude
Finder or another host.

New libraries are initialized inside the real sync once their preconditions
hold. Dry runs never initialize. An unreadable or damaged catalogue is an
error, not proof of an empty phone. An anchor mismatch causes observation and
replanning, never an automatic global `Reset`.
