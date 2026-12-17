# Go-LoGo

How can we get kids and students excited about programming? Many of them are visual thinkers who learn best with pictures. Since 1967, a simple language called **Logo** has brought programming and drawing together: you write code to tell a turtle where to walk on the screen, and it draws as it goes. **Go-LoGo** gives Logo more abilities, more colors, and a modern Python-style way to write code. With variables, math, booleans, procedures and functions, even experienced programmers can have fun making amazing drawings and animations in SVG format. The `.glg` programs behind all of the animations below are in [`animation-examples/`](animation-examples/).

| [Star](animation-examples/star.svg) | [Sun](animation-examples/sun.svg) | [Spiral](animation-examples/spiral.svg) | [Heart](animation-examples/heart.svg) |
| :---: | :---: | :---: | :---: |
| <img src="animation-examples/star.svg" width="110" alt="A five-pointed star"> | <img src="animation-examples/sun.svg" width="110" alt="A red sun with twelve rays"> | <img src="animation-examples/spiral.svg" width="110" alt="A three-color square spiral"> | <img src="animation-examples/heart.svg" width="110" alt="A pink heart drawn as a fan of lines"> |

| [Curve stitching](animation-examples/curve_stitch.svg) | [Chord envelope (29, 2, 24)](animation-examples/chord_envelope_29_2_24.svg) | [Chord envelope (60, 6, 20)](animation-examples/chord_envelope_60_6_20.svg) |
| :---: | :---: | :---: |
| <img src="animation-examples/curve_stitch.svg" width="110" alt="A curve formed by straight threads"> | <img src="animation-examples/chord_envelope_29_2_24.svg" width="110" alt="Rotating chords forming circular envelopes (N=29, strides 2 to 24)"> | <img src="animation-examples/chord_envelope_60_6_20.svg" width="110" alt="Rotating chords forming circular envelopes (N=60, strides 6 to 20)"> |

| [Sierpiński triangle](animation-examples/sierpinski.svg) | [Mandelbrot set](animation-examples/mandelbrot.svg) | [Generalized Mandelbrot](animation-examples/mandelbrot_generalize.svg) |
| :---: | :---: | :---: |
| <img src="animation-examples/sierpinski.svg" width="110" alt="A Sierpiński triangle built from smaller colored triangles"> | <img src="animation-examples/mandelbrot.svg" width="110" alt="The Mandelbrot set with colored bands"> | <img src="animation-examples/mandelbrot_generalize.svg" width="110" alt="A colored fractal from a cubic Mandelbrot iteration"> |

## Getting started

1. Download the latest `gologo-<version>-linux-x86_64.tar.gz` from the [Releases page](../../releases) and extract it (right-click, *Extract Here*).
2. Open the new folder and double-click `gologo` (or run `./gologo` in a terminal). To open a program straight away: `./gologo my.glg`.

