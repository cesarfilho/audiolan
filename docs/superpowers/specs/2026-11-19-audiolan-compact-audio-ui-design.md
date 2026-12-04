# Audiolan compact call and analysis hierarchy

## Intent

Make the call screen useful in narrow tiled windows by prioritizing live call controls once a peer is connected. Keep peer discovery first before a call, collapse the duplicate advanced section on startup, and avoid presenting the absolute phase angle of a mono FFT as a phase comparison.

## Goals

- On compact windows, show call controls before discovery only during an active call; keep discovery first while browsing, connecting, or disconnected.
- After a compact client connects from a scrolled discovery list, return the call page to its top so the newly prioritized controls are visible.
- Keep the compact navigation breakpoint reachable by normal resizing.
- Permit intermediate gain values in both the main and mini controls, and prevent peer selection or reconnection while a session is active.
- Start the call dashboard with its inline advanced section collapsed; the dedicated Advanced page remains available.
- Represent phase as an optional relative measurement. The current single-channel analyzer has no reference signal, so it publishes no phase measurement and the UI omits that metric.
- Preserve current Iced navigation, theme, real network/audio values, and controls.

## Non-goals

- No new audio engine, capture path, calibration, second-channel reference, or phase measurement algorithm.
- No visual rebrand, framework/dependency change, or redesign of the mini controller.

## Approaches

- Keep discovery first at every window size and rely on scrolling. Rejected because active-call mute and volume remain below the discovery content in the narrow tiled layout.
- Always show call controls first. Rejected because a disconnected client would have to scroll past call controls to find discovered computers.
- Reorder the compact dashboard by state: discovery first before connection, controls first during an active call. Selected because the first visible task follows what the user needs in each state.

Use the existing iced shell and state. Collapse inline advanced analysis initially because a dedicated Advanced page already exists. Treat phase as a nullable relative measurement; the current mono analyzer leaves it absent until a real reference-capable measurement is implemented.

## Constraints

- Keep the one-server/one-client LAN call model and existing network/audio lifecycles.
- Never display fabricated metrics or peers.
- Make no change to platform support or external dependencies.

## Acceptance

- Tests prove compact panel order for connected and not-connected states, default collapsed analysis, and omitted phase output when no relative measurement exists.
- Tests cover active-session peer action guards, compact call scroll reset conditions, minimum size below the compact navigation breakpoint, and 1% gain granularity.
- Audio tests prove a mono FFT does not claim relative phase.
- Workspace tests/check/format pass, and Linux UI remains launchable.
