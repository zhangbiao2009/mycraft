# Structure batch 3: models, text, land, names, small duplicates — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Clear every entry in `ARCHITECTURE.md` 五 "现在的例外" that the M15 report put in batch 3, without changing what the game does. That means: `goal`/`menu` stop using `renderer`, `world` stops holding the whole `Map`, `hud` ↔ `text` stops, the models move out of `mobs/`, and host and guest draw mobs through one function. Also fix the confusing names and the small duplicates.

**Architecture:** Only moving and renaming code. Text and colours that rules want shown go to a GPU-free `src/lines.rs`. Flat-shape helpers go to `renderer/flat.rs`. The part of a map that the world needs (seed, terrain, spawn column, placed blocks) becomes `world::Land`. `mobs/model/` becomes `src/model/`, split into shared parts, mobs, weapons and figure. It becomes its own layer above the rules: rules say what is there (poses, arrows), `model` turns that into vertices, and `renderer` uploads them. Last, names and small duplicates.

**Tech Stack:** Rust 2024, wgpu, winit, glam, serde + postcard. No new dependencies.

**Spec:** `docs/notes/structure-M15.md`, findings 8–11 and order item 8. Batch 2's deferrals are in `docs/notes/structure-M15-batch2.md` §9. Of those, only "host and guest draw mobs in two loops" is done here, because it is exception 5 in `ARCHITECTURE.md` 五. The rest stay deferred: `Launcher` owning the renderer, `Player::state`, the long functions, and one source for `measure.py` and `structure.rs`.

## Global Constraints

- Move and rename code only. Game behaviour is unchanged: rules, numbers, the order of a frame, random draws and float operation order all stay the same. Log text changes only where Task 5 says so (the watchdog stage).
- `NET_VERSION` stays 10 and `FORMAT` stays 1. Do not edit these byte pins: `messages_keep_their_bytes`, `datagrams_keep_their_bytes`, `a_save_keeps_its_bytes`. Renaming enum variants is allowed, because postcard writes only the variant index. Variant order stays.
- Comments move with their code and are never deleted. Paths they mention get updated. Comments stay in Chinese, logs in English. Never name another game.
- The suite starts at 853 unit tests plus 3 structure tests. The count never goes down, and tests move with the code they test.
- `ARCHITECTURE.md` changes in the same commit as the structure it describes. That covers the layer table (which `tests/structure.rs` reads), 二, 四, 五 (delete each exception that gets fixed) and 六.
- Run before every commit: `cargo test --quiet`, `cargo clippy --all-targets --quiet -- -D warnings`, `cargo fmt --check`, plus `cargo check --release --quiet`.
- Moved-lines gate for each task: `python3 -I /tmp/claude-1000/s/952560625041/scratchpad/moved_only.py <BASE>`. Every line it prints must be one of:
  - a `use`, `mod` or visibility line;
  - a path in a comment;
  - a signature, call or rename that a step names;
  - a ledger ruling.

## Review Focus

1. **A guest still sees the host's mobs, spores and blasts.** This is after both sides draw through one function. Blasts older than `BLAST_TIME` are not drawn, spores between two frames are interpolated, and a mob missing from the next frame stays at its last pose. The pins are the `net/remote.rs` tests, plus the new test in Task 4 that compares the vertices with a hand-built call.
2. **The autosave writes the same file with the same bytes after it holds the `Map` itself.** The file is `<id>.save`, it carries the same revision, and closing the window saves once more. The pins are `a_save_keeps_its_bytes` and the autosave tests.
3. **Chunks made on worker threads from `Land` are the same as before.** That includes placed blocks that cross chunk borders, placed air that carves the terrain, and flat ground. The pins are the `maps` tests and the loader tests.
4. **Menu and goal text lands in the same pixels.** That covers line width, centring and the two greys. The pins are the `renderer/text.rs` and `hud.rs` tests and the `menu`/`goal` colour tests.
5. **Spawn, respawn and mob spawn columns are the same.** That covers the tree check, the natural-ground check and the column centre. The pins are the `player.rs` spawn tests and `a_spawn_column_needs_natural_ground_and_room_for_the_body`.

