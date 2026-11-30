Prefix: IMS
Next: 10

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

### IMS-5 · P1 · Discovery exits when usbmuxd lists no device

- **Area:** Wi-Fi discovery
- **Where:** src/device/mod.rs:55-77
- **Problem:** ConnectedDevice::discover() bails when Usbmuxd::list_devices() is empty even though the phone advertises _apple-mobdev2._tcp and answers lockdown over direct TCP. This is a separate dependency from service lifetime and blocks known-paired phones.
- **Recommendation:** Add a direct endpoint selector that takes a known UDID plus hostname or IP, reads that UDID's stored pair record, authenticates lockdown and verifies the UDID. Add Bonjour matching with authentication-tag filtering and authenticated identity verification.
- **Fix with:** reference-parity
- **Effort:** L

### IMS-6 · P1 · Heartbeat loss and connection stages are invisible

- **Area:** diagnostics
- **Where:** src/device/mod.rs:95-105
- **Problem:** A network service failure is reported only at first use, so a failed TLS handshake, a rejected heartbeat and a closed heartbeat are indistinguishable. Services opened before a lost heartbeat stay in use and fail later with an unrelated error.
- **Recommendation:** Report TCP connected, TLS completed, heartbeat active, service started and first response as separate stages. Mark services invalid when the heartbeat dies and recreate them instead of reusing them.
- **Fix with:** reference-parity
- **Effort:** M

### IMS-7 · P1 · A sustained Wi-Fi photo pull is not qualified

- **Area:** qualification
- **Where:** docs/testing.md:76-103; src/photos/pull.rs:109-180
- **Problem:** A 13-second dry run does not cover the heartbeat lifetime that breaks real pulls. The terminal goal is to download every DCIM asset over Wi-Fi, including MOV videos, into a durable archive without a cable.
- **Recommendation:** Hold one AFC connection for at least 60 seconds, then issue another request on it. Complete a full live pull to a durable destination outside .work/ that includes videos, verify a repeat command after idle, then test lock, sleep, Wi-Fi interruption and reconnect separately.
- **Fix with:** none
- **Effort:** M

### IMS-8 · P2 · CoreDevice control over paired network Lockdown is unproven

- **Area:** CoreDevice
- **Where:** src/coredevice/mod.rs:19-43; src/coredevice/tunnel.rs
- **Problem:** The existing tunnel, RSD and XPC layers are qualified over USB only. Network sessions need the Lockdown client and heartbeat held for the whole tunnel lifetime or the device drops the tunnel in seconds.
- **Recommendation:** Open CoreDeviceProxy through the repaired paired LAN Lockdown, keep its heartbeat alive for the tunnel, and qualify a settings read and screenshot over Wi-Fi.
- **Fix with:** reference-parity
- **Effort:** M

### IMS-9 · P3 · iOS 27 device-initiated wireless host pairing is unsupported

- **Area:** pairing
- **Where:** src/device/pairing.rs; src/device/usbmuxd.rs
- **Problem:** No path pairs an iPhone without a cable. The fallback depends on an existing classic pairing record and on the broken USB port for first setup.
- **Recommendation:** Adapt idevice's remote_pairing responder and pair-host example with persistent host identity and pairing records, verify the peer signature, and expose a device-initiated pairing flow. Treat this as a separate tunnel path and qualify AFC through com.apple.afc.shim.remote on the handset.
- **Fix with:** reference-parity
- **Effort:** L

### IMS-3 · P4 · Deferred Mac → iPhone Photos push qualification

- **Area:** photos direction
- **Where:** src/photos/; README.md; docs/architecture.md
- **Problem:** The local AFC path only proves read access. No qualified protocol publishes assets into native Photos, and Music's ATC operations must not be reused for photos.
- **Recommendation:** After the owner reviews `sync photos pull`, establish what local protocol publishes assets, whether it creates computer-synced albums or Camera Roll assets, what ownership rules protect existing phone photos, and what proves Live Photo pairing and interruption recovery. Do not write into `DCIM`, edit the Photos database, or reuse Music's ATC operations without that qualification.
- **Fix with:** reference-parity
- **Effort:** L

