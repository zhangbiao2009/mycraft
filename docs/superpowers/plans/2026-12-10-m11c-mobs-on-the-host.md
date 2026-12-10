# M11c Mobs on the Host Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Monsters, spores and explosions run only on the host (and alone); the host loads chunks around every player, mobs chase the nearest player and spawn around each one, and guests draw the host's mobs 100 ms behind.

**Architecture:** The loader takes several centres. `Mobs::update` takes a list of `Target`s and reports hurts as `Event::Hurt { id, .. }` instead of hurting a `&mut Player`. Mobs and spores get ids; `Mobs::frame()` builds a serializable `MobsFrame`; the host sends it every 3 physics steps with the events of those steps; the guest keeps frames in `mobs::remote::Remote`, which interpolates by id and releases events at the display time.

**Tech Stack:** Rust, glam, serde + postcard (already approved), wgpu (renderer draw filter only).

**Spec:** `voxel-game-spec.md` — §6 "局域网联机（M11）" bullet group "怪物（M11c）", §7 "### M11c：联机：怪物在主机上".

## Global Constraints

- No new dependencies.
- Chinese comments (explanatory, learning project), English logs and panics.
- Nothing from the network may panic.
- The game loop never blocks on the network.
- `NET_VERSION` = 3; enum variants are appended, never reordered.
- Alone play must behave exactly as before (same spawn RNG sequence with one player).
- Guests are not hurt by mobs and cannot hit them in M11c (M11d).

## Review Focus

- **A guest far from the host**: the host loads that area (meshes included), mobs spawn and walk there, but the host does not draw it. Tests: `two_centers_load_both_squares` (Task 1), `each_player_gets_mobs_spawned_around_them` (Task 2).
- **A mob that dies or despawns between two frames on a guest**: drawn at its last state until the next frame's time, then gone; no event is lost or played twice. Tests: `a_mob_missing_from_the_next_frame_stays_until_then`, `events_are_released_once_at_the_display_time` (Task 3).
- **A guest whose window is hidden for a long time**: frames do not pile up. Test: `at_most_40_frames_are_kept` (Task 3).
- **Players who are dead or flying**: never chased or hit, but still get mobs spawned around them and clear mobs when they respawn. Tests: `a_mob_chases_the_nearest_walking_player`, `a_respawning_player_clears_mobs_near_them_only` (Task 2).
- **The guest loses the host**: it stops drawing the host's mobs and starts running its own. Test: `only_the_host_and_alone_run_mobs` (Task 4).

---

### Task 1: Load around several centres, draw only your own area

**Files:**
- Modify: `src/world/loader.rs`, `src/world/mod.rs` (move `chunk_distance` here, `pub`), `src/renderer/mod.rs`, `src/app.rs`

**Interfaces:**
- Produces: `Loader::unload(&self, world, centers: &[IVec2]) -> Vec<IVec2>`, `Loader::requests(&mut self, world, centers: &[IVec2]) -> Vec<Job>`, `Loader::receive(&mut self, world, centers: &[IVec2], result) -> Received`, `pub fn Loader::mesh_limit(&self) -> i32`; `pub fn world::chunk_distance(a: IVec2, b: IVec2) -> i32`; `Renderer::set_draw_area(&mut self, center: IVec2, radius: i32)`; app `load_chunks(.., centers: &[IVec2])`.

