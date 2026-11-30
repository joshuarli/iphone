# Build

The tool runs on macOS and talks to an iPhone on iOS 27. `sync` refuses a phone
on another iOS version.

```sh
cargo build --release
cargo test
```

`rust-toolchain.toml` pins `nightly-2026-09-15`; keep that pin unless the owner
asks to change it. Release uses `opt-level = 3`, thin LTO and `panic = "abort"`.
The `dist` profile adds fat LTO, one codegen unit and stripped symbols.

`.cargo/config.toml` registers the `mycrates` sparse index. No owned crate
replacement is currently needed. `build.rs` embeds a validated git SHA for
`--version`; a checkout without git must set `IPHONE_GIT_SHA`.

The shipped graph has no async runtime, audio decoding or external transfer
executable:

```sh
cargo tree | rg 'tokio|symphonia|ffmpeg'
```

That command prints nothing. Each dependency does one job: `rusqlite` uses the
system SQLite, `plist` reads plists, `lofty` reads tags, `sha2`/`sha1`/`hmac`/
`aes`/`cbc`/`ring`/`rustls` cover digests and the signer, `png`/`jpeg-encoder`
convert artwork, `lexopt` parses the CLI, `unicode-normalization` gives
collision keys, `mio`/`smoltcp` carry the CoreDevice tunnel, `flate2` compresses
media-stream offers, `uuid` supplies protocol identifiers, and
`serde`/`anyhow`/`libc` cover state and signals.
