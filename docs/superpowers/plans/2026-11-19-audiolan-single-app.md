# Audiolan Single App Implementation Plan

> **For agentic workers:** Implement inline in this worktree, following the project feature-development workflow. Steps use checkbox syntax.

**Goal:** Replace separate client/server launchers with one Audiolan executable that offers both roles in the main full-duplex LAN call screen.

**Architecture:** Keep the current network and audio crates. Add one desktop binary; start it in client discovery mode and add a guarded role-switch message that drops the old worker before starting the other role. Keep the current main call UI and expose two explicit mode actions.

**Tech Stack:** Rust workspace, iced 0.13, Tokio, CPAL, Opus, mDNS-SD, cargo-xwin.

**Spec:** `docs/superpowers/specs/2026-11-19-audiolan-single-app-design.md`

## Global Constraints

- Keep UDP, mDNS, Opus at 48 kHz, CPAL, Tokio, and one peer per call.
- Keep full-duplex audio on both computers and do not record audio.
- Keep GUI work non-blocking and route role changes through the existing network worker lifecycle.
- Keep Linux Omarchy and Windows 11 as targets; Windows build uses `cargo-xwin` and static Opus.

## Review Focus

- Switching from client discovery to server mode drops the old worker before creating a new one.
- The UI and update handler both prevent role changes during a connected call.
- Starting the only executable opens the existing main screen and begins LAN discovery.
- The workspace and Windows script produce only `audiolan` / `audiolan.exe` as desktop binaries.
- The Windows cross-build compiles, while Windows runtime behavior remains a manual platform check.

---

### Task 1: Add the unified desktop binary

**Files:**
- Create: `crates/audiolan/Cargo.toml`
- Create: `crates/audiolan/src/main.rs`
- Modify: `Cargo.toml`
- Remove from workspace: `crates/client`, `crates/server`

- [x] Add a thin `audiolan` binary calling the shared GUI with `Role::Client` as the initial role.
- [x] Make `crates/audiolan` the only desktop executable in workspace members and retire the old fixed-role launchers.
- [x] Update run instructions and product architecture in `README.md` and `AGENTS.md`.
- [x] Check `cargo run -p audiolan` and `cargo check --workspace`.

### Task 2: Add explicit role choice to the main screen

**Files:**
- Modify: `crates/app/src/lib.rs`
- Modify: `crates/app/src/layout.rs`

- [x] Add `Message::ChooseRole(Role)` and a guarded handler that clears the prior worker and its peer state before restarting in the chosen role.
- [x] Add “Conectar” and “Criar chamada” actions to the main view; mark the active mode and disable both while connected.
- [x] Keep the current selected-peer list, live call controls, mini window, and advanced page behavior.
- [x] Run `cargo fmt --check --all`, `cargo check --workspace`, and inspect the Linux app UI at startup. Role switching was compile-checked but not manually clicked.

### Task 3: Produce one Windows executable

**Files:**
- Modify: `README.md`
- Modify: `scripts/build-windows.sh` only if output messages need an explicit filename.

- [x] Run `bash scripts/build-windows.sh` and confirm `target/x86_64-pc-windows-msvc/release/audiolan.exe` exists and is a PE32+ x64 executable.
- [x] Confirm the script no longer emits `client.exe` or `server.exe` as workspace products.
- [x] Package `audiolan.exe` with concise Windows LAN instructions for later USB transfer.
- [x] Record that native Windows 11 runtime validation remains outstanding on this Linux host.
