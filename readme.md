# About Luna

English | [简体中文](readme.zh-CN.md) | [繁體中文](readme.zh-TW.md)

## chapter 0. about luna

luna is a haskell-like language. The key concept of luna is to use as few keywords as possible, so that everything you write looks like a formula. The data goes through the pipeline you designed for it and turns into the shape you want. That's how this language works, and it is why luna does some things differently from other languages.

### using the compiler

`lunac` compiles a `.luna` file into an executable. It needs nothing else: no assembler, no linker, no LLVM.

```
lunac hello.luna                       # builds the executable `hello`
lunac hello.luna -o out -r             # builds `out` and runs it
lunac sum.luna -r -- a.txt b.txt       # runs it with the arguments a.txt and b.txt
lunac hello.luna --target=linux-x64    # builds an ELF executable for 64-bit Linux
lunac hello.luna --target=windows-x64  # builds hello.exe for 64-bit Windows
lunac hello.luna --emit=ast,ir,asm     # also writes the syntax tree, the IR and the machine code
```

The targets are `linux-x64` (glibc 2.34 or newer), `macos-arm64` (Apple silicon Macs), and `windows-x64`. Without `--target`, lunac builds for the system it runs on.

Linux supports console programs, files, async tasks, parallel maps, shared libraries, and plain HTTP. Desktop windows and HTTPS are unavailable on Linux.

