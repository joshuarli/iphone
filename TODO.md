Prefix: IMS
Next: 10

### IMS-8 · P2 · CoreDevice control over paired network Lockdown is unproven

- **Area:** CoreDevice
- **Where:** src/coredevice/mod.rs:19-43; src/coredevice/tunnel.rs
- **Problem:** The existing tunnel, RSD and XPC layers are qualified over USB only. Network sessions need the Lockdown client and heartbeat held for the whole tunnel lifetime or the device drops the tunnel in seconds. On 2026-11-29 qualification stalled: Bonjour still advertises the phone but TCP to 10.0.1.4:62078 times out, so the handset appears locked or asleep.
- **Recommendation:** Open CoreDeviceProxy through the repaired paired LAN Lockdown and keep its heartbeat for the tunnel lifetime. Acceptance: a settings read and screenshot succeed over Wi-Fi. Unblock by unlocking and waking the phone, then confirming `iphone -d <UDID> device` succeeds with IPHONE_DEVICE_HOST set.
- **Fix with:** reference-parity
- **Effort:** M

### IMS-9 · P3 · iOS 27 device-initiated wireless host pairing is unsupported

- **Area:** pairing
- **Where:** src/device/pairing.rs; src/device/usbmuxd.rs
- **Problem:** No path pairs an iPhone without a cable. The fallback depends on an existing classic pairing record and on the broken USB port for first setup. Implementing the responder also needs new SRP, X25519, Ed25519, ChaCha20-Poly1305, HKDF, OPACK and TLV dependencies, which must be vetted against the repo build-time and binary-size gates before they enter.
- **Recommendation:** Adapt idevice's remote_pairing responder with persistent identity, verified peer signature and an AFC shim. Acceptance requires device-initiated pairing on the handset, which is blocked while TCP 62078 times out. Unblock by unlocking and waking the phone, then decide whether the new crypto dependencies fit the repo gates.
- **Fix with:** reference-parity
- **Effort:** L