---

### Task 1: Text to `src/lines.rs`, flat shapes to `renderer/flat.rs`

**Files:**
- Create: `src/lines.rs`
- Create: `src/renderer/flat.rs`
- Modify: `src/renderer/text.rs`, `src/renderer/hud.rs`, `src/renderer/overlay.rs`, `src/renderer/mod.rs`, `src/goal.rs`, `src/menu.rs`, `src/main.rs`
- Modify: `tests/structure.rs` (`ALLOWED` becomes empty), `ARCHITECTURE.md`

**Interfaces:**
- Produces:
  - `crate::lines::{Line, Align, RED, WHITE, GOLD, GREY}`, with the same fields, builders (`new`, `big`, `centered`, `color`) and values as today.
  - `renderer::flat::{HudVertex, OUTLINE, quad(lo: [f32; 2], hi: [f32; 2]) -> [[f32; 2]; 6], rect(lo, hi, color) -> [HudVertex; 6], pixel_rect(...)}`. Each keeps its current signature and body; `quad` is the corner list from `hud::rect`.
- `text.rs` keeps `Place`, `layout` and `text_vertices`. `Line::width` becomes the private function `text::width(line: &Line) -> u32`, with the same arithmetic.
- `hud.rs`'s private `GREY` (the empty-heart grey, 0.061) becomes `EMPTY_GREY`.

- [ ] **Step 1:** Set `ALLOWED` in `tests/structure.rs` to `&[]`. Run `cargo test --test structure`. Expected: FAIL naming `goal` → `renderer` and `menu` → `renderer`.
- [ ] **Step 2:** Move the types and constants listed above. `goal`/`menu` import from `crate::lines`. `hud` and `text` import from `flat` and no longer from each other: `hud` → `text` stays, `text` → `hud` goes. The crosshair's rect closure in `overlay.rs` calls `flat::quad` with the same `lo`/`hi`.
- [ ] **Step 3:** `ARCHITECTURE.md`:
  - add `lines` to the 底层工具 row;
  - 四 "屏幕上的平面元素" names `lines.rs` and `renderer/flat.rs`;
  - 五: delete exceptions 1 and 3;
  - 六: add both files.
- [ ] **Step 4:** Run the four checks and the moved-lines gate. Expected: all pass, and the structure test passes with an empty `ALLOWED`. Then commit.

### Task 2: `world::Land` — the world holds only the land

**Files:**
- Create: `src/world/land.rs`
- Modify: `src/world/mod.rs`, `src/world/loader.rs`, `src/maps/mod.rs`, `src/maps/builder.rs`, `src/maps/{hills,meadow,arena,castle}.rs`, `src/player.rs`, `src/save.rs`, `src/app/mod.rs`, `src/app/frame.rs`, `src/menu.rs` (test)
- Modify: `ARCHITECTURE.md`

**Interfaces:**
- Produces:
  - `world::land::Land { pub seed: u32, pub terrain: Terrain, pub spawn: IVec2, placed: Placed }`, with `Land::new(seed, terrain, spawn, placed) -> Land` and `Land::generate_chunk(&self, chunk_pos: IVec2) -> Chunk`. The body moves from `Map::generate_chunk`.
  - `world::land::Terrain`, moved from `maps` with `surface_height`.
  - `world::land::Placed`, the type alias moved from `maps/builder.rs` as `pub(crate)`.
  - `world` re-exports `Land` and `Terrain`.
