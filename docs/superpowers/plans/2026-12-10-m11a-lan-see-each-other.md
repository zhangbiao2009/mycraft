# M11a：联机——连上，看见彼此走动 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One computer runs `--host`, others run `--join`; everyone sees everyone else's figure (own jacket colour) walking, turning, swinging and drawing, smoothly, over the LAN.

**Architecture:** A new `src/net/` module. `protocol.rs` defines the messages (serde + postcard) and the frame format (4-byte little-endian length + body, empty frame = keepalive). `link.rs` wraps one `TcpStream` in a reader thread and a writer thread joined to the main thread by `mpsc`. `find.rs` finds the host over UDP (probe / answer). `track.rs` buffers another player's states and interpolates them 0.1 s in the past. `net/mod.rs` holds `Mode` (command line) and `Session` (host or guest bookkeeping on the main thread). `app.rs` feeds the session one `PlayerState` per physics step, polls it each frame and draws its figures.

**Tech Stack:** Rust 2024, `std::net` (TCP, UDP), `std::thread` + `std::sync::mpsc`, `serde` 1.0.230 (`derive`), `postcard` 1.2.0 (`default-features = false`, `use-std`), `glam` 0.34.3 with `serde`.

**Spec:** `voxel-game-spec.md` — 第 6 节「局域网联机（M11）」, 第 7 节「M11a：联机：连上，看见彼此走动」, 第 2 节 crate 表, 第 5 节 `net/`.

## Global Constraints

- New dependencies are exactly: `serde = { version = "1.0.230", features = ["derive"] }`, `postcard = { version = "1.2.0", default-features = false, features = ["use-std"] }`, and `glam` gains `features = ["serde"]`. Nothing else.
- No async runtime: threads are `std::thread`, queues are `std::sync::mpsc`.
- Comments and docs in Chinese, explaining the networking ideas (it is a learning project); log messages and panic messages in English.
- Nothing received from the network may panic the program: bad length, undecodable body, EOF → the connection is closed.
- After startup the main thread never waits on the network: it only `try_recv`s and `send`s on channels. `Link` has no blocking `Drop`.
- Port 41730 for both TCP (play) and UDP (find). `NET_VERSION = 1`. Frames over 16 MiB are bad data. Keepalive after 1 s with nothing to send; silent for 5 s = disconnected. Find: probe every 0.5 s to `255.255.255.255:41730` and `127.0.0.1:41730`, give up after 10 s. Handshake timeout 5 s. Send own state every 3 physics steps. Display others 0.1 s in the past. Max 4 players (ids 0–3, host = 0, joiners take the lowest free id).
- Jackets (linear RGB): 0 `[0.71, 0.367, 0.025]` (the existing `JACKET`), 1 `[0.034, 0.188, 0.716]`, 2 `[0.578, 0.032, 0.032]`, 3 `[0.045, 0.352, 0.061]`.
- Discovery datagrams start with the 7 ASCII bytes `mycraft`; anything else is ignored.
- With no arguments the game behaves exactly as before and opens no port.
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` all pass. Binary crate: run tests as `cargo test <filter>`, not `--lib`.

## Review Focus

- **The main thread blocking on a dead peer** (a guest's WiFi drops while the host's cursor is grabbed): nothing on the main thread may join a thread or write a socket; otherwise the watchdog aborts the host after 3 s. Expect: the guest disappears after ≤5 s, the host keeps running.
- **A queued message lost on close** (host refuses a 5th player with `Refused(Full)` then drops the link): the writer thread must drain its queue before shutting the socket. Test: `a_message_sent_just_before_drop_still_arrives` (Task 2).
- **Host and guest on the same computer** (how the smoke test and a single-machine try-out run): the probe goes to both broadcast and 127.0.0.1, two answers may come back; the first one wins and the join succeeds. Test: `two_answers_still_give_one_host` (Task 3).
- **A burst of states with the same timestamp** (a host window un-minimised, a queue drained at once): interpolation between two samples with equal times must not divide by zero or yield NaN. Test: `samples_with_the_same_time_do_not_make_nan` (Task 4).
- **The port already in use** (a second `--host` on the same machine, or another program on 41730): a clear English error and exit code 1, no panic. Test: `hosting_on_a_taken_port_is_an_error` (Task 5).

---

### Task 1: Dependencies and the message format

**Files:**
- Modify: `Cargo.toml`
- Create: `src/net/mod.rs` (only `pub mod protocol;` and the module doc for now), `src/net/protocol.rs`
- Modify: `src/main.rs` (`mod net;`), `src/mobs/model/figure.rs` (`Held` derives `Serialize, Deserialize`)

**Interfaces:**
- Produces (in `net::protocol`):
  - `pub const NET_VERSION: u32 = 1;` `pub const MAX_FRAME: usize = 16 * 1024 * 1024;`
  - `#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] pub struct PlayerState { pub feet: Vec3, pub yaw: f32, pub pitch: f32, pub walked: f32, pub held: Held }`
  - `#[derive(Debug, PartialEq, Serialize, Deserialize)] pub enum ToHost { Hello { version: u32 }, State(PlayerState) }`
  - `#[derive(Debug, PartialEq, Serialize, Deserialize)] pub enum ToGuest { Welcome { id: u8, seed: u32 }, Refused(Refusal), Players(Vec<(u8, PlayerState)>) }`
  - `#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] pub enum Refusal { WrongVersion { host: u32 }, Full }` with `impl Display` (English, for logs).
  - `pub fn write_frame<T: Serialize>(out: &mut impl Write, msg: &T) -> io::Result<()>` — builds length + body in one buffer, one `write_all`.
  - `pub fn write_keepalive(out: &mut impl Write) -> io::Result<()>` — four zero bytes.
  - `pub fn read_frame<T: DeserializeOwned>(input: &mut impl Read) -> io::Result<Option<T>>` — `Ok(None)` for a keepalive; length > `MAX_FRAME` or undecodable body → `ErrorKind::InvalidData`; EOF → the `read_exact` error. Never wraps `input` in a `BufReader` (the handshake hands the same stream to `Link` afterwards).