Use `--cpu=native` to optimize for the current CPU. The default build is portable within its target. See [numeric code generation](docs/compiler.md#numeric-code-generation) for SIMD, FMA and benchmark instructions.

Build standalone scalar libraries with `--shared` and load native functions with `dyn_open` and `dyn_symbol`. See [dynamic libraries](docs/libraries.md) and the [examples](samples/dynamic/).

Use `clock_us` for elapsed microseconds and `--profile` for function timings on stderr. Large independent Float maps use up to four tasks by default. Set `--threads=1` to compare serial execution.

### editor support

`editors/vscode` is a Visual Studio Code extension that highlights luna code. To use it, link it into VS Code's extensions folder from the root of this repository, then reload VS Code (see `editors/vscode/README.md` for Windows and other ways):

```
ln -s "$PWD/editors/vscode" ~/.vscode/extensions/luna
```

## chapter 1. basic syntax

### calculation

```
echo (5 > 6) # false
echo (5 == 5) # true
echo (4 < 10) # true
foo :: Boolean = 5 > 6 # foo is false
echo (7 / 2) # 3.5, `/` always gives a float
echo (7 * 2) # 14, int with int stays an int for + - *
echo (1 + 0.5) # 1.5, an int with a float gives a float
echo (7 % 3) # 1, the remainder: `%` is for two ints
echo (-7 % 3) # 2, the remainder has the sign of the right side, like haskell's mod
echo (1 < 2 && 2 < 3) # true: both are
echo (5 > 6 || 4 < 10) # true: one is
echo (!(5 > 6)) # true: `!` turns false into true, and true into false
```

`+` also joins two strings: `"con" + "cat"` is `"concat"`. Strings compare with `<` and `>` in alphabetical order.

`&&` and `||` take two booleans, below the comparisons, with `&&` before `||`: `a || b && c` is `a || (b && c)`. The right side is only evaluated when the left one does not decide: in `x != 0 && 10 / x > 1`, the division only happens when `x` is not 0. `!b` turns a boolean around. It binds like `-`, tighter than the other operators: `!a && b` is `(!a) && b`, and `!even 3` is `!(even 3)`. (`!!` takes an element of an array, so negating twice is `!(!b)`.)

`%` binds like `*` and `/`: `1 + 10 % 4 * 3` is 7. Its result is between 0 and the right side, so `(i - 1) % 12` stays on a clock face even when `i` is 0. `x % 0` stops the program with a `ZeroDivisionError`.

### symbol definition

```
sum = 1
foo = 10 + 8 * 7 # foo is 66, The space is not necessary, this is just for beauty
echo foo # foo is 66
foo = (5 + 1)*6 # Now foo becomes 36, we can easily redefine foo by doing this
echo foo # foo is 36
```
This is not only for variable definition. This language works like haskell: the sum here can also be treated as a function, which takes no arguments but always returns 1. Every calculation step follows the four fundamental operations of arithmetic; we don't have more operations for advanced calculations in the alpha version.

A definition starts in column 1. Redefining a symbol replaces the earlier definition (the compiler warns you about it). A symbol whose value is constant, like `foo` above, is computed while compiling, so using it costs nothing. A symbol that does something, like `banner = echo "welcome"`, runs every time it is used.

Using **#** to start a line means a single line comment.

and we have some special internal symbols for easy use.
```
PI # 3.141592654...
infinite # every number is smaller than it
-infinite # every number is greater than it
```
They cannot be redefined.

### array definition

this part i want haskell style.
Array positions start from 0 like in other languages, and all arrays are immutable. All the elements of an array have the same type.
```
a = [1, 2, 3] # this is an array
b = a ++ [4, 5] # this will create a new array [1,2,3,4,5] instead of changing the old one.
c = [1, 2, 3] ** [4, 5] # [4, 10, 3]: multiplies element by element, the longer array keeps its extra elements
d = [0..5] # this will create an array [0, 1, 2, 3, 4]
```

`++` and `**` take the arrays they are given: their elements move into the new array, so nothing is copied, and `a` cannot be used after `b = a ++ [4, 5]`. Chapter 3 explains this, and how to keep `a`.

#### list comprehension

A list comprehension builds an array by its rules:
```
a = [x | x in [0..5]] # [0, 1, 2, 3, 4]
a = [x * 2 | x in [0..5]] # [0, 2, 4, 6, 8]
a = [x * x| x in [0..5]] # [0, 1, 4, 9, 16]

# a is [0, 1, 4, 9, 16]
echo (a !! 4) # this will grab the pos 4 in array a which will be 16
echo (a !! 9) # void: there is no position 9
```

After the `|` come generators (`x in ...`) and conditions:
```
big = [x | x in [0..10], x > 5] # [6, 7, 8, 9]: only the elements for which the condition is true
pairs = [x * y | x in [1..3], y in [10..12]] # [10, 11, 20, 22]: every x with every y
flat = [y | part in [[1, 2], [3]], y in part] # [1, 2, 3]: a later generator can use an earlier one
firsts = [x | i, x in [5, 6, 7, 8], i < 2] # [5, 6]: `i, x` also names the position of x
chars = [c | c in "héllo"] # ["h", "é", "l", "l", "o"]: a string is a sequence of characters
```
#### Lazy sequences

Ordinary ranges and comprehensions build arrays immediately. `[a..infinite]` and `lazy_range a b` produce a `Sequence`. The latter stops before `b`. A comprehension becomes lazy if any generator uses a sequence.

```luna
main =
    odds = [x * x | x in [1..infinite], x % 2 == 1]
    echo prefix odds 2                # [1, 9]
    echo take 4 odds                  # [1, 9, 25, 49]
    echo take 3 (lazy_range 10 12)    # [10, 11]
```

The first source is evaluated once and captured values are saved when the sequence is created. Each traversal evaluates guards and results on demand, in generator order. An infinite inner generator can keep the outer one from advancing.

`take n xs` consumes the sequence and returns an array. `prefix xs n` borrows it. Each traversal starts over and repeats any side effects. Results are not cached. A nonpositive count requests no elements.

`map`, `filter` and `drop` preserve laziness. Use `head`, `xs !! i`, `loop`, `any`, `all` or `find` to stop early. A filter that never matches can keep searching indefinitely. Use `fold` only when the input ends.

array internal functions see the next chapter.

#### array patterns

and now we have array, so we have a new argument declaration.
```
# this is an example for showing how internal function head works
head (x:xs) = x
head [] = void
```
(x:xs) is a special argument pattern for matching any array with at least one element: x stands for the first element and xs stands for the rest. With a one-element array, xs is `[]`. You can also write (x:y:xs): now x still stands for the first one, y stands for the second one, and xs stands for the rest. Taking an array apart copies nothing: the elements move into x and y, and xs is the rest of the same array, where it already is, so a function that goes through a long array with (x:xs) takes one step per element.

head [] will match an empty array and do nothing.

The definitions are tried from top to bottom, so this works too:
```
sum (x:xs) = x + sum xs
sum [] = 0
```
If a function takes arrays apart with (x:xs) but has no definition for `[]`, the compiler warns you: calling it with an empty array would stop the program.

### conditions

process control is necessary for any language, so we have a powerful system for this situation.
```
foo = 5
pred a = a - 1
test _ = check _: # _ is a hidden argument symbol for the function arguments you don't want to give a real name, and it only works in this function
    1 -> echo "success";
    else -> test (pred _)

main = test foo
```
the check keyword works like match in kotlin or rust. the code above will loop 5 times to reach the success output.
```
check [enumerable types | numeric | string]:
    condition1 -> [expression];
    condition2 -> [expression];
    else -> [expression]
```
the check body must be indented: each branch on its own line, separated by `;`.
the **else** branch is always required if it is checking a numeric or a string, or if some values are not covered by the branches above. A check on a boolean that has both `true ->` and `false ->` needs no else:
```
sign n = check n < 0:
    true -> "negative";
    false -> "not negative"
```
A check can be nested inside a branch, with its branches indented further. The last branch of a check has no `;`, and a nested check ends the same way: the next line lined up with the outer branches is the next outer branch.
```
both a b = check a:
    true -> check b:
        true -> "both";
        false -> "only a"
    false -> "not a"
```

### if

When there are only two situations, `check` is more than you need. `if` takes a boolean and runs one of two blocks:
```
abs_diff a b = if a > b:
    a - b
else:
    b - a

main =
    n = 7
    if n % 2 == 1:
        echo "odd"
    size = if n > 5:
        "big"
    else if n > 2:
        "medium"
    else:
        "small"
    echo size # big
```

- the block goes on the lines below `if cond:`, indented further than the line with `if`. `else:` goes on its own line, lined up with the line with `if`, and its block below it. `else if cond:` adds another condition.
- the condition must be a Boolean. A maybe value (`Boolean?`) needs its void case handled by a `check` first.
- like `check`, the last line of the block that runs is the value of the `if`. `else` can be left out when only the true case matters; then a false condition gives void, so `half n = if n % 2 == 0:` with `n / 2` below it gives a `Float?`.
- a block is a scope of its own, like a loop body: the variables it creates exist only inside it. A variable from outside that it gives a new value keeps that value after the `if`: `if x > 0:` with `total = total + x` below it adds to `total`.
- an `if` can be nested in a block, in a `check` arm, or put in brackets: `echo (if n > 4:` ... `)`.
- an `if` in a list comprehension cannot give a variable a new value: a comprehension makes each element on its own.

### loop

recursion is expensive especially for those deep ones, so here's a simple way to repeat something.
```
main =
    loop x in [0..5]: # [0..5] means 0, 1, 2, 3, 4
        echo x
    total = 0
    loop x in [1, 2, 3]: # a loop can go through an array
        total = total + x
    echo total # 6
    loop i, c in "abc": # or a string; `i, c` also names the position
        echo i # 0, 1, 2
```
the loop body must be indented.

- Variables created in the body only exist inside it, and are new in every round.
- A variable from outside that the body changes (`total` above) keeps its value from one round to the next, and after the loop.
- The variable of a loop over a range is always an int: you can give it another int (`x = 40`), but giving it a string is an error.

`over` ends the loop at once, and `jump` skips the rest of the round and goes on with the next one. Both belong to the innermost loop around them:
```
main =
    loop x in [1, 2, 3, 4, 5, 6]:
        if x % 2 == 0:
            jump # skip the even numbers
        if x > 4:
            over # stop at 5
        echo x # 1, 3
    loop i in [0..infinite]: # 0, 1, 2, ... for as long as the loop goes on
        if i * i > 50:
            echo i # 8
            over
```
- `over` and `jump` work anywhere in the body, also inside a `check` or an `if`, but not in a list comprehension, which is not a loop.
- a variable from outside that the body changes keeps the value it has at the `over` or `jump`.
- You can save `[0..infinite]` in a variable. A direct `loop` over that range uses a counter. Use `over` or `ret` to stop early. The exclusive upper bound is the largest signed 64-bit integer.

### function definition and call

```
b = 10
sum a b = a + b
summon a = check a:
    1 -> summon (sum a 9);
    10 -> echo "summon successfully";
    else -> echo "summon failed"

main =
    summon 1 # will output summon successfully
    summon 2 # will output summon failed
```
Now sum takes two arguments **a** and **b** and returns a plus b.
The function body ends when another definition starts.
As you can see we already have a b above the sum, but sum still has an argument b here, and in its body it uses the b symbol. This is called "Name Shadow", (global scope(arguments scope(function body scope))): the symbol search tries to find a symbol from the center to the global scope, layer by layer, and if it can not find the symbol after all the searching, it throws an error called "SymbolNotFoundError".
And functions can have multiple definitions (overloads), with different amounts of arguments or different type definitions.

The **main** function will be used as the main entrance like other languages, so lacking a main function is an error. The example code here is just for showing, not real project code.

And since we have overloads, here's a new way to play with function definitions.
```
test a :: Numeric -> Void = echo "winning"
test _ = echo "nothing left"
```
this function has two definitions, so test 1 will output winning but other arguments will get nothing left; this can be seen as pattern matching. the compiler searches from top to bottom to find the correct definition for the caller, and test _ catches everything else.

#### calls

A call binds tighter than any operator: `sum a 9 + 1` is `(sum a 9) + 1`.

When a call has more arguments than the function takes, the extra ones are grouped by how many arguments each function takes, reading from left to right:
```
echo sum [x | x in [1..101]] # echo (sum [...]): 5050
echo head tail [1, 2, 3] # echo (head (tail [1, 2, 3])): 2
```
If the arguments can be grouped in more than one way, the compiler asks you to add parentheses.

`echo` is a function too (of the standard library, see chapter 2), and takes one argument: a name, a value, a call (like `echo sum xs`), or anything in parentheses. So `echo (5 > 6)` needs its parentheses.

#### ret

The last line of a function is its return value. `ret value` leaves the function early, from anywhere (even inside a loop), and bare `ret` leaves with void:
```
first_negative a =
    loop x in a:
        check x < 0:
            true -> ret x;
            false -> void
    void

main = echo (first_negative [3, -1, 4]) # -1
```
`ret` cannot be used inside a list comprehension.

#### tail calls

Each call waits for the calls inside it to finish, and all of them take room on the stack, which holds some tens of thousands of them. A recursion deeper than that stops the program with a `StackOverflowError` that names the function. But a call whose value is the function's result, with nothing left to do after it, is in *tail position*: the function then starts again with the new arguments instead of going one call deeper, so it can repeat any number of times, like a loop.
```
count n total = check n:
    0 -> total;
    else -> count (n - 1) (total + n) # tail position: nothing is left to do

depth n = check n:
    0 -> 0;
    else -> 1 + depth (n - 1) # not in tail position: `1 +` is still to do

main =
    echo (count 1000000 0) # 500000500000
    echo (depth 1000000) # StackOverflowError: the calls of `depth` went too deep
```
- tail positions are the last line of the function and a `ret` value, and inside those: the arms of a `check`, the last line of an `if` block, and the right side of `&&` and `||`.
- Tail recursion can also span several functions. The compiler turns eligible cycles into jumps, so the stack stays constant. The result must pass through unchanged, with no pending cleanup or dependence on local stack storage. Other calls use the ordinary calling convention.
- an argument the function borrows must be a parameter the function borrows itself (or part of one), a number or a literal; otherwise the call is an ordinary one, as what the argument borrows from must live until the call returns.

### functions as values

A function is a value too. Its name without arguments is the function itself, which can be given to another function, kept in a variable or an array, and called later:
```
double x = x * 2
apply f x = f x
twice f x = f (f x)

main =
    echo apply double 5 # 10
    echo twice double 5 # 20
    f = double
    echo f 21 # 42
```
A variable that holds a function is called like a function: `f 21`. (A function without arguments is still called by its name, as before: its name is its value.) A function value alone on a line is not called, so it does nothing, and the compiler warns about it: after `f = \ -> echo "hi"`, a line `f` prints nothing, while `f()` calls it (see below).

#### lambdas

`\x -> x * 2` is a function without a name, a *lambda*. Its parameters come after `\`, its body after `->`:
```
main =
    echo map (\x -> x * x) [1, 2, 3] # [1, 4, 9]
    add = \a b -> a + b
    echo add 1 2 # 3
```
The body reaches as far as it can, like the value of `ret`, so a lambda given as an argument goes in parentheses. A parameter can be borrowed (`\@s -> len s`), and `ret` leaves the lambda. A lambda in parentheses can also be called right where it is written: `[(\x -> x * 2) n | n in [0..5]]` is `[0, 2, 4, 6, 8]`.

A lambda may take no parameters: `\ -> echo "hi"`. Anything without parameters is called with `()` written right after it, with no space: `hi()`, `btn.on_click()`, `(make_greeting "luna")()`. A function defined without parameters is called the same way: with `banner = echo "banner"`, `banner()` runs it, and `banner` alone still does too. Luna sees every value as a function without parameters that always gives it (`a = 5` is one), so on a value that is no function, `()` gives the value: `a()` is 5.
```
banner = echo "banner"
make_greeting name = \ -> "hello " + name

main =
    hi = \ -> echo "hi"
    hi() # hi
    banner() # banner
    echo (make_greeting "luna")() # hello luna
```
The `()` must follow tightly: `f ()` with a space is an error. Calling a function that takes parameters with `()` is an error, as is calling one without parameters with arguments.

A lambda can use the variables of the function around it. It *captures* them: it takes their values along, so it can still run after that function has ended:
```
make_adder n = \x -> x + n

main =
    add3 = make_adder 3
    echo add3 4 # 7
    k = 10
    echo map (\x -> x + k) [1, 2] # [11, 12]
```
Capturing follows the rules of chapter 3:

- a captured value moves into the lambda. Numbers are copied, so `k` is still usable after the lambda above; a string or an array is not: after `f = \x -> s + x`, `s` cannot be used anymore
- inside the lambda, what it captured is borrowed from it, because it may run many times: it can be read, but not given away or given a new value (`\x -> copy s` gives a copy)
- a lambda cannot capture something borrowed (a `@` parameter, the variable of a loop over `@a`): copy it into a variable first, and use that
- inside a function of a trail, a lambda can use the fields of the value: it captures them like variables

#### calls of function values

When a call has more arguments than the function takes (see "calls"), a function's name can be one of the arguments by itself: `echo map double xs` is `echo (map double xs)`. A variable holding a function joins the grouping only when nothing else fits: `echo add3 4` is `echo (add3 4)`. A function that an expression gives is called by putting the expression in parentheses: `(make_adder 3) 4`.

The trail of functions is `Function`: `apply f x :: Function, Int -> Int` takes any function. A function follows `Copy` (a copy of one copies what it captured), it is printed as `Function`, and functions cannot be compared: `==` on them is an error.

A signature can also say what a function must take and give, in parentheses: `(Int -> Int)` takes an Int and gives an Int, `(@String, Int -> Boolean)` borrows a String (`@`), takes an Int and gives a Boolean.
```
apply_int f x :: (Int -> Int), Int -> Int = f x
adder n :: Int -> (Int -> Int) = \x -> x + n
all_short p a :: (@String -> Boolean), [String] -> Boolean = all p a

main =
    echo apply_int (\x -> x + 1) 4 # 5
    echo apply_int (\x -> "no") 4 # error: argument 1 of `apply_int` must be (Int -> Int), but a lambda gives String when called that way
    echo all_short (\s -> len s < 3) ["a"] # error: ... which borrows its argument 1 (`@`), but this is a lambda, which takes it
```
A definition without parameters is a value, and its trail may be a function's, written without parentheses: `inc :: Int -> Int = \x -> x + 1` checks the lambda as a declared result is checked, and `inc 1` is 2. (`name :: R` is the only way to declare a value; there is no `name :: -> R`.) In a trail it is the same: `a :: Int -> Int = double` is a name for a function, here an alias of `double`, while `a n :: Int -> Int = ...` is the function itself, and both are called `t.a 1`.

Like the other trails of a signature, these are checked where the function is given: each function the value may be must take that many arguments, borrow the ones marked `@`, and, called with values of those trails, give one of the result's trail. So the error is reported at the call, not inside the function that calls it. Write the trails the function will really be called with: one called with an `Any` is compiled for any value. A maybe (`(Int -> Int)?`, a function or void) is checked the same way; in an array (`[(Int -> Int)]`) the trail only says that the elements are functions, for now.

Like every function, a function given as a value is compiled for the arguments it gets, and so is the function it is given to: `map double xs` calls `double` directly, with nothing to look up. A variable may also hold one of several functions, or an array several of them; a call then picks the right one while the program runs:
```
inc x = x + 1
pick n = check n > 0:
    true -> double;
    false -> inc

main =
    echo (pick 1) 10 # 20
    fs = [double, inc, \x -> x * 100]
    echo [f 3 | f in fs] # [6, 4, 300]
```
Those functions must take the same number of arguments and borrow the same ones, as the definitions of one function must.

#### functions in fields

A field of a trail can hold a function. Declared `Function`, it takes any function, named or a lambda. Declared with the trails of a function, it takes only functions of the program declared with exactly those trails; in a field this needs no parentheses: `on_click :: Int -> Int`, or `on_key :: String, @Int -> Boolean` for one that borrows its second argument. A lambda written right there declares no trails, so it only goes in a field declared `Function`; a lambda whose trails were declared where it was made goes in a field declared with the same ones: `on_click = adder 10` with `adder n :: Int -> (Int -> Int) = \x -> x + n`, or `on_click = inc` with `inc :: Int -> Int = \x -> x + 1`.
```
double x :: Int -> Int = x * 2
triple x :: Int -> Int = x * 3

trail Button:
    label :: String
    on_click :: Int -> Int

trail Handler:
    run :: Function
    fire x = run x # inside the trail's functions, the field is called by its name

main =
    buttons = [Button {label = "a", on_click = double}, Button {label = "b", on_click = triple}]
    loop b in @buttons:
        echo b.on_click 5 # 10, then 15
    k = 100
    h = Handler {run = \x -> x + k}
    echo h.run 1 # 101
    echo h.fire 2 # 102
    Button {label = "c", on_click = \x -> x} # error: the field `on_click` of `Button` takes only functions declared `:: Int -> Int`
```
A field holding a function is called like a function of the trail: `b.on_click 5`. A value's trail is the same whichever function its field holds: `buttons` is an array of Buttons whose `on_click` differ. The compiler knows every function stored in a field anywhere in the program, and a call runs the one the value holds. So a call must suit every function stored in the field: with `run = double` in one Handler and `run = shout` in another, `h.run "x"` is an error of the program (argument 1 of `double` must be Int), even if `h` is the Handler that holds `shout`, since nothing in the program says which function a field holds. Keep functions that take different arguments in different fields. The same holds for any value that may be one of several functions, like `pick` above. A field declared `Int -> Int` holds only functions declared so, so its calls are checked against that declaration.

### trail definition

a trail describes a kind of value: what it holds, and what it can do. luna has no other types: every value, from `5` to a fruit, is described by a trail. Trail names start with an uppercase letter, like `Fruit` or `Int`. This is only a style that tells trails apart from other names, not a rule: `trail fruit` is correct too.

we now have these embedded trails:

- Any (this is the basic trail, all other trails follow it implicitly)
- Iterable (String, Array or Sequence)
- Sequence (lazy traversal, follows Iterable and Copy)
- Show (printable, it contains a textualize function and echo will call this function to get a printable String)
- Compare (contains a compare function for compare use)
- Copy (a pass for `copy`: only a value whose trail follows Copy can be copied with `copy x`)
- Array (for all arrays, it follow Iterable, Show)
- Numeric (for all numbers like integer and float, it follow Show and Compare)
- Int (for integer)
- Float
- String (for char sequences)
- Boolean (true and false)
- Void (like null in other languages)
- Function (a function used as a value, see "functions as values")

All the embedded trails that hold values follow Copy, all but Function follow Show (a function prints as `Function`), and numbers and strings follow Compare; an array follows them when its elements do. These trails are written in luna, in the standard library (`src/std/std.luna`): what each asks for (`trail Compare:` asks for `compare @other :: Self -> Int`), and which trails the embedded values follow (`trail Int follow Numeric, Copy:`). The embedded values themselves are machine values, which the compiler gives their functions, so ints and floats keep mixing: `1 + 0.5` is 1.5, since both are numbers.

```
sum a b :: Numeric, Numeric -> Numeric = a + b + 5 # correct
sum "hello" 5 # error, "hello" is not a number
```

the last line of any function will be treated as the return value, and its type will be seen as the return type. or you can use the ret keyword to return early.
you can use the following code to define a function that returns void.
```
foo _ :: Any -> Void = 5
```
although you write a 5 here, nothing will be returned since this function has a void return type. The 5 will be discarded when exiting this function.

#### create your own trails

```
# the embedded trail Show, as if it were written in luna (it is built in, so you do not write it)
trail Show:
    textualize :: String # no default value: every trail that follows Show must give one

trail Fruit follow Show:
    name :: String # name has no default value, so it is required: every fruit must be given a name
    peel :: Boolean = false # peel has a default value, so it can be left out
    textualize = copy name

# or you want a more specific trail
trail Warehouse follow Show:
    rack :: [Fruit]
    textualize = "count:[" + rack.textualize + "]"
    # if you dont want to give textualize an implementation, you can ignore here, but this means the place where you create the Warehouse must give it an implementation.

buy money :: Int -> Fruit = check true:
    money < 5 -> {name = 1}; # error, name must be string
    money == 5 -> {peel = true}; # error, required field is missing.
    money > 5 -> {name = "pineapple", peel = true}; # correct
    else -> {name = "grape", money = 5} # error, can not add extra fields

main = 
    echo (buy 6).name
    echo buy 6
    t = buy 6
    n = t.name # error, you can not move a value outside a trail structure unless you copy it.
    n = copy t.name # correct
    o = Fruit {name = "orange"} # the trail's name says what it is
```

this defines a trail Fruit, and the return type will be Fruit.

- **values.** `Fruit {name = "orange"}` makes a Fruit anywhere. A bare `{...}` works only where its trail is already known: a declared return trail (`-> Fruit`, as in `buy`), a parameter declared `:: Fruit`, or a global declared `test :: Fruit = {...}`. A field without a default must be given; giving a field the trail does not have, or a value of the wrong trail, is an error. `Fruit {}` takes every default.
- **fields.** `t.name` reads a field. Like `a !! i`, it gives the field itself, still inside `t`: you can read it, and to keep it you copy it (`copy t.name`). A field declared with a trail that does not say what its values are, such as `Any`, `Array` or `[Any]`, holds what the program stores in it: with `v :: Any`, `Box {v = 5}` and `Box {v = Fruit {...}}` make `v` an `Int` or a `Fruit`, and `b.v.name` works. The values stored in such a field, in every `Box` of the program, must have one trail at a time (`Fruit` and `Shop` together are an error).
- **a field with a default and a function without arguments are the same thing.** `peel :: Boolean = false` and `textualize = copy name` are both a name with a value. The value can use the other fields by name, borrowed (to keep one, it copies it: `textualize = copy name`), and is computed when the value is made, after the fields it uses; a `Fruit {...}` may give its own (`Fruit {name = "kiwi", textualize = "a kiwi"}`).
- **follow.** `trail Apple follow Fruit:` gives Apple the fields and functions of Fruit, plus its own, and an Apple can be given wherever a parameter or a result is declared `:: Fruit`. (A field or an array declared with `Fruit` holds Fruits only, for now: see "one trail at a time".) A trail can follow several: `trail Box follow Show, Compare:`.
- **trails as parameters.** `print any :: Show -> Void` accepts any value whose trail follows Show; the function is compiled for each trail it is used with.
- **one trail at a time.** An array holds values of one trail, and all the branches of a `check` give the same trail: `[Fruit {name = "a"}, Warehouse {rack = []}]` is an error for now.
- **echo.** `echo` prints a value with its `textualize`. A value whose trail does not follow Show prints its trail name (`Fruit`).
- **Copy.** `copy x` only accepts a value whose trail follows Copy, and copies it field by field, so every field must follow Copy too. Following Copy never changes what a program does: `y = x` still moves `x`. Only the embedded Int, Float, Boolean and Void are copied by themselves.
- **Compare.** A trail that follows Compare gives `compare @other :: Self -> Int`, called on a value: `a.compare b` is -1 if `a` comes first, 0 if they are equal, 1 if `b` comes first. `<`, `<=`, `>`, `>=`, `==` and `!=` all come from it (`a < b` means `a.compare b < 0`), so only trails that follow Compare can be compared, or used as `check` patterns, and only with values of the same trail. An operator only reads its operands, which is why `other` is borrowed (`@other`). `Self` means the trail itself (or one that follows it).
- **Numeric.** A trail that follows Numeric plays like a number: it gives `add`, `sub`, `mul` and `div` (each like `add @other :: Self -> Self`), `compare` and `textualize`, and then `a + b` means `a.add b`, for two values of the same trail. A trail that also gives `mod @other :: Self -> Self` can use `%` (`a % b` means `a.mod b`); Numeric does not ask for it. Still, only the embedded numbers are copied by themselves. For now, only the embedded trails follow Iterable and Array.
- **not yet.** A trail follows others only in its own `trail ... follow ...:` line; giving an existing trail (like String) a new trail elsewhere will come later.

the trail name must be unique in current scope, can not have same identical name with any other external or internal trail or functions.

```
# assume we have another file food.luna and it contains a Fruit trail as well.
| food#Fruit > # will cause an error, since we already have a Fruit trail here
| food > # acceptable, since you have to write Int -> food.Fruit, this will not be confused with mine.
| food#Fruit > OtherFruit # acceptable, this changed its identical name.

test = { x = "a", y = "b" } # error, compiler should tell user that this unknown structure needs a name and stop compiling

test :: Fruit = { name = "orange" } # correct

```
if user trails following the internal trails like Numeric, it should also plays like a number, but still only built-ins (int, float) are under the copy by default.

trail fields can use their own trail, allowing the recursive trails, but if user did so, the field type will goes T?, which will have a void value to avoid creating endless chains.

#### declare functions inside the trail

Inside a trail, its fields and functions are visible by name (they are the value's own), and a function of a trail is called on a value: `t.print x`, or `(Test {}).print x`. A function declared without a body, like `compare` below, is one the trails that follow must give: a value of a trail that leaves one out cannot be made, and a `{...}` cannot give a function with parameters. A field's default cannot call the trail's functions, since the value is not made yet.

A function of a trail can do what any function does: it can have several definitions, tried from top to bottom (`describe n :: Int -> String = ...` and `describe n :: String -> String = ...`), take arrays apart with patterns (`total (x:xs) = x + total xs` and `total [] = 0`), and be called in a chain (`echo b.total reverse xs` is `echo (b.total (reverse xs))`). A trail that follows another may give definitions of the same function: they are tried first, then the inherited ones.
```
trail Test:
    print any :: Show -> Void = echo any

# the embedded trail Compare, as if it were written in luna (it is built in, so you do not write it)
trail Compare:
    compare @other :: Self -> Int # no body: every trail that follows Compare must give one
```

and Ordering shoule be a enum, this will comes later, now you can use Int instead.

#### void and maybe types

void is the one "nothing" value, and `echo` prints it as `void`. A function that gives a value on some paths and void on others has a *maybe* type: `head [1, 2]` is an `Int?`, because head gives void for an empty array. The compiler finds maybe types by itself.

- void flows through operators: `head [] + 1` is void.
- Where a real value is needed (an argument that does not accept void, the end of a range, a declared return type), a maybe value is an error until you handle the void case with a check:
```
first_or_zero a =
    h = head a
    check h:
        void -> 0;
        else -> h # here h is an Int, not an Int?
```
`void ->` only matches void.

A maybe type can be written too, with `?` after an embedded trail: `half n :: Int -> Int?` may give void, `or_zero x :: Int? -> Int` accepts void, and a field `nickname :: String?` may hold void. A trail of your own cannot take a `?` yet (`Fruit?` will come later).

#### does a value follow a trail? `:?`

`value :? Trail` is true when the value follows the trail, like `instanceof` in Java. Every value follows Any, so `anything :? Any` is always true.
```
trail Fruit follow Show:
    name :: String
    textualize = copy name

trail Apple follow Fruit:
    crisp :: Boolean = true

main =
    echo ("hello" :? String) # true
    echo ("hello" :? Int) # false
    echo (5 :? Numeric) # true
    echo ([1, 2] :? [Int]) # true
    a = Apple {name = "fuji"}
    echo (a :? Fruit) # true: Apple follows Fruit
    echo (a :? Show) # true: Fruit follows Show
    echo (a :? Compare) # false
    h = head [1, 2]
    echo (h :? Int) # true: h is an Int? that holds 1
    echo (a :? Any) # true: everything follows Any
```

- the trail on the right is written as in a signature: an embedded trail (`Int`, `Numeric`, `Show`, `Iterable`, ...), a trail of the program (`Fruit`, or `food.Fruit` from a linked file), an array (`[Int]`) or a maybe type (`Int?`).
- a value follows its own trail and every trail that trail follows, as its `follow` line (or `src/std/std.luna`, for the embedded ones) says. An array follows `[T]` when its elements are declared as `T`s, not when they only happen to be: `[1, 2] :? [Numeric]` is true, but an array of `Int?` is not `:? [Int]`, even with no void in it.
- the compiler knows the answer for most values. Only a value that may be of several trails, like the `Int?` above or a `check` that gives a string or a number, is tested while the program runs.
- `:?` only reads the value, like `==`: after `s :? String`, `s` is still usable.
- `:?` binds like `==`, and cannot be chained with it: `x + 1 :? Int` tests `x + 1`, and `x :? Int == true` needs parentheses.
- it does not change what a variable is: after `check x :? Int:` with `true -> ...`, `x` keeps its type in that branch.

### multiple files and how to link them

sometimes you can not write all the codes into single file, so here's the solution for a large project.

for example:

```
src - main.luna
    - entity
        - try.luna
        - entity.luna
    - test
        - test.luna
```
in entity.luna
```
pred a = a - 1
process a = a + 10
next a = a + 1
```
now you want to use the pred in main.luna
```
# the search root is where the main entry file is, in this example, src will be the root path.
# since entity has the same name of the directory, you can only write the entity here
| entity > et # this must be placed at the top of the file, et is an alias for entity and its optional.
# but for try.luna, you have to write the full path
| entity/try > try 

echo et.pred 5 # get 4
```
for partically link
```
| entity#pred, next > # only links pred and next
# if you want to give them alias
| entity#pred, next > p, n # the alias will match the read symbols pair by pair

echo pred 5 # get 4
```

you are no need to write all files when using ``lunac``, you only provides the main.luna(or other file contains the ``main`` entry), compiler will find others automatically.

a few more rules:

- without `>`, a whole file is used under its file name: after `| entity/try`, write `try.pred`.
- each file only sees its own definitions, the files it links, and the standard library. So two files can define the same name, and a linked file does not see the definitions of main.luna unless it links main.luna.
- a linked file can link other files too (its paths also start at the folder of main.luna), and files may link each other.
- a name defined in a file cannot also be linked into it by name: give the linked one another name with `>`.

#### File-private functions

A leading `_` on a function declaration limits access to the defining file. Use the name without that marker for calls, recursion and function values.

```luna
# math_ops.luna
_double x = x * 2
quadruple x = double (double x)
```

```luna
# main.luna
| math_ops > ops
main = echo (ops.quadruple 3)  # 12
```

The compiler rejects `ops.double`, `ops._double` and `| math_ops#double`, even with an alias. Private functions are excluded from shared library exports, including explicit `--export` requests. All overloads of a name must agree on visibility. The same rule applies to trail methods. Underscores in parameter, local variable and field names remain part of the name.

## chapter 2. internal values and functions

since we have numeric, string and array, now we need some functions to help us do more things. They are written in luna itself, in the standard library (`src/std/std.luna`, see chapter 4), on top of a few primitives the compiler gives:
```
a = [1, 2, 3]
hi = "hello"
main =
    echo (len a) # 3
    echo (head a) # 1
    echo (tail a) # [2, 3]
    echo (len hi) # 5
    echo (head hi) # "h"
    echo (tail hi) # "ello"
    echo (init a) # [1, 2]
    echo (last a) # 3
    echo (init hi) # "hell"
    echo (last hi) # "o"
    echo (reverse a) # [3, 2, 1]
    echo (reverse hi) # "olleh"
    echo (head []) # void
    echo (copy a) # [1, 2, 3]
    echo (slice a 1 3) # [2, 3]
    echo (slice hi 1 3) # "el"
    echo (at a 0) # 1
```
len returns the length of an iterable object.
head grabs the first element in an iterable object, tail grabs the rest.
init grabs all the elements except the last one, and last only grabs the last one.
reverse gives the elements in the opposite order.
head, tail, init and last give void when there is no element.
copy gives a copy of a value whose trail follows Copy, as all the embedded ones do (see chapter 3 and "trail definition").
slice gives the elements from the first position up to (not including) the second; positions outside the array or string are moved to its ends, so `slice a 1 99` is everything after the first.
at gives the element at a position, like `!!`, but a position outside stops the program with an `IndexError` instead of giving void, so its result is never void.

These functions only read what they are given (it is borrowed), and give copies: `head names` is a copy of the first name, and `names` keeps all of its own. So the elements must follow Copy. `!!` gives the element itself instead (see chapter 3).

`len`, `slice`, `at` and `copy` are the few things only the machine can do with the embedded values, so the compiler gives them. `src/std/std.luna` declares them as `native` functions of the embedded trails, where `Self` is the type of the value and `Element` the type of its elements (a string's are strings); everything else is written in luna on top of them:
```
trail Array follow Show, Copy, Iterable:
    native len :: Int
    native slice from to :: Int, Int -> Self
    native at i :: Int -> Element

head @a :: Iterable? = copy (a !! 0)
```
`echo` is written in luna the same way: it prints `text x`, what the value shows (its `textualize`, or the name of a trail that does not follow Show), and a newline.

A string is a sequence of characters, not bytes: `len "héllo"` is 5 and `"héllo" !! 1` is `"é"`.

A program that defines a function with the same name as an internal one (like `head (x:xs) = x` above) uses its own.

## chapter 3. ownership

luna has no garbage collector, and you never free memory yourself. Instead, every value has exactly one owner: the variable that holds it. When the owner is done (its function ends, or the round of the loop it lives in), the value is freed. This works like Rust.

### moving

Giving a value to someone else **moves** it, and the old name can no longer be used:
```
main =
    s = "hello"
    t = s # the string moves to t
    echo t # hello
    echo s # error: `s` is used after its value was moved
```
A value moves when you:

- bind it to another name (`t = s`)
- pass it to a function (`f s`)
- return it, or put it in an array (`[s]`)
- give it to `++`, `**`, or to a loop or list comprehension that goes through it

A move copies nothing: the new owner gets the very same value. So `x = x ++ [4]` adds to the old array without copying it. Giving a name a new value (`s = "again"`) makes it usable again.

Numbers are different: `Int`, `Float`, `Boolean` and `Void` values (and mixes of them, like `Numeric`) are **copied** instead, because copying a number costs no more than moving it. They follow the `Copy` *trail*, a mark that says what a type can do:
```
n = 5
m = n
echo (n + m) # 10, n is still usable
```

### borrowing

A parameter marked with `@` only **borrows** its argument: the caller keeps it.
```
greet @name = "hello " + name

main =
    s = "luna"
    echo (greet s) # hello luna
    echo s # luna: greet only borrowed s
```
Inside the function, a borrowed parameter still belongs to the caller, so it is read-only:

- you can read it, and lend it on to another `@` parameter: `total @a = sum a` is fine, because `sum` borrows too
- you cannot give it a new value: `@a` with `a = 1` in the body is an error
- you cannot give it away: `keep @a = a` and `wrap @a = [a]` are errors

To keep something borrowed, ask for a copy: `keep @a = copy a`. `copy` is the only way luna copies a string or an array, so you always see where copies happen.

All the definitions of a function with the same number of arguments must borrow the same ones, because a call cannot know in advance which definition it will reach.

### loops

A loop over an array takes it: each element moves into the loop variable. To keep the array, borrow it with `@`:
```
main =
    names = ["ann", "bob"]
    loop n in @names: # borrows names
        echo n
    echo names # still usable
    loop n in names: # takes names: each element moves into n
        echo (n + "!")
```
List comprehensions work the same way: `[len w | w in @names]` borrows `names`, `[w + "!" | w in names]` takes it. The variable of a loop over `@names` is a borrowed element: it cannot get a new value or be given away.

### elements

`a !! i` gives you the element itself, still inside `a`, not a copy. You can read it, but to keep it you need a copy:
```
main =
    names = ["ann", "bob"]
    echo (names !! 0) # fine: only reading
    first = names !! 0 # error: the element is still inside names
    first = copy (names !! 0) # fine
    first = head names # fine too: head gives a copy
```
Numbers are copied as usual, so `x = [1, 2] !! 0` is fine. A field is the same: `t.name` is the field itself, still inside `t`, so `n = t.name` is an error and `n = copy t.name` is fine.

### while something is borrowed

While something is borrowed, its owner must keep it. You cannot move it, or give it a new value, until the borrow is over:
```
f @x y = x + y

main =
    s = "x"
    echo (f s s) # error: the second s would move s while f borrows it
    names = ["ann"]
    loop n in @names:
        names = [] # error: names is borrowed by the loop
```

`Copy` is one of the embedded trails (see "trail definition" in chapter 1).

## chapter 4. standard library

Use `| http` for the [HTTP client, parser and loopback server](docs/http.md).
Start the [local server](samples/http_server.luna) and send a message from
the [desktop client](samples/http_client.luna). The client supports HTTP and HTTPS, synchronous and background requests, and UTF-8 bodies.

The [application guide](docs/development.md) covers tasks, `Result`, generics, `| json`, `| fs`, `| path` and offline source packages. The [views example](samples/views.luna) combines a tree, a scrollable table and a modal dialog.

Use `| math` to access the bundled [math module](docs/math.md). It provides trigonometry, powers, logarithms, interpolation and 3D vectors. For example, `math.length (math.vec3 3 4 0)` returns `5.0`. Project files named `math.luna` or `math/math.luna` take precedence.

These functions are written in luna itself (`src/std/std.luna`) and come with every program; only the ones a program uses end up in its executable. A program that defines a function with the same name uses its own definition instead.

| function | what it gives | its array or string |
|---|---|---|
| `sqrt x` | square root of an Int or Float, returned as a Float. A negative input gives NaN | |
| `abs x` | the distance from zero | |
| `max a b`, `min a b` | the larger, the smaller of two values that can be compared | |
| `sum a`, `product a` | the sum (0 if empty), the product (1 if empty) | borrowed |
| `average a` | the average as a float, or void if empty | borrowed |
| `maximum a`, `minimum a` | the largest, the smallest element, or void if empty | taken |
| `contains a x`, `count a x` | whether `a` has an element equal to `x`, how many | borrowed |
| `index_of a x` | the position of the first element equal to `x`, or void | borrowed |
| `remove a x` | the elements not equal to `x` | taken |
| `take n a`, `drop n a` | the first `n` elements, the elements after them | taken |
| `flatten a` | the arrays in `a` joined: `flatten [[1], [2, 3]]` is `[1, 2, 3]` | taken |
| `is_empty a` | whether there are no elements | borrowed |
| `join a sep` | the strings joined with `sep`: `join ["a", "b"] ", "` is `"a, b"` | borrowed |
| `split s sep` | the parts between the characters `sep`: `split "a,b" ","` is `["a", "b"]` | borrowed |
| `repeat s n` | `s` repeated `n` times | borrowed |

"borrowed" means the caller keeps the array (`@a`); "taken" means it moves in, because the result is made of its elements.

These take a function (see "functions as values" in chapter 1), a named one or a lambda:

| function | what it gives | its array or string |
|---|---|---|
| `map f a` | `f` applied to every element: `map double [1, 2]` is `[2, 4]` | taken |
| `filter p a` | the elements for which `p` is true: `filter (\x -> x > 1) [1, 2, 3]` is `[2, 3]` | taken |
| `fold f acc a` | `f` applied to the result so far and each element in turn, starting from `acc`: `fold (\total x -> total + x) 0 [1, 2, 3]` is 6 | taken |
| `any p a`, `all p a` | whether `p` is true for at least one element, for every element | borrowed |
| `find p a` | the first element for which `p` is true (a copy), or void | borrowed |

`filter`, `any`, `all` and `find` lend each element to `p`, which only tests it. For numbers any function will do; for other elements, `p` must borrow its parameter: `filter (\@s -> len s > 3) words`.

### sorting

| function | what it gives | its array |
|---|---|---|
| `sort a` | the elements from first to last: numbers from the smallest, strings in dictionary order, values of a trail by its `compare` | taken |
| `sort_by key a` | the elements ordered by what `key` gives for each: `sort_by (\x -> -x) [1, 3, 2]` is `[3, 2, 1]` | taken |
| `sort_order a` | the positions of the elements in sorted order: `sort_order [30, 10, 20]` is `[1, 2, 0]` | borrowed |
| `arrange a order` | the elements in the order of the positions in `order`: `arrange ["a", "b", "c"] [2, 0, 1]` is `["c", "a", "b"]` | taken |

Sorting is stable: equal elements (or equal keys) keep their order. `key` gets each element lent, like `p` above, so for elements that are not numbers it borrows its parameter: `sort_by (\@p -> p.age) people`. `arrange` moves each element to its new place without copying, so `order` must name every position exactly once; otherwise the program stops with a `ValueError`. `sort` is `arrange a (sort_order a)`, written in luna (a merge sort of the positions).

The functions that compare values (`max`, `min`, `maximum`, `minimum`, `contains`, `count`, `index_of`, `remove`) work for every trail that follows Compare, the ones a program defines too: `max (Money {cents = 150}) (Money {cents = 999})`. The ones that add up numbers (`sum`, `product`, `average`, `abs`) start from 0 or 1, so they are for the embedded numbers.

### maps

A map gives each of its keys a value. It is written in luna (`src/std/stdd.luna`), as an array of entries kept in the order of their keys, so `[]` is the empty map:
```
main =
    stock = put (put (put [] "pear" 5) "apple" 3) "fig" 1
    echo stock # [apple: 3, fig: 1, pear: 5]
    echo get stock "apple" # 3
    echo get stock "kiwi" # void
    stock = delete stock "fig"
    loop e in @stock:
        echo (e.key + " " + e.value.textualize)
```

| function | what it gives | its map |
|---|---|---|
| `put m key value` | the map with `key` holding `value`: the old entry for `key` is replaced, or a new one put where its key goes | taken |
| `get m key` | the value `key` holds (a copy), or void if it has none | borrowed |
| `has_key m key` | whether `m` has an entry for `key` | borrowed |
| `delete m key` | the map without the entry for `key` | taken |
| `keys m`, `values m` | the keys, the values (copies), in the order of the keys | borrowed |

Each entry is an `Entry {key = ..., value = ...}`, a trail of the library that follows Show (`echo` prints `key: value`) and Copy. Being an array, a map has `len`, and loops and list comprehensions go through its entries. Keys are compared with `<`: numbers, strings, or values of a trail that follows Compare. Finding a key halves the entries to look at each step (O(log n)); `put` and `delete` move the entries into their new places without copying them (O(n)). A program that defines its own `Entry` uses its own, and the library keeps its one.

For now, the fields of `Entry` hold everything every map of the program stores in them (see "fields" in chapter 1). Maps of numbers and strings can be mixed in one program, but a program whose maps hold values of a trail should give all its maps the same kinds of keys and values.

### input and output

A program reads its input, its arguments and files, and writes files, with these functions:

| function | what it gives |
|---|---|
| `read_line` | the next line of the input (stdin), without its line ending, or void when the input has ended |
| `read_all` | the rest of the input, all at once |
| `print s` | prints the string `s` without a newline after it (`echo` adds one) |
| `args` | the arguments the program was started with, as an array of strings (not the program's own name) |
| `read_file path` | what the file at `path` holds, or void if it cannot be read |
| `write_file path text` | makes the file at `path` hold `text`, creating it or replacing what it held: whether that worked |
| `exit code` | ends the program right away, with `code` as its exit code (0 means it went well) |
| `lines s` | the lines of `s`: `lines "a\nb\n"` is `["a", "b"]` (`\r\n` line endings work too) |
| `to_int s`, `to_float s` | the number written in `s`, or void if it is not one: `to_int "-42"` is -42, `to_float "2.5"` is 2.5 |

```
main =
    print "what is your name? "
    name = read_line
    check name:
        void -> echo "goodbye";
        else -> echo ("hello " + name)
```
What the program printed shows before it waits for input, so the question is there before you type the answer. `read_line`, `read_file`, `to_int` and `to_float` may give void, so a `check` handles that before the value is used (see "void and maybe types"). Paths start at the folder the program runs in.

```
# sum.luna: the total of the numbers in each file it is given, one per line
number s =
    n = to_int s
    check n:
        void -> 0;
        else -> n

main =
    loop path in args:
        text = read_file path
        check text:
            void -> echo ("cannot read " + path);
            else -> echo (sum [number line | line in lines text])
```
`lunac sum.luna -r -- a.txt b.txt` builds it and runs it with the arguments `a.txt` and `b.txt`.

`read_line`, `read_all`, `print`, `args`, `read_file`, `write_file` and `exit` reach outside the program, so the runtime gives them: `src/std/std.luna` declares them with `native` in front, as a signature without a body (`native read_line :: String?`). So does `concat parts`, which joins an array of strings into one, copying each once. Only the standard library can declare native functions. `lines`, `to_int` and `to_float` are written in luna, like the rest of the library.

### windows

Run `lunac samples/soft_gui.luna -r` to explore the [soft UI example](samples/soft_gui.luna).
Nest `row`, `column` and `flex` containers, distribute free space with `grow` and
customize corners, font sizes and motion with `styled`. Try the Motion switch
to compare transitions. See the [GUI guide](docs/gui.md) and [preview](docs/soft-gui.png).

A program can open windows, draw in them and react to the mouse and the keyboard, with the functions of `src/std/gui.luna` (see `docs/gui.md`). Luna draws every pixel itself, so a program looks the same on every system: on macOS a window is an AppKit window whose pixels go to the screen through Metal, and on Windows it is a Win32 window.
```
trail Counter:
    count :: Int = 0

view @s :: Counter -> Array = [
    label ("clicks: " + text s.count),
    button "+1" (\s -> Counter {count = s.count + 1})]

main =
    last = run "Counter" 400 300 (Counter {}) view
    echo last.count
```
