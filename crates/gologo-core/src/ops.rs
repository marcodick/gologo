//! What a program *does*, as a flat list of operations. The interpreter
//! produces them; the GUI plays them back; the SVG writer turns a slice of
//! them into an animation.

use crate::canvas::DrawingShape;
use crate::color::Rgb;

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// A drawn straight segment (`fd`/`bk` or `goto` with the pen down, or
    /// `line`). `speed` is in world units per second; `0` means instant.
    /// `heading` is the turtle's heading while it draws.
    Line {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        color: Rgb,
        width: f64,
        speed: f64,
        heading: f64,
    },
    /// Timed turtle travel with the pen up. Speed is in world units per second.
    Move {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        speed: f64,
        heading: f64,
    },
    /// An instant shape at a coordinate, independent of the turtle's pose.
    DrawShape(DrawingShape),
    /// An instant position or heading change (`home`, `rt`, pen-up moves at instant speed).
    Pose {
        x: f64,
        y: f64,
        heading: f64,
    },
    /// Erase the drawing (the turtle stays where it is).
    Clear,
    /// Show or hide the turtle marker.
    TurtleVisible(bool),
    /// Do nothing for this many seconds (`wait`).
    Wait(f64),
    /// Text for the console.
    Print(String),
    /// Start / end of a `record "file.svg":` block.
    RecordStart {
        filename: String,
        line: usize,
    },
    RecordEnd,
}