- `World::new(land: Arc<Land>)`, `World::generate(land: Arc<Land>, center, render_distance)` and `World::land(&self) -> &Arc<Land>` replace `map()`.
- `loader::Job::Generate { pos, land: Arc<Land> }`.
- `Map` keeps `id, name, about, revision, monsters, goal` and gains `pub land: Arc<Land>`. It drops `seed`, `terrain`, `spawn` and `placed`. `Map::new` keeps its parameters.
- `maps::hills_with_seed(seed) -> Arc<Land>` (test helper): the hills map's land. The 40 `World::generate(crate::maps::hills_with_seed(SEED), …)` call sites keep their text.
- `save::Autosave::new(saves: Saves, map: Arc<Map>, world: &World, now: Instant)`. The field `id: &'static str` becomes `map: Arc<Map>`, and `fn encode(map: &Map, world: &World)`.
- `app` reads the title, goal, monsters and seed from `self.session.map()` (or the local `map` in `App::new`), never from the world.

- [ ] **Step 1:** Rename the world test `chunks_are_generated_with_the_world_map` to `chunks_are_generated_with_the_world_land` and assert `world.land().seed == seed`. Run `cargo test chunks_are_generated_with_the_world_land`. Expected: FAIL to compile (`no method named land`).
- [ ] **Step 2:** Move as listed, and update each `map.seed`/`map.spawn`/`map.terrain` to `map.land.…`. `home_column` reads `world.land().spawn`.
- [ ] **Step 3:** `ARCHITECTURE.md`:
  - the 地图 row says a map is its land plus the name, goal and monsters;
  - 五: delete exception 2;
  - 六: add `world/land.rs`.
- [ ] **Step 4:** Run the four checks and the moved-lines gate. Expected: pass, including `a_save_keeps_its_bytes` unchanged. Then commit.

### Task 3: `mobs/model/` → `src/model/`, split by what it draws

**Files:**
- Move: `src/mobs/model/figure.rs` → `src/model/figure.rs`
- Split `src/mobs/model/mod.rs` into:
  - `src/model/mod.rs`: the module doc sections 层级变换 and 绕序和背面剔除; `EntityVertex`, `Part`, `BOX_VERTICES`, `parts_vertices`, `box_vertices`, `glowing_cube`, `mix`, `about`, `limb_swing` and its constants.
  - `src/model/mobs.rs`: doc sections 倒下 and 火药桶; the mob, spore and blast colours and constants, `Pose`, `mudling`, `keg`, `mushroom`, `MAX_VERTICES_PER_MOB`, `mob_vertices`, `spore_vertices`, `blast_vertices`, `BLAST_TIME`.
  - `src/model/weapons.rs`: doc sections 剑, 弓 and 箭; their constants and functions, and `ARROW_VERTICES`.
- Modify: every `use crate::mobs::model` and `use super::model` (`arrows`, `body` comment, `renderer/entity.rs`, `renderer/mod.rs`, `net/mod.rs`, `net/track.rs`, `net/remote.rs`, `sound/mod.rs`, `app/frame.rs`, `mobs/mod.rs`, `mobs/mob.rs`), `src/main.rs` (`mod model;`), `ARCHITECTURE.md`

**Interfaces:**
- Paths change from `crate::mobs::model::X` to `crate::model::X`. Mob drawing is `crate::model::mobs::X`, weapons are `crate::model::weapons::X`, and `model` re-exports what outside callers use: `EntityVertex`, `Figure`, `JACKETS`, `figure_vertices`, `hand_vertices`, `arrow_vertices`, `ARROW_VERTICES`, `limb_swing`, `SWING_STRIDE`, `BOX_VERTICES`. Nothing changes signature.
- Each test in the old `tests` module moves to the file holding the code it tests. Shared test helpers go in `model/mod.rs` under `#[cfg(test)] pub(crate) mod testing` only if two files need them.

- [ ] **Step 1:** Do the move. Run `cargo test --test structure`. Expected: FAIL in `every_module_has_a_layer` (`model` has no row).
- [ ] **Step 2:** `ARCHITECTURE.md`:
  - add the row `| 模型（纯函数，有测试） | \`model/\` | 长方体模型 → 顶点：怪物、孢子球、爆炸、武器、箭、人形和手 |` between 声音 and 界面;
  - the 规则 row drops the `mobs/model/` sentence;
  - 四: where a mob's look and the weapons' look go;
  - 五: delete exception 4;
  - 六 for the four files.
