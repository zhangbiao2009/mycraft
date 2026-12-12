# Structure batch 2: split the three big files — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Split `app.rs`, `mobs/mod.rs` and the startup part of `net/mod.rs` so each file does one job, and remove the `pvp ↔ net`, `mobs ↔ net` and `maps ↔ mobs` two-way references, without changing what the game does.

**Architecture:** Only moving code. First the two types that cause two-way references move: `Held` goes to `combat.rs`, `PlayerState` goes to `player.rs`, and `mobs/remote.rs` goes to `net/`. Then startup gathers in `launch.rs`. `mobs/mod.rs` becomes kind/mob/spawn, and the spawn settings come over from `maps`. `app.rs` becomes `app/`, with one named method per phase of a frame. Last, a structure test fixes the layer rules and the file sizes in place.

**Tech Stack:** Rust 2024, wgpu, winit, glam, serde + postcard. No new dependencies.

**Spec:** `docs/notes/structure-M15.md`. Findings 1, 4 and 5; order section 五, items 5–7; the structure test promised at the end of 五. `Held` → `combat.rs` comes from finding 8. It is done here only because `PlayerState` cannot move to `player.rs` without it. The layer table and the rules are in `ARCHITECTURE.md`.

## Global Constraints

- Move code only. Game behaviour is unchanged: no change to rules, numbers, log text or the order things happen in.
- `NET_VERSION` stays 10 (`src/net/protocol.rs`) and `FORMAT` stays 1 (`src/save.rs`).
- Do not edit `messages_keep_their_bytes`, `datagrams_keep_their_bytes` or `a_save_keeps_its_bytes`. They must still pass, because postcard reads only the order of the fields, not the module path.
- Serialized enums (`Held`, `MobKind`, …) keep their members in the same order.
- Comments are part of the project. They move with their code and are never deleted. When code moves, update the path a comment mentions. Comments stay in Chinese and logs stay in English.
- Keep these orders exactly:
  - the phases of a frame;
  - the steps inside the fixed-step physics loop;
  - mob random-number draws;
  - float operations (for example `knockback(dir, S) * draw`).
- Never name another game. Never block the game loop on the network.
- The suite starts at 852 tests. The count never goes down; tests move with the code they test.
- When the structure changes, `ARCHITECTURE.md` changes in the same commit: the layer table, 三 (where the wire and save types live), 四 (where things go), 五 (exceptions: delete each one that gets fixed) and 六 (what each file does).
- The three checks run before every commit:
  ```sh
  cargo test --quiet
  cargo clippy --all-targets --quiet -- -D warnings
  cargo fmt --check
  ```
- Moved-lines gate for each task: `python3 -I /tmp/claude-1000/s/952560625041/scratchpad/moved_only.py <BASE>` (written in Task 1, step 1). It compares the trimmed lines of `src/` at BASE with the working tree, as two multisets. It prints the lines that disappeared and the lines that appeared, ignoring blank lines. Each line it prints must be one of these:
  - a `use`, `mod` or `pub use` line;
  - a visibility change (`pub(super)`, `pub(crate)`);
  - a path inside a comment;
  - a new function signature or call that a step of this plan names;
  - a change recorded in the ledger as a ruling.

## Review Focus

1. **Every startup path opens exactly one window.** The paths are: no arguments (menu), `--map X`, `--map X --host`, `--join`, and `--join ADDR`. Bad arguments still exit with code 2. A busy port or a failed join still exits with code 1. In Task 3, `Launcher` starts opening the game's window instead of `App`.
2. **The order of a frame after the `app/` split stays the same.** The order is: network in → physics steps → host events and autosave → flash, blast and mob events → goal → hand animation → chunks → camera and listener → draw → heartbeat. Two places are fragile:
   - the autosave check sits between taking the host's events and using them;
   - `mob_events.extend(from_host)` comes after the blast's block edits.
3. **Mob updates and random draws stay in the same order after `update` is split.** This covers spawn and nest timers, despawning, each mob's step, blasts and spores. The test that pins it is the characterization test in Task 4, step 1.
4. **The guest still sees the host's mobs the same way after `remote.rs` moves to `net/`.** That means the same 0.1 s delay, the same poses and the same aim at a drawn mob. The tests that pin it are the existing `remote` tests, which move with the file.
5. **The window being hidden or the renderer missing behaves the same.** Autosave still runs while the window is hidden. A frame that borrows the renderer always puts it back. The tests that pin it are `autosave_runs_while_the_window_is_hidden` and the check in Task 5, step 4 that `self.renderer` is not used inside the frame phases.

