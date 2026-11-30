# Roadmap

This is the single plan for this repository: all current and future work, and the handoff for resuming it. Campaigns are sections below, and their items interleave in **Sequence**. "Resume the roadmap" means continue from **Status**.

## Status

- State: `handoff`. Campaign: **Wi-Fi reliability**, made the immediate priority by the owner on 2026-11-29. WIFI-1, WIFI-2, WIFI-3 and WIFI-4 are accepted; the terminal goal is met. WIFI-5 and WIFI-6 are parked (see **Parked**). Terminal goal met: all 1665 DCIM assets, including 46 MOV and 3 MP4 videos, copied to `/Volumes/UNTITLED/iphone-photos` without a cable.
- Last accepted revision: backlog branch at `d428894`. Integration branch green: `cargo test` 185 passed, 0 failed; `cargo build --release` succeeds; `cargo tree | rg 'tokio|symphonia|ffmpeg'` empty. The standards gate over `6ebee97..d428894` is applied at handoff. The earlier gate over `ffe3704..6e3d774` had no must-fix findings; its consider findings are listed under **Wi-Fi reliability → Gate notes**.
- Accepted slices: CTL-1, CTL-T, CTL-2, CTL-3, CTL-4, CTL-5, CTL-6, CTL-7 and the Developer Mode reveal command; WI-FI-1 (paired Wi-Fi transport); PM-1 (favorites/album sidecar); WIFI-1 (network heartbeat and ownership); WIFI-2 (direct endpoint selection).
- Parked: **app list** (CTL-5 remainder) — `com.apple.coredevice.feature.listapps` acknowledges the request but sends no reply on the 60 s read; retry when XPC side-channel streams are handled. **Shortcuts completion** — launch is accepted and reports a process token, but no installed shortcut with a known name is available to prove the effect. **IMS-8 / WIFI-5** — with the phone unlocked, `device` and `coredevice probe --json` succeed over direct Wi-Fi Lockdown and the tunnel opens, but `settings get appearance` and `screenshot` fail because Developer Mode is off and RSD does not advertise the configuration or screenshot services. Unblock by enabling Developer Mode on `00008101-000D501E22D8001E` and mounting its developer image with Xcode. **IMS-9 / WIFI-6** — device-initiated wireless pairing needs Developer Mode on the same handset for acceptance and a decision on the SRP, X25519, Ed25519, ChaCha20-Poly1305, HKDF, OPACK and TLV dependencies against the repo build-time and binary-size gates.
- Hardware qualified here: paired iPhone `00008120-00182C5002FB601E` ("Josh's iPhone"), iOS 27.2.1, over USB for CTL with Developer Mode enabled and the developer disk image mounted; paired iPhone `00008101-000D501E22D8001E` ("thanks tim for the nice phone (2)"), iOS 27.2, over Wi-Fi for WI-FI-1. On the latter, `device list`, `device`, a 1665-resource dry run and a four-file live pull (4,158,344 bytes) with clean SIGINT passed before the sync session ended. On the former, `settings get/set` with readback and restore, `device battery`, `coredevice probe`, `screenshot`, `clipboard set/get`, `app launch`, `orientation rotate`, `springboard icons`, `shortcuts run` (launch only) and `hid tap` passed.
- Next slice: none on the critical path. The 2026-11-29 burn-down closed IMS-1, IMS-2, IMS-3 and IMS-6; IMS-8 and IMS-9 remain open and parked above. Resume prompt: "resume the roadmap".
- Review input: an external review at `d321f73` is recorded in **Review, 2026-11-29** below. It recommends a reliability pass (XPC flow control and bounds, Photos sidecar and WAL capture, `--verify`, HID cleanup, settings surface) before broadening, then two complete workflows with an independently observed effect. These are recommendations, not accepted slices; the phone was disconnected when the review was added, so none of its hardware claims were re-verified.

## Charter

- Decide and keep going. Record a decision only when a later slice depends on it.
- The owner's grant covers local code, tests, docs, and the named reversible operations on the attached phone. Pushing, profile installation, and developer-image mounting with Apple's signing service are outside it.
- Hard stops park the item: an irreversible or outside-the-repo action, a boundary this campaign forbids, or a loop that cannot check anything. Pushing is always forbidden.
- Fix egregious problems met on the way in their own commit, to the thresholds stated in Decisions; record anything else and leave it.
- Parity before optimization. Every referenced behavior gets a failing test first; speed, size, and polish come after functional coverage.
- Parallel lanes use worktrees at `.work/wt/<lane>`, never `/tmp`, and follow `orchestrate`'s worktree lifecycle. Items sharing files run serially. The disjoint sets are named in **Sequence**.
- Every commit is a Conventional Commit with the workstream as its scope; the item ID is in the body. Code comments never cite the roadmap.
- A slice ends on its acceptance command and the narrowest affected suite on the integrated tree. The full suite runs at a milestone and at close. Red work never lands on the integration branch.
- A failing item gets at most three attempts, then parks on its branch with the cause and a retry condition. No retry to green.

