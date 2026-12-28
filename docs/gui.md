# Windows on the desktop

Luna programs can open windows, draw in them, and react to the mouse and
the keyboard. Luna draws every pixel itself, so a program looks and works
the same on every system: write it once, and each system only has to give
Luna a window, its events and the shapes of letters. Windows open on
macOS (an AppKit window, whose pixels Metal puts on the screen, with
letters from CoreText) and on Windows (a Win32 window, with letters from
GDI).

The compiler includes four files from `src/std`. Widget constructors live
in `gui_views.luna`, flex containers in `gui_flex.luna` and style options
in `gui_style.luna`. The layout, event and drawing code in `gui.luna`
shares file-private helpers. See [layout and animation examples](../tests/cases/gui_flex.luna)
and [window interaction tests](../tests/cases/window_soft.luna).

![Luna form at 125% display scale with the duration menu open](soft-gui.png)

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

A flat list stacks widgets 10 pixels apart with a 16-pixel margin.
Use `flex`, `row` or `column` for nested layouts.

| widget | what it is | its listener gets |
|---|---|---|
| `label s` | a line of text | |
| `heading s` | a line of large text | |
| `button s on_click` | a button | `(state)` |
| `input value on_text` | a box to type a line in, showing `value` | `(state, text)`, after every change |
| `input value on_text on_enter` | the same, Enter calls `on_enter` | `(state)` |
| `checkbox s checked on_click` | a box, ticked when `checked` | `(state)` |
| `radio s checked on_click` | a single choice in a group | `(state)` |
| `toggle s checked on_click` | a two-position switch | `(state)` |
| `select options index on_select` | a dropdown of strings | `(state, index)`, zero-based |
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

Tab and Shift+Tab move focus. Enter or Space activates buttons and
choices. An input accepts a click to position its caret, Left, Right,
Home, End, Backspace and Delete. Long text scrolls to keep the caret in view.

Radio buttons share a value in the application state. Each button tests
that value and assigns its own index when clicked. A dropdown can bind
to the same value.

```
view @choice :: Int -> Array = [
    column 18 [
        row 20 [
            radio "Light" (choice == 0) (\s -> 0),
            radio "Dark" (choice == 1) (\s -> 1)],
        select ["Light", "Dark"] choice (\s i -> i)]]

main = run "Theme" 360 180 0 view
```

Open a select with a click, Enter, Space or an arrow key. Move the
highlight with the pointer, wheel, arrows, Home, End, Page Up or Page
Down. Click an option or press Enter or Space to commit. Escape, Tab or a
click outside dismisses the menu. An empty list stays closed. An invalid
index displays the placeholder.

## Flex layout

A single flex root fills the window unless explicitly sized. A container
can also appear in a flat list, where it takes the available width.
`row gap children` centers items vertically. `column gap children`
stretches them horizontally. For more control, use `flex settings children`.

```
view @s :: String -> Array = [
    flex (Flex {direction = "column", padding = 24, gap = 18}) [
        heading "Search",
        flex (Flex {gap = 14, align = "center", wrap = true}) [
            grow 1 (input s (\s t -> t)),
            flex_item (FlexItem {shrink = 0}) (button "Clear" (\s -> ""))]]]

main = run "Search" 440 210 "" view
```

| `Flex` field | Default | Behavior |
|---|---|---|
| `direction` | `"row"` | `"row"` distributes width, `"column"` distributes height |
| `padding`, `gap` | 0, 12 | Inner margin and spacing in logical pixels |
| `justify` | `"start"` | Main axis placement with `"start"`, `"center"`, `"end"`, `"space-between"`, `"space-around"` or `"space-evenly"` |
| `align` | `"stretch"` | Cross axis placement with `"start"`, `"center"`, `"end"` or `"stretch"` |
| `wrap` | `false` | Break into lines before distributing free space |
| `panel` | `false` | Paint a raised background behind the children |

