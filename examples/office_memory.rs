//! Measures the in-app reader's memory, open time and frame times for one
//! document, without a window, for pull requests that touch the Word, Excel
//! and PowerPoint readers.
//!
//! ```sh
//! cargo run --release --features demo --example office_memory -- report.docx
//! cargo run --release --features demo --example office_memory -- --idle-only
//! ```
//!
//! The app starts on the demo chats in a fresh temporary folder (nothing
//! touches a linked account), headless at 60 frames a second and a 2x
//! display, and settles. The document then opens through the same action a
//! click on its message sends, is read from top to bottom a page at a time,
//! scrolled back up with a mouse wheel, searched (with `--query`, typed a
//! letter a frame, then stepped through with Enter), left open, and closed
//! for 40 seconds. `--idle-only` stops after
//! settling, so the build without the readers can be measured the same way.
//!
//! Each phase reports the process's own memory (PSS on Linux, which here
//! holds no textures since nothing is drawn) and the textures egui holds, at
//! the phase's end and at its highest. `open_frames_ms` is how long the
//! first frames after the click took, `read_ms` how long the file's own
//! thread took to read it (to the frame), and `read` the frames' work while
//! scrolling. `wheel` is the frames while the wheel turns, `height_changes`
//! how often the document's height changed meanwhile and
//! `height_change_max_px` by how much at most (a jump under the pointer), `type` the frames that took each letter of the query (each
//! counts the matches again), and `step` the frames moving between matches.

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const FRAME: Duration = Duration::from_micros(16_667);
const MIB: f64 = 1024.0 * 1024.0;

#[derive(Default)]
struct Phase {
    textures_end: usize,
    textures_peak: usize,
    process_end: u64,
    process_peak: u64,
    frames: Vec<f32>,
}

struct Run {
    app: zeus::app::App,
    ctx: egui::Context,
    started: Instant,
    next: Instant,
    textures: HashMap<egui::TextureId, usize>,
    phases: Vec<(&'static str, Phase)>,
}

impl Run {
    /// Runs `frames` frames in `phase`, pressing `keys` on the first.
    fn frames(
        &mut self,
        phase: &'static str,
        frames: usize,
        keys: &[(egui::Key, egui::Modifiers)],
    ) {
        let mut events = Vec::new();
        for (key, modifiers) in keys {
            for pressed in [true, false] {
                events.push(egui::Event::Key {
                    key: *key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: *modifiers,
                });
            }
        }
        self.events(phase, frames, events);
    }

    /// Runs `frames` frames in `phase`, with `events` on the first.
    fn events(&mut self, phase: &'static str, frames: usize, mut events: Vec<egui::Event>) {
        if self.phases.last().is_none_or(|(name, _)| *name != phase) {
            self.phases.push((phase, Phase::default()));
        }
        for index in 0..frames {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                max_texture_side: Some(16_384),
                time: Some(self.started.elapsed().as_secs_f64()),
                focused: true,
                ..Default::default()
            };
            input
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(2.0);
            if index == 0 {
                input.events = std::mem::take(&mut events);
            }
            let frame = Instant::now();
            let app = &mut self.app;
            let ctx = self.ctx.clone();
            let mut output = self.ctx.run_ui(input, |ui| {
                app.background_frame(&ctx);
                app.frame_ui(ui);
            });
            let work = frame.elapsed().as_secs_f32() * 1000.0;
            for (id, deltas) in &output.textures_delta.set {
                for delta in deltas {
                    if delta.pos.is_none() {
                        let [width, height] = delta.image.size();
                        self.textures.insert(*id, width * height * 4);
                    }
                }
            }
            for id in &output.textures_delta.free {
                self.textures.remove(id);
            }
            // Nothing draws here: the deltas are only counted (a debug
            // build checks that none is dropped unseen).
            output.textures_delta.clear();
            let held: usize = self.textures.values().sum();
            let process = process_bytes().unwrap_or(0);
            let (_, state) = self.phases.last_mut().expect("a phase");
            state.textures_end = held;
            state.textures_peak = state.textures_peak.max(held);
            state.process_end = process;
            state.process_peak = state.process_peak.max(process);
            state.frames.push(work);
            self.next += FRAME;
            let now = Instant::now();
            if self.next > now {
                std::thread::sleep(self.next - now);
            } else {
                self.next = now;
            }
        }
    }
}

