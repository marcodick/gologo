# Go-LoGo

How can we get kids and students excited about programming? Many of them are visual thinkers who learn best with pictures. Since 1967, a simple language called **Logo** has brought programming and drawing together: you write code to tell a turtle where to walk on the screen, and it draws as it goes. **Go-LoGo** gives Logo more abilities, more colors, and a modern Python-style way to write code. With variables, math, booleans, procedures and functions, even experienced programmers can have fun making amazing drawings and animations in SVG format.

| [Sun](animation-examples/sun.svg) | [Spiral](animation-examples/spiral.svg) | [Heart](animation-examples/heart.svg) | [Curve stitching](animation-examples/curve_stitch.svg) | [Nested squares](animation-examples/nested_square.svg) | [Mandelbrot set](animation-examples/mandelbrot.svg) |
| :---: | :---: | :---: | :---: | :---: | :---: |
| <img src="animation-examples/sun.svg" width="110" alt="A red sun with twelve rays"> | <img src="animation-examples/spiral.svg" width="110" alt="A three-color square spiral"> | <img src="animation-examples/heart.svg" width="110" alt="A pink heart drawn as a fan of lines"> | <img src="animation-examples/curve_stitch.svg" width="110" alt="A curve formed by straight threads"> | <img src="animation-examples/nested_square.svg" width="110" alt="Nested squares in four colors"> | <img src="animation-examples/mandelbrot.svg" width="110" alt="The Mandelbrot set with colored bands"> |

## Getting started

1. Download the latest `gologo-<version>-linux-x86_64.tar.gz` from the [Releases page](../../releases) and extract it (right-click, *Extract Here*).
2. Open the new folder and double-click `gologo` (or run `./gologo` in a terminal). To open a program straight away: `./gologo my.glg`.