---

### Task 1: `Held` to `combat.rs`, `PlayerState` to `player.rs`

**Files:**
- Modify: `src/combat.rs` (gains `Held`)
- Modify: `src/mobs/model/figure.rs` (loses `Held`; `use crate::combat::Held`)
- Modify: `src/mobs/model/mod.rs:85` (re-export without `Held`)
- Modify: `src/player.rs` (gains `PlayerState`)
- Modify: `src/net/protocol.rs` (loses `PlayerState`; adds `pub use crate::player::PlayerState;`)
- Modify: imports in `src/net/track.rs`, `src/pvp.rs`, and the tests in `src/app.rs`, `src/net/link.rs` and `src/net/mod.rs`
- Modify: `ARCHITECTURE.md`. In 三, the `Held` row points to `combat.rs` and `PlayerState` points to `player.rs`. In 五, delete the `pvp`↔`net` exception and remove `Held` from the `mobs/model/` exception. Update 六.
- Create (scratchpad, not the repo): `/tmp/claude-1000/s/952560625041/scratchpad/moved_only.py`

**Interfaces:**
- Produces:
  - `crate::combat::Held` (same derives, same members in the same order);
  - `crate::player::PlayerState` (same fields in the same order);
  - `crate::net::protocol::PlayerState`, kept as a re-export so net code keeps its paths;
  - `pvp.rs` uses `crate::player::PlayerState` and nothing from `crate::net`.

- [ ] **Step 1: Write `moved_only.py BASE`.** It reads every `src/**/*.rs` at BASE (`git ls-tree` and `git show`) and in the working tree, and builds a `Counter` of stripped non-blank lines for each side. It prints `- line` for each line lost (with its count) and `+ line` for each line gained, sorted. Running it against `HEAD` on a clean tree prints nothing.
- [ ] **Step 2: Point the tests at the new paths first.** In the pvp, app, link and net tests, change `use crate::mobs::model::Held` to `use crate::combat::Held`. In `pvp.rs`, change the import to `use crate::player::PlayerState`.
- [ ] **Step 3: Run `cargo test --quiet --no-run`.** Expected: fails to compile with `unresolved import crate::combat::Held` and `crate::player::PlayerState`.
- [ ] **Step 4: Move the code.** Move `Held` and its doc comment into `combat.rs`, next to the weapons. Update the comment that says where `PlayerState` lives. Move `PlayerState` and its comments into `player.rs`, and give `player.rs` the serde import it now needs. Add the re-export to `protocol.rs`. Fix the remaining imports.
- [ ] **Step 5: Run the three checks.** Expected: all pass, 852 tests, and the three byte tests are untouched (`git diff -- src/net/protocol.rs src/net/find.rs src/save.rs` shows no change inside their test bodies).
- [ ] **Step 6: Run `moved_only.py <BASE>` and `measure.py .`.** Expected: only imports and comment paths differ. The `pvp → net` and `net ↔ pvp` exceptions are gone.
- [ ] **Step 7: Commit** `Held to combat, PlayerState to player: pvp no longer uses net`.

### Task 2: `mobs/remote.rs` → `net/remote.rs`

**Files:**
- Move: `src/mobs/remote.rs` → `src/net/remote.rs` (`git mv`, then fix the paths)
- Modify: `src/mobs/mod.rs` (`pub mod remote;` removed; `pose_of` becomes `pub(crate)`)
- Modify: `src/net/mod.rs` (`pub mod remote;`); users of `mobs::remote::…` (`grep -rn "remote::" src`)
- Modify: `ARCHITECTURE.md`. In 五, delete the `mobs`↔`net` exception. In 六, move the `remote.rs` line to the network section. In 四, the row for the guest's view of mobs points to `net/remote.rs`.

**Interfaces:**
- Consumes: nothing from Task 1.
- Produces:
  - `crate::net::remote::*`, with the same public items as `crate::mobs::remote` today;
  - `crate::mobs::pose_of` as `pub(crate)`.
- mobs code outside tests has no `crate::net` import left.