fn main() {
    let mut json_out = None;
    let mut query = None;
    let mut idle_only = false;
    let mut file: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json_out = args.next(),
            "--query" => query = args.next(),
            "--idle-only" => idle_only = true,
            "-h" | "--help" => {
                println!("office_memory [--json PATH] [--query TEXT] (--idle-only | FILE)");
                return;
            }
            other if !other.starts_with('-') => file = Some(PathBuf::from(other)),
            other => {
                eprintln!("office_memory: unknown option {other}");
                std::process::exit(2);
            }
        }
    }
    if file.is_none() && !idle_only {
        eprintln!("office_memory: name a document, or pass --idle-only");
        std::process::exit(2);
    }

    let root = tempfile::Builder::new()
        .prefix("zeus-office-memory-")
        .tempdir()
        .expect("a temporary folder");
    let (mut app, _events) = zeus::app::App::headless(
        zeus::paths::AppDirs::under(root.path()),
        zeus::settings::Settings::default(),
    );
    zeus::demo::populate(&mut app);
    let ctx = egui::Context::default();
    app.attach(&ctx);
    let mut run = Run {
        app,
        ctx,
        started: Instant::now(),
        next: Instant::now(),
        textures: HashMap::new(),
        phases: Vec::new(),
    };
    let none = egui::Modifiers::NONE;
    run.frames("settle", 240, &[]);
    let mut open_ms = Vec::new();
    let mut opened = false;
    let mut read_ms: Option<f64> = None;
    let mut closed = false;
    let mut height_changes = 0;
    let mut height_change_max = 0.0f32;
    let mut search = Value::Null;
    if let Some(path) = file.as_ref() {
        // The copy the reader opens sits in the app's own folder, as a
        // downloaded attachment does.
        let copy = root.path().join(path.file_name().expect("a file name"));
        std::fs::copy(path, &copy).expect("a copy of the document");
        run.app.actions.push(zeus::model::Action::ViewDocument {
            title: copy
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: copy,
            mime: String::new(),
            chat: String::new(),
            message: String::new(),
        });
        // The file is read on a thread of its own; `read_ms` is how long
        // after the click its blocks were in the reader, to the frame.
        let clicked = Instant::now();
        for frame in 0..600 {
            run.frames("open", 1, &[]);
            let arrived = run
                .app
                .markdown_viewer
                .as_ref()
                .and_then(|reader| reader.office.as_ref())
                .is_some_and(|office| office.reading.is_none());
            if arrived && read_ms.is_none() {
                read_ms = Some(clicked.elapsed().as_secs_f64() * 1000.0);
            }
            if frame >= 119 && read_ms.is_some() {
                break;
            }
        }
        opened = run.app.markdown_viewer.is_some();
        let frames = &run.phases.last().expect("open").1.frames;
        open_ms = frames.iter().take(3).copied().collect();
        // A page at a time to the end: every part of the document drawn.
        for _ in 0..40 {
            run.frames("read", 15, &[(egui::Key::PageDown, none)]);
        }
        run.frames("read", 30, &[(egui::Key::End, none)]);
        // Back to the top with a wheel, a notch's worth of points a frame
        // as a quick flick on a trackpad gives, the pointer on the page.
        let height = |run: &Run| {
            run.app
                .markdown_viewer
                .as_ref()
                .and_then(|reader| reader.tops.last().copied())
        };
        let mut last = height(&run);
        for frame in 0..300 {
            let mut events = vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, if frame < 150 { 60.0 } else { -60.0 }),
                phase: egui::TouchPhase::Move,
                modifiers: none,
            }];
            if frame == 0 {
                events.insert(0, egui::Event::PointerMoved(egui::pos2(640.0, 450.0)));
            }
            run.events("wheel", 1, events);
            let now = height(&run);
            if let (Some(now), Some(before)) = (now, last)
                && (now - before).abs() > 0.0
            {
                height_changes += 1;
                height_change_max = height_change_max.max((now - before).abs());
            }
            last = now;
        }
        run.frames("wheel", 30, &[]);
        if let Some(query) = query.as_deref() {
            search = search_phase(&mut run, query);
        }
        run.frames("idle", 240, &[]);
        // Past the 30 seconds the picture loader waits before it lets
        // pictures nobody draws go.
        run.frames("closed", 2400, &[(egui::Key::Escape, none)]);
        closed = run.app.markdown_viewer.is_none() && run.app.markdown_retired.is_none();
    }

    let phases: Vec<Value> = run
        .phases
        .iter()
        .map(|(name, phase)| {
            let mut sorted = phase.frames.clone();
            sorted.sort_by(f32::total_cmp);
            let rank = |percent: f32| {
                if sorted.is_empty() {
                    return Value::Null;
                }
                let index = ((percent / 100.0) * sorted.len() as f32).ceil() as usize;
                json!(round(sorted[index.clamp(1, sorted.len()) - 1]))
            };
            json!({
                "name": name,
                "textures_mb": round(phase.textures_end as f64 / MIB),
                "textures_peak_mb": round(phase.textures_peak as f64 / MIB),
                "process_mb": round(phase.process_end as f64 / MIB),
                "process_peak_mb": round(phase.process_peak as f64 / MIB),
                "frame_p50_ms": rank(50.0),
                "frame_p99_ms": rank(99.0),
                "frame_max_ms": sorted.last().map(|max| round(*max)),
            })
        })
        .collect();
    // What egui still holds at the end, by name: a picture listed here
    // outlived the reader that drew it. The font atlas (the first texture)
    // grows with new text sizes and styles and never shrinks.
    let held: Vec<Value> = {
        let manager = run.ctx.tex_manager();
        let manager = manager.read();
        manager
            .allocated()
            .map(|(_, meta)| json!({ "name": meta.name, "mb": round(meta.bytes_used() as f64 / MIB) }))
            .collect()
    };
    let result = json!({
        "textures_held": held,
        "file": file.as_ref().map(|path| path.display().to_string()),
        "opened_in_app": opened,
        "closed_in_app": closed,
        "read_ms": read_ms.map(round),
        "height_changes": height_changes,
        "height_change_max_px": round(height_change_max),
        "search": search,
        "open_frames_ms": open_ms.iter().map(|ms| round(*ms)).collect::<Vec<_>>(),
        "phases": phases,
    });
    if let Some(path) = json_out {
        std::fs::write(&path, format!("{result:#}\n"))
            .unwrap_or_else(|error| panic!("could not write {path}: {error}"));
    }
    println!("{result:#}");
}