It runs on 64-bit Ubuntu 20.04 and newer. The folder also has the example programs (see [Examples](#examples)). To build it yourself, see [Building from source](#building-from-source).

## The window

**Canvas (left)**
- **Zoom** with the mouse wheel or the *Zoom In / Zoom Out* buttons; **pan** by dragging.
- **Best Fit** fits the whole drawing in view. **Reset View** goes back to 100%.
- **Restart**, **Pause** (it becomes **Continue**) and **Skip** control an animation: draw it again from the start, freeze it and carry on later, or jump to the finished drawing.
- **Pen** shows the current pen color. **Axes** shows or hides the gray axis lines.
- The green triangle is the turtle (hide it with `ht`).
- **F11** toggles full screen. **Quit** (or Ctrl+Q) closes GoLoGo.

**Script mode** - write a whole program and run it.
- **Run** (or **Ctrl+Enter**) runs the program from scratch. Use `speed` to watch it being drawn.
- **Open / Save / Save As** (Ctrl+O, Ctrl+S) work with `.glg` files. **Examples** loads a ready-made program. GoLoGo asks before it closes, or replaces your program, if you have unsaved changes.
- **Tab** indents by 2 spaces (every selected line, if there is a selection); **Shift+Tab** dedents.
- The **console** shows `print` output and messages. If a program has an error, its line is tinted red and the console explains it; whatever was drawn before the error stays on the canvas.

**Interactive mode** - type commands and watch them happen.
- Type one or several lines and press **Ctrl+Enter**. Blocks like `proc`, `func` and `repeat` work too.
- Each run is *added* to the drawing, and the turtle, variables, procedures and functions carry over between runs (and from Script mode). **Alt+Up / Alt+Down** recall earlier commands; **Reset** starts fresh.

The **5M limit** button next to **Examples** switches between 5 million statements per run and **Unlimited** for both modes. GoLoGo starts each session with the 5 million limit to stop runaway loops.

## Commands

### Basics

| Command | Effect |
|---|---|
| `fd <n>` / `bk <n>` | move forward / backward by n steps |
| `rt <m>` / `lt <m>` | turn right / left by m degrees (a full turn is 360 degrees) |
| `pu` / `pd` | lift the pen up (moving does not draw) / put the pen down (moving draws) |
| `ht` / `st` | hide / show the turtle |
| `setheading <n>` | turn to face direction n, in degrees: 0 is up, 90 is right, 180 is down, 270 is left |
| `pensize <n>` | set how thick the lines are (the default is 1) |
| `clear` | erase the drawing; the turtle stays where it is |
| `reset` | start over: erase the drawing, and put the turtle, pen, color, pen size and speed back to how they began |
| `print <expr or "text">` | show text in quotes, a number, or `True`/`False` in the console, like `print "hi"` or `print 2 * 3` |
| `print(<arg>, ...)` | join quoted text and expression results on one line (`print()` prints a blank line). `print("I am ", 20+5, " years old.")` prints `I am 25 years old.` |
| `printsep(<arg1>, <arg2>, ...)` | put one space between each pair of arguments (at least two arguments; use `print` for one value). `printsep(3, 4, 5+2)` prints `3 4 7` |

**Calling syntax:**
- 0-argument built-in commands (`pu`, `pd`, `ht`, `st`, `home`, `clear`, `reset`, `instant`) take no parentheses.
- 1-argument built-in commands (`fd`, `bk`, `rt`, `lt`, `setheading`, `pensize`, `speed`, `wait`, `timelimit`, `color`, and single-argument `print`) accept both `cmd x` and `cmd(x)`, e.g. `fd 100` or `fd(100)`, `color "red"` or `color("red")`.
- Multi-argument commands (`goto`, `line`, `rgb`, shapes, `print(a, b, ...)`, `printsep(a, b, ...)`), math functions (`sin(x)`, `pow(a, b)`, …), procedures (`proc`), and functions (`func`) always use parentheses (`name()`, `name(x)`, `name(a, b)`).

### Colors

| Command | Effect |
|---|---|
| `color "red"` / `color("red")` | set the pen color by name, like `"red"`, `"orange"` or `"light blue"`. Capital letters and spaces don't matter. See the [standard web color names table](https://www.w3.org/TR/css-color-4/#named-colors) |
| `rgb(<r>, <g>, <b>)` | set the pen color by mixing red, green and blue. Each number goes from 0 (none) to 255 (the most), and can be a calculation: `rgb(i*7, 100, 255-i*7)` |

Go-LoGo uses the original X11 shades for `green`, `gray` (also `grey`), `maroon` and `purple`.

### Coordinates

`(0, 0)` is the centre, +x is right, +y is up. Use parentheses and commas for coordinate commands with several arguments, as in `goto(80, -120)`.

| Command | Effect |
|---|---|
| `goto(<x>, <y>)` | walk to the point (x, y); it draws a line on the way if the pen is down |
| `line(<a>, <b>, <c>, <d>)` | draw a line from the point (a, b) to the point (c, d), even if the pen is up; the turtle ends at (c, d) with the pen down |
| `home` | go back to the middle (0, 0) and face up, without drawing |
| `square(<x>, <y>, <side>)` | draw a square outline of the given side length centred at (x, y) |
| `filledsquare(<x>, <y>, <side>)` | draw a solid square centred at (x, y) |
| `rectangle(<x>, <y>, <width>, <height>)` | draw a rectangle outline centred at (x, y) |
| `filledrectangle(<x>, <y>, <width>, <height>)` | draw a solid rectangle centred at (x, y) |
| `circle(<x>, <y>, <radius>)` | draw a circle outline centred at (x, y) with the given radius |
| `filledcircle(<x>, <y>, <radius>)` | draw a solid circle centred at (x, y) with the given radius |
| `point(<x>, <y>, <size>)` | draw a filled dot centred at (x, y) with the given diameter |

Shapes draw instantly in the current pen color, even with the pen up, and leave the turtle and pen settings as they were. Outlines use `pensize`. Shape dimensions must be positive and are measured in canvas units.

Add `rotate=<angle>` as the last argument of a square or rectangle command to rotate the shape around its center. For example, `square(0, 0, 10, rotate=30)` draws a square turned 30° clockwise. Negative angles turn counterclockwise, and the default is 0°.

Shape command names (`square`, `filledsquare`, `rectangle`, `filledrectangle`, `circle`, `filledcircle`, `point`) are reserved built-in commands and cannot be used as variable, `proc`, or `func` names.

### Variables, expressions, booleans, procedures, functions, and control flow

```
steps = 50                 # assignment: give a number or True/False a name
fd steps * 2 + 10          # + - * / ^ (power; ** works too) and parentheses
fd sqrt(steps) * 10        # functions like sqrt are in the table below
is_big = steps > 90 or not False  # booleans: True, False, and, or, not

proc polygon(sides, size): # parameters are local; procedures can read globals and call themselves
  if sides < 3:
    return                 # bare 'return' exits a procedure early
  repeat sides:
    fd size
    rt 360 / sides

polygon(6, 60)

func is_even(n):           # functions return a value (number or boolean) and are called in expressions
  return mod(n, 2) == 0

if is_even(steps) and (steps > 0 or is_big):
  print True

if steps > 90:             # if / elif / else; conditions: < > <= >= == != and or not
  print "big"
elif steps > 0:
  print "small"
else:
  print "zero or negative"

i = 0
while i < 10:
  i = i + 1
```

Blocks are a `:` followed by lines indented with **spaces** (not tabs). `# comments` run to the end of the line.

**Control flow, procedures, and functions:** `repeat`, `while`, `if`/`elif`/`else`, `proc`, and `func` each start a block ending with `:` followed by indented lines; `return` exits a `proc` early or returns a value from a `func`.

| Statement | Effect |
|---|---|
| `repeat <n>:` | do the indented lines n times (a fraction is rounded to a whole number; 0 or less means never) |
| `while <condition>:` | keep doing the indented lines for as long as the condition is true |
| `if <condition>:` | do the indented lines only if the condition is true |
| `elif <condition>:` | goes right after an `if` (or another `elif`): if the conditions before it were all false and this one is true, do the indented lines |
| `else:` | goes last after an `if`: if none of the conditions was true, do the indented lines |
| `proc <name>(<a>, <b>, ...):` | teach Go-LoGo a new command called name, made of the indented lines, and call it as a statement like `name(1, 2)`. Define it before you use it. Use bare `return` to exit early |
| `func <name>(<a>, <b>, ...):` | define a function that returns a value with `return <expr>`, and call it inside expressions like `fd name(1, 2)` or `y = name(1, 2)`. A `func` can run any statements (including drawing and `print`), and must finish via `return <expr>`. Define it before you use it |
| `return` / `return <expr>` | exit a `proc` early (bare `return`), or return a value from a `func` (`return <expr>`) |

Built-in commands, math functions, and keywords cannot be reused as `proc` or `func` names (and built-in commands/keywords cannot be used as variable names).

**Booleans and conditions:**
- `True` and `False` are case-sensitive boolean values.
- `<`, `>`, `<=`, and `>=` compare two numbers; `==` and `!=` compare numbers or booleans (`True == 1` is `False`).
- `not`, `and`, and `or` combine boolean expressions (precedence: `not`, then `and`, then `or`; use parentheses `(...)` to group, e.g. `(a < 1 or b < 2) and not done`). `and` and `or` short-circuit (the right side is only evaluated when needed).
- Boolean expressions work anywhere an expression is accepted: in `if`/`elif`/`while`, variable assignments, `print`/`printsep`, `proc`/`func` arguments, and `func` return values.
- Booleans cannot be used where a number is required (e.g. `fd True` or `True + 1` is an error). A number used as a condition counts as true unless it is `0`.

**Math functions** can be used inside any calculation, like `fd sqrt(100)` or `fd pow(2, 5)`. Angles are in degrees.

| Function | Result |
|---|---|
| `sqrt(x)` | the square root of x: `sqrt(9)` is 3 |
| `abs(x)` | x without its minus sign: `abs(-5)` is 5 |
| `pow(a, b)` | raise `a` to the power `b`, as in `2 ^ 3`. `pow(2, -3)` is `0.125`, and `pow(2, 1/3)` is about `1.25992` |
| `mod(n, k)` | the nonnegative remainder when dividing integer `n` by positive integer `k`. `mod(17, 5)` and `mod(-3, 5)` both give `2`. A zero divisor gives an error |
| `sin(x)`, `cos(x)`, `tan(x)` | sine, cosine and tangent of the angle x: `sin(30)` is 0.5 |
| `asin(x)`, `acos(x)`, `atan(x)` | the opposite of sin, cos and tan: they give an angle, like `acos(0.5)` is 60 (`asin` and `acos` need x between -1 and 1) |

### Time control for animation

| Command | Effect |
|---|---|
| `instant` | draw everything at once, with no animation (a program starts this way) |
| `speed <n>` | draw `fd`, `bk`, `goto` and `line` slowly so you can watch: the turtle moves n steps per second (n must be more than 0). Turning and moving with the pen up still happen at once. Very long animations are sped up (see `timelimit`). |
| `wait <seconds>` | pause for that many seconds, like `wait 2` or `wait 0.01`. Good for animations; the waiting counts towards the time limit |
| `timelimit <seconds>` | set the longest an animation may last (the default is 60 seconds). A longer animation is sped up to fit. **Heads up:** if you raise the limit, a long animation takes a long time to draw, and its saved SVG takes just as long to watch and can be slow to open in a browser. |


## Saving an SVG animation

```
speed 300
record "squares.svg":
  repeat 4:
    fd 100
    rt 90
```

`record "<name>.svg":` followed by an indented block saves what that block draws as an animated SVG. Open it in any web browser (it plays once; reload to replay). Use `speed` to control how fast it draws, and `wait` to pause between steps.

- **Where the animation is saved?** next to the program you opened or saved; if the program has never been saved, next to the Go-LoGo app. Use a full path to save elsewhere. The console shows where each file went.
- **The view:** the picture is fitted to the smallest area that shows every non-white pixel that appears at any time (including shapes erased later, and the turtle if it is visible), plus a small margin, so
  the view never jumps while it plays. White lines don't count towards the size but are still drawn. Use `ht` if you don't want the turtle to take up room.
- Whatever was drawn before the block is part of the picture; `clear` inside the block makes things disappear at that moment.
- `record` only works in Script mode, and blocks can't be nested. If an error stops the program inside a block, what was recorded so far is still saved.
- Very large drawings (tens of thousands of segments) make big files that browsers open slowly; Go-LoGo warns you when that happens.

## Examples

The [`animation-examples/`](animation-examples/) folder has programs to try. Open them in Go-LoGo (Open, or `./gologo animation-examples/nested_square.glg`):

- [`sun.glg`](animation-examples/sun.glg) - a red sun: a ring drawn in 12 curved pieces, with a short ray after each piece.
  It saves its animation as [`sun.svg`](animation-examples/sun.svg).
- [`spiral.glg`](animation-examples/spiral.glg) - a three-color square spiral that grows outward and speeds up as it goes.
  It saves its animation as [`spiral.svg`](animation-examples/spiral.svg).
- [`heart.glg`](animation-examples/heart.glg) - a pink heart drawn as a fan of lines from the origin to the curve, sweeping anticlockwise as the curve parameter steps by 0.25 degrees.
  It saves its animation as [`heart.svg`](animation-examples/heart.svg).
- [`curve_stitch.glg`](animation-examples/curve_stitch.glg) - 30 pins on each axis, joined by threads one at a time, faster and faster.
  It saves its animation as [`curve_stitch.svg`](animation-examples/curve_stitch.svg).
- [`nested_square.glg`](animation-examples/nested_square.glg) - nested squares in four colors, each rotated slightly inside the previous one.
  It saves its animation as [`nested_square.svg`](animation-examples/nested_square.svg).
- [`mandelbrot.glg`](animation-examples/mandelbrot.glg) - the Mandelbrot set, a famous picture from math, drawn with one filled rectangle per stretch of the same color in each row (it takes a moment to work out).
  Switch the toolbar button to **Unlimited** before running this example.
  It saves a still picture, not an animation: [`mandelbrot.svg`](animation-examples/mandelbrot.svg).

## Building from source

Needs a Rust toolchain (<https://rustup.rs>).

```bash
cargo run --release              # build and start Go-LoGo
cargo test                       # run the tests
./build-release.sh               # the release package for Ubuntu 20.04 and newer, in dist/ (see the script for setup)
```

## License

MIT, see [LICENSE](LICENSE). The release package also has `THIRD-PARTY-LICENSES.txt`, with the licenses of the libraries Go-LoGo is built from.
