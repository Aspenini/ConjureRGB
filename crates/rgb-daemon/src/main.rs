//! `conjured`, the background engine: the tray icon and the pipe around [`rgb_daemon::Engine`].
//!
//! `--simulate` runs it with simulated devices only; no hardware is looked for or touched.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("the engine runs on Windows only so far");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() {
    if let Err(message) = windows::run() {
        // There is no console and nobody may be watching, so the log is where this belongs.
        if let Ok(paths) = rgb_core::Paths::discover() {
            rgb_core::Logger::new(&paths.log_file(), rgb_core::LogLevel::Normal).warn(message);
        }
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod windows {
    use rgb_core::ipc::{self, LightingChange, Request, Response};
    use rgb_core::{Backend, LogLevel, Logger, Paths};
    use rgb_daemon::{CloseAura, Engine, Environment, OpenSensor, StopReason};
    use rgb_platform_windows::pipe::{BindError, Server};
    use rgb_platform_windows::{apps, aura, launch_sibling, sensors, shell, system};
    use std::fs::File;
    use std::io::BufReader;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    pub fn run() -> Result<(), String> {
        let mut simulate = false;
        for argument in std::env::args().skip(1) {
            match argument.as_str() {
                "--simulate" => simulate = true,
                other => return Err(format!("unknown option {other}")),
            }
        }
        let paths = Paths::discover()?;
        let mut server = match Server::bind(&paths) {
            Ok(server) => server,
            Err(BindError::AlreadyRunning) => return Ok(()),
            Err(BindError::Io(e)) => return Err(format!("cannot open the local pipe: {e}")),
        };
        let log = Logger::new(&paths.log_file(), LogLevel::Normal);
        std::panic::set_hook(Box::new(move |panic| log.warn(panic)));

        let backends: Vec<Box<dyn Backend>> = if simulate {
            vec![Box::new(rgb_devices::mock::MockBackend::demo())]
        } else {
            rgb_backends::all()
        };
        let sensors: OpenSensor = if simulate {
            Box::new(|sense, _| Box::new(rgb_devices::mock::MockSensor::new(sense)))
        } else {
            Box::new(sensors::open)
        };
        // One that is running once, and never the real one.
        let running = AtomicBool::new(true);
        let close_aura: CloseAura = if simulate {
            Box::new(move || running.swap(false, Ordering::SeqCst).then_some(Ok(())))
        } else {
            Box::new(aura::close)
        };
        let isolated = paths.instance.is_some();
        let engine = Arc::new(Engine::start(Environment {
            paths,
            backends,
            conflicts: Box::new(system::lighting_conflicts),
            aura_installed: Box::new(move || !simulate && aura::installed()),
            close_aura,
            notify: Box::new(shell::notify),
            sensors,
            sound_apps: Box::new(apps::list),
            survey: if simulate {
                Box::new(rgb_devices::mock::survey)
            } else {
                Box::new(rgb_backends::survey)
            },
            start_at_login: Box::new(move |on| {
                if isolated {
                    return Err("this instance uses its own folder".into());
                }
                let program = std::env::current_exe().map_err(|e| e.to_string())?;
                system::set_start_at_login(&program, on).map_err(|e| e.to_string())
            }),
        }));
        let for_clients = engine.clone();
        let result = shell::run(Box::new(Shell(engine.clone())), move |quitter| {
            let accept = move || {
                loop {
                    match server.accept() {
                        Ok(pipe) => {
                            let engine = for_clients.clone();
                            let _ = std::thread::Builder::new()
                                .name("client".into())
                                .stack_size(512 * 1024)
                                .spawn(move || serve(&engine, pipe, quitter));
                        }
                        // All connections are in use, or a client left before it was greeted.
                        Err(_) => std::thread::sleep(Duration::from_millis(50)),
                    }
                }
            };
            std::thread::Builder::new()
                .name("pipe".into())
                .stack_size(128 * 1024)
                .spawn(accept)
                .expect("the system can start a thread");
        });
        engine.stop(StopReason::Exit);
        result.map_err(|e| format!("cannot create the tray window: {e}"))
    }

    fn serve(engine: &Engine, pipe: File, quitter: shell::Quitter) {
        let mut pipe = BufReader::new(pipe);
        loop {
            let request = match ipc::receive::<Request>(&mut pipe) {
                Ok(Some(request)) => request,
                Ok(None) => return,
                Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => return,
                Err(e) => {
                    let message = format!("the message was not understood: {e}");
                    let _ = ipc::send(pipe.get_mut(), &Response::Error { message });
                    return;
                }
            };
            let quit = request == Request::Quit;
            let sent = ipc::send(pipe.get_mut(), &engine.handle(request));
            if quit {
                quitter.quit();
            }
            if sent.is_err() {
                return;
            }
        }
    }

    struct Shell(Arc<Engine>);

    impl shell::Events for Shell {
        fn open(&self) {
            let _ = launch_sibling("ConjureRGB.exe", &[]);
        }

        fn is_paused(&self) -> bool {
            self.0.is_paused()
        }

        fn set_paused(&self, paused: bool) {
            let change = LightingChange { paused: Some(paused), ..Default::default() };
            self.0.handle(Request::SetLighting { change });
        }

        fn profiles(&self) -> (Vec<String>, String) {
            self.0.profiles()
        }

        fn use_profile(&self, name: &str) {
            self.0.handle(Request::UseProfile { name: name.into() });
        }

        fn suspend(&self) {
            self.0.suspend();
        }

        fn resume(&self) {
            self.0.resume();
        }

        fn end_session(&self) {
            self.0.stop(StopReason::Shutdown);
        }

        fn devices_changed(&self) {
            self.0.rescan();
        }
    }
}
