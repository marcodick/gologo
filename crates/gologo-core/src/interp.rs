//! Tree-walking interpreter. Running a program produces a list of [`Op`]s
//! (what to draw / print) instead of drawing directly, so the GUI can animate
//! them and the SVG writer can record them.
//!
//! Coordinates: (0, 0) is the origin, +x is right, +y is up. Heading 0 faces
//! up (north); `rt` increases the heading (clockwise), `lt` decreases it.
//!
//! `speed` (world units per second, must be > 0) controls how fast `fd`/`bk`
//! animate `fd`, `bk`, `goto` and `line`; `instant` switches back to no animation (the default).
//! Turning never takes time, and neither does moving with the pen up.

use std::collections::HashMap;
use std::sync::Arc;

use crate::ast::*;
use crate::color::{self, Rgb};
use crate::error::{LogoError, Result};
use crate::fmt::format_number;
use crate::ops::Op;
use crate::timeline::DEFAULT_MAX_SECONDS;

/// A program may run this many statements before it is stopped (catches
/// infinite loops). That takes a second or two at most.
pub const MAX_STATEMENTS: u64 = 50_000_000;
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

pub struct Interpreter {
    globals: HashMap<String, f64>,
    procs: HashMap<String, Arc<ProcDef>>,
    /// One local-variable map per active procedure call.
    scopes: Vec<HashMap<String, f64>>,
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
    /// How many statements one run may execute (`MAX_STATEMENTS`; tests use less).
    pub statement_limit: u64,
    in_record: bool,
    allow_record: bool,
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
            in_record: false,
            allow_record: true,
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
    fn get_var(&self, name: &str, line: usize) -> Result<f64> {
        if let Some(v) = self.scopes.last().and_then(|s| s.get(name)) {
            return Ok(*v);
        }
        if let Some(v) = self.globals.get(name) {
            return Ok(*v);
        }
        Err(LogoError::new(format!("undefined variable '{name}'"), line))
    }

    fn set_var(&mut self, name: &str, value: f64) {
        match self.scopes.last_mut() {
            Some(scope) => scope.insert(name.to_string(), value),
            None => self.globals.insert(name.to_string(), value),
        };
    }

