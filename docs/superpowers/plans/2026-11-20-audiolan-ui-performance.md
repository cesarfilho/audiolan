# Audiolan UI Performance and Visual Refinement Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Improve Audiolan's call screen fluency and visual hierarchy while preserving its approved portable-player identity and all existing LAN/audio behavior.

**Architecture:** Keep the shared `iced` application state, network worker, audio engine, and update cadence required by discovery. Reduce per-view waveform widget overhead, avoid redundant analysis reads or presentation calculations where they are measurable, and refine the call page using existing palette and spacing helpers. Mini control becomes a compact mode of the existing main window and never opens another native window. Diagnose the reported launch-without-window behavior before changing window lifecycle code.

**Tech Stack:** Rust, iced 0.13, existing CPAL/Opus/Tokio/mDNS components.

**Spec:** `docs/superpowers/specs/2026-11-20-audiolan-ui-performance-design.md`

## Global Constraints

- Preserve Rust, `iced`, Tokio, CPAL, Opus, UDP, and mDNS.
- Do not change the call topology, protocol, audio-processing behavior, or available controls.
- Keep network and audio work out of blocking GUI code; do not log in CPAL callbacks.
- Keep audio/network display values backed by actual snapshots and events.
- Preserve system light/dark appearance, accent color, and contrast.
- Keep main and mini mode on the same app state, engine, and worker.
- Keep only one native application window; mini mode resizes and redraws that window.

## Review Focus

- App initialization must retain a visible main window; only change lifecycle behavior if the no-window exit is reproduced and traced.
- Discovery and network polling must continue while UI drawing is optimized.
- Waveform amplitude must continue to reflect measured local or remote audio, including the existing muted/local behavior.
- Connected, reconnecting, disconnected, and audio-unavailable states must remain legible in both wide and narrow layouts.
- Mini mode must preserve synchronized mute, volume, peer, and call state in the same window.

---

### Task 1: Diagnose application startup and window lifetime

**Files:**
- Review: `crates/app/src/lib.rs` (`run`, `boot_app`, window lifecycle messages, close handling)
- Review: `crates/audiolan/src/main.rs`

- [x] Run the built binary with the active Wayland environment and record its exit status and mapped-window state.
- [x] Trace initialization from `run()` through `window::open`, `MainOpened`, `WindowResized`, and `iced::daemon::run_with`.
- [x] The no-window exit did not reproduce; leave window lifecycle code unchanged.
- [x] Build `audiolan` and confirm the main process remains active with a mapped window.

### Task 2: Reduce waveform and presentation work

**Files:**
- Modify: `crates/app/src/layout.rs` (`player_waveform`, `call_page`)
- Review/modify only if needed: `crates/app/src/lib.rs` (`Message::Tick` analysis snapshot updates)

- [x] Replace the 42 independently rebuilt bar widgets with a single `iced` drawing element using the existing level and palette inputs.
- [x] Preserve a stable quiet shape when no audio is active and measured level-driven motion for local or remote audio.
- [x] Remove duplicate waveform-level calculation in `call_page` by computing the presentation value once per view.
- [x] Keep audio snapshot reads at the cadence required by the display; do not slow network polling to reduce drawing work.
- [x] Build `audiolan` and inspect the idle waveform; no connected peer/audio device was available for the other states.

### Task 3: Refine call-screen visual hierarchy

**Files:**
- Modify: `crates/app/src/layout.rs` (`call_page`, mini presentation helpers)
- Modify: `crates/app/src/lib.rs` (mini/full mode messages, resize/level transitions, window lifecycle)
- Review: `docs/superpowers/specs/2026-11-19-audiolan-player-portatil-design.md`

- [x] Make call status and peer identity the strongest reading order, followed by mute, microphone gain, output volume, and the current primary action.
- [x] Improve spacing, contrast, and control grouping using the existing semantic palette; retain desktop side-by-side discovery and the narrow stacked layout.
- [x] Keep network quality, device discovery, and advanced audio accessible without promoting unavailable or demonstration values.
- [x] Convert the main window to compact mini mode in place and add a restore action that expands the same window and restores its prior geometry.
- [x] Remove the code path that opens or tracks a second mini window while preserving shared mute/volume and close behavior.
- [x] Build and inspect the wide Linux layout. Narrow and mini interactions are implemented but could not be manually inspected with available desktop input controls.

## Validation boundary

Automated tests are not part of this plan because the request did not ask for tests. Validate compilation with `rtk cargo build -p audiolan` and inspect relevant live UI states where devices and window sizes permit; report any unavailable manual state explicitly.
