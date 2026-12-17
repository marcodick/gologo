//! Every program in `animation-examples/` runs without an error, and the SVG it saves is up to
//! date with the program (so the pictures people open from the README are what the code makes).
//!
//! After changing an example - or the SVG writer - rewrite the saved SVGs with:
//!
//! ```text
//! GOLOGO_UPDATE_EXAMPLES=1 cargo test -p gologo-core --test animation_examples
//! ```

use std::fs;
use std::path::{Path, PathBuf};

use gologo_core::{Interpreter, parse, svg};

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../animation-examples")
}

#[test]
fn every_example_runs_and_its_svg_is_up_to_date() {
    let update = std::env::var_os("GOLOGO_UPDATE_EXAMPLES").is_some();
    let mut programs = 0;
    let mut stale = Vec::new();

    let mut paths: Vec<PathBuf> = fs::read_dir(examples_dir())
        .expect("the animation-examples folder")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "glg"))
        .collect();
    paths.sort();

    for path in paths {
        programs += 1;
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let source = fs::read_to_string(&path).unwrap();
        let program = parse(&source).unwrap_or_else(|e| panic!("{name}: {e}"));
        let result = gologo_core::with_big_stack(|| {
            let mut interpreter = Interpreter::new();
            // Both Mandelbrot examples need the Unlimited toolbar mode.
            interpreter.unlimited_statements = matches!(
                name.as_ref(),
                "mandelbrot.glg" | "mandelbrot_generalize.glg"
            );
            interpreter.run_script(&program)
        });
        assert!(result.error.is_none(), "{name}: {:?}", result.error);

        let options = svg::SvgOptions {
            max_seconds: result.time_limit,
            ..svg::SvgOptions::default()
        };
        for rec in svg::find_recordings(&result.ops) {
            let fresh = svg::recording_svg(&result.ops, &rec, &options);
            // like in the app: a relative file name goes next to the program
            let file = path.parent().unwrap().join(&rec.filename);
            if update {
                fs::write(&file, &fresh).unwrap();
            } else if fs::read_to_string(&file).ok().as_deref() != Some(fresh.as_str()) {
                stale.push(format!("{name} -> {}", rec.filename));
            }
        }
    }

    assert!(programs >= 3, "only {programs} example programs found");
    assert!(
        stale.is_empty(),
        "these saved SVGs are missing or do not match their program: {stale:?}\n\
         run the program in GoLoGo again, or: GOLOGO_UPDATE_EXAMPLES=1 cargo test -p gologo-core --test animation_examples"
    );
}