- [ ] **Step 3:** Run the four checks and the moved-lines gate. Expected: pass. Then commit.

### Task 4: Rules stop drawing; one mob-drawing function for host and guest

**Files:**
- Modify: `src/body.rs` (gains `limb_swing`, `SWING_STRIDE`, `MAX_SWING`, `MOVING_EPSILON` and their tests), `src/mobs/mob.rs` (gains `Pose`), `src/mobs/mod.rs` (gains `BLAST_TIME`; `vertices` is replaced by `poses`/`blasts`/`spores`), `src/arrows.rs` (`vertices` becomes `shown`), `src/model/{mod,mobs,weapons,figure}.rs`, `src/net/remote.rs`, `src/net/mod.rs`, `src/net/track.rs`, `src/sound/mod.rs`, `src/app/frame.rs`, `src/player.rs` (gains `MAX_PLAYERS`), `tests/structure.rs`, `ARCHITECTURE.md`

**Interfaces:**
- `body::{limb_swing, SWING_STRIDE}`, unchanged signatures.
- `mobs::Pose` (pub, same fields) and `mobs::pose_of` (pub). `mobs::BLAST_TIME: f32 = 0.25`.
- New `Mobs` methods:
  - `Mobs::poses(&self, alpha: f32) -> impl Iterator<Item = Pose> + '_`;
  - `Mobs::blasts(&self) -> impl Iterator<Item = (Vec3, f32)> + '_`;
  - `Mobs::spores(&self, alpha: f32) -> impl Iterator<Item = Vec3> + '_`.
- `Arrows::shown(&self, alpha: f32) -> impl Iterator<Item = (Vec3, Vec3)> + '_` yields (tip, velocity), with the `SHOW_AFTER` filter.
- `model::mobs::vertices(poses: impl Iterator<Item = Pose>, blasts: impl Iterator<Item = (Vec3, f32)>, spores: impl Iterator<Item = Vec3>, out: &mut Vec<EntityVertex>)` draws in the host's order: mobs, then blasts, then spores. `mob_vertices`, `spore_vertices` and `blast_vertices` become private.
- `model::weapons::arrows(shown: impl Iterator<Item = (Vec3, Vec3)>, out: &mut Vec<EntityVertex>)`.
- `Remote::vertices(&self, now, out)` keeps its signature and feeds `model::mobs::vertices`.
- `player::MAX_PLAYERS: usize = 4`. `player::spot` uses `% MAX_PLAYERS`, `JACKETS: [[f32; 3]; MAX_PLAYERS]`, and `net` uses `player::MAX_PLAYERS`.
- `tests/structure.rs`: `model` joins `UPPER`. The `model/` files are also checked: they must not use `app`, `launch`, `net`, `renderer`, `sound`, `wgpu` or `cpal`.

- [ ] **Step 1:** Add `model` to `UPPER`. Run `cargo test --test structure`. Expected: FAIL listing `arrows` and `mobs` → `model`.
- [ ] **Step 2:** Write `the_guest_draws_through_the_same_function_as_the_host` in `net/remote.rs`. Build a `Remote` with one frame holding a mob, a spore and a fresh blast. Assert that `Remote::vertices` equals `model::mobs::vertices` called with the pose from `pose_of`, the blast and the spore. Run it. Expected: FAIL to compile (`model::mobs::vertices` not found).
- [ ] **Step 3:** Move as listed.
  - `app/frame.rs` draws with `model::mobs::vertices(self.mobs.poses(alpha), self.mobs.blasts(), self.mobs.spores(alpha), &mut entities)`, then `model::weapons::arrows` with the two arrow lists chained.
  - The arrows tests count `shown(...)` instead of vertices.
