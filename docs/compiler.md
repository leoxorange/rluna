# rluna — compiler design notes

`lunac` compiles Luna source (`.luna`) to native executables for

| Target         | Machine code | Executable              | Program depends on        |
|----------------|--------------|-------------------------|---------------------------|
| `linux-x64`    | x86-64       | ELF64 PIE               | glibc 2.34+ and `/lib64/ld-linux-x86-64.so.2` |
| `macos-arm64`  | AArch64      | Mach-O, ad-hoc signed   | `/usr/lib/libSystem.B.dylib` (and `libobjc`, AppKit, Metal, QuartzCore, CoreText, CoreGraphics, CoreFoundation with windows) |
| `windows-x64`  | x86-64       | PE32+ `.exe`            | `kernel32.dll` (and `user32`, `gdi32` with windows) |

It does not use LLVM or any external assembler or linker: it emits machine
code itself and writes the executable directly. By default it compiles for
the system it runs on; `--target=` selects another one (cross-compiling
needs nothing extra).

## Usage

```
lunac hello.luna                    # writes hello (hello.exe on Windows)
lunac hello.luna -o out/hello
lunac hello.luna --emit=ast,ir,asm  # also writes hello.ast, hello.lir, hello.asm
lunac hello.luna --run              # compile, then run
lunac sum.luna -r -- a.txt          # run it with the arguments after `--`
lunac hello.lir                     # compile an IR file directly
lunac hello.luna --target=windows-x64   # writes hello.exe from any system
lunac app.luna --console               # a program with windows keeps its console
```

## Dynamic libraries

Use `--shared` for a self-contained library of explicitly typed scalar
functions. The built-in linkers produce Windows x64 DLLs, macOS arm64
dylibs and Linux x64 shared objects. Use `--export=add,scale` to select public symbols.
Automatic exports skip private functions. Explicitly requesting one fails.

The unsafe `dyn_open`, `dyn_symbol` and `dyn_close` functions wrap the
platform loader. A native call through a function address lowers to
`callptr f64 %address(%x, %y)` for a double result, or uses `i64` or
`void` as appropriate. Callers must match the native signature and
lifetime. See [library examples and ABI limits](libraries.md).

## Numeric code generation

The default executable uses SSE2 on Windows and Linux x64 and NEON on Apple silicon.
Use `--cpu=native` to select the widest supported backend on the build host.
This selects instructions at compile time. Distribute the generic build
when the destination CPU is unknown.

| Option | Packed Float64 values per operation |
| --- | --- |
| `--cpu=scalar` | 1, useful for measuring the effect of vectorization |
| `--cpu=generic` (default) | 2 |
| `--cpu=native` | 2, 4 or 8 depending on the host |
| `--features=avx2` | 4, Windows and Linux x64 |
| `--features=avx512f` | 8, Windows and Linux x64 |

Choose one CPU option. Explicit features allow cross-compilation.
`-r` checks the host before running an explicitly targeted build. Running
an executable directly on an incompatible CPU can fault.

```luna
transform @xs scale bias :: [Float], Float, Float -> [Float] =
    [x * scale + bias | x in @xs]
```

The compiler recognizes unguarded maps over contiguous `[Float]` data.
Alongside `x op k` and `x * k + b`, a single input can feed a tree of
additions, subtractions, multiplications, divisions and square roots.
For example, `[sqrt (x * x + a) / (x + 1.0) | x in @xs]` can run as a
single packed loop. The expression must fit six scratch registers and
at most 48 postfix operations. Equal-length Float arrays also use packed
multiplication for `**`. Filters, reductions and calls that remain after
inlining keep their scalar loops.

For a counted loop over `[0..len xs]`, a primitive `at xs i` in the
direct loop body can become a load once the compiler proves the index
is in range for that exact array. Other indices keep their checks.
The compiler moves invariant arithmetic out of simple loops and can
combine adjacent maps when the intermediate array has no other users.
Short packed loops process two vectors per trip and handle the tail
without reading past the input. Both backends can also pack matching
operations on the first two adjacent Float fields of records when the
loaded values have no other uses. When adjacent comprehensions extract
Float columns from the same borrowed record array, such as `[p.x | p in @ps]`
and `[p.y | p in @ps]`, the compiler can populate both arrays in one
traversal. It preserves the original record layout and skips fusion across
calls, filters or other observable work.

`--fast-math` permits scalar and packed multiply-add contraction. On x64
use it with `--cpu=native` on an FMA-capable host, or explicitly select
`--features=avx2,fma` or `--features=avx512f,fma`. ARM64 supports FMA
with the generic and native modes. Fused operations round once, which
can change comparisons and final results. The default keeps separate
rounding. No general reassociation or approximate division is enabled.

To compare the two loops in [numeric.luna](../benchmarks/numeric.luna),
build the same file with each mode and measure several runs on the same
machine. Each timing is followed by a result to check for numerical changes.

```
lunac benchmarks/numeric.luna --cpu=scalar -o scalar -r
lunac benchmarks/numeric.luna --cpu=native --emit=ir,asm -o native -r
lunac benchmarks/numeric.luna --cpu=native --fast-math -o fused -r
```

### Timing and parallel execution

Subtract two `clock_us` readings to measure elapsed microseconds. The GUI
`clock` still uses milliseconds. Compile a Luna source file with `--profile`
for a tab-separated report on stderr at normal exit. It lists each
executed function's name, call count and inclusive wall time in
microseconds. Nested calls count towards the caller's time, so summing
rows double counts work. Inlined code and time spent waiting for workers
belong to the caller. The runtime and generated workers have no counters.
Use an uninstrumented build for throughput measurements.

`--threads=N` sets a compile-time limit of 1 to 16 tasks per eligible
array map. The default is 4. With 1 the compiler omits the dispatcher.
A map needs at least `max(262144, N * 65536)` elements to launch tasks.
The owner allocates the output and waits for all contiguous slices.
Workers have disjoint writes and perform only numeric operations. The
Windows thread pool and macOS dispatch queue choose how many tasks run
at once. On Linux the caller runs one slice and joins pthreads for the
others. The caller handles any slices it cannot schedule.
The GUI depth pass uses the same task limit for independent groups of eight scanlines. It joins before returning to the caller.
General loops with I/O, shared state or dependencies stay sequential.
Emitted LIR already contains the selected dispatch and profiling code.

[parallel.luna](../benchmarks/parallel.luna) times 48 passes over
1,048,583 elements and prints elapsed microseconds followed by the last
result. Compare that result and the median time from several runs.

```sh
lunac benchmarks/parallel.luna --cpu=native --threads=1 -o serial -r
lunac benchmarks/parallel.luna --cpu=native --threads=4 -o parallel -r
lunac benchmarks/parallel.luna --cpu=native --profile -o timed -r
```

## Pipeline

```
.luna ─lexer─▶ tokens ─parser─▶ AST ─hir─▶ HIR ─typeck─▶ TIR ─lower─▶ LIR ─codegen─▶ machine code ─link─▶ executable
                                                                         ▲
                                                   runtime/core.lir + runtime/<os>.lir
```

Everything up to LIR is the same for every target; `src/target.rs` picks
the backend, the linker and the runtime's OS layer.

| Stage    | File                    | Job                                                            |
|----------|-------------------------|----------------------------------------------------------------|
| lexer    | `src/lexer.rs`          | tokens; newlines are significant outside parentheses           |
| parser   | `src/parser.rs`         | AST (`src/ast.rs`), layout rules below                         |
| driver   | `src/driver.rs`         | runs the stages; reads linked files, joins them into one AST   |
| hir      | `src/hir.rs`            | name resolution, overload groups, `SymbolNotFoundError`        |
| typeck   | `src/typeck.rs`         | type inference and specialization → typed IR (TIR)             |
| ownership| `src/ownership.rs`      | move checking: no value is used after it was moved             |
| consteval| `src/consteval.rs`      | computes constant globals at compile time                      |
| lower    | `src/lower.rs`          | TIR → LIR, value representation, union dispatch, drops         |
| typefns  | `src/typefns.rs`        | per-type LIR functions: free, copy, print, compare             |
| lir      | `src/lir/`              | IR data structures, printer, parser, verifier, optimizations   |
| codegen  | `src/codegen/aarch64/`  | LIR → AArch64 machine code (Apple arm64 calling convention)    |
|          | `src/codegen/x86_64/`   | LIR → x86-64 machine code (Windows x64 and System V ABIs)     |
| link     | `src/link/macho.rs`     | Mach-O writer: segments, dyld binding, ad-hoc code signature   |
|          | `src/link/elf.rs`       | ELF64 executables and shared objects |
|          | `src/link/pe.rs`        | PE32+ writer: sections, import table, relocations              |
| std      | `src/std/`              | the standard library, in Luna (`std.luna`, `stdd.luna`: sorting and maps, `gui.luna`: windows) and the opt-in [math module](math.md) |
| runtime  | `src/runtime/core.lir`  | printing, strings, allocation, runtime type errors — in LIR    |
|          | `src/runtime/gui.lir`   | windows: drawing, events, scaling — the same on every system   |
|          | `src/runtime/<os>.lir`  | entry point, write, exit and memory for `macos` / `windows`    |

## Language decisions

These are choices made where `readme.md` leaves room; they are easy to revisit.

- **Layout.** A top-level definition starts in column 1 with
  `name params... =` or `name params... ::`. Its body runs until the next
  definition starts. An *indented* `name = expr` line inside a body is a
  binding; any other line is an expression. The last line is the result.
- **Variables.** Parameters and locals are variables. `x = expr` gives `x`
  its first value or, if `x` is visible already, a new one (freeing the old
  value), so variables are mutable. The type can change: after `x = 5` then
  `x = "s"`, `x` is a string.
