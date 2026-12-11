//! Example programs for the Examples menu.

pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "Square",
        "speed 400

proc draw_square(size):
  repeat 4:
    fd size
    rt 90

draw_square(100)
",
    ),
    (
        "Star",
        "speed 400
color \"orange\"
pensize 2

proc star(size):
  repeat 5:
    fd size
    rt 144

star(150)
",
    ),
    (
        "Spiral",
        "speed 400
color \"purple\"

size = 5
i = 0
while i < 60:
  fd size
  rt 91
  size = size + 3
  i = i + 1
",
    ),
    (
        "Flower",
        "speed 400
color \"magenta\"

proc petal(size):
  repeat 2:
    repeat 24:
      fd size
      rt 7.5
    rt 90

i = 0
while i < 6:
  petal(40)
  rt 60
  i = i + 1
",
    ),
    (
        "Hexagon + Angle",
        "# Uses a variable and a bit of trig
speed 400
theta = acos(3/4)
print theta

proc polygon(sides, size):
  repeat sides:
    fd size
    rt 360 / sides

pu
goto(-150, 0)
pd
polygon(6, 60)

pu
goto(80, -120)
pd
color \"blue\"
pensize 2
line(0, 0, 100, 100)
",
    ),
    (
        "Rainbow (RGB colors)",
        "# rgb(red, green, blue)  -  each number is from 0 to 255
speed 800
pensize 2

i = 0
while i < 36:
  rgb(i*7, 100, 255-i*7)
  repeat 4:
    fd 120
    rt 90
  rt 10
  i = i + 1
",
    ),
    (
        "Save an SVG animation",
        "# 'record' saves what its block draws as an animated SVG file.
# Open the .svg in a web browser to watch it. The file goes next to this
# script (or next to the GoLoGo app itself if the script has not been saved).
# 'record' only works in Script mode.
speed 500
pensize 2

record \"squares.svg\":
  i = 0
  while i < 40:
    rgb(i*6, 100, 255-i*6)
    repeat 4:
      fd 20 + i*5
      rt 90
    rt 9
    i = i + 1
",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use gologo_core::{Interpreter, parse};

    #[test]
    fn every_example_parses_and_runs_without_error() {
        for (name, source) in EXAMPLES {
            let program = parse(source).unwrap_or_else(|e| panic!("{name}: {e}"));
            let result = gologo_core::with_big_stack(|| Interpreter::new().run_script(&program));
            assert!(result.error.is_none(), "{name}: {:?}", result.error);
            assert!(!result.ops.is_empty(), "{name} draws nothing");
        }
    }

    #[test]
    fn the_record_example_contains_a_recording() {
        let (_, source) = EXAMPLES.iter().find(|(n, _)| n.contains("SVG")).unwrap();
        let result = Interpreter::new().run_script(&parse(source).unwrap());
        assert_eq!(gologo_core::svg::find_recordings(&result.ops).len(), 1);
    }
}
