# iphone

Local USB and best-effort Wi-Fi workflows: Music mirrors a Mac folder into the
phone; photos pull copies accessible media from the phone into a local archive.
Wi-Fi registration and AFC access are unreliable and unresolved; prefer USB for
work that must succeed. See [README.md](README.md) for use.

Build: `cargo build --release`. Test: `cargo test`. Dependency graph:
`cargo tree | rg 'tokio|symphonia|ffmpeg'` must print nothing.

Hard invariants: Music source bytes are never rewritten; Music dry runs never
mutate the phone; Music deletes are signed native `delete_track` operations;
Music state is committed only after catalogue and installed-asset observation;
photos pull never writes to the phone and never prunes the archive; dry runs
create no destination; no Tokio or audio decoding in the shipped graph.

Topics: [CLI](docs/cli.md), [architecture](docs/architecture.md),
[build](docs/build.md), [validation and hardware status](docs/testing.md),
[upstream provenance](UPSTREAM.md),
[audio fixtures](tests/fixtures/AUDIO_FIXTURES.md),
[deferred work](TODO.md), the
[interrupted-asset recovery RFC](docs/rfc/IMS-1-interrupted-asset-recovery.md)
and the [roadmap](docs/roadmap.md). Resume it with "resume the roadmap".
