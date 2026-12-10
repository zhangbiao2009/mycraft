# M11b：联机——一起挖、一起盖 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Block changes are decided by the host: the host (and a lone player) change blocks at once and tell every guest; a guest asks the host and waits for the answer; a late joiner first receives every earlier change.

**Architecture:** `World::set_block` works in any chunk (unloaded ones only record the edit), `World::blast` lists the cells an explosion removes, `World::edits` lists every change. `net::protocol` gains `Edits` (a batch of `BlockChange` plus "noisy") sent both ways. `Session` gains `propose` (alone/host: "go ahead"; guest: send to host), `share` (host: tell every guest) and `poll(&World) -> Vec<Edits>` (host: guests' requests; guest: host's decisions; seating sends the catch-up). `app.rs` routes every dig, place, explosion and received batch through one path, collects the chunks to remesh in a set and remeshes them once per frame before drawing.

**Tech Stack:** Rust 2024, serde + postcard (already in), no new dependencies.

**Spec:** `voxel-game-spec.md` — 第 6 节「局域网联机（M11）」的"方块（M11b）", 第 7 节「M11b：联机：一起挖、一起盖」.

## Global Constraints

- No new dependencies. Comments in Chinese (learning project), logs and panics in English.
- `NET_VERSION = 2`. Catch-up batches hold at most 4096 changes (`CATCH_UP_BATCH`).
- The main thread never waits on the network. Nothing from the network may panic (out-of-range y is ignored by `set_block`).
- With no arguments the game behaves exactly as before (digging, placing and explosions look and sound the same).
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` pass. Run tests as `cargo test <filter>`.

## Review Focus

- **Two players placing into the same cell in the same instant**: everyone must end with the same block (the one that reached the host last). Covered by ordering: guests never change blocks on their own; `share` goes to every guest including the asker.
- **A guest building far from the host** (host has no data for that chunk): the host records the edit and shows it when it walks there. Test: `an_edit_in_a_chunk_without_data_shows_when_it_is_generated` (Task 1).
- **A late joiner after a lot of digging/explosions** (thousands of edits): catch-up split into batches, every edit arrives. Test: `the_catch_up_comes_in_batches_of_4096` (Task 3).
- **The host minimised while guests dig**: requests are still applied and shared; meshes rebuild when the window is visible. Test: `a_hidden_host_still_answers_requests` (Task 3) + app wiring in Task 4.
- **A guest that lost the host** keeps playing alone and digs normally again. Test: `a_guest_that_lost_the_host_decides_blocks_itself` (Task 3).

---

### Task 1: The world takes edits anywhere

**Files:** Modify `src/world/mod.rs`, `src/world/block.rs` (Block derives `Serialize, Deserialize`), callers of `set_block` in tests (`src/player.rs`, `src/mobs/mod.rs`, `src/world/loader.rs`) only if they use the return value.

**Interfaces (produces):**
- `#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)] pub struct BlockChange { pub pos: IVec3, pub block: Block }` in `world`.
- `#[derive(Debug, PartialEq)] pub struct Edited { pub old: Option<Block>, pub dirty: Vec<IVec2> }`.
- `pub fn set_block(&mut self, pos: IVec3, block: Block) -> Option<Edited>` — `None` when y is outside 0..128 or the cell already holds `block`. Records the edit always; changes the data (new version) when the chunk has data; `old` is `None` without data; `dirty` = this chunk if meshed + face neighbours in other chunks that are meshed.
- `pub fn blast(&self, center: Vec3, radius: f32) -> Vec<IVec3>` — loaded (meshed) non-air cells whose centres are within `radius`. Replaces `explode`.
- `pub fn edits(&self) -> impl Iterator<Item = BlockChange> + '_` — every recorded edit in world coordinates.

