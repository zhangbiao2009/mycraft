# M10c Mob Scream Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** When a monster dies it screams like a person ("啊——", 0.7 s, four takes) instead of the M10 "啵", and monsters killed by a keg's blast scream too.

**Architecture:** A source–filter voice in `synth.rs`: a band-limited harmonic "throat" source (1/k harmonics on a gliding, wobbling, rough pitch, plus a little breath noise) run through three formant band-passes in parallel (the existing `sweep_bandpass`), summed. `Sound::MobDeath` gets this recipe and four takes (pitch per take). `Mobs::update` reports each mob its blasts kill as a new `Event::KilledByBlast(center)`; `app.rs` plays `MobDeath` there.

**Tech Stack:** Rust, cpal (no new dependencies).

**Spec:** `voxel-game-spec.md` — 「声音（M10）」 (the "人的叫声" synthesis bullet, the takes bullet, the "怪物被打死" row), milestone 「M10c」.

## Global Constraints

- Comments in Chinese, explanatory (learning project); log and panic messages in English.
- No new dependencies; no audio files (the user picked code synthesis).
- The audio callback must not allocate or lock (unchanged: the mixer already handles any number of takes).
- Every synthesized sample stays in −1..1; every sound starts and ends at 0; duration does not depend on the sample rate.
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` all pass.
- The spec must not name other games.

## Review Focus

1. Low sample rates (8 kHz, 11.025 kHz): formants above the band-pass cap (rate/6) would pile up on one frequency and whistle → formants above the cap are skipped; harmonics stop below 0.45 × rate; the existing all-rate tests (in range, quiet ends, durations) cover every take → plus `a_scream_lasts_at_every_sample_rate` (Task 1).
2. Harmonics switching on/off as the pitch glides past the limit would click → each harmonic's volume tapers to 0 at the limit (continuous); covered by listening in the smoke WAV, not a unit test.
3. A blast that kills several mobs, or kills a keg that was itself lit → one `KilledByBlast` per mob killed, none for mobs only hurt, none for the exploding keg itself → `a_mob_killed_by_a_blast_is_reported` (Task 2).
4. Several screams at once (a blast killing three mudlings) plus the explosion: the mixer's hard clip is the existing rule (M10 ruling); loudness stays 0.5.
5. Sword kills still play "啪" + scream at the player; arrow kills at the arrow; `hit_sounds` unchanged in behaviour.

---

### Task 1: The scream

**Files:**
- Modify: `src/sound/synth.rs` (`duration` MobDeath 0.70; `takes` MobDeath = `SCREAM_PITCHES.len()`; `render` MobDeath → `scream`; new `scream`, `throat`, `SCREAM_PITCHES`, `FORMANTS`; module doc bullet)
- Modify: `src/sound/mod.rs` (`hit_sounds` doc: "啊——" instead of "啵—")

**Interfaces:**
- Produces: `synth::takes(Sound::MobDeath) == 4`; `render(Sound::MobDeath, take, rate)` for take 0..4.

- [ ] **Step 1: Write the failing tests** in `synth.rs` tests:
  - `a_scream_lasts_at_every_sample_rate`: for every rate in `RATES` and every take, 2 ms windows at ≥ 25 % of the loudest window add up to ≥ 400 ms.
  - `a_scream_is_a_voice_whose_pitch_falls`: at 48 kHz, each take is ≥ 0.65 s long; in 0.10–0.20 s the normalized autocorrelation peaks (lags for 200–1000 Hz) at ≥ 0.6 (a voice, not noise), at a pitch in 400–800 Hz; in 0.55–0.65 s the period is ≥ 1.3 × the early one; the four takes' early pitches span ≥ 1.2×.
  - `a_scream_sounds_like_ah`: at 48 kHz, 0.05–0.30 s, the energy in 600–1500 Hz is more than in 100–500 Hz and more than in 2000–4000 Hz, and 2000–4000 Hz has ≥ 1 % of it (not a bare tone).
  - `a_step_has_four_different_takes` becomes `steps_and_screams_have_four_different_takes` (Step and MobDeath 4, everything else 1; every pair of takes differs).
- [ ] **Step 2: Run** `cargo test --lib sound::synth` — Expected: the four tests fail on their assertions (too short, too low, one take).
- [ ] **Step 3: Implement** `scream(len, take, seed, rate)`: pitch = `SCREAM_PITCHES[take]` × contour (0.7 → 1.0 in the first 8 %, 1.0 → 0.9 until half, 0.9 → 0.45 at the end) × vibrato (≈ 5.5 Hz, ±2 %); `throat` sums harmonics k·f0 < limit with 1/k and a linear taper to the limit, amplitude-modulated at ≈ 70 Hz (depth 0.35, the rough edge of a scream); breath noise rising from 0.1 to 0.3; three formants (≈ 900→750 Hz, 1350→1200 Hz, 2800 Hz) each through `sweep_bandpass` with damping = bandwidth / centre, scaled by damping × gain; skip formants above rate/6. Envelope: 30 ms rise, full until half, then a half-cosine down to 0.
- [ ] **Step 4: Run** `cargo test` — Expected: all pass.
- [ ] **Step 5: Commit** `M10c: monsters scream like a person when they die`.

### Task 2: Mobs killed by a blast scream too

**Files:**
- Modify: `src/mobs/mod.rs` (`Event::KilledByBlast(Vec3)`; the blast loop pushes it when `hurt` returns 0; module doc "爆炸")
- Modify: `src/app.rs` (`Event::KilledByBlast(at) => self.audio.play_at(Sound::MobDeath, at)`)
- Docs: `docs/notes/M10c.md`, README sound bullets.

**Interfaces:**
- Consumes: Task 1's `Sound::MobDeath` (no API change).
- Produces: `mobs::Event::KilledByBlast(Vec3)` (the mob's body centre when it was killed).

- [ ] **Step 1: Write the failing test** `a_mob_killed_by_a_blast_is_reported`: a keg about to blow, a mudling at 5 health next to it (killed), a mudling out of reach (not hurt), a full-health mudling hurt but not killed → exactly one `KilledByBlast`, at the killed mudling's centre; no `KilledByBlast` for the exploding keg.
- [ ] **Step 2: Run** `cargo test --lib mobs::tests::a_mob_killed_by_a_blast_is_reported` — Expected: fails to compile (no variant) → add the variant only, then fails on the assertion (no event).
- [ ] **Step 3: Implement** the event in the blast loop and the `app.rs` arm.
- [ ] **Step 4: Run** `cargo test` — Expected: all pass. Commit `M10c: mobs killed by a blast scream too`.
- [ ] **Step 5:** Notes, README; commit.
