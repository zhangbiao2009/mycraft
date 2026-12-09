# M9i Straight Arrows Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Arrows go where the crosshair points: every arrow leaves at 60 blocks/s whatever the draw, falls at 5 blocks/s², every release shoots, and even a tap does 1 damage. Added after the user's play test: a charge bar under the crosshair while drawing, and the mushroom spits every 3 s instead of 2.

**Architecture:** Two constant changes and two rule changes in existing code. `combat.rs` owns the bow (`Bow::release` stops filtering out short draws; `arrow_damage` gets a floor of 1). `arrows.rs` owns the flight (`SPEED` no longer multiplied by the draw, `GRAVITY` 16 → 5). Knockback (5 × d, 3 × d), the 1 s full draw, the bow model and everything else stay as M9f left them. The charge bar is a third HUD layer in `renderer/hud.rs` (pure geometry with tests on top, a vertex buffer rewritten only when the draw changes below), fed each frame from `Bow::draw()`. The mushroom change is one constant in `mobs/mod.rs`.

**Tech Stack:** Rust 2024, glam 0.34; no new dependencies.

**Spec:** `voxel-game-spec.md` — "### 弓和箭（M9f）" (edited for M9i, including **蓄力条**), "### 紫蘑菇的孢子球（M9h）" (3 s) and "### M9i：箭指哪打哪".

## Global Constraints

- Comments and learning notes in Chinese; log and panic messages in English.
- No new dependencies; pure-logic modules (`combat.rs`, `arrows.rs`, `projectile.rs`) must not depend on wgpu/winit types.
- `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` all pass.
- Spec values: speed **60 格/秒** regardless of draw; gravity **5 格/秒²**; damage = round(6 × d), **at least 1**; knockback horizontal 5 × d, up 3 × d; a release always shoots ("只点了一下也射").
- Charge bar: frame 42 × 6 logical px with a 1 px dark border, track 40 × 4 (dark grey), fill 40 × d from the left, white below full and golden yellow at d = 1; centred, top edge 16 logical px below the screen middle; snapped to whole physical pixels; drawn only while drawing. Mushroom spit interval **3 秒**.
- No text rendering: the HUD is rectangles and pixel art.

## Review Focus

1. **A click with no time between press and release (d = 0).** It must shoot an arrow that does 1 damage and pushes by 0 without NaN. Test `a_click_with_no_time_in_between_still_shoots` (Task 1).
2. **A mob closer than one physics step (under 1 block, e.g. touching the player).** At 1 block per step it must still be hit, not skipped. Test `a_mob_closer_than_one_step_is_still_hit` (Task 2).
3. **Clicks that are not a draw** (the click that locks the mouse; the respawn click on the death screen). `release` without a `start` must still shoot nothing. Test `releasing_without_drawing_shoots_nothing` (Task 1).
4. **A mob at 30 blocks, the far end of a normal fight.** Aimed at its centre, the arrow drops about 0.6 and must still hit the 1.8-tall body. Test `an_arrow_aimed_at_a_mob_30_blocks_away_hits_it` (Task 2).
5. **Rapid clicking (4 per second).** Each click is one arrow of the same speed: no shot is lost to a minimum draw, and draws do not leak into each other. Test `every_release_after_a_start_shoots_once` (Task 1).
6. **Window resized or dragged to a screen with another scale mid-draw.** The bar stays centred under the crosshair on whole pixels. Tests `the_bar_is_centered_just_below_the_crosshair_in_any_window` and `the_charge_bar_sits_on_whole_physical_pixels` (Task 5); `Hud::resize` rewrites the bar.
7. **Esc, Q, death or release mid-draw.** The bar disappears the same frame (`Bow::draw()` is `None` after `cancel`/`release`). Test `no_bar_while_the_bow_is_not_drawn` (Task 5) plus the Task 6 smoke check.

---

### Task 1: Every release shoots; damage at least 1

**Files:**
- Modify: `src/combat.rs` (`MIN_DRAW` removed, `Bow::release`, `arrow_damage`, module doc "## 拉弓", tests)
- Modify: `src/app.rs:272` (comment on the release handler only)