It runs on 64-bit Ubuntu 20.04 and newer. The folder also includes the example programs from [`animation-examples/`](animation-examples/). To build it yourself, see [Building from source](#building-from-source).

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
- **New** (Ctrl+N) starts an empty, unsaved program. **Open / Save / Save As** (Ctrl+O, Ctrl+S) work with `.glg` files. **Examples** loads a ready-made program. GoLoGo asks before it closes, or replaces your program, if you have unsaved changes.
- **Tab** indents by 2 spaces (every selected line, if there is a selection); **Shift+Tab** dedents.
- The **console** shows `print` output and messages. If a program has an error, its line is tinted red and the console explains it; whatever was drawn before the error stays on the canvas.

**Interactive mode** - type commands and watch them happen.
- Type one or several lines and press **Ctrl+Enter**. Blocks like `proc`, `func`, `for` and `repeat` work too.
- Each run is *added* to the drawing, and the turtle, variables, procedures and functions carry over between runs (and from Script mode). **Alt+Up / Alt+Down** recall earlier commands; **Reset** starts fresh.

**Enter** keeps the current line's indentation in both editors. After a block header ending in `:`, it adds two spaces.

The **5M limit** button next to **Examples** switches between 5 million statements per run and **Unlimited** for both modes. GoLoGo starts each session with the 5 million limit to stop runaway loops.

## Commands

### Basics

| Command | Effect |
|---|---|
| `fd <n>` / `bk <n>` | move forward / backward by n steps |
| `rt <m>` / `lt <m>` | turn right / left by m degrees (a full turn is 360 degrees) |
| `pu` / `pd` | lift the pen up (moving does not draw) / put the pen down (moving draws, default) |
| `ht` / `st` | hide / show the turtle (default) |
| `pensize <n>` | set how thick the lines are (default is 1) |
| `setheading <n>` | turn to face direction n, in degrees: 0 is up (default), 90 is right, 180 is down, 270 is left |
| `clear` | erase the drawing; the turtle stays where it is |
| `reset` | start over: erase the drawing, and put the turtle, pen, color, pen size and speed back to how they began |
| `print <expr or "text">` | show text in quotes, a number, or `True`/`False` in the console, like `print "hi"` or `print 2 * 3` |
| `print(<arg>, ...)` | join quoted text and expression results on one line (`print()` prints a blank line). `print("I am ", 20+5, " years old.")` prints `I am 25 years old.` |
| `printsep(<arg1>, <arg2>, ...)` | put one space between each pair of arguments (at least two arguments; use `print` for one value). `printsep(3, 4, 5+2)` prints `3 4 7` |

**Calling syntax:**
- 0-argument built-in commands (`pu`, `pd`, `ht`, `st`, `home`, `clear`, `reset`, `instant`) take no parentheses.
- 1-argument built-in commands (`fd`, `bk`, `rt`, `lt`, `setheading`, `pensize`, `speed`, `wait`, `timelimit`, `color`, and single-argument `print`) accept both `cmd x` and `cmd(x)`, e.g. `fd 100` or `fd(100)`, `color "red"` or `color("red")`.
- Multi-argument commands (`goto`, `line`, `rgb`, shapes, `print(a, b, ...)`, `printsep(a, b, ...)`), built-in functions (`sin(x)`, `pow(a, b)`, `random()`, `xcoor()`, `str(...)`, …), procedures (`proc`), and functions (`func`) always use parentheses (`name()`, `name(x)`, `name(a, b)`).

### Colors

| Command | Effect |
|---|---|
| `color <name>` / `color(<name>)` | set the pen color by name (default is `"black"`), using text in quotes or any text expression: `color "red"`, `color c`, or `color str("light ", "blue")`. Capital letters and spaces don't matter. See the [standard web color names table](https://www.w3.org/TR/css-color-4/#named-colors) |
| `rgb(<r>, <g>, <b>)` | set the pen color by mixing red, green and blue. Each number goes from 0 (none) to 255 (the most), and can be a calculation: `rgb(i*7, 100, 255-i*7)` |

Go-LoGo uses the original X11 shades for `green`, `gray` (also `grey`), `maroon` and `purple`.

### Coordinates and Shapes

`(0, 0)` is the centre (where the turtle starts by default), +x is right, +y is up. Use parentheses and commas for coordinate commands with several arguments, as in `goto(80, -120)`.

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

### Turtle Status

| Function | Result |
|---|---|
| `xcoor()` / `ycoor()` | return the turtle's current x / y coordinate |
| `heading()` | return the turtle's current heading in degrees (`0` is up, `90` is right, `180` is down, `270` is left) |

### Variables, expressions, booleans, procedures, functions, and control flow

```
steps = 50                 # assignment: give a value a name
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

func is_even(n):           # functions return a value and are called in expressions
  return mod(n, 2) == 0

if is_even(steps) and (steps > 0 or is_big):
  print True

if steps > 90:             # if / elif / else; conditions: < > <= >= == != and or not
  print "big"
elif steps > 0:
  print "small"
else:
  print "zero or negative"

for size from 10 to 30 step 5:
  fd size
  rt 90
```

Blocks are a `:` followed by lines indented with **spaces** (not tabs). `# comments` run to the end of the line.

`repeat`, `for`, `while`, `if`/`elif`/`else`, `proc` and `func` each start a block. `break` and `continue` control loops, and `return` exits a `proc` early or returns a value from a `func`.

| Statement | Effect |
|---|---|
| `repeat <n>:` | do the indented lines n times (a fraction is rounded to a whole number; 0 or less means never) |
| `for <variable> from <start> to <end>:` | count from the start to the end, setting the variable before each run of the block. Add `step <n>` before the colon to change the increment from 1 |
| `while <condition>:` | keep doing the indented lines for as long as the condition is true |
| `break` | exit the innermost `repeat`, `for`, or `while` loop immediately |
| `continue` | skip the rest of the current iteration and move to the next one in the innermost loop |
| `if <condition>:` | do the indented lines only if the condition is true |
| `elif <condition>:` | goes right after an `if` (or another `elif`): if the conditions before it were all false and this one is true, do the indented lines |
| `else:` | goes last after an `if`: if none of the conditions was true, do the indented lines |
| `proc <name>(<a>, <b>, ...):` | teach Go-LoGo a new command called name, made of the indented lines, and call it as a statement like `name(1, 2)`. Define it before you use it. Use bare `return` to exit early |
| `func <name>(<a>, <b>, ...):` | define a function that returns a value with `return <expr>`, and call it inside expressions like `fd name(1, 2)` or `y = name(1, 2)`. A `func` can run any statements (including drawing and `print`), and must finish via `return <expr>`. Define it before you use it |
| `return` / `return <expr>` | exit a `proc` early (bare `return`), or return a value from a `func` (`return <expr>`) |

`for i from 1 to 10:` includes 10. Use a negative step to count down, as in `for i from 5 to 1 step -1:`. The start, end and step are evaluated once before the loop. The loop stops before passing its end, and a step of zero gives an error.

All built-in commands, built-in functions, and keywords are reserved words and cannot be used as variable, parameter, `proc`, or `func` names.

**Booleans and conditions:**
- `True` and `False` are case-sensitive boolean values.
- `<`, `>`, `<=`, and `>=` compare two numbers. `==` and `!=` also compare text and booleans (`True == 1` is `False`).
- `not`, `and`, and `or` combine boolean expressions (precedence: `not`, then `and`, then `or`; use parentheses `(...)` to group, e.g. `(a < 1 or b < 2) and not done`). `and` and `or` short-circuit (the right side is only evaluated when needed).
- Boolean expressions work anywhere an expression is accepted: in `if`/`elif`/`while`, variable assignments, `print`/`printsep`, `proc`/`func` arguments, and `func` return values.
- Booleans cannot be used where a number is required (e.g. `fd True` or `True + 1` is an error). A number used as a condition counts as true unless it is `0`.

**Text** goes in double quotes and can be stored in variables or returned from functions. `str(...)` formats its arguments the same way as `print` and joins them end to end. `str()` returns empty text. In a condition, empty text counts as false.

**Math functions** can be used inside any calculation, like `fd sqrt(100)` or `fd pow(2, 5)`. Angles are in degrees.

| Function | Result |
|---|---|
| `sqrt(x)` | the square root of x: `sqrt(9)` is 3 |
| `abs(x)` | x without its minus sign: `abs(-5)` is 5 |
| `min(a, ...)` / `max(a, ...)` | the smallest or largest of one or more numbers: `min(5, -2, 8)` is `-2`, `max(5, -2, 8)` is `8` |
| `floor(x)`, `ceil(x)`, `round(x)` | round down, round up, or round to the nearest whole number (halfway values round to the nearest even integer): `floor(3.7)` is 3, `ceil(3.2)` is 4, `round(2.5)` is 2 |
| `pow(a, b)` | raise `a` to the power `b`, as in `2 ^ 3`. `pow(2, -3)` is `0.125`, and `pow(2, 1/3)` is about `1.25992` |
| `mod(n, k)` | the nonnegative remainder when dividing integer `n` by positive integer `k`. `mod(17, 5)` and `mod(-3, 5)` both give `2`. A zero divisor gives an error |
| `log(x)` / `log(x, base)` | natural logarithm of `x` (base *e*), or logarithm of `x` to `base` (`x > 0`, `base > 0`, `base != 1`): `log(1000, 10)` is `3`, `log(8, 2)` is `3` |
| `exp(x)` | *e* raised to the power `x`: `exp(0)` is `1`, `log(exp(5))` is `5` |
| `sin(x)`, `cos(x)`, `tan(x)` | sine, cosine and tangent of the angle x: `sin(30)` is 0.5 |
| `asin(x)`, `acos(x)`, `atan(x)` | the opposite of sin, cos and tan: they give an angle, like `acos(0.5)` is 60 (`asin` and `acos` need x between -1 and 1) |

**Random numbers:**

| Function | Result |
|---|---|
| `random()` | a random decimal number from `0` up to (but not including) `1` |
| `randint(a, b)` | a random integer from `a` to `b`, inclusive (`a` and `b` must be integers with `a <= b`) |

### Time control for animation

| Command | Effect |
|---|---|
| `instant` | make turtle movement immediate (default) |
| `speed <n>` | move the turtle at n steps per second with `fd`, `bk`, `goto` and `line` (n must be more than 0). The same speed applies with the pen up. Turns happen at once. Very long animations are sped up (see `timelimit`). |
| `wait <seconds>` | pause for that many seconds, like `wait 2` or `wait 0.01`; the waiting counts towards the time limit |
| `timelimit <seconds>` | set the longest an animation may last (default is 60 seconds). A longer animation is sped up to fit. **Heads up:** if you raise the limit, a long animation takes a long time to draw, and its saved SVG takes just as long to watch and can be slow to open in a browser. |


## Saving an SVG animation

```
speed 300
record "squares.svg":
  repeat 4:
    fd 100
    rt 90
```

`record "<name>.svg":` followed by an indented block saves what that block draws as an animated SVG. Open it in any web browser (it plays once; reload to replay). Use `speed` to control how fast it draws, and `wait` to pause between steps.

Use `str(...)` to build the filename from variables. This saves `polygon_100_3.svg`.

```
N = 100
k = 3
record str("polygon_", N, "_", k, ".svg"):
  repeat k:
    fd N
    rt 360 / k
```

When the recorded block has no `wait` pauses, each line drawn at `instant` speed adds 0.05 seconds to the SVG animation before any shortening by `timelimit`.

- **Where is the animation saved?** Go-LoGo saves it next to the program file, or next to the app for a new, unsaved program. Use a full path to save elsewhere. The console shows where each file went.
- **The view:** the picture is fitted to the smallest area that shows every non-white pixel that appears at any time (including shapes erased later, and the turtle if it is visible), plus a small margin, so
  the view never jumps while it plays. White lines don't count towards the size but are still drawn. Use `ht` if you don't want the turtle to take up room.
- Whatever was drawn before the block is part of the picture; `clear` inside the block makes things disappear at that moment.
- `record` only works in Script mode, and blocks can't be nested. If an error stops the program inside a block, what was recorded so far is still saved.
- Go-LoGo shows a file-size warning when an exported SVG exceeds 20 MB. Large SVGs can be slow to open in a browser.

## Building from source

Needs a Rust toolchain (<https://rustup.rs>).

```bash
cargo run --release              # build and start Go-LoGo
cargo test                       # run the tests
./build-release.sh               # the release package for Ubuntu 20.04 and newer, in dist/ (see the script for setup)
```

## License

MIT, see [LICENSE](LICENSE). The release package also has `THIRD-PARTY-LICENSES.txt`, with the licenses of the libraries Go-LoGo is built from.