    // ---- statements ----------------------------------------------------
    fn tick(&mut self, line: usize) -> Result<()> {
        self.statement_count += 1;
        if self.statement_count > self.statement_limit {
            return Err(LogoError::new(
                "statement limit exceeded (possible infinite loop)",
                line,
            ));
        }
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

    fn exec_block(&mut self, stmts: &[Stmt], out: &mut Vec<Op>) -> Result<()> {
        for stmt in stmts {
            self.exec_stmt(stmt, out)?;
        }
        Ok(())
    }

    fn exec_stmt(&mut self, stmt: &Stmt, out: &mut Vec<Op>) -> Result<()> {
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
                let d = self.eval(e)?;
                self.move_forward(d, out, line)?;
            }
            StmtKind::Backward(e) => {
                let d = self.eval(e)?;
                self.move_forward(-d, out, line)?;
            }
            StmtKind::Left(e) => {
                let a = self.eval(e)?;
                self.heading = (self.heading - a).rem_euclid(360.0);
                self.emit_pose(out, line)?;
            }
            StmtKind::Right(e) => {
                let a = self.eval(e)?;
                self.heading = (self.heading + a).rem_euclid(360.0);
                self.emit_pose(out, line)?;
            }
            StmtKind::SetHeading(e) => {
                let a = self.eval(e)?;
                self.heading = a.rem_euclid(360.0);
                self.emit_pose(out, line)?;
            }
            StmtKind::SetXY(ex, ey) => {
                let nx = self.eval(ex)?;
                let ny = self.eval(ey)?;
                self.move_to(nx, ny, self.speed, out, line)?;
            }
            StmtKind::Line(ea, eb, ec, ed) => {
                let (ax, ay) = (self.eval(ea)?, self.eval(eb)?);
                let (bx, by) = (self.eval(ec)?, self.eval(ed)?);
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
                let w = self.eval(e)?;
                if w <= 0.0 {
                    return Err(LogoError::new("pensize must be a positive number", line));
                }
                self.width = w;
            }
            StmtKind::Wait(e) => {
                let seconds = self.eval(e)?;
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
                let s = self.eval(e)?;
                if s <= 0.0 {
                    return Err(LogoError::new(
                        "speed must be a positive number (use 'instant' for no animation)",
                        line,
                    ));
                }
                self.speed = s;
            }
            StmtKind::Color(name) => {
                self.color = color::from_name(name).ok_or_else(|| {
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
                let (r, g, b) = (self.eval(r)?, self.eval(g)?, self.eval(b)?);
                self.color = color::from_channels(r, g, b).map_err(|m| LogoError::new(m, line))?;
            }
            StmtKind::TimeLimit(e) => {
                let seconds = self.eval(e)?;
                if seconds <= 0.0 {
                    return Err(LogoError::new(
                        "timelimit must be a positive number of seconds (like 120)",
                        line,
                    ));
                }
                self.time_limit = seconds;
            }
            StmtKind::Print(arg) => {
                let text = match arg {
                    PrintArg::Text(s) => s.clone(),
                    PrintArg::Value(e) => format_number(self.eval(e)?),
                };
                self.emit(out, Op::Print(text), line)?;
            }
            StmtKind::Assign { name, expr } => {
                let v = self.eval(expr)?;
                self.set_var(name, v);
            }
            StmtKind::ProcDef(def) => {
                self.procs.insert(def.name.clone(), Arc::clone(def));
            }
            StmtKind::Call { name, args } => self.exec_call(name, args, out, line)?,
            StmtKind::Repeat { count, body } => {
                let n = self.eval(count)?.round_ties_even();
                let n = if n > 0.0 { n as u64 } else { 0 };
                for _ in 0..n {
                    self.exec_block(body, out)?;
                }
            }
            StmtKind::If {
                branches,
                else_body,
            } => {
                for (cond, body) in branches {
                    if self.eval_cond(cond)? {
                        return self.exec_block(body, out);
                    }
                }
                self.exec_block(else_body, out)?;
            }
            StmtKind::While { cond, body } => {
                while self.eval_cond(cond)? {
                    self.exec_block(body, out)?;
                    self.tick(line)?;
                }
            }
            StmtKind::Record { filename, body } => self.exec_record(filename, body, out, line)?,
        }
        Ok(())
    }

    fn exec_record(
        &mut self,
        filename: &str,
        body: &[Stmt],
        out: &mut Vec<Op>,
        line: usize,
    ) -> Result<()> {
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
        let filename = normalize_svg_filename(filename).ok_or_else(|| {
            LogoError::new(
                "'record' saves an SVG animation, so the file name must end in .svg \
                 (video output is not supported), e.g. record \"drawing.svg\":",
                line,
            )
        })?;
        self.in_record = true;
        self.emit(out, Op::RecordStart { filename, line }, line)?;
        let result = self.exec_block(body, out);
        self.in_record = false;
        result?;
        self.emit(out, Op::RecordEnd, line)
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
                let message = match crate::parser::renamed_command(name) {
                    Some(new_name) => {
                        format!("'{name}' is not a command here - use '{new_name}' instead")
                    }
                    None => format!("unknown procedure '{name}'"),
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
            local.insert(param.clone(), self.eval(arg)?);
        }
        self.scopes.push(local);
        let result = self.exec_block(&proc.body, out);
        self.scopes.pop();
        result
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
            self.x = nx;
            self.y = ny;
        } else {
            self.x = nx;
            self.y = ny;
            self.emit_pose(out, line)?;
        }
        Ok(())
    }

    // ---- expressions ---------------------------------------------------
    fn eval_cond(&self, cond: &Cond) -> Result<bool> {
        Ok(match cond {
            Cond::Or(l, r) => self.eval_cond(l)? || self.eval_cond(r)?,
            Cond::And(l, r) => self.eval_cond(l)? && self.eval_cond(r)?,
            Cond::Not(c) => !self.eval_cond(c)?,
            Cond::Compare { op, left, right } => {
                let (a, b) = (self.eval(left)?, self.eval(right)?);
                match op {
                    CmpOp::Lt => a < b,
                    CmpOp::Gt => a > b,
                    CmpOp::Le => a <= b,
                    CmpOp::Ge => a >= b,
                    CmpOp::Eq => a == b,
                    CmpOp::Ne => a != b,
                }
            }
            Cond::Truth(e) => self.eval(e)? != 0.0,
        })
    }