- [ ] **Step 1: Add the dependencies** exactly as in Global Constraints; `cargo build` must still pass.
- [ ] **Step 2: Write the failing tests** in `protocol.rs`:
  - `hello_is_a_length_then_postcard`: `write_frame(&mut buf, &ToHost::Hello { version: 1 })` → `buf == [2, 0, 0, 0, 0, 1]`.
  - `every_message_comes_back_the_same`: round trip through `write_frame`/`read_frame` for `ToHost::Hello`, `ToHost::State(s)` (with `Held::Bow(Some(0.5))`), `ToGuest::Welcome { id: 2, seed: 2026 }`, `ToGuest::Refused(Refusal::WrongVersion { host: 7 })`, `ToGuest::Refused(Refusal::Full)`, `ToGuest::Players(vec![(0, s), (3, s2)])` (s2 with `Held::Sword(None)`).
  - `a_keepalive_reads_as_none`: `write_keepalive` then `read_frame::<ToHost>` → `Ok(None)`; a message written after it is read next.
  - `a_frame_that_arrives_one_byte_at_a_time_is_whole`: a test `Read` that returns one byte per call → the same message.
  - `a_frame_longer_than_the_limit_is_bad_data`: header `(MAX_FRAME as u32 + 1).to_le_bytes()` → `ErrorKind::InvalidData` (without trying to read the body).
  - `garbage_is_bad_data_not_a_panic`: frame `[3,0,0,0, 0xff,0xff,0xff]` as `ToGuest` → `ErrorKind::InvalidData`.
  - `a_connection_closed_mid_frame_is_an_error`: `[5,0,0,0, 0]` → `Err` with `ErrorKind::UnexpectedEof`.
