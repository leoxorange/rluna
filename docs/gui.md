# Windows on the desktop

Luna programs can open windows, draw in them, and react to the mouse and
the keyboard. Luna draws every pixel itself, so a program looks and works
the same on every system: write it once, and each system only has to give
Luna a window, its events and the shapes of letters. Windows open on
macOS (an AppKit window, whose pixels Metal puts on the screen, with
letters from CoreText) and on Windows (a Win32 window, with letters from
GDI).

Everything here is in the standard library (`src/std/gui.luna`), so a
program uses it without linking anything.

## A first window

```
trail Counter:
    count :: Int = 0

view @s :: Counter -> Array = [
    label ("clicks: " + text s.count),
    button "+1" (\s -> Counter {count = s.count + 1}),
    beside (button "-1" (\s -> Counter {count = s.count - 1}))]

main =
    last = run "Counter" 400 300 (Counter {}) view
    echo last.count
```

`run title width height state view` opens a window and shows it until it
is closed, then gives the last state.

- **The state** is one value that holds everything the window shows: here
  a `Counter`. Luna values never change, so a new state replaces the old
  one.
- **The view** borrows the state (`view @s`) and gives the widgets to show
  for it. It is called again after every change, so the window always
  shows the view of the current state.
- **Listeners** are the functions widgets carry: `button "+1" listener`.
  When something happens to the widget, `run` calls its listener with the
  state, and the listener gives the new state. A listener does not use the
  `s` of the view (it is borrowed, and lambdas cannot keep what is
  borrowed): it gets the state as its own parameter, `\s -> ...`.

`lunac counter.luna -r` builds and runs it. On Windows, a program that
opens windows is built as a Windows GUI program, so no console window
opens next to it when it is started from Explorer; started from a
terminal, `echo` still prints there. `--console` keeps the console. On
macOS, `echo` prints to the terminal it was started from, and the program
shows in the Dock while its window is open; Command-Q and Command-W close
the window (the program gets a "close" event, as with the window's close
button).

## Widgets

They go below each other, 10 pixels apart, from the top left corner.

| widget | what it is | its listener gets |
|---|---|---|
| `label s` | a line of text | |
| `heading s` | a line of large text | |
| `button s on_click` | a button | `(state)` |
| `input value on_text` | a box to type a line in, showing `value` | `(state, text)`, after every change |
| `input value on_text on_enter` | the same, Enter calls `on_enter` | `(state)` |
| `checkbox s checked on_click` | a box, ticked when `checked` | `(state)` |
| `canvas width height paint` | a place to draw: `paint` gets `(canvas, @state)` | |
| `canvas width height paint on_mouse` | one that listens to the mouse too | `(state, kind, x, y)`: kind is "down", "move" or "up" |
| `on_key listener` | not shown: gets every key that goes down | `(state, key)` |
| `every ms listener` | not shown: a timer | `(state)` |

An input and a checkbox show what the state says: the listener keeps the
new text, or the new tick, in the state, and the view shows it again.

```
trail Form:
    name :: String = ""
    agree :: Boolean = false

view @s :: Form -> Array = [
    label ("hello " + s.name),
    input s.name (\s t -> Form {name = t, agree = s.agree}),
    checkbox "I agree" s.agree (\s -> Form {name = copy s.name, agree = !s.agree})]
```

To put a widget elsewhere:

- `beside w` puts `w` to the right of the widget before it, centered on
  that row;
- `place x y w` puts it at `x`, `y`;
- `sized width height w` gives it a size of its own.

The keyboard works too: Tab goes from widget to widget, Enter or Space
clicks the button or the checkbox that has the focus.

**Ending the program.** Closing the window ends `run`. So does a view that
gives no widgets, which is how a listener can end it:

```
view @s :: App -> Array = check s.done:
    true -> [];
    false -> [button "Quit" (\s -> App {done = true}), ...]
```

## Drawing

A canvas is a place to draw. Positions are counted from its top left
corner, in pixels, and may be ints or floats; nothing is drawn outside it.

| function | draws |
|---|---|
| `c.fill color` | the whole canvas |
| `c.rect x y w h color` | a rectangle |
| `c.round_rect x y w h r color` | a rectangle with rounded corners |
| `c.frame x y w h thickness color` | the edges of a rectangle |
| `c.circle x y r color` | a filled circle around `x`, `y` |
| `c.line x0 y0 x1 y1 thickness color` | a line |
| `c.write x y s size color` | the text `s`, `size` pixels high |

