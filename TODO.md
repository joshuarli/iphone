Prefix: IMS
Next: 10

### IMS-8 · P2 · CoreDevice control over paired network Lockdown is unproven

- **Area:** CoreDevice
- **Where:** src/device/mod.rs:166-191,219-221; src/coredevice/mod.rs:23-37; src/coredevice/tunnel.rs
- **Problem:** CoreDevice over LAN is partly qualified: with the phone unlocked, `iphone -d <UDID> device` and `coredevice probe --json` succeed over direct Wi-Fi Lockdown and the tunnel opens. The required settings read and screenshot fail because `settings get developer-mode` returns false and RSD does not advertise com.apple.coredevice.configuration or com.apple.coredevice.screencaptureservice. The previously recorded TCP timeout is resolved.
- **Recommendation:** Requalify CoreDevice control over Wi-Fi after enabling Developer Mode on 00008101-000D501E22D8001E and mounting its personalized developer image with Xcode. Acceptance: `settings get appearance` and `screenshot` succeed over Wi-Fi. The paired Lockdown, CoreDeviceProxy tunnel and network heartbeat paths are implemented; the remaining blocker is device qualification.
- **Fix with:** reference-parity
- **Effort:** M

### IMS-9 · P3 · iOS 27 device-initiated wireless host pairing is unsupported

- **Area:** pairing
- **Where:** src/device/pairing.rs; src/device/usbmuxd.rs
- **Problem:** No path pairs an iPhone without a cable, and iOS 27 device-initiated pairing is unavailable while Developer Mode is off on the reachable Wi-Fi handset. Implementing the responder also needs new SRP, X25519, Ed25519, ChaCha20-Poly1305, HKDF, OPACK and TLV dependencies, which must be vetted against the repo build-time and binary-size gates before they enter.
- **Recommendation:** Adapt idevice's remote_pairing responder with persistent identity and verified peer signature, then qualify AFC through com.apple.afc.shim.remote. Unblock by enabling Developer Mode on 00008101-000D501E22D8001E and deciding whether the new crypto dependencies fit the repo gates.
- **Fix with:** reference-parity
- **Effort:** L

