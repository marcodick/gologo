//! `record "file.svg":` - turns a block of a program into an animated SVG.
//!
//! The work happens in two passes. [`precompute`] first works out the *whole*
//! animation: when every segment appears (and disappears, if the program
//! clears the drawing), how the turtle moves, and - from all of that - the
//! smallest view that shows every non-white pixel that is ever drawn, plus a
//! small margin. [`Animation::to_svg`] then writes the file.
//!
//! The animation uses SMIL (`<set>` / `<animate>`), which every modern browser
//! plays without any script. The *base* state of each element is the finished
//! drawing, so a viewer that ignores animation shows the complete picture.

use std::fmt::Write as _;

use crate::canvas::{
    Canvas, Drawing, DrawingShape, LINE_WIDTH_SCALE, MARKER_COLOR, MARKER_POINTS, MARKER_RADIUS,
    Pose, Segment, ShapeKind,
};
use crate::color::Rgb;
use crate::ops::Op;
use crate::timeline;

#[derive(Clone, Debug)]
pub struct SvgOptions {
    /// The larger side of the drawing (excluding margin) is scaled to this many pixels.
    pub max_dimension: f64,
    /// The animation is sped up so it never lasts longer than this.
    pub max_seconds: f64,
    /// Time given to each *instant* segment (speed 0) so the drawing builds up visibly
    /// (not used when the recorded block has `wait`s: then the program sets the pace).
    pub instant_step: f64,
    /// Margin around the drawing, as a fraction of its larger side...
    pub margin_fraction: f64,
    /// ...but never less than this many pixels.
    pub min_margin: f64,
}

impl Default for SvgOptions {
    fn default() -> Self {
        SvgOptions {
            max_dimension: 1000.0,
            max_seconds: timeline::DEFAULT_MAX_SECONDS,
            instant_step: 0.05,
            margin_fraction: 0.02,
            min_margin: 6.0,
        }
    }
}

/// One `record` block found in a list of ops.
#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    pub filename: String,
    /// Source line of the `record` statement.
    pub line: usize,
    /// The block's ops are `ops[start..end]`; the `RecordStart` op is `ops[start - 1]`.
    pub start: usize,
    pub end: usize,
}

/// Finds every `record` block. A block cut short by an error (no `RecordEnd`)
/// runs to the end of the ops.
pub fn find_recordings(ops: &[Op]) -> Vec<Recording> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < ops.len() {
        if let Op::RecordStart { filename, line } = &ops[i] {
            let start = i + 1;
            let end = ops[start..]
                .iter()
                .position(|op| matches!(op, Op::RecordEnd))
                .map_or(ops.len(), |p| start + p);
            found.push(Recording {
                filename: filename.clone(),
                line: *line,
                start,
                end,
            });
            i = end;
        }
        i += 1;
    }
    found
}

/// Builds the SVG for one recording of `ops`. Everything drawn *before* the
/// block is part of the picture from the very start.
pub fn recording_svg(ops: &[Op], rec: &Recording, opts: &SvgOptions) -> String {
    precompute_recording(ops, rec, opts).to_svg()
}

pub fn precompute_recording(ops: &[Op], rec: &Recording, opts: &SvgOptions) -> Animation {
    let mut prefix = Canvas::default();
    for op in &ops[..rec.start - 1] {
        prefix.apply(op);
    }
    precompute(&prefix, &ops[rec.start..rec.end], opts)
}

// ---- pass 1: precompute ------------------------------------------------------

#[derive(Clone, Debug)]
struct AnimDrawing {
    drawing: Drawing,
    /// When it starts to appear (seconds).
    appear: f64,
    /// How long it takes to grow from its start point to its end (0 = pops in).
    grow: f64,
    /// When it is cleared away, if ever.
    vanish: Option<f64>,
}

impl AnimDrawing {
    fn visible_at_some_time(&self) -> bool {
        self.vanish.is_none_or(|v| v > self.appear + 1e-9)
    }

    fn is_static(&self) -> bool {
        self.appear <= EPS && self.grow == 0.0 && self.vanish.is_none()
    }

    fn write_visibility(&self, s: &mut String) {
        match self.vanish {
            None => {
                s.push('>');
                if self.appear > EPS {
                    let _ = write!(
                        s,
                        "<set attributeName=\"visibility\" to=\"hidden\" begin=\"0s\" dur=\"{}\"/>",
                        secs(self.appear)
                    );
                }
            }
            Some(vanish) => {
                s.push_str(" visibility=\"hidden\">");
                let _ = write!(
                    s,
                    "<set attributeName=\"visibility\" to=\"visible\" begin=\"{}\" dur=\"{}\"/>",
                    secs(self.appear),
                    secs(vanish - self.appear)
                );
            }
        }
    }
}

/// Changes to the turtle marker over time.
#[derive(Clone, Debug)]
enum MarkerEvent {
    Move {
        t: f64,
        dur: f64,
        from: (f64, f64),
        to: (f64, f64),
    },
    Jump {
        t: f64,
        to: (f64, f64),
    },
    Turn {
        t: f64,
        heading: f64,
    },
    Visible {
        t: f64,
        visible: bool,
    },
}