- **Loops.** `loop x in [a..b]:` runs the lines below it that are indented
  further than `loop` for `x` = a, a + 1, …, b - 1 (none if `b <= a`). The
  bounds are ints, evaluated once. The loop variable is always an int: it
  can be given other ints (`x = 40`), but giving it any other type is a
  `TypeError`, and each iteration still starts with the next value of the
  range. `x` and the variables first bound in the
  body exist only inside the body, and are new in every iteration; a
  variable from outside that the body updates keeps its value across
  iterations and after the loop. Its type is the union of its types before
  the loop and at the end of the body (and may not mix in `void`). A loop
  over an array or a string takes it (`loop x in a:`, see Ownership), or
  borrows it with `@` (`loop x in @a:`).
- **`over` and `jump`** end the innermost loop (`break`) or its current
  round (`continue`), from anywhere in the body, including `check` arms and
  `if` blocks. They are expressions of type never, like `ret`. `hir`
  rejects them outside a loop, and a list comprehension counts as outside
  (`loop_depth` starts again from 0 in it). What the carried variables hold
  at an `over` or a `jump` reaches the top of the loop or its end, so typeck
  joins those types into the loop's widening too (`Ctx::loop_exits`).
- **Lazy sequences.** A direct loop over `[a..infinite]` still counts up to
  the exclusive bound `i64::MAX` without allocating a sequence. As a value,
  this range and the finite `lazy_range a b` use `rt.lazy_range`. A
  comprehension with any sequence source returns a `Sequence` with a
  statically inferred element type. Ordinary finite ranges remain arrays.
  `src/lower.rs` emits a pull function and matching copy and drop
  functions for each generator. Its frame owns the source, position and
  captured snapshots, plus a child cursor for nested generators and a byte
  offset for strings when needed. `next(ctx, out) -> i1` skips rejected
  inputs and writes one owned result on success. An active child resumes
  before its parent advances. Dropping the frame releases unfinished work.
  Borrowed traversals copy the cursor and recompute results on demand.
  `rt.sequence_prefix` grows an array with `rt.vec_push`, stopping as soon
  as it has enough elements or the source ends.
- **Top level** holds only definitions; executable code goes in `main`
  (`main = ...`, no arguments, required).
- **Application** binds tighter than operators (`sum a 9 + 1` is
  `(sum a 9) + 1`, and `x + sum xs` is `x + (sum xs)`). `echo` is a
  function of the standard library like any other, taking one argument: a
  name or literal, a call (`echo sum xs`, by the call chains below), or
  anything else in parentheses. `echo 5 > 6` means `(echo 5) > 6`, a type
  error.
- **Call chains.** When a call has more arguments than any definition of
  the function takes, they are grouped by how many each function accepts,
  reading left to right: `echo sum xs` is `echo (sum xs)`, `head tail a` is
  `head (tail a)`, and `add double 1 3` is `add (double 1) 3`. A trail's
  name with braces after it (`echo Fruit {...}`) is one value. If no
  grouping fits and an argument names nothing (`echo zz.f 1`), that is the
  error reported. A call whose
  arguments already fit is never regrouped (`f g x` with a two-parameter `f`
  passes `g` and `x`), and a call that can be grouped in more than one way
  is an error asking for parentheses. (This is not currying: Luna has no
  partial application, so the grouping comes from the functions' parameter
  counts, which name resolution knows.)
- **`check`** compares the scrutinee with each pattern using `==`, top to
  bottom. `else` is required unless the scrutinee is a `boolean` and both
  `true` and `false` are covered. Like a loop body, the arms go on the
  following lines, each on its own line, indented further than the line
  with `check`, separated by `;`:

  ```
  test _ = check _:
      1 -> echo "success";
      else -> test (pred _)
  ```

  A `check` can be nested in an arm (its arms indented further still) or
  sit inside parentheses (`echo (check n:` … `)`). The last arm of a check
  has no `;`, nested ones too: after an arm that ends with a nested check,
  a line in the column of this check's arms is its next arm, with no `;`
  needed (`ends_in_check`). A `;` after a nested check's `else` arm is
  still accepted and left for the enclosing check, so older code parses;
  one after any other last arm is an error that says so.
- **`if cond:`** runs the block below it (indented further than the line
  with `if`), or the block of `else:`, which is lined up with that line;
  `else if` is an `else` whose block is another `if`. `hir` turns it into
  `check cond: true -> block; else -> block (or void)` with `is_if` set,
  so typeck requires a boolean condition and errors name the `if`. A
  block (`HExprKind::Block`) is a scope like a loop body: its value is its
  last expression's, which always moves out (as an arm's does), and its
  own variables (`inner`) are dropped when it ends. A statement with a
  block (`loop`, `if`) ends where the block does, at the start of a line.
  In brackets the lexer gives no newline tokens, so inside a block
  `Parser::lines` makes a token that starts a line end the expression
  before it, and a `)` ends the block.
- **Carried variables.** An arm of a `check` (a block, in practice) may
  give a variable from outside a new value. `hir` lists them
  (`Check::carried`), typeck checks every arm from the types before the
  `check` and gives each such variable the union of what the arms leave
  in it, and lowering passes them to the merge block as block parameters,
  converted to that type (`carry`), like the variables a loop updates. A
  variable checked for void is not narrowed in arms that may give it a
  new value. A variable that can only be void is `never` in the arms for
  other values, which are then never reached (`check a: void -> 0; else ->
  len a` with `a` void). An `if` in a list comprehension cannot give a variable a new
  value: nothing carries from one element to the next.
- **Numbers.** `5` is an `int` (64-bit), `5.0`/`1e3` are `float` (64-bit).
  `int op int` stays `int` for `+ - *`; `/` always produces a `float`
  (`7 / 2` is `3.5`). Mixed `int`/`float` arithmetic gives `float`.
- **Operators.** `+ - * / %`, unary `-` and `!` (on a boolean; typeck makes
  `!b` the `b != true`), `== != < <= > >=`, `:?`, and `&&` / `||`
  on booleans (below the comparisons, `&&` first; `hir` makes `a && b` the
  `check a: true -> b; false -> false`, and `a || b` the `check a: true ->
  true; false -> b`, so the right side runs only when needed and gets a
  `check`'s handling of moves and drops). `+` also joins
  two strings. Strings compare lexicographically. Arrays add `++` (between
  comparisons and `+`), `!!` (just below function application) and `**`
  (with `*` and `/`), and compare with `==` element by element.
- **`x :? T`** (with the comparisons, and not chained with them) is
  true when `x` follows the trail `T`, like Java's `instanceof`. `T` is
  written as in a signature, and `hir` resolves it the same way (a type
  and maybe a bound, see `bound_of`). typeck splits the type of `x` into
  its kinds and decides for each whether it passes, as an argument for a
  parameter declared `T` would (`accepts`, `follows_bound`): an array by
  its element type, a value of a trail by its trail's `follows`. The
  result, `TExprKind::Is(x, passes)`, is a constant when every kind or no
  kind passes, and otherwise a test of the box's tag (`tag_in`), since
  only a union's kind is unknown while compiling. It reads `x` (it is not
  moved) and does not narrow it in a `check`.
