//! The GoLoGo window: a drawing canvas on the left (60%) and, on the right
//! (40%), two modes - Script (write a program, run it, optionally save an SVG
//! animation) and Interactive (type commands, one or several lines at a time).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui::{
    self, Align, Color32, CursorIcon, Key, Layout, Modifiers, Pos2, Rect, RichText, Sense, Shape,
    Stroke, TextStyle, Vec2,
};
use gologo_core::canvas::{
    Canvas, Drawing, DrawingShape, LINE_WIDTH_SCALE, MARKER_COLOR, MARKER_POINTS, Pose, Segment,
    ShapeKind,
};
use gologo_core::color::Rgb;
use gologo_core::svg::{self, SvgOptions};
use gologo_core::timeline::{self, Timeline};
use gologo_core::{Interpreter, LogoError, Op, parse};

use crate::editing;
use crate::examples::EXAMPLES;
use crate::view::View;

const AXIS_COLOR: Color32 = Color32::from_rgb(0xd8, 0xd8, 0xd8);
const ERROR_COLOR: Color32 = Color32::from_rgb(0xc0, 0x39, 0x2b);
const INFO_COLOR: Color32 = Color32::from_rgb(0x55, 0x55, 0x55);
const ENTRY_COLOR: Color32 = Color32::from_rgb(0x1a, 0x3f, 0xa0);
/// Right-hand panel (code + console) takes this share of the window.
const RIGHT_PANEL_FRACTION: f32 = 0.40;
/// Lines kept in the console / transcript (older ones are dropped).
const MAX_LOG_LINES: usize = 1000;
/// Name of the folder with example programs; **Open** starts there when it exists.
const EXAMPLES_FOLDER: &str = "animation-examples";
/// An animation longer than this gets a "heads up" in the console. (It can only happen when a
/// program raises the limit with `timelimit`: the default limit is the same length.)
const LONG_ANIMATION_SECONDS: f64 = timeline::DEFAULT_MAX_SECONDS;
/// Saved SVG animations bigger than this get a warning in the console.
const LARGE_SVG_MB: f64 = 20.0;
/// Wide enough for "Continue", so the Pause button keeps its size when it changes its name.
const PAUSE_BUTTON_WIDTH: f32 = 74.0;
/// Space for Examples and the statement limit button, so they wrap together.
const EXAMPLES_CONTROLS_WIDTH: f32 = 165.0;
/// Round caps are drawn on strokes at least this wide (in pixels).
const ROUND_CAP_MIN_WIDTH: f32 = 3.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Script,
    Interactive,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Info,
    Error,
    Entry,
}

struct LogLine {
    text: String,
    kind: LineKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LogTarget {
    Console,
    Transcript,
}

/// The turtle's current move during playback, with a stroke if the pen is down.
#[derive(Clone, Copy)]
struct InProgress {
    from: (f64, f64),
    to: Pose,
    stroke: Option<(Rgb, f64)>,
    /// 0..1: how far the turtle has moved.
    fraction: f64,
}

impl InProgress {
    /// The turtle's position at the current point in the move.
    fn end_point(&self) -> (f64, f64) {
        (
            self.from.0 + (self.to.x - self.from.0) * self.fraction,
            self.from.1 + (self.to.y - self.from.1) * self.fraction,
        )
    }
}

/// Where the turtle and the pen are at the end of a run.
#[derive(Clone, Copy)]
struct Ending {
    pose: Pose,
    visible: bool,
    color: Rgb,
}

/// One run of a program: everything needed to play it on the canvas - or to play it again.
struct Run {
    ops: Vec<Op>,
    /// The error that stopped the program, shown once the drawing is done.
    error: Option<LogoError>,
    target: LogTarget,
    time_limit: f64,
    /// The drawing, and the pen color shown, before the run started.
    base: Canvas,
    base_color: Rgb,
    end: Ending,
}

/// A run being played back on the canvas.
struct Playback {
    run: Run,
    timeline: Timeline,
    applied: usize,
    start_time: f64,
    /// While paused: how many seconds of the animation had been played.
    paused_at: Option<f64>,
    in_progress: Option<InProgress>,
    /// Playing it again: the drawing is repeated, but not the console output.
    replay: bool,
}

impl Playback {
    /// Seconds of the animation played so far, when the clock says `now`.
    fn elapsed(&self, now: f64) -> f64 {
        self.paused_at.unwrap_or(now - self.start_time)
    }
}

/// Something that would throw away the program in the editor (or close GoLoGo). If the
/// program has unsaved changes, we ask first.
#[derive(Clone)]
enum Pending {
    Quit,
    New,
    Open(PathBuf),
    Example(&'static str),
}

/// The answer to "Save your program?".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answer {
    Save,
    DontSave,
    Cancel,
}

enum DialogKind {
    Open,
    SaveAs,
}

enum DialogOutcome {
    Picked(PathBuf),
    Cancelled,
    /// The dialog closed instantly: the desktop has no file-dialog service.
    Unavailable,
}

struct PendingDialog {
    kind: DialogKind,
    rx: Receiver<DialogOutcome>,
}

pub struct GoLoGoApp {
    mode: Mode,

    // drawing
    canvas: Canvas,
    pen_color: Rgb,
    view: View,
    show_axes: bool,
    canvas_size: Vec2,

    // language state, shared by both modes
    interp: Interpreter,
    unlimited_statements: bool,
    playback: Option<Playback>,
    /// The last run that finished: **Restart** plays it again.
    last_run: Option<Run>,

    // script mode
    code: String,
    /// The program text as it was when last opened or saved (to notice unsaved changes).
    saved_code: String,
    /// The "Save your program?" question, while it is on screen.
    confirm: Option<Pending>,
    /// What to do once **Save As** has saved the file (after answering "Save").
    after_save: Option<Pending>,
    /// Set when closing has been agreed: the window may close without asking again.
    force_quit: bool,
    console: Vec<LogLine>,
    error_line: Option<usize>,
    scroll_to_error: bool,
    current_file: Option<PathBuf>,
    last_dir: Option<PathBuf>,
    pending_dialog: Option<PendingDialog>,

    // interactive mode
    input: String,
    transcript: Vec<LogLine>,
    history: Vec<String>,
    history_pos: Option<usize>,

