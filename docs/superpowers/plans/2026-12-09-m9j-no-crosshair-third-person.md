# M9j No Crosshair In Third Person Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In third-person view (V) the crosshair is not drawn; everything else (camera 4 blocks straight back, player centred, selection box, charge bar, aiming from the eye) stays as it is.

**Architecture:** `View` (camera.rs) answers whether it shows the crosshair; the app passes that to the renderer every frame; `Overlay` keeps a flag and skips only the crosshair's draw call. The crosshair buffer is still rewritten on resize whatever the flag, so switching back after a resize shows a correctly sized crosshair.

**Tech Stack:** Rust 2024, wgpu 31; no new dependencies.

**Spec:** `voxel-game-spec.md` — "### 准星和选中框", "### 玩家的样子（M9g）" (third-person bullets), "### M9j：第三人称不画准星".

## Global Constraints

- Comments and learning notes in Chinese; log and panic messages in English.
- No new dependencies; `camera.rs` stays free of wgpu types.
- `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` all pass.
- Spec: "第三人称时不画（M9j）"; "选中框和拉弓时的蓄力条照样画"; camera, player position and aiming rules unchanged. No text rendering; no other games' names in the spec.

## Review Focus

1. **Window resized while in third person, then V back to first person.** The crosshair must come back at the right size, centred. Covered by design: `Overlay::resize` keeps writing the crosshair buffer; the flag is read only in `Overlay::draw`. Task 2 smoke toggles V around a check.
2. **Drawing the bow and pressing V mid-draw.** The charge bar stays (it is HUD, independent of the crosshair) and the shot still fires on release. Task 2 smoke.
3. **Third person with the camera pulled all the way to the eye (back against a wall).** Still third person: no crosshair, selection box still drawn. Test `only_first_person_shows_the_crosshair` (Task 1) pins the rule to the view, not to the camera distance.
4. **Rapid V presses.** The crosshair state follows the view every frame, never lags a toggle. The app sets it each frame (Task 1).
5. **Death screen in third person.** Nothing new: no crosshair, death screen as before. Task 2 smoke does not need it; noted for the reviewer.

---

### Task 1: Hide the crosshair in third person

**Files:**
- Modify: `src/camera.rs` (`View::shows_crosshair`, test)
- Modify: `src/renderer/overlay.rs` (`Overlay.crosshair: bool`, `set_crosshair`, `draw`)
- Modify: `src/renderer/mod.rs` (`Renderer::set_crosshair`)
- Modify: `src/app.rs` (call it every frame next to `set_selection`)

**Interfaces:**
- Produces: `View::shows_crosshair(self) -> bool` (First → true, Third → false); `Overlay::set_crosshair(&mut self, visible: bool)`; `Renderer::set_crosshair(&mut self, visible: bool)`.

- [ ] **Step 1: Write the failing test** in `camera.rs` tests:

```rust
#[test]
fn only_first_person_shows_the_crosshair() {
    assert!(View::First.shows_crosshair());
    assert!(!View::Third.shows_crosshair());
}
```

- [ ] **Step 2: Run** `cargo test only_first_person` — expect a compile error (`shows_crosshair` missing).
- [ ] **Step 3: Implement** `View::shows_crosshair` with a Chinese doc comment saying why (the camera sits on the line of sight, so in third person the crosshair always lands on the back of the player's head). Overlay: field `crosshair: bool` (starts `true`), `set_crosshair`, and `draw` skips only the crosshair draw call when it is `false` (selection box unchanged). Renderer forwards. App: `renderer.set_crosshair(self.view.shows_crosshair())` each frame beside `set_selection`.
- [ ] **Step 4: Run** `cargo build && cargo test` — expect all pass.
- [ ] **Step 5: Commit** `M9j: no crosshair in third person`.

### Task 2: Smoke test and notes

**Files:**
- Create: `docs/notes/M9j.md`

- [ ] **Step 1: Smoke test** in Xephyr `:5` (cwd in a scratch dir, mobs off): first person — crosshair pixels at the screen centre (the inverted cross differs from the same view without it: compare the centre's ±12 px arms against their neighbours); V → the centre has no crosshair arms (the arm rows match a 1-px-shifted copy within tolerance) and the selection box still shows on a block; hold left with the bow in third person → the charge bar appears; release shoots (`Shot an arrow`); V again → crosshair back. No ERROR/panic lines.
- [ ] **Step 2: Write `docs/notes/M9j.md`** (Chinese): what the user saw, how the reference game handles it (player centred, no crosshair in third person; aim in first person), why our crosshair sat on the head (M9g put the camera on the line of sight), the change (a draw-time flag; the buffer still follows resizes), and what stays (selection box, charge bar).
- [ ] **Step 3: Run** `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` — all pass.
- [ ] **Step 4: Commit** `M9j: notes`.
