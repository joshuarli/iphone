# IMS-1: Interrupted asset recovery

Status: draft, narrowed after commit 76858c8

## Summary

Define one crash and interruption contract for asset syncs. The pending session
now persists the manifest asset ID before upload and the per-device state
directory exists before initialization. The remaining gaps are the pre-rename
staging name, missing installed assets, and a signal policy.

## Motivation

Interruption recovery is a stated product invariant. The reachable windows are:

- the phone commits metadata before audio finishes;
- the host stops while writing `Airlock/Media/<asset>.<ext>`;
- the host stops after the phone commits but before host state settles;
- the host receives SIGINT or SIGTERM while it holds the AFC sync lock.

A probe against the real planner and AFC code showed two current failures.
`hash_unbound_phone_audio` aborts with `AFC error 8` when a committed catalogue
row points at a missing asset, so planning never starts. `--verify` also skips
bound audio entirely and returns no digest that could contradict the cached
binding. The probe tests passed in the disposable copy under `.work/tmp` because they
demonstrated the defective behavior.

## Design

Make the phone catalogue plus the source scan the authority for recovery. Use
host state as a cache and as evidence of intent, never as proof that installed
bytes are usable.

1. Reconcile missing and partial assets. When a catalogue row in scope points
   to a missing or unreadable asset, treat the row as incomplete input to the
   planner. Plan its replacement or removal instead of aborting observation.
   When a digest exists and differs from the source digest, plan a replacement.
2. Make staging paths derivable before the first mutable byte. Prefer names
   derived from the planned sync ID and format, which are already in the
   pending reservation. If the phone requires its opaque asset ID in the final
   staging name, commit the manifest-to-target mapping before writing any asset
   byte.
3. Clean exactly what this tool can own: temporary names, final Airlock names,
   artwork names, and the fixed metadata and signature files. Never remove
   unknown files.
4. Handle SIGINT and SIGTERM by stopping before the next mutable step when
   possible, releasing the sync lock, and preserving the pending record for the
   next run. A kill or power loss need not run cleanup, but the next run must
   converge without manual deletion.
5. Decide whether `library-init.json` has a reader. If none exists, remove the
   write; the state directory is already created atomically before use.
6. Test each window with socket-pair fixtures: before metadata commit, during
   the first audio byte, after rename but before `FileComplete`, after phone
   commit but before host-state commit, during deletion, and after SIGTERM.

## Alternatives considered

- **Keep the current pending record and only improve cleanup.** This is small,
  but it still depends on the opaque asset ID surviving in memory and does not
  define how missing installed assets replan.
- **Replay the signed operation bytes.** This avoids new allocation decisions,
  but replay is unsafe after anchors and catalogue rows move forward. The
  current replanning model is the right boundary.
- **Refuse after any interruption and ask the owner to clear staging.** This is
  simple, but it contradicts the documented recovery invariant and makes a
  large-library sync fragile.

## Open questions

1. Should SIGTERM finish the current file before cancellation, or stop before
   the next AFC frame? Recommended answer: stop before the next mutation and
   rely on the next run.
2. Is `library-init.json` required for future recovery, or is it bookkeeping
   without a consumer? Recommended answer: delete it.
3. Does the state file need a parent-directory fsync to survive power loss, or
   is process-crash recovery the committed boundary? Recommended answer: state
   the boundary explicitly before adding platform-specific fsync code.

## Decision

Awaiting owner decision.
