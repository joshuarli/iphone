Prefix: IMS
Next: 7
### IMS-1 · P1 · Interrupted asset uploads cannot reliably converge on the next sync

- **Area:** transaction recovery
- **Where:** src/engine.rs:170-178; src/engine.rs:211-220; src/engine.rs:267-280; src/engine.rs:347-359; src/engine.rs:422-431; src/engine.rs:456-460; src/engine.rs:572-596
- **Problem:** The documented interruption recovery path is not closed: a committed catalogue row whose audio file is missing makes hash_unbound_phone_audio abort before planning; a crash during upload leaves Airlock/Media/<asset>.<ext>, while cleanup removes only Airlock/Media/<asset>; the manifest asset ID is written only in memory before upload and can be lost with the process; initialization writes library-init.json into a normally nonexistent per-device directory after mutating the phone.
- **Recommendation:** Design one durable recovery contract: preflight or reconcile missing and partial assets instead of aborting, use staging names derivable from the persisted pending target or persist asset IDs before the first upload byte, clean the exact temporary and final staging paths, handle termination as a bounded cancellation window, and either create the state directory before initialization or remove the unused library-init write.
- **Fix with:** durable-state
- **Effort:** L
- **Design:** docs/rfc/IMS-1-interrupted-asset-recovery.md

### PHS-1 · Deferred · Mac → iPhone Photos import qualification

Do not implement until the export stage is reviewed and explicitly authorized.
Open questions: what legitimate local protocol publishes assets into native
Photos; whether it creates computer-synced albums or Camera Roll assets; what
ownership rules protect existing phone photos; and what evidence establishes
Live Photo pairing and interruption recovery. Writing into `DCIM`, editing the
Photos database, or reusing Music's ATC operations is not a qualified import.

### IMS-2 · P1 · --verify never verifies audio for bound tracks

- **Area:** verification
- **Where:** src/engine.rs:72-73; src/engine.rs:170-176; src/engine.rs:267-280; src/plan.rs:227-253
- **Problem:** The CLI and README promise that --verify rehashes source and phone audio and repairs differences, but hash_unbound_phone_audio skips every track already bound in state. Even if it returned a digest for a bound track, the bound-track branch in plan::build never consults device_digests, so corrupted or replaced phone bytes still produce Keep and a false nothing-to-do result.
- **Recommendation:** Hash every in-scope installed asset under --verify, thread those digests into the bound-track comparison, and plan a replacement when the observed phone digest differs from the source digest; treat unreadable or missing assets according to the recovery contract in IMS-1.
- **Fix with:** reference-parity
- **Effort:** M

