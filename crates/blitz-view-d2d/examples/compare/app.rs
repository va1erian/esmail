//! Renders an HTML file or `.eml` fixture with either engine, in the same
//! window and harness, to compare them.
//!
//! ```text
//! cargo run --release -p blitz-view-d2d --example compare -- <file> [--engine blitz|litehtml]
//!     [--width 700] [--height 900] [--scroll Y --screenshot out.png] [--bench]
//! ```
//!
//! `--screenshot` captures the window once the page is drawn (after
//! `--scroll`, in DIPs) and exits. `--bench` times scrolling (see `bench.rs`):
//! a wheel pass right after the page first appears, then, on a fresh load,
//! jumps across the page. Link clicks print their `href`.

use std::fs::File;
use std::io::BufWriter;
use std::time::Instant;

use win32ui::column;
use win32ui::prelude::*;

use crate::bench::{self, CycleClock};
use crate::host::{Engine, View};

pub enum Msg {
    Frame,
    Link(String),
    Tick,
}

/// What the harness is waiting for.
enum Step {
    /// The page to be drawn, then capture it.
    Screenshot {
        scrolled: bool,
    },
    /// The page loaded at `since` to be drawn, then run `next`.
    Bench {
        since: Instant,
        next: Pass,
    },
    Idle,
}

#[derive(Clone, Copy)]
enum Pass {
    Wheel,
    Jumps,
}

struct App {
    view: View,
    html: String,
    engine: Engine,
    step: Step,
    scroll: f32,
    screenshot: Option<String>,
    clock: Option<CycleClock>,
    ticks: u32,
}

struct Args {
    path: String,
    engine: Engine,
    width: f32,
    height: f32,
    scroll: f32,
    screenshot: Option<String>,
    bench: bool,
}

fn parse_args() -> std::result::Result<Args, String> {
    let mut args = std::env::args().skip(1);
    let mut parsed = Args {
        path: String::new(),
        engine: Engine::Blitz,
        width: 700.0,
        height: 900.0,
        scroll: 0.0,
        screenshot: None,
        bench: false,
    };
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--engine" => {
                parsed.engine = match value()?.as_str() {
                    "blitz" => Engine::Blitz,
                    "litehtml" => Engine::Litehtml,
                    other => return Err(format!("unknown engine {other}")),
                }
            }
            "--width" => parsed.width = value()?.parse().map_err(|e| format!("--width: {e}"))?,
            "--height" => parsed.height = value()?.parse().map_err(|e| format!("--height: {e}"))?,
            "--scroll" => parsed.scroll = value()?.parse().map_err(|e| format!("--scroll: {e}"))?,
            "--screenshot" => parsed.screenshot = Some(value()?),
            "--bench" => parsed.bench = true,
            flag if flag.starts_with("--") => return Err(format!("unknown flag {flag}")),
            path => parsed.path = path.to_string(),
        }
    }
    if parsed.path.is_empty() {
        return Err(
            "usage: compare <file.html|file.eml> [--engine blitz|litehtml] [--bench] ...".into(),
        );
    }
    Ok(parsed)
}

pub(crate) fn main() {
    env_logger::init();
    let args = parse_args().unwrap_or_else(|e| {
        eprintln!("compare: {e}");
        std::process::exit(2);
    });
    let html = load(&args.path).unwrap_or_else(|e| {
        eprintln!("compare: {e}");
        std::process::exit(1);
    });
    let title = match args.engine {
        Engine::Blitz => "compare: Blitz",
        Engine::Litehtml => "compare: litehtml",
    };
    let result = win32ui::run_app(
        WindowSpec::new(title).size(dip(args.width), dip(args.height)),
        |ui| {
            // Before the page is loaded, so the spin is not timed as loading.
            let clock = args.bench.then(CycleClock::calibrate);
            let view = View::new(ui, args.engine, html.clone());
            ui.set_layout(column![view.fill()]);
            let step = if args.bench {
                Step::Bench {
                    since: Instant::now(),
                    next: Pass::Wheel,
                }
            } else if args.screenshot.is_some() {
                Step::Screenshot { scrolled: false }
            } else {
                Step::Idle
            };
            if !matches!(step, Step::Idle)
                && let Ok(timer) = ui.set_timer(5)
            {
                ui.on_timer(move |id| (id == timer).then_some(Msg::Tick));
            }
            App {
                view,
                html,
                engine: args.engine,
                step,
                scroll: args.scroll,
                screenshot: args.screenshot,
                clock,
                ticks: 0,
            }
        },
    );
    if let Err(error) = result {
        eprintln!("compare failed: {error}");
        std::process::exit(1);
    }
}