    started: bool,
    initial_file: Option<PathBuf>,
    shown_title: String,
}

fn code_editor_id() -> egui::Id {
    egui::Id::unique("gologo_code_editor")
}

fn input_editor_id() -> egui::Id {
    egui::Id::unique("gologo_interactive_input")
}

fn to_color32(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

/// A length of time in plain words: `45 s`, `3 min 20 s`, `2 h 5 min`.
fn format_duration(seconds: f64) -> String {
    let total = seconds.round().max(0.0) as u64;
    match total {
        0..=119 => format!("{total} s"),
        120..=7199 => format!("{} min {} s", total / 60, total % 60),
        _ => format!("{} h {} min", total / 3600, (total % 3600) / 60),
    }
}

/// The rows of the editor that show line `line` (1-based) of the program. A long line wraps onto
/// several rows; `row_ends_line` says, for each row from the top, whether its line ends there.
fn rows_of_line(
    row_ends_line: impl Iterator<Item = bool>,
    line: usize,
) -> Option<std::ops::RangeInclusive<usize>> {
    let (mut this_line, mut first_row, mut row_count) = (1, 0, 0);
    for (row, ends_line) in row_ends_line.enumerate() {
        row_count = row + 1;
        if ends_line {
            if this_line == line {
                return Some(first_row..=row);
            }
            this_line += 1;
            first_row = row + 1;
        }
    }
    // the last line has no line end after it
    if this_line == line && first_row < row_count {
        Some(first_row..=row_count - 1)
    } else {
        None
    }
}

/// What the Animation row says while the animation is paused: `Paused at 12.34 s of 56.78 s`.
fn paused_label(elapsed: f64, total: f64) -> String {
    format!("Paused at {elapsed:.2} s of {total:.2} s")
}

/// The folder that holds the GoLoGo executable (where unsaved programs put their SVG files).
fn app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .or_else(home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The user's home folder.
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_dir())
}

/// The folder with the example programs, if there is one: `animation-examples` next to the
/// app, or else in the folder GoLoGo was started from (which finds it when running from
/// the project folder with `cargo run`).
fn examples_dir(app_dir: &Path, current_dir: Option<&Path>) -> Option<PathBuf> {
    [Some(app_dir), current_dir]
        .into_iter()
        .flatten()
        .map(|base| base.join(EXAMPLES_FOLDER))
        .find(|candidate| candidate.is_dir())
}

/// Where **Open** starts when no program has been opened yet: the examples folder if it
/// exists, otherwise the user's home folder.
fn open_fallback_dir(app_dir: &Path) -> PathBuf {
    let cwd = std::env::current_dir().ok();
    examples_dir(app_dir, cwd.as_deref())
        .or_else(home_dir)
        .unwrap_or_else(|| app_dir.to_path_buf())
}

/// Where a `record` file goes. A full path is used as it is. A relative name goes next to
/// the program file if it has been opened or saved, and otherwise into `app_dir`.
fn output_path(filename: &str, current_file: Option<&Path>, app_dir: &Path) -> PathBuf {
    let path = Path::new(filename);
    if path.is_absolute() {
        return path.to_path_buf();
    }
    let base = current_file.and_then(Path::parent).unwrap_or(app_dir);
    base.join(path)
}

/// The folder a file dialog starts in: the folder of the program being edited, else the last
/// folder used, else `fallback`.
fn dialog_start_dir(
    current_file: Option<&Path>,
    last_dir: Option<&Path>,
    fallback: &Path,
) -> PathBuf {
    let folder = current_file
        .and_then(Path::parent)
        .or(last_dir)
        .unwrap_or(fallback);
    if folder.as_os_str().is_empty() {
        // A bare file name (`gologo draft.glg`) lives in the folder we were started in.
        return std::env::current_dir().unwrap_or_else(|_| fallback.to_path_buf());
    }
    folder.to_path_buf()
}

impl GoLoGoApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_file: Option<PathBuf>) -> Self {
        Self::with_context(&cc.egui_ctx, initial_file)
    }

    fn with_context(ctx: &egui::Context, initial_file: Option<PathBuf>) -> Self {
        setup_style(ctx);
        GoLoGoApp {
            mode: Mode::Script,
            canvas: Canvas::default(),
            pen_color: Rgb::BLACK,
            view: View::default(),
            show_axes: true,
            canvas_size: Vec2::new(700.0, 650.0),
            interp: Interpreter::new(),
            unlimited_statements: false,
            playback: None,
            last_run: None,
            code: String::new(),
            saved_code: String::new(),
            confirm: None,
            after_save: None,
            force_quit: false,
            console: Vec::new(),
            error_line: None,
            scroll_to_error: false,
            current_file: None,
            last_dir: None,
            pending_dialog: None,
            input: String::new(),
            transcript: Vec::new(),
            history: Vec::new(),
            history_pos: None,
            started: false,
            initial_file,
            shown_title: String::new(),
        }
    }

    // ------------------------------------------------------------ logging
    fn log(&mut self, target: LogTarget, text: impl Into<String>, kind: LineKind) {
        let lines = match target {
            LogTarget::Console => &mut self.console,
            LogTarget::Transcript => &mut self.transcript,
        };
        lines.push(LogLine {
            text: text.into(),
            kind,
        });
        if lines.len() > MAX_LOG_LINES {
            lines.drain(..lines.len() - MAX_LOG_LINES);
        }
    }

    fn log_error(&mut self, target: LogTarget, err: &LogoError) {
        self.log(target, format!("Error: {err}"), LineKind::Error);
        if target == LogTarget::Console && err.line > 0 {
            self.error_line = Some(err.line);
            self.scroll_to_error = true;
        }
    }

    // ------------------------------------------------------------ running
    fn run_script(&mut self, ctx: &egui::Context) {
        self.console.clear();
        self.error_line = None;

        let source = self.code.clone();
        let program = match gologo_core::with_big_stack(|| parse(&source)) {
            Ok(p) => p,
            Err(e) => {
                self.log_error(LogTarget::Console, &e);
                return;
            }
        };

        // A script always starts from scratch.
        let unlimited_statements = self.unlimited_statements;
        let (interp, result) = gologo_core::with_big_stack(move || {
            let mut interp = Interpreter::new();
            interp.unlimited_statements = unlimited_statements;
            let result = interp.run_script(&program);
            (interp, result)
        });
        self.interp = interp;
        self.canvas = Canvas::default();
        self.pen_color = Rgb::BLACK;

        self.write_recordings(&result.ops, result.time_limit);
        self.start_playback(
            ctx,
            result.ops,
            result.error,
            LogTarget::Console,
            result.time_limit,
        );
    }

    fn run_interactive(&mut self, ctx: &egui::Context) {
        let text = self.input.trim_end().to_string();
        if text.trim().is_empty() {
            return;
        }
        self.finish_playback_now();

        for (i, line) in text.lines().enumerate() {
            let prefix = if i == 0 { "> " } else { "  " };
            self.log(
                LogTarget::Transcript,
                format!("{prefix}{line}"),
                LineKind::Entry,
            );
        }

        let source = format!("{text}\n");
        let program = match gologo_core::with_big_stack(|| parse(&source)) {
            Ok(p) => p,
            Err(e) => {
                // Nothing ran, so the text stays in the box, ready to be fixed.
                self.log_error(LogTarget::Transcript, &e);
                return;
            }
        };

        if self.history.last() != Some(&text) {
            self.history.push(text.clone());
        }
        self.history_pos = None;
        self.input.clear();

        let mut interp = std::mem::take(&mut self.interp);
        interp.unlimited_statements = self.unlimited_statements;
        let (interp, result) = gologo_core::with_big_stack(move || {
            let result = interp.run_interactive(&program);
            (interp, result)
        });
        self.interp = interp;
        self.start_playback(
            ctx,
            result.ops,
            result.error,
            LogTarget::Transcript,
            result.time_limit,
        );
    }

    fn interactive_reset(&mut self) {
        self.playback = None;
        self.last_run = None;
        self.interp = Interpreter::new();
        self.canvas = Canvas::default();
        self.pen_color = Rgb::BLACK;
        self.transcript.clear();
    }

    /// Writes an SVG file for every `record` block in `ops`.
    fn write_recordings(&mut self, ops: &[Op], time_limit: f64) {
        let options = SvgOptions {
            max_seconds: time_limit,
            ..SvgOptions::default()
        };
        for rec in svg::find_recordings(ops) {
            let anim = svg::precompute_recording(ops, &rec, &options);
            let path = self.resolve_output_path(&rec.filename);
            let svg_text = anim.to_svg();
            let megabytes = svg_text.len() as f64 / 1e6;
            let result = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, svg_text));
            match result {
                Ok(()) => {
                    self.log(
                        LogTarget::Console,
                        format!(
                            "Saved animation to {} ({:.1} s, {} drawing elements)",
                            path.display(),
                            anim.duration(),
                            anim.element_count()
                        ),
                        LineKind::Info,
                    );
                    if anim.duration() > LONG_ANIMATION_SECONDS {
                        self.log(
                            LogTarget::Console,
                            format!(
                                "Heads up: that animation lasts {}. Long animations take a long time \
                                 to watch, and the file can be slow to open in a browser.",
                                format_duration(anim.duration())
                            ),
                            LineKind::Error,
                        );
                    }
                    if megabytes > LARGE_SVG_MB {
                        self.log(
                            LogTarget::Console,
                            format!(
                                "Note: that file is large ({megabytes:.0} MB) and may be slow to open \
                                 in a browser. Recording fewer segments makes a smaller, smoother file."
                            ),
                            LineKind::Error,
                        );
                    }
                }
                Err(e) => {
                    let err = LogoError::new(
                        format!("'record' could not save {}: {e}", path.display()),
                        rec.line,
                    );
                    self.log_error(LogTarget::Console, &err);
                }
            }
        }
    }

    /// See [`output_path`]. Always returns an absolute path, so messages show exactly where
    /// the file went.
    fn resolve_output_path(&self, filename: &str) -> PathBuf {
        let path = output_path(filename, self.current_file.as_deref(), &app_dir());
        std::path::absolute(&path).unwrap_or(path)
    }

    // ------------------------------------------------------------ playback
    /// Starts playing the ops of a program that has just run.
    fn start_playback(
        &mut self,
        ctx: &egui::Context,
        ops: Vec<Op>,
        error: Option<LogoError>,
        target: LogTarget,
        time_limit: f64,
    ) {
        let run = Run {
            ops,
            error,
            target,
            time_limit,
            base: self.canvas.clone(),
            base_color: self.pen_color,
            end: Ending {
                pose: Pose {
                    x: self.interp.x,
                    y: self.interp.y,
                    heading: self.interp.heading,
                },
                visible: self.interp.turtle_visible,
                color: self.interp.color,
            },
        };
        self.last_run = None;
        self.play(ctx, run, false);
    }

    fn play(&mut self, ctx: &egui::Context, run: Run, replay: bool) {
        let timeline = timeline::build(&run.ops, 0.0, run.time_limit);
        if !replay && timeline.total > LONG_ANIMATION_SECONDS {
            // Only possible when the program raised the limit with `timelimit`.
            self.log(
                run.target,
                format!(
                    "Heads up: this animation takes {} to draw (the time limit is {} s). \
                     Use Skip to see the finished drawing right away.",
                    format_duration(timeline.total),
                    gologo_core::fmt::format_number(run.time_limit)
                ),
                LineKind::Error,
            );
        }
        self.playback = Some(Playback {
            run,
            timeline,
            applied: 0,
            start_time: ctx.input(|i| i.time),
            paused_at: None,
            in_progress: None,
            replay,
        });
        ctx.request_repaint();
    }

    fn apply_op(&mut self, op: &Op, target: LogTarget, replay: bool) {
        self.canvas.apply(op);
        match op {
            Op::Line { color, .. } => self.pen_color = *color,
            Op::DrawShape(shape) => self.pen_color = shape.color,
            // A replay repeats the drawing only, not the console output.
            Op::Print(text) if !replay => self.log(target, text.clone(), LineKind::Info),
            _ => {}
        }
    }

    /// Applies every step of `pb` that is finished `t` seconds after it started, and works out
    /// where the turtle is if it is still moving.
    fn advance(&mut self, pb: &mut Playback, t: f64) {
        pb.in_progress = None;
        while pb.applied < pb.run.ops.len() {
            let start = pb.timeline.start[pb.applied];
            let duration = pb.timeline.duration[pb.applied];
            if start + duration <= t {
                self.apply_op(&pb.run.ops[pb.applied], pb.run.target, pb.replay);
                pb.applied += 1;
                continue;
            }
            let op = &pb.run.ops[pb.applied];
            if start <= t && duration > 0.0 {
                match op {
                    Op::Line {
                        x1,
                        y1,
                        x2,
                        y2,
                        heading,
                        ..
                    }
                    | Op::Move {
                        x1,
                        y1,
                        x2,
                        y2,
                        heading,
                        ..
                    } => {
                        let stroke = match op {
                            Op::Line { color, width, .. } => Some((*color, *width)),
                            _ => None,
                        };
                        pb.in_progress = Some(InProgress {
                            from: (*x1, *y1),
                            to: Pose {
                                x: *x2,
                                y: *y2,
                                heading: *heading,
                            },
                            stroke,
                            fraction: ((t - start) / duration).clamp(0.0, 1.0),
                        });
                    }
                    _ => {}
                }
            }
            break;
        }
    }

    /// Advances the running animation to the current time.
    fn update_playback(&mut self, ctx: &egui::Context) {
        let Some(mut pb) = self.playback.take() else {
            return;
        };
        if pb.paused_at.is_some() {
            self.playback = Some(pb); // frozen: nothing to do, and no need to repaint
            return;
        }
        let t = pb.elapsed(ctx.input(|i| i.time));
        self.advance(&mut pb, t);
        if pb.applied >= pb.run.ops.len() {
            self.finish_playback(pb);
        } else {
            ctx.request_repaint();
            self.playback = Some(pb);
        }
    }

    /// **Skip**: applies everything still pending, instantly.
    fn finish_playback_now(&mut self) {
        let Some(mut pb) = self.playback.take() else {
            return;
        };
        while pb.applied < pb.run.ops.len() {
            self.apply_op(&pb.run.ops[pb.applied], pb.run.target, pb.replay);
            pb.applied += 1;
        }
        self.finish_playback(pb);
    }

    /// **Pause** freezes the animation where it is (a half-drawn line stays half drawn);
    /// **Continue** carries on from exactly there.
    fn toggle_pause(&mut self, ctx: &egui::Context) {
        let Some(mut pb) = self.playback.take() else {
            return;
        };
        let now = ctx.input(|i| i.time);
        if let Some(elapsed) = pb.paused_at.take() {
            pb.start_time = now - elapsed; // as if it had been playing all along
            ctx.request_repaint();
            self.playback = Some(pb);
            return;
        }
        let t = pb.elapsed(now);
        self.advance(&mut pb, t);
        if pb.applied >= pb.run.ops.len() {
            self.finish_playback(pb); // it had just finished by itself
        } else {
            pb.paused_at = Some(t);
            self.playback = Some(pb);
        }
    }

    /// **Restart**: draws the last run again from the start (without repeating its console
    /// output).
    fn restart_playback(&mut self, ctx: &egui::Context) {
        let run = match self.playback.take() {
            Some(pb) => pb.run,
            None => match self.last_run.take() {
                Some(run) => run,
                None => return,
            },
        };
        self.canvas = run.base.clone();
        self.pen_color = run.base_color;
        self.play(ctx, run, true);
    }

    fn finish_playback(&mut self, pb: Playback) {
        let Playback {
            mut run, replay, ..
        } = pb;
        self.canvas.pose = run.end.pose;
        self.canvas.turtle_visible = run.end.visible;
        self.pen_color = run.end.color;
        if !replay && let Some(mut err) = run.error.take() {
            if err.line == 0 {
                err.line = self.interp.current_line;
            }
            self.log_error(run.target, &err);
        }
        self.last_run = Some(run);
    }

    // ------------------------------------------------------------ files
    /// Open falls back to the examples folder (else home); Save As to the app's folder.
    fn dialog_dir(&self, opening: bool) -> PathBuf {
        let app = app_dir();
        let fallback = if opening {
            open_fallback_dir(&app)
        } else {
            app
        };
        dialog_start_dir(
            self.current_file.as_deref(),
            self.last_dir.as_deref(),
            &fallback,
        )
    }

    /// File dialogs run on their own thread so the window never freezes
    /// (and the desktop never thinks GoLoGo has stopped responding).
    fn start_dialog(&mut self, ctx: &egui::Context, kind: DialogKind) {
        if self.pending_dialog.is_some() {
            return;
        }
        let is_open = matches!(kind, DialogKind::Open);
        let dir = self.dialog_dir(is_open);
        let file_name = self
            .current_file
            .as_ref()
            .and_then(|f| f.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        let (tx, rx) = mpsc::channel();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let dialog = rfd::FileDialog::new()
                .set_directory(dir)
                .add_filter("GoLoGo programs", &["glg"])
                .add_filter("All files", &["*"]);
            let picked = if is_open {
                dialog.pick_file()
            } else {
                dialog
                    .set_file_name(file_name.unwrap_or_else(|| "drawing.glg".to_string()))
                    .save_file()
            };
            let outcome = match picked {
                Some(path) => DialogOutcome::Picked(path),
                // Nobody cancels a dialog within a third of a second.
                None if started.elapsed() < std::time::Duration::from_millis(300) => {
                    DialogOutcome::Unavailable
                }
                None => DialogOutcome::Cancelled,
            };
            let _ = tx.send(outcome);
            repaint.request_repaint();
        });
        self.pending_dialog = Some(PendingDialog { kind, rx });
    }

    fn poll_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_dialog else {
            return;
        };
        let outcome = match pending.rx.try_recv() {
            Ok(o) => o,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => DialogOutcome::Cancelled,
        };
        let pending = self.pending_dialog.take().expect("checked above");
        let mut path = match outcome {
            DialogOutcome::Picked(path) => path,
            DialogOutcome::Cancelled => {
                self.after_save = None;
                return;
            }
            DialogOutcome::Unavailable => {
                self.after_save = None;
                self.log(
                    LogTarget::Console,
                    "The file dialog could not be opened: this needs your desktop's file-dialog \
                     service (xdg-desktop-portal). Ctrl+S still saves to the current file, and \
                     you can start GoLoGo with a file: gologo my_program.glg",
                    LineKind::Error,
                );
                return;
            }
        };
        match pending.kind {
            DialogKind::Open => self.request(ctx, Pending::Open(path)),
            DialogKind::SaveAs => {
                if path.extension().is_none() {
                    path.set_extension("glg");
                }
                let saved = self.save_to(&path);
                // "Save" was the answer to the question about closing / opening / an example:
                // now that the program is saved, do what was asked.
                match self.after_save.take() {
                    Some(action) if saved => self.perform(ctx, action),
                    _ => {}
                }
            }
        }
    }

    /// Loads a program into the editor. Returns whether it worked.
    fn open_path(&mut self, path: &Path) -> bool {
        match std::fs::read_to_string(path) {
            Ok(content) => {
                self.saved_code.clone_from(&content);
                self.code = content;
                self.error_line = None;
                self.last_dir = path.parent().map(Path::to_path_buf);
                self.current_file = Some(path.to_path_buf());
                self.mode = Mode::Script;
                true
            }
            Err(e) => {
                let err = LogoError::new(format!("could not open {}: {e}", path.display()), 0);
                self.log_error(LogTarget::Console, &err);
                false
            }
        }
    }

    /// Saves the program to `path`. Returns whether it worked.
    fn save_to(&mut self, path: &Path) -> bool {
        match std::fs::write(path, &self.code) {
            Ok(()) => {
                self.saved_code.clone_from(&self.code);
                self.last_dir = path.parent().map(Path::to_path_buf);
                self.current_file = Some(path.to_path_buf());
                self.log(
                    LogTarget::Console,
                    format!("Saved {}", path.display()),
                    LineKind::Info,
                );
                true
            }
            Err(e) => {
                let err = LogoError::new(format!("could not save {}: {e}", path.display()), 0);
                self.log_error(LogTarget::Console, &err);
                self.mode = Mode::Script; // that is where the console with the error is
                false
            }
        }
    }

    /// Ctrl+S: save to the current file, or ask where.
    fn save(&mut self, ctx: &egui::Context) {
        match self.current_file.clone() {
            Some(path) => {
                self.save_to(&path);
            }
            None => self.start_dialog(ctx, DialogKind::SaveAs),
        }
    }

    // ------------------------------------------------------------ unsaved changes
    /// Whether the program in the editor differs from what was last opened or saved.
    fn is_dirty(&self) -> bool {
        self.code != self.saved_code
    }

    /// Does `action` right away - unless that would throw away unsaved changes: then the
    /// question "Save your program?" comes first.
    fn request(&mut self, ctx: &egui::Context, action: Pending) {
        if self.confirm.is_some() {
            return; // already asking
        }
        if self.is_dirty() {
            self.confirm = Some(action);
        } else {
            self.perform(ctx, action);
        }
    }

    fn perform(&mut self, ctx: &egui::Context, action: Pending) {
        match action {
            Pending::Quit => {
                self.force_quit = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Pending::New => self.new_script(),
            Pending::Open(path) => {
                self.open_path(&path);
            }
            Pending::Example(source) => self.load_example(ctx, source),
        }
    }

    /// The user's answer to "Save your program?".
    fn answer(&mut self, ctx: &egui::Context, answer: Answer) {
        let Some(action) = self.confirm.take() else {
            return;
        };
        match answer {
            Answer::Cancel => {}
            Answer::DontSave => self.perform(ctx, action),
            Answer::Save => match self.current_file.clone() {
                Some(path) => {
                    if self.save_to(&path) {
                        self.perform(ctx, action);
                    }
                }
                None if self.pending_dialog.is_some() => {
                    // A file dialog is open already: keep asking, so nothing gets lost.
                    self.confirm = Some(action);
                }
                None => {
                    self.after_save = Some(action);
                    self.start_dialog(ctx, DialogKind::SaveAs);
                }
            },
        }
    }

    /// Shows the question "Save your program?" on top of everything, while there is one.
    fn show_confirm(&mut self, ctx: &egui::Context) {
        let Some(action) = self.confirm.clone() else {
            return;
        };
        // Typing must not change the program behind the question.
        ctx.memory_mut(|m| {
            m.surrender_focus(code_editor_id());
            m.surrender_focus(input_editor_id());
        });
        let what = match self.current_file.as_deref().and_then(Path::file_name) {
            Some(name) => format!(
                "\"{}\" has changes that are not saved.",
                name.to_string_lossy()
            ),
            None => "Your program has not been saved.".to_string(),
        };
        let consequence = match action {
            Pending::Quit => "It will be lost if you close GoLoGo without saving it.",
            Pending::New => "It will be lost if you start a new program without saving it.",
            Pending::Open(_) => "It will be lost if you open another program without saving it.",
            Pending::Example(_) => "It will be lost if you load an example without saving it.",
        };
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("unsaved_changes")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading("Save your program?");
            ui.add_space(8.0);
            ui.label(what);
            ui.label(consequence);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    answer = Some(Answer::Save);
                }
                if ui.button("Don't save").clicked() {
                    answer = Some(Answer::DontSave);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(Answer::Cancel);
                }
            });
        });
        if answer.is_none() && modal.should_close() {
            answer = Some(Answer::Cancel); // Esc, or a click outside
        }
        if let Some(answer) = answer {
            self.answer(ctx, answer);
        }
    }

    fn new_script(&mut self) {
        self.code.clear();
        self.saved_code.clear();
        self.error_line = None;
        self.scroll_to_error = false;
        self.current_file = None;
        self.mode = Mode::Script;
    }

    fn load_example(&mut self, ctx: &egui::Context, source: &str) {
        self.code = source.to_string();
        // An example is a new program: Save must not overwrite the file that was open before,
        // and its SVGs go next to the app (like any program never saved). Nothing of the
        // user's own is in it yet, so there is nothing to save.
        self.saved_code.clone_from(&self.code);
        self.current_file = None;
        self.mode = Mode::Script;
        self.run_script(ctx);
    }

    // ------------------------------------------------------------ shortcuts
    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.confirm.is_some() {
            return; // the question comes first
        }
        let pressed =
            |ctx: &egui::Context, m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));

        if pressed(ctx, Modifiers::NONE, Key::F11) {
            self.toggle_fullscreen(ctx);
        }
        if pressed(ctx, Modifiers::COMMAND, Key::Q) {
            self.request(ctx, Pending::Quit);
        }
        if pressed(ctx, Modifiers::COMMAND, Key::S) {
            self.save(ctx);
        }
        if pressed(ctx, Modifiers::COMMAND, Key::N) {
            self.request(ctx, Pending::New);
        }
        if pressed(ctx, Modifiers::COMMAND, Key::O) {
            self.start_dialog(ctx, DialogKind::Open);
        }
        if pressed(ctx, Modifiers::COMMAND, Key::Enter) {
            match self.mode {
                Mode::Script => self.run_script(ctx),
                Mode::Interactive => self.run_interactive(ctx),
            }
        }
        // Interactive history: Alt+Up / Alt+Down while typing a command.
        if self.mode == Mode::Interactive && ctx.memory(|m| m.has_focus(input_editor_id())) {
            if pressed(ctx, Modifiers::ALT, Key::ArrowUp) {
                self.history_step(true);
            }
            if pressed(ctx, Modifiers::ALT, Key::ArrowDown) {
                self.history_step(false);
            }
        }
    }

    fn toggle_fullscreen(&self, ctx: &egui::Context) {
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
    }

    fn history_step(&mut self, older: bool) {
        if self.history.is_empty() {
            return;
        }
        let last = self.history.len() - 1;
        let next = match (self.history_pos, older) {
            (None, true) => Some(last),
            (Some(p), true) => Some(p.saturating_sub(1)),
            (Some(p), false) if p < last => Some(p + 1),
            _ => None,
        };
        self.history_pos = next;
        self.input = next.map(|p| self.history[p].clone()).unwrap_or_default();
    }

    // ------------------------------------------------------------ canvas
    fn canvas_panel(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Zoom In (+)").clicked() {
                self.zoom_by(1.25);
            }
            if ui.button("Zoom Out (-)").clicked() {
                self.zoom_by(0.8);
            }
            if ui.button("Best Fit").clicked() {
                self.best_fit();
            }
            if ui.button("Reset View").clicked() {
                self.view = View::default();
            }
            ui.label(format!("{:.0}%", self.view.scale * 100.0));
            ui.separator();
            ui.label("Pen:");
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            ui.painter()
                .rect_filled(rect, 2.0, to_color32(self.pen_color));
            ui.painter().rect_stroke(
                rect,
                2.0,
                Stroke::new(1.0, Color32::DARK_GRAY),
                egui::StrokeKind::Inside,
            );
            ui.separator();
            ui.checkbox(&mut self.show_axes, "Axes");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Quit").clicked() {
                    self.request(&ctx, Pending::Quit);
                }
                if ui.button("Full screen (F11)").clicked() {
                    self.toggle_fullscreen(ui.ctx());
                }
            });
        });
        self.animation_buttons(ui);
        ui.add_space(2.0);

        let size = ui.available_size();
        let (response, painter) = ui.allocate_painter(size, Sense::click_and_drag());
        let rect = response.rect;
        self.canvas_size = rect.size();
        let center = rect.center();

        // pan & zoom
        if response.dragged() {
            let d = response.drag_delta();
            self.view.pan(d.x as f64, d.y as f64);
        }
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(if response.dragged() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            });
            let (scroll, pinch, pointer) = ui.input(|i| {
                (
                    i.smooth_scroll_delta.y,
                    i.zoom_delta(),
                    i.pointer.hover_pos(),
                )
            });
            let factor = 1.1_f64.powf(scroll as f64 / 40.0) * pinch as f64;
            if (factor - 1.0).abs() > 1e-9
                && let Some(p) = pointer
            {
                self.view
                    .zoom_at((p.x - center.x) as f64, (p.y - center.y) as f64, factor);
            }
        }

        self.paint_canvas(&painter.with_clip_rect(rect), rect);
    }

    /// **Restart**, **Pause** / **Continue** and **Skip**, for the animation on the canvas.
    fn animation_buttons(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let playing = self.playback.is_some();
        let paused = self
            .playback
            .as_ref()
            .is_some_and(|pb| pb.paused_at.is_some());
        ui.horizontal(|ui| {
            ui.label("Animation:");
            let restart = ui
                .add_enabled(
                    playing || self.last_run.is_some(),
                    egui::Button::new("Restart"),
                )
                .on_hover_text("Draw it again from the start");
            if restart.clicked() {
                self.restart_playback(&ctx);
            }
            // (one width for both names, so the buttons next to it don't move)
            let (name, hint) = if paused {
                ("Continue", "Carry on from where it paused")
            } else {
                ("Pause", "Freeze the animation here")
            };
            let pause = ui
                .add_enabled(
                    playing,
                    egui::Button::new(name).min_size(Vec2::new(PAUSE_BUTTON_WIDTH, 0.0)),
                )
                .on_hover_text(hint);
            if pause.clicked() {
                self.toggle_pause(&ctx);
            }
            let skip = ui
                .add_enabled(playing, egui::Button::new("Skip"))
                .on_hover_text("Jump to the finished drawing");
            if skip.clicked() {
                self.finish_playback_now();
            }
            if let Some(pb) = &self.playback {
                let total = pb.timeline.total;
                let elapsed = pb.elapsed(ctx.input(|i| i.time)).clamp(0.0, total);
                ui.weak(if pb.paused_at.is_some() {
                    paused_label(elapsed, total)
                } else {
                    format!("{} of {}", format_duration(elapsed), format_duration(total))
                });
            }
        });
    }

    fn zoom_by(&mut self, factor: f64) {
        self.view.zoom_at(0.0, 0.0, factor);
    }

    fn best_fit(&mut self) {
        let bounds = self.canvas.bounds();
        self.view.best_fit(
            bounds,
            (self.canvas_size.x as f64, self.canvas_size.y as f64),
        );
    }

    fn screen_pos(&self, center: Pos2, wx: f64, wy: f64) -> Pos2 {
        // Clamp so absurdly large coordinates stay representable.
        let (sx, sy) = self.view.to_screen(wx, wy);
        Pos2::new(
            center.x + sx.clamp(-1e9, 1e9) as f32,
            center.y + sy.clamp(-1e9, 1e9) as f32,
        )
    }

    fn paint_shape(&self, painter: &egui::Painter, center: Pos2, shape: &DrawingShape) {
        let color = to_color32(shape.color);
        let stroke = Stroke::new(shape.stroke_width() as f32, color);
        let at = self.screen_pos(center, shape.x, shape.y);
        let pixels = |units: f64| (units * self.view.scale).min(1e9) as f32;
        match shape.kind {
            ShapeKind::Rectangle(rect) if rect.rotation == 0.0 => {
                let (left, bottom, right, top) = shape.bounds();
                let bounds = Rect::from_min_max(
                    self.screen_pos(center, left, top),
                    self.screen_pos(center, right, bottom),
                );
                if rect.filled {
                    painter.rect_filled(bounds, 0.0, color);
                } else {
                    painter.rect_stroke(bounds, 0.0, stroke, egui::StrokeKind::Middle);
                }
            }
            ShapeKind::Rectangle(rect) => {
                let corners = rect
                    .corner_offsets()
                    .into_iter()
                    .map(|(x, y)| self.screen_pos(center, shape.x + x, shape.y + y))
                    .collect();
                let path = if rect.filled {
                    Shape::convex_polygon(corners, color, Stroke::NONE)
                } else {
                    Shape::closed_line(corners, stroke)
                };
                painter.add(path);
            }
            ShapeKind::Circle { radius } => {
                painter.circle_stroke(at, pixels(radius), stroke);
            }
            ShapeKind::Point { size } => {
                painter.circle_filled(at, pixels(size / 2.0), color);
            }
        }
    }

    fn paint_canvas(&self, painter: &egui::Painter, rect: Rect) {
        painter.rect_filled(rect, 0.0, Color32::WHITE);
        let center = rect.center();

        if self.show_axes {
            let origin = self.screen_pos(center, 0.0, 0.0);
            let stroke = Stroke::new(1.0, AXIS_COLOR);
            painter.line_segment(
                [
                    Pos2::new(rect.left(), origin.y),
                    Pos2::new(rect.right(), origin.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(origin.x, rect.top()),
                    Pos2::new(origin.x, rect.bottom()),
                ],
                stroke,
            );
        }

        let visible = rect.expand(64.0);
        let draw = |seg: &Segment| {
            let p1 = self.screen_pos(center, seg.x1, seg.y1);
            let p2 = self.screen_pos(center, seg.x2, seg.y2);
            // Skip segments that are completely off screen.
            if p1.x.max(p2.x) < visible.left()
                || p1.x.min(p2.x) > visible.right()
                || p1.y.max(p2.y) < visible.top()
                || p1.y.min(p2.y) > visible.bottom()
            {
                return;
            }
            let width = (seg.width * LINE_WIDTH_SCALE) as f32;
            let color = to_color32(seg.color);
            painter.line_segment([p1, p2], Stroke::new(width, color));
            if width >= ROUND_CAP_MIN_WIDTH {
                painter.circle_filled(p1, width / 2.0, color);
                painter.circle_filled(p2, width / 2.0, color);
            }
        };
        for drawing in &self.canvas.drawings {
            match drawing {
                Drawing::Line(seg) => draw(seg),
                Drawing::Shape(shape) => self.paint_shape(painter, center, shape),
            }
        }

        // The turtle is at its last completed pose or partway through a move.
        let mut turtle = (
            self.canvas.pose.x,
            self.canvas.pose.y,
            self.canvas.pose.heading,
        );
        if let Some(ip) = self.playback.as_ref().and_then(|p| p.in_progress) {
            let (ex, ey) = ip.end_point();
            if let Some((color, width)) = ip.stroke {
                draw(&Segment {
                    x1: ip.from.0,
                    y1: ip.from.1,
                    x2: ex,
                    y2: ey,
                    color,
                    width,
                });
            }
            turtle = (ex, ey, ip.to.heading);
        }
        if self.canvas.turtle_visible {
            let at = self.screen_pos(center, turtle.0, turtle.1);
            let (sin, cos) = turtle.2.to_radians().sin_cos();
            let points = MARKER_POINTS
                .iter()
                .map(|&(x, y)| {
                    // rotate clockwise by the heading (screen y points down)
                    Pos2::new(
                        at.x + (x * cos - y * sin) as f32,
                        at.y + (x * sin + y * cos) as f32,
                    )
                })
                .collect();
            painter.add(Shape::convex_polygon(
                points,
                to_color32(MARKER_COLOR),
                Stroke::NONE,
            ));
        }
    }

    // ------------------------------------------------------------ right panel
    fn right_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.mode, Mode::Script, "Script");
            ui.selectable_value(&mut self.mode, Mode::Interactive, "Interactive");
        });
        ui.separator();
        match self.mode {
            Mode::Script => self.script_ui(ui),
            Mode::Interactive => self.interactive_ui(ui),
        }
    }

    fn script_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Run (Ctrl+Enter)").clicked() {
                self.run_script(&ctx);
            }
            if ui.button("New").clicked() {
                self.request(&ctx, Pending::New);
            }
            if ui.button("Open...").clicked() {
                self.start_dialog(&ctx, DialogKind::Open);
            }
            if ui.button("Save").clicked() {
                self.save(&ctx);
            }
            if ui.button("Save As...").clicked() {
                self.start_dialog(&ctx, DialogKind::SaveAs);
            }
            ui.allocate_ui_with_layout(
                Vec2::new(EXAMPLES_CONTROLS_WIDTH, ui.spacing().interact_size.y),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.menu_button("Examples", |ui| {
                        for (name, source) in EXAMPLES {
                            if ui.button(*name).clicked() {
                                self.request(&ctx, Pending::Example(source));
                                ui.close();
                            }
                        }
                    });
                    let (label, hint) = if self.unlimited_statements {
                        (
                            "Unlimited",
                            "Click to restore the 5 million statement limit.",
                        )
                    } else {
                        ("5M limit", "Click to allow unlimited statements per run.")
                    };
                    ui.toggle_value(&mut self.unlimited_statements, label)
                        .on_hover_text(hint);
                },
            );
            let mark = if self.is_dirty() { " *" } else { "" };
            match &self.current_file {
                Some(file) => {
                    let name = file
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    ui.weak(format!("{name}{mark}"));
                }
                None if self.is_dirty() => {
                    ui.weak("not saved *");
                }
                None => {}
            }
        });

        egui::Panel::bottom("console_panel")
            .resizable(true)
            .default_size(180.0)
            .min_size(60.0)
            .show(ui, |ui| {
                ui.label(RichText::new("Console").strong());
                log_view(ui, "console_scroll", &self.console);
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.editor_ui(ui));
    }

    fn editor_ui(&mut self, ui: &mut egui::Ui) {
        let id = code_editor_id();
        handle_tab_keys(ui.ctx(), id, &mut self.code);

        let row_height = ui.text_style_height(&TextStyle::Monospace);
        let rows = ((ui.available_height() / row_height) as usize).max(4);
        let error_line = self.error_line;
        let scroll_to_error = std::mem::take(&mut self.scroll_to_error);

        egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            let mut buffer = editing::CodeBuffer::new(ui.ctx(), &mut self.code);
            let output = egui::TextEdit::multiline(&mut buffer)
                .id(id)
                .code_editor()
                .desired_width(f32::INFINITY)
                .desired_rows(rows)
                .hint_text("Write a program here and press Ctrl+Enter to run it, or pick one from Examples.")
                .show(ui);

            // Tint the line that caused the error. (A long line wraps onto several rows of the
            // editor, so "line 7" is not always the 7th row.)
            if let Some(line) = error_line
                && let Some(rows) = rows_of_line(
                    output.galley.rows.iter().map(|row| row.ends_with_newline),
                    line,
                )
            {
                let offset = output.galley_pos.to_vec2();
                let top = output.galley.rows[*rows.start()].rect().translate(offset).top();
                let bottom = output.galley.rows[*rows.end()].rect().translate(offset).bottom();
                let band = Rect::from_min_max(
                    Pos2::new(output.response.rect.left(), top),
                    Pos2::new(output.response.rect.right(), bottom),
                );
                ui.painter().rect_filled(
                    band,
                    0.0,
                    Color32::from_rgba_unmultiplied(255, 70, 70, 45),
                );
                if scroll_to_error {
                    ui.scroll_to_rect(band, Some(Align::Center));
                }
            }
        });
    }

    fn interactive_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.label("Type commands - several lines are fine - then press Ctrl+Enter.");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Reset").clicked() {
                    self.interactive_reset();
                }
            });
        });

        egui::Panel::bottom("interactive_input_panel")
            .resizable(false)
            .show(ui, |ui| {
                let id = input_editor_id();
                handle_tab_keys(ui.ctx(), id, &mut self.input);
                let mut buffer = editing::CodeBuffer::new(ui.ctx(), &mut self.input);
                ui.add(
                    egui::TextEdit::multiline(&mut buffer)
                        .id(id)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(5)
                        .hint_text(
                            "e.g.  fd 100  (Ctrl+Enter runs; Alt+Up/Down recalls earlier commands)",
                        ),
                );
                ui.horizontal(|ui| {
                    if ui.button("Run (Ctrl+Enter)").clicked() {
                        self.run_interactive(&ctx);
                    }
                    ui.weak("The drawing keeps growing: nothing is cleared between commands.");
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                log_view(ui, "transcript_scroll", &self.transcript);
            });
    }
}