/// The picture's extent in output pixels, including margin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

const EPS: f64 = 0.0005;

#[derive(Clone, Debug)]
pub struct Animation {
    drawings: Vec<AnimDrawing>,
    events: Vec<MarkerEvent>,
    initial_pose: Pose,
    initial_visible: bool,
    final_pose: Pose,
    final_visible: bool,
    duration: f64,
    // world -> pixel mapping: px = (x - min_x) * scale, py = (max_y - y) * scale
    scale: f64,
    min_x: f64,
    max_y: f64,
    view: ViewBox,
}

impl Animation {
    /// Length of the animation in seconds.
    pub fn duration(&self) -> f64 {
        self.duration
    }

    /// The view box: the smallest area showing every non-white pixel drawn at any
    /// time during the animation, plus a margin.
    pub fn view_box(&self) -> ViewBox {
        self.view
    }

    /// Number of segments in the picture (including ones cleared later).
    pub fn segment_count(&self) -> usize {
        self.drawings
            .iter()
            .filter(|a| matches!(a.drawing, Drawing::Line(_)))
            .count()
    }

    /// Number of lines and shapes in the picture, including ones cleared later.
    pub fn element_count(&self) -> usize {
        self.drawings.len()
    }

    fn px(&self, x: f64) -> f64 {
        (x - self.min_x) * self.scale
    }

    fn py(&self, y: f64) -> f64 {
        (self.max_y - y) * self.scale
    }
}

/// Works out the whole animation of `block` (the ops of a `record` block),
/// starting from the `prefix` drawing.
pub fn precompute(prefix: &Canvas, block: &[Op], opts: &SvgOptions) -> Animation {
    // Instant segments get a small step of time so a recording builds up visibly - unless the
    // program controls the timing itself with `wait`.
    let uses_wait = block.iter().any(|op| matches!(op, Op::Wait(_)));
    let instant_step = if uses_wait { 0.0 } else { opts.instant_step };
    let tl = timeline::build(block, instant_step, opts.max_seconds);

    let mut drawings: Vec<AnimDrawing> = prefix
        .drawings
        .iter()
        .map(|drawing| AnimDrawing {
            drawing: *drawing,
            appear: 0.0,
            grow: 0.0,
            vanish: None,
        })
        .collect();
    let mut live_from = 0; // drawings[live_from..] have not been cleared yet
    let mut events = Vec::new();

    // Points the picture must contain: (x, y, padding in output pixels).
    let mut points: Vec<(f64, f64, f64)> = Vec::new();

    let mut pos = (prefix.pose.x, prefix.pose.y);
    let mut heading = prefix.pose.heading;
    let mut visible = prefix.turtle_visible;
    if visible {
        points.push((pos.0, pos.1, MARKER_RADIUS));
    }

    for (i, op) in block.iter().enumerate() {
        let t = tl.start[i];
        match op {
            Op::Line {
                x1,
                y1,
                x2,
                y2,
                speed,
                heading: h,
                ..
            }
            | Op::Move {
                x1,
                y1,
                x2,
                y2,
                speed,
                heading: h,
            } => {
                let duration = if *speed > 0.0 { tl.duration[i] } else { 0.0 };
                if let Op::Line { color, width, .. } = op {
                    drawings.push(AnimDrawing {
                        drawing: Drawing::Line(Segment {
                            x1: *x1,
                            y1: *y1,
                            x2: *x2,
                            y2: *y2,
                            color: *color,
                            width: *width,
                        }),
                        appear: t,
                        grow: duration,
                        vanish: None,
                    });
                }
                if *h != heading {
                    events.push(MarkerEvent::Turn { t, heading: *h });
                    heading = *h;
                }
                if duration > 0.0 {
                    events.push(MarkerEvent::Move {
                        t,
                        dur: duration,
                        from: (*x1, *y1),
                        to: (*x2, *y2),
                    });
                    if visible {
                        points.push((*x1, *y1, MARKER_RADIUS));
                    }
                } else if pos != (*x2, *y2) {
                    events.push(MarkerEvent::Jump { t, to: (*x2, *y2) });
                }
                pos = (*x2, *y2);
                if visible {
                    points.push((pos.0, pos.1, MARKER_RADIUS));
                }
            }
            Op::DrawShape(shape) => drawings.push(AnimDrawing {
                drawing: Drawing::Shape(*shape),
                appear: t,
                grow: 0.0,
                vanish: None,
            }),
            Op::Pose { x, y, heading: h } => {
                if pos != (*x, *y) {
                    events.push(MarkerEvent::Jump { t, to: (*x, *y) });
                    pos = (*x, *y);
                    if visible {
                        points.push((pos.0, pos.1, MARKER_RADIUS));
                    }
                }
                if *h != heading {
                    events.push(MarkerEvent::Turn { t, heading: *h });
                    heading = *h;
                }
            }
            Op::Clear => {
                for s in &mut drawings[live_from..] {
                    s.vanish = Some(t);
                }
                live_from = drawings.len();
            }
            Op::TurtleVisible(v) => {
                if *v != visible {
                    events.push(MarkerEvent::Visible { t, visible: *v });
                    visible = *v;
                    if visible {
                        points.push((pos.0, pos.1, MARKER_RADIUS));
                    }
                }
            }
            Op::Wait(_) | Op::Print(_) | Op::RecordStart { .. } | Op::RecordEnd => {}
        }
    }

    // White elements are drawn but do not add to the bounds.
    for a in drawings.iter().filter(|a| a.visible_at_some_time()) {
        match a.drawing {
            Drawing::Line(s) if s.color != Rgb::WHITE => {
                let pad = s.width * LINE_WIDTH_SCALE / 2.0;
                points.push((s.x1, s.y1, pad));
                points.push((s.x2, s.y2, pad));
            }
            Drawing::Shape(shape) if shape.color != Rgb::WHITE => {
                let (left, bottom, right, top) = shape.bounds();
                let pad = shape.stroke_width() / 2.0;
                points.push((left, bottom, pad));
                points.push((right, top, pad));
            }
            _ => {}
        }
    }

    // Scale: the larger world span of everything becomes `max_dimension` pixels.
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for &(x, y, _) in &points {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    if points.is_empty() {
        (min_x, max_x, min_y, max_y) = (0.0, 0.0, 0.0, 0.0);
        points.push((0.0, 0.0, 200.0)); // nothing to show: a blank 400x400 sheet
    }
    let span = (max_x - min_x).max(max_y - min_y);
    let scale = if span < 1e-9 {
        1.0
    } else {
        opts.max_dimension / span
    };

    // Exact pixel extent, with each point's own padding (line half-width, marker size).
    let (mut left, mut right, mut top, mut bottom) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for &(x, y, pad) in &points {
        let (px, py) = ((x - min_x) * scale, (max_y - y) * scale);
        left = left.min(px - pad);
        right = right.max(px + pad);
        top = top.min(py - pad);
        bottom = bottom.max(py + pad);
    }
    let (w, h) = (right - left, bottom - top);
    let margin = (opts.margin_fraction * w.max(h)).max(opts.min_margin);
    let view = ViewBox {
        x: left - margin,
        y: top - margin,
        width: w + 2.0 * margin,
        height: h + 2.0 * margin,
    };

    Animation {
        drawings,
        events,
        initial_pose: prefix.pose,
        initial_visible: prefix.turtle_visible,
        final_pose: Pose {
            x: pos.0,
            y: pos.1,
            heading,
        },
        final_visible: visible,
        duration: tl.total,
        scale,
        min_x,
        max_y,
        view,
    }
}

// ---- pass 2: write the SVG ---------------------------------------------------

/// Number with at most 2 decimals and no trailing zeros.
fn num(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".into()
    } else {
        s.to_string()
    }
}