- [ ] **Step 1: Move the file.** `git mv` it, then change the `super::…` imports to `crate::mobs::…` and `crate::net::track` to `super::track`. Run `cargo test --quiet --no-run`. Expected: errors only where code reached private items of `mobs`, such as `pose_of` and any private field the tests touch.
- [ ] **Step 2: Fix the errors without changing behaviour.**
  - Make each item the errors name `pub(crate)`, and keep its comment.
  - A test that read a private field may use an existing public method instead. If none exists, record a ledger ruling for the smallest `pub(crate)` that fixes it.
  - Update the users' paths.
- [ ] **Step 3: Run the three checks, `moved_only.py <BASE>` and `measure.py .`.** Expected: green, 852 tests, and the `mobs → net` and `mobs ↔ net` exceptions are gone.
- [ ] **Step 4: Commit** `The guest's view of host mobs moves to net/remote.rs`.

### Task 3: Startup in one place: `launch.rs`

**Files:**
- Modify: `src/launch.rs`. It gains the following, and the moved tests come in their own `#[cfg(test)] mod tests`:
  - `Start`, `Mode`, `USAGE`, `parse_args` and `parse_address` from `src/net/mod.rs`, about lines 128–225, together with their tests: the `args` helper, `host_and_join`, `new_does_not_go_with_join`, `the_menu_shows_without_a_map_and_not_when_joining`, `map_does_not_go_with_join`, and any other test that calls `parse_args`;
  - `start_session` from `src/main.rs:82-100`;
  - `open_window` and `WINDOW_SIZE` from `src/app.rs`.
- Modify: `src/main.rs`. It calls `launch::parse_args` and `launch::start_session`, and keeps its comments.
- Modify: `src/app.rs`.
  - `impl ApplicationHandler for App` becomes `impl App` with `pub fn window_event`, `pub fn about_to_wait` and `pub fn device_event`.
  - The window-opening branch of `resumed` is deleted from `App`.
  - Add `pub fn is_shown(&self) -> bool`, which returns `self.renderer.is_some()`.
  - `WINDOW_TITLE` stays in `app` (`window_title` uses it every frame) and becomes `pub`.
- Modify: `ARCHITECTURE.md`. In 四, the startup row loses its exception. In 五, delete "`net/mod.rs` 里有启动参数的解析". In 六, update the `launch.rs`, `app.rs`, `net/mod.rs` and `main.rs` lines.

**Interfaces:**
- Consumes: nothing from Tasks 1–2.
- Produces:
  - `crate::launch::{Start, Mode, parse_args, start_session, open_window}`;
  - `App::is_shown`, and `App::{window_event, about_to_wait, device_event}` as inherent methods.
- `launch` uses `app` and `net`. `app` does not use `launch`, so this adds no two-way reference.
- In `Launcher::resumed`, `Stage::Playing(app)` opens the game's window once, with the comment that moves over from `App::resumed`: `if !app.is_shown() { app.show(open_window(event_loop)); }`.

- [ ] **Step 1: Move the argument tests first.** Move them from `net/mod.rs` into `launch.rs`'s test module, written against `super::parse_args` and `super::Mode`. Run `cargo test --quiet --no-run`. Expected: compile errors, because `parse_args` is not in `launch`.
- [ ] **Step 2: Move the code.**
  - Move the argument code and its comments to `launch.rs`, and `start_session` with its doc comment from `main.rs`.
  - Move `open_window` and `WINDOW_SIZE` from `app.rs`.
  - Then rewire `App`'s handler methods and `Launcher::resumed` as the Interfaces block says.
  - `net::PORT` stays in `net`, and `launch` uses it.
- [ ] **Step 3: Run the three checks and `moved_only.py <BASE>`.** Expected: green, 852 tests. The lines that differ are imports, the `impl App` and `pub fn` heads, `is_shown`, and the `resumed` branch.
- [ ] **Step 4: Run the startup smoke test.**
  - `cargo build`, then run the menu smoke script (`smoke12c.py`) and the join-by-address script (`smoke13.py`) on Xephyr `:5`, in the netns recipe if port 41730 is taken.
  - Run `target/debug/mycraft --bogus` and expect exit 2.
  - Expected: the menu shows and a map starts. A host plus a guest with `--join 10.9.9.1` both reach play. In each run's log, "window" appears once per process.
- [ ] **Step 5: Commit** `Startup in one place: arguments, first session and the window live in launch.rs`.

### Task 4: `mobs/mod.rs` → `kind.rs`, `mob.rs`, `spawn.rs`

