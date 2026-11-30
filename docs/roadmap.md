# Roadmap

This is the single plan for this repository: all current and future work, and the handoff for resuming it. Campaigns are sections below, and their items interleave in **Sequence**. "Resume the roadmap" means continue from **Status**.

## Status

- State: `active`. Campaign: **USB device control**. Slice in progress: none.
- Last accepted revision: `8cb8ec4`. Integration branch green: `cargo test` 101 passed, 0 failed; `cargo tree | rg 'tokio|symphonia|ffmpeg'` empty.
- Baseline warnings (pre-existing, not failures): unused `AtomicBool` in `src/photos/transfer.rs`, unused `error` in `src/photos/pull.rs`, unread `media_anchor` in `src/atc/mod.rs`.
- Hardware available here: paired iPhone `00008120-00182C5002FB601E` ("Josh's iPhone"), iOS 27.2.1, over USB. `iphone device list` succeeds.
- Slices red or parked: none. Needs environment is listed in the campaign; it does not hold the campaign open.
- Next slice: **CTL-1**. Resume prompt: "resume the roadmap".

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

1. **CTL-1** · M · **USB device control** · prereqs: none · owns `src/device/lockdown.rs`, `src/settings.rs`, `src/settings/tests.rs`, `src/cli/command.rs`, `src/cli/mod.rs`, `src/cli/parse.rs`, `src/cli/tests.rs`, `docs/cli.md`, `README.md`, `docs/architecture.md`. Domain-aware Lockdown read, capability record, and `settings list --json` / `settings get`. Acceptance: `cargo test settings:: cli::` and `cargo run --quiet -- settings get device-name` on the attached phone.
2. **CTL-T** · L · **USB device control** · prereqs: none · owns `src/coredevice/**`, `Cargo.toml`, `Cargo.lock`, `UPSTREAM.md`, `THIRD_PARTY_LICENSES-rxctools.txt`, `docs/architecture.md`. Synchronous CoreDeviceProxy tunnel, RSD/RemoteXPC discovery, and a probe command registered by CTL-1's schema. Acceptance: `cargo test coredevice::` and `cargo tree | rg 'tokio|symphonia|ffmpeg'` empty. Disjoint from CTL-1 and CTL-2; may run in parallel with them.
3. **CTL-2** · M · **USB device control** · prereqs: CTL-1 · owns `src/device/lockdown.rs`, `src/settings.rs`, `src/settings/tests.rs`, `src/cli/command.rs`, `src/cli/mod.rs`, `src/cli/parse.rs`, `src/cli/tests.rs`, `docs/cli.md`, `README.md`, `docs/architecture.md`. Device rename and selected Lockdown writes with readback and restore. Acceptance: `cargo test settings:: cli::` and the hardware rename/readback/restore transcript in Acceptance.
4. **CTL-3** · M · **USB device control** · prereqs: CTL-1 · owns `src/device/diagnostics.rs`, `src/device/diagnostics/tests.rs`, `src/device/mod.rs`, `src/cli/*`, `docs/cli.md`, `README.md`. Diagnostics Relay read client: GasGauge, IORegistry, MobileGestalt, WiFi; power requests in the client only. Acceptance: `cargo test device::diagnostics:: cli::` and `cargo run --quiet -- device battery --json` on the attached phone.
5. **CTL-4** · L · **USB device control** · prereqs: CTL-T, CTL-1 · owns `src/coredevice/configuration.rs`, `src/coredevice/configuration/tests.rs`, `src/settings.rs`, `src/cli/*`, `docs/cli.md`, `README.md`, `docs/architecture.md`. CoreDevice configuration controls with capability records and readback where a getter exists. Acceptance: `cargo test coredevice::configuration:: settings:: cli::` and the hardware readback transcript in Acceptance.
6. **CTL-5** · M · **USB device control** · prereqs: CTL-T · owns `src/coredevice/screenshot.rs`, `src/coredevice/pasteboard.rs`, `src/coredevice/app.rs`, `src/coredevice/orientation.rs`, `src/coredevice/springboard.rs`, their `tests.rs`, `src/cli/*`, `docs/cli.md`, `README.md`. Screenshot, clipboard, app list/launch, orientation state, and read-only SpringBoard layout inspection. Acceptance: `cargo test coredevice:: cli::` and the hardware command transcripts in Acceptance.
7. **CTL-6** · M · **USB device control** · prereqs: CTL-5 · owns `src/coredevice/shortcuts.rs`, `src/coredevice/shortcuts/tests.rs`, `src/cli/*`, `docs/cli.md`, `README.md`. Shortcuts URL-launch bridge with observable completion. Acceptance: `cargo test coredevice::shortcuts:: cli::` and the hardware launch/result transcript in Acceptance. Park after three attempts if completion cannot be observed.
8. **CTL-7** · L · **USB device control** · prereqs: CTL-T, CTL-5 · owns `src/coredevice/hid/**`, `src/cli/*`, `docs/cli.md`, `README.md`, `docs/architecture.md`. HID input with display-session lifecycle and observable verification. Acceptance: `cargo test coredevice::hid:: cli::` and the hardware session/teardown transcript in Acceptance.

