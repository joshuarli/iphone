# Architecture

One binary crate with private modules: `cli` (lexopt parser, schema and help),
`device` (usbmuxd, transport, pairing, lockdown, AFC, sync lock), `atc` (framing,
signing, templates, metadata), `catalogue`, `source`, `plan`, `state`, `photos`
and `engine` (dispatch and Music transaction). Synchronous `std::io` is used
throughout.

## Transport

usbmuxd supplies identity and pair records for USB and Wi-Fi devices alike. A
USB device's service streams come from a `Connect` on the usbmuxd socket. A
Wi-Fi device is listed with `ConnectionType = Network` and a `NetworkAddress`
sockaddr; usbmuxd does not route `Connect` for it, so service streams are opened
as TCP sockets to that address. Lockdown withholds `UniqueDeviceID` over Wi-Fi
until a paired session is active, so that session starts before identity is
read. Both transports share the same lockdown, AFC and ATC protocols, pair
record and TLS verifier.

A network command starts `com.apple.mobile.heartbeat` before its first service
and answers Marco with Polo for the command's lifetime. Service streams carry
that heartbeat's validity flag: once the heartbeat stops, any read or write on
a service opened under it fails with a heartbeat-loss error instead of a
misleading protocol error. `StartService`, TCP connect, TLS handshake, heartbeat
exchange and the first service response are separate error stages. The next
service open detects a lost heartbeat, reports the reason and creates a fresh
heartbeat and validity flag. Services already opened under the old heartbeat
stay invalid and must be reopened by the caller.