**Interfaces:**
- Produces: `Bow::release(&mut self) -> Option<f32>`, `None` only when not drawing; `arrow_damage(draw: f32) -> u32` = max(1, round(6 × d)).

- [ ] **Step 1: Write the failing tests** in `combat.rs` tests (replace `a_tap_under_a_tenth_of_a_second_shoots_nothing` and `a_full_draw_arrow_does_6_and_weaker_draws_round`):

```rust
#[test]
fn a_quick_tap_still_shoots() {
    assert!(close(drawn_for(0.03).release(), 0.03, 1e-6));
}

#[test]
fn a_click_with_no_time_in_between_still_shoots() {
    let mut bow = Bow::default();
    bow.start();
    assert_eq!(bow.release(), Some(0.0));
    assert_eq!(arrow_damage(0.0), 1);
}

#[test]
fn releasing_without_drawing_shoots_nothing() {
    assert_eq!(Bow::default().release(), None);
}

#[test]
fn every_release_after_a_start_shoots_once() {
    let mut bow = Bow::default();
    for _ in 0..4 {
        bow.start();
        bow.update(0.12);
        assert!(close(bow.release(), 0.12, 1e-6));
        assert_eq!(bow.release(), None);
    }
}

#[test]
fn a_full_draw_arrow_does_6_and_even_a_tap_does_1() {
    let damage = [1.0, 0.75, 0.5, 0.25, 0.1, 0.03, 0.0].map(arrow_damage);
    assert_eq!(damage, [6, 5, 3, 2, 1, 1, 1]);
}
```

- [ ] **Step 2: Run** `cargo test combat::` — expect `a_quick_tap_still_shoots`, `a_click_with_no_time_in_between_still_shoots` and the damage test to fail (`None`, damage 0).

- [ ] **Step 3: Implement.** `release` returns `self.draw()` after clearing `held` (no filter; remove `MIN_DRAW`). `arrow_damage` = `(6 × d).round().max(1.0)`. Update the module doc's state diagram (松开 → 射出一支箭，力度 d = min(held / 1 秒, 1)) and the damage sentence (至少 1), and the `app.rs` comment (松开左键就沿视线射出一支箭；没在拉时 `release` 返回 `None`).

- [ ] **Step 4: Run** `cargo test` — expect all pass.

- [ ] **Step 5: Commit** `M9i: every release shoots, at least 1 damage`.

### Task 2: Arrows fly at 60 blocks/s and fall at 5

**Files:**
- Modify: `src/arrows.rs` (`SPEED`, `GRAVITY`, `shoot` doc, tests)
- Modify: `src/projectile.rs` module doc (the "拉满的箭一秒飞 40 格…0.67 格" example becomes 60 格 / 1 格)

**Interfaces:**
- Consumes: nothing new from Task 1 (`Arrows::shoot(eye, look, draw)` keeps its signature; `draw` is still stored for damage and knockback).

- [ ] **Step 1: Write the failing tests** in `arrows.rs` tests. Replace `a_full_draw_arrow_flies_40_blocks_per_second_along_the_look`, `a_half_draw_arrow_flies_half_as_fast`, `an_arrow_arcs_down_at_16_per_second_squared` and `a_fuller_draw_lands_farther`:
  - `every_arrow_flies_60_blocks_per_second_along_the_look`: for draw in `[1.0, 0.5, 0.03]`, shoot from (0, 100, 0) along −Z, one step: tip z = −1.0 (±1e-4), tip y = 100 − 5 / 3600 (±1e-4).
  - `an_arrow_arcs_down_at_5_per_second_squared`: after 60 steps `flight.vel.y` = −5 (±1e-3).
  - `a_level_shot_lands_as_far_whatever_the_draw`: shoot level (−Z) from 1.6 above ground (y < 64 solid); landing distance for draw 0.03 equals that for 1.0 (±1e-3) and is within 46..50 (60 × √(2 × 1.6 / 5) ≈ 48).
  - `an_arrow_aimed_at_a_mob_20_blocks_away_hits_it` and `an_arrow_aimed_at_a_mob_30_blocks_away_hits_it`: eye (0.5, 65.6, 0.5); mob box min (0.2, 64, −D − 0.3), max (0.8, 65.8, −D + 0.3); look = box centre − eye; draw 0.03; `hit_mob = |from, dir, reach, _| ray_aabb(from, dir, &mob).filter(|&d| d <= reach).map(|_| 1)`; within 60 steps `update` returns a hit.
  - `a_mob_closer_than_one_step_is_still_hit`: same box at D = 0.6 (body 0.3 in front of the eye); hit on the first step.
  - Update `a_mob_is_only_looked_for_before_the_block` to 1 block per step (from z 0.5, wall face at z −1: steps reach 1, then 0.5).