**Files:**
- Create: `src/mobs/kind.rs`. It holds `MobKind`, `Stats`, `MUDLING`, `KEG`, `MUSHROOM` and `stats()`. `mobs/mod.rs` re-exports it with `pub use kind::MobKind;`.
- Create: `src/mobs/mob.rs`. It holds the behaviour constants (`WANDER_*`, `CHASE_*`, `REACH_MARGIN`, `ATTACK_COOLDOWN`, `KEEP_*`, `SPIT_*`, `MOUTH_*`, `EYES_*`, `SPORE_*`, `FUSE_*`, `FLASH_PERIOD`, `MAX_SWELL`, `HIT_*`, `RED_TIME`, `FALL_TIME`), plus `Act`, `Behavior`, `Mob` with its whole `impl`, `pose_of`, `touches`, `horizontal` and `feet_of`. Fields and functions that `mod.rs` or `spawn.rs` use become `pub(super)`; the `pose_of` used by `net/remote.rs` becomes `pub(crate)`.
- Create: `src/mobs/spawn.rs`. It holds:
  - `Weights`, `Roaming`, `Nest` and `Monsters` (with `hills()` and `none()`), moved from `src/maps/mod.rs:70-160` together with their comments and tests;
  - `SPAWN_INTERVAL`, `SPAWN_MIN`, `SPAWN_MAX`, `DESPAWN_DISTANCE` and `NEST_CLEAR`;
  - an `impl Mobs` block with `roam` and `nests`;
  - `spawn_spot`, `spawn_feet`, `clear_of_others` and `near`;
  - the re-export `pub use spawn::{Monsters, Nest, Roaming, Weights};` in `mobs/mod.rs`.
- Create: `src/mobs/testing.rs` (`#[cfg(test)] mod testing;`). It holds the test helpers used by more than one file's tests, as `pub(super)`. A helper used by one file moves with that file.
- Modify: `src/mobs/mod.rs`. It keeps the module doc, `Event`, `Target`, `apply_hurts`, `Strike`, `MobState`, `MobsFrame`, `Mobs` and its other methods, `nearest_target`, and `update`. `update` becomes a sequence of calls to private helpers in the same order, and the comments move with the lines they explain.
- Modify: `src/maps/mod.rs`, `src/maps/arena.rs`, `src/maps/hills.rs`, `src/maps/castle.rs` (if it uses them), the `menu.rs` tests and the net tests, so that they import `crate::mobs::{Monsters, Nest, Roaming, Weights}`.
- Modify: `ARCHITECTURE.md`:
  - 三: the `MobKind` row → `mobs/kind.rs`;
  - 四: "新怪物" points to kind, mob or spawn as appropriate;
  - 五: delete `mobs → maps` and `maps ↔ mobs`;
  - 六: one line for each new file.

**Interfaces:**
- Consumes: Task 2's `pub(crate) fn pose_of`, which now lives in `mob.rs`, with `net/remote.rs` importing `crate::mobs::pose_of` through a `pub(crate) use mob::pose_of;`.
- Produces: the public paths outside `mobs` stay the same (`crate::mobs::{MobKind, Event, Target, Strike, MobState, MobsFrame, Mobs, apply_hurts, model}`), and there are new paths `crate::mobs::{Monsters, Nest, Roaming, Weights}`. `maps` no longer defines them.
- Tests move by what they test:
  - single-mob behaviour goes to `mob.rs`: the sections from `mudling_at` through the mushroom and keg tests (about lines 1331–1884), `only_a_hit_to_zero_is_a_kill` with its `strike` helper, and `moved_after_one_step` with the arrow-push tests (about 2190–2240) if they use only `Mob`;
  - spawning goes to `spawn.rs`: `spawns_are_three_mudlings_to_one_keg_to_one_mushroom`, the spawn spots, appearing and despawning (about 2622–2778), the map nests (about 2921–3143), and the `maps` tests of `Weights` and `Monsters`;
  - everything else stays in `mod.rs`.

- [ ] **Step 1: Write the characterization test in `mobs/mod.rs` at BASE.** Name it `a_seeded_minute_on_the_hills_keeps_its_history`.
  - Set up `world()` with `Mobs::new(SEED, Monsters::hills())` and one walking player at `spawn_point`, then run 60 s of `update` at `PHYSICS_DT`. Run `player.step` first each step, as `step_alone` does.
  - Record, in order, every `Event` reduced to its variant name and id, plus the kind and the feet (rounded to 0.01) of every mob at the end.
  - Assert this equals a golden `&str`.
  - Run it once and expect it to fail, printing the actual value. Paste that value in as the golden, then run it again and expect it to pass.
  - Commit it alone, so that BASE holds the golden: `Pin a seeded minute of mobs before the split`.
