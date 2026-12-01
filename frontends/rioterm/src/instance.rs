//! Single instance: a plain `rio` hands a new-window request to a running Rio started from the
//! same executable and exits, so the window opens in that process without the cost of a new one.
//! Windows uses a named pipe, other platforms a Unix socket; the first Rio to claim it serves.

use crate::event::EventProxy;
use rio_backend::event::{RioEvent, RioEventType, WindowId};
use std::io::{BufRead, BufReader, Write};

const REQUEST: &str = "rio-instance 1 new-window\n";
const ACCEPTED: &str = "ok\n";

pub enum Instance {
    /// A running Rio took the request; this process should exit.
    Forwarded,
    /// This process serves later requests.
    Primary(Server),
    /// Another process could not be reached nor the endpoint claimed.
    Standalone,
}

/// Forwards the request to a running Rio, or claims the endpoint for this process.
pub fn claim() -> Instance {
    let name = endpoint_name();
    if forward(&name) {
        return Instance::Forwarded;
    }
    match Server::bind(&name) {
        Some(server) => Instance::Primary(server),
        // Another Rio claimed it meanwhile.
        None if forward(&name) => Instance::Forwarded,
        None => Instance::Standalone,
    }
}

fn forward(name: &str) -> bool {
    let Some(stream) = connect(name) else {
        return false;
    };
    let mut reader = BufReader::new(stream);
    if reader.get_mut().write_all(REQUEST.as_bytes()).is_err() {
        return false;
    }
    let mut reply = String::new();
    let accepted = reader.read_line(&mut reply).is_ok() && reply == ACCEPTED;
    if !accepted {
        tracing::warn!("a running Rio refused the new-window request: {reply:?}");
    }
    accepted
}

/// Answers one connection: a known request opens a window.
fn handle<S: std::io::Read + Write>(stream: S, proxy: &EventProxy) {
    let mut reader = BufReader::new(stream);
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    let reply = if request == REQUEST {
        proxy.send_event(RioEventType::Rio(RioEvent::CreateWindow), WindowId::from(0));
        ACCEPTED
    } else {
        "unsupported\n"
    };
    let _ = reader.get_mut().write_all(reply.as_bytes());
}

/// Identifies the executable, so a development build never reaches an installed Rio.
fn executable_hash() -> String {
    let path = std::env::current_exe()
        .ok()
        .and_then(|path| path.canonicalize().ok().or(Some(path)))
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    #[cfg(windows)]
    let path = path.to_lowercase();
    // FNV-1a, stable across builds unlike std's hasher.
    let hash = path.bytes().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}

#[cfg(windows)]
use pipe::*;

#[cfg(windows)]
mod pipe {
    use super::*;
    use std::fs::File;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows_sys::Win32::Foundation::{
        GetLastError, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, WaitNamedPipeW,
        PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

    pub fn endpoint_name() -> String {
        // Pipe names are machine-wide, so the session keeps other logons apart.
        let mut session = 0;
        unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
        format!(r"\\.\pipe\rio-{session}-{}", executable_hash())
    }

    fn wide(name: &str) -> Vec<u16> {
        name.encode_utf16().chain(Some(0)).collect()
    }

    pub fn connect(name: &str) -> Option<File> {
        for _ in 0..2 {
            match std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(name)
            {
                Ok(pipe) => {
                    // Lets the running Rio bring its new window to the foreground, a right
                    // this process holds as the one just started by the user.
                    let mut pid = 0;
                    if unsafe {
                        GetNamedPipeServerProcessId(
                            pipe.as_raw_handle() as HANDLE,
                            &mut pid,
                        )
                    } != 0
                    {
                        unsafe { AllowSetForegroundWindow(pid) };
                    }
                    return Some(pipe);
                }
                Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    unsafe { WaitNamedPipeW(wide(name).as_ptr(), 1000) };
                }
                Err(_) => return None,
            }
        }
        None
    }

    pub struct Server {
        name: String,
        pipe: File,
    }

    fn create_pipe(name: &str, first: bool) -> Option<File> {
        let flags = PIPE_ACCESS_DUPLEX
            | if first {
                FILE_FLAG_FIRST_PIPE_INSTANCE
            } else {
                0
            };
        let handle = unsafe {
            CreateNamedPipeW(
                wide(name).as_ptr(),
                flags,
                PIPE_TYPE_BYTE
                    | PIPE_READMODE_BYTE
                    | PIPE_WAIT
                    | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                512,
                512,
                0,
                std::ptr::null(),
            )
        };
        (handle != INVALID_HANDLE_VALUE).then(|| unsafe { File::from_raw_handle(handle) })
    }

    impl Server {
        pub fn bind(name: &str) -> Option<Server> {
            let pipe = create_pipe(name, true)?;
            Some(Server {
                name: name.to_owned(),
                pipe,
            })
        }

        pub fn serve(self, proxy: EventProxy) {
            let Server { name, mut pipe } = self;
            std::thread::Builder::new()
                .name("rio-instance".into())
                .spawn(move || loop {
                    let connected = unsafe {
                        ConnectNamedPipe(
                            pipe.as_raw_handle() as HANDLE,
                            std::ptr::null_mut(),
                        )
                    };
                    if connected == 0 && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED
                    {
                        continue;
                    }
                    // The next instance waits before this one is handled, so a client never
                    // finds the name missing.
                    let Some(next) = create_pipe(&name, false) else {
                        tracing::warn!(
                            "rio-instance: cannot create the next pipe instance"
                        );
                        return;
                    };
                    handle(std::mem::replace(&mut pipe, next), &proxy);
                })
                .expect("spawn the instance thread");
        }
    }
}

#[cfg(unix)]
use socket::*;

#[cfg(unix)]
mod socket {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};

    pub fn endpoint_name() -> String {
        // macOS's temp dir is per user; elsewhere the uid keeps users apart in /tmp.
        let dir = dirs::runtime_dir().unwrap_or_else(std::env::temp_dir);
        let uid = unsafe { libc::getuid() };
        dir.join(format!("rio-{uid}-{}.sock", executable_hash()))
            .to_string_lossy()
            .into_owned()
    }

    pub fn connect(name: &str) -> Option<UnixStream> {
        UnixStream::connect(name).ok()
    }

    pub struct Server {
        listener: UnixListener,
    }

    impl Server {
        pub fn bind(name: &str) -> Option<Server> {
            let listener = match UnixListener::bind(name) {
                Ok(listener) => listener,
                // A socket nobody answers is left by a Rio that died.
                Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
                    if UnixStream::connect(name).is_ok() {
                        return None;
                    }
                    std::fs::remove_file(name).ok()?;
                    UnixListener::bind(name).ok()?
                }
                Err(_) => return None,
            };
            let _ =
                std::fs::set_permissions(name, std::fs::Permissions::from_mode(0o600));
            Some(Server { listener })
        }

        pub fn serve(self, proxy: EventProxy) {
            std::thread::Builder::new()
                .name("rio-instance".into())
                .spawn(move || {
                    for stream in self.listener.incoming().flatten() {
                        handle(stream, &proxy);
                    }
                })
                .expect("spawn the instance thread");
        }
    }
}