/// Tab / Shift+Tab indent and dedent inside the text editor `id`.
fn handle_tab_keys(ctx: &egui::Context, id: egui::Id, text: &mut String) {
    if !ctx.memory(|m| m.has_focus(id)) {
        return;
    }
    let dedent = ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab));
    let indent = !dedent && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab));
    if !dedent && !indent {
        return;
    }
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let end = text.chars().count();
    let (primary, secondary) = match state.cursor.char_range() {
        Some(r) => (r.primary.index.0.min(end), r.secondary.index.0.min(end)),
        None => (end, end),
    };
    let edit = if dedent {
        editing::dedent(text, primary, secondary)
    } else {
        editing::indent(text, primary, secondary)
    };
    *text = edit.text;
    state.cursor.set_char_range(Some(egui::text::CCursorRange {
        primary: egui::text::CCursor::new(edit.primary),
        secondary: egui::text::CCursor::new(edit.secondary),
        h_pos: None,
    }));
    state.store(ctx, id);
}

/// A scrolling, selectable list of log lines that sticks to the bottom.
/// Long lines wrap, so error messages are never cut off.
fn log_view(ui: &mut egui::Ui, id: &str, lines: &[LogLine]) {
    egui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink(false)
        .stick_to_bottom(true)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for line in lines {
                let color = match line.kind {
                    LineKind::Info => INFO_COLOR,
                    LineKind::Error => ERROR_COLOR,
                    LineKind::Entry => ENTRY_COLOR,
                };
                ui.label(RichText::new(&line.text).monospace().color(color));
            }
        });
}

