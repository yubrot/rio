//! Timestamps of the steps from a process or window request to the first prompt, appended as
//! `epoch_us<TAB>pid<TAB>window<TAB>step` lines to the file named by `RIO_STARTUP_TRACE`.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

// Output is logged only this long after a window starts, so a session stays short.
const TRACKED_US: u128 = 3_000_000;
const MAX_OUTPUTS: u32 = 100;

struct Trace {
    file: File,
    windows: HashMap<u64, WindowTrace>,
}

struct WindowTrace {
    started_us: u128,
    outputs: u32,
    framed: bool,
}

static TRACE: OnceLock<Option<Mutex<Trace>>> = OnceLock::new();

fn trace() -> Option<&'static Mutex<Trace>> {
    TRACE
        .get_or_init(|| {
            let path = std::env::var_os("RIO_STARTUP_TRACE")?;
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()?;
            Some(Mutex::new(Trace {
                file,
                windows: HashMap::new(),
            }))
        })
        .as_ref()
}

fn now_us() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros())
}

fn write(trace: &mut Trace, us: u128, window: Option<u64>, step: &str) {
    let window = window.map_or_else(|| "-".to_owned(), |w| w.to_string());
    // One write per line, so processes appending to the same file never interleave.
    let line = format!("{us}\t{}\t{window}\t{step}\n", std::process::id());
    let _ = trace.file.write_all(line.as_bytes());
}

pub fn mark(window: Option<u64>, step: &str) {
    if let Some(trace) = trace() {
        let mut trace = trace.lock().unwrap();
        write(&mut trace, now_us(), window, step);
    }
}

/// Lets the renderer mark its own setup steps.
pub fn hook_renderer() {
    if trace().is_some() {
        let _ = rio_backend::sugarloaf::STARTUP_TRACE.set(|step| mark(None, step));
    }
}

/// Marks the process creation time the OS recorded, before any of rio's code ran.
pub fn mark_process_created() {
    let Some(trace) = trace() else { return };
    if let Some(us) = process_created_us() {
        write(&mut trace.lock().unwrap(), us, None, "process-created");
    }
}

#[cfg(windows)]
fn process_created_us() -> Option<u128> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return None;
    }
    // FILETIME counts 100 ns ticks since 1601-01-01.
    let ticks =
        (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    (u128::from(ticks) / 10).checked_sub(11_644_473_600_000_000)
}

#[cfg(not(windows))]
fn process_created_us() -> Option<u128> {
    None
}

/// Starts tracking a window's output and first frame.
pub fn window_started(window: impl Into<u64>) {
    let Some(trace) = trace() else { return };
    let mut trace = trace.lock().unwrap();
    let us = now_us();
    let id = window.into();
    trace.windows.insert(
        id,
        WindowTrace {
            started_us: us,
            outputs: 0,
            framed: false,
        },
    );
    write(&mut trace, us, Some(id), "screen-ready");
}

/// The terminal of the window was damaged, by PTY output in practice.
pub fn output(window: impl Into<u64>) {
    let Some(trace) = trace() else { return };
    let mut trace = trace.lock().unwrap();
    let us = now_us();
    let id = window.into();
    let Some(state) = trace.windows.get_mut(&id) else {
        return;
    };
    if state.outputs >= MAX_OUTPUTS || us - state.started_us > TRACKED_US {
        return;
    }
    state.outputs += 1;
    let step = if state.outputs == 1 {
        "first-output"
    } else {
        "output"
    };
    write(&mut trace, us, Some(id), step);
}

pub fn frame(window: impl Into<u64>) {
    let Some(trace) = trace() else { return };
    let mut trace = trace.lock().unwrap();
    let id = window.into();
    let Some(state) = trace.windows.get_mut(&id) else {
        return;
    };
    if state.framed {
        return;
    }
    state.framed = true;
    write(&mut trace, now_us(), Some(id), "first-frame");
}
