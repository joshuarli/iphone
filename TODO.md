Prefix: IMS
Next: 4

### IMS-1 · P1 · Interrupted asset uploads cannot reliably converge on the next sync

- **Area:** transaction recovery
- **Where:** src/engine.rs:179; src/engine.rs:237; src/engine.rs:281; src/engine.rs:355-374; src/engine.rs:613
- **Problem:** A committed catalogue row whose audio file is missing still makes hash_unbound_phone_audio abort before planning. cleanup_own_staging removes the final and artwork Airlock paths but not the pre-rename Airlock/Media/<asset>.<ext> name. Music has no signal policy, and initialization still writes library-init.json.
- **Recommendation:** Reconcile missing and partial assets into the planner instead of aborting observation. Clean the exact pre-rename staging name as well as the final and artwork names. Define a bounded SIGINT/SIGTERM policy that releases the sync lock and keeps the pending record. Decide whether library-init.json has a reader; if not, remove it.
- **Fix with:** durable-state
- **Effort:** L
- **Design:** docs/rfc/IMS-1-interrupted-asset-recovery.md

### IMS-2 · P1 · --verify never verifies audio for bound tracks

- **Area:** verification
- **Where:** src/cli/command.rs:269; src/engine.rs:178-184; src/engine.rs:281; src/plan.rs:163-178; src/plan.rs:287
- **Problem:** The CLI and README promise that --verify rehashes source and phone audio and repairs differences, but hash_unbound_phone_audio skips every track already bound in state. Even if it returned a digest for a bound track, the bound-track branch in plan::build never consults device_digests, so corrupted or replaced phone bytes still produce Keep and a false nothing-to-do result.
- **Recommendation:** Hash every in-scope installed asset under --verify, thread those digests into the bound-track comparison, and plan a replacement when the observed phone digest differs from the source digest; treat unreadable or missing assets according to IMS-1.
- **Fix with:** reference-parity
- **Effort:** M

### IMS-3 · P4 · Deferred Mac → iPhone Photos push qualification

- **Area:** photos direction
- **Where:** src/photos/; README.md; docs/architecture.md
- **Problem:** The local AFC path only proves read access. No qualified protocol publishes assets into native Photos, and Music's ATC operations must not be reused for photos.
- **Recommendation:** After the owner reviews `sync photos pull`, establish what local protocol publishes assets, whether it creates computer-synced albums or Camera Roll assets, what ownership rules protect existing phone photos, and what proves Live Photo pairing and interruption recovery. Do not write into `DCIM`, edit the Photos database, or reuse Music's ATC operations without that qualification.
- **Fix with:** reference-parity
- **Effort:** L