- **`a % b`** (with `*` and `/`) takes two `int`s and gives an `int`: the
  remainder with the sign of `b` (floored, like Haskell's `mod`), so
  `-7 % 3` is 2. Lowering calls `rt.mod`, which stops the program on
  `x % 0` (`ZeroDivisionError`; x86-64 would trap, and arm64 give `x`) and
  gives 0 for `x % -1` without dividing, because x86-64 traps on
  `i64::MIN / -1`. consteval computes the same (`floored_mod`) and leaves
  `x % 0` to run time. A float operand is an error.
- **`a ** b`** multiplies two arrays of numbers element by element and
  gives a new array as long as the longer one, whose extra elements are kept
  as they are: `[1, 2, 3] ** [4, 5]` is `[4, 10, 3]`. Like `++`, it takes
  both operands (`copy a ** b` keeps `a`). Each
  element is what `*` gives for its pair (`int` with `float` gives `float`),
  so `[1.5, 2.0] ** [2, 2, 2]` is `[3.0, 4.0, 2]`, of type `[numeric]`.
- **`echo`** prints any value followed by a newline: in `std.luna` it is
  `print (text x)` and `print "\n"` (a string is printed as it is). Floats print in Python
  style with up to 15 significant digits (`3.5`, `66.0`, `1e-05`, `1e+20`,
  `infinite`); `void` prints as `void`; arrays as `[1, 2, 3]`, with strings
  in quotes inside them (`["a", "b"]`).
- **`void`** is the one "nothing" value (`void` in code). A function or
  `check` whose branches give a value or void has a *maybe* type such as
  `int?`, found automatically (`head [] = void` with `head (x:xs) = x`).
  Nothing flows through operators: `int? + 1` is `int?`, and `echo` prints
  `void`. Where a real value is needed (a parameter that does not accept
  void, a range bound, a declared return type), a maybe value is a compile
  error until the void case is handled, with a `check` that has a
  `void ->` arm (or `else`). In the other arms of a `check` on a variable,
  the variable has the plain type: in `check x: void -> 0; else -> f x`,
  `x` is an `int`. `void ->` matches only void. A signature or a field
  can write a maybe type as `T?` after an embedded trail (`-> Int?`,
  `x :: [String]?`), which is `T ∪ void` (`hir::resolve_ty`). After a
  trail of the program (`Fruit?`) it is an error for now: such a
  parameter takes the trails that follow it (a bound), and bounds do not
  include void yet.
- **Constants.** `PI` and `infinite` are built-in floats and cannot be
  redefined; `-infinite` is `-` applied to `infinite`.
- **Constant globals.** A global without arguments (other than `main`) whose
  evaluation has no side effect is computed by the compiler, and its uses
  become constants: `foo = "he" + "llo"` is the literal `"hello"`. A global
  with a side effect, such as `banner = echo "welcome"`, stays a function
  and runs at every use. So does one that hits a runtime error, or needs
  more than 1000 nested calls or a million steps to compute.
- **Arrays.** `[1, 2, 3]`; all elements have the same type (`[int]`), or
  that type and void (`[int?]`, as in `[void, 2]`). `[a..b]` is the ints a … b-1 (`[0..5]`).
  `[x * 2 | x in source]` builds an array from a range, an array or a
  string, eagerly. Arrays are immutable: `a ++ b` builds a new array, and
  the elements of both move into it. Since `a` is owned, the new array is
  `a` itself when its block has room for `b`'s elements (`rt.array_room`
  reads the room from the allocator header), and otherwise a new block
  twice as large (`rt.array_reserve`), so `x = x ++ [v]` in a loop copies
  each element O(1) times on average. (Only when `a`'s elements need no
  conversion to the result's element type.) `a !! i` is element `i` itself, still
  in `a` (a copy if it is a number), or void if `i` is out of range. A string is a sequence of characters
  (Unicode code points, not bytes): `"héllo" !! 1` is `"é"`.
- **Primitives.** Only a few functions need the machine: `len`, `slice
  from to` and `at i` of strings and arrays, `arrange @order` of arrays
  (the elements moved into the order of the positions in `order`, by
  `rt.array_arrange`, which checks that every position appears exactly
  once, since an element moved twice would be freed twice; the only one
  that takes the value instead of borrowing it, `driver::TAKES_THE_VALUE`),
  `copy` of the Copy trail and
  `text` of Any (what `echo` prints). `std.luna` declares them as `native`
  functions of those trails (`native len :: Int` in `trail Array`), and
  the driver turns each into a definition of its own taking the value
  first, borrowed (`len @self :: Array -> Int`, `driver::intrinsics`), so a
  call chooses between the string and the array one like between any
  overloads. Their result may be `Self` (the value's type: `slice`) or
  `Element` (`at`; a string's elements are strings), which typeck gives
  each instance. `hir::Native::Intrinsic` marks them; lowering writes their
  bodies (`FnLower::intrinsic`: the runtime does the strings, typefns copy
  an array's elements), and `consteval` computes them. `slice` keeps its
  positions inside the value; `at` stops the program with an `IndexError`
  (`rt.index_error`) outside it.
- **`head`, `tail`, `init`, `last`, `reverse`** are written in Luna on top
  of them (`head @a :: Iterable? = copy (a !! 0)`): they borrow their
  argument and give copies, so its elements must follow Copy, and give void
  for an empty or void value. A program that defines a function with the
  same name uses its own instead.
- **Standard library.** `src/std/` holds it, in Luna (the embedded
  trails too, see Trails) and compiled
  together with every program (only what a program uses reaches its
  executable): `abs max min sum product average maximum minimum contains
  count index_of remove take drop flatten is_empty join split repeat
  lines to_int to_float echo head tail init last reverse`, the functions
  that take functions `map filter fold any all find`, `sort sort_by
  sort_order` (a stable merge sort of positions in rounds of doubling
  width, then `arrange`), the primitives
  above, and the native `read_line read_all print concat args read_file
  write_file exit` (see Native functions). A program that defines a name the library defines uses its own
  definitions instead; the library keeps calling its own (they are renamed
  to `std.name`, which no program can write). Library functions that only
  read an array or a string borrow it (`sum @a`); those that build their
  result from its elements take it (`take`, `drop`, `flatten`, `remove`,
  `maximum`, `minimum`). Errors inside the
  library point into `std.luna`: every file gets its own range of byte
  offsets (`diag::Sources`), so a span tells which file it is in.
- **Native functions.** `native read_line :: String?` declares a function
  by its signature alone; the runtime function of the same name
  (`rt.read_line`, in `runtime/core.lir`) gives it. Every parameter's
  trail and the result's must be written, and the parameters cannot be
  patterns. Only `std.luna` may declare them (the driver refuses them in
  a program's files). `hir::Native::Runtime` names the runtime function;
  typeck gives an instance the declared result without checking a body,
  and lowering writes the instance as one call of that function with the
  parameters as they are represented (`FnLower::native`), so the runtime
  receives a string as its pointer and returns a `String?` as a box.
  String parameters are borrowed (`print @s`): the runtime never frees
  them. A native call is never a constant (`consteval` stops at it,
  except at `concat`, which only joins strings), so
  `name = read_line` stays a function that reads a line at every use.
- **Input.** `read_line` and `read_all` read stdin through a 4 KiB buffer
  (`rt.inbuf`, `rt.in_fill`); before reading, stdout is flushed, so a
  prompt printed with `print` shows first. `read_line` drops the `\n` and
  a `\r` before it, and is void only when the input ends before any byte
  of a line. `read_file` gives void when the file cannot be opened or a
  read fails (a folder on macOS); strings are built with `rt.sb_begin` and
  `rt.sb_append`, which `x.textualize` uses too.
- **List comprehensions** take clauses after `|`: generators and
  conditions, starting with a generator. `[x | x in a, x > 0]` keeps the
  elements for which every condition (a `boolean`) is true. With several
  generators, each runs once for every element of the ones before it and can
  use their variables: `[y | part in a, y in part]` flattens,
  `[x * y | x in a, y in b]` is a cross product. Like a loop, a generator
  takes what it goes through, or borrows it with `@` (`x in @a`). The first
  generator's source is evaluated once; a later one's once per element of
  the generator before it, so it may only move that generator's variables
  (`part` in `y in part`). The body may only move the
  last generator's variables (the others are reused). For eager arrays,
  one generator without a position allows allocation up front. Other
  eager results grow in a buffer that doubles (`rt.vec_push`).
- **Positions.** `loop i, x in a:` and `[… | i, x in a]` name each
  element's position (0, 1, …) along with the element: the character
  position for a string, the index for a range. The position is an int and
  stays one. This is how to work with positions without `!!`, whose result is
  a maybe value: `take n a = [x | i, x in a, i < n]`.
- **Array patterns.** A parameter `(x:xs)` takes an array of at least one
  element apart (`(x:y:xs)`: at least two); `[]` matches an empty array.
  Definitions with patterns are alternatives tried top to bottom (see
  Overloads), with the length tested at run time. The function owns the
  array, so its elements are moved into `x` and `xs` without copying, and
  `xs` is the rest of the same block (`rt.array_rest`): it starts k slots
  later, its length goes in the slot of element k-1 and an allocator
  header in the slot before, `-1 - n`, saying that the block starts n words
  earlier (counted from the block, for the rest of a rest), which
  `rt.free` follows; `rt.array_room` sees no room in it, so appending to a
  rest copies it once. A recursion over `(x:xs)` is O(1) per step. A
  group with `(x:xs)` but nothing for `[]` gets a warning: calling it with an
  empty array stops the program.
- **`ret value`** (or bare `ret`) leaves the function early, from anywhere,
  including inside loops and `check` arms; its value joins the function's
  result type (a bare `ret` adds void). It cannot be used inside a list
  comprehension.
- **Tail calls.** A call whose value is the function's result is in tail
  position: the last expression, a `ret` value, and inside those the arms
  of a `check` (so the right side of `&&` / `||`) and the last expression
  of a block. Only a call giving exactly the function's result type counts,
  since no conversion may follow it. If it calls the same instance (a
  `Call`, or the case of a `Dispatch` that is this definition), lowering
  drops everything the function owns, as `ret` would, and jumps back to the
  `restart` block at the top of the body, whose parameters are the
  function's (`lower::tail_calls`, `reuses_frame`). A borrowed argument must
  outlive the frame, so it must be a number, a string literal, or a `@`
  parameter of this function (or a part of one) that the body never gives a
  new value, already of the parameter's type.
  Before stack guards are inserted, `lir::tail::merge` finds strongly
  connected components of direct tail calls. The result must reach the
  return unchanged, possibly through empty join blocks. A pending drop or
  stack allocation in the caller prevents the rewrite. Each component
  becomes a single LIR function. Wrappers select the initial entry once.
  Within the group, jumps pass arguments as block parameters, even across
  different signatures. Remaining recursive calls keep their stack guards.
- **Stack overflow.** A function that can call itself again, directly or
  through others (a cycle in the LIR call graph, `lower::guard_recursion`),
  first compares the address of a slot in its frame with `rt.stack_limit`
  and calls `rt.stack_overflow` below it, which prints `StackOverflowError:
  the calls of `f` went too deep …` and exits with 1. Other functions are
  bounded in depth and pay nothing. `rt.start` sets the limit 256 KB above
  the end of the stack, leaving room to print the error: on macOS and Linux the stack
  is `RLIMIT_STACK` (8 MB if unlimited) below `rt.start`'s frame, on Windows
  `GetCurrentThreadStackLimits` gives it.
- **Redefinition.** A later definition with the same name, arity and
  parameter types replaces the earlier one (with a warning). Definitions that
  differ in arity or parameter types are overloads.

## Multiple files

A program can be several files. The file given to `lunac` is the main
file; `| path` lines at the top of a file link others (see the readme):

- `| entity/try > try` links `entity/try.luna`, whose definitions are then
  written `try.pred` (without `>`, the name is the path's last part).
  `| entity` means `entity.luna`, or `entity/entity.luna` for a folder of
  the same name (both existing is an error).
- `| entity#pred, next > p, n` links only `pred` and `next`, written without
  a prefix, here under the names `p` and `n`.
- Paths always start at the main file's folder, also in linked files. Each
  file is read once, so files may link each other in any way, cycles
  included.

**File visibility.** The parser treats the first underscore in a function
or method declaration as a private marker. It stores the bare callable
name and a visibility flag. All definitions in an overload group must agree.
A file resolves its own `_helper` as `helper`. Both selective links and
qualified names use `hir::FileExports`, which only supplies public symbols.
The private names are kept separately for diagnostics. Files in the standard
prelude also have independent private scopes. The driver assigns a private
prelude function the internal symbol `std$<file>.<name>`. For example,
sequence indexing uses `std$std.sequence_get` even when the application
defines its own `sequence_get`. A private native wrapper keeps the runtime
symbol `rt.<name>`. The shared sorting and map comparison lives with both
callers in `stdd.luna`.

The lexer reads `et.pred` as one name, and a `#` right after the path of a
link line as `#` (anywhere else it starts a comment).

**How it works.** The driver reads all the files first, following the links
(`driver::frontend_files`; the file system is behind a `Loader`, so tests
use files in memory). Then it joins their definitions into one program,
where every file but the main one names its definitions after the file:
`pred` in `entity/try.luna` becomes `entity/try.pred`, a name no program can
write (`/` is division), so files never clash. Each file also gets a table,
`hir::FileNames`, of what its names mean:

- its own definitions;
- the files it links whole (`et` → the definitions of `entity/entity.luna`);
- the definitions it links by name;
- in a linked file, the main file's definitions are hidden: their names
  mean the standard library's function of that name,
  if there is one, and are otherwise unknown;
- every other name is looked up as before (the library).

Name resolution (`hir`) looks every global name up in the table of the
file the definition came from (`Def::file`). Method lookup happens during
type checking, so functions and lambdas retain their source file ID.
Private methods keep their original file ID through inheritance. Ownership
and lowering see one program.
Symbols in LIR use `.` for `/` (`entity.try.pred`). Every file has its own
range of byte offsets (`diag::Sources`), so errors point into the right
file.

## Ownership

Every value has exactly one owner: the local variable or parameter that
holds it. The design follows Rust: values move by default, borrowing is
marked, and nothing is copied unless the program asks.

- **Moves.** Binding (`y = x`), passing an argument (`f x`), returning (the
  last expression, `ret`), putting a value in an array (`[x]`), the result
  of a `check` arm, and the operations that build something new out of a
  value's parts: `a ++ b`, `a ** b`, and a
  loop or list comprehension going through `a`. The old name is invalid
  afterwards, and using it is an `OwnershipError`. Moving copies nothing:
  the new owner gets the same object. A `check` arm always moves, even
  inside `echo (check ...)`, as with Rust's `if`. `id a = a` is fine: the
  callee owns its parameter and returns it, and `wrap a = [a]` gives the
  caller one value, the array, which owns `a`.
- **Borrows.** Operators that compute a new value (`+`, `==`, …), the
  primitives (`len`, `copy`, …) and the library's `echo`, `head`, …, the scrutinee and patterns of `check`, a parameter marked
  `@` (`sum @a = …`), and a loop or comprehension over `@a`. The owner keeps
  its value. Borrowing copies nothing either.
- **Borrowed values** cannot be given away, because they still belong to
  someone else: a `@` parameter inside its function, the variable of a loop
  over `@a`, and the elements `a !! i`, which are the
  elements themselves, still inside `a`. They can be read, and lent on to
  another `@` parameter (`total @a = sum a`). To keep one, the program asks
  for a copy: `copy a`, `copy (a !! 0)` (or `head a`). A borrowed parameter or loop
  variable cannot get a new value either (it is immutable).
- **`Copy` types.** `int`, `float`, `boolean`, `void`, and unions of them
  (`numeric`, `int?`) are copied where other values move, so the old name
  stays valid and a borrowed one can be given away. Copying one costs no
  more than moving it (`Ty::is_copy`). Strings and arrays (and unions with
  them) are never copied implicitly. This is the built-in `Copy` trail;
  user-defined types and trails are planned.
- **Overloads.** All definitions with the same name and number of
  parameters must borrow the same ones: a call cannot tell in advance which
  definition it reaches, yet it must know whether its arguments move.
- **While borrowed.** An owner cannot be moved, or given a new value (which
  frees the old one), while something borrowed from it is in use: `f (a !!
  0) a` with `f @x y` is an error (the second argument would move `a` while
  `f` reads its element), and so is `a == g a`, or `a = …` in the body of
  `loop x in @a`. The checker keeps the owners borrowed by the operands of
  the operation being evaluated (and by enclosing loops over `@a`) on a
  list, which each operation truncates when it is done.
- **New values.** `x = …` makes `x` usable again after a move, and frees
  the value `x` still held, if any.
- **Branches.** After a `check` or an `if`, a name counts as moved if any
  arm or block moved it (those that leave the function with `ret` do not
  count), and has a value again only if every one gave it one.
- **Loops.** A loop body must leave every outside variable as it found it:
  moving `s` inside the body is an error unless `s` gets a new value before
  the body ends (otherwise the next iteration would find it empty), and
  before every `jump` or `over` (the round ends there too), and a
  variable moved before the loop cannot get a value inside it (whether it
  held one afterwards would depend on how often the loop ran). So the state
  after a loop never depends on the number of iterations. What a loop goes
  through is evaluated once, before the loop, so `loop x in a` moves `a`
  for good.
- Arguments are evaluated left to right, so `f x x` moves `x` and then uses
  it: an error for strings, fine for ints.
- A call with an argument that never gives a value (`at ys 0` on an empty
  array, a `ret`) is never reached (`TExprKind::Diverge`): its arguments
  are only read, so a borrowed one is not given away.

Because copying depends on the type, the check runs per specialized
instance, after type checking. Like type errors, ownership errors are only
found in functions reachable from `main`.

**Drops.** Lowering frees every heap value exactly once, with no reference
counts or runtime flags:

- an owner (parameter or local) that still holds its value when the
  function ends is dropped there; a moved value is dropped by its new owner;
  a `@` parameter is never dropped by the callee;
- a temporary that is only read (`echo (a + b)`, an operand, a `check`
  scrutinee, a borrowed argument) is dropped right after that read; a
  discarded statement value is dropped at once;
- a borrowed value (`TExpr::is_borrowed`) is never dropped by its reader.
  `a !! i` on an array of strings or arrays gives the
  element itself (boxed on the stack if the result is a maybe type), so a
  temporary array it comes from (`echo (f x !! 0)`) must outlive the
  element: its drop is *pending* until the reader is done (`release`);
- a loop that owns what it goes through moves each element out into the
  variable and leaves an immortal placeholder in the slot (the empty object
  `{ len 0 }` for strings and arrays, the void box for boxes); at the end
  only the array itself is freed;
- `ret` drops the owners, and every pending value: a loop's source, a
  `check`'s scrutinee, an array whose element is in use. Thanks to the
  placeholders, dropping a half-consumed source frees exactly the elements
  not taken yet;
- `over` and `jump` drop the body's own variables and the values that
  became pending inside the body, then jump to the loop's end (whose block
  takes the carried variables, like the header) or to its header. A loop
  that owns an array and has an `over` frees it whole at the end, since
  elements may be left in it;
- while an operand that may leave (`ret`, `over`, `jump` inside) is being
  evaluated, the values of the operands before it are pending too
  (`FnLower::operands`), so `["x"] ++ (check …: … -> jump)` frees `["x"]`
  on the way out;
- when only some `check` arms move an owner, the other arms drop it before
  joining, so every path leaves the same owners behind;
- unboxing an owned value (`numeric` → `int`) frees the box; unboxing a
  borrowed one only reads it.

Dropping a string calls `rt.free`; arrays and boxes get a drop function
per type (`typefns`), which frees what they own and then themselves. The
runtime counts live objects (`rt.live`); the `no_leaks` test runs every
test program and checks the count is 0 at exit.

## Trails

A trail the program defines is a record: named fields, each with a trail
and maybe a default, and functions (see the readme). Implemented: fields,
values, field reads, defaults, recursive fields, `copy`, trails in linked
files, `follow` (of `Show`, `Copy`, `Compare`, `Numeric` and the program's
trails), `textualize` and `echo`, trails in signatures, functions of
trails, and the operators of `Compare` and `Numeric`.

- **Types.** A record is the seventh kind (`Kind::Record`, runtime tag 7),
  and a `Ty` with that kind names its trail (`Ty::trail`, the global name:
  `Fruit`, or `food.Fruit` from a linked file). A type holds at most one
  trail; joining two (an array of both, a `check` giving either) is an error
  (`Ty::clashes`, `typeck::join`). Type names print capitalized (`Int`,
  `[String]`, `Fruit?`), and annotations accept both `Int` and `int`.
- **Values.** `Fruit {name = "kiwi"}` parses as a call of `Fruit` with a
  record argument, which `hir` turns into `HExprKind::Construct`. A bare
  `{...}` gets its trail from what `hir` expects there: the declared result
  of the function (for its last expression, `ret`, and through `check` arms
  and array elements), the declared trail of a parameter (when every
  definition with that many parameters agrees), or a field's.
- **Defaults** become functions of the fields they use, which they
  borrow: `textualize = copy name` in `Fruit` is `Fruit$textualize @name`
  (`$` keeps these names unwritable). Which fields a default uses is found
  before any function body is resolved, by resolving the default once with
  all the other fields visible (`used_locals`). A construction evaluates
  the fields given, in the order written, into variables of its own
  (`#name`), then the defaults of the others, each once the fields it uses
  have values (defaults that use each other are an error unless one is
  given), and the record takes all the variables. A field declared without
  a trail has the type its default gives, found during the fixpoint like a
  return type (`Checker::field_ty`).
- **follow.** A trail's fields are those of the trails it follows (in
  order, a field from two of them once), then its own; a field it declares
  again replaces the inherited one, at its own place, keeping the inherited
  trail (`build_trail`). `HTrail::follows` lists everything a trail
  follows, through other trails too, and itself.
- **The embedded trails** are declared in `std.luna`, like any trail:
  `Show` asks for `textualize :: String`, `Compare` for `compare @other ::
  Self -> Int`, `Numeric` (following Show and Compare) for `add`, `sub`,
  `mul`, `div`; `Copy`, `Any` and `Iterable` ask for nothing. They are
  library trails (`ast::Trail::library`): programs cannot define them
  again or make values of them. `std.luna` also declares what the embedded
  values follow (`trail Int follow Numeric, Copy:`); those declarations
  become `Hir::embedded` (per kind, with everything followed through
  other trails), which `Checker::follows` reads. The embedded values get
  their functions from the compiler: their operators are the built-in
  ones, so ints and floats keep mixing.
- **Trails in signatures** are bounds: a parameter `:: Fruit` takes any
  record whose trail follows Fruit, and `:: Show`, `:: Compare`, `::
  Numeric` also the embedded values that follow them (`hir::accepts`).
  Only records and arrays are checked against the bound
  (`Checker::follows_bound`); the other embedded values are settled by the
  accepted type, with a run-time check where the type cannot tell, as
  before trails (`:: Numeric` given an `Int|String`). The function is
  compiled for each trail it gets, like any function, so no value carries
  its trail at run time. A declared result `-> Fruit` is a bound too. A
  field or an array declared with `Fruit` holds exactly Fruits.
- **Show.** `echo` prints a value whose trail follows Show as its
  `textualize` field. `x.textualize` on an embedded value is
  `TExprKind::Textualize`: what `echo` would print, printed into a new
  string. The runtime's `rt.out` hands every piece of output to
  `rt.out_hook`, which `lower` writes for each program: in a program that
  uses `textualize` it sends the output to the string being built
  (`rt.capture_begin` / `rt.capture_end`), and in any other it does
  nothing, so those programs do not carry the capture code.
- **Recursive fields.** A field whose trail leads back to its own trail
  (directly or through other fields) may be void: its type becomes `T?`,
  and it is void when not given.
- **Fields.** `t.name` is one name token; `hir` reads the part before the
  first `.` as a variable, a linked file, or a global, in that order, and
  the rest as fields. After a bracket, `.name` is a token of its own
  (`(buy 6).name`). Like `head`, a field read gives the field itself, still
  in the record (`TExpr::is_borrowed`), unless it is a number; keeping it
  needs `copy`. On a value that may be void, a field read gives void.
  (`!!` on a value of a trail is an error pointing to `.`: `!!` reads by
  position.)
- **Copy.** `copy x` needs every trail in `x`'s type to follow Copy, and a
  trail that follows Copy needs its fields to follow it too
  (`Checker::copyable`). The copy is field by field (`typefns`).
- **Functions of trails.** `describe n = ...` in `trail Fruit` becomes the
  function `Fruit$describe #self n`, whose first parameter is the value,
  borrowed, with the bound `Fruit` (so a trail that follows Fruit gets its
  own instance). In its body, the trail's fields are fields of `#self`, and
  its functions are calls on `#self` (`Resolver::member`). `t.describe 1`
  and `(e).describe 1` are `HExprKind::MethodCall`; typeck finds the
  function in the receiver's trail (`HTrail::methods`, inherited ones
  too) and calls it with the receiver as the first argument
  (`Checker::method_of`, `call_typed`). `Self` in a signature is the
  trail, as a bound. A function without a body is asked for: the trails
  that follow give it, and a trail that leaves one out has no values
  (`construct` refuses).
- A function of a trail is a function group like any other, so it can
  have several definitions (tried top to bottom, agreeing on `@` for each
  number of parameters: `HMethod::shapes`), patterns, and call chains (by
  the numbers of arguments the trails' functions of that name take). A
  follower's own definitions are tried before the inherited ones: its
  group lists them first, then the inherited group (`HMethod::then`).
- **Compare and Numeric.** Following Compare asks for `compare @other ::
  Self -> Int`, and Numeric for `add`, `sub`, `mul`, `div` (each `@other ::
  Self -> Self`), plus Compare and Show. The parameter must be borrowed,
  because operators only read their operands. On two values of the same
  trail, `a < b` is typed as `a.compare b < 0` and `a + b` as `a.add b`
  (`Checker::trail_operator`). `a % b` is `a.mod b`, which Numeric
  does not ask for: a trail without a `mod` cannot use `%`. A `check`
  pattern that is a value of a trail matches when `compare` gives 0
  (`TExprKind::Check::compares`).
- **Not yet.** `echo` prints the name of a trail that does not follow Show,
  without a warning (`text` is called inside the library, whose warnings
  are not shown). A `check` narrows only variables, not fields: checking
  `node.next` for void does not make it a `Node` in the other arms. The
  library's `sum`, `product`, `average` and `abs` start from 0 or 1, so a
  program's Numeric trails cannot use them (a trail cannot be asked for a
  zero without a value of it).

**Representation.** A record is `{ fields... }`, 8 bytes per field in the
trail's order, allocated with `rt.alloc` (`typefns::new_record`). The
static type always says which trail it is, so the record has no tag of its
own; inside a union it is boxed with tag 7. `typefns` writes a drop, clone
and print function per trail from the final field types (`Tir::trails`).
A record's drop function skips immortal objects, so a loop that moves
records out of an array can leave the empty string as the placeholder.

## Types and specialization

A static type is a set of runtime kinds: `int`, `float`, `string`,
`boolean`, `void`, `array`, plus the element type of arrays (`[int]`,
`[[string]]`). `numeric` = {int, float}, `iterable` = {string, array},
`array` is any array, `any` = everything. A union with void is a maybe
type, shown as `int?`. Element types are stored once per compilation and
shared, so a type stays a small copyable value.

Functions are specialized per call site argument types, starting from
`main` (like C++ templates or Julia methods). `sum 1 2` and `sum 1.5 2`
produce two machine-code instances. Return types are inferred by fixpoint
iteration, which handles recursion. Unannotated parameters are `any`.

Annotations are constraints: an argument whose type cannot match is a
compile-time `TypeError`; one that *might* match (e.g. a value of type
`int|string` passed to a `numeric` parameter) gets a runtime check.

**Overloads** are tried from top to bottom; the first definition (with the
right number of parameters) whose parameter types accept the arguments is
called:

```
test a :: numeric -> void = echo "winning"
test _ = echo "nothing left"      # everything that is not numeric
```

Usually the argument types decide this at compile time. When an argument
has a mixed type (`int|string`), a definition may accept only some of its
values, and the program tests the value's kind at run time, trying the
definitions in the same order (`TExprKind::Dispatch`). Array patterns add a
runtime length test; `(x:xs)` together with `[]` covers every array. If no
definition accepts the values, the program stops with `TypeError: no
definition of `test` accepts these arguments`. A definition that an earlier
one always matches first gets a warning, since it can never run. A value
that may be void must reach a definition that accepts void, or the call is
a compile error.

## Function values

A function is a value: `double` without arguments (a group none of whose
definitions takes zero, `hir::Resolver::global_value`), or a lambda
`\x y -> body`. Calling a variable that holds one (`f x`) or an expression
in parentheses (`(make_adder 3) 4`, `ast::ExprKind::Apply`) is
`HExprKind::CallValue`. A lambda may take no parameters (`\ -> ...`), and
anything is called with none by `()` written tightly after a name or a
closing bracket (`hi()`, `btn.on_click()`, `banner()`): the lexer makes
that `()` a `CallUnit` token (`()` anywhere else is an error saying so),
and the parser an `Apply` without arguments, at the level of atoms, so
`echo hi()` passes the result. A name without parameters still runs when
written alone (`banner`, `a`), and `()` on a value that is no function
gives the value (`call_value_typed`): every value is a function without
parameters giving it. A function value alone as a statement, not called,
gets a warning (`Checker::uncalled`).

A definition without parameters takes its trail as a field does
(`parser::value_type`), so `inc :: Int -> Int = \x -> x + 1` declares the
value a function, checked like any declared result (`ret_fn`); there is no
`name :: -> R`. A lambda that passes such a check, as a declared result or
parameter, is recorded with that trail (`Checker::announced`), and a field
declared with the same trail takes it (`declared_as`); a lambda written
right in the field declares nothing.

**Types.** Function is the eighth kind (`Kind::Func`, runtime tag 8). Like
an array type names its elements, a function type names the functions its
values may be (`types::FnRef`): a function group, or a lambda's group
together with the types of what it captured. So each function, and each
lambda for each set of capture types, has a type of its own, as in Julia or
Rust, and a higher-order function is specialized on the function it is
given: `map double xs` and `map inc xs` are two instances, each calling its
function directly. A type with several functions (`pick n = check ...:
true -> double; false -> inc`, or `[double, inc]`) is still one kind, not
a union; calling it tests the value's id. `Ty::FUNC` (no set) is "any
function", which only declared trails use: a value always knows its set
(for fields, see below). Sets are interned and sorted, so equal sets are
equal types. A lambda that captures functions made by itself, again and
again (`f g = f (\x -> g x)`), would make an endless chain of types;
`Ty::depth` stops it at 32.

**Lambdas.** `hir::Resolver::lambda` makes each lambda a function group of
its own, `outer$lambdaN`, whose first parameters are what it captures and
the rest its own. Which variables it captures is found as for the defaults
of fields: its body is resolved once with every visible variable as a
capture (`lambda_func`), and again with only those it used. Inside a
function of a trail, the fields of the value are candidates too, captured
as `#self.field`. Captures are borrowed parameters of the lambda's function
(the value keeps them, and the lambda may run many times), and at the
lambda they move into the value (numbers are copied). A lambda cannot take
something borrowed (`ownership`, FuncValue); its body cannot give a
capture away or give it a new value (`Resolver::captures`).

**Calls.** `typeck::Checker::call_value` types a call of a value once per
function in its set: each case is the call that function would get by
name (`call_typed`, so overloads, dispatch and patterns work as usual),
with `TExprKind::Hole`s for the arguments, which are evaluated once, and
for the captures, read from the value. All functions in the set must take
the arguments the call gives and borrow the same ones (like the
definitions of a group), since whether an argument moves is decided before
the call. Lowering (`TExprKind::CallValue`) evaluates the callee and the
arguments, then, for one function, emits its case; for several, compares
the value's id with each and jumps to the case's direct call. No LIR
instruction or backend change is involved: there are no indirect calls.

**Call chains.** A function name can be one argument by itself
(`echo map double xs`, `Resolver::take_one`). A variable, or an expression
in parentheses, can take the arguments after it only when no grouping
works without that (`group_call` tries twice), so every program that
grouped before groups the same way.

**Representation.** A function value is a pointer to `{ id, captures... }`
(8 bytes each). A function that captures nothing is the same immortal
object in the data (`data @fn.N = { i64 -1, i64 N }`, `Strings::func_object`),
so its type is Copy and never dropped. A closure is allocated with
`rt.alloc`; its drop and copy functions (`typefns`) switch on the id to
reach its captures. Ids are given per program (`TypeFns::fn_id`) from 1, so
the placeholder left where an element moved out of an array (`{ 0 }`)
matches no function. `echo` prints `Function`, and `==` on functions (or
arrays of them) and functions as `check` patterns are errors.

**Fields.** A record's type is only its trail, so a field holding
functions (declared `Function` or `Int -> Int`, `parser::field_type`, or
undeclared with a function default) has as type the union of every
function stored in it anywhere in the program: `Checker::stored` collects
them at each `Construct` and `field_ty` adds them (`Ty::fill_funcs`); the
fixpoint goes on while they grow (`Checker::grew`). The value is checked
against the declared trail with any function allowed (`Ty::erase_funcs`).
A field declared `Int -> Int` (`HField::fn_sig`) takes only functions of
the program with a definition declared exactly so (`declared_as`: a lambda
declares nothing). `b.on_click 5` is a `MethodCall` that typeck makes a
call of the field's value when the trail has no such function, and
`on_click 5` inside the trail's functions is one in `hir`.

**One rule for every call of a value.** A call of a value that may be one
of several functions is compiled for each of them, and each must take the
arguments: a field holding `double` and `shout`, called with a String, is a
compile error even if the value at hand holds `shout`, since the program
never says which function a field holds.

**Signatures.** `(Int, @String -> Boolean)` in a signature
(`ast::TypeAnnKind::Func`) is the type `Ty::FUNC` plus an `hir::FnSig`
for that parameter or result (also inside `?`). `typeck::Checker::fits_fn_sig`
checks it where a function is given (`call_typed` and each `Dispatch` case,
`check_fn_args`) or returned (`check_instance`): every function in the
value's set must take that many arguments, borrow those marked `@`, and,
called with holes of the declared trails (`call_typed`, which instantiates
it for them), give a value of the declared result. Its body is checked as
any instance is, so a lambda that cannot take an `Int` is reported inside
the lambda. A parameter that is itself a function has no value to try, so
then only the arguments' number and borrowing are checked. In an array
(`[(Int -> Int)]`) the trail is only `Function` for now.

**Ownership hints.** A library function that lends elements to a function
value (`filter`, `any`, ...) fails in `std.luna` when given a lambda that
takes its parameter. `ownership` then adds a note at the program's lambda
(`TFunc::span`): `@` before its parameter would borrow it.

## Maps

`src/std/stdd.luna` writes maps in Luna: a map is an array of
`Entry {key, value}` in the order of the keys. `key_position` finds where
a key is or goes by binary lifting (powers of two up to the length,
largest first, since `/` gives floats), so `get` and `has_key` are
O(log n); `put` appends the new entry and `arrange`s it into place (an
entry it replaces is moved last and left out by `take`), and `delete` is a
moving comprehension, so both move entries and copy none, in O(n).

Three compiler changes made that possible:

- **Library files.** `driver::STD` lists the files of `src/std/`, each
  lexed at its own base offset (messages name `std.luna` or `stdd.luna`)
  and parsed into one library program, so they see each other's names.
- **Library trails.** Only the trails the compiler knows
  (`hir::embedded_trail`: `Any`, `Show`, `Compare`, `Copy`, `Numeric`,
  `Iterable` and the embedded values) are embedded, with no values of their
  own; any other trail of the library, like `Entry`, is an ordinary trail.
  When the main file defines a trail of the same name, the library's is
  renamed `std.Entry`, as its functions are.
- **Open fields.** A field declared with a trail that forgets what its
  values are (`Ty::is_open`: a record of any trail, any array, any
  function, here or in the elements) has as type the union of what the
  program stores in it, collected at each `Construct` (`Checker::stored`,
  growing with the fixpoint), so `Entry`'s `key :: Any` and `value :: Any`
  keep their trails; values of two trails there are an error. Before, such
  a field made the value lose its trail and the compiler crashed dropping
  it. A field read on `void` gives `void`, as on a value that may be void
  (`(m !! i).key` on the empty map).

One `Entry` trail serves every map of a program, so its fields hold what
all of them store: maps of numbers and strings mix (their operations test
the kinds at run time), but maps whose values or keys are of a trail
should not be mixed with others (see "Possible next steps").

## Windows on the desktop

`src/std/gui.luna` lets a program open windows, draw in them and react to
the mouse and the keyboard (see `docs/gui.md` for how to use it). The aim
is Java's "write once, run everywhere" without a garbage collector: Luna
draws every pixel itself, so a program looks and behaves the same on every
system, and each system only has to give a small layer.

```
program (.luna)          widgets, listeners, or its own event loop
std/gui_views.luna       controls, listeners and default callbacks
std/gui_flex.luna        flex containers and layout options
std/gui_style.luna       per-widget style options
std/gui.luna   (Luna)    layout, drawing, focus and event dispatch
runtime/gui.lir (LIR)    pixels: rectangles, lines, circles, clipping, scaling,
                         the event queue                      ← every system
runtime/<os>.lir         a window, its events, letters, a clock ← one per system
```

**The OS layer** gives seven functions (listed at the top of
`runtime/gui.lir`): open a window with a pixel buffer, pump the system's
messages until an event is queued, show the pixels, close, draw text into
the pixels, measure text, and a clock. Everything else (every shape, the
event queue, clipping, scaling) is written once in `gui.lir`. Every target
has one (`Target::gui`).

**Windows.** A window is a Win32 window (`user32.dll`) whose pixels are a
32-bit top-down DIB section (`gdi32.dll`) selected into a memory DC: the
runtime writes the pixels directly, GDI draws text into the same memory
(`ExtTextOutW`, ClearType, Segoe UI with GDI's font linking for Chinese and
other scripts). When a hardware Direct3D 11 device is available, `present` uploads the completed BGRA frame and submits a DXGI flip-model swap chain. GDI `BitBlt` remains the fallback. `@rt.wndproc` is the window
procedure: its address goes to `RegisterClassExW` (`addr @rt.wndproc`; LIR
functions already follow the Windows x64 convention, saving the registers
they use), and Windows calls it from inside `DispatchMessageW`. It turns
messages into events on the window's queue and answers `WM_PAINT` and
`WM_ERASEBKGND` itself. Only the runtime is called back, never the
program: there are no indirect calls of Luna functions (see Function
values), so the program asks for the next event instead (`gui_wait`), and
its listeners run in its own loop, where the compiler sees every function
a field can hold. `WM_CHAR` gives UTF-16: a high surrogate waits in the
window record for its low half. The mouse is captured while a button is
down, so a drag that leaves the window still ends with a mouse up.

**macOS.** A window is an `NSWindow` (AppKit) whose content view hosts a
`CAMetalLayer`. Its pixels are a Metal buffer in shared memory
(`MTLResourceStorageModeShared`: on Apple silicon the CPU and the GPU use
the same memory), which the runtime writes directly; CoreText draws text
into the same memory through a `CGBitmapContext` over it (BGRX, sRGB: the
layout of the Windows DIB), with the system font and CoreText's font
fallback for Chinese and other scripts. `present` encodes one blit from the
buffer to the layer's next drawable texture (`framebufferOnly` is off),
presents it and waits for the command buffer, so the program cannot change
pixels the GPU is still reading. The layer is sRGB, opaque, and anchored at
the top left (`kCAGravityTopLeft`), so while the user drags the window's
edge it is not stretched.

AppKit is reached through the Objective-C runtime: `objc_getClass`,
`sel_registerName`, and `objc_msgSend`, which jumps to the method with the
arguments where it found them, so it must be called with each method's C
signature. Each signature is an extern of its own importing the same symbol
(`extern @libobjc.objc_msgSend as @objc.send_rect(...)`, see LIR). An
`NSRect` argument is four doubles, which the convention passes in d0-d3,
exactly like four `f64` arguments; a struct of more than 16 bytes
(`MTLSize`, `MTLOrigin`) is passed by address. A method that *returns* an
`NSPoint` or `NSRect` (in d0-d3) is asked through key-value coding instead
(`valueForKey:` boxes the struct in an `NSValue`, `getValue:size:` copies
it out), since a LIR call takes back one register. Framework variables
(`NSApp`, `kCTFontAttributeName`, `kCAGravityTopLeft`...) are externs whose
address is taken: `addr` of an import is its GOT slot.

The program asks for events, so there is no `[NSApp run]`:
`sys_window_pump` takes the application's events itself
(`nextEventMatchingMask:untilDate:inMode:dequeue:`, each in an autorelease
pool of its own), turns the window's mouse and keys into events, and hands
the others, and the mouse events, to `sendEvent:`, which moves and resizes
the window. The window's key events are not handed on (AppKit would beep
for keys no view takes). What AppKit only tells a window's delegate comes
as calls into the runtime: `rt.mac_setup` makes a class at run time
(`objc_allocateClassPair`, `LunaWindowDelegate`) whose methods are LIR
functions (`addr @rt.mac_should_close`; LIR functions follow the C
convention), as on Windows the window procedure is. `windowShouldClose:`
queues a close event and says NO, so the program decides;
`windowDidResize:` and `windowDidChangeBackingProperties:` give the window
new pixels and queue a resize. Each delegate keeps its window record in 8
extra bytes (`class_createInstance`, `object_getIndexedIvars`).

The program is an ordinary executable, not an application bundle;
`setActivationPolicy:` makes it a regular application (Dock icon, key
window). The scale is the window's `backingScaleFactor` (200% on Retina
screens; a point is a logical pixel). Mouse positions come in points from
the bottom left of the content; a press on the title bar is no mouse down,
and a mouse up only follows a press inside (field 176), as Windows' mouse
capture does. Key codes are translated from the Mac's (which name places on
the keyboard) by a table, the letters by the keyboard's layout; typed text
is the event's `characters`, UTF-16 joined into code points. Command-Q and
Command-W queue a close event. Input methods (`NSTextInputClient`) are not
supported yet.