`flex_item (FlexItem {grow = 1, shrink = 1, basis = 120, align = "end"}) w`
sets an item's main-axis starting size and cross-axis alignment. By
default the basis comes from the widget, alignment comes from the parent,
and grow and shrink are 0 and 1. Free space is shared by grow weight.
Shortages are shared by shrink weight times basis. `grow 1 w` sets
just the growth weight. In `sized width height w`, zero leaves that
dimension automatic. A fixed cross size bypasses stretch. Timers, key
listeners and `place` children consume no space. Coordinates passed to
`place` are window-relative.

## Style and motion

Use `styled settings widget` to customize a control. For example,
`styled (WidgetStyle {primary = true, radius = 14, duration = 220, easing = "ease-in-out"}) (button "Save" save)`
creates an accent button. `WidgetStyle` also accepts `size` for the font,
`ink` for text, `accent` for the highlight color and `placeholder` for
empty inputs and selects. Colors are integers from `rgb`.

Hover, press, focus and checked state transition over 160 ms by default.
Easing accepts `"linear"`, `"ease-out"` (default) and `"ease-in-out"`.
Pass a final duration in milliseconds to `run` or `run_in` to set the
window default. A widget duration of -1 inherits it, and 0 switches that
widget immediately. A window duration of 0 disables every transition.
Animation frames reuse the layout and stop when the transition finishes.
Animation frames do not trigger `every` callbacks.

Focus and transitions follow widget positions in the flattened view.
Keep the order stable when replacing widgets of the same kind.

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
- `gui_layout widgets width height` returns the positioned widgets for a
  logical viewport. For custom animation, `gui_progress elapsed duration easing`
  gives progress in thousandths. `gui_animate widgets previous focus hover pressed now duration`
  computes the next set of motions. Use `gui_levels motion now easing` to
  sample one motion. Times and durations are in milliseconds.
- `gui_popup widgets target current first height` computes a select menu's
  visible rows and placement. `gui_option_at popup x y` gives the option
  index under a point or -1 outside the menu.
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

## Tables, trees, scrolling and dialogs

Run [views.luna](../samples/views.luna) to explore a file browser with a
tree, a scrollable table and a modal details panel. The state owns the
selection, expansion flags, scroll position and dialog visibility.

- `table headers rows selected on_choose` takes string column titles,
  an array of string rows and a zero-based selected row. Use -1 for none.
  The listener receives the state and the row index.
- `tree nodes selected on_choose` takes a list of `TreeNode` values.
  Each has an integer `id`, a `caption`, `expanded` and `children`.
  Selection and callbacks use the node id. The listener decides when to
  toggle expansion. Both controls support Up, Down, Home, End and Enter.
- `scroll_view height offset on_scroll child` clips one child. Wrap a
  column to scroll multiple widgets. The wheel updates the vertical
  pixel offset through `on_scroll state offset`.
- Append `dialog title width children on_close` after the main widget
  in the top-level array. Tab and pointer events stay in the top dialog.
  Escape or Close calls `on_close state`. Omit the dialog to dismiss it.

## Background work

Start a task in an event handler. Add `on_task job on_done` to the view
while the job is active. The event loop checks it at least once per frame
while responsive and calls `on_done state result` once on the window
thread. Clear the job in the returned state. A zero id is idle. Removing
the listener or closing the window cancels any outstanding delivery.
See the [HTTP client](../samples/http_client.luna) for an example.

## For now

- A program uses one type of state with `run`: all the listeners of a
  program must take that type.
- Rounded rectangles blend their edges into the canvas. Text uses
  ClearType on Windows and CoreText on macOS. Lines and
  standalone circles still use integer rasterization.
- Flex covers the controls above. There is no CSS parser, automatic
  page scrolling or text selection.
- While the user drags the edge of a window, the window shows what it
  showed before, and redraws when the drag ends.
- On macOS, typing goes by the keyboard's layout, but input methods that
  compose characters (Chinese, Japanese) do not work in a window yet.