- [ ] Step 1: Tests: update `set_block_changes_the_block_and_reports_its_chunk`, `editing_a_block_on_a_chunk_border_also_reports_the_neighbors`, `neighbors_without_a_mesh_are_not_reported` to `Edited`; replace `blocks_outside_the_height_range_or_the_meshed_area_cannot_be_set` with `blocks_outside_the_height_range_cannot_be_set` and `a_chunk_with_data_but_no_mesh_has_its_data_changed` (ring cell (32, DEEP, 0) → `Some(Edited { old: Some(Stone), dirty: vec![(1,0)] })`, data is Air, version changed); add `an_edit_in_a_chunk_without_data_shows_when_it_is_generated` ((100, 60, 0) → `old: None, dirty: []`; after `insert_chunk(generate_chunk(..))` the data has it), `setting_a_block_to_what_it_already_is_changes_nothing` (None, version unchanged, not in `edits()`), `edits_lists_every_change_in_world_coordinates` (a change at (-3, DEEP, 20) comes back with that position); turn the explode tests into `a_blast_lists_the_solid_cells_within_3_of_its_centre` (123 cells, contains (11,DEEP,8), not (12,DEEP,8) nor (10,DEEP+2,10)), `a_blast_skips_unloaded_chunks_and_rows_outside_the_world`, `a_blast_where_everything_is_air_lists_nothing`. Drop the corner-dedupe test (deduping moves to the app's set).
- [ ] Step 2: Run `cargo test world::` — FAIL (compile: `Edited`, `blast`, `edits` missing).
- [ ] Step 3: Implement.
- [ ] Step 4: `cargo test world::` and `cargo test` — PASS (app.rs adapted minimally so it compiles: `edit_block` uses `Edited`, `explode` uses `blast` + `set_block`).
- [ ] Step 5: Commit "M11b: the world takes edits anywhere".

### Task 2: Messages, sounds and placing next to others

**Files:** `src/net/protocol.rs`, `src/sound/mod.rs`, `src/player.rs`.

**Interfaces (produces):**
- `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct Edits { pub changes: Vec<BlockChange>, pub noisy: bool }` with `Edits::one(change) -> Edits` (noisy) and `Edits::quiet(changes: Vec<BlockChange>) -> Edits`.
- `ToHost::Blocks(Edits)`, `ToGuest::Blocks(Edits)` (appended after the existing variants); `NET_VERSION = 2`.
- `sound::edit_sound(old: Option<Block>, new: Block) -> Option<Sound>` — new Air: `old.map(dig_sound)`; otherwise `Some(Sound::Place)`.
- `player::body_at(feet: Vec3) -> Aabb` — a player-sized box; `place_target(world, hit, bodies: &[Aabb])`.

- [ ] Step 1: Tests: `every_message_comes_back_the_same` gains `ToHost::Blocks(Edits::one(..))` and `ToGuest::Blocks(Edits::quiet(vec![..2 changes]))`; `edit_sound_digs_by_material_places_with_a_thud_and_is_silent_without_data`; `a_body_at_the_feet_is_the_players_own_box` (`body_at(p.feet()) == p.aabb()`); `a_block_cannot_go_inside_someone_else` (hole free for me, occupied by another body → `OverlapsPlayer`); existing placement tests pass `&[aabb]`.
- [ ] Step 2: Run — FAIL (compile).
- [ ] Step 3: Implement.
- [ ] Step 4: `cargo test` — PASS.
- [ ] Step 5: Commit "M11b: edits on the wire, the sound of an edit, bodies in the way".

### Task 3: The session routes edits

**Files:** `src/net/mod.rs`.

**Interfaces (produces):**
- `pub fn propose(&self, edits: Edits) -> Option<Edits>` — alone/host: `Some(edits)` (caller applies, then `share`s what changed); guest: sends `ToHost::Blocks`, `None`.
- `pub fn share(&self, edits: &Edits)` — host: `ToGuest::Blocks` to every seat (nothing when `changes` is empty); otherwise nothing.
- `pub fn poll(&mut self, world: &World) -> Vec<Edits>` — host: seats arrivals (Welcome, then `world.edits()` in batches of `CATCH_UP_BATCH = 4096`, quiet) and returns the guests' `Blocks` in arrival order; guest: returns the host's `Blocks`; alone: empty.
- `pub fn idle(&mut self, now: Instant) -> Option<Instant>` — no longer polls (the app polls, then calls `idle`).
- `pub fn others_feet(&self, now: Instant) -> Vec<Vec3>` — where the others are drawn this frame.

- [ ] Step 1: Tests (existing helpers pass `&World::new(77)` to `poll`; the hidden-host tests call `poll` then `idle`): `alone_and_the_host_decide_blocks_themselves`, `a_guest_asks_the_host_instead_of_changing_blocks`, `what_the_host_shares_reaches_every_guest`, `a_new_guest_first_gets_every_earlier_change`, `the_catch_up_comes_in_batches_of_4096` (5000 edits → batches 4096 + 904, all quiet), `a_hidden_host_still_answers_requests`, `a_guest_that_lost_the_host_decides_blocks_itself`, `others_feet_are_where_they_are_drawn`.
- [ ] Step 2: Run `cargo test net::` — FAIL (compile).
- [ ] Step 3: Implement.
- [ ] Step 4: `cargo test` — PASS.
- [ ] Step 5: Commit "M11b: the session routes block edits through the host".

### Task 4: The game digs and builds together

**Files:** `src/app.rs`, `README.md`, `docs/notes/M11b.md`.

- `App` gains `dirty: HashSet<IVec2>` (chunks to remesh before the next frame is drawn).
- Free functions (field borrows, `renderer` stays borrowed in `window_event`):
  - `apply_edits(world, audio, dirty, edits: &Edits) -> Edits` — `set_block` each change, add `dirty`, noisy: `edit_sound` at the block centre and the "Dug X at P" / "Placed X at P" info log; returns the changes that changed something (same `noisy`).
  - `change_blocks(session, world, audio, dirty, edits)` — `propose`, then apply and `share`.
  - `receive(session, world, audio, dirty)` — `poll`, apply and `share` each batch.
- Dig, place (bodies = own + `body_at` of `others_feet(now)`), and explosions (`blast` → `Edits::quiet`) go through `change_blocks`. `receive` runs at the start of each frame and in `about_to_wait` while paused (then `idle`). The dirty chunks still meshed are remeshed with `remesh_now` after `load_chunks`, once per frame.
- [ ] Step 1: Wire it; `cargo build`, `cargo test`, clippy, fmt clean.
- [ ] Step 2: README (LAN section: digging together, late joiners), notes `docs/notes/M11b.md` (Chinese).
- [ ] Step 3: Smoke in Xephyr :5: host + guest: guest digs and places → host log has "Dug"/"Placed" and the guest's log too (after the host's answer); a second guest joining later logs the catch-up; alone digging still works.
- [ ] Step 4: Commit "M11b: dig and build together".
