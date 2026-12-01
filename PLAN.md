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

Single instance (`frontends/rioterm/src/instance.rs`): a plain `rio` hands a new-window request to
a running Rio started from the same executable (named pipe on Windows, Unix socket elsewhere) and
exits; with options, or when none runs, it starts as before. On Windows the requester exits about
45ms after its creation and the window takes the in-process path above.

A new window starts in the directory of the last focused window's shell (or the newest window
before any focus event), when `navigation.current-working-directory` is on: on Unix the
foreground process's directory, on Windows the one the shell last reported. A shell in WSL
reports `\\wsl.localhost\<distro>\...` with OSC 9;9, and wsl.exe started in that directory starts
in the Linux path; `[platform.windows] working-dir` gives the first window the WSL home. Tabs and
splits on Windows now inherit the reported directory too.

Next steps:

- Verify the directory a new window, tab and split start in on macOS.
- Verify that a window requested through autowind's hotkey comes to the front on Windows (the
  requester passes its foreground right with `AllowSetForegroundWindow`).
- Build and verify the single instance on macOS: the socket path, a stale socket, and the app
  activating for the new window.
- Share one wgpu instance, adapter, device and queue (and the pipelines) across windows, so a new
  window creates only its surface.
- Keep a hidden spare window (surface configured, PTY spawned) to show on request, and prepare
  the next one in the background.
- Enumerate only the backends that can be chosen, instead of `Backends::all()`.