/// Seconds, e.g. `1.25s`.
fn secs(t: f64) -> String {
    let s = format!("{:.3}", t.max(0.0));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}s", if s.is_empty() { "0" } else { s })
}

/// An instant change of a `transform`. (`<set>` does not work on transforms in
/// browsers; a zero-length, frozen `<animateTransform>` is the portable way.)
fn set_transform(kind: &str, value: &str, begin: &str) -> String {
    format!(
        "<animateTransform attributeName=\"transform\" type=\"{kind}\" from=\"{value}\" \
         to=\"{value}\" begin=\"{begin}\" dur=\"0.001s\" fill=\"freeze\"/>"
    )
}

impl Animation {
    pub fn to_svg(&self) -> String {
        let v = self.view;
        let mut s =
            String::with_capacity(256 + self.drawings.len() * 160 + self.events.len() * 120);
        let _ = writeln!(
            s,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\" width=\"{}\" height=\"{}\">",
            num(v.x),
            num(v.y),
            num(v.width),
            num(v.height),
            v.width.round(),
            v.height.round()
        );
        s.push_str("<title>GoLoGo animation</title>\n");
        let _ = writeln!(
            s,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"white\"/>",
            num(v.x),
            num(v.y),
            num(v.width),
            num(v.height)
        );
        s.push_str("<g fill=\"none\" stroke-linecap=\"round\" stroke-linejoin=\"round\">\n");
        self.write_drawings(&mut s);
        s.push_str("</g>\n");
        self.write_marker(&mut s);
        s.push_str("</svg>\n");
        s
    }

