# M14b Running and Falling Hits Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Double-tapping W makes the player run (5.6 instead of 4.3, view widens a little); a sword hit made while falling after a jump does 1.5× damage (mobs 5 → 8, players 1 → 2) with a sharper sound.

**Architecture:** Running is input + movement only: `MoveKeys` times W presses and keeps a run flag while W is held, `MoveInput.run` carries it, `Player` decides whether it is actually running and walks at `RUN_SPEED`; the camera eases its field of view. A falling hit is decided by the striker (`Player::falling` at swing time, remembered by `Sword`), carried in `Hit::Sword { crit }` through the existing mob and player hit paths; the host downgrades a guest's claim from someone flying or dead. No new dependencies.

**Tech Stack:** Rust 2024, winit 0.30, glam, serde + postcard, std::net.

**Spec:** `voxel-game-spec.md` section 6 "### 跑、跳起来落下时砍得更重（M14b）" and section 7 "### M14b：跑、跳起来落下时砍得更重".

## Global Constraints

- No new dependencies. The game loop never blocks on the network.
- Explanatory Chinese comments in code (learning project); English log lines.
- The spec and code must not name other games.
- Double tap: two W presses (key-down moments) at most 0.3 s apart; OS key repeats are already dropped in `app.rs` (`!event.repeat`).
- `RUN_SPEED` 5.6 blocks/s (walk 4.3); only in walk mode, alive, while W is held and `forward > 0`.
- Field of view 70° → 77° while running (scale 1.1), eased with a time constant of 0.05 s (≈ 0.15 s to settle).
- Logs: `Running`, `Stopped running`, `Critical hit`.
- Falling hit: walk mode, alive, not on the ground, vertical speed < 0, at the moment the sword is swung. Sword only.
- Damage × 1.5 rounded half away from zero (`f32::round`): mob 5 → 8, player 1 → 2. Knockback unchanged. A friend's hit still never takes the last point.
- New sound `Sound::Crit` (brighter, louder "啪！"), played for the striker; others still hear the normal hit.
- Host: a guest's falling-hit claim (`ToHost::Strike`, `ToHost::HitPlayer`) counts as a normal hit when the striker's latest state is not `vulnerable` (flying or dead); the host does not check falling. `NET_VERSION` = 10.

## Review Focus

- **W held, S pressed, S released:** not running while forward is cancelled, running again after S is released (flag kept while W is held). Test `running_needs_forward` (Task 1).
- **Window loses focus while running:** `MoveKeys::default()` drops the run flag; the next single W press walks. Test `a_double_tap_starts_running_until_w_is_released` covers the reset (Task 1).
- **Falling hit with the sword on cooldown, or swinging at air while falling:** nothing is struck, no `Critical hit` log, no `Crit` sound. Test `a_falling_swing_on_cooldown_strikes_nothing` (Task 2).
- **Falling hit on a friend with 2 or 1 points left:** 2 → 1, 1 → stays 1, no push at 1. Test `a_falling_hit_on_a_friend_still_spares_the_last_point` (Task 2).
- **A guest's falling-hit claim while its latest state is flying:** counted as a normal hit (mob loses 5, player 1), not ignored. Test `the_host_counts_a_flying_falling_hit_as_a_normal_one` (Task 3).

---

### Task 1: Running

**Files:**
- Modify: `src/input.rs` (double tap, run flag), `src/player.rs` (`MoveInput.run`, `RUN_SPEED`, `Player::running`), `src/camera.rs` (eased field of view), `src/app.rs` (pass the time, ease the camera, log)

**Interfaces:**
- Produces:
  - `MoveKeys::set(&mut self, key: KeyCode, pressed: bool, now: Instant)`; `MoveInput { forward, right, up, run: bool }`.
  - `Player::running(&self) -> bool` (set by the last physics step).
  - `Camera::ease_fov(&mut self, running: bool, dt: f32)`; projection and the picking/frustum half-height use `FOV_Y * fov_scale`.

- [ ] **Step 1: Write the failing tests**