    pub(crate) fn eval(&self, expr: &Expr) -> Result<f64> {
        match expr {
            Expr::Num(n) => Ok(*n),
            Expr::Var { name, line } => self.get_var(name, *line),
            Expr::Unary { neg, operand } => {
                let v = self.eval(operand)?;
                Ok(if *neg { -v } else { v })
            }
            Expr::Binary {
                op,
                left,
                right,
                line,
            } => {
                let a = self.eval(left)?;
                let b = self.eval(right)?;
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
                Ok(result)
            }
            Expr::Call { func, args, line } => self.eval_call(*func, args, *line),
        }
    }

    fn eval_call(&self, func: Func, args: &[Expr], line: usize) -> Result<f64> {
        if args.len() != func.arity() {
            return Err(LogoError::new(
                format!(
                    "'{}' takes {} argument(s), got {}",
                    func.name(),
                    func.arity(),
                    args.len()
                ),
                line,
            ));
        }
        let mut vals = [0.0; 2];
        for (slot, arg) in vals.iter_mut().zip(args) {
            *slot = self.eval(arg)?;
        }
        let x = vals[0];
        let out_of_range = |hint: &str| {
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
            Func::Sin => sin_cos_degrees(x).0,
            Func::Cos => sin_cos_degrees(x).1,
            Func::Tan => {
                let r = x.rem_euclid(180.0);
                if r == 90.0 {
                    return Err(out_of_range("tan is not defined at 90, 270, ... degrees"));
                }
                if r == 0.0 { 0.0 } else { x.to_radians().tan() }
            }
            Func::Asin | Func::Acos => {
                if !(-1.0..=1.0).contains(&x) {
                    return Err(out_of_range("asin/acos need an argument between -1 and 1"));
                }
                if func == Func::Asin {
                    x.asin().to_degrees()
                } else {
                    x.acos().to_degrees()
                }
            }
            Func::Atan => x.atan().to_degrees(),
            Func::Sqrt => {
                if x < 0.0 {
                    return Err(out_of_range("sqrt needs a number that is 0 or more"));
                }
                x.sqrt()
            }
            Func::Abs => x.abs(),
            Func::Pow => {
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
        })
    }
}

/// Sine and cosine of an angle in degrees. Multiples of 90 degrees give exact answers, so
/// `print cos(90)` shows 0 (not 6.12323e-17) and a square closes up exactly.
fn sin_cos_degrees(degrees: f64) -> (f64, f64) {
    let r = degrees.rem_euclid(360.0);
    if r % 90.0 == 0.0 {
        return match r as u32 {
            0 => (0.0, 1.0),
            90 => (1.0, 0.0),
            180 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        };
    }
    degrees.to_radians().sin_cos()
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
    fn pen_up_moves_are_poses_not_lines() {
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
    fn only_the_documented_math_functions_exist() {
        for name in [
            "sqrt", "abs", "pow", "sin", "cos", "tan", "asin", "acos", "atan",
        ] {
            let args = if name == "pow" { "1, 1" } else { "0.5" };
            assert!(parse(&format!("x = {name}({args})")).is_ok(), "{name}");
        }
        for gone in ["atan2", "cbrt", "log"] {
            let e = parse(&format!("x = {gone}(1, 1)")).unwrap_err();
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
    fn the_statement_limit_is_fifty_million() {
        assert_eq!(MAX_STATEMENTS, 50_000_000);
        assert_eq!(Interpreter::new().statement_limit, 50_000_000);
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
            parse("color \"red\"\nfd 1\nrgb(100, 234, 17)\nfd 1\ncolor \"light blue\"\nfd 1\n")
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
    fn moving_with_the_pen_up_never_takes_time_not_even_goto() {
        let r = run("speed 50\npu\ngoto(100, 100)\nfd 20\n");
        assert!(r.ops.iter().all(|op| !matches!(op, Op::Line { .. })));
        let t = crate::timeline::build(&r.ops, 0.0, 60.0);
        assert_eq!(t.total, 0.0);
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
}
