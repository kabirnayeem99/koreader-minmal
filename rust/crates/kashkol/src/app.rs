//! The event loop: one channel of events in, pictures out. It knows nothing of
//! the hardware, so the desktop backend drives the same code as the Kindle.

use std::io;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

use crate::canvas::Canvas;
use crate::library::Library;
use crate::log::Log;
use crate::screens::library::LibraryScreen;
use crate::screens::test_page::TestPage;
use crate::screens::{Context, Outcome, Refresh, Screen, Stats};
use crate::text::Fonts;
use crate::touch::Gesture;

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Touch(Gesture),
    Sleep,
    Wake,
    /// The touchscreen can no longer be read.
    InputLost,
    /// The desktop script has ended.
    Quit,
}

pub trait Device {
    fn show(&mut self, canvas: &Canvas, refresh: Refresh) -> io::Result<()>;
    /// Takes the touchscreen for the app alone, or gives it back.
    fn grab(&mut self, on: bool) -> io::Result<()>;
    /// Called when going to sleep and, before anything is drawn, after waking.
    fn sleeping(&mut self, _on: bool) {}
}

#[derive(Clone, Copy)]
pub struct Limits {
    /// Ends the program after this long without a touch.
    pub idle: Duration,
    /// Ends the program after this long in any case.
    pub total: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            idle: Duration::from_secs(120),
            total: Duration::from_secs(600),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    Exit,
    Idle,
    TimeLimit,
    InputLost,
    Quit,
}

pub struct App {
    pub fonts: Fonts,
    pub library: Library,
    pub stats: Stats,
    pub canvas: Canvas,
    pub log: Log,
    library_screen: LibraryScreen,
    /// A screen on top of the library.
    over: Option<Box<dyn Screen>>,
}

impl App {
    pub fn new(fonts: Fonts, library: Library, stats: Stats, log: Log) -> Self {
        App {
            fonts,
            library,
            stats,
            log,
            canvas: Canvas::new(),
            library_screen: LibraryScreen::default(),
            over: None,
        }
    }

    pub fn top_row(&self) -> usize {
        self.library_screen.top_row()
    }

    fn with_screen<T>(
        &mut self,
        f: impl FnOnce(&mut dyn Screen, &mut Canvas, &mut Context) -> T,
    ) -> T {
        let mut context = Context {
            fonts: &mut self.fonts,
            library: &mut self.library,
            stats: &self.stats,
        };
        let screen: &mut dyn Screen = match &mut self.over {
            Some(screen) => screen.as_mut(),
            None => &mut self.library_screen,
        };
        f(screen, &mut self.canvas, &mut context)
    }

    fn redraw(&mut self, device: &mut dyn Device, refresh: Refresh) -> io::Result<u64> {
        let started = Instant::now();
        self.stats.memory = memory();
        self.fonts.start_screen();
        self.canvas.clear();
        self.with_screen(|s, canvas, context| s.draw(canvas, context));
        self.fonts.end_screen();
        device.show(&self.canvas, refresh)?;
        Ok(started.elapsed().as_millis() as u64)
    }

    fn gesture(&mut self, gesture: Gesture, device: &mut dyn Device) -> io::Result<bool> {
        let outcome = match gesture {
            Gesture::Tap { x, y } => {
                self.stats.touch = Some((x, y));
                self.with_screen(|s, _, context| s.tap(x, y, context))
            }
            Gesture::Swipe { dy } => self.with_screen(|s, _, context| s.swipe(dy, context)),
        };
        match outcome {
            Outcome::Nothing => {}
            Outcome::Exit => return Ok(true),
            Outcome::Test => {
                self.over = Some(Box::new(TestPage));
                self.redraw(device, Refresh::Partial)?;
            }
            Outcome::Back => {
                self.over = None;
                self.redraw(device, Refresh::Partial)?;
            }
            Outcome::Redraw(refresh) => {
                let took = self.redraw(device, refresh)?;
                if refresh == Refresh::Full {
                    self.stats.full_ms = Some(took);
                    self.log.line(&format!("full refresh {took} ms"));
                } else if matches!(gesture, Gesture::Swipe { .. }) {
                    self.stats.scroll_ms = Some(took);
                    self.log.line(&format!("scroll {took} ms"));
                }
            }
        }
        Ok(false)
    }

