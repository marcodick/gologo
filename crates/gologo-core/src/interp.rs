//! Tree-walking interpreter. Running a program produces a list of [`Op`]s
//! (what to draw / print) instead of drawing directly, so the GUI can animate
//! them and the SVG writer can record them.
//!
//! Coordinates: (0, 0) is the origin, +x is right, +y is up. Heading 0 faces
//! up (north); `rt` increases the heading (clockwise), `lt` decreases it.
//!
//! `speed` (world units per second, must be > 0) controls how fast `fd`, `bk`,
//! `goto` and `line` move, with the pen up or down. `instant` switches back to
//! immediate movement (the default). Turns take no time.

use std::collections::HashMap;
use std::sync::Arc;

use crate::ast::*;
use crate::canvas::{DrawingShape, Rectangle, ShapeKind};
use crate::color::{self, Rgb};
use crate::error::{LogoError, Result};
use crate::fmt::format_number;
use crate::ops::Op;
use crate::sin_cos_degrees;
use crate::timeline::DEFAULT_MAX_SECONDS;

/// The default maximum number of statements per run (catches infinite loops).
pub const MAX_STATEMENTS: u64 = 5_000_000;
pub const MAX_CALL_DEPTH: usize = 1000;
/// A single run may produce at most this many ops (keeps memory bounded).
pub const MAX_OPS: usize = 1_000_000;
/// The longest single `wait`, in seconds.
pub const MAX_WAIT_SECONDS: f64 = 1_000_000.0;

/// The result of running a program: the ops it produced, and the error that
/// stopped it (if any). Ops produced *before* an error are kept, so whatever
/// was drawn successfully can still be shown.
#[derive(Debug)]
pub struct RunResult {
    pub ops: Vec<Op>,
    pub error: Option<LogoError>,
    /// The animation time limit in effect at the end of the run (see `timelimit`).
    pub time_limit: f64,
}

/// A number, boolean, or text value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(f64),
    Bool(bool),
    Text(String),
}

impl Value {
    pub fn is_truthy(self) -> bool {
        match self {
            Value::Num(n) => n != 0.0,
            Value::Bool(b) => b,
            Value::Text(text) => !text.is_empty(),
        }
    }

    pub fn format(self) -> String {
        match self {
            Value::Num(n) => format_number(n),
            Value::Bool(true) => "True".into(),
            Value::Bool(false) => "False".into(),
            Value::Text(text) => text,
        }
    }

