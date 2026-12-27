use crate::pipe;
use rgb_core::Paths;
use rgb_core::ipc::{self, Request, Response};
use std::fs::File;
use std::io::{self, BufReader};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A connection to the engine.
pub struct Client {
    pipe: BufReader<File>,
}

impl Client {
    /// `NotFound` means the engine is not running.
    pub fn connect(paths: &Paths) -> io::Result<Self> {
        pipe::connect(paths).map(|file| Client { pipe: BufReader::new(file) })
    }

    pub fn request(&mut self, request: &Request) -> io::Result<Response> {
        ipc::send(self.pipe.get_mut(), request)?;
        ipc::receive(&mut self.pipe)?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::UnexpectedEof, "the engine closed the connection")
        })
    }
}

/// Starts a program that sits next to this one, detached from this one's console.
pub fn launch_sibling(name: &str, arguments: &[&str]) -> io::Result<()> {
    const DETACHED_PROCESS: u32 = 0x8;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
    let program = std::env::current_exe()?.with_file_name(name);
    if !program.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is missing", program.display()),
        ));
    }
    let folder = program.parent().unwrap_or(&program).to_owned();
    Command::new(&program)
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(drop)
}

/// Connects to the engine, starting it first if it is not running.
pub fn start_engine(paths: &Paths, arguments: &[&str]) -> io::Result<Client> {
    match Client::connect(paths) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        other => return other,
    }
    launch_sibling("conjured.exe", arguments)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match Client::connect(paths) {
            Err(e) if e.kind() == io::ErrorKind::NotFound && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the engine did not start"));
            }
            other => return other,
        }
    }
}