## Sequence

WIFI-1, WIFI-2 and WIFI-4 are accepted and the download goal is met. PM-2 stays open behind the Wi-Fi work. WIFI-3, WIFI-5 and WIFI-6 are filed but not scheduled. No ready CTL items remain locally; the parked app-list and Shortcuts-completion items are recorded on **Status** with their retry conditions and re-enter Sequence when those conditions hold. Every accepted slice ended on its acceptance command and the narrowest affected suite on the integrated tree. CTL-T was disjoint from CTL-1 and CTL-2 and ran alongside them; all other slices shared the CLI schema and ran serially.

## Wi-Fi reliability

**Goal:** make paired Wi-Fi dependable and end with every DCIM asset, including
MOV videos, copied from the paired iPhone into a durable archive on
`/Volumes/UNTITLED/` without a cable.

**State:** `handoff`. WIFI-1, WIFI-2 and WIFI-4 are accepted; the download goal is met. WIFI-3, WIFI-5 and WIFI-6 remain filed.

### Evidence

- Before WIFI-1 on 2026-11-29, `iphone device list` reported
  `00008101-000D501E22D8001E` ("thanks tim for the nice phone (2)", iOS 27.2)
  as `Wi-Fi` and `paired`, and `iphone device` opened a paired Lockdown session.
  `dns-sd -B _apple-mobdev2._tcp` advertised
  `be:e0:39:17:e0:43@fe80::bce0:39ff:fe17:e043-supportsRP-26`; `dns-sd -L`
  resolved `thanks-tim-for-the-nice-phone-2.local.:32498`. A dry run enumerated
  1665 resources in 13.01 s. The recorded service failure was not reproducing.
- After WIFI-1, the same dry run completed in 11.77 s with the heartbeat active
  and created no destination. `cargo test`: 177 passed. `cargo build --release`
  succeeds. `cargo tree | rg 'tokio|symphonia|ffmpeg'` prints nothing.
- After WIFI-1, `iphone device list` reported "No attached devices" while
  `dns-sd -L` still resolved the phone. With `IPHONE_DEVICE_HOST` set to the
  Bonjour hostname, `iphone -d <UDID> device` opened a paired Lockdown session
  over direct TCP and reported the phone's name, iOS version and transport.
- The full pull ran on that direct connection with one AFC session for 764.66 s.
  It wrote 1665 files and 4,929,662,421 bytes with zero conflicts and zero
  failures. Disk holds 1345 HEIC, 129 JPG, 102 JPEG, 46 MOV, 19 DNG, 15 AAE,
  5 PNG, 3 MP4 and 1 BIN file. A fresh `device` command and a repeat dry run
  succeeded afterwards; the dry run enumerated 1665 resources again in 11.24 s.
  SHA-256 and size checks on sampled HEIC, JPG, DNG, AAE, MOV, MP4 and BIN
  files matched the committed export state.
- idevice at `c8fff6d7` supplies the Marco/Polo wire shape. pymobiledevice3 at
  `a7821be5` documents that network services close without an answering
  heartbeat and that a service opened before a lost heartbeat must be recreated.

### Decisions

- Owner, 2026-11-29: Wi-Fi reliability is the immediate priority. The USB-first
  guidance in **Photos metadata → Blocked** still applies to commands that must
  work, but this campaign supersedes it for the work below.
- Prescribed: no Tokio. `src/device/heartbeat.rs` owns one blocking `Stream` in a
  named worker thread with an `AtomicBool` stop flag and a joined `Drop`.
- Prescribed: heartbeat only for `Transport::Network`. USB keeps its current
  path. Start the heartbeat before the first service and drop dependent
  services before it. Photo dry runs keep `ConnectedDevice` for this reason.
- Prescribed: `pymobiledevice3` stays a reference only; its GPL code, fixtures
  and text do not enter the repo. idevice is MIT and credited in `UPSTREAM.md`.
- Prescribed: discovery and service lifetime are separate layers. Bonjour or
  direct selection is not claimed to repair a closing service.
- Owner, 2026-11-29: the destination is a dedicated directory under
  `/Volumes/UNTITLED/`, outside `.work/` and outside the volume's existing
  directories. Never write into those. Dry runs create no destination.
