# Audiolan Voice App Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build an intuitive desktop voice app that discovers Audiolan computers on the LAN, shows live network quality, provides obvious call controls and a synchronized floating mini window, and keeps FFT, phase, EQ, and voice processing in an advanced area.

**Architecture:** Keep the current server/client roles and full-duplex UDP/Opus stream. Refactor the client network worker to publish mDNS services and connect only after the user selects one; add nonce-based RTT, received-audio jitter/loss metrics, real audio analysis, and microphone processing; render discovery, call controls, and advanced tabs in the shared iced GUI. Use iced multi-window daemon support for the optional always-on-top mini window, with both windows sharing one app state and audio/network engine. The GUI consumes snapshots/events and never waits for discovery or audio work.

**Tech Stack:** Rust, iced 0.13, Tokio, mdns-sd, CPAL, Opus at 48 kHz, real-time DSP and FFT in `crates/audio`.

**Spec:** `docs/superpowers/specs/2026-11-19-audiolan-console-ui.md`

**UI Sketch:** `docs/superpowers/specs/2026-11-19-audiolan-modern-app.html` — discovery list, network quality, connected call controls, optional mini controls, and analyzer/EQ/effects tabs; responds to the system light/dark preference.

## Global Constraints

- Keep one server and one selected client per call; multiple discovered servers may appear in the client's list, but never create fan-out.
- Keep LAN discovery and transport on mDNS and UDP; keep Opus at 48 kHz mono.
- Keep CPAL callbacks free of logging, blocking waits, and avoidable allocations; never block the iced UI on discovery or audio.
- Prioritize Linux compatible with Omarchy (Arch/Wayland) and follow the system light/dark mode live; use dark mode if the OS preference is unavailable. Preserve Windows 11 portability; cross-build separately after adding a Windows target/toolchain, and validate audio/window behavior on Windows itself.
- No recording, chat, internet dependency, neural noise suppression, or pitch-shifting voice effects in this iteration.
- Prefix repository shell commands with `rtk`; do not turn hardware-dependent ignored tests on in the common workspace run.

## Review Focus

- Duplicate, removed, malformed, or late mDNS records: verify the device list updates cleanly and never shows stale selectable services.
- More than one server is discovered: verify the user connects to the selected one and the app still accepts only one peer.
- Network loss or remote disconnect during a call: verify controls and UI return to a coherent disconnected state.
- RTT timeout, reordered/lost sequence numbers, counter rollover, and insufficient samples: verify the quality state is bounded and never mistaken for a healthy zero-loss connection.
- Open/close/reopen and resize/move the mini window while connected: verify it stays always-on-top and its mute/output-volume controls match the main window.
- FFT silence, clipped input, or a dominant tone: verify RMS/FFT/phase remain finite, scaled, and labeled for a mono signal.
- EQ/effects bypass and preset switching: verify disabled processing is transparent and settings do not create a click or stall in capture.

---

### Task 1: OS appearance and shared app shell

**Files:**
- Modify: `Cargo.toml` — add the cross-platform theme mode dependency and Tokio feature.
- Modify: `crates/app/Cargo.toml` — consume the workspace dependency.
- Modify: `crates/app/src/lib.rs` — appearance state/message/subscription, semantic palettes, shell and responsive navigation.
- Test: `crates/app/src/lib.rs` — theme fallback and role/phase copy tests.

**Interfaces:**
- Add `AppearanceMode::{Light, Dark}` and a pure semantic palette mapping.
- Add `Message::AppearanceChanged(AppearanceMode)`; handling it changes no network, audio, or call state.

- [ ] **Step 1: Write failing unit tests** for light/dark palette values, unknown-mode fallback to dark, and theme changes preserving an active session.
- [ ] **Step 2: Run focused tests** with `rtk cargo test -p audiolan-app appearance -- --nocapture` and confirm they fail.
- [ ] **Step 3: Add live system theme detection** and publish changes through an iced subscription; do not poll or block the UI thread.
- [ ] **Step 4: Implement the shared software-app shell** using semantic colors, visible focus states, and responsive spacing; do not use hardware-panel styling.
- [ ] **Step 5: Run focused tests** and confirm theme switching does not reset call state.

### Task 2: Continuous LAN discovery, peer selection, and connection quality

