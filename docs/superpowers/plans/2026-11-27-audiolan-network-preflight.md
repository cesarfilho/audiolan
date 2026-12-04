# Audiolan Network Preflight Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Show useful, non-blocking network readiness diagnostics at startup and when hosting on Linux and Windows.

**Architecture:** Extend the existing network worker events with typed local-network, discovery, and server-ready results. Store those results in the iced app and show a compact diagnostic summary on the main call screen. Use existing mDNS discovery and UDP server startup; do not inspect or change firewall rules.

**Tech Stack:** Rust workspace, Tokio, mdns-sd, if-addrs, iced.

**Spec:** `docs/superpowers/specs/2026-11-27-audiolan-network-preflight-design.md`

## Global Constraints

- LAN only; no external connectivity probes.
- Preserve the UDP transport on port 47823 and mDNS service `_audiolan._udp.local.`.
- Keep network work on the existing worker thread; never block `view()` or the UI thread.
- Do not alter OS firewall rules or ask for administrator privileges.
- Treat “no peer found” as an inconclusive result, not proof that the firewall is blocking traffic.
- Implement only in the shared Rust code so Linux and Windows use the same checks.

## Review Focus

- No usable local IPv4 address: show unavailable network state without crashing or claiming a firewall failure.
- UDP/47823 already occupied: show the actual bind error and preserve the existing reconnect behavior.
- mDNS daemon or browse startup failure: display the specific error and a useful next step.
- mDNS starts but no peer appears: continue browsing and identify same-network/firewall checks as possible causes.
- Server bind and mDNS registration succeed: show local service readiness without claiming remote reachability.

---

### Task 1: Emit typed network readiness events

**Files:**
- Modify: `crates/net/src/lib.rs`

**Interfaces:**
- Add public `NetworkDiagnostic` variants for local IPv4 availability, mDNS browse readiness, and server service readiness. The UI combines the reported local IPv4 with the shared UDP port constant.
- Add `Event::NetworkDiagnostic(NetworkDiagnostic)`.
- Keep failures on the existing `Event::Disconnected(String)` path so error and reconnect behavior remain consistent.

- [x] Emit local IPv4 availability from both `run_client` and `run_server` using the existing `local_ipv4()` helper.
- [x] Emit mDNS browse readiness only after `ServiceDaemon::browse` succeeds.
- [x] Emit server readiness only after UDP/47823 binds and mDNS registration succeeds; the UI displays the reported local IPv4 and UDP/47823.
- [x] Preserve bind, browse, and registration error strings for display by the app.

### Task 2: Present startup and hosting diagnostics

**Files:**
- Modify: `crates/app/src/lib.rs`
- Modify: `crates/app/src/layout.rs`

**Interfaces:**
- Add app state to retain the latest `NetworkDiagnostic` values and whether a client search has remained peerless for 10 seconds.
- Handle `NetEvent::NetworkDiagnostic` in `Message::Tick` without blocking.
- Render diagnostic labels through the existing call/discovery page, with text for “buscando”, “serviço local ativo”, port errors, and inconclusive peerless discovery.

- [x] Reset diagnostic state when changing roles or restarting discovery.
- [x] Preserve real peer discovery as the signal that the remote Audiolan service was found.
- [x] After 10 seconds with no peer, show that the app is still searching and suggest checking that both devices share a LAN and that multicast/UDP is allowed; do not label the firewall as the confirmed cause.
- [x] In server mode, show the local IPv4 and UDP port only after the worker confirms bind and mDNS registration.
- [x] Keep labels at or above the existing 12 px caption minimum and preserve compact-window layout behavior.

### Task 3: Build the Linux and Windows release targets

**Files:**
- No source changes expected.

- [x] Run `cargo build --release -p audiolan` and confirm it produces `target/release/audiolan`.
- [x] Run `bash scripts/build-windows.sh` and confirm it produces `target/x86_64-pc-windows-msvc/release/audiolan.exe`.
- [x] Confirm both release artifacts contain the diagnostics copy and server/discovery UI strings.

Automated tests are intentionally omitted from this plan; the user requested the startup feature, not a test suite or test run.