- [ ] **Step 1: Failing tests** in `loader.rs`: `two_centers_load_both_squares` (centres (0,0) and (40,0), R = 2: every chunk within 2 of either is meshed, nothing between them is), `a_chunk_is_kept_while_any_center_is_near` (unload with centres [(0,0), (6,0)] keeps chunk (5,0) meshed), `chunks_near_either_center_come_first` (first requests are the two centre chunks' data). Existing tests pass `&[center]`.
- [ ] **Step 2: Run** `cargo test loader` → compile errors (signatures).
- [ ] **Step 3: Implement**: distance to the nearest centre everywhere; `chunks_to_mesh` takes the union of squares, deduplicated, sorted by (min squared distance to a centre, y, x). Renderer skips meshes with `chunk_distance(pos, center) > radius` once an area is set. App passes `&[self.player.chunk()]` and sets the draw area to (player chunk, `loader.mesh_limit()`) each frame.
- [ ] **Step 4: Run** `cargo test` → all pass; clippy, fmt clean.
- [ ] **Step 5: Commit** "M11c: load around several centres, draw only your own area".

### Task 2: Mobs target several players

**Files:**
- Modify: `src/mobs/mod.rs`, `src/mobs/spore.rs`, `src/app.rs`

**Interfaces:**
- Produces: `pub struct Target { pub id: u8, pub feet: Vec3, pub alive: bool, pub vulnerable: bool }` with `Target::of(id: u8, player: &Player) -> Target`; `Mobs::update(&mut self, world: &World, players: &[Target], dt: f32) -> Vec<Event>`; `Event::Hurt { id: u8, amount: u32, push: Vec3, up: f32 }` (appended); `pub fn apply_hurts(events: &[Event], id: u8, player: &mut Player)`; spore `step(&mut self, targets: &[Aabb], dt, is_solid) -> Fate` with `Fate::HitPlayer { index: usize, dir: Vec3 }`.

- [ ] **Step 1: Failing tests** in `mobs/mod.rs` (existing tests go through a helper `step(mobs, world, player) -> Vec<Event>` = `update(&[Target::of(0, player)])` + `apply_hurts(.., 0, player)`, returning the events without `Hurt`):
  - `a_mob_chases_the_nearest_walking_player` (player 1 at 10 blocks, player 2 at 5 but flying → walks toward 1; then 2 lands → toward 2)
  - `a_mudling_hitting_another_player_reports_their_id` (`Event::Hurt { id: 2, amount: 2, .. }`, the host player untouched)
  - `a_blast_hurts_every_player_in_range` (two players 2 blocks from a keg → two `Hurt`s)
  - `each_player_gets_mobs_spawned_around_them` (two players 300 blocks apart on loaded ground, 10 spawn rounds → mobs within 36 of each)
  - `a_spawn_spot_near_another_player_is_skipped`
  - `mobs_far_from_every_player_despawn_but_near_one_stay`
  - `a_respawning_player_clears_mobs_near_them_only`
  - in `spore.rs`: `a_spore_hits_the_first_player_on_its_way`
- [ ] **Step 2: Run** `cargo test mobs` → compile errors.
- [ ] **Step 3: Implement**: per mob, the target is the nearest vulnerable player by horizontal distance (feet); `Act::Hit` → `Hurt` for that id with the old push rule; spores hit the nearest vulnerable body on the ray; blast → `Hurt` per vulnerable player in range. Spawning: per player in order, mobs within `DESPAWN_DISTANCE` of them `< MAX_MOBS` → `spawn_spot` around them; a spot within `SPAWN_MIN` of another player is skipped. Despawn: farther than `DESPAWN_DISTANCE` from every player, or no mesh. Respawn: per id, dead last step and alive now → remove mobs within `RESPAWN_CLEAR` of that player. App: `update(&world, &[Target::of(session.me(), &player)], dt)` then `apply_hurts`.
- [ ] **Step 4: Run** `cargo test` → all pass.
- [ ] **Step 5: Commit** "M11c: mobs target several players".

### Task 3: Mob ids, frames and the guest's view

**Files:**
- Create: `src/mobs/remote.rs`
- Modify: `src/mobs/mod.rs`, `src/mobs/spore.rs`, `src/net/track.rs` (`pub(crate) fn short_way`)

**Interfaces:**
- Produces: `MobKind` and `Event` derive `Serialize, Deserialize`; `pub struct MobState { pub id: u32, pub kind: MobKind, pub feet: Vec3, pub yaw: f32, pub walked: f32, pub red: bool, pub dying: Option<f32>, pub fuse: Option<f32> }`; `pub struct MobsFrame { pub mobs: Vec<MobState>, pub spores: Vec<(u32, Vec3)>, pub blasts: Vec<(Vec3, f32)>, pub events: Vec<Event> }` (serde, `Default`); `Mobs::frame(&self) -> MobsFrame` (events empty); `remote::Remote` with `push(&mut self, at: Instant, frame: MobsFrame)`, `vertices(&self, now: Instant, out: &mut Vec<EntityVertex>)`, `take_events(&mut self, now: Instant) -> Vec<Event>`, `count(&self, now: Instant) -> usize`; `remote::MAX_FRAMES = 40`.

- [ ] **Step 1: Failing tests**:
  - `ids_are_never_reused` (spawn, kill, spawn → new id)
  - `a_frame_lists_every_mob_spore_and_blast`
  - `the_pose_of_a_state_is_the_mobs_pose` (host drawing unchanged)
  - in `remote.rs`: `a_mob_is_drawn_between_two_frames`, `turning_takes_the_short_way`, `a_mob_missing_from_the_next_frame_stays_until_then`, `a_new_mob_appears_with_its_frame`, `events_are_released_once_at_the_display_time`, `at_most_40_frames_are_kept`
- [ ] **Step 2: Run** `cargo test mobs` → compile errors.
- [ ] **Step 3: Implement**: shared `pose_of(state: &MobState, step: f32) -> Pose` used by `Mob::pose` and `Remote`. `Remote` shows `now − DELAY` (track.rs `DELAY`): frame a = last with `at ≤ shown` (or the first), b = next; mobs and spores of a, lerped toward b's same id (yaw by `short_way`; dying and fuse lerped when both present, else a's; red from a), step = walked difference; blasts of a with age + (shown − a.at), dropped at `BLAST_TIME`. `take_events` empties the events of every frame with `at ≤ shown` and drops frames before a.
- [ ] **Step 4: Run** `cargo test` → all pass.
- [ ] **Step 5: Commit** "M11c: mob ids, frames and the guest's view".

