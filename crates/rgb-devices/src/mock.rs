//! Simulated devices: everything but the hardware, for tests and for working on the interface.

use rgb_core::hardware::*;
use rgb_core::*;
use std::sync::{Arc, Mutex};

/// What a simulated device has been told to do.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Record {
    pub opened: u32,
    pub frames: u64,
    pub last: Vec<Rgb>,
    pub finished: Vec<ExitAction>,
}

#[derive(Clone)]
pub struct MockDevice {
    pub info: DeviceInfo,
    pub record: Arc<Mutex<Record>>,
    /// Makes every operation fail as if the cable had been pulled.
    pub broken: Arc<Mutex<bool>>,
}

impl MockDevice {
    pub fn new(info: DeviceInfo) -> Self {
        MockDevice { info, record: Arc::default(), broken: Arc::default() }
    }

    pub fn record(&self) -> Record {
        self.record.lock().unwrap().clone()
    }

    fn check(&self) -> Result<(), DeviceError> {
        if *self.broken.lock().unwrap() { Err(DeviceError::Gone) } else { Ok(()) }
    }
}

impl Open for MockDevice {
    fn open(&self) -> Result<Opened, DeviceError> {
        self.check()?;
        self.record.lock().unwrap().opened += 1;
        Ok(Opened { control: Box::new(self.clone()), zones: None })
    }
}

impl Control for MockDevice {
    fn apply(&mut self, colors: &[Rgb], zones: &[usize]) -> Result<(), DeviceError> {
        self.check()?;
        assert_eq!(colors.len(), zones.iter().sum::<usize>());
        let mut record = self.record.lock().unwrap();
        record.frames += 1;
        record.last.clear();
        record.last.extend_from_slice(colors);
        Ok(())
    }

    fn finish(&mut self, action: ExitAction) -> Result<(), DeviceError> {
        self.check()?;
        self.record.lock().unwrap().finished.push(action);
        Ok(())
    }
}

/// Made-up readings: a beat twice a second with a tune and a cover, a card and a processor that get
/// busy and rest, and a red ball going back and forth on a blue screen.
pub struct MockSensor {
    sense: Sense,
    start: std::time::Instant,
}

impl MockSensor {
    pub fn new(sense: Sense) -> Self {
        MockSensor { sense, start: std::time::Instant::now() }
    }
}

impl Sensor for MockSensor {
    fn read(&mut self, live: &mut Live) {
        let t = self.start.elapsed().as_secs_f32();
        let since = |period: f32| t % period;
        match self.sense {
            Sense::Sound => {
                live.bass = (-since(0.5) * 6.0).exp();
                live.treble = (-since(0.25) * 14.0).exp() * 0.6;
                live.middle = 0.5 + 0.3 * (t * 1.7).sin();
                live.level = 0.15 + 0.75 * live.bass;
                live.pitch = 0.5 + 0.5 * ((t * 4.0).floor() * 2.4).sin();
                live.flow = ((t * 2.0).floor() * 0.21 + t * 0.05).fract();
            }
            Sense::GpuTemperature => live.gpu_temperature = Some(60.0 - 22.0 * (t * 0.3).cos()),
            Sense::CpuPower => live.cpu_power = Some(100.0 - 65.0 * (t * 0.7).cos()),
            Sense::Screen => {
                let ball = 7.5 + 7.5 * t.sin();
                let near = |i: u8| (1.0 - (f32::from(i) - ball).abs() / 3.0).max(0.0);
                let color = |i| Rgb::new((near(i) * 255.0) as u8, 0, (90.0 - near(i) * 90.0) as u8);
                live.screen = (0..16).map(color).collect();
            }
            Sense::Cover => {
                live.cover = [(255, 90, 0), (255, 0, 60), (90, 0, 200)]
                    .map(|(r, g, b)| Rgb::new(r, g, b))
                    .into();
            }
        }
    }
}