**Files:**
- Modify: `crates/net/src/lib.rs` — publish resolved service events, handle service removal, and wait for a selected peer before client handshake.
- Modify: `crates/net/tests/connect.rs` — discovery/selection lifecycle coverage; keep multicast-dependent tests ignored.
- Modify: `crates/app/src/lib.rs` — device list state, refresh/selection/connect messages, server-active/waiting state.
- Test: unit tests for mapping resolved service records to stable peer list entries and selection behavior.

**Interfaces:**
- Add a cloneable `Peer` record containing service identity, display name, and resolved `SocketAddr`.
- Add `Event::PeerFound(Peer)`, `Event::PeerRemoved(String)`, and `Event::ServiceActive`.
- Add `Command::Connect(SocketAddr)`; the client worker continues browsing until this command, then performs the existing HELLO handshake with that address.
- Add `Event::NetworkQuality(NetworkQuality)` with `rtt_ms`, received-audio `jitter_ms`, `loss_percent`, sample sufficiency, and a simple quality grade.
- Add explicit PING/PONG packets with a nonce and matching response; keep the current liveness timeout. Measure RTT from a bounded recent-sample window. Measure jitter from audio arrival intervals and loss from wrapping sequence gaps over a rolling window; account for duplicates/reordering without double-counting and reset metrics on reconnect.
- Show “Aguardando dados” until the sample window has enough packets. Start with labels Muito boa (RTT <50ms, jitter <20ms, loss <1%), Estável (RTT <150ms, jitter <50ms, loss <3%), otherwise Instável. Never disconnect or change buffering based only on the grade.
- Server remains a single-peer listener and ignores other clients after accepting one.

- [ ] **Step 1: Add failing tests** for peer insertion/update/removal, selection of one address from multiple services, ping/pong nonce matching, RTT/jitter/loss windows, reordered/duplicate packets, sequence rollover, and server single-peer behavior.
- [ ] **Step 2: Run focused tests** with `rtk cargo test -p audiolan-net peer_list -- --nocapture`; confirm expected discovery behavior is missing.
- [ ] **Step 3: Keep the mDNS browse active** in the client worker and emit resolved/removed service events without connecting automatically.
- [ ] **Step 4: Start the existing handshake only on `Command::Connect(SocketAddr)`** and preserve its timeout, retransmission, keepalive, and UDP audio behavior.
- [ ] **Step 5: Implement the client device list and server active/waiting state** with explicit availability text and one clear connect action.
- [ ] **Step 6: Run unit tests and the ignored LAN discovery test** where multicast is available; verify no second peer is accepted.

### Task 3: Real audio analysis, equalizer, and voice processing

**Files:**
- Modify: `Cargo.toml` — add the selected FFT dependency.
- Modify: `crates/audio/Cargo.toml` — consume FFT dependency.
- Modify: `crates/audio/src/lib.rs` — analyzer snapshots, phase calculation, microphone EQ/gate/compressor/presence controls.
- Test: `crates/audio/src/lib.rs` — deterministic DSP tests for silence, known sine, bypass, and bounded output.

**Interfaces:**
- Add `AnalysisSnapshot` with `input_rms_dbfs`, `output_rms_dbfs`, `input_spectrum_db: [f32; 64]`, `output_spectrum_db: [f32; 64]`, and `dominant_phase_deg`.
- Add `AudioEngine::analysis() -> AnalysisSnapshot` and `AudioEngine::set_voice_controls(VoiceControls)`.
- `VoiceControls` contains five EQ band gains plus `noise_gate`, `compressor`, and `presence` enable/parameter values; defaults are transparent/off.
- FFT and DSP use preallocated state on the audio side; no FFT or filtering is performed in `view()` or a rendering callback.

- [ ] **Step 1: Write failing DSP tests** for silence floor, a 1 kHz input peak, phase range, unity bypass, and clipping bounds.
- [ ] **Step 2: Run focused tests** with `rtk cargo test -p audiolan-audio analysis -- --nocapture` and confirm they fail.
- [ ] **Step 3: Add a 1024-point real-time FFT analyzer** with 64 display bands, RMS dBFS, and phase of the dominant input component; expose snapshots using nonblocking atomic/shared state.
- [ ] **Step 4: Implement pre-Opus five-band EQ, noise gate, compressor, and presence shaping** with stable defaults, parameter limits, and no work on the iced thread.
- [ ] **Step 5: Run focused tests** and confirm silence, sine, bypass, bounded output, and live control updates pass.

