//! GoLoGo: a small Logo-style turtle-graphics language.
//!
//! * [`parser::parse`] turns source text into a [`ast::Program`].
//! * [`interp::Interpreter`] runs it, producing a list of [`ops::Op`]s.
//! * [`timeline`] says when each op happens during an animation.
//! * [`svg`] turns the ops of a `record "file.svg":` block into an animated SVG.

pub mod ast;
pub mod canvas;
pub mod color;
pub mod error;
pub mod fmt;
pub mod interp;
pub mod lexer;
pub mod ops;
pub mod parser;
pub mod svg;
pub mod timeline;

pub use error::LogoError;
pub use interp::{Interpreter, RunResult, Value};
pub use ops::Op;
pub use parser::parse;

/// Sine and cosine in degrees, with exact results for multiples of 90°.
pub(crate) fn sin_cos_degrees(degrees: f64) -> (f64, f64) {
    match degrees % 360.0 {
        0.0 => (0.0, 1.0),
        90.0 | -270.0 => (1.0, 0.0),
        180.0 | -180.0 => (0.0, -1.0),
        270.0 | -90.0 => (-1.0, 0.0),
        _ => degrees.to_radians().sin_cos(),
    }
}

/// Runs `f` on a thread with a large stack, so deeply recursive programs (or
/// absurdly nested expressions) produce an error instead of crashing.
pub fn with_big_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    const STACK_BYTES: usize = 256 * 1024 * 1024;
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(STACK_BYTES)
            .spawn_scoped(scope, f)
            .expect("could not start the interpreter thread")
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}