    /// Runs until something ends the program. `started` is when it began, and
    /// `launch_ms` how long the launcher had taken before that.
    pub fn run(
        &mut self,
        device: &mut dyn Device,
        events: &Receiver<Event>,
        limits: Limits,
        started: Instant,
        launch_ms: Option<u64>,
    ) -> io::Result<Ended> {
        let result = self.serve(device, events, limits, started, launch_ms);
        // Whatever happened, the touchscreen goes back.
        let _ = device.grab(false);
        result
    }

    fn serve(
        &mut self,
        device: &mut dyn Device,
        events: &Receiver<Event>,
        limits: Limits,
        started: Instant,
        launch_ms: Option<u64>,
    ) -> io::Result<Ended> {
        device.grab(true)?;
        self.redraw(device, Refresh::Full)?;
        let took = started.elapsed().as_millis() as u64;
        self.stats.first_screen_ms = Some(took);
        self.stats.start_ms = launch_ms.map(|before| before + took);
        self.log.line(&format!(
            "first screen {took} ms, from the launcher's start {:?} ms, {}, {} books",
            self.stats.start_ms,
            self.stats.memory,
            self.library.books.len()
        ));

        let mut touched = Instant::now();
        let mut asleep = false;
        loop {
            if started.elapsed() >= limits.total {
                return Ok(Ended::TimeLimit);
            }
            if !asleep && touched.elapsed() >= limits.idle {
                return Ok(Ended::Idle);
            }
            let busy = !asleep && self.with_screen(|s, _, _| s.busy());
            let event = if busy {
                match events.try_recv() {
                    Ok(event) => Some(event),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => return Ok(Ended::Quit),
                }
            } else {
                let total = limits.total.saturating_sub(started.elapsed());
                let wait = if asleep {
                    total
                } else {
                    total.min(limits.idle.saturating_sub(touched.elapsed()))
                };
                match events.recv_timeout(wait) {
                    Ok(event) => Some(event),
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => return Ok(Ended::Quit),
                }
            };
            let Some(event) = event else {
                // Nothing to answer: read one more cover, and show them together.
                self.fonts.start_screen();
                let done = self.with_screen(|s, canvas, context| {
                    s.work(canvas, context);
                    !s.busy()
                });
                if done {
                    device.show(&self.canvas, Refresh::Partial)?;
                    self.stats.memory = memory();
                    self.log
                        .line(&format!("covers shown, {}", self.stats.memory));
                }
                continue;
            };
            match event {
                Event::Quit => return Ok(Ended::Quit),
                Event::InputLost => return Ok(Ended::InputLost),
                Event::Sleep if !asleep => {
                    asleep = true;
                    self.log.line("sleep");
                    device.grab(false)?;
                    device.sleeping(true);
                }
                Event::Wake if asleep => {
                    asleep = false;
                    self.log.line("wake");
                    device.sleeping(false);
                    // Touches made on the sleep screen are not for the app.
                    let mut next = events.try_recv();
                    while matches!(next, Ok(Event::Touch(_))) {
                        next = events.try_recv();
                    }
                    match next {
                        // Asleep again before anything was drawn.
                        Ok(Event::Sleep) => {
                            asleep = true;
                            device.sleeping(true);
                            continue;
                        }
                        Ok(Event::InputLost) => return Ok(Ended::InputLost),
                        _ => {}
                    }
                    device.grab(true)?;
                    touched = Instant::now();
                    self.redraw(device, Refresh::Full)?;
                }
                Event::Touch(gesture) if !asleep => {
                    touched = Instant::now();
                    if self.gesture(gesture, device)? {
                        return Ok(Ended::Exit);
                    }
                }
                _ => {}
            }
        }
    }
}

/// This program's memory, from the kernel.
pub fn memory() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |name: &str| {
        status
            .lines()
            .find_map(|l| l.strip_prefix(name))
            .map(|v| v.trim().to_owned())
    };
    match (field("VmRSS:"), field("VmHWM:")) {
        (Some(now), Some(peak)) => format!("{now} now, {peak} peak"),
        _ => "not known on this system".into(),
    }
}
