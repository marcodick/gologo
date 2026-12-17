//! When each op happens during an animation.
//!
//! Moves and lines at a positive speed take `length / speed` seconds. Waits
//! add a pause. A drawing that would take too long is sped up as a whole so
//! it never exceeds `max_seconds`.

use crate::ops::Op;

/// How long an animation may last before it is sped up to fit. A program can change this with
/// the `timelimit` command.
pub const DEFAULT_MAX_SECONDS: f64 = 60.0;

#[derive(Clone, Debug, Default)]
pub struct Timeline {
    /// Start time (seconds) of each op.
    pub start: Vec<f64>,
    /// How long each op takes (seconds). The next op starts when this one ends.
    pub duration: Vec<f64>,
    /// Total length of the animation (seconds).
    pub total: f64,
}

/// Computes start times and durations for `ops`.
///
/// * `instant_step` - extra time given to each *instant* `Line` (speed 0), so
///   a recording builds up visibly instead of appearing all at once. Pass `0.0`
///   for live playback.
/// * `max_seconds` - the whole animation is scaled down to fit this.
pub fn build(ops: &[Op], instant_step: f64, max_seconds: f64) -> Timeline {
    let mut duration: Vec<f64> = ops
        .iter()
        .map(|op| match op {
            Op::Line {
                x1,
                y1,
                x2,
                y2,
                speed,
                ..
            }
            | Op::Move {
                x1,
                y1,
                x2,
                y2,
                speed,
                ..
            } => {
                if *speed > 0.0 {
                    (x2 - x1).hypot(y2 - y1) / speed
                } else if matches!(op, Op::Line { .. }) {
                    instant_step
                } else {
                    0.0
                }
            }
            Op::Wait(seconds) => *seconds,
            _ => 0.0,
        })
        .collect();

    let total: f64 = duration.iter().sum();
    if total > max_seconds && max_seconds > 0.0 {
        let scale = max_seconds / total;
        for d in &mut duration {
            *d *= scale;
        }
    }

    let mut start = Vec::with_capacity(ops.len());
    let mut t = 0.0;
    for d in &duration {
        start.push(t);
        t += d;
    }
    Timeline {
        start,
        duration,
        total: t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Rgb;

    fn line(len: f64, speed: f64) -> Op {
        Op::Line {
            x1: 0.0,
            y1: 0.0,
            x2: len,
            y2: 0.0,
            color: Rgb::BLACK,
            width: 1.0,
            speed,
            heading: 90.0,
        }
    }

    #[test]
    fn moving_lines_take_time_and_others_do_not() {
        let ops = vec![
            line(100.0, 50.0),
            Op::Pose {
                x: 0.0,
                y: 0.0,
                heading: 0.0,
            },
            line(50.0, 50.0),
        ];
        let t = build(&ops, 0.0, 12.0);
        assert_eq!(t.duration, vec![2.0, 0.0, 1.0]);
        assert_eq!(t.start, vec![0.0, 2.0, 2.0]);
        assert_eq!(t.total, 3.0);
    }

    #[test]
    fn instant_lines_take_no_time_live_but_a_step_when_recording() {
        let ops = vec![line(100.0, 0.0), line(100.0, 0.0)];
        assert_eq!(build(&ops, 0.0, 12.0).total, 0.0);
        let t = build(&ops, 0.05, 12.0);
        assert!((t.total - 0.1).abs() < 1e-12);
        assert!((t.start[1] - 0.05).abs() < 1e-12);
    }

    #[test]
    fn waits_take_exactly_as_long_as_they_say() {
        let ops = vec![
            line(100.0, 0.0),
            Op::Wait(0.25),
            line(100.0, 0.0),
            Op::Wait(0.01),
        ];
        let t = build(&ops, 0.0, 12.0);
        assert_eq!(t.duration, vec![0.0, 0.25, 0.0, 0.01]);
        assert_eq!(t.start, vec![0.0, 0.0, 0.25, 0.25]);
        assert!((t.total - 0.26).abs() < 1e-12);
    }

    #[test]
    fn waits_are_sped_up_together_with_everything_else_when_too_long() {
        // 2 s of drawing + 22 s of waiting = 24 s, squeezed into 12 s: everything halves
        let ops = vec![line(100.0, 50.0), Op::Wait(22.0)];
        let t = build(&ops, 0.0, 12.0);
        assert!((t.total - 12.0).abs() < 1e-9);
        assert!((t.duration[0] - 1.0).abs() < 1e-9);
        assert!((t.duration[1] - 11.0).abs() < 1e-9);
    }

    #[test]
    fn the_default_limit_is_a_minute() {
        assert_eq!(DEFAULT_MAX_SECONDS, 60.0);
    }

    #[test]
    fn long_animations_are_sped_up_to_fit() {
        let ops = vec![line(1000.0, 10.0), line(1000.0, 10.0)]; // 200 s
        let t = build(&ops, 0.0, 12.0);
        assert!((t.total - 12.0).abs() < 1e-9);
        assert!((t.start[1] - 6.0).abs() < 1e-9);
    }
}