    fn write_drawings(&self, s: &mut String) {
        // Consecutive segments that are simply "there from the start" and share a
        // style are merged into one <path>, which keeps big static drawings small.
        let mut pending: Option<(Rgb, f64, String)> = None;
        let flush = |s: &mut String, pending: &mut Option<(Rgb, f64, String)>| {
            if let Some((color, width, d)) = pending.take() {
                let _ = writeln!(
                    s,
                    "<path d=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>",
                    d,
                    color.to_hex(),
                    num(width * LINE_WIDTH_SCALE)
                );
            }
        };

        for a in &self.drawings {
            if !a.visible_at_some_time() {
                continue;
            }
            let g = match &a.drawing {
                Drawing::Line(seg) => seg,
                Drawing::Shape(shape) => {
                    flush(s, &mut pending);
                    self.write_shape(s, a, shape);
                    continue;
                }
            };
            let (x1, y1, x2, y2) = (self.px(g.x1), self.py(g.y1), self.px(g.x2), self.py(g.y2));

            if a.is_static() {
                let same_style =
                    matches!(&pending, Some((c, w, _)) if *c == g.color && *w == g.width);
                if !same_style {
                    flush(s, &mut pending);
                    pending = Some((g.color, g.width, String::new()));
                }
                let d = &mut pending.as_mut().unwrap().2;
                let _ = write!(d, "M{} {}L{} {}", num(x1), num(y1), num(x2), num(y2));
                continue;
            }
            flush(s, &mut pending);

            let _ = write!(
                s,
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\"",
                num(x1),
                num(y1),
                num(x2),
                num(y2),
                g.color.to_hex(),
                num(g.width * LINE_WIDTH_SCALE)
            );
            a.write_visibility(s);
            if a.grow > 0.0 {
                let (begin, dur) = (secs(a.appear), secs(a.grow.max(0.001)));
                let _ = write!(
                    s,
                    "<animate attributeName=\"x2\" from=\"{}\" to=\"{}\" begin=\"{begin}\" dur=\"{dur}\"/>",
                    num(x1),
                    num(x2)
                );
                let _ = write!(
                    s,
                    "<animate attributeName=\"y2\" from=\"{}\" to=\"{}\" begin=\"{begin}\" dur=\"{dur}\"/>",
                    num(y1),
                    num(y2)
                );
            }
            s.push_str("</line>\n");
        }
        flush(s, &mut pending);
    }

    fn write_shape(&self, s: &mut String, animation: &AnimDrawing, shape: &DrawingShape) {
        let color = shape.color.to_hex();
        let pen_width = num(shape.stroke_width());
        let tag = match shape.kind {
            ShapeKind::Rectangle(rect) => {
                let (cx, cy) = (self.px(shape.x), self.py(shape.y));
                let (width, height) = (rect.width * self.scale, rect.height * self.scale);
                let _ = write!(
                    s,
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"",
                    num(cx - width / 2.0),
                    num(cy - height / 2.0),
                    num(width),
                    num(height)
                );
                if rect.filled {
                    let _ = write!(s, " fill=\"{color}\"");
                } else {
                    let _ = write!(s, " stroke=\"{color}\" stroke-width=\"{pen_width}\"");
                }
                if rect.rotation != 0.0 {
                    let _ = write!(
                        s,
                        " transform=\"rotate({} {} {})\"",
                        rect.rotation,
                        num(cx),
                        num(cy)
                    );
                }
                "rect"
            }
            ShapeKind::Circle { radius } => {
                let _ = write!(
                    s,
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" stroke=\"{color}\" stroke-width=\"{pen_width}\"",
                    num(self.px(shape.x)),
                    num(self.py(shape.y)),
                    num(radius * self.scale)
                );
                "circle"
            }
            ShapeKind::Point { size } => {
                let _ = write!(
                    s,
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{color}\"",
                    num(self.px(shape.x)),
                    num(self.py(shape.y)),
                    num(size / 2.0 * self.scale)
                );
                "circle"
            }
        };
        if animation.is_static() {
            s.push_str("/>\n");
        } else {
            animation.write_visibility(s);
            let _ = writeln!(s, "</{tag}>");
        }
    }