All items except the CTL-T/CTL-1/CTL-2 group share `src/cli/command.rs`, `src/cli/tests.rs`, `docs/cli.md`, `README.md`, and `Cargo.toml`; they run **serially**. CTL-T is disjoint from CTL-1 and CTL-2 and may run in parallel with them; its CLI surface is registered by those items first.

## USB device control

**Goal:** make `iphone` a capable local device-control CLI: inspect settings and device state, perform a small set of reversible settings writes, capture the screen, read and write the clipboard, launch apps and shortcuts, and ultimately drive input over USB — with each capability marked by what is actually verified rather than what was merely encoded.

**State:** `ready`.

### Decisions

- **Owner, 2026-11-29:** reversible writes on the attached phone are authorized for qualification. Bounds: read the original value, write once, read back, restore the original; never run a write in an automated test; every write transcript is kept in the commit or PR evidence. Reversal applies to device name, appearance, and accessibility controls.
- **Owner, 2026-11-29:** Diagnostics Relay restart, shutdown, and sleep are implemented in the protocol client but are **not** exposed as CLI commands. Reason: they act outside the repo and are disruptive; a confirmation flag does not make them reversible.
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
- Known pre-existing compiler warnings listed in **Status**; they are not sliced here unless a touched file makes them egregious.
- `iphone device list` on the attached phone succeeds and reports iOS 27.2.1.

### Acceptance

- **CTL-1:** `settings list --json` returns one record per declared setting with its five capability states and no invented values; `settings get device-name` returns the phone's name. Failure: an absent getter reported as a value, or a write reported as verified without readback.
- **CTL-2:** `settings set device-name` reads the original, applies one write, reads back the new value, restores the original, and reports both readbacks. Failure: a write without a saved original, or an unverified write reported as verified.
- **CTL-3:** `device battery --json` returns the GasGauge dictionary as reported, with absent fields left absent. Failure: a synthesized field, or a power request sent by a CLI command.
- **CTL-T:** a synchronous tunnel opens against the attached phone, RSD discovery returns a service map, and the process drops the tunnel without a leaked worker thread. Failure: a Tokio dependency, an accept-any-certificate verifier, or a host UUID that changes within one command scope.
- **CTL-4:** appearance and at least one accessibility control read and write with readback and restore; controls without a getter are listed as write-only/unverified. Failure: an automatic-schedule claim, or a write reported as verified without readback.
- **CTL-5:** a screenshot file has a decodable image header; clipboard get/set round-trips text; app list and launch report the process result; orientation reports the observed state; SpringBoard layout is read without a write. Failure: a launch success claimed as an app-visible effect, or a SpringBoard write.
- **CTL-6:** one installed shortcut launches with input and an observable result is recorded; without an observable result the command reports "effect unknown". Failure: a settings change claimed from launch success alone.
- **CTL-7:** input events are sent inside an active display session and the session is torn down on success and error; each command names the observable check that proved the effect. Failure: a bare packet send reported as a acted-on event.