### Task 4: Mob frames on the wire

**Files:**
- Modify: `src/net/protocol.rs`, `src/net/mod.rs`, `src/net/track.rs`, `src/app.rs` (state fields only)

**Interfaces:**
- Consumes: `MobsFrame`, `Remote`, `Event`, `Mobs::frame` (Task 3).
- Produces: `PlayerState { .., pub alive: bool, pub vulnerable: bool }`; `ToGuest::Mobs(MobsFrame)` (appended); `NET_VERSION = 3`; `Session::step(&mut self, me: PlayerState, mobs: &Mobs, events: &[Event])`; `Session::runs_mobs(&self) -> bool`; `Session::me(&self) -> u8`; `Session::remote_players(&self) -> Vec<(u8, PlayerState)>` (host: seats' latest; others: empty); `Session::mob_vertices(&self, now, out)`, `Session::mob_events(&mut self, now) -> Vec<Event>`, `Session::mob_count(&self, now) -> usize`.

- [ ] **Step 1: Failing tests** in `net/mod.rs`: `the_host_sends_mob_frames_to_guests` (host steps 3× with a `Mobs` → guest's `mob_events` after the delay has the passed events), `only_the_host_and_alone_run_mobs` (and a guest that lost the host runs them again), `remote_players_are_the_guests_latest_states`; protocol round-trip for `ToGuest::Mobs`.
- [ ] **Step 2: Run** `cargo test net` → compile errors.
- [ ] **Step 3: Implement**: the host keeps the events of the steps since the last send; every `SEND_EVERY` steps it sends `Players` and, when someone is seated, `Mobs(frame with those events)`; the events are cleared either way. The guest's `poll` pushes `Mobs` into its `Remote`. Track's `between` takes `alive`/`vulnerable` from the earlier state.
- [ ] **Step 4: Run** `cargo test` → all pass.
- [ ] **Step 5: Commit** "M11c: mob frames on the wire".

### Task 5: The game runs mobs on the host and draws them on guests

**Files:**
- Modify: `src/app.rs`, `README.md`, `src/net/mod.rs` (module doc)
- Create: `docs/notes/M11c.md`

**Interfaces:**
- Consumes: everything above.

- [ ] **Step 1: Wire the physics step**: build `me` (with `alive`, `vulnerable`) after `player::update`; targets = `Target::of(me)` + `remote_players`; when `runs_mobs`, `mobs.update` then `apply_hurts` for my id; arrows; then `session.step(me, &mobs, &events)`.
- [ ] **Step 2: Wire loading and drawing**: load centres = my chunk + remote players' chunks; entities from `session.mob_vertices` on a guest, `mobs.vertices` otherwise; the guest plays `session.mob_events(now)` each frame through the same sound/flash code as the host (only the deciding side blows up blocks); F5 on a guest logs `Monsters are switched on and off by the host` and changes nothing; the debug status on a guest counts the remote mobs.
- [ ] **Step 3: Run** `cargo test`, clippy, fmt → clean.
- [ ] **Step 4: Smoke test** (Xephyr :5, scratch cwd): host + guest; mobs spawn on the host; the guest's log shows mob frames arriving (debug count > 0 in the title or a log line); a keg near the guest → both log the explosion; F5 on the guest does nothing, on the host clears both; alone unchanged.
- [ ] **Step 5: Notes and README**: `docs/notes/M11c.md` (Chinese: how to try, who decides, several centres, targets, ids and frames, the guest's view, code map, smoke, pitfalls); README LAN section.
- [ ] **Step 6: Commit** "M11c: monsters live on the host".
