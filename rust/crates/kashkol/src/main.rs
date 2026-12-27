//! `kashkol [options]`: the launcher passes the paths. `--pictures DIR` draws
//! into PNG files instead of the screen and takes its touches from `--script`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use kashkol::app::{App, Device, Ended, Event, Limits, memory};
use kashkol::desktop::{self, Pictures};
use kashkol::library::Library;
use kashkol::log::Log;
use kashkol::screens::Stats;
use kashkol::text::Fonts;

/// The program ends itself this long after its limit, should the loop hang.
const HANG_MARGIN: Duration = Duration::from_secs(30);

#[derive(Default)]
struct Arguments {
    books: PathBuf,
    fonts: PathBuf,
    cache: Option<PathBuf>,
    log: Option<PathBuf>,
    fbink: PathBuf,
    mode: String,
    awesome: bool,
    power_pid: Option<PathBuf>,
    pictures: Option<PathBuf>,
    script: String,
}

fn arguments() -> Option<Arguments> {
    let mut parsed = Arguments {
        books: "/mnt/us/books".into(),
        fonts: "/mnt/us/kashkol/fonts".into(),
        fbink: "/var/tmp/kashkol-run/fbink".into(),
        mode: "unknown".into(),
        ..Arguments::default()
    };
    let mut rest = std::env::args_os().skip(1);
    while let Some(name) = rest.next() {
        match name.to_str()? {
            "--books" => parsed.books = rest.next()?.into(),
            "--fonts" => parsed.fonts = rest.next()?.into(),
            "--cache" => parsed.cache = Some(rest.next()?.into()),
            "--log" => parsed.log = Some(rest.next()?.into()),
            "--fbink" => parsed.fbink = rest.next()?.into(),
            "--mode" => parsed.mode = rest.next()?.into_string().ok()?,
            "--awesome-stopped" => parsed.awesome = true,
            "--power-pid" => parsed.power_pid = Some(rest.next()?.into()),
            "--pictures" => parsed.pictures = Some(rest.next()?.into()),
            "--script" => parsed.script = rest.next()?.into_string().ok()?,
            _ => return None,
        }
    }
    Some(parsed)
}

/// Milliseconds since the launcher noted the time, given in hundredths of a
/// second of uptime.
fn since_launch() -> Option<u64> {
    let start: u64 = std::env::var("KASHKOL_T0").ok()?.parse().ok()?;
    let uptime = std::fs::read_to_string("/proc/uptime").ok()?;
    let (seconds, hundredths) = uptime.split_whitespace().next()?.split_once('.')?;
    let now = seconds.parse::<u64>().ok()? * 100 + hundredths.parse::<u64>().ok()?;
    Some(now.checked_sub(start)? * 10)
}

fn run(arguments: Arguments, log: Log) -> std::io::Result<Ended> {
    let started = Instant::now();
    let before = since_launch();
    let limits = Limits::default();
    // Not tied to the loop, so a hang cannot hold the touchscreen for ever.
    let hang = limits.total + HANG_MARGIN;
    let watchdog_log = log.clone();
    std::thread::Builder::new()
        .stack_size(64 << 10)
        .spawn(move || {
            std::thread::sleep(hang);
            watchdog_log.line("watchdog: the program hung");
            std::process::exit(70);
        })?;

    let fonts = Fonts::open(&arguments.fonts)
        .map_err(|e| std::io::Error::new(e.kind(), format!("fonts cannot be read: {e}")))?;
    let library = Library::open(&arguments.books, arguments.cache);
    let stats = Stats {
        mode: arguments.mode,
        memory: memory(),
        ..Stats::default()
    };
    let (sender, events) = mpsc::channel::<Event>();

    if let Some(folder) = arguments.pictures {
        std::fs::create_dir_all(&folder)?;
        let mut device = Pictures {
            folder,
            shown: 0,
            grabbed: false,
        };
        let script = arguments.script;
        let player = std::thread::spawn(move || desktop::play(script, sender));
        let mut app = App::new(fonts, library, stats, log);
        app.stats.screen = "desktop pictures".into();
        let ended = app.run(&mut device, &events, limits, started, before);
        // A panic in the script stands for a crash of the program.
        if player.join().is_err() {
            std::process::abort();
        }
        return ended;
    }

    #[cfg(target_os = "linux")]
    {
        use kashkol::kindle::{Kindle, PowerEvents};
        let mut device = Kindle::open(
            std::path::Path::new("/dev/fb0"),
            arguments.fbink,
            arguments.awesome,
            sender.clone(),
        )?;
        let geometry = &device.geometry;
        let screen = format!(
            "1072x1448, {} bits, line {}, rotation {}",
            geometry.bits, geometry.stride, geometry.rotation
        );
        log.line(&screen);
        let _power = PowerEvents::start(sender, arguments.power_pid.as_deref(), &log);
        let mut app = App::new(fonts, library, stats, log);
        app.stats.screen = screen;
        app.run(
            &mut device as &mut dyn Device,
            &events,
            limits,
            started,
            before,
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (arguments.fbink, arguments.awesome, arguments.power_pid);
        let _: Option<&dyn Device> = None;
        Err(std::io::Error::other(
            "only --pictures works on this system",
        ))
    }
}

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("kashkol {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let Some(arguments) = arguments() else {
        eprintln!("usage: kashkol [--books DIR] [--fonts DIR] [--pictures DIR --script TEXT]");
        return ExitCode::from(2);
    };
    let log = arguments.log.clone().map_or_else(Log::default, Log::new);
    // A panic message could quote a title, so only the place is kept.
    let panic_log = log.clone();
    std::panic::set_hook(Box::new(move |panic| {
        let place = panic
            .location()
            .map_or_else(String::new, |l| format!("{}:{}", l.file(), l.line()));
        panic_log.line(&format!("crashed at {place}"));
        eprintln!("kashkol crashed at {place}");
    }));
    match run(arguments, log.clone()) {
        Ok(ended) => {
            log.line(&format!("ended: {ended:?}, memory {}", memory()));
            ExitCode::SUCCESS
        }
        Err(error) => {
            log.line(&format!("failed: {error}"));
            eprintln!("kashkol: {error}");
            ExitCode::FAILURE
        }
    }
}