### Needs environment

- Human visual check that a changed appearance, color filter, text size, or Reduce Motion looks right on the device. Command: `iphone settings set appearance dark` then look at the phone.
- Personalized Developer Disk Image mounting and Developer Mode enablement (on-device restart and confirmation, possibly Apple's signing service). Record service availability, Developer Mode, mounted-image state, lock state, and exact iOS build before a CoreDevice qualification claim. Observed on 2026-11-29: `DeveloperModeStatus` was false and RSD advertised neither `com.apple.coredevice.configuration`, `com.apple.coredevice.screencaptureservice`, `com.apple.coredevice.pasteboardservice`, `com.apple.coredevice.appservice` nor `com.apple.coredevice.devicecontrol`, so CTL-4/5/6/7 effect proofs are blocked here. Re-run `iphone settings get developer-mode` and `iphone coredevice probe --json` after setup; then `iphone settings set appearance dark`, `iphone screenshot screen.png`, `iphone clipboard set copied` and `iphone clipboard get`. The Shortcuts bridge needs an installed shortcut named by the operator before its launch can be observed.
- Xcode Device Hub interaction under daily use: camera/microphone conflict, Phone or FaceTime interruption. Not available to this CLI's offline tests.
- A locally installed shortcut suitable for the launch spike; if none is installed, CTL-6 parks with that cause.
- iOS versions other than 27.2.1; no other device is attached here.

### Execution boundary and non-goals

- Authorized: local code, tests, and docs; read-only probing on the attached phone; the bounded reversible writes described in the owner decision; screenshot and clipboard reads; app launch; HID input inside a display session.
- Forbidden: pushing; system preference-file editing through AFC or CoreDevice file services; configuration-profile or `.mobileconfig` installation; wallpaper writes; firmware or developer-image mounting through Apple's signing service; power requests from the CLI; linking Tokio; installing a custom companion app; network/Wi-Fi transports; a daemon or host TUN interface.
- Non-goals with reasons: direct setters for brightness, volume, Focus, Wi-Fi radio, Bluetooth, and charging (no implementation evidence in the inspected configuration client); "Button Shapes" from the layout-debug borders action (it is a debug overlay); live screen mirroring and a video decoder (a later milestone); photos push and Music changes unrelated to the named baseline tickets.

### Reference

- Source assessment: the owner's campaign draft (commit `8cb8ec4` context), covering settings, diagnostics, CoreDevice configuration, screenshots, clipboard, apps, SpringBoard, Shortcuts, and HID.
- Protocol donors checked at the exact revisions: `idevice` `c8fff6d7fb2690eaeb591ce510754effa7b1e19b` (`services/lockdown.rs`, `services/diagnostics_relay.rs`, `services/core_device/{mod,configuration_service,screencaptureservices,pasteboard_service,app_service,orientation_service,hid}.rs`, `services/rsd.rs`, `tools/src/{coredevice_configuration,hid}.rs`); `rxctools` `fc2dd0bdfbf82b987ee305720335d03efaf4c946` (`src/{tunnel,xpc,lockdown,xctest}.rs`).
- Keys and value types only: `pymobiledevice3` `a7821be5833160bf33e4035f172f841bd41c5343` (`lockdown_service_provider.py`, `cli/lockdown.py`).
- Repo contracts: `AGENTS.md`, `docs/architecture.md`, `docs/cli.md`, `docs/testing.md`, `UPSTREAM.md`.

## Later

- IMS-1 (P1) — make interrupted asset uploads converge on the next sync; design in `docs/rfc/IMS-1-interrupted-asset-recovery.md`.
- IMS-2 (P1) — verify audio for bound tracks under `--verify` and repair replaced phone bytes.
- IMS-3 (P4) — qualify a native Mac → iPhone Photos push protocol before any write.
- Photos wallpaper, Home-screen icon layout writes, and live screen mirroring — after the corresponding read paths have readback evidence.