`c.width` and `c.height` are its size. Colors come from `rgb r g b` (each
0 to 255), or are one of `black`, `white`, `gray`, `red`, `green`, `blue`,
`yellow`, `orange`, `purple`. `measure s size` is how wide `s` is drawn.

```
paint c @s :: Canvas, App -> Void =
    c.fill white
    loop i in [0..len s.points]:
        c.circle (i * 10) (at s.points i) 3 blue

view @s :: App -> Array = [canvas 300 200 paint]
```

Pixels are counted in ints, so `floor x` and `round x` turn a float into
one. A window has the same size on every screen: on a sharper screen
(a Mac's Retina screen, or Windows set to 150% or 200%), Luna uses more
pixels for each of the
program's, so text and lines are sharp there too.

## Without the framework

A program can also open a window and run a loop of its own:

```
main =
    w = open_window "Paint" 400 300
    c = canvas_of w
    c.fill white
    present w
    loop i in [0..infinite]:
        e = next_event w (-1)
        if e.kind == "close":
            over
        if e.kind == "mouse_down":
            c.circle e.x e.y 5 red
            present w
    close_window w
```

- `open_window title width height` gives a `Window`; `close_window w`
  closes it.
- `canvas_of w` is the whole window, to draw on; `present w` shows what was
  drawn.
- `next_event w timeout` waits for the next event, at most `timeout`
  milliseconds (`-1`: as long as it takes), and gives an `Event`. Its
  `kind` is "close", "mouse_down", "mouse_up", "mouse_move", "wheel",
  "key_down", "key_up", "text", "resize", or "tick" when nothing happened
  in time. Its other fields: `x`, `y`, `button` (1 left, 2 right, 3
  middle), `key` ("a", "enter", "left", "f1", ...), `typed` (the
  character typed, in any language), `delta` (of the wheel: 120 for one
  notch), `width` and `height` (of a resize).
- `gui_depth_rows w.id left top rows` draws an array of scanlines at the
  given logical origin. Each row contains `DepthSpan` records covering
  `[first, last)`. At local column `x`, the largest positive `q + x * dx`
  wins, with ties going to the earliest span. Uncovered pixels retain
  their color. The call respects window clipping and joins all workers
  before returning. See the [CPU renderer](../renderer/viewport/cpu.luna).
- `gui_pixel_address w.id` borrows the writable physical pixel buffer
  for synchronous native image producers. On Windows this is tightly
  packed, top-down BGRA, with four bytes per pixel. Use
  `gui_pixel_width w.id` and `gui_pixel_height w.id` for its extent and
  `gui_pixel_scale` for the DPI scale in percent. This unsafe interface
  bypasses clipping. Finish all writes before `present` or event processing.
  Never free the pointer or retain it across events, resizing or closing.
- On Windows, `gui_d3d_device w.id` borrows the current D3D11 device.
  `gui_present_texture w.id texture` submits a single-sample BGRA8
  texture on that device with the window's physical dimensions.
  Finish external writes and unmap the texture before submission.
  Release owned textures before closing the window. This native path
  bypasses the CPU canvas, so `gui_pixel` sees the last CPU frame.
  On unsupported systems the device is zero and submission returns false.
- `gui_gpu_active w.id` reports hardware presentation. Windows tries
  Direct3D 11 and DXGI and falls back to GDI. Set `LUNA_GUI_SOFTWARE=1`
  to force GDI. macOS uses Metal. Drawing still targets CPU-accessible
  memory and `gui_pixel` reads that same buffer.
- `clock` measures milliseconds. The standard library also provides
  `clock_us` in microseconds for shorter intervals, including in console
  programs. Subtract two readings of the same clock to get elapsed time.

## For now

- A program uses one type of state with `run`: all the listeners of a
  program must take that type.
- Shapes have no transparency and no smooth edges (text has), and there
  are no images, no scrolling, and no text cursor inside an input yet
  (typing adds at the end, Backspace takes the last character away).
- While the user drags the edge of a window, the window shows what it
  showed before, and redraws when the drag ends.
- On macOS, typing goes by the keyboard's layout, but input methods that
  compose characters (Chinese, Japanese) do not work in a window yet.
