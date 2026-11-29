//! Zoom / pan of the drawing canvas.
//!
//! Screen positions here are relative to the *centre* of the canvas, in
//! pixels, with +y pointing down. World (0, 0) sits at `offset`.

pub const MIN_SCALE: f64 = 0.02;
pub const MAX_SCALE: f64 = 500.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Pixels per world unit.
    pub scale: f64,
    pub offset: (f64, f64),
}

impl Default for View {
    fn default() -> Self {
        View {
            scale: 1.0,
            offset: (0.0, 0.0),
        }
    }
}

impl View {
    pub fn to_screen(self, wx: f64, wy: f64) -> (f64, f64) {
        (
            self.offset.0 + wx * self.scale,
            self.offset.1 - wy * self.scale,
        )
    }

    pub fn pan(&mut self, dx: f64, dy: f64) {
        self.offset.0 += dx;
        self.offset.1 += dy;
    }

    /// Zooms by `factor`, keeping the world point under `(sx, sy)` fixed.
    pub fn zoom_at(&mut self, sx: f64, sy: f64, factor: f64) {
        let new_scale = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
        if new_scale == self.scale {
            return;
        }
        let wx = (sx - self.offset.0) / self.scale;
        let wy = -(sy - self.offset.1) / self.scale;
        self.scale = new_scale;
        self.offset = (sx - wx * new_scale, sy + wy * new_scale);
    }

    /// Zooms and pans so the world rectangle `(min_x, min_y, max_x, max_y)`
    /// fills a canvas of `size` pixels, with a little breathing room.
    pub fn best_fit(&mut self, bounds: (f64, f64, f64, f64), size: (f64, f64)) {
        if size.0 <= 1.0 || size.1 <= 1.0 {
            return;
        }
        let (min_x, min_y, max_x, max_y) = bounds;
        // Never divide by a near-zero span (a single point, or a straight
        // horizontal/vertical line): floor it for a sane zoom.
        let span_x = (max_x - min_x).max(20.0);
        let span_y = (max_y - min_y).max(20.0);
        let margin = 0.9;
        let scale = ((size.0 * margin) / span_x).min((size.1 * margin) / span_y);
        self.scale = scale.clamp(MIN_SCALE, MAX_SCALE);
        let (cx, cy) = ((min_x + max_x) / 2.0, (min_y + max_y) / 2.0);
        self.offset = (-cx * self.scale, cy * self.scale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn y_is_flipped() {
        let v = View::default();
        assert_eq!(v.to_screen(10.0, 10.0), (10.0, -10.0));
    }

    #[test]
    fn zoom_keeps_the_point_under_the_cursor_fixed() {
        let mut v = View {
            scale: 1.3,
            offset: (20.0, -5.0),
        };
        let cursor = (100.0, 60.0);
        // which world point is under the cursor?
        let wx = (cursor.0 - v.offset.0) / v.scale;
        let wy = -(cursor.1 - v.offset.1) / v.scale;
        v.zoom_at(cursor.0, cursor.1, 1.7);
        assert!(close(v.to_screen(wx, wy), cursor));
        v.zoom_at(cursor.0, cursor.1, 0.4);
        assert!(close(v.to_screen(wx, wy), cursor));
    }

    #[test]
    fn zoom_is_clamped() {
        let mut v = View::default();
        for _ in 0..200 {
            v.zoom_at(0.0, 0.0, 2.0);
        }
        assert_eq!(v.scale, MAX_SCALE);
        for _ in 0..400 {
            v.zoom_at(0.0, 0.0, 0.5);
        }
        assert_eq!(v.scale, MIN_SCALE);
    }

    #[test]
    fn best_fit_centres_and_fits() {
        let mut v = View::default();
        v.best_fit((0.0, 0.0, 100.0, 50.0), (900.0, 900.0));
        // width is the limiting side: 900 * 0.9 / 100
        assert!((v.scale - 8.1).abs() < 1e-9);
        // the middle of the drawing is at the middle of the canvas
        assert!(close(v.to_screen(50.0, 25.0), (0.0, 0.0)));
    }

    #[test]
    fn best_fit_of_a_single_point_is_sane() {
        let mut v = View::default();
        v.best_fit((5.0, 5.0, 5.0, 5.0), (800.0, 600.0));
        assert!(v.scale.is_finite() && v.scale > 0.0 && v.scale <= MAX_SCALE);
        assert!(close(v.to_screen(5.0, 5.0), (0.0, 0.0)));
    }
}
