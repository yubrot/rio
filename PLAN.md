# PLAN

## Instant new windows

Goal: running `rio` (e.g. from autowind's `new-terminal`) shows a usable window at once. A
running Rio takes the request and opens the window in its own process; that path is made fast.
Shell startup (wsl, zsh) is out of scope.

`RIO_STARTUP_TRACE=<file>` appends the timestamp of each startup step
(`frontends/rioterm/src/startup_trace.rs`). Measured on Windows (fast profile, Vulkan, translucent
window), from the request to the first frame:

| Step | New process | Window in a running Rio |
| --- | --- | --- |
| Process creation to `main` | 30ms | - |
| Config | 45ms | - |
| Font library | 70ms | - |
| OS window | 45ms | 20-30ms |
| wgpu instance | 215-235ms | 75ms |
| Adapter enumeration (all backends) | 260-290ms | 50ms |
| Device | 45ms | 40-50ms |
| Surface configuration | 170-180ms | 35-40ms |
| PTY spawn | 65ms | 10ms |
| First frame | 1.0-1.1s | 260-310ms |

Restricting wgpu to Vulkan (`WGPU_BACKEND=vulkan`) cut adapter enumeration to 15ms.

Next steps:

- Single instance: `rio` hands its request to a running Rio (named pipe on Windows, Unix socket
  on macOS) and exits, or starts as before when none runs.
- Share one wgpu instance, adapter, device and queue (and the pipelines) across windows, so a new
  window creates only its surface.
- Keep a hidden spare window (surface configured, PTY spawned) to show on request, and prepare
  the next one in the background.
- Enumerate only the backends that can be chosen, instead of `Backends::all()`.
