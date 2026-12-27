//! The Kindle: positioned writes to the framebuffer, refreshes through `fbink`,
//! touches read from the input device, power events from `lipc-wait-event`.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use crate::app::{Device, Event};
use crate::canvas::{Canvas, HEIGHT, WIDTH};
use crate::log::Log;
use crate::screen_info::{Geometry, parse};
use crate::screens::Refresh;
use crate::touch::{RECORD, Recogniser};

const REFRESH_TIMEOUT: Duration = Duration::from_secs(8);
/// What the system needs to redraw after waking before the app draws over it.
const WAKE_PAUSE: Duration = Duration::from_millis(2000);

/// Runs a command, killing it if it takes too long.
fn finish(mut child: Child, timeout: Duration) -> io::Result<()> {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(io::Error::other(format!("command failed: {status}")))
            };
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::TimedOut, "command hung"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn capture(program: &Path, arguments: &[&str]) -> io::Result<String> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    // The output is a few lines, which fit in the pipe while it runs.
    let output = child.stdout.take();
    finish(child, REFRESH_TIMEOUT)?;
    let mut text = String::new();
    if let Some(output) = output {
        output.take(1 << 16).read_to_string(&mut text)?;
    }
    Ok(text)
}

pub struct Kindle {
    framebuffer: File,
    fbink: PathBuf,
    pub geometry: Geometry,
    touch: evdev::Device,
    /// Set when the launcher paused the window manager, which the app lets run
    /// during sleep so the system can draw its sleep screen.
    awesome: bool,
}

impl Kindle {
    /// Opens the screen and the touchscreen, refusing anything unexpected before
    /// a single pixel is written. Touches go to `events` from a new thread.
    pub fn open(
        framebuffer: &Path,
        fbink: PathBuf,
        awesome: bool,
        events: Sender<Event>,
    ) -> io::Result<Kindle> {
        let geometry = parse(&capture(&fbink, &["-e"])?).map_err(io::Error::other)?;
        let framebuffer = OpenOptions::new().write(true).open(framebuffer)?;
        let (path, input) = find_touch()?;
        let touch = evdev::Device::from_fd(input.try_clone()?.into())?;
        eprintln!("touch: {}", path.display());
        std::thread::Builder::new()
            .name("touch".into())
            .stack_size(64 << 10)
            .spawn(move || read_touches(input, &events))?;
        Ok(Kindle {
            framebuffer,
            fbink,
            geometry,
            touch,
            awesome,
        })
    }

    fn signal_awesome(&self, signal: &str) {
        if !self.awesome {
            return;
        }
        let child = Command::new("killall").args([signal, "awesome"]).spawn();
        let _ = child.and_then(|c| finish(c, REFRESH_TIMEOUT));
    }
}

/// The device named `goodix-ts`, else `event2`.
fn find_touch() -> io::Result<(PathBuf, File)> {
    let named = (0..16).find(|i| {
        std::fs::read_to_string(format!("/sys/class/input/event{i}/device/name"))
            .is_ok_and(|name| name.trim() == "goodix-ts")
    });
    let path = PathBuf::from(format!("/dev/input/event{}", named.unwrap_or(2)));
    let file = File::open(&path)?;
    Ok((path, file))
}

fn read_touches(mut input: File, events: &Sender<Event>) {
    let mut recogniser = Recogniser::default();
    let mut record = [0; RECORD];
    let mut last = Instant::now();
    while input.read_exact(&mut record).is_ok() {
        // After a long silence (such as sleep) a half-seen touch is forgotten.
        if last.elapsed() > Duration::from_secs(10) {
            recogniser.reset();
        }
        last = Instant::now();
        if let Some(gesture) = recogniser.record(&record)
            && events.send(Event::Touch(gesture)).is_err()
        {
            return;
        }
    }
    let _ = events.send(Event::InputLost);
}

impl Device for Kindle {
    fn show(&mut self, canvas: &Canvas, refresh: Refresh) -> io::Result<()> {
        let stride = self.geometry.stride as u64;
        for y in 0..HEIGHT as usize {
            let row = &canvas.pixels[y * WIDTH as usize..][..WIDTH as usize];
            self.framebuffer.write_all_at(row, y as u64 * stride)?;
        }
        let arguments: &[&str] = match refresh {
            Refresh::Partial => &["-q", "-W", "GL16", "-w", "-s"],
            Refresh::Full => &["-q", "-f", "-W", "GC16", "-w", "-s"],
        };
        let child = Command::new(&self.fbink)
            .args(arguments)
            .stdin(Stdio::null())
            .spawn()?;
        // A failed refresh leaves the app usable: the next one may work.
        if let Err(error) = finish(child, REFRESH_TIMEOUT) {
            eprintln!("refresh: {error}");
        }
        Ok(())
    }

    fn grab(&mut self, on: bool) -> io::Result<()> {
        if on {
            self.touch.grab()
        } else {
            self.touch.ungrab()
        }
    }

    fn sleeping(&mut self, on: bool) {
        if on {
            self.signal_awesome("-CONT");
        } else {
            std::thread::sleep(WAKE_PAUSE);
            self.signal_awesome("-STOP");
        }
    }
}

impl Drop for Kindle {
    fn drop(&mut self) {
        // The kernel does the same when the process dies.
        let _ = self.touch.ungrab();
    }
}

/// Follows powerd until dropped.
pub struct PowerEvents(Child);

impl PowerEvents {
    pub fn start(events: Sender<Event>, pid_file: Option<&Path>, log: &Log) -> Option<PowerEvents> {
        let child = Command::new("lipc-wait-event")
            .args(["-m", "-s", "0", "com.lab126.powerd"])
            .arg("goingToScreenSaver,outOfScreenSaver")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(_) => {
                log.line("power events are not available");
                return None;
            }
        };
        if let Some(path) = pid_file {
            // So the launcher can end it if this program is killed.
            let _ = std::fs::write(path, child.id().to_string());
        }
        let output = child.stdout.take()?;
        std::thread::Builder::new()
            .name("power".into())
            .stack_size(64 << 10)
            .spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    let event = match line.split_whitespace().next() {
                        Some("goingToScreenSaver") => Event::Sleep,
                        Some("outOfScreenSaver") => Event::Wake,
                        _ => continue,
                    };
                    if events.send(event).is_err() {
                        return;
                    }
                }
            })
            .ok()?;
        Some(PowerEvents(child))
    }
}

impl Drop for PowerEvents {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