**Window record.** 2304 bytes from `rt.alloc`, freed by `gui_window_close`:
the pixels, their size and the clip rectangle first (what `gui.lir` reads),
then a background color, the queue's head and count, the OS layer's fields
(128-255) and a ring of 64 events of `{ kind, a, b, c }`. A mouse move
right after another replaces it, so a fast mouse cannot fill the queue.
`gui_wait` flushes stdout before it waits, so what a listener `echo`es shows
at once.

**Scale.** Programs count in logical pixels (96 per inch). The process is
per-monitor DPI aware (`SetProcessDpiAwarenessContext`), the OS layer sets
`@rt.gui_scale` (percent) from the window's DPI, and `gui.lir` scales
every coordinate on the way in (`gui_up`: each edge is scaled on its own,
rounding down, so shapes that touch still touch) and every event on the way
out (`gui_down`). So text is as sharp as the screen allows, and a window
has the same size on every screen. `WM_DPICHANGED` (moved to another
screen) sets the new scale, moves the window where Windows suggests and
queues a resize event, since the logical size changed.

**Subsystem.** A program that can reach `rt.sys_window_open` (after
`lir::opt::remove_unreachable`) is linked for the GUI subsystem
(`pe::Subsystem::Gui`), so Explorer opens no console next to its window;
`--console` (`Options::console`) keeps the console. A GUI program started
from a terminal gets no output handles, so `rt.start` attaches to the
parent's console (`AttachConsole`, `CONOUT$`) and `echo` still prints
there; handles given by whoever started it (a pipe, as in the tests) are
used as they are.

