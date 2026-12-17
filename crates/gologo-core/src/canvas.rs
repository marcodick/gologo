//! The state of the drawing after some ops have been applied.

use crate::color::Rgb;
use crate::ops::Op;
use crate::sin_cos_degrees;

/// The pen width on screen is `width * LINE_WIDTH_SCALE` pixels, so `width 1`
/// is clearly visible.
pub const LINE_WIDTH_SCALE: f64 = 2.0;

/// The turtle marker is a small triangle of constant on-screen size, pointing
/// up at heading 0. Points are (x, y) in pixels relative to the turtle, with y
/// pointing down; rotate them clockwise by the heading.
pub const MARKER_POINTS: [(f64, f64); 3] = [(0.0, -10.0), (6.0, 6.0), (-6.0, 6.0)];
/// Every marker pixel is within this distance of the turtle's position.
pub const MARKER_RADIUS: f64 = 10.0;
/// Marker fill color.
pub const MARKER_COLOR: Rgb = Rgb::new(0x1a, 0x7f, 0x37);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub color: Rgb,
    pub width: f64,
}

impl Segment {
    pub fn length(&self) -> f64 {
        (self.x2 - self.x1).hypot(self.y2 - self.y1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rectangle {
    pub width: f64,
    pub height: f64,
    /// Clockwise degrees about the center.
    pub rotation: f64,
    pub filled: bool,
}

impl Rectangle {
    /// Corners in drawing order, as world-space offsets from the center.
    pub fn corner_offsets(self) -> [(f64, f64); 4] {
        let (w, h) = (self.width / 2.0, self.height / 2.0);
        let (sin, cos) = sin_cos_degrees(self.rotation);
        [(-w, h), (w, h), (w, -h), (-w, -h)].map(|(x, y)| (x * cos + y * sin, y * cos - x * sin))
    }

    fn half_extents(self) -> (f64, f64) {
        let (w, h) = (self.width / 2.0, self.height / 2.0);
        let (sin, cos) = sin_cos_degrees(self.rotation);
        (w * cos.abs() + h * sin.abs(), w * sin.abs() + h * cos.abs())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShapeKind {
    Rectangle(Rectangle),
    Circle { radius: f64 },
    Point { size: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawingShape {
    pub x: f64,
    pub y: f64,
    pub color: Rgb,
    pub pen_width: f64,
    pub kind: ShapeKind,
}

impl DrawingShape {
    /// Outline width in screen pixels. Filled shapes have no outline.
    pub fn stroke_width(&self) -> f64 {
        match self.kind {
            ShapeKind::Rectangle(Rectangle { filled: true, .. }) | ShapeKind::Point { .. } => 0.0,
            _ => self.pen_width * LINE_WIDTH_SCALE,
        }
    }

    /// The world-space extent of the shape's geometry, before any stroke is added.
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        let (half_width, half_height) = match self.kind {
            ShapeKind::Rectangle(rect) => rect.half_extents(),
            ShapeKind::Circle { radius } => (radius, radius),
            ShapeKind::Point { size } => (size / 2.0, size / 2.0),
        };
        (
            self.x - half_width,
            self.y - half_height,
            self.x + half_width,
            self.y + half_height,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drawing {
    Line(Segment),
    Shape(DrawingShape),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f64,
    pub y: f64,
    pub heading: f64,
}

/// Everything currently drawn, plus the turtle.
#[derive(Clone, Debug)]
pub struct Canvas {
    pub drawings: Vec<Drawing>,
    pub pose: Pose,
    pub turtle_visible: bool,
}

impl Default for Canvas {
    fn default() -> Self {
        Canvas {
            drawings: Vec::new(),
            pose: Pose {
                x: 0.0,
                y: 0.0,
                heading: 0.0,
            },
            turtle_visible: true,
        }
    }
}

impl Canvas {
    /// Applies one op instantly. `Print` and the record markers do nothing here.
    pub fn apply(&mut self, op: &Op) {
        match op {
            Op::Line {
                x1,
                y1,
                x2,
                y2,
                color,
                width,
                heading,
                ..
            } => {
                self.drawings.push(Drawing::Line(Segment {
                    x1: *x1,
                    y1: *y1,
                    x2: *x2,
                    y2: *y2,
                    color: *color,
                    width: *width,
                }));
                self.pose = Pose {
                    x: *x2,
                    y: *y2,
                    heading: *heading,
                };
            }
            Op::DrawShape(shape) => self.drawings.push(Drawing::Shape(*shape)),
            Op::Pose { x, y, heading }
            | Op::Move {
                x2: x,
                y2: y,
                heading,
                ..
            } => {
                self.pose = Pose {
                    x: *x,
                    y: *y,
                    heading: *heading,
                }
            }
            Op::Clear => self.drawings.clear(),
            Op::TurtleVisible(v) => self.turtle_visible = *v,
            Op::Wait(_) | Op::Print(_) | Op::RecordStart { .. } | Op::RecordEnd => {}
        }
    }

    /// World-space bounding box `(min_x, min_y, max_x, max_y)` of everything
    /// drawn plus the turtle's position.
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        let mut b = (self.pose.x, self.pose.y, self.pose.x, self.pose.y);
        for drawing in &self.drawings {
            let (left, bottom, right, top) = match drawing {
                Drawing::Line(s) => (
                    s.x1.min(s.x2),
                    s.y1.min(s.y2),
                    s.x1.max(s.x2),
                    s.y1.max(s.y2),
                ),
                Drawing::Shape(shape) => shape.bounds(),
            };
            b.0 = b.0.min(left);
            b.1 = b.1.min(bottom);
            b.2 = b.2.max(right);
            b.3 = b.3.max(top);
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_tracks_segments_pose_and_clear() {
        let mut c = Canvas::default();
        c.apply(&Op::Line {
            x1: 0.0,
            y1: 0.0,
            x2: 0.0,
            y2: 10.0,
            color: Rgb::BLACK,
            width: 1.0,
            speed: 0.0,
            heading: 0.0,
        });
        assert_eq!(c.drawings.len(), 1);
        assert_eq!(
            c.pose,
            Pose {
                x: 0.0,
                y: 10.0,
                heading: 0.0
            }
        );
        c.apply(&Op::Pose {
            x: 5.0,
            y: 5.0,
            heading: 90.0,
        });
        assert_eq!(c.pose.heading, 90.0);
        c.apply(&Op::TurtleVisible(false));
        assert!(!c.turtle_visible);
        c.apply(&Op::Clear);
        assert!(c.drawings.is_empty());
        assert_eq!(c.pose.x, 5.0);
    }
}