`src/input.rs`:
```rust
#[test]
fn a_double_tap_starts_running_until_w_is_released() {
    let t0 = Instant::now();
    let ms = |n| t0 + Duration::from_millis(n);
    let mut keys = MoveKeys::default();
    keys.set(KeyCode::KeyW, true, ms(0));
    assert!(!keys.move_input().run);
    keys.set(KeyCode::KeyW, false, ms(100));
    keys.set(KeyCode::KeyW, true, ms(250));
    assert!(keys.move_input().run);
    keys.set(KeyCode::KeyW, false, ms(2000));
    assert!(!keys.move_input().run);
    keys.set(KeyCode::KeyW, true, ms(2100));      // 隔 2.1 秒以后的第一下：走
    assert!(!keys.move_input().run);
    assert!(!MoveKeys::default().move_input().run);
}
```
and `a_slow_double_tap_walks` (presses 0.35 s apart → no run).
`src/player.rs`: `running_needs_forward` (W + run flag → `running()` true; forward 0 with run → not running; fly mode with run → not running and flies at FLY_SPEED; dead → not running), `running_is_faster_than_walking` (1 s of `run` input moves 5.6 ± 0.01).
`src/camera.rs`: `the_view_widens_while_running` (after 1 s of `ease_fov(true, 1/60)` the vertical FOV is 77° ± 0.1°, after 1 s of `ease_fov(false, …)` back to 70° ± 0.1°; after a single 1/60 s step it is strictly between).

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test --quiet input:: player:: camera:: 2>&1 | tail -5`
Expected: compile errors (`set` takes 2 arguments, no field `run`, no `ease_fov`).

- [ ] **Step 3: Implement** the interfaces above. `MoveKeys` keeps `last_forward_press: Option<Instant>` and `run: bool`; a W press (W was up) within 0.3 s of the previous W press sets `run`; releasing W clears it. `Player::step` uses `RUN_SPEED` when `self.running` (computed at the start of the walk branch: `input.run && input.forward > 0.0`, false in fly mode and when dead). `app.rs`: `self.keys.set(code, pressed, Instant::now())`; after the physics steps log `Running` / `Stopped running` when `player.running()` changes; each frame `camera.ease_fov(player.running(), frame_dt)`.

- [ ] **Step 4: Run the tests**

Run: `cargo test --quiet 2>&1 | tail -3`
Expected: all pass.

- [ ] **Step 5: Commit** — `git commit -m "M14b: double-tap W to run"`

### Task 2: Falling hits

**Files:**
- Modify: `src/body.rs` (`Body::falling`), `src/player.rs` (`Player::falling`), `src/combat.rs` (`CRIT`, `crit_damage`, `Sword` remembers the swing), `src/mobs/mod.rs` (`Hit::Sword { crit }`, strike damage), `src/pvp.rs` (`hurt` takes the hit), `src/net/mod.rs` (build `Hit::Sword { crit }`), `src/net/protocol.rs` (`NET_VERSION` 10 + history line; the M14a test `the_net_version_changes_with_the_play_again_rule` becomes `assert_eq!(NET_VERSION, 10)` under a name for both changes), `src/sound/mod.rs` + `src/sound/synth.rs` (`Sound::Crit`), `src/app.rs` (swing with `falling`, `Crit` sound, `Critical hit` log)

**Interfaces:**
- Consumes: nothing from Task 1.
- Produces:
  - `Body::falling(&self) -> bool` (`!on_ground && vertical_speed < 0`); `Player::falling(&self) -> bool` (also walk mode and alive).
  - `combat::CRIT: f32 = 1.5`; `combat::crit_damage(damage: u32) -> u32`.
  - `Sword::swing(&mut self, falling: bool)`; `Sword::falling(&self) -> bool` (this swing started while falling).
  - `Hit::Sword { crit: bool }` (every `Hit::Sword` site: constructors `{ crit: false }` unless from a sword, patterns `{ crit }` / `{ .. }`).
  - `pvp::hurt(victim: u8, hit: Hit, dir: Vec3) -> Option<Event>` (amount `crit_damage(DAMAGE)` for a crit sword).
  - `Sound::Crit` in `Sound::ALL` (16 sounds).

- [ ] **Step 1: Write the failing tests**
  - `combat`: `a_falling_hit_does_half_as_much_again` — `crit_damage(5) == 8`, `crit_damage(1) == 2`, `crit_damage(0) == 0`.
  - `player`: `only_coming_down_is_falling` — on the ground: false; one step after a jump (rising): false; past the top of the jump (vertical speed < 0): true; in fly mode: false; dead: false.
  - `mobs`: `a_falling_sword_hit_takes_8` — a mob at 20 struck with `Hit::Sword { crit: true }` has 12 left; with `crit: false` 15.
  - `pvp`: `a_falling_hit_on_a_friend_still_spares_the_last_point` — `hurt(1, Hit::Sword { crit: true }, X)` has amount 2; a player at 2 points takes it to 1; at 1 stays 1 (no push).
  - `mobs`: `a_falling_swing_on_cooldown_strikes_nothing` — `sword.swing(true)` while not ready → `Swing::Cooldown`, mob untouched.
  - `sound`: the existing all-sounds tests cover `Crit` once it is in `ALL`.

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test --quiet 2>&1 | grep -E "^error" | head -5`
Expected: compile errors (no `crit_damage`, `Hit::Sword` has no fields, `hurt` takes 2 arguments).