**The framework** (`run`) keeps the program's state, calls `view` (which
borrows it) for the widgets, places them (`gui_layout`: below each other,
`beside`, or `place`d), draws them all, shows them and waits for one event,
then gives the state to the listeners the event concerns and keeps what
they give. Hover, focus and the pressed widget are the framework's own
variables, by position in the list. A view that gives no widgets ends
`run`, which is how a listener ends the program. Widgets are one trail,
`Widget`, with a `kind`, since an array holds one trail; its listener fields
are declared `Function`, with library functions that give the state back as
defaults.

**Limits for now.**
- A trail's fields hold every function the program stores in them, so all
  the listeners of a program are compiled for its state: a program uses one
  state type with `run` (generic trails would lift this, see Possible next
  steps).
- No transparency, no anti-aliasing of shapes (text is anti-aliased), no
  images, no scrolling, no text cursor inside an input (typing adds at the
  end), no live redraw while the user drags the window's edge (Windows runs
  its own loop then).
- On macOS, no input methods (composing Chinese or Japanese) in a window.

## Value representation

| Type                          | Machine representation                                  |
|-------------------------------|---------------------------------------------------------|
| `int`, `void`                 | `i64` (`void` is 0)                                     |
| `Boolean`                     | `i1` (0 or 1), one byte in an eight-byte field slot      |
| `float`                       | `f64`                                                   |
| `string`                      | pointer to `{ len: i64, bytes... }`                     |
| arrays (`[int]`, …)           | pointer to `{ len: i64, elements... }`, 8 bytes each    |
| records (`Fruit`)             | pointer to `{ fields... }`, 8 bytes each                |
| functions                     | pointer to `{ id: i64, captures... }` (see Function values) |
| sequences                     | pointer to `{ next, drop, copy, state... }`             |
| unions (`numeric`, `int?`, …) | pointer to a box `{ tag: i64, payload: i64 }`           |