- [ ] **Step 3: Run** `cargo test net::protocol` — Expected: FAIL (items not defined).
- [ ] **Step 4: Implement** the items above (`postcard::to_stdvec`, `postcard::from_bytes`). Module doc explains the frame layout, why a length prefix (TCP is a byte stream), why little-endian is fixed, and why serde + postcard.
- [ ] **Step 5: Run** `cargo test net::protocol` — Expected: PASS; then `cargo test` — all pass.
- [ ] **Step 6: Commit** `M11a: message format (serde + postcard, length-prefixed frames)`.

### Task 2: One TCP connection with a reader and a writer thread

**Files:**
- Create: `src/net/link.rs`; Modify: `src/net/mod.rs` (`pub mod link;`)

**Interfaces:**
- Consumes: `read_frame`, `write_frame`, `write_keepalive` (Task 1).
- Produces:
  - `pub const KEEPALIVE: Duration = Duration::from_secs(1);` `pub const SILENCE_LIMIT: Duration = Duration::from_secs(5);`
  - `pub struct Received<T> { pub at: Instant, pub msg: T }` — `at` is stamped by the reader thread when the frame is complete.
  - `pub struct Link<Out, In>` with `Out: Serialize + Send + 'static`, `In: DeserializeOwned + Send + 'static`:
    - `pub fn new(stream: TcpStream) -> io::Result<Self>` = `with_timing(stream, KEEPALIVE, SILENCE_LIMIT)`;
    - `pub fn with_timing(stream: TcpStream, keepalive: Duration, silence: Duration) -> io::Result<Self>` — sets `nodelay`, read and write timeouts = `silence`, spawns the two threads;
    - `pub fn send(&self, msg: Out)` — never blocks, ignores a gone writer;
    - `pub fn try_recv(&self) -> Result<Received<In>, TryRecvError>` — `Disconnected` means the connection is over;
    - `pub fn peer(&self) -> SocketAddr` (for logs).
  - Reader thread: loop `read_frame`; `Some` → send `Received`; `None` → continue; error → log at `debug` and return (dropping its sender ends the link). Exits too if the main side has dropped the receiver.
  - Writer thread: loop `recv_timeout(keepalive)`; message → `write_frame`; timeout → `write_keepalive`; channel disconnected (main dropped the `Link`) → after the queue is drained, `shutdown(Both)` and return; write error → `shutdown(Both)` and return. The shutdown wakes the reader.
  - No `Drop` impl: dropping a `Link` only drops its sender; the threads finish on their own.

- [ ] **Step 1: Write the failing tests** (real sockets on `127.0.0.1:0`; a helper makes a connected pair `Link<ToGuest, ToHost>` / `Link<ToHost, ToGuest>`; waits poll `try_recv` with a 2 s deadline):
  - `messages_go_both_ways_in_order`: guest sends `Hello{1}` then `State(s)`; host receives both in order, `at` non-decreasing; host sends `Welcome`, guest receives it.
  - `closing_one_end_disconnects_the_other`: drop the guest link → host `try_recv` reaches `Disconnected`.
  - `a_silent_peer_is_disconnected`: host link `with_timing(_, 50 ms, 300 ms)`, the other end a raw `TcpStream` that never writes → `Disconnected` between 250 ms and 2 s.
  - `keepalives_keep_an_idle_link_open`: both ends `with_timing(_, 50 ms, 300 ms)`, nothing sent for 1 s → still `Empty`, then a message still arrives.
  - `a_message_sent_just_before_drop_still_arrives`: host link sends `Refused(Full)` and is dropped at once → guest receives `Refused(Full)` and then `Disconnected`.
  - `garbage_from_the_peer_disconnects_without_a_panic`: raw stream writes `[3,0,0,0,0xff,0xff,0xff]` → host link reaches `Disconnected`.