- [ ] **Step 4:** `ARCHITECTURE.md`:
  - rule 3 names `model`;
  - 二: say which part turns state into vertices;
  - 五: delete exception 5;
  - 六.
- [ ] **Step 5:** Run the four checks and the moved-lines gate. Expected: pass. Then commit.

### Task 5: Names that mislead

**Files:** `src/combat.rs`, `src/pvp.rs`, `src/net/remote.rs`, `src/app/input.rs`, `src/mobs/{mod,mob}.rs`, `src/launch.rs`, `src/main.rs`, `src/collision.rs`, `src/camera.rs`, `src/watchdog.rs`, `src/app/chunks.rs`, `src/renderer/{mod,entity}.rs`, `ARCHITECTURE.md`

**Renames and moves:**
- `Swing::Falling`, `Aim::Falling` → `Toppling` (a mob falling over), and `on_a_falling_mob` → `on_a_toppling_mob`. `falling` for the jump-slash keeps its name.
- `mobs::mob::Act` → `MobAct`.
- `launch::Mode` → `launch::Role`, and `Start::mode` → `Start::role`.
- `combat::ATTACK_COOLDOWN` → `SWORD_COOLDOWN`.
- `combat::ray_aabb` → `collision::ray_aabb`, with its tests.
- `camera::yaw_toward(dir: Vec3) -> f32` (`dir.x.atan2(-dir.z)`), next to `heading`; `Mob` uses it.
- `watchdog::Stage::Update` gets a name and log text that say what it covers (read `app/chunks.rs` and `app/frame.rs` for where it is entered).
- The renderer's `mobs` batch → `entities`: `set_mobs` → `set_entities`, `draw_mobs` → `draw_entities`.

- [ ] **Step 1:** Write `yaw_toward_undoes_heading` in `camera.rs`. For yaw in `[-3.0, -1.0, 0.0, 0.5, 2.0, 3.1]`, assert `(yaw_toward(heading(yaw)) - yaw).abs() < 1e-5`. Run it. Expected: FAIL to compile.
- [ ] **Step 2:** Do the renames and moves. Update comments that name the old identifiers.
- [ ] **Step 3:** `ARCHITECTURE.md` 二, 四 (`主线程新的阶段`) and 六 where names appear.
- [ ] **Step 4:** Run the four checks and the moved-lines gate. Expected: pass. Then commit.

### Task 6: Small duplicates

**Files:** `src/world/block.rs`, `src/world/mod.rs`, `src/player.rs`, `src/mobs/{mob,spawn}.rs`, `src/menu.rs`, `src/app/input.rs`, `ARCHITECTURE.md`

**Interfaces:**
- `Block::is_natural_ground(self) -> bool` (`Grass | Dirt | Sand | Stone`) and `Block::is_tree(self) -> bool` (`Leaves | Wood`).
- `world::column_center(column: IVec2, y: f32) -> Vec3` (moved from `player::spawn_column`, same body). `mobs::spawn::spawn_feet` uses it.
- `Mob`'s eye uses `player::eye_above_feet(player.center().with_y(player.min.y))`.
- `menu::digit(key) -> Option<usize>` becomes `pub(crate)`. `app/input.rs` selects a slot with `digit(code).filter(|&slot| slot < Block::HOTBAR.len())` and keeps a compile-time check: `const _: () = assert!(Block::HOTBAR.len() <= 9);`.

- [ ] **Step 1:** Write `natural_ground_and_trees` in `block.rs`. Assert `is_natural_ground` is true for exactly Grass, Dirt, Sand and Stone, and `is_tree` for exactly Leaves and Wood, over every `Block`. Run it. Expected: FAIL to compile.
- [ ] **Step 2:** Replace the duplicates listed above.
- [ ] **Step 3:** `ARCHITECTURE.md` 四 (新按键) and 六.
- [ ] **Step 4:** Run the four checks and the moved-lines gate. Expected: pass. Then commit.