Box tags: 1 int, 2 float, 3 string, 4 boolean, 5 void, 6 array, 7 record,
8 function, 9 sequence. Every boxed
void is the same immortal box in the runtime's data (`rt.void_box`): there
is one void, and it is never allocated or freed. Freeing, copying, printing
and comparing an array or a box depend on what it holds, so the compiler
generates those functions once per type (`src/typefns.rs`, e.g.
`drop.[string]`), like C++ templates or Rust's `Drop`/`Clone`.

Heap objects come from `rt.alloc` and can be returned with `rt.free`
(`runtime/core.lir`). Each object follows an 8-byte header:

| Header   | Meaning                                                            |
|----------|--------------------------------------------------------------------|
| `0..7`   | small block of size class c: `16 << c` bytes (16 … 2048)           |
| `≥ 8`    | large block of that many bytes, from and back to the OS            |
| `< 0`    | immortal, never freed (string literals in the data section)         |

The runtime caches one freed OS allocation of at most 1 MiB, including
its header. A matching large request reuses it. A different large request
releases it first. This avoids repeated OS mappings when alternating
between two same-sized arrays. Freed objects leave the live count immediately.

Small blocks are carved from 4 MiB chunks and recycled through one free
list per size class, so `rt.alloc` and `rt.free` are O(1). Compiled
programs free values as described under Ownership.