- [ ] **Step 2: Create `kind.rs` and move the kind code and its tests.** Run the three checks. Expected: green, the same count + 1.
- [ ] **Step 3: Create `spawn.rs`.** Move the spawn settings from `maps` and the spawn code from `mobs`, with their tests. Fix the paths in maps, menu and net. Run the three checks. Expected: green, and `measure.py .` no longer lists `mobs → maps` or `maps ↔ mobs`.
- [ ] **Step 4: Create `mob.rs` and `testing.rs`.** Move `Mob` and its relatives, with their tests. Run the three checks. Expected: green.
- [ ] **Step 5: Split `update` into ordered private helpers in `mod.rs`.**
  - Each helper is named for its phase, in its order. Record the names in the ledger.
  - No line inside changes except the parameters each helper needs.
  - Run the three checks. Expected: green, and `a_seeded_minute_on_the_hills_keeps_its_history` passes unchanged.
- [ ] **Step 6: Run `moved_only.py <BASE>` and read every line it prints.** Expected: imports, visibility, `mod` lines, the helper signatures and calls, and comment paths.
- [ ] **Step 7: Commit** `Split mobs into kind, mob and spawn; spawn settings come from maps`. Steps 2–5 may each be their own commit.

### Task 5: `app.rs` → `app/`

**Files:**
- Move: `src/app.rs` → `src/app/mod.rs`. It keeps `App`, `new`, `show`, `is_shown`, the dispatching `window_event`, `about_to_wait`, `device_event`, `WINDOW_TITLE`, `window_title`, `START_PITCH` and `HOTBAR_KEYS`, plus the small helpers used in several places. Tests stay with the code they test.
- Create: `src/app/input.rs`. It holds `impl App`, with methods for the `MouseInput` arms, the `KeyboardInput` arm and `Focused(false)`, named for what they handle. `idle_turn`, `held` and `toggle` move here if only the input code uses them.
- Create: `src/app/frame.rs`. It holds `impl App { fn frame(&mut self, renderer: &mut Renderer, event_loop: &ActiveEventLoop) }`, which calls the phases in today's order. Each phase is a named method; inside a phase no line changes except the parameters:
  - the frame clock and the title;
  - receive from the network;
  - the physics steps;
  - host events and autosave;
  - flash, blast and mob events;
  - goal;
  - the hand animation;
  - chunks;
  - camera and listener;
  - draw;
  - redraw and heartbeat.
  `log_health_change`, `stride` and `targets` go here if only the frame uses them.
- Create: `src/app/edits.rs`. It holds `change_blocks`, `receive`, `apply_edits`, `blast_edits` and `block_center`, with the tests `saved_edits_are_in_the_world_before_the_spawn` and `saved_edits_on_hardstone_are_ignored`.
- Create: `src/app/chunks.rs`. It holds `upload_meshes`, `load_centers`, `load_chunks`, `upload_mesh` and `remesh_dirty`, with the test `chunks_load_around_me_and_everyone_who_reported` and `targets` if that test needs it.
- Modify: `ARCHITECTURE.md`. In 二 (一帧里发生什么), name the methods for the phases and say they are in `app/frame.rs`. In 四 and 六, replace `app.rs` with the `app/` files. In 四, the "新按键" exception now points to `app/input.rs`.

**Interfaces:**
- Consumes: Task 3's inherent `App::window_event`, `is_shown` and `pub WINDOW_TITLE`.
- Produces: `crate::app::{App, WINDOW_TITLE}` and `App::{new, show, is_shown, window_event, about_to_wait, device_event}`, all unchanged for `launch.rs`.
- How the renderer is borrowed: the `RedrawRequested` arm takes the renderer out for the frame and puts it back. A Chinese comment explains why: a frame changes game state on `self` and draws with the renderer, which is a field of `self`, and Rust does not allow borrowing both mutably at once.
  ```rust
  if let Some(mut renderer) = self.renderer.take() {
      self.frame(&mut renderer, event_loop);
      self.renderer = Some(renderer);
  }
  ```