fn setup_style(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Light);
    ctx.global_style_mut(|style| {
        use egui::{FontFamily, FontId};
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(15.0, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(15.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(15.0, FontFamily::Monospace),
        );
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(12.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(20.0, FontFamily::Proportional),
        );
    });
}

impl eframe::App for GoLoGoApp {
    /// Closing the window (the X button, Alt+F4...) with unsaved changes asks first.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.force_quit && self.is_dirty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.request(ctx, Pending::Quit);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

impl GoLoGoApp {
    fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();

        if !self.started {
            self.started = true;
            // Ask again now that the window exists: some X11 window managers ignore a
            // "start maximized" request made before the window is shown.
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            // Start empty, unless GoLoGo was started with a program to open (`gologo file.glg`).
            if let Some(path) = self.initial_file.take()
                && self.open_path(&path)
            {
                self.run_script(&ctx);
            }
        }

        self.handle_shortcuts(&ctx);
        self.poll_dialog(&ctx);
        self.update_playback(&ctx);

        let mut title = match &self.current_file {
            Some(f) => format!(
                "GoLoGo - {}",
                f.file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default()
            ),
            None => "GoLoGo".to_string(),
        };
        if self.is_dirty() {
            title.push_str(" *");
        }
        if title != self.shown_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.shown_title = title;
        }