## LIR — the intermediate representation (`.lir`)

LIR is a typed SSA IR in the style of LLVM IR and Cranelift CLIF. The [LIR specification](lir.md) covers `i1`, `i8`, `i16`, `i32`, `i64`,
`ptr`, `f32`, `f64` and fixed-width vectors. Control flow uses basic blocks with **block
parameters** instead of phi nodes. The text form can be printed
(`--emit=ir`) and parsed back (`lunac file.lir`), and the runtime library is
written in it.

For example,

```
count n = check n:
    0 -> 0;
    else -> 1 + count (n - 1)
```

called with an `int` becomes:

```
; count(int) -> int
func @count(%0: i64) -> i64 {
entry:
  %2 = iconst 0
  %3 = icmp eq %0, %2
  br %3, arm2, next3
check_end1(%1: i64):
  ret %1
arm2:
  %4 = iconst 0
  jmp check_end1(%4)
next3:
  %5 = iconst 1
  %6 = iconst 1
  %7 = isub %0, %6
  %8 = call i64 @count(%7)
  %9 = iadd %5, %8
  jmp check_end1(%9)
}
```

Data and imports look like:

```
data @str.0 = { i64 5, bytes "hello" }
extern @libSystem.write(i64, i64, i64) -> i64
```

Instructions:

| Group        | Instructions                                                         |
|--------------|----------------------------------------------------------------------|
| constants    | `iconst [T] N`, `fconst [T] X`                                               |
| integer      | `iadd isub imul sdiv srem udiv urem and or xor shl shr sar`          |
| float        | `fadd fsub fmul fdiv fsqrt fmadd fmap`                                                |
| compare      | `icmp eq/ne/slt/sle/sgt/sge/ult/ule/ugt/uge`, `fcmp eq/ne/lt/le/gt/ge` (→ `i1` or a vector of `i1`) |
| conversion   | `sitofp`, `fptosi`, `floori`, `bitcast`, `trunc`, `sext`, `zext`, `fptrunc`, `fpext`                                |
| memory       | `load T %p, off`, `store T %p, off, %v`, `alloca [T] N`, `addr [T] @sym` |
| vectors      | `pack T (args)`, `extract T %v, lane` |
| calls        | `call T @f(args)`, `callptr T %p(args)` (use `void` for no result)                      |
| terminators  | `jmp b(args)`, `br %c, b1(args), b2(args)`, `ret [%v]`, `unreachable` |

`extern @library.Name` declares an imported function: `@libSystem.write`
imports `_write` from `/usr/lib/libSystem.B.dylib` on macOS, and
`@kernel32.WriteFile` imports `WriteFile` from `kernel32.dll` on Windows.
A library whose name starts with a capital is a macOS framework
(`@Metal.MTLCreateSystemDefaultDevice`). A C function called with several
signatures, as `objc_msgSend` is, is imported once per signature under
names of its own, like Haskell's `foreign import ccall "objc_msgSend"
sendRect :: ...` or Rust's `#[link_name]`:

```
extern @libobjc.objc_msgSend as @objc.send_f(i64, i64, f64) -> i64
```

`addr` of an import gives the slot that holds its address (the GOT on
macOS), so an imported variable is two loads away. Every module is checked by
`lir::verify` before code generation.