fn load(path: &str) -> std::result::Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    // A message goes through esMail's own pipeline (parse, sanitise, inline
    // `cid:` parts), so both engines see what the reading pane shows.
    if path.ends_with(".eml") {
        return Ok(esmail::render::render_message(&bytes));
    }
    String::from_utf8(bytes).map_err(|e| format!("{path} is not UTF-8: {e}"))
}

impl win32ui::App for App {
    type Msg = Msg;

    fn update(&mut self, msg: Msg, ui: &mut Ui<Msg>) {
        match msg {
            Msg::Frame => self.view.invalidate(),
            Msg::Link(href) => eprintln!("compare: link clicked: {href}"),
            Msg::Tick => {
                self.ticks += 1;
                // Twenty seconds: a page that never settles still exits.
                if self.ticks > 4000 {
                    eprintln!("compare: timed out waiting for the page");
                    ui.quit();
                }
                self.tick(ui);
            }
        }
    }
}

impl App {
    fn tick(&mut self, ui: &mut Ui<Msg>) {
        if !self.view.is_ready() {
            return;
        }
        match self.step {
            Step::Screenshot { scrolled: false } => {
                self.view.set_scroll(self.scroll);
                self.step = Step::Screenshot { scrolled: true };
            }
            Step::Screenshot { scrolled: true } => {
                self.capture(ui);
                ui.quit();
            }
            Step::Bench { since, next } => {
                let shown = since.elapsed().as_secs_f64() * 1000.0;
                self.bench(next, shown);
                match next {
                    Pass::Wheel => {
                        self.view.load(self.html.clone());
                        self.step = Step::Bench {
                            since: Instant::now(),
                            next: Pass::Jumps,
                        };
                    }
                    Pass::Jumps => ui.quit(),
                }
            }
            Step::Idle => {}
        }
    }

    fn bench(&self, pass: Pass, shown_ms: f64) {
        let clock = self.clock.as_ref().expect("calibrated for --bench");
        let engine = match self.engine {
            Engine::Blitz => "blitz",
            Engine::Litehtml => "litehtml",
        };
        // The pass starts the moment the page is first complete, before the
        // engine has drawn anything beyond the viewport.
        let max = bench::max_scroll(&self.view);
        let (name, positions) = match pass {
            Pass::Wheel => ("wheel", bench::wheel_positions(max)),
            Pass::Jumps => ("jumps", bench::jump_positions(max)),
        };
        let run = bench::run(&self.view, name, &positions, clock);
        // Repainting one position afterwards gives the refresh interval
        // presenting waits for.
        let idle = bench::run(&self.view, "idle", &[0.0; 30], clock);
        let refresh = idle.intervals[1..].iter().sum::<f64>() / (idle.intervals.len() - 1) as f64;
        println!(
            "{engine:<8} first complete frame {shown_ms:>6.0} ms  refresh {refresh:.1} ms  max scroll {max:.0} DIP"
        );
        println!("{engine:<8} {}", run.report(refresh));
    }

    fn capture(&self, ui: &Ui<Msg>) {
        let Some(path) = &self.screenshot else { return };
        let written = ui.capture().map_err(|e| e.to_string()).and_then(|image| {
            let file = File::create(path).map_err(|e| e.to_string())?;
            let mut encoder = png::Encoder::new(BufWriter::new(file), image.width, image.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
            writer
                .write_image_data(&image.pixels)
                .map_err(|e| e.to_string())
        });
        match written {
            Ok(()) => eprintln!("compare: wrote {path}"),
            Err(e) => eprintln!("compare: screenshot failed: {e}"),
        }
    }
}
