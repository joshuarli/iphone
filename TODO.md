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

### IMS-2 · P1 · --verify never verifies audio for bound tracks

- **Area:** verification
- **Where:** src/engine.rs:72-73; src/engine.rs:170-176; src/engine.rs:267-280; src/plan.rs:227-253
- **Problem:** The CLI and README promise that --verify rehashes source and phone audio and repairs differences, but hash_unbound_phone_audio skips every track already bound in state. Even if it returned a digest for a bound track, the bound-track branch in plan::build never consults device_digests, so corrupted or replaced phone bytes still produce Keep and a false nothing-to-do result.
- **Recommendation:** Hash every in-scope installed asset under --verify, thread those digests into the bound-track comparison, and plan a replacement when the observed phone digest differs from the source digest; treat unreadable or missing assets according to the recovery contract in IMS-1.
- **Fix with:** reference-parity
- **Effort:** M

### IMS-3 · P2 · Combined audio and artwork requests are completed twice

- **Area:** ATC protocol
- **Where:** src/engine.rs:411-451; src/atc/mod.rs:383-407; rustunes@70345d15:crates/music-protocol/src/protocol/session/tests/dynamic.rs:211; rustunes@70345d15:crates/music-protocol/src/protocol/ancillary.rs:151-160
- **Problem:** For a manifest request whose AssetParts include audio and artwork, apply_with_stream sends FileComplete once after audio and a second time after artwork. The adapted rustunes protocol evidence says an insertion with artwork uses AssetParts 3 and is completed once with the audio path. The duplicate completion can make the native feature fail or leave the session in an unexpected state; the offline fake only requests part 1, so this shape is untested.
- **Recommendation:** Stage all requested parts first, then send the single native completion for the asset with the audio destination; add a socket-pair test with AssetParts 3 that asserts exactly one FileComplete and the artwork write order.
- **Fix with:** reference-parity
- **Effort:** M

### IMS-4 · P2 · Audio and artwork size limits are enforced after metadata mutation

- **Area:** preflight
- **Where:** src/source.rs:19; src/source.rs:230; src/engine.rs:25-26; src/engine.rs:423; src/engine.rs:445-447
- **Problem:** Preflight accepts supported audio up to 512 MiB, while the upload refuses assets over 64 MiB after the metadata session has been staged and committed. Embedded artwork has no preflight output-size check before the 8 MiB AFC write limit. A probe scan accepted a 65 MiB MP3 produced from the licensed fixture, so a reachable file can enter the interrupted recovery path for an error the tool could have rejected before mutation.
- **Recommendation:** Move the same final audio and artwork byte limits into source preflight, reject path-specific oversized inputs before any device mutation, and keep the upload-time checks as defense in depth.
- **Fix with:** isolate-effects
- **Effort:** S

### IMS-5 · P3 · Embedded PNG dimensions can force an unbounded output allocation

- **Area:** untrusted input
- **Where:** src/source.rs:473-491
- **Problem:** png_to_jpeg allocates reader.output_buffer_size() before checking width and height. The png crate's internal 64 MiB limit does not include this caller allocation; a 334-byte probe PNG with 65535x65535 RGBA dimensions reported a 17,179,344,900-byte output buffer. A malicious or corrupted audio file can therefore exhaust memory during scanning.
- **Recommendation:** Bound dimensions and output_buffer_size before allocation using the same artwork budget as the upload path, then decode incrementally or reject inputs whose RGB output exceeds that budget.
- **Fix with:** os-boundaries
- **Effort:** S

### IMS-6 · P3 · A torn source-cache write becomes a fatal sync error

- **Area:** durable state
- **Where:** src/engine.rs:607-620; src/state.rs:91-113
- **Problem:** source-cache.json is written directly with std::fs::write rather than through the atomic replacement used for state.json. A crash can leave partial JSON, and the next sync fails in load_cache even though the cache is derived state that should be rebuildable.
- **Recommendation:** Write the cache atomically with private permissions and fsync policy matching state.json, or treat decode failure as cache loss and rebuild it; cover the torn-write case with a focused test.
- **Fix with:** durable-state
- **Effort:** S