/// A PC with a keyboard that is not known and a mouse that can be asked.
pub fn survey(ask: bool) -> Hardware {
    let device = |id: &str, name: &str, next| UsbDevice {
        id: id.into(),
        revision: "0100".into(),
        name: name.into(),
        entry: None,
        next,
        interfaces: Vec::new(),
        collections: Vec::new(),
        asked: None,
    };
    let mut mouse = device("1234:0002", "Talkative Mouse", Next::Ask);
    if ask {
        mouse.next = Next::Known;
        let protocol = "simulated".into();
        mouse.asked = Some(Asked { protocol, lights: true, exchanges: Vec::new() });
    }
    let card = Graphics {
        id: "1234:0004 1234:0005".into(),
        name: "Unknown Graphics Card".into(),
        entry: None,
        next: Next::LookUp,
    };
    Hardware {
        kind: KIND.into(),
        version: VERSION,
        windows: "0".into(),
        board: Board { name: "Simulated".into(), ..Board::default() },
        usb: vec![
            device("1234:0001", "Mystery Keyboard", Next::Record),
            mouse,
            device("1234:0003", "Memory Stick", Next::Unlikely),
        ],
        graphics: vec![card],
        ..Hardware::default()
    }
}

/// A backend whose devices can be plugged in and pulled out by a test.
#[derive(Clone, Default)]
pub struct MockBackend {
    pub devices: Arc<Mutex<Vec<MockDevice>>>,
}

impl MockBackend {
    /// One device of each common kind.
    pub fn demo() -> Self {
        const COMMON: &[ExitKind] = &[ExitKind::TurnOff, ExitKind::KeepLast, ExitKind::StaticColor];
        let device = |id: &str, name: &str, category, zones, support, exits: &[ExitKind]| {
            MockDevice::new(DeviceInfo {
                id: format!("mock:{id}"),
                name: name.into(),
                manufacturer: "Simulated".into(),
                category,
                connection: Connection::Virtual,
                support,
                hardware_id: "No hardware".into(),
                driver: "mock".into(),
                zones,
                exit_actions: exits.into(),
                max_fps: 60.0,
                gamma: 1.0,
                icon: None,
            })
        };
        let mut header = Zone::strip("argb-1", "Header 1", 30, 0.5);
        header.resizable_to = Some(120);
        let unused = Zone { resizable_to: Some(120), ..Zone::strip("argb-2", "Header 2", 0, 0.5) };
        let devices = vec![
            device(
                "gpu",
                "Triple-Fan Graphics Card",
                Category::GraphicsCard,
                vec![
                    Zone::strip("logo", "Logo", 3, 0.1),
                    Zone::strip("fans", "Fan strips", 12, 0.7),
                ],
                Support::Verified,
                COMMON,
            ),
            device(
                "motherboard",
                "ATX Motherboard",
                Category::Motherboard,
                vec![Zone::strip("shroud", "I/O shroud", 5, 0.2), header, unused],
                Support::Experimental { note: "A stand-in for a driver nobody has tested.".into() },
                COMMON,
            ),
            device(
                "mouse",
                "Two-Zone Mouse",
                Category::Mouse,
                vec![
                    Zone::new("primary", "Primary", vec![[0.2, 0.4]]),
                    Zone::new("logo", "Logo", vec![[0.5, 0.9]]),
                ],
                Support::Verified,
                &[ExitKind::Release, ExitKind::TurnOff, ExitKind::KeepLast, ExitKind::StaticColor],
            ),
            device(
                "keyboard",
                "Mystery Keyboard",
                Category::Keyboard,
                Vec::new(),
                Support::Unsupported { reason: "A stand-in for hardware without a driver.".into() },
                &[],
            ),
        ];
        MockBackend { devices: Arc::new(Mutex::new(devices)) }
    }
}

impl Backend for MockBackend {
    fn name(&self) -> &'static str {
        "mock"
    }

    fn detect(&self) -> Result<Vec<Detected>, String> {
        let devices = self.devices.lock().unwrap();
        Ok(devices
            .iter()
            .map(|d| Detected {
                info: d.info.clone(),
                open: d.info.is_supported().then(|| Box::new(d.clone()) as Box<dyn Open>),
            })
            .collect())
    }
}