`fsqrt` preserves the floating type. `floori` rounds each lane down to an
integer. The scalar defaults are `f64` and `i64`, respectively.
`fmadd %x, %a, %b` permits a fused operation when contraction is enabled.
`fmap fmul %dst, %src, %len, %rhs` writes a fresh array of doubles.
The first two pointers address array length fields. Elements follow
at offset 8. The RHS is either a broadcast f64 or an i64 pointer to a
second array. Both inputs must have at least `len` elements. Use
`fadd`, `fsub`, `fmul`, `fdiv` or `madd` as the operation, supplying one
additional f64 bias for `madd`. Each backend handles the remaining elements
with scalar instructions, including the empty input case.

`kernel %dst, %src, %len ( x x fmul scalar %a fadd fsqrt )` computes
`sqrt (x * x + a)` in postfix order. The pointers and count use the same
convention as `fmap`. The verifier checks operand types, stack depth and
register demand before either backend emits a loop.

`lir::opt` runs two inlining passes for straight-line functions including
simple constructors. Each pass limits candidates to 32 instructions and
allows 256 inserted instructions per caller. Escape analysis replaces
eligible local field reads with SSA values. A record passed to a proven
read-only consumer can instead use stack storage (up to 256 bytes per
object and 512 bytes per function). Escaping references and objects with
unresolved ownership keep heap storage. Small heap allocations look up
the size class directly for payloads up to 2,040 bytes.

After combining the program with the runtime, the compiler propagates
constants through executable edges, direct calls and return values. It
simplifies branches and removes unreachable blocks. Dominator-based global
value numbering eliminates redundant expressions. Loop-invariant code
motion hoists safe operations into existing preheaders. The verifier checks
SSA dominance and use order before and after optimization. It traces direct calls and
live symbol addresses from `rt.start`, including callbacks passed to the OS.
Only reachable worker code enables thread-safe allocation and per-worker
buffers. Windows console programs omit the GUI console-attachment hook.
The compiler traces the specialized module again and drops unreachable
functions, data and imports. The resulting module is the input to both
`--emit=ir` and machine code generation. The `--emit=asm` listing therefore
contains the same functions as the emitted LIR.

## Runtime

The runtime is LIR, compiled together with every program. `core.lir` is the
same for every target; it reaches the operating system only through the
functions that each `<os>.lir` provides:

| Function                         | macOS (libSystem) and Linux (glibc) | Windows (kernel32)          |
|----------------------------------|------------------------|-----------------------------|
| `@rt.start()` — entry point      | called as `main(argc, argv)` | PE entry point |
| `@rt.sys_write(stream, p, n)`    | `write`, looped         | `WriteFile` on std handles |
| `@rt.sys_exit(code)`             | `exit`                  | `ExitProcess`              |
| `@rt.sys_alloc(size) -> ptr/0`   | `mmap`                  | `VirtualAlloc`             |
| `@rt.sys_free(ptr, size)`        | `munmap`                | `VirtualFree`              |
| `@rt.sys_read(h, p, n) -> n/0/-1` | `read`                 | `ReadFile` (h 0: stdin)    |
| `@rt.sys_open(path, write) -> h/-1` | `open` / `creat`     | `CreateFileW`, path to UTF-16 |
| `@rt.sys_write_file(h, p, n) -> ok` | `write`, looped      | `WriteFile`                |
| `@rt.sys_close(h) -> ok`         | `close`                 | `CloseHandle`              |
| `@rt.sys_args() -> [string]`     | `argv` from `rt.start`  | `CommandLineToArgvW` (shell32), to UTF-8 |

Windows and macOS implement desktop windows. On Linux, opening a window
raises `GuiError`. The HTTP module supports plain HTTP on Linux and returns
an error for HTTPS requests.

Stream 1 is stdout and 2 is stderr; handle 0 is stdin. On macOS all
system calls go through libSystem, as Apple requires; there is no C
runtime startup code. `open` is variadic in C, and Apple passes variadic
arguments on the stack, which LIR calls do not do: reading needs only
`open`'s two fixed arguments, and writing uses `creat`, which is not
variadic. Results C declares as `int` or `BOOL` only define the low 32
bits of the register, so the OS layers sign-extend or mask them.

## Code generation

Both backends allocate registers with the same linear scan
(`codegen/regalloc.rs`): a backward liveness fixpoint over the blocks
(block parameters are defined at entry, branch arguments used at the
branch), one interval per value from its first to its last live point in
emission order, then a scan by start that gives each interval a free
register, or spills the one ending last to a stack slot. Only callee-saved
registers are given out, so a value in one survives the many calls into
the runtime; the prologue saves the ones a function uses and the epilogue
restores them. Values without a register keep a stack slot, as before, and
each instruction reads its operands from their registers (or loads them
into scratch registers) and writes its result to its register (or a
scratch register that is stored). Block arguments are still copied through
a scratch area, a parallel copy. Each backend uses its platform's C
calling convention for all calls, so runtime, program and OS functions
interoperate:

- **AArch64** (`macos-arm64`): integer arguments in x0–x7 and float
  arguments in d0–d7, counted separately, then 8-byte stack slots; frames
  are built with x29/x30. Scratch registers include x9–x14, x16 and v0–v3.
  Values get x19–x28 and d8–d15.
  Data addresses use `adrp` + `add`; imported functions are called through
  the GOT.
- **x86-64** (`linux-x64`) uses the System V ABI. The first six integer
  arguments go in rdi, rsi, rdx, rcx, r8 and r9. Floating-point arguments
  use xmm0–7 independently. Overflow arguments occupy 8-byte stack slots.
  The allocator uses rbx and r12–r15 and spills floating-point values.
- **x86-64** (`windows-x64`): the Windows x64 convention (rcx, rdx, r8, r9 /
  xmm0–3 by position, 32 bytes of shadow space). Data addresses are
  RIP-relative; imported functions are called through the import address
  table. Integer values get rbx, rsi, rdi and r12–r15. Float values get
  xmm6–xmm15. Functions save and restore all 128 bits of each used XMM
  register. Packed loops use volatile registers and issue `vzeroupper`
  after wide vector operations.

On arm64, the benchmarks of this change run 1.3 to 3 times faster than
with a stack slot per value (calls, integer and float loops, sorting,
maps).

`--emit=asm` writes a listing with addresses, bytes and mnemonics.

## Executables

**ELF (Linux).** The built-in linker emits a position-independent executable.
The loader resolves `libc.*` imports through the global offset table and
protects that table with GNU RELRO. The entry stub passes the initial
argument vector to `__libc_start_main`, which invokes `rt.start`. The
runtime uses glibc for POSIX I/O, memory mapping, monotonic time, dynamic
loading and pthreads. Shared objects remain freestanding.

**Mach-O (macOS).** `__PAGEZERO`, then `__TEXT` (header, load commands,
code), `__DATA` (data objects and the GOT) and `__LINKEDIT` (bind opcodes,
symbol table, code signature). The image is position-independent and needs
no rebasing: code reaches everything PC-relatively and the data holds no
pointers. dyld fills the GOT from `LC_DYLD_INFO_ONLY` bind opcodes and jumps
to `rt.start` through `LC_MAIN`. Libraries are loaded by their install
names: `/usr/lib/libobjc.A.dylib`, and a framework such as
`/System/Library/Frameworks/Metal.framework/Versions/A/Metal` (version C
for AppKit and Foundation), which dyld finds in its shared cache. Only the
libraries of imports the program reaches are loaded, so a program without
windows depends on libSystem alone. Apple silicon only runs signed code, so the
file ends with an ad-hoc signature (SHA-256 of every 4 KiB page, as `ld`
writes it); `codesign -v` accepts it. Because macOS caches signatures per
file, `lunac` replaces an existing output file instead of rewriting it in
place.

**PE (Windows).** `.text`, `.data` and `.idata` sections at a fixed image
base; no base relocations.

## Testing

`cargo test` runs unit tests and `tests/cases.rs`, which compiles every
`tests/cases/*.luna` for the host, runs it, compares stdout (and stderr)
with the `.out`/`.err` files, then recompiles the emitted `.lir` and checks
it behaves the same. A case can give the program its stdin in `.in` and
its arguments, one per line, in `.args` (`$OUT` there is a folder for the
files it writes). It also links a program for every target, so the
backend that cannot run on the host is still built and verified. The
instruction encoders are unit-tested against bytes from the system
assemblers.

Cases named `window_*` open real windows, so they run only where the host
can (`Target::gui`). They queue events with `gui_post` before the program
waits, so they do not depend on the mouse or the keyboard; the system's
own messages go through the same queue (`@rt.gui_push`). Pixels are
read back with `gui_pixel`, in logical pixels, at sizes that every screen
scale keeps whole.

Cases named `macos_*` test the macOS OS layer and run only on macOS.
`macos_window_events.lir` posts real `NSEvent`s (mouse, keys, Command-W) to
its own application and resizes its window, so the way from AppKit's events
to the window's is tested without the user's mouse or keyboard.

## Possible next steps

- checking the trails of functions inside arrays (`[(Int -> Int)]`)
- generic trails: a trail whose fields are declared open (`Entry`) made a
  family of types, one per kind of values stored, as functions are
  specialized per argument types, so that each map of a program has its own
  key and value types
- taking apart an owned value of a trail (moving its fields out), which a
  balanced tree would need for an O(log n) `put`

- more LIR optimizations (constant folding, multi-block inlining), and in the
  backends: block arguments moved register to register instead of through
  the scratch area, caller-saved registers for values that live across
  no call
- more of the standard library
- tail calls that require cleaning up a borrowed temporary after the call
- maybe types of a program's trails in signatures (`-> Fruit?`)
- running the Windows I/O layer in CI: it is only linked, not run, on
  other systems
- windows on Linux, through Wayland or X11, with a font library; input
  methods on macOS (a content view of a class made at run time that
  follows `NSTextInputClient`)
- for the GUI: generic trails (one `Widget` per state type), transparency
  and anti-aliased shapes, images, scrolling, a text cursor in inputs, more
  widgets (sliders, lists, menus)