- [ ] **Step 2: Run** `cargo test net::link` — Expected: FAIL.
- [ ] **Step 3: Implement** `Link`. Module doc explains why two threads, the keepalive and silence rules, why no blocking `Drop` (watchdog), and the drain-then-shutdown order.
- [ ] **Step 4: Run** `cargo test net::link` — Expected: PASS; then `cargo test`.
- [ ] **Step 5: Commit** `M11a: a TCP link with reader and writer threads, keepalive and timeout`.

### Task 3: Finding the host over UDP

**Files:**
- Create: `src/net/find.rs`; Modify: `src/net/mod.rs` (`pub mod find;`)

**Interfaces:**
- Produces:
  - `pub const MAGIC: [u8; 7] = *b"mycraft";` `pub const PROBE_EVERY: Duration = Duration::from_millis(500);`
  - `#[derive(Debug, PartialEq, Serialize, Deserialize)] pub enum Find { Probe, Answer { port: u16 } }`
  - `pub fn encode(msg: &Find) -> Vec<u8>` (MAGIC + postcard) and `pub fn decode(bytes: &[u8]) -> Option<Find>` (`None` when the magic is wrong or the rest does not decode).
  - `pub struct Answerer` — `pub fn start(socket: UdpSocket, game_port: u16) -> io::Result<Answerer>`: a thread answers every `Probe` with `Answer { port: game_port }` sent to the probe's source address; read timeout 200 ms to notice a stop flag; `Drop` sets the flag and joins (≤ 200 ms, only at shutdown / in tests).
  - `pub fn find_host(targets: &[SocketAddr], timeout: Duration) -> io::Result<Option<SocketAddr>>` — binds `0.0.0.0:0`, `set_broadcast(true)`; every `PROBE_EVERY` sends a probe to each target (a failed send is logged at `debug` and skipped, it does not end the search); the first valid `Answer` gives `Some(SocketAddr::new(source_ip, port))`; `Ok(None)` after `timeout`.

- [ ] **Step 1: Write the failing tests**:
  - `a_datagram_starts_with_the_magic`: `encode(&Find::Probe)` starts with `b"mycraft"`; `decode(&encode(&m)) == Some(m)` for both variants.
  - `a_datagram_without_the_magic_is_ignored`: `decode(b"hello")`, `decode(b"mycraf")`, `decode(&[b"mycraft".as_slice(), &[0xff, 0xff]].concat())` → `None`.
  - `the_host_is_found_on_this_computer`: `Answerer::start` on `127.0.0.1:0` with game port 4242 → `find_host(&[answerer_addr], 2 s)` → `Some(127.0.0.1:4242)`.
  - `two_answers_still_give_one_host`: two answerers (ports 4242, 4343), both targets → `Some` of one of them.
  - `stray_datagrams_do_not_count_as_an_answer`: a fake "host" socket that replies `b"nonsense"` to everything → `find_host(&[fake], 700 ms)` → `Ok(None)`.
  - `no_host_means_none_after_the_timeout`: target a bound-but-silent UDP socket → `Ok(None)`, elapsed between 600 ms and 2 s for a 700 ms timeout.
- [ ] **Step 2: Run** `cargo test net::find` — Expected: FAIL.
- [ ] **Step 3: Implement.** Module doc explains UDP vs TCP, broadcast, why 127.0.0.1 is also probed, why a magic.
- [ ] **Step 4: Run** `cargo test net::find` — Expected: PASS; then `cargo test`.
- [ ] **Step 5: Commit** `M11a: find the host on the LAN over UDP`.

### Task 4: Jackets and drawing another player smoothly