    fn expect_num(self, what: &str, line: usize) -> Result<f64> {
        match self {
            Value::Num(n) => Ok(n),
            Value::Bool(b) => Err(LogoError::new(
                format!(
                    "{what} needs a number, not {}",
                    if b { "True" } else { "False" }
                ),
                line,
            )),
            Value::Text(_) => Err(LogoError::new(
                format!("{what} needs a number, got text"),
                line,
            )),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Flow {
    Next,
    Break,
    Continue,
    Return(Option<Value>),
}

/// Generates a fresh per-interpreter seed using OS entropy plus a monotonic counter.
fn default_rng_seed() -> u64 {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    hasher.finish()
}

fn normalize_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

pub struct Interpreter {
    globals: HashMap<String, Value>,
    procs: HashMap<String, Arc<ProcDef>>,
    funcs: HashMap<String, Arc<FuncDef>>,
    /// One local-variable map per active procedure or function call.
    scopes: Vec<HashMap<String, Value>>,
    pub x: f64,
    pub y: f64,
    pub heading: f64,
    pub pen_down: bool,
    pub color: Rgb,
    pub width: f64,
    /// World units per second for `fd`, `bk`, `goto` and `line`; 0 means instant.
    pub speed: f64,
    pub turtle_visible: bool,
    /// The longest an animation may last, in seconds, before it is sped up to fit.
    pub time_limit: f64,
    /// Line of the statement being (or last) executed.
    pub current_line: usize,
    statement_count: u64,
    /// How many statements one run may execute. Defaults to `MAX_STATEMENTS`.
    pub statement_limit: u64,
    /// Run without a statement limit when enabled.
    pub unlimited_statements: bool,
    in_record: bool,
    allow_record: bool,
    rng_state: u64,
}

impl Default for Interpreter {
    fn default() -> Self {
        Interpreter::new()
    }
}

impl Interpreter {
    pub fn new() -> Self {
        Interpreter {
            globals: HashMap::new(),
            procs: HashMap::new(),
            funcs: HashMap::new(),
            scopes: Vec::new(),
            x: 0.0,
            y: 0.0,
            heading: 0.0,
            pen_down: true,
            color: Rgb::BLACK,
            width: 1.0,
            speed: 0.0,
            turtle_visible: true,
            time_limit: DEFAULT_MAX_SECONDS,
            current_line: 0,
            statement_count: 0,
            statement_limit: MAX_STATEMENTS,
            unlimited_statements: false,
            in_record: false,
            allow_record: true,
            rng_state: default_rng_seed(),
        }
    }

    /// Runs a whole program (Script mode): `record` blocks are allowed.
    pub fn run_script(&mut self, program: &Program) -> RunResult {
        self.run(program, true)
    }

    /// Runs statements typed into Interactive mode: state carries over from
    /// earlier runs, and `record` is not available.
    pub fn run_interactive(&mut self, program: &Program) -> RunResult {
        self.run(program, false)
    }

    fn run(&mut self, program: &Program, allow_record: bool) -> RunResult {
        self.allow_record = allow_record;
        self.statement_count = 0;
        self.in_record = false;
        self.scopes.clear();
        let mut ops = Vec::new();
        let error = self.exec_block(&program.statements, &mut ops).err();
        RunResult {
            ops,
            error,
            time_limit: self.time_limit,
        }
    }

    // ---- variables -----------------------------------------------------
    fn get_var(&self, name: &str, line: usize) -> Result<Value> {
        if let Some(v) = self.scopes.last().and_then(|s| s.get(name)) {
            return Ok(v.clone());
        }
        if let Some(v) = self.globals.get(name) {
            return Ok(v.clone());
        }
        let message = match name {
            "true" => "undefined variable 'true' (did you mean 'True'?)".into(),
            "false" => "undefined variable 'false' (did you mean 'False'?)".into(),
            _ => format!("undefined variable '{name}'"),
        };
        Err(LogoError::new(message, line))
    }

    fn has_var(&self, name: &str) -> bool {
        self.scopes
            .last()
            .is_some_and(|scope| scope.contains_key(name))
            || self.globals.contains_key(name)
    }

    fn set_var(&mut self, name: &str, value: Value) {
        match self.scopes.last_mut() {
            Some(scope) => scope.insert(name.to_string(), value),
            None => self.globals.insert(name.to_string(), value),
        };
    }

    // ---- random number generation (SplitMix64) -------------------------
    fn next_u64(&mut self) -> u64 {
        self.rng_state = self.rng_state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform `f64` in `[0.0, 1.0)` with 53 bits of precision.
    fn random_unit(&mut self) -> f64 {
        const SCALE: f64 = 1.0 / ((1u64 << 53) as f64);
        (self.next_u64() >> 11) as f64 * SCALE
    }

    /// Unbiased uniform integer in `0..bound` (`bound >= 1`).
    fn random_below(&mut self, bound: u64) -> u64 {
        if bound <= 1 {
            return 0;
        }
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let r = self.next_u64();
            if r >= threshold {
                return r % bound;
            }
        }
    }

    // ---- statements ----------------------------------------------------
    fn tick(&mut self, line: usize) -> Result<()> {
        if self.unlimited_statements {
            return Ok(());
        }
        if self.statement_count >= self.statement_limit {
            return Err(LogoError::new(
                "statement limit exceeded (possible infinite loop)",
                line,
            ));
        }
        self.statement_count += 1;
        Ok(())
    }

    fn emit(&self, out: &mut Vec<Op>, op: Op, line: usize) -> Result<()> {
        if out.len() >= MAX_OPS {
            return Err(LogoError::new(
                "the drawing has too many steps (possible infinite loop)",
                line,
            ));
        }
        out.push(op);
        Ok(())
    }

    fn exec_block(&mut self, stmts: &[Stmt], out: &mut Vec<Op>) -> Result<Flow> {
        for stmt in stmts {
            let flow = self.exec_stmt(stmt, out)?;
            if !matches!(flow, Flow::Next) {
                return Ok(flow);
            }
        }
        Ok(Flow::Next)
    }

    fn exec_stmt(&mut self, stmt: &Stmt, out: &mut Vec<Op>) -> Result<Flow> {
        self.current_line = stmt.line;
        self.tick(stmt.line)?;
        let line = stmt.line;

        match &stmt.kind {
            StmtKind::PenUp => self.pen_down = false,
            StmtKind::PenDown => self.pen_down = true,
            StmtKind::Home => {
                self.x = 0.0;
                self.y = 0.0;
                self.heading = 0.0;
                self.emit_pose(out, line)?;
            }
            StmtKind::Clear => self.emit(out, Op::Clear, line)?,
            StmtKind::Reset => {
                self.x = 0.0;
                self.y = 0.0;
                self.heading = 0.0;
                self.pen_down = true;
                self.color = Rgb::BLACK;
                self.width = 1.0;
                self.speed = 0.0;
                self.emit(out, Op::Clear, line)?;
                self.emit_pose(out, line)?;
                self.set_turtle_visible(true, out, line)?;
            }
            StmtKind::HideTurtle => self.set_turtle_visible(false, out, line)?,
            StmtKind::ShowTurtle => self.set_turtle_visible(true, out, line)?,
            StmtKind::Instant => self.speed = 0.0,
            StmtKind::Forward(e) => {
                let d = self.eval_num(e, "'fd'", line, out)?;
                self.move_forward(d, out, line)?;
            }
            StmtKind::Backward(e) => {
                let d = self.eval_num(e, "'bk'", line, out)?;
                self.move_forward(-d, out, line)?;
            }
            StmtKind::Left(e) => {
                let a = self.eval_num(e, "'lt'", line, out)?;
                self.heading = (self.heading - a).rem_euclid(360.0);
                self.emit_pose(out, line)?;
            }
            StmtKind::Right(e) => {
                let a = self.eval_num(e, "'rt'", line, out)?;
                self.heading = (self.heading + a).rem_euclid(360.0);
                self.emit_pose(out, line)?;
            }
            StmtKind::SetHeading(e) => {
                let a = self.eval_num(e, "'setheading'", line, out)?;
                self.heading = a.rem_euclid(360.0);
                self.emit_pose(out, line)?;
            }
            StmtKind::SetXY(ex, ey) => {
                let nx = self.eval_num(ex, "'goto'", line, out)?;
                let ny = self.eval_num(ey, "'goto'", line, out)?;
                self.move_to(nx, ny, self.speed, out, line)?;
            }
            StmtKind::Line(ea, eb, ec, ed) => {
                let ax = self.eval_num(ea, "'line'", line, out)?;
                let ay = self.eval_num(eb, "'line'", line, out)?;
                let bx = self.eval_num(ec, "'line'", line, out)?;
                let by = self.eval_num(ed, "'line'", line, out)?;
                self.emit(
                    out,
                    Op::Line {
                        x1: ax,
                        y1: ay,
                        x2: bx,
                        y2: by,
                        color: self.color,
                        width: self.width,
                        speed: self.speed,
                        heading: self.heading,
                    },
                    line,
                )?;
                self.x = bx;
                self.y = by;
                self.pen_down = true;
            }
            StmtKind::Width(e) => {
                let w = self.eval_num(e, "'pensize'", line, out)?;
                if w <= 0.0 {
                    return Err(LogoError::new("pensize must be a positive number", line));
                }
                self.width = w;
            }
            StmtKind::Wait(e) => {
                let seconds = self.eval_num(e, "'wait'", line, out)?;
                if !(0.0..=MAX_WAIT_SECONDS).contains(&seconds) {
                    return Err(LogoError::new(
                        format!(
                            "wait needs a number of seconds from 0 to {} (like 0.5)",
                            format_number(MAX_WAIT_SECONDS)
                        ),
                        line,
                    ));
                }
                if seconds > 0.0 {
                    self.emit(out, Op::Wait(seconds), line)?;
                }
            }
            StmtKind::Speed(e) => {
                let s = self.eval_num(e, "'speed'", line, out)?;
                if s <= 0.0 {
                    return Err(LogoError::new(
                        "speed must be a positive number (use 'instant' for no animation)",
                        line,
                    ));
                }
                self.speed = s;
            }
            StmtKind::Color(expr) => {
                let value = match self.eval(expr, out) {
                    Ok(v) => v,
                    Err(err) => {
                        if let Expr::Var { name, .. } = expr
                            && color::from_name(name).is_some()
                            && !self.has_var(name)
                        {
                            return Err(LogoError::new(
                                format!(
                                    "undefined variable '{name}' (for the color {name}, put it in quotes: color \"{name}\")"
                                ),
                                line,
                            ));
                        }
                        return Err(err);
                    }
                };
                let Value::Text(name) = value else {
                    return Err(LogoError::new(
                        "color needs a color name as text, e.g. color \"red\" \
                         (for red, green and blue numbers, use rgb(100, 234, 17))",
                        line,
                    ));
                };
                self.color = color::from_name(&name).ok_or_else(|| {
                    LogoError::new(
                        format!(
                            "unknown color \"{name}\" - use a name like \"red\", \
                             or rgb(100, 234, 17) for red, green and blue numbers"
                        ),
                        line,
                    )
                })?;
            }
            StmtKind::Rgb(r, g, b) => {
                let r = self.eval_num(r, "'rgb'", line, out)?;
                let g = self.eval_num(g, "'rgb'", line, out)?;
                let b = self.eval_num(b, "'rgb'", line, out)?;
                self.color = color::from_channels(r, g, b).map_err(|m| LogoError::new(m, line))?;
            }
            StmtKind::TimeLimit(e) => {
                let seconds = self.eval_num(e, "'timelimit'", line, out)?;
                if seconds <= 0.0 {
                    return Err(LogoError::new(
                        "timelimit must be a positive number of seconds (like 120)",
                        line,
                    ));
                }
                self.time_limit = seconds;
            }
            StmtKind::Print { args, spaced } => {
                let separator = if *spaced { " " } else { "" };
                let text = self.join_values(args, separator, out)?;
                self.emit(out, Op::Print(text), line)?;
            }
            StmtKind::Assign { name, expr } => {
                let v = self.eval(expr, out)?;
                self.set_var(name, v);
            }
            StmtKind::ProcDef(def) => {
                self.funcs.remove(&def.name);
                self.procs.insert(def.name.clone(), Arc::clone(def));
            }
            StmtKind::FuncDef(def) => {
                self.procs.remove(&def.name);
                self.funcs.insert(def.name.clone(), Arc::clone(def));
            }
            StmtKind::Return(expr) => {
                let value = match expr {
                    Some(e) => Some(self.eval(e, out)?),
                    None => None,
                };
                return Ok(Flow::Return(value));
            }
            StmtKind::Break => return Ok(Flow::Break),
            StmtKind::Continue => return Ok(Flow::Continue),
            StmtKind::Call { name, args } => self.exec_call(name, args, out, line)?,
            StmtKind::Shape {
                name,
                args,
                rotation,
            } => {
                self.draw_shape(name, args, rotation.as_ref(), out, line)?;
            }
            StmtKind::Repeat { count, body } => {
                let n = self
                    .eval_num(count, "'repeat'", line, out)?
                    .round_ties_even();
                let n = if n > 0.0 { n as u64 } else { 0 };
                for _ in 0..n {
                    match self.exec_block(body, out)? {
                        Flow::Next | Flow::Continue => {}
                        Flow::Break => break,
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                }
            }
            StmtKind::For {
                variable,
                start,
                end,
                step,
                body,
            } => {
                let start = self.eval_num(start, "'for' start", line, out)?;
                let end = self.eval_num(end, "'for' end", line, out)?;
                let step = match step {
                    Some(expr) => self.eval_num(expr, "'for' step", line, out)?,
                    None => 1.0,
                };
                if step == 0.0 {
                    return Err(LogoError::new("'for' step cannot be zero", line));
                }

                let in_range = |value| {
                    if step > 0.0 {
                        value <= end
                    } else {
                        value >= end
                    }
                };
                let rounding = (start.abs().max(end.abs()) * f64::EPSILON).min(step.abs() / 4.0);
                let mut value = start;
                let mut iteration = 0u64;
                while in_range(value) {
                    self.tick(line)?;
                    self.set_var(variable, Value::Num(value));
                    match self.exec_block(body, out)? {
                        Flow::Next | Flow::Continue => {}
                        Flow::Break => break,
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                    if value == end {
                        break;
                    }

                    // Work from the start each time so fractional steps do not accumulate error.
                    iteration += 1;
                    let next = step.mul_add(iteration as f64, start);
                    if next == value {
                        return Err(LogoError::new(
                            "'for' step is too small to advance the loop",
                            line,
                        ));
                    }
                    // Include the endpoint when rounding places the next value just beyond it.
                    value = if !in_range(next) && (next - end).abs() <= rounding {
                        end
                    } else {
                        next
                    };
                }
            }
            StmtKind::If {
                branches,
                else_body,
            } => {
                for (cond, body) in branches {
                    if self.eval(cond, out)?.is_truthy() {
                        return self.exec_block(body, out);
                    }
                }
                return self.exec_block(else_body, out);
            }
            StmtKind::While { cond, body } => {
                while self.eval(cond, out)?.is_truthy() {
                    match self.exec_block(body, out)? {
                        Flow::Next | Flow::Continue => {}
                        Flow::Break => break,
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                    self.tick(line)?;
                }
            }
            StmtKind::Record { filename, body } => {
                return self.exec_record(filename, body, out, line);
            }
        }
        Ok(Flow::Next)
    }

    fn exec_record(
        &mut self,
        filename: &Expr,
        body: &[Stmt],
        out: &mut Vec<Op>,
        line: usize,
    ) -> Result<Flow> {
        if !self.allow_record {
            return Err(LogoError::new(
                "'record' only works in Script mode (switch to the Script tab)",
                line,
            ));
        }
        if self.in_record {
            return Err(LogoError::new(
                "nested 'record' blocks are not supported",
                line,
            ));
        }
        let Value::Text(filename) = self.eval(filename, out)? else {
            return Err(LogoError::new("'record' needs a file name as text", line));
        };
        let filename = normalize_svg_filename(&filename).ok_or_else(|| {
            LogoError::new(
                "'record' saves an SVG animation, so the file name must end in .svg \
                 (video output is not supported), e.g. record \"drawing.svg\":",
                line,
            )
        })?;
        self.emit(out, Op::RecordStart { filename, line }, line)?;
        self.in_record = true;
        let result = self.exec_block(body, out);
        self.in_record = false;
        let flow = result?;
        self.emit(out, Op::RecordEnd, line)?;
        Ok(flow)
    }

    fn exec_call(
        &mut self,
        name: &str,
        args: &[Expr],
        out: &mut Vec<Op>,
        line: usize,
    ) -> Result<()> {
        let proc = match self.procs.get(name) {
            Some(p) => Arc::clone(p),
            None => {
                let message = if self.funcs.contains_key(name) {
                    format!(
                        "'{name}' is a function ('func') that returns a value - use it in an \
                         expression, e.g. x = {name}(...)"
                    )
                } else {
                    match crate::parser::renamed_command(name) {
                        Some(new_name) => {
                            format!("'{name}' is not a command here - use '{new_name}' instead")
                        }
                        None => format!("unknown procedure '{name}'"),
                    }
                };
                return Err(LogoError::new(message, line));
            }
        };
        if proc.params.len() != args.len() {
            return Err(LogoError::new(
                format!(
                    "procedure '{}' expects {} argument(s), got {}",
                    name,
                    proc.params.len(),
                    args.len()
                ),
                line,
            ));
        }
        if self.scopes.len() >= MAX_CALL_DEPTH {
            return Err(LogoError::new(
                format!(
                    "maximum call depth exceeded calling '{name}' (possible infinite recursion)"
                ),
                line,
            ));
        }
        let mut local = HashMap::with_capacity(args.len());
        for (param, arg) in proc.params.iter().zip(args) {
            local.insert(param.clone(), self.eval(arg, out)?);
        }
        self.scopes.push(local);
        let saved_line = self.current_line;
        let result = self.exec_block(&proc.body, out);
        self.scopes.pop();
        result?;
        self.current_line = saved_line;
        Ok(())
    }

    fn eval_user_call(
        &mut self,
        name: &str,
        args: &[Expr],
        out: &mut Vec<Op>,
        line: usize,
    ) -> Result<Value> {
        let func = match self.funcs.get(name) {
            Some(f) => Arc::clone(f),
            None => {
                let message = if self.procs.contains_key(name) {
                    format!(
                        "'{name}' is a procedure ('proc') and does not return a value \
                         (define it with 'func' to return a value)"
                    )
                } else {
                    format!("unknown function '{name}'")
                };
                return Err(LogoError::new(message, line));
            }
        };
        if func.params.len() != args.len() {
            return Err(LogoError::new(
                format!(
                    "function '{}' expects {} argument(s), got {}",
                    name,
                    func.params.len(),
                    args.len()
                ),
                line,
            ));
        }
        if self.scopes.len() >= MAX_CALL_DEPTH {
            return Err(LogoError::new(
                format!(
                    "maximum call depth exceeded calling '{name}' (possible infinite recursion)"
                ),
                line,
            ));
        }
        let mut local = HashMap::with_capacity(args.len());
        for (param, arg) in func.params.iter().zip(args) {
            local.insert(param.clone(), self.eval(arg, out)?);
        }
        self.scopes.push(local);
        let saved_line = self.current_line;
        let result = self.exec_block(&func.body, out);
        self.scopes.pop();
        let flow = result?;
        self.current_line = saved_line;
        match flow {
            Flow::Return(Some(value)) => Ok(value),
            Flow::Return(None) | Flow::Next | Flow::Break | Flow::Continue => Err(LogoError::new(
                format!("function '{name}' finished without returning a value"),
                line,
            )),
        }
    }

    fn draw_shape(
        &mut self,
        name: &str,
        args: &[Expr],
        rotation: Option<&Expr>,
        out: &mut Vec<Op>,
        line: usize,
    ) -> Result<()> {
        let count = if name.ends_with("rectangle") { 4 } else { 3 };
        if args.len() != count {
            return Err(LogoError::new(
                format!("'{name}' expects {count} arguments, got {}", args.len()),
                line,
            ));
        }
        let shape_name = format!("'{name}'");
        let x = self.eval_num(&args[0], &shape_name, line, out)?;
        let y = self.eval_num(&args[1], &shape_name, line, out)?;
        let size = self.eval_num(&args[2], &shape_name, line, out)?;
        let height = if count == 4 {
            self.eval_num(&args[3], &shape_name, line, out)?
        } else {
            size
        };
        if size <= 0.0 || height <= 0.0 {
            return Err(LogoError::new(
                format!("'{name}' needs positive dimensions"),
                line,
            ));
        }
        let kind = match name {
            name if is_rectangle_command(name) => {
                let rotation = match rotation {
                    Some(expr) => self.eval_num(expr, &shape_name, line, out)? % 360.0,
                    None => 0.0,
                };
                ShapeKind::Rectangle(Rectangle {
                    width: size,
                    height,
                    rotation,
                    filled: name.starts_with("filled"),
                })
            }
            "circle" => ShapeKind::Circle { radius: size },
            "filledcircle" => ShapeKind::Point { size: size * 2.0 },
            "point" => ShapeKind::Point { size },
            _ => unreachable!("draw_shape is only called for shape commands"),
        };
        let shape = DrawingShape {
            x,
            y,
            color: self.color,
            pen_width: self.width,
            kind,
        };
        let (left, bottom, right, top) = shape.bounds();
        if !(right - left).is_finite() || !(top - bottom).is_finite() {
            return Err(LogoError::new(format!("'{name}' extends too far"), line));
        }
        self.emit(out, Op::DrawShape(shape), line)
    }

    // ---- turtle movement ----------------------------------------------
    /// Records the turtle's new position/heading. A pose that directly follows
    /// another pose replaces it (they are instantaneous states), which keeps
    /// long runs of turns from piling up ops.
    fn emit_pose(&self, out: &mut Vec<Op>, line: usize) -> Result<()> {
        let pose = Op::Pose {
            x: self.x,
            y: self.y,
            heading: self.heading,
        };
        match out.last_mut() {
            Some(last @ Op::Pose { .. }) => {
                *last = pose;
                Ok(())
            }
            _ => self.emit(out, pose, line),
        }
    }

    /// `ht` / `st`: an op is only produced when the visibility actually changes.
    fn set_turtle_visible(&mut self, visible: bool, out: &mut Vec<Op>, line: usize) -> Result<()> {
        if self.turtle_visible != visible {
            self.turtle_visible = visible;
            self.emit(out, Op::TurtleVisible(visible), line)?;
        }
        Ok(())
    }

    fn move_forward(&mut self, distance: f64, out: &mut Vec<Op>, line: usize) -> Result<()> {
        let (sin, cos) = sin_cos_degrees(self.heading);
        let nx = self.x + distance * sin;
        let ny = self.y + distance * cos;
        self.move_to(nx, ny, self.speed, out, line)
    }

    fn move_to(
        &mut self,
        nx: f64,
        ny: f64,
        speed: f64,
        out: &mut Vec<Op>,
        line: usize,
    ) -> Result<()> {
        if !nx.is_finite() || !ny.is_finite() {
            return Err(LogoError::new(
                "the turtle moved too far (the number is too large)",
                line,
            ));
        }
        if self.pen_down {
            self.emit(
                out,
                Op::Line {
                    x1: self.x,
                    y1: self.y,
                    x2: nx,
                    y2: ny,
                    color: self.color,
                    width: self.width,
                    speed,
                    heading: self.heading,
                },
                line,
            )?;
        } else if speed > 0.0 && (self.x, self.y) != (nx, ny) {
            self.emit(
                out,
                Op::Move {
                    x1: self.x,
                    y1: self.y,
                    x2: nx,
                    y2: ny,
                    speed,
                    heading: self.heading,
                },
                line,
            )?;
        } else {
            self.x = nx;
            self.y = ny;
            return self.emit_pose(out, line);
        }
        self.x = nx;
        self.y = ny;
        Ok(())
    }

    // ---- expressions ---------------------------------------------------
    fn eval_num(&mut self, expr: &Expr, what: &str, line: usize, out: &mut Vec<Op>) -> Result<f64> {
        self.eval(expr, out)?.expect_num(what, line)
    }

    fn join_values(&mut self, args: &[Expr], separator: &str, out: &mut Vec<Op>) -> Result<String> {
        let mut text = String::new();
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                text.push_str(separator);
            }
            text.push_str(&self.eval(arg, out)?.format());
        }
        Ok(text)
    }

    pub(crate) fn eval(&mut self, expr: &Expr, out: &mut Vec<Op>) -> Result<Value> {
        match expr {
            Expr::Num(n) => Ok(Value::Num(*n)),
            Expr::Bool(b) => Ok(Value::Bool(*b)),
            Expr::Text(text) => Ok(Value::Text(text.clone())),
            Expr::Var { name, line } => self.get_var(name, *line),
            Expr::Unary { neg, operand, line } => {
                let op_name = if *neg { "'-'" } else { "'+'" };
                let v = self.eval_num(operand, op_name, *line, out)?;
                Ok(Value::Num(if *neg { -v } else { v }))
            }
            Expr::Binary {
                op,
                left,
                right,
                line,
            } => {
                let op_name = match op {
                    BinOp::Add => "'+'",
                    BinOp::Sub => "'-'",
                    BinOp::Mul => "'*'",
                    BinOp::Div => "'/'",
                    BinOp::Pow => "'^'",
                };
                let a = self.eval_num(left, op_name, *line, out)?;
                let b = self.eval_num(right, op_name, *line, out)?;
                let result = match op {
                    BinOp::Add => a + b,
                    BinOp::Sub => a - b,
                    BinOp::Mul => a * b,
                    BinOp::Div => {
                        if b == 0.0 {
                            return Err(LogoError::new("division by zero", *line));
                        }
                        a / b
                    }
                    BinOp::Pow => {
                        let p = a.powf(b);
                        if !p.is_finite() {
                            return Err(LogoError::new(
                                format!(
                                    "invalid power expression: {} ^ {} has no usable value",
                                    format_number(a),
                                    format_number(b)
                                ),
                                *line,
                            ));
                        }
                        p
                    }
                };
                if !result.is_finite() {
                    return Err(LogoError::new("the number is too large", *line));
                }
                Ok(Value::Num(result))
            }
            Expr::Or(l, r) => {
                let left = self.eval(l, out)?.is_truthy();
                Ok(Value::Bool(left || self.eval(r, out)?.is_truthy()))
            }
            Expr::And(l, r) => {
                let left = self.eval(l, out)?.is_truthy();
                Ok(Value::Bool(left && self.eval(r, out)?.is_truthy()))
            }
            Expr::Not(inner) => Ok(Value::Bool(!self.eval(inner, out)?.is_truthy())),
            Expr::Compare {
                op,
                left,
                right,
                line,
            } => {
                let a = self.eval(left, out)?;
                let b = self.eval(right, out)?;
                let result = match op {
                    CmpOp::Eq => a == b,
                    CmpOp::Ne => a != b,
                    CmpOp::Lt | CmpOp::Gt | CmpOp::Le | CmpOp::Ge => {
                        let op_name = match op {
                            CmpOp::Lt => "'<'",
                            CmpOp::Gt => "'>'",
                            CmpOp::Le => "'<='",
                            CmpOp::Ge => "'>='",
                            _ => unreachable!(),
                        };
                        let x = a.expect_num(op_name, *line)?;
                        let y = b.expect_num(op_name, *line)?;
                        match op {
                            CmpOp::Lt => x < y,
                            CmpOp::Gt => x > y,
                            CmpOp::Le => x <= y,
                            CmpOp::Ge => x >= y,
                            _ => unreachable!(),
                        }
                    }
                };
                Ok(Value::Bool(result))
            }
            Expr::Call { func, args, line } => {
                self.eval_call(*func, args, out, *line).map(Value::Num)
            }
            Expr::StrCall(args) => self.join_values(args, "", out).map(Value::Text),
            Expr::UserCall { name, args, line } => self.eval_user_call(name, args, out, *line),
        }
    }

    fn eval_call(
        &mut self,
        func: Func,
        args: &[Expr],
        out: &mut Vec<Op>,
        line: usize,
    ) -> Result<f64> {
        let arity = func.arity();
        if !arity.matches(args.len()) {
            return Err(LogoError::new(
                format!(
                    "'{}' takes {}, got {}",
                    func.name(),
                    arity.describe(),
                    args.len()
                ),
                line,
            ));
        }
        let fn_name = format!("'{}'", func.name());
        let mut vals = Vec::with_capacity(args.len());
        for arg in args {
            vals.push(self.eval_num(arg, &fn_name, line, out)?);
        }
        let out_of_range = |x: f64, hint: &str| {
            LogoError::new(
                format!(
                    "'{}({})' is out of range ({})",
                    func.name(),
                    format_number(x),
                    hint
                ),
                line,
            )
        };
        Ok(match func {
            Func::Sin => sin_cos_degrees(vals[0]).0,
            Func::Cos => sin_cos_degrees(vals[0]).1,
            Func::Tan => {
                let x = vals[0];
                let r = x.rem_euclid(180.0);
                if r == 90.0 {
                    return Err(out_of_range(
                        x,
                        "tan is not defined at 90, 270, ... degrees",
                    ));
                }
                if r == 0.0 { 0.0 } else { x.to_radians().tan() }
            }
            Func::Asin | Func::Acos => {
                let x = vals[0];
                if !(-1.0..=1.0).contains(&x) {
                    return Err(out_of_range(
                        x,
                        "asin/acos need an argument between -1 and 1",
                    ));
                }
                if func == Func::Asin {
                    x.asin().to_degrees()
                } else {
                    x.acos().to_degrees()
                }
            }
            Func::Atan => vals[0].atan().to_degrees(),
            Func::Sqrt => {
                let x = vals[0];
                if x < 0.0 {
                    return Err(out_of_range(x, "sqrt needs a number that is 0 or more"));
                }
                x.sqrt()
            }
            Func::Abs => vals[0].abs(),
            Func::Floor => normalize_zero(vals[0].floor()),
            Func::Ceil => normalize_zero(vals[0].ceil()),
            Func::Round => normalize_zero(vals[0].round_ties_even()),
            Func::Log => {
                let x = vals[0];
                if x <= 0.0 {
                    return Err(out_of_range(x, "log needs a positive number"));
                }
                let result = if vals.len() == 1 {
                    x.ln()
                } else {
                    let base = vals[1];
                    if base <= 0.0 || base == 1.0 {
                        return Err(LogoError::new(
                            format!(
                                "'log({}, {})' is out of range (log base must be positive and not 1)",
                                format_number(x),
                                format_number(base)
                            ),
                            line,
                        ));
                    }
                    let r = if base == 10.0 {
                        x.log10()
                    } else if base == 2.0 {
                        x.log2()
                    } else {
                        x.ln() / base.ln()
                    };
                    if !r.is_finite() {
                        return Err(LogoError::new(
                            format!(
                                "'log({}, {})' is out of range (the result is too large)",
                                format_number(x),
                                format_number(base)
                            ),
                            line,
                        ));
                    }
                    r
                };
                normalize_zero(result)
            }
            Func::Exp => {
                let x = vals[0];
                let r = x.exp();
                if !r.is_finite() {
                    return Err(out_of_range(x, "the result is too large"));
                }
                r
            }
            Func::Pow => {
                let x = vals[0];
                let b = vals[1];
                let p = x.powf(b);
                if !p.is_finite() {
                    return Err(LogoError::new(
                        format!(
                            "invalid power expression: pow({}, {}) has no usable value",
                            format_number(x),
                            format_number(b)
                        ),
                        line,
                    ));
                }
                p
            }
            Func::Mod => {
                let x = vals[0];
                let k = vals[1];
                if x.fract() != 0.0 || k.fract() != 0.0 {
                    return Err(LogoError::new("mod needs two integers", line));
                }
                if k <= 0.0 {
                    return Err(LogoError::new("mod needs a positive divisor", line));
                }
                let remainder = x % k;
                if remainder < 0.0 {
                    let wrapped = k + remainder;
                    // For a large divisor, rounding can lose part or all of the remainder.
                    if wrapped - k != remainder {
                        return Err(LogoError::new(
                            "the mod result cannot be represented exactly",
                            line,
                        ));
                    }
                    wrapped
                } else {
                    remainder.abs()
                }
            }
            Func::Min => normalize_zero(vals.into_iter().reduce(f64::min).unwrap()),
            Func::Max => normalize_zero(vals.into_iter().reduce(f64::max).unwrap()),
            Func::Random => self.random_unit(),
            Func::RandInt => {
                const MAX_EXACT_INT: f64 = 9_007_199_254_740_992.0; // 2^53
                let a = vals[0];
                let b = vals[1];
                if a.fract() != 0.0 || b.fract() != 0.0 {
                    return Err(LogoError::new("randint needs two integers", line));
                }
                if a.abs() > MAX_EXACT_INT || b.abs() > MAX_EXACT_INT {
                    return Err(LogoError::new("randint bounds are too large", line));
                }
                if a > b {
                    return Err(LogoError::new("randint(a, b) needs a <= b", line));
                }
                let lo = a as i64;
                let hi = b as i64;
                let count = (hi as i128 - lo as i128) as u64 + 1;
                let offset = self.random_below(count);
                (lo as i128 + offset as i128) as i64 as f64
            }
            Func::XCoor => self.x,
            Func::YCoor => self.y,
            Func::Heading => self.heading,
        })
    }
}

/// `"name"` -> `"name.svg"`; `"name.svg"` stays; any other extension -> `None`.
fn normalize_svg_filename(filename: &str) -> Option<String> {
    let name = filename.trim();
    let file_part = name.rsplit(['/', '\\']).next().unwrap_or(name);
    if file_part.is_empty() {
        return None; // empty, or a folder name like "out/"
    }
    if name.to_ascii_lowercase().ends_with(".svg") && file_part.len() > 4 {
        Some(name.to_string())
    } else if !file_part.contains('.') {
        Some(format!("{name}.svg"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    fn run(src: &str) -> RunResult {
        let program = parse(src).unwrap();
        crate::with_big_stack(|| Interpreter::new().run_script(&program))
    }

    fn lines(r: &RunResult) -> Vec<(f64, f64, f64, f64)> {
        r.ops
            .iter()
            .filter_map(|op| match op {
                Op::Line { x1, y1, x2, y2, .. } => Some((*x1, *y1, *x2, *y2)),
                _ => None,
            })
            .collect()
    }

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn prints(r: &RunResult) -> Vec<String> {
        r.ops
            .iter()
            .filter_map(|op| {
                if let Op::Print(s) = op {
                    Some(s.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn print_commands_join_strings_and_expression_results() {
        let r = run(concat!(
            "print(\"I am \",20+5,\" years old.\")\n",
            "printsep(3,4,5+2)\n",
            "printsep(\"#\", \"\", pow(2, 3))\n",
            "print(pow(2, 3), \"!\")\n",
            "print(\"hi\")\n",
            "print \"hi\"\n",
            "print (2 + pow(2, 3)) * 4\n",
            "print()\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(
            prints(&r),
            [
                "I am 25 years old.",
                "3 4 7",
                "#  8",
                "8!",
                "hi",
                "hi",
                "40",
                ""
            ]
        );
        for source in ["print(,2)", "print(1,)", "printsep(1 2)"] {
            assert!(parse(source).is_err(), "{source}");
        }
    }

    #[test]
    fn str_joins_values_and_returns_text() {
        let r = run(concat!(
            "N = 100\nk = 3\n",
            "filename = str(\"figure_\", N, \"_\", k, \".svg\")\n",
            "print filename\n",
            "print filename == \"figure_100_3.svg\"\n",
            "func label(n):\n  return str(\"Étape #\", n)\n",
            "print str(label(k + 1), \"/\", True, \"/\", -2.5)\n",
            "print str()\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(
            prints(&r),
            ["figure_100_3.svg", "True", "Étape #4/True/-2.5", ""]
        );
    }

    #[test]
    fn a_shape_call_reports_invalid_dimensions_or_arity() {
        for (source, message) in [
            ("square(0, 0)", "expects 3 arguments"),
            ("rectangle(0, 0, 1)", "expects 4 arguments"),
            ("filledcircle(0, 0)", "expects 3 arguments"),
        ] {
            let error = parse(source).unwrap_err();
            assert_eq!(error.line, 1, "{source}");
            assert!(error.message.contains(message), "{source}: {error}");
        }
        for (source, message) in [
            ("rectangle(0, 0, 1, 0)", "positive dimensions"),
            ("circle(0, 0, -1)", "positive dimensions"),
            ("filledcircle(0, 0, 0)", "positive dimensions"),
            ("point(0, 0, 0)", "positive dimensions"),
            ("circle(0, 0, 10^308)", "extends too far"),
            ("filledcircle(0, 0, 10^308)", "extends too far"),
        ] {
            let r = run(source);
            assert!(r.ops.is_empty(), "{source}");
            let error = r.error.unwrap();
            assert_eq!(error.line, 1, "{source}");
            assert!(error.message.contains(message), "{source}: {error}");
        }
    }

    #[test]
    fn rectangles_accept_clockwise_rotation() {
        let r = run(concat!(
            "angle = 15\n",
            "square(4, -3, 10, rotate=angle * 2)\n",
            "filledsquare(0, 0, 10, rotate=-30)\n",
            "rectangle(10, -5, 6, 4, rotate=450)\n",
            "filledrectangle(0, 0, 6, 4, rotate=-90)\n",
            "filledsquare(0, 0, 10)\n",
            "filledrectangle(0, 0, 6, 4)\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        let rectangles: Vec<_> = r
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::DrawShape(shape) => Some(shape),
                _ => None,
            })
            .collect();
        assert_eq!(rectangles.len(), 6);
        for (shape, (angle, filled)) in rectangles.iter().zip([
            (30.0, false),
            (-30.0, true),
            (90.0, false),
            (-90.0, true),
            (0.0, true),
            (0.0, true),
        ]) {
            let ShapeKind::Rectangle(rect) = shape.kind else {
                panic!("expected rectangle")
            };
            assert_eq!((rect.rotation, rect.filled), (angle, filled));
        }

        let square = rectangles[0];
        let ShapeKind::Rectangle(rect) = square.kind else {
            unreachable!()
        };
        let (x, y) = rect.corner_offsets()[1]; // Top-right corner moves down and right.
        let half_extent = 5.0 * (3.0_f64.sqrt() + 1.0) / 2.0;
        assert!(approx(x, half_extent));
        assert!(approx(y, 5.0 * (3.0_f64.sqrt() - 1.0) / 2.0));
        let (left, bottom, right, top) = square.bounds();
        assert!(approx(left, 4.0 - half_extent) && approx(right, 4.0 + half_extent));
        assert!(approx(bottom, -3.0 - half_extent) && approx(top, -3.0 + half_extent));
        assert_eq!(rectangles[2].bounds(), (8.0, -8.0, 12.0, -2.0));
    }

    #[test]
    fn square() {
        let r = run("repeat 4:\n  fd 100\n  rt 90\n");
        assert!(r.error.is_none());
        let l = lines(&r);
        assert_eq!(l.len(), 4);
        assert!(approx(l[0].3, 100.0));
        assert!(approx(l[1].2, 100.0) && approx(l[1].3, 100.0));
        assert!(approx(l[3].2, 0.0) && approx(l[3].3, 0.0));
    }

    #[test]
    fn instant_pen_up_movement_only_changes_the_pose() {
        let r = run("pu\nfd 50\npd\nfd 10");
        assert_eq!(lines(&r).len(), 1);
        assert!(
            r.ops
                .iter()
                .any(|op| matches!(op, Op::Pose { y, .. } if approx(*y, 50.0)))
        );
        assert!(approx(lines(&r)[0].1, 50.0));
    }

    #[test]
    fn heading_wraps_like_python_modulo() {
        let program = parse("lt 90\nrt 450\nlt 10").unwrap();
        let mut i = Interpreter::new();
        i.run_script(&program);
        // 0 -90 -> 270; +450 -> 720 -> 0; -10 -> 350
        assert!(approx(i.heading, 350.0), "{}", i.heading);
    }

    #[test]
    fn repeat_rounds_half_to_even() {
        // Python: round(2.5) == 2, round(3.5) == 4, round(0.5) == 0
        for (count, expect) in [("2.5", 2), ("3.5", 4), ("0.5", 0), ("-3", 0), ("2.4", 2)] {
            let r = run(&format!("repeat {count}:\n  fd 1\n"));
            assert_eq!(lines(&r).len(), expect, "repeat {count}");
        }
    }

    #[test]
    fn variables_procs_scopes_and_recursion() {
        let src = "n = 3\nproc f(a):\n  n = a + 1\n  print n\nf(10)\nprint n\n";
        let r = run(src);
        assert_eq!(prints(&r), vec!["11", "3"]); // assignment inside a proc is local
        let r = run("proc down(k):\n  print k\n  if k > 0:\n    down(k - 1)\ndown(2)\n");
        assert_eq!(prints(&r), vec!["2", "1", "0"]);
    }

    #[test]
    fn procs_can_read_globals() {
        let r = run("g = 5\nproc show():\n  print g\nshow()\n");
        assert_eq!(prints(&r), vec!["5"]);
    }

    #[test]
    fn if_elif_else_and_logic() {
        let r = run(
            "x = 5\nif x < 3:\n  print 1\nelif x < 10 and not x == 7:\n  print 2\nelse:\n  print 3\n",
        );
        assert_eq!(prints(&r), vec!["2"]);
    }

    #[test]
    fn while_loop() {
        let r = run("i = 0\nwhile i < 3:\n  print i\n  i = i + 1\n");
        assert_eq!(prints(&r), vec!["0", "1", "2"]);
    }

    #[test]
    fn for_counts_up_down_and_by_fractional_steps() {
        let cases: [(&str, &[&str]); 8] = [
            ("from 1 to 3", &["1", "2", "3"]),
            ("from 5 to 1 step -2", &["5", "3", "1"]),
            ("from 0 to 0.3 step 0.1", &["0", "0.1", "0.2", "0.3"]),
            ("from 0.3 to 0 step -0.1", &["0.3", "0.2", "0.1", "0"]),
            ("from 1 to 6 step 2", &["1", "3", "5"]),
            ("from 2 to 2 step -1", &["2"]),
            ("from 3 to 1", &[]),
            ("from 1 to 3 step -1", &[]),
        ];
        for (header, expected) in cases {
            let r = run(&format!("for i {header}:\n  print i\n"));
            assert!(r.error.is_none(), "{header}: {:?}", r.error);
            assert_eq!(prints(&r), expected, "{header}");
        }
    }

    #[test]
    fn for_keeps_its_range_when_variables_change_inside_the_body() {
        let r = run("end = 3\nfor i from 1 to end:\n  print i\n  end = 1\n  i = 99\n");
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(prints(&r), ["1", "2", "3"]);
    }

    #[test]
    fn for_evaluates_its_bounds_once_and_allows_return_from_nested_loops() {
        let r = run(concat!(
            "func bound(n):\n  print n\n  return n\n",
            "func first_even(start_at):\n",
            "  for row from 1 to 2:\n",
            "    for i from bound(start_at) to bound(9) step bound(1):\n",
            "      if mod(i, 2) == 0:\n        return i\n",
            "  return -1\ni = 100\nprint first_even(3)\nprint i\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(prints(&r), ["3", "9", "1", "4", "100"]);
    }

    #[test]
    fn for_reports_invalid_numbers_and_respects_the_statement_limit() {
        for (header, message) in [
            ("from False to 3", "'for' start needs a number"),
            ("from 1 to \"end\"", "'for' end needs a number"),
            ("from 1 to 3 step True", "'for' step needs a number"),
            ("from 1 to 3 step 0", "step cannot be zero"),
            ("from 2^53 to 2^53 + 2", "step is too small"),
        ] {
            let error = run(&format!("for i {header}:\n  print i\n")).error.unwrap();
            assert_eq!(error.line, 1);
            assert!(error.message.contains(message), "{header}: {error}");
        }
        let r = run_with_limit("for i from 1 to 20:\n  print i\n", 3);
        assert_eq!(prints(&r), ["1"]);
        assert!(r.error.unwrap().message.contains("statement limit"));
    }

    #[test]
    fn math_and_printing() {
        let r = run(
            "print acos(3/4)\nprint 2 ^ 10\nprint sqrt(2)\nprint 10 / 4\nprint atan(1)\nprint abs(-3)\n",
        );
        assert_eq!(
            prints(&r),
            vec!["41.4096", "1024", "1.41421", "2.5", "45", "3"]
        );
    }

    #[test]
    fn pow_is_the_same_as_the_power_operator() {
        let r = run(
            "print pow(2, 10)\nprint pow(2, 0.5)\nprint pow(10, 0 - 2)\nprint pow(0, 0)\nprint pow(0 - 2, 3)\n",
        );
        assert_eq!(prints(&r), vec!["1024", "1.41421", "0.01", "1", "-8"]);
        // pow(a, b) and a ^ b always agree
        for (a, b) in [
            ("2", "3"),
            ("9", "0.5"),
            ("5", "0 - 1"),
            ("1.5", "2.5"),
            ("0 - 3", "3"),
        ] {
            let r = run(&format!(
                "if pow({a}, {b}) == ({a}) ^ ({b}):\n  print \"same\"\n"
            ));
            assert_eq!(prints(&r), vec!["same"], "pow({a}, {b})");
        }
    }

    #[test]
    fn mod_returns_the_nonnegative_integer_remainder() {
        let r = run(concat!(
            "k = 5\n",
            "print mod(12 + 5, k)\n",
            "print mod(-3, k)\n",
            "print mod(-10, k)\n",
            "print mod(0, k)\n",
            "print mod(2 ^ 70, 3)\n",
            "if mod(-1, 2 ^ 53) == 2 ^ 53 - 1:\n",
            "  print \"exact\"\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(prints(&r), ["2", "2", "0", "0", "1", "exact"]);
    }

    #[test]
    fn mod_rejects_invalid_arguments_and_inexact_results() {
        for (source, message) in [
            ("mod(7, 0)", "positive divisor"),
            ("mod(7, -3)", "positive divisor"),
            ("mod(1.5, 3)", "two integers"),
            ("mod(7, 2.5)", "two integers"),
            ("mod(7)", "takes 2 argument"),
            ("mod(-1, 2 ^ 54)", "cannot be represented exactly"),
        ] {
            let error = run(&format!("print {source}")).error.unwrap();
            assert_eq!(error.line, 1);
            assert!(error.message.contains(message), "{source}: {error}");
        }
    }

    #[test]
    fn only_the_documented_math_functions_exist() {
        for (name, args) in [
            ("sqrt", "0.5"),
            ("abs", "0.5"),
            ("floor", "0.5"),
            ("ceil", "0.5"),
            ("round", "0.5"),
            ("log", "2"),
            ("exp", "0.5"),
            ("pow", "1, 1"),
            ("mod", "1, 1"),
            ("min", "1, 2, 3"),
            ("max", "1, 2, 3"),
            ("sin", "0.5"),
            ("cos", "0.5"),
            ("tan", "0.5"),
            ("asin", "0.5"),
            ("acos", "0.5"),
            ("atan", "0.5"),
            ("random", ""),
            ("randint", "1, 5"),
            ("xcoor", ""),
            ("ycoor", ""),
            ("heading", ""),
        ] {
            let r = run(&format!("x = {name}({args})"));
            assert!(r.error.is_none(), "{name}: {:?}", r.error);
        }
        for gone in ["atan2", "cbrt", "sinn", "xcor", "ycor"] {
            let e = run(&format!("x = {gone}(1, 1)")).error.unwrap();
            assert!(
                e.message.contains("unknown function"),
                "{gone}: {}",
                e.message
            );
        }
    }

    #[test]
    fn pow_mistakes_are_clear_errors() {
        assert!(
            run("x = pow(0, 0 - 1)")
                .error
                .unwrap()
                .message
                .contains("power")
        );
        assert!(
            run("x = pow(0 - 8, 0.5)")
                .error
                .unwrap()
                .message
                .contains("power")
        );
        assert!(run("x = pow(10, 400)").error.is_some());
        let e = run("x = pow(2)").error.unwrap();
        assert!(
            e.message.contains("'pow' takes 2 argument(s), got 1"),
            "{}",
            e.message
        );
    }

    #[test]
    fn unary_minus_binds_tighter_than_power_like_python_version() {
        assert_eq!(prints(&run("print -2 ^ 2")), vec!["4"]);
        assert_eq!(prints(&run("print 2 ^ 3 ^ 2")), vec!["512"]);
        assert_eq!(prints(&run("print 2 ** 3")), vec!["8"]);
    }

    #[test]
    fn errors_are_reported_with_lines_and_keep_earlier_ops() {
        let r = run("fd 10\nfd 10\nx = 1 / 0\nfd 10\n");
        assert_eq!(lines(&r).len(), 2);
        let e = r.error.unwrap();
        assert_eq!(e.line, 3);
        assert!(e.message.contains("division by zero"));

        assert!(
            run("print y")
                .error
                .unwrap()
                .message
                .contains("undefined variable 'y'")
        );
        assert!(
            run("x = acos(2)")
                .error
                .unwrap()
                .message
                .contains("out of range")
        );
        assert!(
            run("x = sqrt(0 - 1)")
                .error
                .unwrap()
                .message
                .contains("out of range")
        );
        assert!(
            run("x = sin(1, 2)")
                .error
                .unwrap()
                .message
                .contains("takes 1 argument")
        );
        assert!(
            run("x = 0 ^ (0 - 1)")
                .error
                .unwrap()
                .message
                .contains("power")
        );
        assert!(
            run("x = (0 - 8) ^ 0.5")
                .error
                .unwrap()
                .message
                .contains("power")
        );
        assert!(run("x = 10 ^ 400").error.is_some());
        assert!(
            run("nope()")
                .error
                .unwrap()
                .message
                .contains("unknown procedure")
        );
        assert!(
            run("proc f(a):\n  fd a\nf(1, 2)")
                .error
                .unwrap()
                .message
                .contains("expects 1")
        );
        assert!(run("pensize 0").error.unwrap().message.contains("positive"));
        assert!(run("speed 0").error.unwrap().message.contains("instant"));
        assert!(run("speed (0 - 5)").error.is_some());
    }

    /// Runs `src` with a small statement limit, so that tests of runaway programs stay fast.
    fn run_with_limit(src: &str, statements: u64) -> RunResult {
        let program = parse(src).unwrap();
        crate::with_big_stack(|| {
            let mut interpreter = Interpreter::new();
            interpreter.statement_limit = statements;
            interpreter.run_script(&program)
        })
    }

    #[test]
    fn runaway_programs_are_stopped() {
        let e = run_with_limit("while 1:\n  x = 1\n", 200_000)
            .error
            .unwrap();
        assert!(e.message.contains("statement limit"));
        let e = run("proc f():\n  f()\nf()").error.unwrap();
        assert!(e.message.contains("call depth"));
        let e = run_with_limit("while 1:\n  fd 1\n", 200_000).error.unwrap();
        assert!(e.message.contains("too many steps") || e.message.contains("statement limit"));
    }

    #[test]
    fn the_statement_limit_is_five_million_by_default() {
        let interpreter = Interpreter::new();
        assert_eq!(interpreter.statement_limit, 5_000_000);
        assert!(!interpreter.unlimited_statements);
    }

    #[test]
    fn a_program_may_use_up_to_the_limit_but_not_more() {
        // `repeat n: x = 1` runs n statements plus the `repeat` itself
        assert!(
            run_with_limit("repeat 999:\n  x = 1\n", 1_000)
                .error
                .is_none()
        );
        let e = run_with_limit("repeat 1000:\n  x = 1\n", 1_000)
            .error
            .unwrap();
        assert!(e.message.contains("statement limit"));
    }

    #[test]
    fn huge_values_are_errors_not_infinities() {
        // a literal too big for a float is a syntax error
        let giant = format!("x = {}", "9".repeat(400));
        assert!(parse(&giant).unwrap_err().message.contains("too large"));
        // arithmetic that overflows is a runtime error
        let r = run("x = 10 ^ 300\ny = x * x\n");
        assert!(r.error.unwrap().message.contains("too large"));
        // moving the turtle beyond the representable range is too
        let r = run("x = 10 ^ 308\nfd x\nfd x\nfd x\n");
        assert!(r.error.unwrap().message.contains("too far"));
    }

    #[test]
    fn colors() {
        let program =
            parse("color \"red\"\nfd 1\nrgb(100, 234, 17)\nfd 1\ncolor(\"light blue\")\nfd 1\n")
                .unwrap();
        let r = Interpreter::new().run_script(&program);
        let colors: Vec<Rgb> = r
            .ops
            .iter()
            .filter_map(|op| {
                if let Op::Line { color, .. } = op {
                    Some(*color)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            colors,
            vec![
                Rgb::new(255, 0, 0),
                Rgb::new(100, 234, 17),
                Rgb::new(173, 216, 230)
            ]
        );

        assert!(
            run("color \"chartreusish\"")
                .error
                .unwrap()
                .message
                .contains("unknown color")
        );
        // hex codes are not supported: they are just not a known color name
        let e = run("color \"#3366ff\"").error.unwrap();
        assert!(e.message.contains("unknown color"), "{}", e.message);
        let e = run("rgb(300, 0, 0)").error.unwrap();
        assert!(e.message.contains("between 0 and 255"), "{}", e.message);
        assert!(run("rgb(0, 0, 0 - 1)").error.is_some());
        // each rgb value can be an expression
        assert!(run("r = 10\nrgb(r, r*2, r*3)").error.is_none());
        // and rgb(...) really sets the pen color
        let mut i = Interpreter::new();
        i.run_script(&parse("rgb(1, 2, 3)").unwrap());
        assert_eq!(i.color, Rgb::new(1, 2, 3));
    }

    #[test]
    fn line_command_draws_regardless_of_pen_and_puts_pen_down() {
        let program = parse("pu\nline(0, 0, 10, 10)\nfd 5\n").unwrap();
        let mut i = Interpreter::new();
        let r = i.run_script(&program);
        assert_eq!(lines(&r).len(), 2); // the line() and the fd afterwards (pen is down again)
        assert!(i.pen_down);
        assert!(approx(i.x, 10.0));
    }

    #[test]
    fn speed_applies_to_fd_goto_and_line() {
        let r = run("speed 50\nfd 100\ngoto(5, 5)\nline(0, 0, 1, 1)\ninstant\nfd 10\ngoto(1, 1)\n");
        let speeds: Vec<f64> = r
            .ops
            .iter()
            .filter_map(|op| {
                if let Op::Line { speed, .. } = op {
                    Some(*speed)
                } else {
                    None
                }
            })
            .collect();
        // fd, goto and line follow `speed`; after `instant` they all draw at once
        assert_eq!(speeds, vec![50.0, 50.0, 50.0, 0.0, 0.0]);
    }

    #[test]
    fn pen_up_movement_uses_the_same_speed_and_instant_settings() {
        let r = run(concat!(
            "speed 50\npu\nfd 50\nrt 90\nbk 25\ngoto(5, 90)\n",
            "pd\nfd 25\ninstant\npu\ngoto(0, 0)\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(lines(&r), [(5.0, 90.0, 30.0, 90.0)]);
        let t = crate::timeline::build(&r.ops, 0.0, 60.0);
        assert_eq!(t.duration, [1.0, 0.0, 0.5, 1.0, 0.5, 0.0]);
        assert_eq!(t.total, 3.0);
    }

    #[test]
    fn redundant_visibility_and_pose_ops_are_not_emitted() {
        let r = run("st\nst\nht\nht\nst\n");
        let vis: Vec<&Op> = r
            .ops
            .iter()
            .filter(|o| matches!(o, Op::TurtleVisible(_)))
            .collect();
        assert_eq!(
            vis,
            vec![&Op::TurtleVisible(false), &Op::TurtleVisible(true)]
        );
        // a long run of turns leaves a single pose behind
        let r = run("repeat 1000:\n  rt 1\n");
        assert_eq!(r.ops.len(), 1);
        assert!(matches!(r.ops[0], Op::Pose { heading, .. } if approx(heading, 1000.0 % 360.0)));
        // but a pose is not merged into one that comes before a drawn line
        let r = run("rt 90\nfd 10\nrt 90\n");
        assert_eq!(r.ops.len(), 3);
    }

    #[test]
    fn wait_pauses_for_that_many_seconds() {
        let r = run("wait 0.5\nwait 1/4\nwait 0\ndelay = 0.01\nwait delay\n");
        assert!(r.error.is_none());
        // `wait 0` does nothing at all, so it leaves no op behind
        assert_eq!(r.ops, vec![Op::Wait(0.5), Op::Wait(0.25), Op::Wait(0.01)]);
    }

    #[test]
    fn waits_inside_a_record_block_belong_to_the_block() {
        let r = run("record \"a.svg\":\n  fd 1\n  wait 2\n  fd 1\n");
        let kinds: Vec<&str> = r
            .ops
            .iter()
            .map(|op| match op {
                Op::RecordStart { .. } => "start",
                Op::RecordEnd => "end",
                Op::Line { .. } => "line",
                Op::Wait(_) => "wait",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, vec!["start", "line", "wait", "line", "end"]);
    }

    #[test]
    fn bad_waits_are_errors() {
        let e = run("wait (0 - 1)").error.unwrap();
        assert!(e.message.contains("from 0 to 1000000"), "{}", e.message);
        assert!(run("wait 1000001").error.is_some());
        assert!(
            run("wait nothing")
                .error
                .unwrap()
                .message
                .contains("undefined variable")
        );
        assert!(run("wait 1000000").error.is_none());
    }

    #[test]
    fn the_time_limit_is_a_minute_unless_the_program_changes_it() {
        assert_eq!(run("fd 1").time_limit, 60.0);
        assert_eq!(run("timelimit 300\nfd 1").time_limit, 300.0);
        assert_eq!(run("timelimit 0.5").time_limit, 0.5);
        // the last one wins, and an expression is fine
        assert_eq!(run("timelimit 100\ntimelimit 2 * 90").time_limit, 180.0);
        assert!(
            run("timelimit 0")
                .error
                .unwrap()
                .message
                .contains("positive")
        );
        assert!(run("timelimit (0 - 5)").error.is_some());
    }

    #[test]
    fn the_time_limit_survives_reset_and_carries_over_in_interactive_mode() {
        let mut i = Interpreter::new();
        i.run_interactive(&parse("timelimit 200\n").unwrap());
        let r = i.run_interactive(&parse("reset\nfd 1\n").unwrap());
        assert_eq!(r.time_limit, 200.0);
    }

    #[test]
    fn calling_an_old_command_name_with_parentheses_gets_the_same_hint() {
        let e = run("setxy(1, 2)").error.unwrap();
        assert!(e.message.contains("use 'goto'"), "{}", e.message);
        // a procedure the program defines itself is still fine, whatever it is called
        assert!(
            run("proc forward(n):\n  fd n\nforward(5)\n")
                .error
                .is_none()
        );
    }

    #[test]
    fn reset_restores_defaults() {
        let program = parse("color \"red\"\npensize 5\nspeed 9\nht\npu\nfd 5\nreset\n").unwrap();
        let mut i = Interpreter::new();
        let r = i.run_script(&program);
        assert!(r.error.is_none());
        assert_eq!((i.x, i.y, i.heading), (0.0, 0.0, 0.0));
        assert!(i.pen_down && i.turtle_visible);
        assert_eq!((i.color, i.width, i.speed), (Rgb::BLACK, 1.0, 0.0));
        assert!(r.ops.contains(&Op::Clear));
    }

    #[test]
    fn record_blocks() {
        let r = run("fd 1\nrecord \"a.svg\":\n  fd 2\nfd 3\n");
        assert!(r.error.is_none());
        let kinds: Vec<&str> = r
            .ops
            .iter()
            .map(|op| match op {
                Op::RecordStart { .. } => "start",
                Op::RecordEnd => "end",
                Op::Line { .. } => "line",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, vec!["line", "start", "line", "end", "line"]);
        assert!(matches!(&r.ops[1], Op::RecordStart { filename, line: 2 } if filename == "a.svg"));

        // no extension -> .svg is added
        assert!(
            matches!(&run("record \"pic\":\n  fd 1").ops[0], Op::RecordStart { filename, .. } if filename == "pic.svg")
        );
        let r = run("n = 3\nrecord str(\"pic_\", n):\n  fd 1\n");
        assert!(r.error.is_none(), "{:?}", r.error);
        assert!(
            matches!(&r.ops[0], Op::RecordStart { filename, line: 2 } if filename == "pic_3.svg")
        );
        let r = run("record 123:\n  fd 1\n");
        assert!(r.ops.is_empty());
        assert!(r.error.unwrap().message.contains("file name as text"));
        // other formats are refused, with a clear message
        assert!(
            run("record \"x.mp4\":\n  fd 1")
                .error
                .unwrap()
                .message
                .contains(".svg")
        );
        assert!(run("record \".svg\":\n  fd 1").error.is_some());
        // nested
        let e = run("record \"a.svg\":\n  record \"b.svg\":\n    fd 1\n")
            .error
            .unwrap();
        assert!(e.message.contains("nested"));
    }

    #[test]
    fn record_is_not_available_in_interactive_mode() {
        let program = parse("record \"a.svg\":\n  fd 1\n").unwrap();
        let r = Interpreter::new().run_interactive(&program);
        assert!(r.error.unwrap().message.contains("Script mode"));
        assert!(r.ops.is_empty());
    }

    #[test]
    fn an_error_inside_record_keeps_the_partial_block_without_an_end_marker() {
        let r = run("record \"a.svg\":\n  fd 1\n  fd 2\n  x = 1 / 0\n");
        assert!(r.error.is_some());
        assert!(matches!(r.ops[0], Op::RecordStart { .. }));
        assert!(!r.ops.contains(&Op::RecordEnd));
        // and a later record block can start again
        let program = parse("record \"a.svg\":\n  fd 1\n").unwrap();
        let mut i = Interpreter::new();
        assert!(
            i.run_script(&parse("record \"a.svg\":\n  x = 1 / 0\n").unwrap())
                .error
                .is_some()
        );
        assert!(i.run_script(&program).error.is_none());
    }

    #[test]
    fn interactive_state_persists_between_runs() {
        let mut i = Interpreter::new();
        i.run_interactive(&parse("n = 7\nproc go(d):\n  fd d\n").unwrap());
        let r = i.run_interactive(&parse("go(n)\nprint n\n").unwrap());
        assert!(r.error.is_none());
        assert!(approx(i.y, 7.0));
        assert_eq!(prints(&r), vec!["7"]);
    }

    #[test]
    fn svg_filename_normalisation() {
        assert_eq!(normalize_svg_filename("a.svg").as_deref(), Some("a.svg"));
        assert_eq!(normalize_svg_filename("A.SVG").as_deref(), Some("A.SVG"));
        assert_eq!(normalize_svg_filename("a").as_deref(), Some("a.svg"));
        assert_eq!(
            normalize_svg_filename("dir/a").as_deref(),
            Some("dir/a.svg")
        );
        assert_eq!(normalize_svg_filename("a.mp4"), None);
        assert_eq!(normalize_svg_filename(".svg"), None);
        assert_eq!(normalize_svg_filename(""), None);
        // a folder name is not a file name
        assert_eq!(normalize_svg_filename("out/"), None);
        assert_eq!(normalize_svg_filename("out\\"), None);
    }

    #[test]
    fn sin_and_cos_are_exact_at_multiples_of_90_degrees() {
        let r = run(
            "print sin(0)\nprint cos(90)\nprint sin(180)\nprint cos(180)\nprint sin(270)\n\
             print sin(0 - 90)\nprint cos(450)\nprint sin(360)\nprint cos(0 - 270)\n",
        );
        assert_eq!(
            prints(&r),
            vec!["0", "0", "0", "-1", "-1", "-1", "0", "0", "0"]
        );
        // ...and still right in between
        let r = run("print sin(30)\nprint cos(60)\nprint sin(45) * sin(45)\n");
        assert_eq!(prints(&r), vec!["0.5", "0.5", "0.5"]);
    }

    #[test]
    fn tan_is_zero_at_180_and_an_error_at_90() {
        let r = run("print tan(0)\nprint tan(180)\nprint tan(45)\nprint tan(0 - 45)\n");
        assert_eq!(prints(&r), vec!["0", "0", "1", "-1"]);
        for bad in ["90", "270", "0 - 90", "450"] {
            let r = run(&format!("print tan({bad})\n"));
            let e = r.error.unwrap_or_else(|| panic!("tan({bad}) should fail"));
            assert!(e.message.contains("not defined"), "{}", e.message);
        }
    }

    #[test]
    fn turning_by_right_angles_draws_exactly_axis_aligned_lines() {
        // no 6.1e-15 leftovers: the second side is exactly horizontal, and the square closes exactly
        let r = run("repeat 4:\n  fd 100\n  rt 90\n");
        assert_eq!(
            lines(&r),
            vec![
                (0.0, 0.0, 0.0, 100.0),
                (0.0, 100.0, 100.0, 100.0),
                (100.0, 100.0, 100.0, 0.0),
                (100.0, 0.0, 0.0, 0.0),
            ]
        );
    }

    #[test]
    fn user_functions_return_numbers_and_support_recursion_and_scoping() {
        let src = concat!(
            "scale = 10\n",
            "func pi_approx():\n  return 3.14\n",
            "func sq(x):\n  scale = x * x\n  return scale\n",
            "func hypot(a, b):\n  return sqrt(sq(a) + sq(b))\n",
            "func fact(n):\n  if n <= 1:\n    return 1\n  return n * fact(n - 1)\n",
            "print pi_approx()\n",
            "print sq(5)\n",
            "print scale\n",
            "print hypot(3, 4)\n",
            "print fact(6)\n",
            "fd sq(4)\n",
        );
        let r = run(src);
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(prints(&r), vec!["3.14", "25", "10", "5", "720"]);
        assert_eq!(lines(&r).len(), 1);
        assert!(approx(lines(&r)[0].3, 16.0));
    }

    #[test]
    fn user_functions_allow_drawing_printing_and_proc_calls() {
        let src = concat!(
            "proc step(d):\n  fd d\n",
            "func draw_and_double(d):\n  print d\n  step(d)\n  return d * 2\n",
            "fd draw_and_double(10)\n",
        );
        let r = run(src);
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(prints(&r), vec!["10"]);
        let l = lines(&r);
        assert_eq!(l.len(), 2);
        assert!(approx(l[0].3, 10.0));
        assert!(approx(l[1].1, 10.0) && approx(l[1].3, 30.0));
    }

    #[test]
    fn return_exits_nested_loops_procs_and_record_blocks_cleanly() {
        // early return from loops inside func
        let r = run(concat!(
            "func first_over(limit):\n",
            "  i = 0\n",
            "  while i < 100:\n",
            "    if i * i > limit:\n",
            "      return i\n",
            "    i = i + 1\n",
            "  return -1\n",
            "print first_over(20)\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(prints(&r), vec!["5"]);

        // bare return exits proc early (including inside repeat/if) without stopping caller
        let r = run(concat!(
            "proc walk(n):\n",
            "  i = 0\n",
            "  repeat n:\n",
            "    if i == 2:\n",
            "      return\n",
            "    fd 10\n",
            "    i = i + 1\n",
            "walk(5)\n",
            "print \"done\"\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(lines(&r).len(), 2);
        assert_eq!(prints(&r), vec!["done"]);

        // early return from inside a record block still closes RecordEnd
        let r = run(concat!(
            "proc draw():\n",
            "  record \"early.svg\":\n",
            "    fd 10\n",
            "    return\n",
            "    fd 20\n",
            "draw()\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(lines(&r).len(), 1);
        assert!(r.ops.contains(&Op::RecordEnd));
    }

    #[test]
    fn user_function_errors_and_proc_func_separation() {
        // missing return
        let e = run("func bad(x):\n  y = x + 1\nprint bad(3)\n")
            .error
            .unwrap();
        assert!(e.message.contains("without returning a value"), "{e}");
        assert_eq!(e.line, 3);

        // wrong arity
        let e = run("func sq(x):\n  return x * x\nprint sq(1, 2)\n")
            .error
            .unwrap();
        assert!(e.message.contains("expects 1 argument(s), got 2"), "{e}");

        // infinite recursion hits call depth limit
        let e = run("func spin(x):\n  return spin(x)\nprint spin(1)\n")
            .error
            .unwrap();
        assert!(e.message.contains("call depth"), "{e}");

        // calling a func as a standalone statement gives a helpful error
        let e = run("func sq(x):\n  return x * x\nsq(4)\n").error.unwrap();
        assert!(e.message.contains("returns a value"), "{e}");

        // calling a proc inside an expression gives a helpful error
        let e = run("proc go(d):\n  fd d\nx = go(4)\n").error.unwrap();
        assert!(e.message.contains("does not return a value"), "{e}");

        // redefining a proc as a func (or vice versa) replaces the old definition
        let r = run(concat!(
            "proc f(x):\n  fd x\n",
            "func f(x):\n  return x + 1\n",
            "print f(5)\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(prints(&r), vec!["6"]);
    }

    #[test]
    fn user_functions_persist_in_interactive_mode() {
        let mut i = Interpreter::new();
        assert!(
            i.run_interactive(&parse("func sq(x):\n  return x * x\n").unwrap())
                .error
                .is_none()
        );
        let r = i.run_interactive(&parse("print sq(7)\n").unwrap());
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(prints(&r), vec!["49"]);
    }

    #[test]
    fn boolean_expressions_variables_and_printing() {
        let r = run(concat!(
            "a = True\n",
            "b = False\n",
            "print a\n",
            "print b\n",
            "print not a\n",
            "print not b\n",
            "print a and b\n",
            "print a or b\n",
            "print (a or b) and not b\n",
            "print (1 < 2 or 3 > 5) and not (4 == 5)\n",
            "print a == True\n",
            "print a != b\n",
            "print True == 1\n",
            "print False == 0\n",
            "print True != 1\n",
            "print(\"flag=\", a, \", ok=\", 3 > 1)\n",
            "printsep(True, False, not False)\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(
            prints(&r),
            vec![
                "True",
                "False",
                "False",
                "True",
                "False",
                "True",
                "True",
                "True",
                "True",
                "True",
                "False",
                "False",
                "True",
                "flag=True, ok=True",
                "True False True",
            ]
        );
    }

    #[test]
    fn boolean_operators_short_circuit() {
        let r = run(concat!(
            "func boom():\n",
            "  print \"evaluated\"\n",
            "  return 1 / 0\n",
            "print False and boom()\n",
            "print True or boom()\n",
            "if False and (1 / 0 == 0):\n",
            "  print \"nope\"\n",
            "if True or (1 / 0 == 0):\n",
            "  print \"ok\"\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(prints(&r), vec!["False", "True", "ok"]);
    }

    #[test]
    fn booleans_work_with_procs_funcs_and_while_true() {
        let r = run(concat!(
            "func is_even(n):\n",
            "  return mod(n, 2) == 0\n",
            "proc draw_if(should_draw, dist):\n",
            "  if should_draw:\n",
            "    fd dist\n",
            "func first_even_over(start):\n",
            "  n = start\n",
            "  while True:\n",
            "    if is_even(n):\n",
            "      return n\n",
            "    n = n + 1\n",
            "print is_even(4)\n",
            "print is_even(5)\n",
            "draw_if(is_even(4), 25)\n",
            "draw_if(is_even(5), 100)\n",
            "print first_even_over(7)\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(prints(&r), vec!["True", "False", "8"]);
        assert_eq!(lines(&r).len(), 1);
        assert!(approx(lines(&r)[0].3, 25.0));
    }

    #[test]
    fn booleans_are_rejected_where_numbers_are_required() {
        for source in [
            "fd True\n",
            "x = True + 1\n",
            "x = -True\n",
            "x = True < False\n",
            "x = 3 <= True\n",
            "x = sqrt(True)\n",
            "repeat True:\n  fd 1\n",
            "rgb(True, 0, 0)\n",
            "square(0, 0, False)\n",
        ] {
            let e = run(source).error.unwrap();
            assert!(e.message.contains("needs a number"), "{source}: {e}");
            assert_eq!(e.line, 1, "{source}: {e}");
        }

        // helpful hint for lowercase true / false
        let e = run("x = true\n").error.unwrap();
        assert!(e.message.contains("did you mean 'True'"), "{e}");
        let e = run("x = false\n").error.unwrap();
        assert!(e.message.contains("did you mean 'False'"), "{e}");
    }

    #[test]
    fn break_and_continue_in_all_loops() {
        let r = run(concat!(
            "# repeat with continue and break\n",
            "i = 0\n",
            "repeat 10:\n",
            "  i = i + 1\n",
            "  if i == 2:\n",
            "    continue\n",
            "  if i == 5:\n",
            "    break\n",
            "  print i\n",
            "# for loop preserves advancement on continue and leaves variable on break\n",
            "for k from 1 to 6:\n",
            "  if k == 2 or k == 4:\n",
            "    continue\n",
            "  if k == 5:\n",
            "    break\n",
            "  print k\n",
            "print k\n",
            "# for loop with continue on final iteration terminates cleanly\n",
            "for m from 1 to 3:\n",
            "  if m == 3:\n",
            "    continue\n",
            "  print m\n",
            "# while loop with continue and break\n",
            "w = 0\n",
            "while w < 10:\n",
            "  w = w + 1\n",
            "  if mod(w, 2) == 0:\n",
            "    continue\n",
            "  if w > 5:\n",
            "    break\n",
            "  print w\n",
            "# nested loops: inner break/continue only affect the inner loop\n",
            "for a from 1 to 2:\n",
            "  for b from 1 to 4:\n",
            "    if b == 2:\n",
            "      continue\n",
            "    if b == 4:\n",
            "      break\n",
            "    print(a, \":\", b)\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(
            prints(&r),
            vec![
                "1", "3", "4", // repeat
                "1", "3", "5", // for + final k
                "1", "2", // for continue on last
                "1", "3", "5", // while
                "1:1", "1:3", "2:1", "2:3", // nested
            ]
        );
    }

    #[test]
    fn break_and_continue_interact_cleanly_with_record_and_statement_limit() {
        // breaking out of a record inside a loop still closes the recording cleanly
        let r = run(concat!(
            "for i from 1 to 3:\n",
            "  record str(\"a\", i, \".svg\"):\n",
            "    fd 10\n",
            "    if i == 2:\n",
            "      break\n",
            "  print i\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(prints(&r), vec!["1"]);
        let recs = crate::svg::find_recordings(&r.ops);
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].filename, "a1.svg");
        assert_eq!(recs[1].filename, "a2.svg");

        // infinite `while True: continue` is still stopped by the statement limit
        let e = run_with_limit("while True:\n  continue\n", 1_000)
            .error
            .unwrap();
        assert!(e.message.contains("statement limit"), "{e}");
    }

    #[test]
    fn dynamic_color_expressions_and_errors() {
        let r = run(concat!(
            "c = \"red\"\n",
            "color c\n",
            "fd 10\n",
            "c2 = \"blue\"\n",
            "color(c2)\n",
            "fd 10\n",
            "color str(\"light \", \"blue\")\n",
            "fd 10\n",
            "func pick(n):\n",
            "  if n == 0:\n",
            "    return \"green\"\n",
            "  return \"gold\"\n",
            "color(pick(0))\n",
            "fd 10\n",
            "red = \"purple\"\n",
            "color red\n",
            "fd 10\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        let colors: Vec<Rgb> = r
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::Line { color, .. } => Some(*color),
                _ => None,
            })
            .collect();
        assert_eq!(
            colors,
            vec![
                color::from_name("red").unwrap(),
                color::from_name("blue").unwrap(),
                color::from_name("light blue").unwrap(),
                color::from_name("green").unwrap(),
                color::from_name("purple").unwrap(),
            ]
        );

        // non-text expressions fail with a helpful hint
        for src in ["color 100\n", "color True\n", "x = 5\ncolor(x)\n"] {
            let e = run(src).error.unwrap();
            assert!(e.message.contains("color name as text"), "{src}: {e}");
            assert!(e.message.contains("rgb(100, 234, 17)"), "{src}: {e}");
        }

        // undefined color name without quotes hints quotes
        for src in ["color red\n", "color(blue)\n"] {
            let e = run(src).error.unwrap();
            assert!(e.message.contains("put it in quotes"), "{src}: {e}");
        }

        // unknown color text still reports unknown color
        let e = run("c = \"notacolor\"\ncolor c\n").error.unwrap();
        assert!(e.message.contains("unknown color"), "{e}");
    }

    #[test]
    fn rounding_log_exp_min_and_max_functions() {
        let r = run(concat!(
            "print floor(3.7)\n",
            "print floor(-3.2)\n",
            "print floor(4)\n",
            "print ceil(3.2)\n",
            "print ceil(-3.7)\n",
            "print ceil(-0.5)\n",
            "print round(2.5)\n",
            "print round(3.5)\n",
            "print round(-2.5)\n",
            "print round(-0.5)\n",
            "print round(2.3)\n",
            "print round(2.7)\n",
            "print exp(0)\n",
            "print log(1)\n",
            "print log(exp(5))\n",
            "print log(1000, 10)\n",
            "print log(8, 2)\n",
            "print log(27, 3)\n",
            "print log(1, 0.5)\n",
            "print min(7)\n",
            "print max(7)\n",
            "print min(5, -2, 8, 0, 3, -9, 4)\n",
            "print max(5, -2, 8, 0, 3, -9, 4)\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(
            prints(&r),
            vec![
                "3", "-4", "4", // floor
                "4", "-3", "0", // ceil
                "2", "4", "-2", "0", "2", "3", // round (half-to-even)
                "1", "0", "5", "3", "3", "3", "0", // exp & log
                "7", "7", "-9", "8", // min & max
            ]
        );

        for (src, msg) in [
            ("print log(0)", "positive number"),
            ("print log(-5)", "positive number"),
            ("print log(8, 1)", "base must be positive and not 1"),
            ("print log(8, 0)", "base must be positive and not 1"),
            ("print log(8, -2)", "base must be positive and not 1"),
            ("print log()", "takes 1 or 2 argument"),
            ("print log(1, 2, 3)", "takes 1 or 2 argument"),
            ("print exp(1000)", "out of range"),
            ("print floor(1, 2)", "takes 1 argument"),
            ("print ceil()", "takes 1 argument"),
            ("print round(1, 2)", "takes 1 argument"),
            ("print min()", "at least 1 argument"),
            ("print max()", "at least 1 argument"),
            ("print min(1, True)", "needs a number"),
            ("print max(\"a\", 1)", "needs a number"),
        ] {
            let e = run(src).error.unwrap();
            assert!(e.message.contains(msg), "{src}: {e}");
        }
    }

    #[test]
    fn random_and_randint_work_and_validate_arguments() {
        let r = run(concat!(
            "ok = True\n",
            "first = random()\n",
            "varied = False\n",
            "repeat 200:\n",
            "  u = random()\n",
            "  if u < 0 or u >= 1:\n",
            "    ok = False\n",
            "  if u != first:\n",
            "    varied = True\n",
            "print ok\n",
            "print varied\n",
            "print randint(5, 5)\n",
            "seen_lo = False\n",
            "seen_hi = False\n",
            "in_bounds = True\n",
            "repeat 200:\n",
            "  n = randint(-2, 1)\n",
            "  if n < -2 or n > 1 or n != floor(n):\n",
            "    in_bounds = False\n",
            "  if n == -2:\n",
            "    seen_lo = True\n",
            "  if n == 1:\n",
            "    seen_hi = True\n",
            "print in_bounds\n",
            "print seen_lo\n",
            "print seen_hi\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(
            prints(&r),
            vec!["True", "True", "5", "True", "True", "True"]
        );

        for (src, msg) in [
            ("print random(1)", "takes 0 argument"),
            ("print randint(1)", "takes 2 argument"),
            ("print randint(1, 2, 3)", "takes 2 argument"),
            ("print randint(1.5, 3)", "two integers"),
            ("print randint(1, 3.5)", "two integers"),
            ("print randint(5, 2)", "a <= b"),
            ("print randint(0, 2 ^ 54)", "too large"),
            ("print randint(True, 2)", "needs a number"),
        ] {
            let e = run(src).error.unwrap();
            assert!(e.message.contains(msg), "{src}: {e}");
        }
    }

    #[test]
    fn turtle_state_queries_xcoor_ycoor_heading() {
        let r = run(concat!(
            "printsep(xcoor(), ycoor(), heading())\n",
            "fd 50\n",
            "rt 90\n",
            "fd 30\n",
            "printsep(xcoor(), ycoor(), heading())\n",
            "lt 100\n",
            "print heading()\n",
            "goto(-12, 34)\n",
            "printsep(xcoor(), ycoor(), heading())\n",
            "pu\n",
            "setheading 180\n",
            "fd 14\n",
            "printsep(xcoor(), ycoor(), heading())\n",
            "square(100, 100, 20)\n",
            "printsep(xcoor(), ycoor(), heading())\n",
            "line(0, 0, 7, -8)\n",
            "printsep(xcoor(), ycoor(), heading())\n",
            "home\n",
            "printsep(xcoor(), ycoor(), heading())\n",
        ));
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(
            prints(&r),
            vec![
                "0 0 0",
                "30 50 90",
                "350",
                "-12 34 350",
                "-12 20 180",
                "-12 20 180",
                "7 -8 180",
                "0 0 0",
            ]
        );

        for src in ["print xcoor(1)", "print ycoor(1)", "print heading(1)"] {
            let e = run(src).error.unwrap();
            assert!(e.message.contains("takes 0 argument"), "{src}: {e}");
        }
    }
}