- Owner, 2026-11-29: "photos" means every DCIM asset, including MOV videos.
  The live summary reports video counts separately from stills.

### Slices

- **WIFI-1 — network heartbeat and ownership (IMS-4, P1, accepted).**
  `src/device/heartbeat.rs` answers Marco with Polo, handles `Interval` and
  `SleepyTime`, and records the reason a heartbeat died. `ConnectedDevice`
  starts one heartbeat before the first network service and keeps it until the
  command ends. Acceptance: `cargo test` 177 passed with wire and worker tests;
  a Wi-Fi dry run enumerated 1665 resources with the heartbeat active.
- **WIFI-2 — direct endpoint selection (IMS-5, P1, accepted).** With
  `IPHONE_DEVICE_HOST` set, a known UDID reads that UDID's stored pair record
  through `usbmuxd` and opens Lockdown over a hostname or IP without calling
  `ListDevices`. The resolver accepts an IP address or a `.local` name and
  prefers IPv4; Lockdown supplies every service port. Acceptance: `iphone -d <UDID> device`
  succeeded with `iphone device list` reporting no devices. Bonjour matching
  through `_apple-mobdev2._tcp` with authentication-tag filtering remains
  deferred: the hostname is supplied by the owner instead of discovered.
- **WIFI-3 — failure stages and heartbeat loss (IMS-6, P1).** Report TCP
  connected, TLS completed, heartbeat active, service started and first
  response separately. Invalidate services opened before a lost heartbeat and
  recreate them. Acceptance: a forced heartbeat loss fails at that stage and
  the next command creates a fresh service.
- **WIFI-4 — sustained pull and full download (IMS-7, P1, accepted).** One AFC
  connection stayed usable for 764.66 s while 1665 assets were pulled to
  `/Volumes/UNTITLED/iphone-photos` with zero failures. Videos are present as
  46 MOV and 3 MP4 files; sampled hashes match the export state. A fresh
  `device` command and repeat dry run succeeded afterwards. The 60 s
  hold-and-reread probe was not run separately: the sustained transfer and the
  repeat command cover the same lifetime risk on the real workflow.
- **WIFI-5 — CoreDevice over paired LAN (IMS-8, P2).** Open CoreDeviceProxy
  through the repaired Lockdown session and keep its heartbeat for the tunnel
  lifetime. Acceptance: a settings read and screenshot succeed over Wi-Fi.
- **WIFI-6 — iOS 27 device-initiated host pairing (IMS-9, P3).** Adapt idevice's
  `remote_pairing` responder with persistent identity, verified peer signature
  and an AFC shim. Acceptance: a phone with no classic pairing pairs without a
  cable and lists DCIM through the tunnel.

### Gate notes

The standards gate over `ffe3704..6e3d774` had no must-fix findings after the
heartbeat fixes. These consider findings were not applied: `Heartbeat::Drop`
signals stop and relies on a bounded 1 s read timeout instead of an explicit
socket interrupt; teardown panics are recorded in an `Arc` that is about to be
dropped rather than printed; the test peer's listener is moved into the worker
and cannot be interrupted by its guard, though every test connects before
teardown; `resolve_endpoint` passes through a raw DNS error without naming the
host. The last one is mitigated by the CLI reference stating that Lockdown
supplies the service port.

### Reference

- The accepted slices are WIFI-1, WIFI-2 and WIFI-4; WIFI-3, WIFI-5 and WIFI-6
  remain filed as IMS-6, IMS-8 and IMS-9 in `TODO.md`.
- The recorded failure and retry condition remain in **Photos metadata → Blocked**.
- Revised source assessment in this repository's review at `d321f73`; the
  heartbeat diagnosis and the iOS 27 pairing route come from the owner's
  2026-11-29 assessment.

## USB device control

**Goal:** make `iphone` a capable local device-control CLI: inspect settings and device state, perform a small set of reversible settings writes, capture the screen, read and write the clipboard, launch apps and shortcuts, and ultimately drive input over USB — with each capability marked by what is actually verified rather than what was merely encoded.

**State:** `parked` — app-list streaming and Shortcuts completion remain unproven.

### Decisions