        let right_width = (ui.available_width() * RIGHT_PANEL_FRACTION).floor();
        egui::Panel::right("right_panel")
            .exact_size(right_width)
            .resizable(false)
            .show(ui, |ui| self.right_panel(ui));
        egui::CentralPanel::default().show(ui, |ui| self.canvas_panel(ui));
        self.show_confirm(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_written_in_plain_words() {
        assert_eq!(format_duration(0.4), "0 s");
        assert_eq!(format_duration(45.0), "45 s");
        assert_eq!(format_duration(119.4), "119 s");
        assert_eq!(format_duration(200.0), "3 min 20 s");
        assert_eq!(format_duration(7500.0), "2 h 5 min");
    }

    #[test]
    fn saved_programs_put_svgs_next_to_the_program() {
        let p = output_path(
            "a.svg",
            Some(Path::new("/home/me/art/draft.glg")),
            Path::new("/opt/gologo"),
        );
        assert_eq!(p, Path::new("/home/me/art/a.svg"));
        let p = output_path(
            "svgs/a.svg",
            Some(Path::new("/home/me/art/draft.glg")),
            Path::new("/opt/gologo"),
        );
        assert_eq!(p, Path::new("/home/me/art/svgs/a.svg"));
    }

    #[test]
    fn unsaved_programs_put_svgs_in_the_app_folder() {
        let p = output_path("a.svg", None, Path::new("/opt/gologo"));
        assert_eq!(p, Path::new("/opt/gologo/a.svg"));
    }

    #[test]
    fn full_paths_are_used_as_they_are() {
        let p = output_path(
            "/tmp/x/a.svg",
            Some(Path::new("/home/me/draft.glg")),
            Path::new("/opt/gologo"),
        );
        assert_eq!(p, Path::new("/tmp/x/a.svg"));
        let p = output_path("/tmp/x/a.svg", None, Path::new("/opt/gologo"));
        assert_eq!(p, Path::new("/tmp/x/a.svg"));
    }

    #[test]
    fn a_program_opened_by_bare_file_name_means_the_current_folder() {
        // `gologo draft.glg`: the file's "parent" is the empty path, i.e. the folder we were started in.
        let p = output_path(
            "a.svg",
            Some(Path::new("draft.glg")),
            Path::new("/opt/gologo"),
        );
        assert_eq!(p, Path::new("a.svg"));
    }

    #[test]
    fn dialogs_start_in_the_fallback_folder_when_nothing_has_been_opened() {
        let d = dialog_start_dir(None, None, Path::new("/opt/gologo"));
        assert_eq!(d, Path::new("/opt/gologo"));
    }

    #[test]
    fn dialogs_start_next_to_the_current_program_once_there_is_one() {
        let d = dialog_start_dir(
            Some(Path::new("/home/me/art/draft.glg")),
            Some(Path::new("/elsewhere")),
            Path::new("/opt/gologo"),
        );
        assert_eq!(d, Path::new("/home/me/art"));
        let d = dialog_start_dir(
            None,
            Some(Path::new("/elsewhere")),
            Path::new("/opt/gologo"),
        );
        assert_eq!(d, Path::new("/elsewhere"));
    }

    #[test]
    fn dialog_start_for_a_bare_file_name_is_the_current_folder() {
        let d = dialog_start_dir(Some(Path::new("draft.glg")), None, Path::new("/opt/gologo"));
        assert_eq!(d, std::env::current_dir().unwrap());
    }

    /// A fresh empty folder under the system temp dir, removed again when dropped.
    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("gologo-test-{}-{label}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_examples_folder_is_found_next_to_the_app() {
        let app = TempDir::new("app-with-examples");
        let cwd = TempDir::new("cwd-with-examples");
        std::fs::create_dir(app.0.join(EXAMPLES_FOLDER)).unwrap();
        std::fs::create_dir(cwd.0.join(EXAMPLES_FOLDER)).unwrap();
        // the one next to the app wins over the one in the launch folder
        assert_eq!(
            examples_dir(&app.0, Some(&cwd.0)),
            Some(app.0.join(EXAMPLES_FOLDER))
        );
    }

    #[test]
    fn otherwise_the_examples_folder_is_found_in_the_launch_folder() {
        let app = TempDir::new("app-without-examples");
        let cwd = TempDir::new("cwd-with-examples-only");
        std::fs::create_dir(cwd.0.join(EXAMPLES_FOLDER)).unwrap();
        assert_eq!(
            examples_dir(&app.0, Some(&cwd.0)),
            Some(cwd.0.join(EXAMPLES_FOLDER))
        );
    }

    #[test]
    fn no_examples_folder_means_none() {
        let app = TempDir::new("app-nothing");
        let cwd = TempDir::new("cwd-nothing");
        assert_eq!(examples_dir(&app.0, Some(&cwd.0)), None);
        assert_eq!(examples_dir(&app.0, None), None);
        // a plain *file* with that name doesn't count
        std::fs::write(app.0.join(EXAMPLES_FOLDER), "not a folder").unwrap();
        assert_eq!(examples_dir(&app.0, None), None);
    }

    #[test]
    fn open_falls_back_to_the_home_folder_without_an_examples_folder() {
        // (this test runs from the crate folder, which has no `animation-examples` in it)
        let app = TempDir::new("app-for-open-fallback");
        let start = open_fallback_dir(&app.0);
        match home_dir() {
            Some(home) => assert_eq!(start, home),
            None => assert_eq!(start, app.0),
        }
    }

    #[test]
    fn open_prefers_the_examples_folder_next_to_the_app() {
        let app = TempDir::new("app-for-open-examples");
        std::fs::create_dir(app.0.join(EXAMPLES_FOLDER)).unwrap();
        assert_eq!(open_fallback_dir(&app.0), app.0.join(EXAMPLES_FOLDER));
    }

    #[test]
    fn the_app_folder_exists() {
        assert!(app_dir().is_dir());
    }

    // ---- the app itself, driven through headless egui frames ---------------------------

    /// An app with a fake clock: `frame(dt)` shows one frame `dt` seconds after the last one.
    struct Harness {
        ctx: egui::Context,
        app: GoLoGoApp,
        time: f64,
        /// How soon the last frame asked to be followed by another one.
        repaint_delay: std::time::Duration,
    }

    impl Harness {
        fn new() -> Self {
            let ctx = egui::Context::default();
            let app = GoLoGoApp::with_context(&ctx, None);
            let mut h = Harness {
                ctx,
                app,
                time: 0.0,
                repaint_delay: std::time::Duration::MAX,
            };
            h.frame(0.0);
            h
        }

        fn frame(&mut self, dt: f64) {
            self.frame_with_events(dt, 1600.0, Vec::new());
        }

        fn frame_with_events(
            &mut self,
            dt: f64,
            width: f32,
            events: Vec<egui::Event>,
        ) -> egui::FullOutput {
            self.time += dt;
            let input = egui::RawInput {
                time: Some(self.time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 900.0))),
                events,
                ..Default::default()
            };
            let app = &mut self.app;
            let mut output = self.ctx.run_ui(input, |ui| app.show(ui));
            output.textures_delta.clear(); // (egui insists they are handled or cleared)
            self.repaint_delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            output
        }