usbmuxd registration is still not required for a known paired phone: with
`IPHONE_DEVICE_HOST` set, the tool reads that UDID's pair record through
usbmuxd and opens Lockdown over a hostname or IP even when `ListDevices` is
empty. See [testing.md](testing.md#over-wi-fi) for the qualified cable-absent
pull; USB remains the path to use when a command must work without qualification.

## Developer Mode

`device reveal-developer-mode` sends AMFI action 0, which reveals the Developer
Mode toggle under Settings → Privacy & Security without changing it. Action 1
(enable) and action 2 (confirm after restart) are deliberately not exposed:
they restart the phone and need an on-device confirmation.

## CoreDevice transport

`coredevice probe` starts `com.apple.internal.devicecompute.CoreDeviceProxy`
over the paired Lockdown session and performs the CDTunnel handshake. The
device's IPv6 packets run through a `smoltcp` stack in a worker thread; a
loopback TCP listener accepts a 16-byte address and little-endian port header
and opens a connection into that stack. RSD runs over the tunnel through the
minimal HTTP/2 and RemoteXPC framing; the discovered service map is name to
port. The tunnel is owned by the command and its worker is joined on drop.

`hid tap` opens `com.apple.coredevice.displayservice`, starts audio and video
media streams into UDP ports on the tunnel, then sends a 58-byte touch report
through `com.apple.coredevice.hid.universalhidservice`. The session is a RAII
owner: it stops the media streams on success, error and drop. Input is never
reported as an acted-on effect; only the session and send are observable.

`shortcuts run` percent-encodes the name and input into a
`shortcuts://run-shortcut` URL and passes it as `options.payloadURL.relative`
on the launch request. Completion has no independent result channel, so the
command reports the process token and states that the effect is unverified.

Screenshots, clipboard, app list/launch and rotation use the same XPC framing
with their RSD service names. A launch result reports the process token only;
it does not claim an app-visible effect. A clipboard write is followed by a
PULL and compared. SpringBoard icon state uses the paired Lockdown plist
service and is read-only.

Configuration settings use `com.apple.coredevice.configuration` actions with
one random UUID string per call for the device and invocation identifiers.
CoreDevice replies arrive on the XPC reply stream, not the request stream. Getters feed readback verification; the
Increase Contrast and Liquid Glass actions have no getter in the reference and
are reported as write-only/unverified. A phone that does not advertise the
service (Developer Mode was off on the qualified device) yields unavailable
capability records, not invented values.

No Tokio, daemon, host TUN or accept-any-certificate verifier is used. The
existing pinned Lockdown TLS configuration is preserved, and one host UUID is
stable for the process so later connections in the same scope identify as the
same peer.

## Observation

The catalogue is a bounded, private copy of `MediaLibrary.sqlitedb` with its
WAL and SHM, read only through SQLite. The Media anchor, database PID and
primary container PID come from that copy; the library identity comes from
`iTunesPrefs`. Rows with sync ID zero are skipped. A row whose location is not
a local `iTunes_Control/Music/Fnnn` path is in scope even when the phone flags
its asset non-purgeable. Placeholder rows and non-local locations are left
untouched. A placeholder with a local Music asset is ambiguous and stops the
sync. Incomplete rows with no location stay in scope so a later run
can repair or delete them.

## Photos pull

`sync photos pull` is the opposite direction: the phone is read-only and the
Mac destination is an archive, not an authoritative source. Enumeration walks
the AFC `DCIM` tree recursively. A resource is its source-relative path plus
size, mtime and birthtime; no Photos asset ID is invented from a filename. Live
Photo movies and RAW/JPEG companions stay separate resources. Captions, edit
history, rendered effects and locked content are not claimed. With `--metadata`,
favorites and user-album membership are read from a copy of `Photos.sqlite` and
written to a versioned sidecar (`photos-metadata.json`, version 1); no other
library metadata is inferred.

The pull path has no ATC session, staging write or delete. Its read-only source
trait exposes enumeration, stat and streaming reads only. Metadata capture is a
separate read of `/PhotoData/Photos.sqlite` (and its WAL/SHM side files) into the
private host scratch directory; the copy is parsed with SQLite on the host and
never written back to the phone. Join-table and ZASSET columns are resolved by
name, and only `ZGENERICALBUM.ZKIND = 2` rows count as user albums.
Bytes stream in bounded chunks to a uniquely owned temporary file under
`<destination>/DCIM`, are hashed on the host, and are checked against source
size and identity before and after the read. Publication uses `hard_link` from
the temporary file and fails if the final path appeared, then removes the
temporary file and syncs the directory. Destinations without hard-link support
use a checked rename instead.

State lives in `photos-export.json` under the application support directory and
is keyed by UDID and canonical destination root. It commits after publication.
A file published before a crash is adopted by hash on the next run. Unrelated
files and locally edited exports are preserved as conflicts. A changed source
resource is written to a deterministic versioned filename so the earlier file
remains. An ordinary rerun trusts recorded local metadata and reads no media;
`--verify` hashes local and phone content. A SIGINT or SIGTERM token stops before
the next resource, discards the in-flight temporary file, and re-raises the
signal after cleanup so the shell sees 130 or 143.

`src/signal.rs` owns that handler for every command, not only photos pull.
Device-control commands check the shared cancellation token at each step;
a touch is released and the display session is stopped on the way out. A
screenshot is published by rename only after its temporary file is synced,
so an interrupted capture leaves no partial destination. The tunnel's packet
queues, plaintext buffer and client map are capped with explicit drop or reject
policies.

## Photos push (qualified out)

`sync photos pull` is read-only. No supported local protocol publishes assets
into the native Photos library from this CLI. AFC exposes DCIM files and
`PhotoData/Photos.sqlite`, but writing either would bypass Photos and is not a
publishing path. The Photos scripting dictionary can import a file and add it
to an album, but an imported asset gets a new identity: it does not preserve
the phone's original UUIDs, Live Photo pairing, or capture metadata. Apple's
ImageCaptureCore is the supported camera-import interface and needs user
authorization and a device session, so it is not a headless CLI protocol this
tool can own. The repository charter also forbids a companion app, writes into
`DCIM`, edits of the Photos database, and reuse of Music's ATC operations for
photos. The qualification result is therefore to leave push unimplemented;
the archive stays authoritative for files this tool copies off the phone.

## Planning

The source tree is preflighted before any mutation. Whole-file SHA-256 digests,
plus inode, size and nanosecond mtime/ctime, drive a stat cache; `--verify`
bypasses the fast path. Matching is byte-based, never title-based. A renamed
file is adopted from a cached digest when exactly one source file has that
digest; duplicate content is handled as distinct occurrences. The plan covers
adds, changed-file replacements, full metadata projection repairs and removals,
and is computed before the first mutation.

An unchanged source digest does not excuse tag drift: the planner sends a full
`update_track` item for text metadata, but a change in size or duration forces
a single-file replacement so audio facts stay truthful. Playback counters and
incidental database housekeeping are never compared.

`--verify` hashes every in-scope installed audio file, including files already
bound in state, and compares the observed digest with the source digest. A
bound track whose phone bytes changed is replaced; a bound track whose file is
missing is replaced as well. Without `--verify`, the cached installed digest
still stands for bound tracks.

## Transaction

Each bounded batch reserves a pending session in an atomically replaced state
file before mutating the phone. A batch holds at most 400 operation slots; one
slot is reserved for `update_db_info`, a replacement costs two slots, and
additions and repairs precede removals across batches. The loop re-observes and
replans after each batch and stops when no mutations remain; a plan that does
not shrink fails instead of replaying signed bytes.

Within a batch, ATC performs the Ping/Pong and capability handshake, checks the
Media anchor against the observation, derives the signer from the Grappa reply,
stages the metadata and `.cig` through AFC, announces completion, serves asset
requests and waits for `SyncFinished`. The phone gets an owning ATC worker
thread: it answers Pings while AFC uploads occupy the caller, with bounded
command and reply channels and a bounded ancillary-frame queue. Deletes are
signed `delete_track` operations, never file unlinks or database replacement.

Success is recorded only after a fresh catalogue read and installed-asset size
check confirm the batch; the read is retried three times. Metadata may commit
before audio finishes, so the next ordinary run reconciles installed targets,
missing targets and locationless rows from the pending session. Observation
skips catalogue rows whose installed asset is missing and lets the planner
replace them instead of aborting the sync. Cleanup removes this tool's fixed
metadata and signature files, the final and artwork staging names, and the
pre-rename `Airlock/Media/<asset>.<ext>` name derived from the pending target.
Unknown staging files are left alone. A per-UDID `flock` and the narrow AFC
`com.apple.itunes.lock_sync` sequence serialize this tool; they do not exclude
Finder or another host.

SIGINT and SIGTERM are checked before metadata staging, before each asset
request and write, before each completion reply, and before `SyncFinished`.
Cancellation stops before the next mutable step, unwinds the sync lock and
commits the pending record for the next run. A second signal restores the
default disposition and kills the process. Process-crash recovery is the
committed boundary; power-loss fsync of the state directory is not claimed.
Initialization writes no `library-init.json`: no reader exists, and the state
directory is created atomically before use.

New libraries are initialized inside the real sync once their preconditions
hold. Dry runs never initialize. An unreadable or damaged catalogue is an
error, not proof of an empty phone. An anchor mismatch causes observation and
replanning, never an automatic global `Reset`.
