# Differences from upstream

How the `yubrot-fork` branch differs from [Rio](https://github.com/raphamorim/rio) (`upstream`).

## Features

- **Custom effect shaders** (`[effects.custom]`): a chain of external WGSL files run as full-panel post-processing per panel, with named parameters, hot reload, error recovery, panel focus, theme colors, cursor history and typing events exposed to shaders. Runs on wgpu and Metal (the Metal path is type-checked only); `[platform.<os>.effects.custom]` overrides it. See [misc/effects/README.md](misc/effects/README.md) for the API and examples.
  - wgpu now draws in the Metal backend's order: background image, per-panel images around the grid passes, then UI quads (upstream's background image covered the grids).
- **Single instance**: a plain `rio` hands a new-window request to a running Rio started from the same executable (a named pipe on Windows, a Unix socket elsewhere) and exits. With options, or when none runs, it starts a process as before.
- **New windows start where the focused one is**: a new window takes the working directory of the focused Rio window's shell (the foreground process's on Unix, the one the shell reported on Windows); with no Rio window focused, it starts in `working-dir`. On Windows, tabs and splits inherit it too.
- **`[platform.<os>] working-dir`**: overrides the top-level `working-dir` per platform, as `shell` already can (e.g. `'\\wsl.localhost\<distro>\home\<user>'` on Windows only).
- **OSC 7 takes WSL's shares**: `file:////wsl.localhost/<distro>/...` (or `wsl$`) is this machine's own Linux file system, which Windows can start a shell in, where upstream refuses every share. Bare paths and OSC 9;9 refuse them as upstream does.
- **Tab title `BASENAME` variable**: the last component of the OSC 7 working directory. `RELATIVE_PATH` works with Windows paths: the home directory becomes `~`, and the path is split and joined with `\`.
- **`RIO_STARTUP_TRACE=<file>`**: appends timestamps of each startup step, from process creation or a window request to the first frame.

## Windows

- **Custom title bar** with `decorations = "Transparent"`: the title bar is drawn in the window body, keeping the DWM frame, native dragging, resize border and caption buttons (Snap Layouts included). `rio-window` gains `with_custom_titlebar`, `set_titlebar_layout` and `WindowEvent::CaptionButtonsChanged`.
- **Window chrome and backdrop follow `force-theme`** (`DWMWA_USE_IMMERSIVE_DARK_MODE`), applied at window creation too.
- **No redirection bitmap by default for a see-through window** (opacity < 1 or blur), which covered the backdrop until a resize. `windows-use-no-redirection-bitmap` still overrides it.
- **Key releases aren't reported as repeats** when the key-down was swallowed by a keyboard hook; the kitty encoder checks `Released` before `repeat`.
- **The exe icon is embedded when cross-compiling** (`embed-resource` instead of `winres`).

## UI

- The tab strip title is 14px.
- UI text glyphs snap to whole device pixels, so a centred title no longer drops or doubles glyph rows.

## Development

- mise tasks for Windows (cross-compiled from WSL) and macOS (delegating to upstream's `Makefile`); see [AGENTS.md](AGENTS.md).
- A `fast` Cargo profile: release optimizations without LTO, with incremental builds.
- The release profile uses thin LTO, 16 codegen units and line-tables-only debug info instead of fat LTO, one codegen unit and full debug info: rebuilding `rioterm` takes ~20 s instead of ~4 min, for a ~10% larger `rio.exe`.
- `AGENTS.md`, `PLAN.md`, this file, and the `sync-upstream` skill (`.agents/skills`).