/// Opens the search with Ctrl+F, types `query` a letter a frame once the
/// text is folded, and steps through twenty matches with Enter.
fn search_phase(run: &mut Run, query: &str) -> Value {
    let ctrl = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
    let asked = Instant::now();
    run.frames("search", 1, &[(egui::Key::F, ctrl)]);
    let mut index_ms = None;
    for _ in 0..600 {
        if reader(run).search_ready() {
            index_ms = Some(asked.elapsed().as_secs_f64() * 1000.0);
            break;
        }
        run.frames("search", 1, &[]);
    }
    let mut typed = Vec::new();
    for letter in query.chars() {
        // The letter lands in the field after the matches are counted in
        // its frame, so they count it the frame after.
        run.events("type", 2, vec![egui::Event::Text(letter.to_string())]);
        let reader = reader(run);
        typed.push(json!({
            "query": reader.search.query,
            "hits": reader.search.hits.len(),
            "more": reader.search.more,
        }));
    }
    run.frames("type", 30, &[]);
    let found = reader(run).search.hits.len();
    // Each step lands, glides into view and settles before the next.
    let mut landed = Vec::new();
    for _ in 0..20 {
        let pressed = Instant::now();
        run.frames("step", 1, &[(egui::Key::Enter, egui::Modifiers::NONE)]);
        let mut frames = 1;
        while reader(run).search.reveal && frames < 120 {
            run.frames("step", 1, &[]);
            frames += 1;
        }
        landed.push(round(pressed.elapsed().as_secs_f64() * 1000.0));
        run.frames("step", 5, &[]);
    }
    let current = reader(run).search.current;
    let bytes = reader(run).search_bytes();
    run.frames("step", 5, &[(egui::Key::Escape, egui::Modifiers::NONE)]);
    json!({
        "query": query,
        "index_ms": index_ms.map(round),
        "index_mb": bytes.map(|bytes| round(bytes as f64 / MIB)),
        "typed": typed,
        "hits": found,
        "current_after_steps": current,
        "step_in_view_ms": landed,
        "closed_with_escape": !reader(run).search.open && run.app.markdown_viewer.is_some(),
    })
}

fn reader(run: &Run) -> &zeus::markdown::Reader {
    run.app.markdown_viewer.as_ref().expect("the reader")
}

fn round<T: Into<f64>>(value: T) -> f64 {
    (value.into() * 10.0).round() / 10.0
}

/// PSS on Linux: the process's own memory, its shared pages split among
/// the processes that map them.
#[cfg(target_os = "linux")]
fn process_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    let line = text.lines().find(|line| line.starts_with("Pss:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

#[cfg(not(target_os = "linux"))]
fn process_bytes() -> Option<u64> {
    None
}