    fn write_marker(&self, s: &mut String) {
        let ever_visible = self.initial_visible
            || self
                .events
                .iter()
                .any(|e| matches!(e, MarkerEvent::Visible { visible: true, .. }));
        if !ever_visible {
            return;
        }
        let has = |f: fn(&MarkerEvent) -> bool| self.events.iter().any(f);
        let moves = has(|e| matches!(e, MarkerEvent::Move { .. } | MarkerEvent::Jump { .. }));
        let turns = has(|e| matches!(e, MarkerEvent::Turn { .. }));
        let vis = has(|e| matches!(e, MarkerEvent::Visible { .. }));

        let translate =
            |x: f64, y: f64| format!("translate({} {})", num(self.px(x)), num(self.py(y)));
        let xy = |x: f64, y: f64| format!("{} {}", num(self.px(x)), num(self.py(y)));
        let fin = self.final_pose;
        let _ = write!(
            s,
            "<g id=\"turtle\" transform=\"{}\" visibility=\"{}\">",
            translate(fin.x, fin.y),
            if self.final_visible {
                "visible"
            } else {
                "hidden"
            }
        );

        // Outer group: position and visibility. Later-starting animations win.
        if moves {
            let p = self.initial_pose;
            s.push_str(&set_transform("translate", &xy(p.x, p.y), "0s"));
        }
        if vis {
            let _ = write!(
                s,
                "<set attributeName=\"visibility\" to=\"{}\" begin=\"0s\"/>",
                if self.initial_visible {
                    "visible"
                } else {
                    "hidden"
                }
            );
        }
        for e in &self.events {
            match e {
                MarkerEvent::Move { t, dur, from, to } => {
                    let _ = write!(
                        s,
                        "<animateTransform attributeName=\"transform\" type=\"translate\" \
                         from=\"{} {}\" to=\"{} {}\" begin=\"{}\" dur=\"{}\" fill=\"freeze\"/>",
                        num(self.px(from.0)),
                        num(self.py(from.1)),
                        num(self.px(to.0)),
                        num(self.py(to.1)),
                        secs(*t),
                        secs(dur.max(0.001))
                    );
                }
                MarkerEvent::Jump { t, to } => {
                    s.push_str(&set_transform("translate", &xy(to.0, to.1), &secs(*t)));
                }
                MarkerEvent::Visible { t, visible } => {
                    let _ = write!(
                        s,
                        "<set attributeName=\"visibility\" to=\"{}\" begin=\"{}\"/>",
                        if *visible { "visible" } else { "hidden" },
                        secs(*t)
                    );
                }
                MarkerEvent::Turn { .. } => {}
            }
        }

        // Inner group: heading (clockwise degrees, 0 = up).
        let _ = write!(s, "<g transform=\"rotate({})\">", num(fin.heading));
        if turns {
            s.push_str(&set_transform(
                "rotate",
                &num(self.initial_pose.heading),
                "0s",
            ));
        }
        for e in &self.events {
            if let MarkerEvent::Turn { t, heading } = e {
                s.push_str(&set_transform("rotate", &num(*heading), &secs(*t)));
            }
        }
        let pts: Vec<String> = MARKER_POINTS
            .iter()
            .map(|(x, y)| format!("{},{}", num(*x), num(*y)))
            .collect();
        let _ = write!(
            s,
            "<polygon points=\"{}\" fill=\"{}\"/>",
            pts.join(" "),
            MARKER_COLOR.to_hex()
        );
        s.push_str("</g></g>\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(x1: f64, y1: f64, x2: f64, y2: f64, color: Rgb, width: f64, speed: f64) -> Op {
        Op::Line {
            x1,
            y1,
            x2,
            y2,
            color,
            width,
            speed,
            heading: 90.0,
        }
    }

    /// Ops of a recording whose turtle is hidden from the start.
    fn animation(ops: Vec<Op>) -> Animation {
        let mut all = vec![
            Op::TurtleVisible(false),
            Op::RecordStart {
                filename: "t.svg".into(),
                line: 1,
            },
        ];
        all.extend(ops);
        all.push(Op::RecordEnd);
        let rec = &find_recordings(&all)[0];
        precompute_recording(&all, rec, &SvgOptions::default())
    }

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn recorded_shapes_keep_their_geometry_timing_and_drawing_order() {
        let program = crate::parse(concat!(
            "ht\npensize 2\nrectangle(0, 0, 8, 4)\n",
            "record \"shapes.svg\":\n",
            "  wait 1\n  circle(8, 0, 4)\n  filledcircle(8, 0, 2)\n  point(8, 0, 2)\n",
            "  line(0, 0, 8, 0)\n",
            "  wait 2\n  clear\n  square(2, 0, 6)\n",
        ))
        .unwrap();
        let run = crate::Interpreter::new().run_script(&program);
        assert!(run.error.is_none(), "{:?}", run.error);
        let opts = SvgOptions {
            max_dimension: 16.0,
            ..SvgOptions::default()
        };
        let a = precompute_recording(&run.ops, &find_recordings(&run.ops)[0], &opts);
        assert_eq!(a.duration(), 3.0);
        assert_eq!(a.element_count(), 6);
        assert_eq!(
            a.view_box(),
            ViewBox {
                x: -8.0,
                y: -8.0,
                width: 32.0,
                height: 24.0
            }
        );

        let svg = a.to_svg();
        let elements: Vec<_> = svg
            .lines()
            .skip_while(|line| !line.starts_with("<g fill"))
            .skip(1)
            .take(6)
            .collect();
        assert!(elements[0].starts_with("<rect x=\"0\" y=\"2\" width=\"8\" height=\"4\""));
        assert!(elements[0].contains("begin=\"0s\" dur=\"3s\""));
        assert!(elements[1].starts_with(
            "<circle cx=\"12\" cy=\"4\" r=\"4\" stroke=\"#000000\" stroke-width=\"4\""
        ));
        assert!(elements[2].starts_with("<circle cx=\"12\" cy=\"4\" r=\"2\" fill=\"#000000\""));
        assert!(!elements[2].contains("stroke"));
        assert!(elements[3].starts_with("<circle cx=\"12\" cy=\"4\" r=\"1\" fill=\"#000000\""));
        assert!(
            elements[1..=3]
                .iter()
                .all(|line| line.contains("begin=\"1s\" dur=\"2s\""))
        );
        assert!(elements[4].starts_with("<line "));
        assert!(elements[5].starts_with("<rect x=\"3\" y=\"1\" width=\"6\" height=\"6\""));
        assert!(elements[5].contains("to=\"hidden\" begin=\"0s\" dur=\"3s\""));
    }

    #[test]
    fn svg_rotates_filled_and_outlined_rectangles_around_their_center() {
        let program = crate::parse(concat!(
            "ht\npensize 2\nrecord \"rotated.svg\":\n",
            "  color \"red\"\n  filledrectangle(10, -5, 6, 4, rotate=90)\n",
            "  wait 1\n  color \"blue\"\n  rectangle(10, -5, 6, 4, rotate=-90)\n",
        ))
        .unwrap();
        let run = crate::Interpreter::new().run_script(&program);
        assert!(run.error.is_none(), "{:?}", run.error);
        let opts = SvgOptions {
            max_dimension: 6.0,
            ..SvgOptions::default()
        };
        let a = precompute_recording(&run.ops, &find_recordings(&run.ops)[0], &opts);
        assert_eq!(a.duration(), 1.0);
        assert_eq!(
            a.view_box(),
            ViewBox {
                x: -8.0,
                y: -8.0,
                width: 20.0,
                height: 22.0
            }
        );

        let svg = a.to_svg();
        let geometry = r#"<rect x="-1" y="1" width="6" height="4""#;
        assert!(svg.contains(&format!(
            r##"{geometry} fill="#ff0000" transform="rotate(90 2 3)"/>"##
        )));
        assert!(svg.contains(&format!(
            r##"{geometry} stroke="#0000ff" stroke-width="4" transform="rotate(-90 2 3)""##
        )));
    }

    #[test]
    fn view_box_is_the_exact_extent_plus_margin() {
        // A horizontal line from x=0 to x=100, width 1 (2px stroke, so 1px half-width).
        let a = animation(vec![line(0.0, 0.0, 100.0, 0.0, Rgb::BLACK, 1.0, 0.0)]);
        // scale = 1000/100 = 10 -> pixels 0..1000, extent -1..1001 x -1..1; margin = 2% of 1002
        let v = a.view_box();
        let m = 0.02 * 1002.0;
        assert!(approx(v.x, -1.0 - m), "{v:?}");
        assert!(approx(v.y, -1.0 - m), "{v:?}");
        assert!(approx(v.width, 1002.0 + 2.0 * m), "{v:?}");
        assert!(approx(v.height, 2.0 + 2.0 * m), "{v:?}");
    }

    #[test]
    fn y_axis_is_flipped() {
        let a = animation(vec![line(0.0, 0.0, 0.0, 100.0, Rgb::BLACK, 1.0, 0.0)]);
        let svg = a.to_svg();
        // world (0,0)->(0,100) becomes pixel y 1000 -> 0
        assert!(svg.contains("M0 1000L0 0"), "{svg}");
    }

    #[test]
    fn white_lines_do_not_need_room_but_are_still_drawn() {
        let black = line(0.0, 0.0, 100.0, 0.0, Rgb::BLACK, 1.0, 0.0);
        let far_white = line(0.0, 0.0, 5000.0, 5000.0, Rgb::WHITE, 1.0, 0.0);
        let a = animation(vec![black.clone()]);
        let b = animation(vec![black, far_white]);
        assert_eq!(a.view_box(), b.view_box());
        assert!(b.to_svg().contains("#ffffff"));
    }

    #[test]
    fn segments_cleared_later_still_count_for_the_view() {
        // First square near the origin, cleared, then a second far away. The view must
        // contain both, since both are visible at some point during the animation.
        let a = animation(vec![
            line(0.0, 0.0, 100.0, 0.0, Rgb::BLACK, 1.0, 0.0),
            Op::Clear,
            line(900.0, 0.0, 1000.0, 0.0, Rgb::BLACK, 1.0, 0.0),
        ]);
        let v = a.view_box();
        assert!(v.width > 1000.0 && v.x < 0.0, "{v:?}");
        // one segment is shown for a limited time only: hidden at first, visible, then gone
        let svg = a.to_svg();
        assert!(svg.contains("visibility=\"hidden\""), "{svg}");
    }

    #[test]
    fn the_turtle_marker_counts_when_visible() {
        let hidden = animation(vec![line(0.0, 0.0, 100.0, 0.0, Rgb::BLACK, 1.0, 0.0)]);

        let mut all = vec![Op::RecordStart {
            filename: "t.svg".into(),
            line: 1,
        }];
        all.push(line(0.0, 0.0, 100.0, 0.0, Rgb::BLACK, 1.0, 0.0));
        all.push(Op::RecordEnd);
        let rec = &find_recordings(&all)[0];
        let shown = precompute_recording(&all, rec, &SvgOptions::default());

        // The marker (radius 10) sticks out beyond the 1px line half-width.
        assert!(shown.view_box().width > hidden.view_box().width + 15.0);
        assert!(shown.to_svg().contains("id=\"turtle\""));
        assert!(!hidden.to_svg().contains("id=\"turtle\""));
    }

    #[test]
    fn a_turtle_that_wanders_off_without_drawing_still_needs_room() {
        let mut all = vec![Op::RecordStart {
            filename: "t.svg".into(),
            line: 1,
        }];
        all.push(line(0.0, 0.0, 100.0, 0.0, Rgb::BLACK, 1.0, 0.0));
        all.push(Op::Pose {
            x: 5000.0,
            y: 0.0,
            heading: 0.0,
        }); // pen up, far away
        all.push(Op::RecordEnd);
        let rec = &find_recordings(&all)[0];
        let a = precompute_recording(&all, rec, &SvgOptions::default());
        // the 100-unit line is now only 2% of the picture: scale = 1000 / 5000
        assert!(a.view_box().width >= 1000.0);
        let svg = a.to_svg();
        assert!(svg.contains("M0 0L20 0"), "{svg}");
    }

    #[test]
    fn what_was_drawn_before_the_block_is_part_of_the_picture() {
        let all = vec![
            Op::TurtleVisible(false),
            line(0.0, 0.0, 0.0, 100.0, Rgb::new(255, 0, 0), 1.0, 0.0),
            Op::RecordStart {
                filename: "t.svg".into(),
                line: 3,
            },
            line(0.0, 100.0, 100.0, 100.0, Rgb::new(0, 0, 255), 1.0, 0.0),
            line(100.0, 100.0, 100.0, 0.0, Rgb::new(0, 128, 0), 1.0, 0.0),
            Op::RecordEnd,
        ];
        let rec = &find_recordings(&all)[0];
        let a = precompute_recording(&all, rec, &SvgOptions::default());
        assert_eq!(a.segment_count(), 3);
        let svg = a.to_svg();
        // The earlier red line is there from the start (a plain path), and so is the first
        // segment of the block (it begins at t=0); the last one appears 0.05 s in.
        assert!(
            svg.contains("<path d=\"M0 1000L0 0\" stroke=\"#ff0000\""),
            "{svg}"
        );
        assert!(svg.contains("stroke=\"#0000ff\""), "{svg}");
        assert!(svg.contains("<line") && svg.contains("#008000"), "{svg}");
        assert!(svg.contains("dur=\"0.05s\""), "{svg}");
    }

    #[test]
    fn animated_lines_grow_and_the_timeline_is_capped() {
        // 4 lines of 1000 units at speed 10 = 400 s, capped to the default 60 s.
        let ops: Vec<Op> = (0..4)
            .map(|_| line(0.0, 0.0, 1000.0, 0.0, Rgb::BLACK, 1.0, 10.0))
            .collect();
        let a = animation(ops);
        assert!((a.duration() - 60.0).abs() < 1e-9);
        let svg = a.to_svg();
        assert_eq!(svg.matches("attributeName=\"x2\"").count(), 4);
        assert_eq!(svg.matches("attributeName=\"y2\"").count(), 4);
        assert!(svg.contains("dur=\"15s\""), "{svg}");
        assert!(svg.contains("begin=\"45s\""), "{svg}");
    }

    #[test]
    fn a_higher_time_limit_keeps_the_animation_at_full_length() {
        let ops: Vec<Op> = (0..4)
            .map(|_| line(0.0, 0.0, 1000.0, 0.0, Rgb::BLACK, 1.0, 10.0))
            .collect();
        let mut all = vec![
            Op::TurtleVisible(false),
            Op::RecordStart {
                filename: "t.svg".into(),
                line: 1,
            },
        ];
        all.extend(ops);
        all.push(Op::RecordEnd);
        let rec = &find_recordings(&all)[0];
        let opts = SvgOptions {
            max_seconds: 1000.0,
            ..SvgOptions::default()
        };
        let a = precompute_recording(&all, rec, &opts);
        assert!((a.duration() - 400.0).abs() < 1e-9, "{}", a.duration());
        assert!(a.to_svg().contains("dur=\"100s\""));
    }

    #[test]
    fn instant_lines_get_a_small_step_each() {
        let ops: Vec<Op> = (0..10)
            .map(|i| line(0.0, i as f64, 10.0, i as f64, Rgb::BLACK, 1.0, 0.0))
            .collect();
        let a = animation(ops);
        assert!((a.duration() - 0.5).abs() < 1e-9, "{}", a.duration());
    }

    #[test]
    fn turtle_marker_follows_moves_turns_and_visibility() {
        let all = vec![
            Op::RecordStart {
                filename: "t.svg".into(),
                line: 1,
            },
            Op::Pose {
                x: 0.0,
                y: 0.0,
                heading: 90.0,
            },
            Op::Line {
                x1: 0.0,
                y1: 0.0,
                x2: 100.0,
                y2: 0.0,
                color: Rgb::BLACK,
                width: 1.0,
                speed: 100.0,
                heading: 90.0,
            },
            Op::TurtleVisible(false),
            Op::RecordEnd,
        ];
        let rec = &find_recordings(&all)[0];
        let svg = recording_svg(&all, rec, &SvgOptions::default());
        assert!(svg.contains("<animateTransform"), "{svg}");
        assert!(
            svg.contains("type=\"rotate\" from=\"90\" to=\"90\" begin=\"0s\""),
            "{svg}"
        );
        assert!(svg.contains("to=\"hidden\" begin=\"1s\""), "{svg}");
        // finished state: hidden, at the end of the line, pointing right
        assert!(
            svg.contains("<g id=\"turtle\" transform=\"translate(1000 0)\" visibility=\"hidden\">"),
            "{svg}"
        );
    }

    #[test]
    fn timed_pen_up_movement_animates_the_marker_and_delays_the_line() {
        for hide in [false, true] {
            let setup = if hide { "ht\n" } else { "" };
            let program = crate::parse(&format!(
                "{setup}record \"t.svg\":\n  speed 100\n  pu\n  fd 100\n  pd\n  fd 100\n"
            ))
            .unwrap();
            let run = crate::Interpreter::new().run_script(&program);
            assert!(run.error.is_none(), "{:?}", run.error);
            let rec = &find_recordings(&run.ops)[0];
            let animation = precompute_recording(&run.ops, rec, &SvgOptions::default());
            assert_eq!(animation.duration(), 2.0);
            assert_eq!(animation.segment_count(), 1);

            let svg = animation.to_svg();
            assert!(
                svg.contains("attributeName=\"x2\" from=\"0\" to=\"0\" begin=\"1s\" dur=\"1s\"")
            );
            assert_eq!(svg.contains("id=\"turtle\""), !hide);
            if !hide {
                assert!(svg.contains(
                    "type=\"translate\" from=\"0 1000\" to=\"0 500\" begin=\"0s\" dur=\"1s\""
                ));
            }
        }
    }

    #[test]
    fn waits_set_the_pace_and_replace_the_instant_step() {
        // Three instant lines with waits between them: 0.5 s, then 0.25 s. With no `wait` each
        // instant line would take a 0.05 s step; here the program is in charge of the time.
        let ops = vec![
            line(0.0, 0.0, 10.0, 0.0, Rgb::BLACK, 1.0, 0.0),
            Op::Wait(0.5),
            line(0.0, 1.0, 10.0, 1.0, Rgb::BLACK, 1.0, 0.0),
            Op::Wait(0.25),
            line(0.0, 2.0, 10.0, 2.0, Rgb::BLACK, 1.0, 0.0),
        ];
        let a = animation(ops);
        assert!((a.duration() - 0.75).abs() < 1e-9, "{}", a.duration());
        let svg = a.to_svg();
        // the 2nd line appears at 0.5 s, the 3rd at 0.75 s
        assert!(svg.contains("begin=\"0s\" dur=\"0.5s\""), "{svg}");
        assert!(svg.contains("begin=\"0s\" dur=\"0.75s\""), "{svg}");
    }

    #[test]
    fn a_trailing_wait_lengthens_the_animation() {
        let a = animation(vec![
            line(0.0, 0.0, 10.0, 0.0, Rgb::BLACK, 1.0, 0.0),
            Op::Wait(2.0),
        ]);
        assert!((a.duration() - 2.0).abs() < 1e-9);
    }

    #[test]
    fn empty_recording_is_a_blank_sheet() {
        let a = animation(vec![]);
        let v = a.view_box();
        assert!(v.width > 400.0 && v.height > 400.0);
        assert!(a.to_svg().starts_with("<svg"));
    }

    #[test]
    fn a_single_dot_does_not_divide_by_zero() {
        let a = animation(vec![line(5.0, 5.0, 5.0, 5.0, Rgb::BLACK, 3.0, 0.0)]);
        let v = a.view_box();
        assert!(v.width.is_finite() && v.width > 0.0);
    }

    #[test]
    fn find_recordings_handles_truncated_blocks() {
        let ops = vec![
            Op::RecordStart {
                filename: "a.svg".into(),
                line: 1,
            },
            line(0.0, 0.0, 1.0, 0.0, Rgb::BLACK, 1.0, 0.0),
            Op::RecordEnd,
            Op::Clear,
            Op::RecordStart {
                filename: "b.svg".into(),
                line: 5,
            },
            line(0.0, 0.0, 1.0, 0.0, Rgb::BLACK, 1.0, 0.0),
        ];
        let found = find_recordings(&ops);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].start, found[0].end), (1, 2));
        assert_eq!((found[1].start, found[1].end), (5, 6)); // no RecordEnd: runs to the end
        assert_eq!(found[1].filename, "b.svg");
    }

    #[test]
    fn number_formatting_is_compact() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(1.5), "1.5");
        assert_eq!(num(-0.001), "0");
        assert_eq!(num(12.3456), "12.35");
        assert_eq!(secs(0.0), "0s");
        assert_eq!(secs(1.2504), "1.25s");
    }
}