- [ ] **Step 3: Implement** the interfaces. App: `self.sword.swing(self.player.falling())`; on `Swing::Hit { .. }` / `Swing::HitPlayer { .. }` play `Sound::Crit` and log `Critical hit` when `self.sword.falling()`, else `Sound::Hit`. `NET_VERSION` 10 with a history line "10：M14b 剑砍中时带"是不是跳劈"（`Hit::Sword { crit }`）。".

- [ ] **Step 4: Run all checks**

Run: `cargo test --quiet 2>&1 | tail -3 && cargo clippy --all-targets --quiet -- -D warnings && cargo fmt --check`
Expected: all pass, clean.

- [ ] **Step 5: Commit** — `git commit -m "M14b: a sword hit while falling does 1.5x"`

### Task 3: The host checks a guest's falling hit

**Files:**
- Modify: `src/net/mod.rs` (downgrade before `Mobs::struck_by` and `pvp::check`/`pvp::hurt`), tests in `src/net/mod.rs`

**Interfaces:**
- Consumes: Task 2's `Hit::Sword { crit }`, `pvp::hurt(victim, hit, dir)`.
- Produces: private `fn fair(hit: Hit, striker: Option<PlayerState>) -> Hit` in `net/mod.rs`: a crit sword from a striker whose latest state is missing or not `vulnerable` becomes `Hit::Sword { crit: false }`; everything else unchanged.

- [ ] **Step 1: Write the failing tests** (in `net/mod.rs`, using the M11d/M13 helpers)
  - `a_guest_falling_hit_on_a_mob_takes_8_on_the_host` — guest state walking; claim `Strike { hit: Hit::Sword { crit: true }, .. }` → host's mob at 12.
  - `the_host_counts_a_flying_falling_hit_as_a_normal_one` — guest state `vulnerable: false`; mob claim → 15 left; player claim on the host → host loses 1.
  - `a_guest_falling_hit_on_the_host_takes_a_heart` — the host loses 2.

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test --quiet net:: 2>&1 | grep -E "panicked|test result" | head`
Expected: FAIL on the flying case (crit passed through as 8 / 2).

- [ ] **Step 3: Implement** `fair` and apply it where the host takes a guest's `Strike` and `PlayerHit` (before the existing checks).

- [ ] **Step 4: Run all checks** (as Task 2 Step 4). Expected: pass, clean.

- [ ] **Step 5: Commit** — `git commit -m "M14b: the host checks a guest's falling hit"`

### Task 4: Docs and a smoke run

**Files:**
- Modify: `README.md` (features: running, falling hits; controls table: double-tap W; the players-hit paragraph: a falling hit takes a whole heart), Create: `docs/notes/M14b.md` (Chinese: timing a double tap from key-down moments and why key repeats must not count; why the striker decides "falling" and the host only refuses fliers; rounding 7.5; easing the FOV with `1 − e^(−dt/τ)`).

- [ ] **Step 1: Docs** as listed.
- [ ] **Step 2: Smoke** on Xephyr `:5` (start it if not running; in a private network namespace if port 41730 is taken): `--map arena` alone: double tap W → `Running`, the title's xyz moves ≈ 5.6/s; release → `Stopped running`; a 0.5 s double tap → no `Running`; screenshot running vs walking shows a wider view. Jump + swing on the way down at a mob → `Critical hit`, `Hit a mob, 12 health left`; on the ground → `15`. `--host` + `--join 10.9.9.1`: the host's falling hit on the guest → guest HP 20 → 18.

Run: `cargo test --quiet 2>&1 | tail -3 && cargo clippy --all-targets --quiet -- -D warnings && cargo fmt --check`
Expected: all pass, clean.

- [ ] **Step 3: Commit** — `git commit -m "M14b: docs"`