- **Owner, 2026-11-29:** reversible writes on the attached phone are authorized for qualification. Bounds: read the original value, write once, read back, restore the original; never run a write in an automated test; every write transcript is kept in the commit or PR evidence. Reversal applies to device name, appearance, and accessibility controls.
- **Owner, 2026-11-29:** Diagnostics Relay restart, shutdown, and sleep are implemented in the protocol client but are **not** exposed as CLI commands. Reason: they act outside the repo and are disruptive; a confirmation flag does not make them reversible.
- **Owner, 2026-11-29:** authorized unlocking the phone and using Xcode to mount the personalized developer image for qualification. The shipped CLI still does not mount images or enable Developer Mode; `device reveal-developer-mode` only reveals the Settings toggle.
- **Prescribed:** keep the existing certificate pinning in `src/device/pairing.rs`. The rxctools donor verifier accepts any server certificate (`rxctools/src/lockdown.rs:99`); that helper is not used. Reversal: only an owner decision to weaken pairing.
- **Prescribed:** no Tokio. Adapt rxctools' synchronous shape (`smoltcp` + `mio` + `rustls`, command-scoped `OwnTunnel` with a worker thread and `Drop` teardown) and idevice's service protocols. New dependencies must stay inside the repo's gates: `cargo tree | rg 'tokio|symphonia|ffmpeg'` prints nothing; release build time and binary size must be measured against `8cb8ec4` and a regression beyond run-to-run spread is rejected. Egregious means a >2x wall-time regression in a named local acceptance command, fixed in its own commit.
- **Prescribed:** `pymobiledevice3` at `a7821be5` is GPL-3.0 and is a **keys-and-value-types reference only**; no code, fixtures, or text from it enters the repo. `idevice` at `c8fff6d7` and `rxctools` at `fc2dd0bd` are MIT; adapted files are recorded in `UPSTREAM.md` with their notices.
- **Prescribed:** capability states are `implemented`, `available-on-this-phone`, `readable`, `writable`, `verified`. A missing getter stays `unknown`; an accepted write stays unverified until readback; a write with no getter is `write-only/unverified`. A command that sets appearance never claims to configure the automatic light/dark schedule.
- **Prescribed:** an operation that has no independent readback cannot claim success from a sent packet. HID sends and Shortcuts launches require an observable result; otherwise the slice reports "sent, effect unknown" and stays unverified.
- **Prescribed:** the host UUID used for every RSD connection in one command scope is one generated value, reused across all connections sharing a tunnel (iOS 27.2+ rule at `idevice/src/services/rsd.rs:43`).
- **Prescribed:** diagnostics output preserves missing and unsupported values as unknown; it never invents defaults.
- **Delegated:** which keys inside the tables in the source assessment enter a slice is decided by that slice inside its declared setting set, using the smallest reversible assumption, and logged in the commit body only when a later slice depends on it.
- **Delegated:** Shortcuts and HID use at most three attempts each; on failure, park the slice with the cause and retry condition instead of broadening scope.

### Baseline

- `cargo test`: 101 passed, 0 failed in 7.05 s wall (test time 0.39 s). `cargo tree | rg 'tokio|symphonia|ffmpeg'`: empty.
- Known pre-existing compiler warnings at the baseline: unused `AtomicBool` in `src/photos/transfer.rs`, unused `error` in `src/photos/pull.rs`, unread `media_anchor` in `src/atc/mod.rs`. Not sliced here.
- `iphone device list` on the attached phone succeeds and reports iOS 27.2.1.

### Acceptance

- **CTL-1:** `settings list --json` returns one record per declared setting with its five capability states and no invented values; `settings get device-name` returns the phone's name. Failure: an absent getter reported as a value, or a write reported as verified without readback.
- **CTL-2:** `settings set device-name` reads the original, applies one write, reads back the new value, restores the original, and reports both readbacks. Failure: a write without a saved original, or an unverified write reported as verified.
- **CTL-3:** `device battery --json` returns the GasGauge dictionary as reported, with absent fields left absent. Failure: a synthesized field, or a power request sent by a CLI command.
- **CTL-T:** a synchronous tunnel opens against the attached phone, RSD discovery returns a service map, and the process drops the tunnel without a leaked worker thread. Failure: a Tokio dependency, an accept-any-certificate verifier, or a host UUID that changes within one command scope.
- **CTL-4:** appearance and at least one accessibility control read and write with readback and restore; controls without a getter are listed as write-only/unverified. Failure: an automatic-schedule claim, or a write reported as verified without readback.
- **CTL-5:** screenshot produced a 47,419-byte PNG with a valid header; clipboard set/get round-tripped text and was restored; `app launch` returned a process token for `com.apple.Preferences`; `orientation rotate` reported the resulting state and was restored to portrait; SpringBoard layout was read without a write. `app list` remains parked: the request is acknowledged but no reply arrives within 60 s. Failure: a launch success claimed as an app-visible effect, or a SpringBoard write.
- **CTL-6:** `shortcuts run ChargeLimit --input 80` launched `com.apple.shortcuts` and reported a process token; completion and any setting change were explicitly reported as unverified. Failure: a settings change claimed from launch success alone.
- **CTL-7:** `hid tap 32768 32768` opened the display-service media session, sent a bounded touch report and tore the session down; the command states that no independent effect check is available. Failure: a bare packet send reported as an acted-on event.