- [ ] **Step 1: Move the file.** Run `git mv src/app.rs src/app/mod.rs`, then run the three checks. Expected: green, nothing else changed.
- [ ] **Step 2: Move the edits and chunks helpers into their files, with their tests.** Run the three checks. Expected: green, the same count.
- [ ] **Step 3: Move the input arms into `input.rs` methods.** `window_event` calls them. Run the three checks. Expected: green.
- [ ] **Step 4: Move `RedrawRequested` into `frame.rs`.**
  - Do it one phase at a time, running `cargo test --quiet` after each phase.
  - Then run `grep -n "self.renderer" src/app/frame.rs`. Expected: no matches.
  - Run the three checks. Expected: green, and `window_event` is under 80 lines (`measure.py .`).
- [ ] **Step 5: Run `moved_only.py <BASE>` and read every line.** Expected: imports, `mod` lines, method heads and calls, the take/put-back lines, and the parameters added to phases.
- [ ] **Step 6: Commit** `Split app.rs into app/: one method per phase of a frame, input, edits, chunks`. Steps 2–4 may each be their own commit.

### Task 6: Structure test

**Files:**
- Create: `tests/structure.rs`, an integration test that reads `src/` from `env!("CARGO_MANIFEST_DIR")`. It uses no new dependencies.
- Modify: `ARCHITECTURE.md`. In 五, say that `tests/structure.rs` checks rule 3 and the file sizes, and that its exception list is the same as "现在的例外".
- Modify: `.claude/skills/structure-review/SKILL.md`. Add one line saying the review also checks whether the test's exception lists and caps should shrink.

**Interfaces:**
- Consumes: the module layout after Tasks 1–5.
- Produces: two tests, `rule_and_interface_modules_stay_off_the_upper_layers` and `files_stay_under_their_size_cap`.

How the two tests work:
- **"Code" means non-test code.** For a file, it is everything before the first `#[cfg(test)]` that is directly followed by a `mod` line, the same cut that `measure.py` uses. A `crate::<module>` use counts when the code contains `crate::<module>::`, `crate::<module>;` or `crate::<module>::{`.
- **Rule 3 of 五.** These modules are checked:
  - rule modules: `player`, `body`, `health`, `combat`, `projectile`, `arrows`, `mobs/`, `pvp`, `goal`;
  - interface modules: `menu`, `debug`.

  None of them may use `crate::app`, `crate::launch`, `crate::net`, `crate::renderer` or `crate::sound`, and none may mention `wgpu::` or `cpal::`. The test lists the allowed exceptions as `(module, used)` pairs; today these are `("goal", "renderer")` and `("menu", "renderer")`. If an exception is never seen, the test fails as well, so the list only shrinks.
- **File sizes.** Every file's code is at most 800 lines, except the files named in a `CAPS` list. Each of those gets its size after Tasks 1–5 rounded up to the next 50. If a capped file shrinks below its cap minus 50, the test fails and the message asks for the cap to be lowered.

- [ ] **Step 1: Write the tests and run `cargo test --test structure`.** Expected: PASS on the tree after Task 5. If an unexpected pair or a file over its cap shows up, that is a finding: fix the code. Never widen the list.
- [ ] **Step 2: Prove that it catches violations.**
  - Temporarily add `use crate::renderer::Line;` to `src/combat.rs` and run `cargo test --test structure`. Expected: FAIL naming `combat → renderer`. Revert.
  - Temporarily lower one cap by 100 and run the test. Expected: FAIL naming the file. Revert.
- [ ] **Step 3: Run the three checks and `measure.py .`.** Expected: green. The exceptions left are `goal → renderer`, `menu → renderer`, `world → maps` and `maps ↔ world`, all left for batch 3.
- [ ] **Step 4: Commit** `Structure test: rules stay off the upper layers, files stay under their caps`.

---

After Task 6, follow CLAUDE.md steps 4–7:
1. Run `/simplify` on `main..HEAD`, then the three checks.
2. Run the smoke tests in the netns on Xephyr `:5`: smoke12c (menu), smoke13 (join by address), smoke14a, smoke14b, smoke11d_arena and the arrows script.
3. Get a whole-branch review from a fresh Fable 5.2 reviewer (`model: "fable"`), and ask it to compare the wire and save bytes against a base build.
4. Write the learning notes in `docs/notes/structure-M15-batch2.md`.
5. Give the user the Chinese report, then wait for the OK to merge.
