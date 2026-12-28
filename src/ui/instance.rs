use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::mpsc,
    thread,
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE,
    },
    Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
    },
    System::{Pipes::*, RemoteDesktop::ProcessIdToSessionId},
    UI::WindowsAndMessaging::AllowSetForegroundWindow,
};

#[derive(Default)]
pub(super) struct Instance {
    pipe: Option<File>,
    launches: Option<mpsc::Receiver<Option<PathBuf>>>,
}

impl Instance {
    pub fn start(path: Option<&Path>) -> io::Result<Option<Self>> {
        let mut session = 0;
        if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let name = format!(r"\\.\pipe\SmallGit-{session}");
        let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
        // Claim the pipe before reading or saving the tab session.
        let handle = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                1,
                4096,
                0,
                null(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            return Ok(Some(Self {
                pipe: Some(unsafe { File::from_raw_handle(handle) }),
                launches: None,
            }));
        }
        let error = io::Error::last_os_error();
        if !matches!(
            error.raw_os_error().map(|code| code as u32),
            Some(ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY)
        ) {
            return Err(error);
        }
        let mut client = loop {
            match OpenOptions::new()
                .read(true)
                .write(true)
                .security_qos_flags(SECURITY_IDENTIFICATION)
                .open(&name)
            {
                Ok(pipe) => break pipe,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    if unsafe { WaitNamedPipeW(wide.as_ptr(), 5000) } == 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Err(e) => return Err(e),
            }
        };
        let mut pid = 0;
        unsafe {
            if GetNamedPipeServerProcessId(client.as_raw_handle(), &mut pid) != 0 {
                AllowSetForegroundWindow(pid);
            }
        }
        // The first window may still be starting when another launch connects.
        client.read_exact(&mut [0])?;
        let root = path
            .map(std::path::absolute)
            .transpose()?
            .unwrap_or_default();
        writeln!(client, "{}", root.display())?;
        Ok(None)
    }

    pub fn update(&mut self, app: &mut cpui::AppControl<'_>, pending: &mut VecDeque<PathBuf>) {
        if let Some(mut pipe) = self.pipe.take() {
            let (send, receive) = mpsc::channel();
            self.launches = Some(receive);
            let wake = app.waker();
            thread::spawn(move || {
                loop {
                    let launch = read_launch(&mut pipe);
                    unsafe { DisconnectNamedPipe(pipe.as_raw_handle()) };
                    if let Ok(path) = launch {
                        if send.send(path).is_err() {
                            return;
                        }
                        wake.wake();
                    }
                }
            });
        }
        if let Some(launches) = &self.launches {
            for path in launches.try_iter() {
                pending.extend(path);
                app.focus_window(cpui::Window::MAIN);
            }
        }
    }
}

fn read_launch(pipe: &mut File) -> io::Result<Option<PathBuf>> {
    if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), null_mut()) } == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32) {
            return Err(error);
        }
    }
    pipe.write_all(&[1])?;
    let mut line = String::new();
    BufReader::new(pipe.take(128 * 1024)).read_line(&mut line)?;
    match line.strip_suffix('\n') {
        Some("") => Ok(None),
        Some(path) => Ok(Some(PathBuf::from(path))),
        None => Err(io::ErrorKind::InvalidData.into()),
    }
}