        /// Runs `source` as a script (starting its animation at the current time).
        fn run(&mut self, source: &str) {
            self.app.code = source.to_string();
            let ctx = self.ctx.clone();
            self.app.run_script(&ctx);
        }

        fn console_count(&self, text: &str) -> usize {
            self.app.console.iter().filter(|l| l.text == text).count()
        }
    }

    /// Two 100-step lines at 100 steps per second: the animation takes 2 seconds, and the
    /// program prints a 7 at the very end.
    const TWO_SECONDS: &str = "speed 100\nfd 100\nrt 90\nfd 100\nprint 7\n";

    #[test]
    fn scripts_save_recordings_with_computed_filenames() {
        let dir = TempDir::new("computed-recording-filename");
        let mut h = Harness::new();
        h.app.current_file = Some(dir.0.join("figure.glg"));
        h.run(concat!(
            "N = 100\nk = 3\n",
            "filename = str(\"figure_\", N, \"_\", k, \".svg\")\n",
            "record filename:\n  fd 10\n",
        ));
        let svg = std::fs::read_to_string(dir.0.join("figure_100_3.svg")).unwrap();
        assert!(svg.starts_with("<svg"));
    }

    #[test]
    fn enter_auto_indents_both_editors_and_ctrl_enter_runs_the_code() {
        for (mode, id) in [
            (Mode::Script, code_editor_id()),
            (Mode::Interactive, input_editor_id()),
        ] {
            let mut h = Harness::new();
            h.app.mode = mode;
            h.frame(0.0);
            h.ctx.memory_mut(|m| m.request_focus(id));
            let enter = |modifiers| egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };

            h.frame_with_events(
                0.01,
                1600.0,
                vec![
                    egui::Event::Text("repeat 3:".into()),
                    enter(Modifiers::NONE),
                    egui::Event::Text("repeat 2: # nested".into()),
                    enter(Modifiers::NONE),
                    egui::Event::Text("fd 10 # comment ending in a colon:".into()),
                    enter(Modifiers::NONE),
                ],
            );
            let text = match mode {
                Mode::Script => &h.app.code,
                Mode::Interactive => &h.app.input,
            };
            assert_eq!(
                text,
                "repeat 3:\n  repeat 2: # nested\n    fd 10 # comment ending in a colon:\n    "
            );

            h.frame_with_events(
                0.01,
                1600.0,
                vec![enter(Modifiers::CTRL | Modifiers::COMMAND)],
            );
            h.frame(0.1);
            assert_eq!(h.app.canvas.drawings.len(), 6);
        }
    }

    #[test]
    fn the_statement_limit_button_switches_both_modes() {
        const SOURCE: &str = "repeat 5000000:\n  pu\nprint 7\n";
        let mut h = Harness::new();
        let click = |h: &mut Harness, label: &str| {
            // Use the application's minimum width to exercise toolbar wrapping.
            let width = 800.0;
            let output = h.frame_with_events(0.0, width, Vec::new());
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Text(text) if text.galley.text() == label => {
                        Some(text.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("button {label:?} is missing"));
            let pointer_button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            h.frame_with_events(
                0.01,
                width,
                vec![egui::Event::PointerMoved(pos), pointer_button(true)],
            );
            h.frame_with_events(0.01, width, vec![pointer_button(false)]);
        };
        let hit_limit = |lines: &[LogLine]| {
            lines
                .iter()
                .any(|line| line.kind == LineKind::Error && line.text.contains("statement limit"))
        };
        h.run(SOURCE);
        h.frame(0.1);
        assert!(hit_limit(&h.app.console));
        assert_eq!(h.console_count("7"), 0);

        click(&mut h, "5M limit");
        h.run(SOURCE);
        h.frame(0.1);
        assert!(!hit_limit(&h.app.console));
        assert_eq!(h.console_count("7"), 1);

        h.app.mode = Mode::Interactive;
        h.app.interactive_reset();
        h.app.input = SOURCE.into();
        let ctx = h.ctx.clone();
        h.app.run_interactive(&ctx);
        h.frame(0.1);
        assert!(!hit_limit(&h.app.transcript));
        assert!(h.app.transcript.iter().any(|line| line.text == "7"));

        h.app.mode = Mode::Script;
        click(&mut h, "Unlimited");
        h.app.mode = Mode::Interactive;
        h.app.input = SOURCE.into();
        h.app.run_interactive(&ctx);
        h.frame(0.1);
        assert!(hit_limit(&h.app.transcript));
    }

    #[test]
    fn an_example_is_a_new_program_not_the_file_that_was_open() {
        let dir = TempDir::new("example-is-new");
        let file = dir.0.join("mine.glg");
        std::fs::write(&file, "fd 50\n").unwrap();
        let mut h = Harness::new();
        assert!(h.app.open_path(&file));
        assert_eq!(h.app.current_file.as_deref(), Some(file.as_path()));

        let ctx = h.ctx.clone();
        h.app.load_example(&ctx, EXAMPLES[0].1);
        assert_eq!(h.app.current_file, None, "Save would overwrite mine.glg");
        assert!(
            !h.app.is_dirty(),
            "an untouched example has nothing to save"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "fd 50\n");
    }

    #[test]
    fn changes_are_noticed_until_saved() {
        let dir = TempDir::new("dirty");
        let file = dir.0.join("a.glg");
        let mut h = Harness::new();
        assert!(
            !h.app.is_dirty(),
            "a new, empty program has nothing to save"
        );
        h.app.code = "fd 10".into();
        assert!(h.app.is_dirty());
        assert!(h.app.save_to(&file));
        assert!(!h.app.is_dirty());
        h.app.code.push_str("\nrt 90");
        assert!(h.app.is_dirty());
        assert!(h.app.open_path(&file));
        assert!(!h.app.is_dirty());
        assert_eq!(h.app.code, "fd 10");
        // the title and the file label show it too (drawn without trouble)
        h.app.code.push('x');
        h.frame(0.1);
    }

    #[test]
    fn closing_with_nothing_to_save_just_closes() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.app.request(&ctx, Pending::Quit);
        assert!(h.app.confirm.is_none());
        assert!(h.app.force_quit);
    }

    #[test]
    fn closing_with_unsaved_changes_asks_first() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.app.code = "fd 10".into();
        h.app.request(&ctx, Pending::Quit);
        assert!(h.app.confirm.is_some());
        assert!(!h.app.force_quit, "must not close before the answer");
        h.frame(0.1); // the question is drawn
        h.frame(0.1);

        // Cancel: nothing happens and nothing is lost
        h.app.answer(&ctx, Answer::Cancel);
        assert!(h.app.confirm.is_none() && !h.app.force_quit);
        assert_eq!(h.app.code, "fd 10");

        // Don't save: closes
        h.app.request(&ctx, Pending::Quit);
        h.app.answer(&ctx, Answer::DontSave);
        assert!(h.app.force_quit);
    }

    #[test]
    fn answering_save_saves_the_file_and_then_closes() {
        let dir = TempDir::new("save-then-quit");
        let file = dir.0.join("mine.glg");
        std::fs::write(&file, "fd 50\n").unwrap();
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        assert!(h.app.open_path(&file));
        h.app.code = "fd 99\n".into();
        h.app.request(&ctx, Pending::Quit);
        assert!(h.app.confirm.is_some());
        h.app.answer(&ctx, Answer::Save);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "fd 99\n");
        assert!(h.app.force_quit);
    }

    #[test]
    fn a_failed_save_does_not_close_the_app() {
        let dir = TempDir::new("failed-save");
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        // a "file" inside a folder that does not exist cannot be written
        h.app.current_file = Some(dir.0.join("no-such-folder").join("a.glg"));
        h.app.code = "fd 1".into();
        h.app.request(&ctx, Pending::Quit);
        h.app.answer(&ctx, Answer::Save);
        assert!(!h.app.force_quit);
        assert!(h.app.is_dirty());
        assert!(
            h.app
                .console
                .iter()
                .any(|l| l.text.contains("could not save"))
        );
    }

    #[test]
    fn save_as_for_a_new_program_continues_with_what_was_asked() {
        let dir = TempDir::new("save-as-then-quit");
        let file = dir.0.join("new.glg");
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.app.code = "fd 7\n".into();
        // As if "Save" was answered and the Save As dialog is open...
        let (tx, rx) = mpsc::channel();
        h.app.after_save = Some(Pending::Quit);
        h.app.pending_dialog = Some(PendingDialog {
            kind: DialogKind::SaveAs,
            rx,
        });
        h.app.poll_dialog(&ctx);
        assert!(!h.app.force_quit, "still waiting for the dialog");
        // ...and a name is picked
        tx.send(DialogOutcome::Picked(file.clone())).unwrap();
        h.app.poll_dialog(&ctx);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "fd 7\n");
        assert_eq!(h.app.current_file.as_deref(), Some(file.as_path()));
        assert!(h.app.force_quit);
    }

    #[test]
    fn cancelling_save_as_cancels_closing() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.app.code = "fd 7\n".into();
        let (tx, rx) = mpsc::channel();
        h.app.after_save = Some(Pending::Quit);
        h.app.pending_dialog = Some(PendingDialog {
            kind: DialogKind::SaveAs,
            rx,
        });
        tx.send(DialogOutcome::Cancelled).unwrap();
        h.app.poll_dialog(&ctx);
        assert!(!h.app.force_quit);
        assert!(h.app.after_save.is_none());
        assert_eq!(h.app.code, "fd 7\n");
    }

    #[test]
    fn opening_or_loading_an_example_asks_before_replacing_unsaved_work() {
        let dir = TempDir::new("open-asks");
        let other = dir.0.join("other.glg");
        std::fs::write(&other, "bk 5\n").unwrap();
        let mut h = Harness::new();
        let ctx = h.ctx.clone();

        h.app.code = "my own work".into();
        h.app.request(&ctx, Pending::Open(other.clone()));
        assert_eq!(h.app.code, "my own work", "asked first");
        h.app.answer(&ctx, Answer::Cancel);
        assert_eq!(h.app.code, "my own work");

        h.app.request(&ctx, Pending::Example(EXAMPLES[0].1));
        assert_eq!(h.app.code, "my own work", "asked first");
        h.app.answer(&ctx, Answer::Cancel);
        assert_eq!(h.app.code, "my own work");

        h.app.request(&ctx, Pending::Open(other.clone()));
        h.app.answer(&ctx, Answer::DontSave);
        assert_eq!(h.app.code, "bk 5\n");

        // nothing unsaved: no question
        h.app.request(&ctx, Pending::Example(EXAMPLES[0].1));
        assert!(h.app.confirm.is_none());
        assert_eq!(h.app.code, EXAMPLES[0].1);
    }

    #[test]
    fn new_button_clears_editor_detaches_file_and_protects_unsaved_changes() {
        let dir = TempDir::new("new-script");
        let file = dir.0.join("mine.glg");
        std::fs::write(&file, "fd 50\n").unwrap();
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        assert!(h.app.open_path(&file));
        h.app.error_line = Some(1);

        // Click "New" in the Script toolbar when there are no unsaved changes.
        let width = 800.0;
        let output = h.frame_with_events(0.0, width, Vec::new());
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(text) if text.galley.text() == "New" => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("New button is missing");
        let pointer_button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.frame_with_events(
            0.01,
            width,
            vec![egui::Event::PointerMoved(pos), pointer_button(true)],
        );
        h.frame_with_events(0.01, width, vec![pointer_button(false)]);

        assert!(h.app.confirm.is_none());
        assert!(h.app.code.is_empty());
        assert!(h.app.current_file.is_none());
        assert!(h.app.error_line.is_none());
        assert!(!h.app.is_dirty());

        // With unsaved changes, New asks first.
        assert!(h.app.open_path(&file));
        h.app.code = "fd 99\n".into();
        h.app.request(&ctx, Pending::New);
        assert!(h.app.confirm.is_some());
        h.frame(0.1); // draws confirmation modal
        h.app.answer(&ctx, Answer::Cancel);
        assert_eq!(h.app.code, "fd 99\n");
        assert_eq!(h.app.current_file.as_deref(), Some(file.as_path()));

        // Answering Save saves the current file, then clears and detaches.
        h.app.request(&ctx, Pending::New);
        h.app.answer(&ctx, Answer::Save);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "fd 99\n");
        assert!(h.app.code.is_empty());
        assert!(h.app.current_file.is_none());
        assert!(!h.app.is_dirty());

        // Answering Don't save discards unsaved changes and detaches.
        h.app.code = "rt 45\n".into();
        h.app.request(&ctx, Pending::New);
        h.app.answer(&ctx, Answer::DontSave);
        assert!(h.app.code.is_empty());
        assert!(h.app.current_file.is_none());
        assert!(!h.app.is_dirty());
    }

    #[test]
    fn a_mistake_in_interactive_mode_keeps_what_was_typed() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.app.mode = Mode::Interactive;
        h.app.input = "fd 100\nrt (".into();
        h.app.run_interactive(&ctx);
        assert_eq!(
            h.app.input, "fd 100\nrt (",
            "the text is still there to be fixed"
        );
        assert!(
            h.app
                .transcript
                .iter()
                .any(|l| l.text.starts_with("Error:"))
        );
        assert!(
            h.app.history.is_empty(),
            "a command that did not run is not history"
        );

        h.app.input = "fd 100\nrt 90".into();
        h.app.run_interactive(&ctx);
        assert!(h.app.input.is_empty());
        assert_eq!(h.app.history, vec!["fd 100\nrt 90".to_string()]);
    }

    #[test]
    fn skip_finishes_the_animation_at_once() {
        let mut h = Harness::new();
        h.run(TWO_SECONDS);
        h.frame(0.5);
        assert!(h.app.playback.is_some());
        assert_eq!(h.app.canvas.drawings.len(), 0);

        h.app.finish_playback_now();
        assert!(h.app.playback.is_none());
        assert_eq!(h.app.canvas.drawings.len(), 2);
        assert_eq!(h.console_count("7"), 1);
        assert!(h.app.last_run.is_some());
    }

    #[test]
    fn coordinate_shapes_draw_in_place_without_using_turtle_speed_or_pen_state() {
        let mut h = Harness::new();
        h.run(concat!(
            "pu\ngoto(1, 2)\nrt 90\nspeed 10\ncolor \"red\"\npensize 3\n",
            "square(3, -14, 6)\nrectangle(1, 2, 8, 4)\ncircle(-10, 4, 5)\n",
            "filledcircle(2, 10, 3)\npoint(2, 12, 4)\n",
            "rectangle(1, 2, 8, 4, rotate=90)\nfilledsquare(2, 0, 4, rotate=90)\n",
            "fd 2\nwait 1\nclear\n",
        ));
        h.frame(0.0);
        let canvas = &h.app.canvas;
        let shape_bounds: Vec<_> = canvas
            .drawings
            .iter()
            .map(|drawing| {
                let Drawing::Shape(shape) = drawing else {
                    panic!("unexpected line")
                };
                assert_eq!(shape.color, Rgb::new(255, 0, 0));
                assert_eq!(shape.pen_width, 3.0);
                shape.bounds()
            })
            .collect();
        assert_eq!(
            shape_bounds,
            [
                (0.0, -17.0, 6.0, -11.0),
                (-3.0, 0.0, 5.0, 4.0),
                (-15.0, -1.0, -5.0, 9.0),
                (-1.0, 7.0, 5.0, 13.0),
                (0.0, 10.0, 4.0, 14.0),
                (-1.0, -2.0, 3.0, 6.0),
                (0.0, -2.0, 4.0, 2.0),
            ]
        );
        assert_eq!(canvas.bounds(), (-15.0, -17.0, 6.0, 14.0));
        h.frame(0.2);
        assert_eq!(
            h.app.canvas.pose,
            Pose {
                x: 3.0,
                y: 2.0,
                heading: 90.0
            }
        );
        assert_eq!(h.app.interp.speed, 10.0);
        h.frame(1.0);
        assert!(h.app.canvas.drawings.is_empty());
        assert!(h.app.playback.is_none());
    }

    #[test]
    fn the_turtle_animates_with_the_pen_up_and_starts_the_line_at_its_destination() {
        let mut h = Harness::new();
        h.run("speed 100\npu\nfd 100\npd\nfd 100\n");

        h.frame(0.5);
        let move_in_progress = h.app.playback.as_ref().unwrap().in_progress.unwrap();
        assert_eq!(move_in_progress.end_point(), (0.0, 50.0));
        assert!(move_in_progress.stroke.is_none());
        assert!(h.app.canvas.drawings.is_empty());

        h.frame(0.75);
        let line_in_progress = h.app.playback.as_ref().unwrap().in_progress.unwrap();
        assert_eq!(line_in_progress.from, (0.0, 100.0));
        assert_eq!(line_in_progress.end_point(), (0.0, 125.0));
        assert!(line_in_progress.stroke.is_some());

        h.frame(0.75);
        assert_eq!(h.app.canvas.drawings.len(), 1);
        assert_eq!(h.app.canvas.pose.y, 200.0);
        assert!(h.app.playback.is_none());
    }

    #[test]
    fn pause_freezes_the_animation_and_continue_carries_on_from_there() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.run(TWO_SECONDS);
        h.frame(0.5); // half way along the first line
        h.app.toggle_pause(&ctx);

        let pb = h.app.playback.as_ref().expect("still there, just paused");
        assert_eq!(pb.paused_at, Some(0.5));
        assert!((pb.in_progress.unwrap().fraction - 0.5).abs() < 1e-9);
        assert_eq!(h.app.canvas.drawings.len(), 0);

        // however long it stays paused, nothing moves
        h.frame(10.0);
        h.frame(10.0);
        let pb = h.app.playback.as_ref().unwrap();
        assert_eq!(pb.paused_at, Some(0.5));
        assert!((pb.in_progress.unwrap().fraction - 0.5).abs() < 1e-9);
        assert_eq!(h.app.canvas.drawings.len(), 0);
        assert_eq!(h.console_count("7"), 0);

        // Continue: picks up at 0.5 s, not at 20.5 s
        h.app.toggle_pause(&ctx);
        assert!(h.app.playback.as_ref().unwrap().paused_at.is_none());
        h.frame(0.25);
        let ip = h.app.playback.as_ref().unwrap().in_progress.unwrap();
        assert!((ip.fraction - 0.75).abs() < 1e-9, "{}", ip.fraction);
        h.frame(2.0);
        assert!(h.app.playback.is_none(), "finished");
        assert_eq!(h.app.canvas.drawings.len(), 2);
        assert_eq!(h.console_count("7"), 1, "nothing was dropped");
        assert!((h.app.canvas.pose.y - 100.0).abs() < 1e-6);
    }

    #[test]
    fn a_paused_animation_does_not_keep_the_window_busy() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.run(TWO_SECONDS);
        h.frame(0.5);
        assert!(
            h.repaint_delay < std::time::Duration::from_secs(1),
            "a playing animation asks for the next frame"
        );
        h.app.toggle_pause(&ctx);
        h.frame(0.1);
        h.frame(0.1);
        assert_eq!(
            h.repaint_delay,
            std::time::Duration::MAX,
            "paused: no repainting until something happens"
        );
        h.app.toggle_pause(&ctx);
        h.frame(0.1);
        assert!(h.repaint_delay < std::time::Duration::from_secs(1));
    }

    #[test]
    fn pausing_can_be_repeated_and_does_nothing_without_an_animation() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.app.toggle_pause(&ctx); // nothing playing: harmless
        assert!(h.app.playback.is_none());

        h.run(TWO_SECONDS);
        h.frame(0.5);
        h.app.toggle_pause(&ctx);
        h.frame(3.0);
        h.app.toggle_pause(&ctx);
        h.frame(0.5); // 1.0 s played: the first line is done
        assert_eq!(h.app.canvas.drawings.len(), 1);
        h.app.toggle_pause(&ctx);
        h.frame(3.0);
        assert_eq!(h.app.canvas.drawings.len(), 1, "paused again");
        h.app.toggle_pause(&ctx);
        h.frame(1.5);
        assert!(h.app.playback.is_none());
        assert_eq!(h.app.canvas.drawings.len(), 2);
    }

    #[test]
    fn skip_and_restart_work_while_paused() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.run(TWO_SECONDS);
        h.frame(0.5);
        h.app.toggle_pause(&ctx);
        h.app.finish_playback_now();
        assert!(h.app.playback.is_none());
        assert_eq!(h.app.canvas.drawings.len(), 2);
        assert_eq!(h.console_count("7"), 1);

        h.run(TWO_SECONDS);
        h.frame(1.5);
        h.app.toggle_pause(&ctx);
        h.app.restart_playback(&ctx);
        let pb = h.app.playback.as_ref().unwrap();
        assert!(pb.paused_at.is_none(), "a restart plays");
        assert_eq!(h.app.canvas.drawings.len(), 0);
        h.frame(3.0);
        assert_eq!(h.app.canvas.drawings.len(), 2);
    }

    #[test]
    fn running_something_new_ends_a_paused_animation() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();

        // a new script starts from scratch
        h.run(TWO_SECONDS);
        h.frame(0.5);
        h.app.toggle_pause(&ctx);
        h.run("fd 5\n");
        h.frame(0.1);
        assert!(h.app.playback.is_none());
        assert_eq!(h.app.canvas.drawings.len(), 1);

        // a new Interactive command first finishes the paused animation, then adds to it
        h.app.mode = Mode::Interactive;
        h.app.input = "speed 100\nfd 100".into();
        h.app.run_interactive(&ctx);
        h.frame(0.5);
        h.app.toggle_pause(&ctx);
        assert!(h.app.playback.as_ref().unwrap().paused_at.is_some());
        h.app.input = "rt 90".into();
        h.app.run_interactive(&ctx);
        h.frame(0.1);
        assert!(h.app.playback.is_none());
        assert_eq!(
            h.app.canvas.drawings.len(),
            2,
            "the paused line was completed"
        );
        assert!((h.app.canvas.pose.y - 105.0).abs() < 1e-6);
    }

    #[test]
    fn a_line_that_wraps_is_found_by_its_line_number() {
        // rows: line 1 wraps onto 3 rows, line 2 is one row, line 3 wraps onto 2 rows
        let rows = [false, false, true, true, false, false];
        let find = |line| rows_of_line(rows.iter().copied(), line);
        assert_eq!(find(1), Some(0..=2));
        assert_eq!(find(2), Some(3..=3));
        assert_eq!(find(3), Some(4..=5));
        assert_eq!(find(4), None);
        assert_eq!(find(0), None);
        // no wrapping at all: line N is row N
        let plain = [true, true, true, false];
        assert_eq!(rows_of_line(plain.iter().copied(), 3), Some(2..=2));
        // blank lines are rows too, including the empty one after a final newline
        assert_eq!(
            rows_of_line([true, true, false].into_iter(), 2),
            Some(1..=1)
        );
        assert_eq!(
            rows_of_line([true, true, false].into_iter(), 3),
            Some(2..=2)
        );
        assert_eq!(rows_of_line(std::iter::empty(), 1), None);
    }

    #[test]
    fn the_paused_label_shows_two_decimals() {
        assert_eq!(paused_label(12.34, 56.78), "Paused at 12.34 s of 56.78 s");
        assert_eq!(paused_label(0.0, 2.0), "Paused at 0.00 s of 2.00 s");
        assert_eq!(paused_label(0.5, 60.0), "Paused at 0.50 s of 60.00 s");
        assert_eq!(
            paused_label(1.005, 1234.5678),
            "Paused at 1.00 s of 1234.57 s"
        );
    }

    #[test]
    fn restart_draws_it_again_from_the_start_without_repeating_the_console_output() {
        let mut h = Harness::new();
        h.run(TWO_SECONDS);
        h.frame(3.0); // finished by itself
        assert!(h.app.playback.is_none());
        assert_eq!(h.app.canvas.drawings.len(), 2);
        assert_eq!(h.console_count("7"), 1);

        let ctx = h.ctx.clone();
        h.app.restart_playback(&ctx);
        assert!(h.app.playback.is_some());
        assert_eq!(
            h.app.canvas.drawings.len(),
            0,
            "starts from the empty drawing"
        );
        h.frame(0.5);
        assert!(h.app.playback.as_ref().unwrap().in_progress.is_some());
        h.frame(3.0);
        assert!(h.app.playback.is_none());
        assert_eq!(h.app.canvas.drawings.len(), 2);
        assert_eq!(h.console_count("7"), 1, "not printed a second time");
        assert!((h.app.canvas.pose.y - 100.0).abs() < 1e-6);
    }

    #[test]
    fn restart_works_in_the_middle_of_an_animation_and_after_a_pause() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.run(TWO_SECONDS);
        h.frame(1.5);
        h.app.restart_playback(&ctx);
        assert_eq!(h.app.canvas.drawings.len(), 0);
        h.frame(1.5); // the first line is done
        h.app.toggle_pause(&ctx);
        assert_eq!(h.app.canvas.drawings.len(), 1);

        h.app.restart_playback(&ctx);
        h.frame(3.0);
        assert_eq!(h.app.canvas.drawings.len(), 2);
        // the turtle of the language is at the end of the program
        assert!((h.app.interp.y - 100.0).abs() < 1e-6);
        assert!((h.app.interp.x - 100.0).abs() < 1e-6);
    }

    #[test]
    fn restart_in_interactive_mode_goes_back_to_the_drawing_before_that_command() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.app.mode = Mode::Interactive;
        h.app.input = "fd 10".into();
        h.app.run_interactive(&ctx);
        h.frame(0.1);
        assert_eq!(h.app.canvas.drawings.len(), 1);
        h.app.input = "speed 100\nfd 100".into();
        h.app.run_interactive(&ctx);
        h.frame(2.0);
        assert_eq!(h.app.canvas.drawings.len(), 2);

        h.app.restart_playback(&ctx);
        assert_eq!(
            h.app.canvas.drawings.len(),
            1,
            "the first command's line stays"
        );
        h.frame(2.0);
        assert_eq!(h.app.canvas.drawings.len(), 2);
    }

    #[test]
    fn a_new_run_forgets_the_old_one_and_reset_clears_everything() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.run(TWO_SECONDS);
        h.frame(3.0);
        assert!(h.app.last_run.is_some());
        h.run("fd 5\n");
        h.frame(0.1);
        h.app.restart_playback(&ctx);
        h.frame(0.1);
        assert_eq!(
            h.app.canvas.drawings.len(),
            1,
            "restart plays the newest run"
        );

        h.app.interactive_reset();
        assert!(h.app.last_run.is_none() && h.app.playback.is_none());
        h.app.restart_playback(&ctx); // nothing to restart: harmless
        assert!(h.app.playback.is_none());
    }

    #[test]
    fn the_animation_buttons_are_drawn_while_playing_and_when_idle() {
        let mut h = Harness::new();
        h.frame(0.1);
        h.run(TWO_SECONDS);
        h.frame(0.5);
        let ctx = h.ctx.clone();
        h.app.toggle_pause(&ctx); // ...and while paused ("Continue", the "Paused at" label)
        h.frame(0.1);
        h.frame(5.0);
        h.app.toggle_pause(&ctx);
        h.frame(5.0);
        h.frame(0.1);
    }
}