**Files:**
- Modify: `src/mobs/model/figure.rs` (`Figure` gains `pub jacket: [f32; 3]`; `pub const JACKETS: [[f32; 3]; 4]`, `JACKETS[0]` is the old `JACKET`; `body_parts`/`right_arm_parts` use the figure's jacket), `src/mobs/model/mod.rs` (re-export `JACKETS`), `src/app.rs` (own figure: `jacket: JACKETS[0]` for now)
- Create: `src/net/track.rs`; Modify: `src/net/mod.rs` (`pub mod track;`)

**Interfaces:**
- Consumes: `PlayerState` (Task 1), `Figure`, `limb_swing`, `JACKETS`.
- Produces:
  - `pub const DELAY: Duration = Duration::from_millis(100);` `const MAX_SAMPLES: usize = 32;`
  - `#[derive(Default)] pub struct Track` — `pub fn push(&mut self, at: Instant, state: PlayerState)` (keeps the newest `MAX_SAMPLES`), `pub fn figure(&self, now: Instant, jacket: [f32; 3]) -> Option<Figure>` (`None` while empty).
  - Sampling at `now − DELAY` per the spec's 画别人: between `a` (last sample at or before) and `b` (next): `u = (t − a.at) / (b.at − a.at)`, `u = 1` when the times are equal; `feet`, `walked`, `pitch` lerp; yaw through the short way; `held` lerps only when both are the same weapon with `Some` progress, else `a.held`; past the newest → newest with no step; before the oldest → oldest with no step. `swing = limb_swing(walked, b.walked − a.walked)`; `camera_back = f32::INFINITY` (always draw the head).

- [ ] **Step 1: Write the failing tests**:
  - in `figure.rs`: `the_four_jackets_differ_and_the_first_is_the_old_one` (`JACKETS[0] == [0.71, 0.367, 0.025]`, all four pairwise different); `the_figure_wears_its_jacket` (a figure with `JACKETS[2]` writes vertices whose colour is the one `parts_vertices` produces for `JACKETS[2]`, and none for `JACKETS[0]`).
  - in `track.rs` (times built from one `Instant` base):
    - `an_empty_track_draws_nothing`;
    - `halfway_between_two_states_is_halfway`: states at base and base+50 ms, feet x 0 → 1, pitch 0 → 0.2; `figure(base + 125 ms)` → feet.x ≈ 0.5, pitch ≈ 0.1;
    - `yaw_turns_the_short_way`: yaw 350° → 10° (radians), halfway → ≈ 0° (mod 2π), not 180°;
    - `past_the_newest_state_it_stands_still`: `figure(newest + 1 s)` → newest feet, swing 0;
    - `before_the_oldest_state_it_uses_the_oldest`;
    - `walking_swings_the_limbs_standing_does_not`: walked 0.25 → 0.75 → swing ≠ 0 halfway; walked unchanged → swing 0;
    - `a_swing_in_progress_is_interpolated`: `Sword(Some(0.2))` → `Sword(Some(0.6))` halfway → `Sword(Some(≈0.4))`; `Sword(None)` → `Sword(Some(0.6))` → `Sword(None)`; `Sword(Some(0.2))` → `Bow(Some(0.6))` → `Sword(Some(0.2))`;
    - `samples_with_the_same_time_do_not_make_nan`: two samples at the same instant → finite feet equal to the second;
    - `only_the_newest_samples_are_kept`: push 40 → oldest kept is #8.
- [ ] **Step 2: Run** `cargo test track` and `cargo test model::figure` — Expected: FAIL.
- [ ] **Step 3: Implement.** Module doc of `track.rs` explains the 0.1 s delay (two 20 Hz updates' worth) and ties it to the fixed-timestep `alpha` idea.
- [ ] **Step 4: Run** the same filters — Expected: PASS; then `cargo test`.
- [ ] **Step 5: Commit** `M11a: four jackets; interpolate other players 0.1 s behind`.

### Task 5: The session — command line, host, guest

**Files:**
- Modify: `src/net/mod.rs`

**Interfaces:**
- Consumes: Tasks 1–4.
- Produces:
  - `pub const PORT: u16 = 41730;` `pub const MAX_PLAYERS: usize = JACKETS.len();` `const SEND_EVERY: u32 = 3;` `const FIND_TIMEOUT: Duration = 10 s;` `const HANDSHAKE_TIMEOUT: Duration = 5 s;`
  - `#[derive(Debug, PartialEq)] pub enum Mode { Alone, Host, Join(Option<SocketAddr>) }` and `pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Mode, String>` (args without the program name; `Err` holds an English usage line). `--join` takes an optional next argument: an IPv4 address (port `PORT`) or `address:port`.
  - `#[derive(Debug)] pub enum JoinError { NotFound, Io(io::Error), Refused(Refusal), Unexpected }` with `Display`.
  - `fn bind_host(addr: SocketAddr) -> io::Result<(TcpListener, UdpSocket)>` — both on the same address and port.
  - `pub struct Session` with:
    - `pub fn alone(seed: u32) -> Session` (id 0, nothing networked);
    - `pub fn host(seed: u32) -> io::Result<Session>` = `bind_host(0.0.0.0:PORT)` then `host_on`;
    - `pub fn host_on(seed: u32, listener: TcpListener, finder: UdpSocket) -> io::Result<Session>` — starts the `Answerer` (game port = `listener.local_addr()?.port()`) and an accept thread. The accept thread, per connection: read `Hello` with a `HANDSHAKE_TIMEOUT` read timeout (a non-`Hello` or an error drops the connection); wrong version → `write_frame(Refused(WrongVersion { host: NET_VERSION }))` and drop, log `info`; else `Link::new` and send the link to the main side. The thread is detached; it returns when sending to a dropped main side fails;
    - `pub fn join(target: Option<SocketAddr>) -> Result<Session, JoinError>` — `None` → `find_host(&[255.255.255.255:PORT, 127.0.0.1:PORT], FIND_TIMEOUT)`, `NotFound` if none; then `connect(addr)`;
    - `pub fn connect(addr: SocketAddr) -> Result<Session, JoinError>` — `connect_timeout(HANDSHAKE_TIMEOUT)`, read timeout `HANDSHAKE_TIMEOUT`, `write_frame(Hello { NET_VERSION })`, `read_frame` skipping keepalives until `Welcome` (→ guest session with that id and seed) or `Refused` (→ `JoinError::Refused`); anything else → `Unexpected`; then `Link::new(stream)`;
    - `pub fn me(&self) -> u8`, `pub fn seed(&self) -> u32`;
    - `pub fn step(&mut self, me: PlayerState)` — call once per physics step; every `SEND_EVERY`th call: guest sends `State(me)`; host sends each seated guest `Players` = `(0, me)` plus every other seat's latest state (never the recipient's own, never a seat with no state yet);
    - `pub fn poll(&mut self)` — host: seat each arrived link at the lowest free id 1..=3 and send `Welcome { id, seed }` (log `info` "Player {id} joined from {addr}"), or send `Refused(Full)` and drop it; drain each seat (`State` → latest + track; other messages ignored); a disconnected seat is freed (log `info` "Player {id} left"). Guest: drain the link; `Players(list)` → push into each id's track, drop tracks not in the list (log joins / leaves at `info`); disconnected → log `warn` "Lost the connection to the host; playing alone", drop the link, clear the tracks.
    - `pub fn figures(&self, now: Instant, out: &mut Vec<EntityVertex>)` — every tracked player's `Track::figure(now, JACKETS[id])` → `figure_vertices`.

- [ ] **Step 1: Write the failing tests** (in-process, `127.0.0.1:0`; a helper `host_for_test()` → `(Session, SocketAddr)`; a helper that runs `Session::connect` on a thread while polling the host until it returns; waits are polling loops with a 2 s deadline):
  - `parse_args`: `no_arguments_is_alone`; `host_and_join` (`--host` → `Host`, `--join` → `Join(None)`, `--join 192.168.1.5` → `Join(Some(192.168.1.5:41730))`, `--join 192.168.1.5:5000` → port 5000); `unknown_arguments_are_an_error` (`--hots`, `--join nonsense`, `--host extra` → `Err`).
  - `a_guest_gets_the_next_id_and_the_seed`: first guest → `me() == 1`, `seed() == 77`; second → 2.
  - `a_fifth_player_is_turned_away`: three guests seated, the fourth `connect` → `Err(JoinError::Refused(Refusal::Full))`.
  - `a_wrong_version_is_turned_away`: raw stream writes `Hello { version: NET_VERSION + 1 }` → reads `Refused(WrongVersion { host: NET_VERSION })`.
  - `the_guest_sees_the_host_walk`: after three host `step`s with feet (5,70,5) and guest `poll`s → the guest draws one figure (non-empty vertices from `figures(now + 1 s)`), and the host's figure list is empty before the guest has sent a state.
  - `the_host_sees_the_guest_and_relays_it`: two guests; guest 1 steps three times; host polls and steps three times; guest 2 polls → guest 2 tracks ids {0, 1}; guest 1 tracks only {0} (never itself).
  - `a_guest_that_leaves_frees_its_id`: guest 1 dropped → host polls until the seat is free → the next guest gets id 1; the remaining guest's next `Players` no longer lists 1 and its track is gone.
  - `losing_the_host_leaves_the_guest_alone`: drop the host session → guest polls until it has no link and no tracks; `step` afterwards does not panic.
  - `hosting_on_a_taken_port_is_an_error`: `bind_host` on a port already held by a `TcpListener` → `Err`.
- [ ] **Step 2: Run** `cargo test net::tests` — Expected: FAIL.
- [ ] **Step 3: Implement** `Mode`, `parse_args`, `JoinError`, `bind_host`, `Session`. Module doc: who decides what (host-authoritative, each player moves themselves), the startup sequence, the seat / jacket rule, what M11a leaves for M11b–M11e.
- [ ] **Step 4: Run** `cargo test net` — Expected: PASS; then `cargo test`.
- [ ] **Step 5: Commit** `M11a: host and guest sessions`.

### Task 6: Wiring into the game, docs, smoke test

**Files:**
- Modify: `src/main.rs` (parse args, build the `Session` before `App::new`, exit 2 on a usage error and 1 on a host/join error, logging in English; `WORLD_SEED` moves here from `app.rs` and is the seed for alone/host), `src/app.rs` (`App::new(heartbeat, session)`; world and mobs from `session.seed()`; a `fn held(weapon, &sword, &bow) -> Held` helper used by both the hand/figure code and the state; one `session.step(state)` per physics step right after `player::update`; `session.poll()` once per frame before drawing; `session.figures(now, &mut entities)` after the arrows; own figure `jacket: JACKETS[session.me() as usize]`)
- Create: `docs/notes/M11a.md` (Chinese notes); Modify: `README.md` (how to host and join, port 41730, firewall / macOS local-network prompt)

- [ ] **Step 1: Wire it up.** No new logic beyond the calls above; the existing suite must stay green: `cargo test`.
- [ ] **Step 2: Checks**: `cargo build --release`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` — Expected: clean.
- [ ] **Step 3: Smoke test in Xephyr :5**: two instances, each with its own scratch cwd: `--host`, then `--join` (discovery). Expected in the logs: the guest finds and joins as player 1; the host logs "Player 1 joined"; drive the guest forward with xdotool and screenshot the host: a blue-jacketed figure is visible; stop the guest → host logs "Player 1 left"; restart a guest, stop the host → the guest logs the warning and keeps running. Also: `--join` with no host exits after ~10 s with the not-found error; `--hots` exits 2 with the usage line; no arguments behaves as before.
- [ ] **Step 4: Notes and README.** `docs/notes/M11a.md`: TCP vs UDP, the frame format with the byte example, threads and channels, keepalive / silence, discovery, interpolation, the files table, smoke results, pitfalls met.
- [ ] **Step 5: Commit** `M11a: play together on the LAN — see each other walk`.