### Task 4: Basic call controls and advanced audio views

**Files:**
- Modify: `crates/app/src/lib.rs` — device discovery view, active-call view, mute/gain controls, advanced tabs for analyzer/EQ/effects, state copy and keyboard navigation.
- Modify: `AGENTS.md` — replace the obsolete fixed-dark/minimal wave-only GUI decision with the approved modern discovery/basic/advanced app scope.
- Test: `crates/app/src/lib.rs` — navigation, state transitions, available controls, and selected-peer presentation.

**Interfaces:**
- Consumes `Peer`/network events from Task 2 and `AnalysisSnapshot`/`VoiceControls` from Task 3.
- Renders network quality with a simple grade plus RTT, jitter, and loss; distinguish insufficient samples and disconnected state.
- Keeps existing mute and output gain behavior; microphone slider remains input gain; added controls map to `VoiceControls`.
- Advanced tabs are `Analisador`, `Equalizador`, and `Efeitos de voz`; the basic mute/input/output controls remain visible outside the collapsible area.

- [ ] **Step 1: Add failing app tests** for discovered-server rows, selected peer identity, one-call state, and advanced-tab state.
- [ ] **Step 2: Run focused tests** with `rtk cargo test -p audiolan-app console -- --nocapture` and confirm they fail.
- [ ] **Step 3: Implement the client discovery and server waiting screens** with clear service status, refresh, selection, and connect/cancel actions.
- [ ] **Step 4: Implement the active call panel** with peer identity, duration, prominent mute, microphone/input and output sliders, and disconnect.
- [ ] **Step 5: Implement the collapsible analyzer/EQ/effects views** with live audio snapshots and controls mapped to the engine.
- [ ] **Step 6: Update `AGENTS.md`** to record the approved product/UI direction and audio feature scope.
- [ ] **Step 7: Run `rtk cargo fmt --check --all`, `rtk cargo check --workspace`, and `rtk cargo test --workspace`; then verify manually at minimum/default window sizes, in light/dark mode, and across connect/mute/disconnect flows.**

### Task 5: Floating mini window

**Files:**
- Modify: `crates/app/src/lib.rs` — convert the app shell to iced multi-window `daemon` state if needed; add mini-window open/close messages, per-window views, always-on-top settings, and shared controls.
- Test: `crates/app/src/lib.rs` — test that main and mini windows read/write the same mute and output-volume state and that closing the mini window leaves call state intact.

**Interfaces:**
- Add `Message::OpenMini`, `Message::CloseMini(window::Id)`, and a mini window id in app state; both windows use the same `NetHandle` and `AudioEngine`.
- Mini view contains only peer name/call status, microphone mute, output volume, and an action to focus/open the main window. It omits input gain, disconnect, EQ, FFT, and effects.
- Mini window uses `window::Level::AlwaysOnTop`, is independently movable/resizable within a compact minimum, follows the system palette, and closing it does not end the call.

- [ ] **Step 1: Add failing state tests** for shared mute/volume, mini reopen, and close without disconnect.
- [ ] **Step 2: Add multi-window daemon plumbing** while preserving the current main-window lifecycle and application state.
- [ ] **Step 3: Add compact mini view and always-on-top behavior** with comfortable mute and volume targets.
- [ ] **Step 4: Verify manually on Omarchy/Wayland** that the window floats over other apps and that the compositor permits the requested always-on-top hint; document any compositor limitation.
- [ ] **Step 5: Run workspace checks/tests and verify Linux package launch with both main-only and mini-window flows.**

### Task 6: Windows 11 cross-build readiness

- [ ] Add `x86_64-pc-windows-msvc` cross-build configuration using `cargo-xwin` after Linux/Omarchy behavior is stable.
- [ ] Resolve/build native dependencies for the target (especially Opus) and produce a Windows 11 executable from Linux.
- [ ] Run the resulting app and validate CPAL/WASAPI, mDNS, theme changes, and always-on-top behavior on Windows 11 hardware or a Windows CI runner; a successful Linux cross-build alone does not verify runtime audio behavior.