- [ ] **Step 2: Run** `cargo test arrows::` — expect the speed, gravity and level-shot tests to fail (40 × d, 16).

- [ ] **Step 3: Implement.** `SPEED = 60.0` with doc 每一箭射出去的速度（格/秒），不管拉得多满; `shoot` uses `look.normalize() * SPEED`; `GRAVITY = 5.0` with doc saying why (20 格外只往下掉 0.3 格，准星对着哪就射到哪). Update the `shoot` doc and the projectile.rs example.

- [ ] **Step 4: Run** `cargo test` — expect all pass.

- [ ] **Step 5: Commit** `M9i: arrows fly straight at 60`.

### Task 3: Smoke test and notes

**Files:**
- Create: `docs/notes/M9i.md`

- [ ] **Step 1: Smoke test** in Xephyr `:5`, game cwd in a scratch dir, `RUST_LOG=warn,mycraft=info`, mobs off (F5): with the bow, a 0.03 s tap logs `Shot an arrow (draw 0.0…)`; a tap aimed at the ground about 10 blocks ahead leaves a stuck arrow at the crosshair (screen centre changes between before and after); a full draw also logs; Esc and Q mid-draw still shoot nothing; no ERROR/panic lines.
- [ ] **Step 2: Write `docs/notes/M9i.md`** (Chinese): why the old arrows fell (the user's taps: d ≈ 0.12 → 4.8 格/秒), the drop formula 5 / 2 × (D / 60)² with the 20/30/40-block numbers, why draw now only sets damage, why the 0.1 s minimum went away, and how a 1-block step still cannot skip a block or a mob (the sweep).
- [ ] **Step 3: Run** `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` — all pass.
- [ ] **Step 4: Commit** `M9i: notes`.

### Task 4: The mushroom spits every 3 seconds

**Files:**
- Modify: `src/mobs/mod.rs` (`SPIT_INTERVAL`, module-doc diagram "16 格以内每 2 秒", `MobKind::Mushroom` doc, the spit-interval test, the comment in `a_mushroom_next_to_the_player_spits_a_spore_that_hurts`)

**Interfaces:** none (one constant).

- [ ] **Step 1: Write the failing test.** Replace `a_mushroom_spits_at_once_and_then_every_2_seconds` with `a_mushroom_spits_at_once_and_then_every_3_seconds`: player 11 blocks away, 186 steps; `acts[0] == Some(Act::Spit)`; `acts[1..=174]` all `None`; exactly one `Some(Act::Spit)` in `acts[175..]` (3 s = 180 steps, f32 countdown may land a step early or late).
- [ ] **Step 2: Run** `cargo test mobs::` — expect that test to fail (a spit around step 120).
- [ ] **Step 3: Implement** `SPIT_INTERVAL = 3.0`; update the three "2 秒" comments to 3 秒.
- [ ] **Step 4: Run** `cargo test` — expect all pass.
- [ ] **Step 5: Commit** `M9i: the mushroom spits every 3 seconds`.

### Task 5: Charge bar under the crosshair

**Files:**
- Modify: `src/renderer/hud.rs` (geometry, colours, tests, GPU layer)
- Modify: `src/renderer/mod.rs` (`Renderer::set_charge`)
- Modify: `src/app.rs` (feed the bow's draw every frame)

**Interfaces:**
- Consumes: `Bow::draw(&self) -> Option<f32>` (existing; `None` when not drawing, else min(held / 1 s, 1)).
- Produces: `pub fn charge_bar_vertices(draw: Option<f32>, width: u32, height: u32, scale: f32) -> Vec<HudVertex>` (empty for `None`, else exactly `MAX_CHARGE_VERTICES` = 18: frame, track, fill drawn in that order); `Hud::set_charge(&mut self, queue: &wgpu::Queue, draw: Option<f32>)`; `Renderer::set_charge(&mut self, draw: Option<f32>)`.

- [ ] **Step 1: Write the failing tests** in `hud.rs` tests (section `// ---- 蓄力条 ----`). Rename `MOUSE_WHITE` → `WHITE` and `BUTTON_LIT` → `GOLD` (now shared by the mouse and the bar) and update the mouse test.
  - `no_bar_while_the_bow_is_not_drawn`: `charge_bar_vertices(None, 1280, 720, 1.0)` is empty.
  - `the_bar_is_centered_just_below_the_crosshair_in_any_window`: for (1280, 720, 1.0), (1001, 777, 1.25), (2560, 1440, 2.0) and `Some(0.5)`: bounds centred (±1 px), width 42 × scale (±1), height 6 × scale (±1), top = height / 2 − 16 × scale (±1).
  - `the_fill_grows_from_the_left_with_the_draw`: at 1280 × 720 × 1.0, for d in [0.25, 0.5, 0.75]: the `WHITE` vertices span 40 × d px (±1) and start 1 px right of the frame's left edge; for d = 0 there is no white area wider than 0.
  - `the_fill_is_white_until_full_then_gold`: d = 0.99 has `WHITE` and no `GOLD`; d = 1.0 has `GOLD` and no `WHITE`; both have `OUTLINE` and the track colour `GREY`.
  - `the_charge_bar_sits_on_whole_physical_pixels`: `Some(0.37)` at 1001 × 777 × 1.25.
  - `every_bar_fills_the_charge_buffer_exactly`: for d in [0.0, 0.5, 1.0], `len() == MAX_CHARGE_VERTICES`.
- [ ] **Step 2: Run** `cargo test hud::` — expect a compile error (`charge_bar_vertices` missing).
- [ ] **Step 3: Implement the geometry.** Constants `CHARGE_WIDTH` 40, `CHARGE_HEIGHT` 4, `CHARGE_BORDER` 1, `CHARGE_BELOW_MIDDLE` 16 (logical px); d clamped to 0..1; every edge rounded to a whole physical pixel like the hearts (fill's right edge = round(track left + 40 × scale × d)).
- [ ] **Step 4: Run** `cargo test hud::` — expect all pass.
- [ ] **Step 5: GPU and wiring.** `Hud` gets a charge buffer of `MAX_CHARGE_VERTICES`, the last draw written and a vertex count; `set_charge` rewrites only when the draw changed; `resize` rewrites it; `draw` draws it after the hearts. `Renderer::set_charge` forwards to it. In `app.rs`, right after `self.bow.update(frame_time)`, call `renderer.set_charge(self.bow.draw())` (after the `cancel` check, so a cancelled draw hides the bar the same frame).
- [ ] **Step 6: Run** `cargo build && cargo test` — expect all pass.
- [ ] **Step 7: Commit** `M9i: charge bar under the crosshair`.

### Task 6: Smoke test and notes for the additions

**Files:**
- Modify: `docs/notes/M9i.md`

- [ ] **Step 1: Smoke test** in Xephyr `:5` (cwd in a scratch dir, mobs off): with the bow, hold left 0.5 s — the strip just below the crosshair (centre ± 25 px, 16–22 px under the middle) has white pixels; hold 1.2 s — it has golden-yellow pixels; after release the strip matches the frame before drawing; with the sword, holding left shows no bar; Esc mid-draw hides it. No ERROR/panic lines.
- [ ] **Step 2: Append to `docs/notes/M9i.md`** (Chinese): the charge bar (three stacked rectangles, why its edges are rounded to whole pixels, why it is rewritten only when the draw changes) and the mushroom change (kill time: 7 hits of 3 needed for 20 HP; at 2 s the 7th lands about 12 s + flight after the first, at 3 s about 18 s + flight).
- [ ] **Step 3: Run** `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` — all pass.
- [ ] **Step 4: Commit** `M9i: notes on the charge bar and the slower mushroom`.