### Needs environment

- Human visual check that a changed appearance, color filter, text size, or Reduce Motion looks right on the device. Command: `iphone settings set appearance dark` then look at the phone.
- Developer Mode was enabled and the phone restarted by the owner on 2026-11-29; the personalized developer disk image was mounted with the phone unlocked. `iphone settings get developer-mode` returns true and `iphone coredevice probe --json` now lists 85 services, including configuration, screenshot, pasteboard, app, devicecontrol and HID. Any future re-qualification must start from those two commands and require the phone to be unlocked.
- Xcode Device Hub interaction under daily use: camera/microphone conflict, Phone or FaceTime interruption. Not available to this CLI's offline tests.
- HID effect proof: `hid tap` opened and tore down a display session, but no independent UI change was observed. To prove an acted-on effect, tap a known control on screen and read back the resulting setting or screenshot; the session path itself is qualified.
- A locally installed shortcut with a known name is needed for the Shortcuts completion proof; only the launch is qualified so far.
- App-list proof: `app list` needs XPC side-channel stream handling; the current single-reply read finds no response. Retry with a streaming `listapps` client if app enumeration becomes necessary.
- iOS versions other than 27.2.1; no other device is attached here.

### Execution boundary and non-goals

- Authorized: local code, tests, and docs; read-only probing on the attached phone; the bounded reversible writes described in the owner decision; screenshot and clipboard reads; app launch; HID input inside a display session.
- Forbidden: pushing; system preference-file editing through AFC or CoreDevice file services; configuration-profile or `.mobileconfig` installation; wallpaper writes; firmware or developer-image mounting from the CLI (Xcode may mount it for qualification, with the owner's authorization); power requests from the CLI; linking Tokio; installing a custom companion app; adding a second Wi-Fi transport (the existing paired USB/Wi-Fi transport is retained); a daemon or host TUN interface.
- Non-goals with reasons: direct setters for brightness, volume, Focus, Wi-Fi radio, Bluetooth, and charging (no implementation evidence in the inspected configuration client); "Button Shapes" from the layout-debug borders action (it is a debug overlay); live screen mirroring and a video decoder (a later milestone); photos push and Music changes unrelated to the named baseline tickets.

### Reference

- Source assessment: the owner's campaign draft (commit `8cb8ec4` context), covering settings, diagnostics, CoreDevice configuration, screenshots, clipboard, apps, SpringBoard, Shortcuts, and HID.
- Protocol donors checked at the exact revisions: `idevice` `c8fff6d7fb2690eaeb591ce510754effa7b1e19b` (`services/lockdown.rs`, `services/diagnostics_relay.rs`, `services/core_device/{mod,configuration_service,screencaptureservices,pasteboard_service,app_service,orientation_service,hid}.rs`, `services/rsd.rs`, `tools/src/{coredevice_configuration,hid}.rs`); `rxctools` `fc2dd0bdfbf82b987ee305720335d03efaf4c946` (`src/{tunnel,xpc,lockdown,xctest}.rs`).
- Keys and value types only: `pymobiledevice3` `a7821be5833160bf33e4035f172f841bd41c5343` (`lockdown_service_provider.py`, `cli/lockdown.py`).
- Repo contracts: `AGENTS.md`, `docs/architecture.md`, `docs/cli.md`, `docs/testing.md`, `UPSTREAM.md`.

## Photos metadata

**Goal:** carry iPhone favorites and user albums into the Mac Photos library, without iCloud, a companion app, or a third-party licence.

**State:** PM-1 accepted; PM-2 not started. The owner asked for the metadata to be applied to the Mac Photos library and authorized a local backup; investigation showed AFC can read `/PhotoData/Photos.sqlite` directly, so no backup is required.

### Decisions

- **Owner, 2026-11-29:** the destination is the Mac Photos library, not just a sidecar. A local backup was authorized as a means to that end but is unnecessary while AFC access works.
- **Prescribed:** AFC is the metadata source. Read-only copies of `Photos.sqlite` and its `-wal`/`-shm` side files go into private host scratch; nothing is written back to the phone. The destination archive is authoritative for media; the sidecar is added metadata, never a source for pull planning.
- **Prescribed:** the sidecar is `<archive>/photos-metadata.json`, version 1, keyed by DCIM-relative path. Join-table and ZASSET columns are resolved by name because their numeric prefixes vary by iOS build; only `ZGENERICALBUM.ZKIND = 2` rows count as user albums. Trashed assets are excluded; hidden assets are kept.
- **Prescribed:** the sidecar is published atomically through the existing temporary-file helper, and its phase is covered by the existing SIGINT/SIGTERM guard. A dry run reports counts and writes nothing.
- **Open decision for PM-2:** whether to import exported files that are not already in the Mac Photos library, or only update items already present. The Mac library has 1694 assets with UUID-style filenames, so filename matching will not work; content-hash matching against library originals is the proposed join for existing items. Importing is a larger mutation and has not been authorized explicitly.

### PM-1 acceptance

- `iphone sync photos pull <DEST> --metadata` writes a versioned sidecar; `--dry-run` prints counts and writes no file.
- Offline tests cover favorites, trashed exclusion, user-album filtering, DCIM path normalization, join tables with mismatched column numbers, and the sidecar version. `cargo test` 162 passed. Standards gate findings were fixed before the commit.
- Not verified on hardware: the real iOS 27.2 database schema and a real sidecar. There was no AFC session when the slice closed.

### PM-2 acceptance

- Read the sidecar and apply favorites and albums to the Mac Photos library through its scripting dictionary (`favorite` is writable, albums can be created, and media items can be added to an album).
- A dry run prints the exact plan and changes nothing. A live run reports matched, imported, favorited, and album-added counts.
- Prove that a favorite and an album membership set by the tool are observable in Photos afterwards. Do not claim success from a sent Apple Event alone.

### Blocked

- **Wi-Fi is unreliable and unresolved.** AFC access to `00008101-000D501E22D8001E` is gone: usbmuxd lists zero devices, the Bonjour advertisement persists, lockdown on direct TCP returns the correct `DeviceName`, but `StartService com.apple.afc` returns a port whose socket closes as soon as AFC framing is sent. This was reproduced through the repo's own Rust stack. Unlocking the phone and re-triggering Finder Wi-Fi sync did not restore it; no USB device is attached. Treat Wi-Fi as best-effort and use USB when a command must work. This is a documented limitation, not an accepted behavior.
- Retry condition: connect the phone over USB. Re-triggering Wi-Fi sync in Finder is no longer sufficient on its own; confirm `iphone device list` shows the phone and `iphone device` reports it before relying on AFC. Bonjour fallback is not a fix — discovery is not the missing piece. The Wi-Fi failure is now worked under **Wi-Fi reliability**; as of 2026-11-29 the phone lists over Wi-Fi and a heartbeat-equipped dry run enumerates AFC successfully.
- After that, run a `--metadata` dry run, compare the parsed counts with the phone, then a live pull into a scratch archive and inspect the sidecar before starting PM-2.

### Reference

- AFC exposes `/PhotoData/Photos.sqlite` alongside `/DCIM`; this is used by `iOS-Photo-Exporter` and `DCIMDock` on real devices and does not require a backup or jailbreak.
- `osxphotos sync --import Photos.sqlite --set favorite,albums` documents the same metadata schema from an iMazing-copied database; iMazing and osxphotos are not installed here and were not added as dependencies.
- macOS Photos scripting dictionary (`sdef /System/Applications/Photos.app`) exposes `import`, `make new album`, `add`, and a writable `favorite` property on media items.

## Review, 2026-11-29

This records an external review of the USB device control and Photos work at [`d321f7301160f68f9d47e7ba2e0a57cb541fe8f5`](https://github.com/joshuarli/iphone/tree/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5), the integrated revision. It is a plan input, not an accepted slice: the phone was disconnected when this was added, so no hardware claim below was re-verified and the Rust suite was not rerun in the review environment. The assessment and recommendations are preserved as written.

### Assessment

**Yes—I'm happy with the direction. There is substantial, useful progress here.** The most meaningful milestone is that settings have now been **changed on a real phone, read back, and restored**. That directly answers the original question about whether this could become a practical iPhone-control tool.

I reviewed the code at [`d321f73`](https://github.com/joshuarli/iphone/tree/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5), including the transport, settings/services, Photos work, and qualification notes. **I would keep the architecture and make the next stretch about reliability and complete, observable workflows.**

### What is working

#### The settings work has crossed the important threshold

The repository records physical-device tests on iOS 27.2.1, with Developer Mode enabled and Xcode's personalized developer image mounted. Appearance and Reduce Motion were each changed, read back, and restored to their original values. Other configuration reads, clipboard operations, screenshot capture, app launch, and orientation also have recorded results. That is a meaningful expansion of what this project can actually do. [Hardware qualification log](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/docs/testing.md#L113-L134)

The current evidence supports this assessment:

| Area | What has been demonstrated | My assessment |
|---|---|---|
| Settings | Several reads; appearance and Reduce Motion write/readback/restore | The original goal is working for demonstrated settings |
| Clipboard | Text round-trip, with a fresh connection for readback | A useful building block for automation |
| Screenshots | A 47,419-byte output with a valid PNG header | Capture works on the tested path; broader payload handling still needs work |
| App launch and orientation | Settings launch returned a process token; rotation reported state and restored portrait | Useful supporting capabilities |
| HID | Display session opened, touch sent, session torn down | Infrastructure demonstrated; the tap's effect remains unverified |
| Shortcuts | Shortcuts launched and returned a process token | Launch demonstrated; shortcut completion remains unverified |

Those distinctions come directly from the detailed test log, which is appropriately careful about what was observed. [Source](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/docs/testing.md#L113-L134)

#### The architectural direction is right

The synchronous `smoltcp`/`mio` approach, command-scoped tunnel, stable RSD identity, and retained device-certificate handling are good choices for this project. They give you a foundation that fits the existing binary and avoids introducing a separate persistent service just to perform a command. I would continue adapting narrowly useful protocol pieces from donors into this structure. [Transport implementation](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/coredevice/tunnel.rs), [CoreDevice setup](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/coredevice/mod.rs), [dependencies](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/Cargo.toml)

I also like that the detailed documentation preserves the unresolved cases: app enumeration is parked, Wi-Fi is unreliable, Shortcut completion is unobserved, and the metadata path has not yet been exercised on hardware. That makes it possible to reason about the project's real capabilities. [Testing notes](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/docs/testing.md)

### Reliability items before broadening

I found several concrete issues worth putting ahead of another batch of services.

#### 1. Finish flow control and bounds in the shared XPC transport

This is the most consequential issue for the new control features.

The connection grants roughly **1 MiB of receive credit during setup**, but it never replenishes that credit as incoming data is consumed. It also ignores incoming `WINDOW_UPDATE` frames and does not account for the peer's available send credit. Splitting outgoing messages into 16 KiB frames handles frame sizing, but it does not implement flow control. A sufficiently large response—or enough responses on one connection—can therefore stall with a compliant peer. [XPC setup and frame handling](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/coredevice/xpc.rs#L346-L451)

There is a separate bounds issue: `decode_message()` enforces the 16 MiB message limit, but `recv()` waits until the declared body has been accumulated **before calling that decoder**. It also computes `24 + body_length` before checking the length, and the two stream buffers have no aggregate cap. The intended limit needs to apply at the stream entry point. [Decoder](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/coredevice/xpc.rs#L295-L319), [receive loop](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/coredevice/xpc.rs#L413-L451)

I would give this a focused completion pass:

- Replenish receive windows as bytes are consumed.
- Respect connection and stream send windows.
- Validate wrapper lengths immediately, using checked arithmetic.
- Bound both buffered streams.
- Exercise a response larger than 1 MiB against a fake peer that actually enforces flow control.

The existing small settings replies and 47 KB screenshot would not expose the large-response problem. This is precisely the kind of shared defect to close before more consumers depend on the transport.

#### 2. Make Photos metadata refreshable and consistent before using it for Mac Photos changes

There are two distinct problems here.

**The sidecar cannot be refreshed on a second successful run.** `pull.rs` always publishes to `photos-metadata.json`, using the same `TempFile::publish` operation used for media. That operation uses `hard_link` and fails when the destination already exists. Its cleanup ownership is also released before publication succeeds, so a publication failure leaves the temporary file behind. [Sidecar publication](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/photos/pull.rs#L145-L166), [publication and cleanup implementation](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/photos/transfer.rs#L70-L108)

The fix should preserve the distinction between these two operations:

- Archived media: publish only if absent.
- Program-owned metadata sidecar: replace atomically.

**The live SQLite capture can silently combine different database states.** It copies `Photos.sqlite`, then the live WAL and shared-memory files independently, with no coherent snapshot or detection of a checkpoint between copies. [Capture implementation](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/photos/metadata.rs#L54-L85)

I reproduced that failure mode with a small SQLite database using the same copy ordering. After a checkpoint between the main-file copy and WAL copy, the captured database produced:

```text
Live favorites:          [('IMG_1.JPG',)]
Copied favorites:        []
Copied later filename:   ('NEW_30.JPG',)
Copied integrity_check:  ('ok',)
```

That is the important part: **SQLite can open the result and report integrity as OK while the metadata combines old and new observations.**

Before PM-2 uses this information to set favorites or album membership in Mac Photos, capture needs a coherent snapshot mechanism or a specifically qualified stability/retry procedure. The repository already says metadata has not been hardware-qualified, so this fits naturally into that unfinished work. [Metadata qualification status](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/docs/testing.md#L105-L111)

#### 3. Tighten what `--verify` actually guarantees

Two photo-pull details deserve fixes:

- `local_mtime_ns` stores `MetadataExt::mtime_nsec()`, which is only the **fractional nanosecond component**, discarding the whole seconds. A whole-second timestamp change with the same fraction is invisible to that cache.
- When local file stats change, the planner hashes the local file. If those bytes still match and the phone's recorded stat-based version matches, it returns `Unchanged` without honoring `--verify` by hashing the phone. The ordinary matching-local-stat branch does perform that phone hash.

Both are directly visible in the [photo planner](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/photos/plan.rs#L56-L67) and its [verification branches](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/photos/plan.rs#L196-L263). They are good candidates for narrow, meaningful regression tests.

The older Music verification issue is also still open: bound tracks are explicitly skipped by `hash_unbound_phone_audio`. The TODO correctly records this as IMS-2, along with the interrupted-upload recovery work in IMS-1. I would move those closer to the front of the reliability queue, particularly because the README's verification promise remains broader than the implementation. [Current skip](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/engine.rs#L721-L734), [open baseline issues](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/TODO.md)

#### 4. Fix HID cleanup during partial initialization

`DisplaySession::open()` starts audio, starts video, and connects HID **before constructing the object whose `Drop` performs cleanup**. If video startup or HID connection fails after audio has started, that cleanup owner never exists, and no explicit stop request is sent.

There is also a duplicate-stop path: the engine calls `stop()`, then `Drop` calls it again. [HID session lifecycle](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/coredevice/hid.rs#L43-L114)

I would install a cleanup guard as soon as the first stream starts, track the successfully acquired resources, and make explicit stop disarm subsequent cleanup. That gives the error paths the same deliberate lifecycle as the successful path.

#### 5. Make the settings surface match its actual capabilities

A smaller but directly relevant example: `color-filter` is currently **read/disable only** through this CLI. Enabling always errors with "use the raw XPC client," although no such command is exposed. Disabling also compares the entire returned filter dictionary against the minimal request `{enabled: false}`, so a valid response retaining preset or intensity fields could cause a false verification failure. [Color-filter input](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/coredevice/configuration.rs#L156-L168), [readback comparison](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/src/coredevice/configuration.rs#L204-L240)

I would either implement typed preset/intensity support or advertise the narrower capability, then compare the requested semantic fields during verification.

### Next milestone

**One complete control loop, with an independently observed effect.**

For HID, I would qualify this workflow over USB:

1. Open a known Settings pane and capture its state.
2. Tap a reversible control through HID.
3. Read the resulting value through the direct settings getter.
4. Restore the original value and verify restoration.

That would connect the new building blocks into demonstrated UI control.

For Shortcuts, use a known test shortcut that writes a unique nonce to the clipboard, then read that nonce through `clipboard get`. It is a small, concrete way to distinguish launching Shortcuts from completing the intended action. The current documentation correctly leaves that distinction unresolved. [Current HID and Shortcuts evidence](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/docs/testing.md#L131-L134)

I would use USB for those qualification runs. Wi-Fi's current AFC failures are documented clearly enough that further discovery work would not resolve the observed service failure. [Wi-Fi blocker and retry condition](https://github.com/joshuarli/iphone/blob/d321f7301160f68f9d47e7ba2e0a57cb541fe8f5/docs/roadmap.md#L119-L121)

### Recommendation

**My recommendation is to keep this design, close the transport and data-correctness gaps, then demonstrate those two complete workflows.** The project now has real settings functionality and useful supporting services. Making those pieces dependable is the highest-value next step.

### Review basis

*Review basis: source inspection at the pinned revision, the repository's recorded hardware results, and a local SQLite reproduction. I did not independently rerun the Rust suite or phone tests; this review environment has no Rust toolchain or attached iPhone.*

## Later

- IMS-1 (P1) — make interrupted asset uploads converge on the next sync; design in `docs/rfc/IMS-1-interrupted-asset-recovery.md`.
- IMS-2 (P1) — verify audio for bound tracks under `--verify` and repair replaced phone bytes.
- IMS-3 (P4) — qualify a native Mac → iPhone Photos push protocol before any write.
- Photos wallpaper, Home-screen icon layout writes, and live screen mirroring — after the corresponding read paths have readback evidence.
