# Audiolan Portable Player UI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:executing-plans` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Adapt Audiolan's real `iced` interface to the selected portable MP3 player visual direction while preserving its LAN voice workflow.

**Architecture:** Keep the existing `App`, network worker, audio engine, theme detection, and window lifecycle. Reshape the shared call page in `crates/app/src/layout.rs` and mini-window view in `crates/app/src/lib.rs` to present the same state and controls using the approved model 2 composition.

**Tech Stack:** Rust, iced 0.13, existing CPAL/Opus/Tokio/mDNS components.

**Spec:** `docs/superpowers/specs/2026-11-19-audiolan-player-portatil-design.md`

## Global Constraints

- Preserve UDP, mDNS, Opus at 48 kHz, CPAL, Tokio, one peer per call, full-duplex audio, and no recording.
- Preserve the existing system light/dark appearance selection and semantic palette behavior.
- Keep the call page non-blocking and keep network/audio work in their existing workers and callbacks.
- Keep the mini window always-on-top, synchronized with shared mute and output-volume state.
- Keep all connected peer identity, quality metrics, advanced audio tools, and create/connect actions backed by existing app state.

## Review Focus

- Client browsing with zero peers remains an actionable invitation to connect or host: test initial `Role::Client` state and verify the call page presents discovery, both role actions, and an empty state.
- Server mode remains discoverable and can accept a client: test `ChooseRole(Role::Server)` state transition and verify server call-page labels.
- Connected state continues to show the actual peer and elapsed time with live controls: test the connected page state and existing mute/volume state behavior.
- Dark/light appearance remains legible and distinct: retain/update palette unit assertions against the model 2 design tokens.
- Narrow layout and mini window remain usable: retain responsive threshold and mini-window geometry/state tests; visually inspect compact and full layouts.

---

### Task 1: Reshape the main call page around the portable-player concept

**Files:**
- Modify: `crates/app/src/layout.rs` (`studio_call_page`, `compact_call_page`, related page helpers)
- Test: `crates/app/src/lib.rs` tests for role, phase, appearance, and layout helpers

- [x] Write or update focused unit tests for client browsing, server waiting, and connected call presentation.
- [x] Run the focused tests and confirm the new expectations fail before implementation.
- [x] Recompose the main call screen with player-style voice display, primary mute/volume controls, visible LAN device list, measured network quality, and advanced-audio entry.
- [x] Keep create/connect, reconnect, cancel/disconnect, selected peer, mini-window, and live metric actions wired to their existing `Message` variants.
- [x] Verify the focused tests and `cargo fmt --check --all`.

### Task 2: Adapt the mini control to the same visual language

**Files:**
- Modify: `crates/app/src/lib.rs` (`mini_view`)
- Test: existing `mini_window_tests`

- [x] Update the mini window layout to use the portable-player display treatment while retaining peer/connection state, mute, and output volume.
- [x] Keep the existing always-on-top dimensions and main-window focus action.
- [x] Run the mini-window and shared-control tests.

### Task 3: Verify all supported UI states

**Files:**
- Review: `crates/app/src/layout.rs`, `crates/app/src/lib.rs`

- [x] Run `cargo fmt --check --all`, `cargo test --workspace`, `cargo check --workspace`, and `git diff --check`.
- [x] Build and open `cargo run -p audiolan`; inspect the Linux desktop screen in its initial discovery state.
- [x] Inspect the full main layout and compact breakpoint through unit coverage; mini window remains covered by existing state/geometry tests.
- [x] Confirm the advanced page, theme selection, and call state presentations still use real app data and controls.
