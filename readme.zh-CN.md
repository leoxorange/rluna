# 关于 Luna

[English](readme.md) | 简体中文 | [繁體中文](readme.zh-TW.md)

## 第 0 章 关于 luna

luna 是一门类似 haskell 的语言。它的核心理念是尽可能少用关键字，让你写下的一切看起来都像一个公式。数据流过你为它设计的管道，最终变成你想要的形状。这就是这门语言的工作方式，也正因如此，luna 有一些与其他语言不同的地方。

### 使用编译器

`lunac` 把一个 `.luna` 文件编译成可执行文件。它不依赖任何其他工具：不需要汇编器、链接器，也不需要 LLVM。

```
lunac hello.luna                       # 生成可执行文件 `hello`
lunac hello.luna -o out -r             # 生成 `out` 并运行它
lunac sum.luna -r -- a.txt b.txt       # 运行它，并传给它参数 a.txt 和 b.txt
lunac hello.luna --target=windows-x64  # 生成 64 位 Windows 程序 hello.exe
lunac hello.luna --emit=ast,ir,asm     # 同时输出语法树、中间表示（IR）和机器码
```

目标平台有 `macos-arm64`（Apple 芯片的 Mac）、`windows-x64` 和 `linux-x64`（glibc 2.34+）。不写 `--target` 时，lunac 为它当前运行的系统编译。

使用 `--cpu=native` 可针对当前 CPU 生成机器码。分发程序时建议使用默认设置，以兼容目标平台上的其他处理器。详见 [SIMD、FMA 和性能测试](docs/compiler.md#numeric-code-generation)。

用两次 `clock_us` 的差值测量耗时（微秒）。编译时加 `--profile` 可在程序正常退出后从标准错误读取函数调用次数和耗时。大型独立浮点数组运算默认最多分为 4 个任务，可用 `--threads=1` 对照单任务性能。

用 `--shared` 将独立的数值函数编译成 `.dll`、`.dylib` 或 `.so`，用 `dyn_open` 和 `dyn_symbol` 动态调用原生库。详见[动态库、CUDA 驱动示例与 GUI 显示](docs/libraries.md)。

### 编辑器支持

`editors/vscode` 是一个 Visual Studio Code 扩展，可以为 luna 代码提供语法高亮。使用时，在这个仓库的根目录把它链接到 VS Code 的扩展文件夹，然后重新加载 VS Code（Windows 和其他方式见 `editors/vscode/README.md`）：

```
ln -s "$PWD/editors/vscode" ~/.vscode/extensions/luna
```

## 第 1 章 基本语法

### 计算

```
echo (5 > 6) # false
echo (5 == 5) # true
echo (4 < 10) # true
foo :: Boolean = 5 > 6 # foo 是 false
echo (7 / 2) # 3.5，`/` 的结果总是浮点数
echo (7 * 2) # 14，整数与整数做 + - * 仍是整数
echo (1 + 0.5) # 1.5，整数与浮点数运算得到浮点数
echo (7 % 3) # 1，余数：`%` 用于两个整数
echo (-7 % 3) # 2，余数的符号与右边相同，就像 haskell 的 mod
echo (1 < 2 && 2 < 3) # true：两边都为真
echo (5 > 6 || 4 < 10) # true：有一边为真
echo (!(5 > 6)) # true：`!` 把 false 变成 true，把 true 变成 false
```

`+` 也可以连接两个字符串：`"con" + "cat"` 是 `"concat"`。字符串之间用 `<` 和 `>` 按字母顺序比较。

`&&` 和 `||` 接受两个布尔值，优先级低于比较运算符，`&&` 又高于 `||`：`a || b && c` 就是 `a || (b && c)`。只有当左边不能决定结果时，才会计算右边：在 `x != 0 && 10 / x > 1` 中，只有 `x` 不是 0 时才会做除法。`!b` 把一个布尔值反过来。它的优先级和 `-` 一样，高于其他运算符：`!a && b` 就是 `(!a) && b`，`!even 3` 就是 `!(even 3)`。（`!!` 用来取数组的元素，所以取反两次要写成 `!(!b)`。）

`%` 的优先级和 `*`、`/` 一样：`1 + 10 % 4 * 3` 是 7。它的结果在 0 和右边之间，所以即使 `i` 是 0，`(i - 1) % 12` 也仍然落在钟面上。`x % 0` 会以 `ZeroDivisionError` 结束程序。

### 符号定义

```
sum = 1
foo = 10 + 8 * 7 # foo 是 66，空格不是必需的，只是为了好看
echo foo # foo 是 66
foo = (5 + 1)*6 # 现在 foo 变成 36，这样就能轻松地重新定义 foo
echo foo # foo 是 36
```
这不仅仅是变量定义。这门语言像 haskell 一样工作：这里的 sum 也可以看作一个函数，它不接受参数，但总是返回 1。每一步计算都遵循四则运算；在 alpha 版本中还没有更高级的运算。

定义从第 1 列开始。重新定义一个符号会替换之前的定义（编译器会给出警告）。值是常量的符号（比如上面的 `foo`）在编译时就会算好，使用它没有任何开销。会做事情的符号（比如 `banner = echo "welcome"`）则在每次使用时都会执行。

以 **#** 开头表示单行注释。

我们还有一些方便使用的内置符号：
```
PI # 3.141592654...
infinite # 所有数都比它小
-infinite # 所有数都比它大
```
它们不能被重新定义。

### 数组定义

这部分我想要 haskell 的风格。
和其他语言一样，数组位置从 0 开始，并且所有数组都是不可变的。一个数组的所有元素类型相同。
```
a = [1, 2, 3] # 这是一个数组
b = a ++ [4, 5] # 这会创建一个新数组 [1,2,3,4,5]，而不是修改旧数组
c = [1, 2, 3] ** [4, 5] # [4, 10, 3]：逐个元素相乘，较长数组多出的元素保留下来
d = [0..5] # 这会创建数组 [0, 1, 2, 3, 4]
```

`++` 和 `**` 会拿走交给它们的数组：元素被移动到新数组里，所以没有任何复制，执行 `b = a ++ [4, 5]` 之后 `a` 就不能再用了。第 3 章会解释这一点，以及如何保留 `a`。

#### 列表推导式

列表推导式按规则构造一个数组：
```
a = [x | x in [0..5]] # [0, 1, 2, 3, 4]
a = [x * 2 | x in [0..5]] # [0, 2, 4, 6, 8]
a = [x * x| x in [0..5]] # [0, 1, 4, 9, 16]

# a 是 [0, 1, 4, 9, 16]
echo (a !! 4) # 取出数组 a 中位置 4 的元素，也就是 16
echo (a !! 9) # void：没有位置 9
```

`|` 后面是生成器（`x in ...`）和条件：
```
big = [x | x in [0..10], x > 5] # [6, 7, 8, 9]：只保留条件为真的元素
pairs = [x * y | x in [1..3], y in [10..12]] # [10, 11, 20, 22]：每个 x 搭配每个 y
flat = [y | part in [[1, 2], [3]], y in part] # [1, 2, 3]：后面的生成器可以使用前面的
firsts = [x | i, x in [5, 6, 7, 8], i < 2] # [5, 6]：`i, x` 同时给出 x 的位置
chars = [c | c in "héllo"] # ["h", "é", "l", "l", "o"]：字符串是字符的序列
```
#### 惰性序列

普通区间和列表推导式会立即构造数组。`[a..infinite]` 和 `lazy_range a b` 生成惰性序列 `Sequence`，后者不包含终点 `b`。只要有一个生成器使用序列，整个推导式就按需生成元素。

```luna
main =
    odds = [x * x | x in [1..infinite], x % 2 == 1]
    echo prefix odds 2                # [1, 9]
    echo take 4 odds                  # [1, 9, 25, 49]
    echo take 3 (lazy_range 10 12)    # [10, 11]
```

创建序列时，Luna 会求值第一个数据源并保存捕获值的快照。遍历时才按生成器顺序计算条件和结果。若内层生成器无限，外层就可能一直停在同一项。

`take n xs` 接收序列的所有权并返回数组，`prefix xs n` 借用序列。每次遍历都从头计算，副作用也会重复发生。序列不缓存结果。数量小于或等于零时不会请求任何元素。

`map`、`filter` 和 `drop` 保持惰性。`head`、`xs !! i`、`loop`、`any`、`all` 和 `find` 可以提前停止。若过滤条件始终不成立，寻找下一项的过程可能不会结束。`fold` 适用于能遍历完的序列。

数组的内置函数见下一章。

#### 数组模式

有了数组，我们就有了一种新的参数声明方式：
```
# 这个例子展示内置函数 head 是如何工作的
head (x:xs) = x
head [] = void
```
(x:xs) 是一种特殊的参数模式，匹配至少有一个元素的数组：x 代表第一个元素，xs 代表剩下的部分。如果数组只有一个元素，xs 就是 `[]`。你也可以写 (x:y:xs)：x 仍然代表第一个，y 代表第二个，xs 代表剩下的部分。拆开数组不复制任何东西：元素移动到 x 和 y 中，xs 是同一个数组剩下的部分，就在原来的位置，所以用 (x:xs) 遍历一个很长的数组的函数，每个元素只花一步。

head [] 匹配空数组，什么也不做。

定义从上到下依次尝试，所以这样也可以：
```
sum (x:xs) = x + sum xs
sum [] = 0
```
如果一个函数用 (x:xs) 拆开数组，却没有为 `[]` 写定义，编译器会警告你：用空数组调用它会让程序停止。

### 条件

流程控制对任何语言都是必需的，所以我们为此准备了一套强大的机制。
```
foo = 5
pred a = a - 1
test _ = check _: # _ 是一个隐藏的参数符号，用于你不想起名字的参数，它只在这个函数里有效
    1 -> echo "success";
    else -> test (pred _)

main = test foo
```
check 关键字的作用类似 kotlin 或 rust 中的 match。上面的代码会循环 5 次才输出 success。
```
check [可枚举类型 | numeric | string]:
    条件1 -> [表达式];
    条件2 -> [表达式];
    else -> [表达式]
```
check 的主体必须缩进：每个分支各占一行，用 `;` 分隔。
如果检查的是数值或字符串，或者上面的分支没有覆盖所有情况，就必须写 **else** 分支。对布尔值的 check 如果同时有 `true ->` 和 `false ->`，就不需要 else：
```
sign n = check n < 0:
    true -> "negative";
    false -> "not negative"
```
check 可以嵌套在分支里，它的分支要缩进得更深。check 的最后一个分支后面没有 `;`，嵌套的 check 也一样这样结束：下一行如果和外层分支对齐，就是外层的下一个分支。
```
both a b = check a:
    true -> check b:
        true -> "both";
        false -> "only a"
    false -> "not a"
```

### if

只有两种情况时，用 `check` 就有点重了。`if` 接受一个布尔值，运行两个块中的一个：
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

- 块写在 `if cond:` 下面的行，缩进要比 `if` 所在的行更深。`else:` 单独占一行，和 `if` 所在的行对齐，它的块写在下面。`else if cond:` 可以再加一个条件。
- 条件必须是 Boolean。maybe 值（`Boolean?`）需要先用 `check` 处理 void 的情况。
- 和 `check` 一样，运行的那个块的最后一行就是 `if` 的值。只关心真的情况时可以省略 `else`；这时条件为假会得到 void，所以 `half n = if n % 2 == 0:` 下面写 `n / 2`，得到的是 `Float?`。
- 块是一个独立的作用域，和循环体一样：块里创建的变量只在块里存在。块给外面的变量一个新值，`if` 之后这个变量会保留这个值：`if x > 0:` 下面写 `total = total + x` 就会累加到 `total`。
- `if` 可以嵌套在块里、`check` 的分支里，或者放进括号：`echo (if n > 4:` ... `)`。
- 列表推导式里的 `if` 不能给变量新值：推导式的每个元素都是独立生成的。

### 循环

递归的开销很大，尤其是很深的递归，所以这里有一种简单的重复方式。
```
main =
    loop x in [0..5]: # [0..5] 表示 0, 1, 2, 3, 4
        echo x
    total = 0
    loop x in [1, 2, 3]: # 循环可以遍历数组
        total = total + x
    echo total # 6
    loop i, c in "abc": # 也可以遍历字符串；`i, c` 同时给出位置
        echo i # 0, 1, 2
```
循环体必须缩进。

- 在循环体里创建的变量只存在于循环体内，并且每一轮都是新的。
- 循环体修改的外部变量（上面的 `total`）会把值从这一轮带到下一轮，循环结束后也保留。
- 遍历范围的循环变量始终是整数：你可以给它另一个整数（`x = 40`），但给它字符串是错误的。

`over` 立即结束循环，`jump` 跳过这一轮剩下的部分，继续下一轮。两者都作用于包围它们的最内层循环：
```
main =
    loop x in [1, 2, 3, 4, 5, 6]:
        if x % 2 == 0:
            jump # 跳过偶数
        if x > 4:
            over # 到 5 停下
        echo x # 1, 3
    loop i in [0..infinite]: # 0, 1, 2, ……只要循环还在继续
        if i * i > 50:
            echo i # 8
            over
```
- `over` 和 `jump` 可以用在循环体的任何地方，包括 `check` 或 `if` 里面，但不能用在列表推导式里，因为它不是循环。
- 循环体修改的外部变量，保留它在 `over` 或 `jump` 那一刻的值。
- 可以把 `[0..infinite]` 保存到变量。直接用 `loop` 遍历这个区间时，编译器使用计数器。可以用 `over` 或 `ret` 提前结束。区间上界为 64 位有符号整数的最大值，不含上界。

### 函数定义与调用

```
b = 10
sum a b = a + b
summon a = check a:
    1 -> summon (sum a 9);
    10 -> echo "summon successfully";
    else -> echo "summon failed"

main =
    summon 1 # 会输出 summon successfully
    summon 2 # 会输出 summon failed
```
现在 sum 接受两个参数 **a** 和 **b**，返回 a 加 b。
函数体在另一个定义开始时结束。
可以看到，sum 上面已经有一个 b，但 sum 自己也有一个参数 b，并且在函数体中使用了 b 这个符号。这叫作“名称遮蔽”（全局作用域(参数作用域(函数体作用域))）：查找符号时会从最里层开始，一层一层向外直到全局；如果找遍了都找不到，就会抛出 “SymbolNotFoundError” 错误。
函数可以有多个定义（重载），只要参数个数不同或类型定义不同。

和其他语言一样，**main** 函数是程序的入口，缺少 main 函数是错误。这里的示例代码只是为了演示，并不是真正的项目代码。

有了重载，函数定义还可以这样玩：
```
test a :: Numeric -> Void = echo "winning"
test _ = echo "nothing left"
```
这个函数有两个定义，所以 test 1 会输出 winning，而其他参数会得到 nothing left，这可以看作模式匹配。编译器从上到下为调用者寻找正确的定义，test _ 接住其余所有情况。

#### 调用

函数调用比任何运算符结合得都紧：`sum a 9 + 1` 就是 `(sum a 9) + 1`。

当调用给出的参数比函数接受的多时，多出来的参数会按每个函数接受的参数个数，从左到右分组：
```
echo sum [x | x in [1..101]] # 即 echo (sum [...])：5050
echo head tail [1, 2, 3] # 即 echo (head (tail [1, 2, 3]))：2
```
如果参数可以有不止一种分组方式，编译器会要求你加上括号。

`echo` 也是一个函数（属于标准库，见第 2 章），只接受一个参数：一个名字、一个值、一个调用（比如 `echo sum xs`），或者括号里的任何东西。所以 `echo (5 > 6)` 的括号是必需的。

#### ret

函数的最后一行就是它的返回值。`ret value` 可以在任何地方（包括循环内部）提前离开函数，单独的 `ret` 以 void 离开：
```
first_negative a =
    loop x in a:
        check x < 0:
            true -> ret x;
            false -> void
    void

main = echo (first_negative [3, -1, 4]) # -1
```
`ret` 不能在列表推导式里使用。

#### 尾调用

每个调用都要等它里面的调用结束，而它们都要占用栈上的空间，栈大约能容纳几万个这样的调用。比这更深的递归会以一个指出函数名的 `StackOverflowError` 结束程序。但是，如果一个调用的值就是函数的结果，之后再没有别的事要做，它就处于*尾部位置*：这时函数会用新的参数重新开始，而不是再深入一层调用，所以它可以像循环一样重复任意多次。
```
count n total = check n:
    0 -> total;
    else -> count (n - 1) (total + n) # 尾部位置：之后没有别的事要做

depth n = check n:
    0 -> 0;
    else -> 1 + depth (n - 1) # 不在尾部位置：还要做 `1 +`

main =
    echo (count 1000000 0) # 500000500000
    echo (depth 1000000) # StackOverflowError: the calls of `depth` went too deep
```
- 尾部位置是函数的最后一行和 `ret` 的值，以及它们里面的：`check` 的各个分支、`if` 块的最后一行，以及 `&&` 和 `||` 的右边。
- 尾递归可以跨越多个函数。编译器会将满足条件的互递归调用转成跳转，保持常量栈空间。调用结果必须原样返回，且不能有待执行的清理操作或依赖当前栈帧的局部存储。其他调用仍按普通方式执行。
- 函数借用的参数必须是函数自己借用的参数（或它的一部分）、数字或字面量；否则这次调用就是普通的调用，因为参数借用的东西必须活到调用返回为止。

### 函数作为值

函数也是值。不带参数的函数名就是这个函数本身，它可以交给另一个函数，存进变量或数组里，以后再调用：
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
持有函数的变量可以像函数一样调用：`f 21`。（没有参数的函数仍然和以前一样，用名字就会调用它：它的名字就是它的值。）单独一行的函数值不会被调用，所以什么也不做，编译器会对此给出警告：`f = \ -> echo "hi"` 之后，单独一行 `f` 什么也不打印，而 `f()` 会调用它（见下文）。

#### lambda

`\x -> x * 2` 是一个没有名字的函数，叫做 *lambda*。参数写在 `\` 后面，函数体写在 `->` 后面：
```
main =
    echo map (\x -> x * x) [1, 2, 3] # [1, 4, 9]
    add = \a b -> a + b
    echo add 1 2 # 3
```
函数体会尽量向后延伸，和 `ret` 的值一样，所以作为参数的 lambda 要放在括号里。参数可以是借用的（`\@s -> len s`），`ret` 会离开这个 lambda。放在括号里的 lambda 也可以在写它的地方直接调用：`[(\x -> x * 2) n | n in [0..5]]` 是 `[0, 2, 4, 6, 8]`。

lambda 也可以不接受参数：`\ -> echo "hi"`。任何没有参数的东西，都在它后面紧接着（不留空格）写 `()` 来调用：`hi()`、`btn.on_click()`、`(make_greeting "luna")()`。没有参数的函数定义也这样调用：对于 `banner = echo "banner"`，`banner()` 运行它，单独写 `banner` 也仍然运行它。luna 把每个值都看作一个没有参数、总是给出这个值的函数（`a = 5` 就是这样），所以对不是函数的值，`()` 给出这个值本身：`a()` 是 5。
```
banner = echo "banner"
make_greeting name = \ -> "hello " + name

main =
    hi = \ -> echo "hi"
    hi() # hi
    banner() # banner
    echo (make_greeting "luna")() # hello luna
```
`()` 必须紧跟在后面：带空格的 `f ()` 是错误。用 `()` 调用接受参数的函数是错误，用参数调用不接受参数的函数也是错误。

lambda 可以使用外层函数的变量。它会*捕获*这些变量：把它们的值带在身上，所以外层函数结束以后它仍然可以运行：
```
make_adder n = \x -> x + n

main =
    add3 = make_adder 3
    echo add3 4 # 7
    k = 10
    echo map (\x -> x + k) [1, 2] # [11, 12]
```
捕获遵循第 3 章的规则：

- 被捕获的值会移动进 lambda。数字会被复制，所以上面的 lambda 之后 `k` 仍然可用；字符串或数组则不会：`f = \x -> s + x` 之后，`s` 就不能再用了
- 在 lambda 里面，它捕获的东西是向它借用的，因为它可能运行很多次：可以读取，但不能交出去，也不能赋新值（`\x -> copy s` 给出一个副本）
- lambda 不能捕获借用来的东西（`@` 参数、遍历 `@a` 的循环变量）：先把它复制到一个变量里，再使用那个变量
- 在 trail 的函数里，lambda 可以使用值的字段：它像捕获变量一样捕获它们

#### 函数值的调用

当一次调用的参数比函数接受的多时（见“调用”），函数名本身可以作为其中一个参数：`echo map double xs` 就是 `echo (map double xs)`。持有函数的变量只有在别的分组方式都不行时才参与分组：`echo add3 4` 就是 `echo (add3 4)`。由表达式给出的函数，要把表达式放在括号里来调用：`(make_adder 3) 4`。

函数的 trail 是 `Function`：`apply f x :: Function, Int -> Int` 接受任何函数。函数遵循 `Copy`（复制一个函数会复制它捕获的东西），打印出来是 `Function`，而且函数不能比较：对它们使用 `==` 是错误。

签名也可以在括号里写出一个函数必须接受什么、给出什么：`(Int -> Int)` 接受一个 Int 并给出一个 Int，`(@String, Int -> Boolean)` 借用一个 String（`@`）、接受一个 Int 并给出一个 Boolean。
```
apply_int f x :: (Int -> Int), Int -> Int = f x
adder n :: Int -> (Int -> Int) = \x -> x + n
all_short p a :: (@String -> Boolean), [String] -> Boolean = all p a

main =
    echo apply_int (\x -> x + 1) 4 # 5
    echo apply_int (\x -> "no") 4 # 错误：argument 1 of `apply_int` must be (Int -> Int), but a lambda gives String when called that way
    echo all_short (\s -> len s < 3) ["a"] # 错误：... which borrows its argument 1 (`@`), but this is a lambda, which takes it
```
没有参数的定义是一个值，它的 trail 可以是函数的 trail，不需要括号：`inc :: Int -> Int = \x -> x + 1` 像检查声明的结果一样检查这个 lambda，`inc 1` 是 2。（`name :: R` 是声明值的唯一写法；没有 `name :: -> R`。）在 trail 里也一样：`a :: Int -> Int = double` 是一个函数的名字，这里是 `double` 的别名，而 `a n :: Int -> Int = ...` 是函数本身，两者都用 `t.a 1` 调用。

和签名里的其他 trail 一样，它们在给出函数的地方检查：这个值可能是的每个函数都必须接受这么多参数、借用标了 `@` 的参数，并且用这些 trail 的值调用时，给出结果 trail 的值。所以错误会报在调用处，而不是在调用它的那个函数里面。要写出这个函数真正会被调用时的 trail：用 `Any` 调用的函数会针对任何值编译。maybe（`(Int -> Int)?`，一个函数或 void）也同样检查；在数组里（`[(Int -> Int)]`），这个 trail 目前只说明元素是函数。

和所有函数一样，作为值传递的函数会针对它收到的参数编译，接收它的函数也是：`map double xs` 直接调用 `double`，不需要任何查找。一个变量也可以持有几个函数中的某一个，一个数组也可以持有好几个函数；这时调用会在程序运行时选出正确的那个：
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
这些函数必须接受相同数量的参数，并借用相同的参数，就像同一个函数的各个定义那样。

#### 字段中的函数

trail 的字段可以持有函数。声明为 `Function` 的字段接受任何函数，具名函数或 lambda 都可以。用函数的 trail 声明的字段，只接受声明了完全相同 trail 的程序函数；在字段里不需要括号：`on_click :: Int -> Int`，或者 `on_key :: String, @Int -> Boolean`，表示借用第二个参数的函数。直接写在那里的 lambda 没有声明 trail，所以只能放进声明为 `Function` 的字段；在创建它的地方声明了 trail 的 lambda，可以放进声明了相同 trail 的字段：`on_click = adder 10`，其中 `adder n :: Int -> (Int -> Int) = \x -> x + n`，或者 `on_click = inc`，其中 `inc :: Int -> Int = \x -> x + 1`。
```
double x :: Int -> Int = x * 2
triple x :: Int -> Int = x * 3

trail Button:
    label :: String
    on_click :: Int -> Int

trail Handler:
    run :: Function
    fire x = run x # 在 trail 自己的函数里，用名字调用这个字段

main =
    buttons = [Button {label = "a", on_click = double}, Button {label = "b", on_click = triple}]
    loop b in @buttons:
        echo b.on_click 5 # 10，然后 15
    k = 100
    h = Handler {run = \x -> x + k}
    echo h.run 1 # 101
    echo h.fire 2 # 102
    Button {label = "c", on_click = \x -> x} # 错误：the field `on_click` of `Button` takes only functions declared `:: Int -> Int`
```
持有函数的字段像 trail 的函数一样调用：`b.on_click 5`。不管字段持有哪个函数，值的 trail 都一样：`buttons` 是一个 Button 数组，其中各个 `on_click` 不同。编译器知道整个程序里存进某个字段的每个函数，调用时运行这个值所持有的那个。所以一次调用必须适合存进这个字段的每个函数：一个 Handler 的 `run = double`，另一个的 `run = shout`，那么 `h.run "x"` 是程序的错误（`double` 的参数 1 必须是 Int），即使 `h` 正是持有 `shout` 的那个 Handler，因为程序里没有任何地方说明字段持有的是哪个函数。接受不同参数的函数要放在不同的字段里。任何可能是几个函数之一的值都是这样，比如上面的 `pick`。声明为 `Int -> Int` 的字段只持有这样声明的函数，所以对它的调用按这个声明检查。

### trail 定义

trail 描述一类值：它包含什么，以及它能做什么。luna 没有其他的类型：从 `5` 到一个水果，每个值都由 trail 来描述。trail 的名字以大写字母开头，比如 `Fruit` 或 `Int`。这只是一种风格，用来把 trail 和其他名字区分开，并不是规则：`trail fruit` 也是正确的。

目前有这些内置 trail：

- Any（基础 trail，其他所有 trail 都隐式地遵循它）
- Iterable（String、Array 或 Sequence）
- Sequence（惰性序列，遵循 Iterable 和 Copy）
- Show（可打印，它包含一个 textualize 函数，echo 会调用这个函数来得到可打印的 String）
- Compare（包含一个用于比较的 compare 函数）
- Copy（`copy` 的通行证：只有 trail 遵循 Copy 的值才能用 `copy x` 复制）
- Array（所有数组，它遵循 Iterable、Show）
- Numeric（所有数字，比如整数和浮点数，它遵循 Show 和 Compare）
- Int（整数）
- Float（浮点数）
- String（字符序列）
- Boolean（true 和 false）
- Void（类似其他语言中的 null）
- Function（作为值使用的函数，见“函数作为值”）

所有持有值的内置 trail 都遵循 Copy，除 Function 以外都遵循 Show（函数打印出来是 `Function`），数字和字符串还遵循 Compare；数组在它的元素遵循这些 trail 时也遵循它们。这些 trail 是用 luna 写在标准库（`src/std/std.luna`）里的：每个 trail 要求什么（`trail Compare:` 要求 `compare @other :: Self -> Int`），以及内置的值遵循哪些 trail（`trail Int follow Numeric, Copy:`）。内置的值本身是机器值，由编译器给出它们的函数，所以整数和浮点数仍然可以混合运算：`1 + 0.5` 是 1.5，因为它们都是数字。

```
sum a b :: Numeric, Numeric -> Numeric = a + b + 5 # 正确
sum "hello" 5 # 错误，"hello" 不是数字
```

任何函数的最后一行都被当作返回值，它的类型就是返回类型。你也可以用 ret 关键字提前返回。
可以用下面的代码定义一个返回 void 的函数：
```
foo _ :: Any -> Void = 5
```
虽然这里写了 5，但因为这个函数的返回类型是 void，所以什么也不会返回。离开这个函数时，5 会被丢弃。

#### 创建你自己的 trail

```
# 内置的 trail Show，就像用 luna 写出来的样子（它是内置的，你不用自己写）
trail Show:
    textualize :: String # 没有默认值：每个遵循 Show 的 trail 都必须给出它

trail Fruit follow Show:
    name :: String # name 没有默认值，所以它是必需的：每个水果都必须给出 name
    peel :: Boolean = false # peel 有默认值，所以可以省略
    textualize = copy name

# 或者你想要一个更具体的 trail
trail Warehouse follow Show:
    rack :: [Fruit]
    textualize = "count:[" + rack.textualize + "]"
    # 如果你不想在这里给出 textualize 的实现，可以省略，但这意味着创建 Warehouse 的地方必须给出它的实现。

buy money :: Int -> Fruit = check true:
    money < 5 -> {name = 1}; # 错误，name 必须是字符串
    money == 5 -> {peel = true}; # 错误，缺少必需的字段
    money > 5 -> {name = "pineapple", peel = true}; # 正确
    else -> {name = "grape", money = 5} # 错误，不能添加多余的字段

main = 
    echo (buy 6).name
    echo buy 6
    t = buy 6
    n = t.name # 错误，除非复制，否则不能把值从 trail 结构中移出来
    n = copy t.name # 正确
    o = Fruit {name = "orange"} # trail 的名字说明了它是什么
```

这定义了一个 trail Fruit，返回类型就是 Fruit。

- **值。** `Fruit {name = "orange"}` 在任何地方都能创建一个 Fruit。单独的 `{...}` 只能用在它的 trail 已知的地方：声明的返回 trail（`-> Fruit`，比如 `buy`）、声明为 `:: Fruit` 的参数，或者声明为 `test :: Fruit = {...}` 的全局符号。没有默认值的字段必须给出；给出 trail 中没有的字段，或者给出 trail 不对的值，都是错误。`Fruit {}` 使用所有默认值。
- **字段。** `t.name` 读取一个字段。和 `a !! i` 一样，它给出的是字段本身，仍然在 `t` 里面：你可以读取它，想保留它就要复制（`copy t.name`）。用不说明值是什么的 trail 声明的字段，比如 `Any`、`Array` 或 `[Any]`，持有程序存进去的东西：对于 `v :: Any`，`Box {v = 5}` 和 `Box {v = Fruit {...}}` 让 `v` 成为 `Int` 或 `Fruit`，`b.v.name` 可以使用。程序中每个 `Box` 存进这种字段的值，一次只能有一个 trail（`Fruit` 和 `Shop` 同时出现是错误）。
- **有默认值的字段和没有参数的函数是同一回事。** `peel :: Boolean = false` 和 `textualize = copy name` 都是一个名字加一个值。这个值可以按名字使用其他字段，这些字段是借用的（想保留一个就要复制：`textualize = copy name`），并在创建值的时候、在它用到的字段之后计算；`Fruit {...}` 也可以给出它自己的（`Fruit {name = "kiwi", textualize = "a kiwi"}`）。
- **follow。** `trail Apple follow Fruit:` 让 Apple 拥有 Fruit 的字段和函数，再加上它自己的，并且在参数或返回值声明为 `:: Fruit` 的地方都可以给出 Apple。（声明为 `Fruit` 的字段或数组目前只能装 Fruit：见“一次一种 trail”。）一个 trail 可以遵循多个 trail：`trail Box follow Show, Compare:`。
- **trail 作为参数。** `print any :: Show -> Void` 接受任何 trail 遵循 Show 的值；这个函数会为它用到的每个 trail 分别编译一次。
- **一次一种 trail。** 一个数组只装同一种 trail 的值，一个 `check` 的所有分支也给出同一种 trail：`[Fruit {name = "a"}, Warehouse {rack = []}]` 目前是错误的。
- **echo。** `echo` 用值的 `textualize` 打印它。trail 没有遵循 Show 的值会打印它的 trail 名字（`Fruit`）。
- **Copy。** `copy x` 只接受 trail 遵循 Copy 的值，并逐个字段地复制它，所以每个字段也必须遵循 Copy。遵循 Copy 永远不会改变程序的行为：`y = x` 仍然会移动 `x`。只有内置的 Int、Float、Boolean 和 Void 会自动复制。
- **Compare。** 遵循 Compare 的 trail 要给出 `compare @other :: Self -> Int`，在一个值上调用：`a.compare b` 在 `a` 在前时为 -1，相等时为 0，`b` 在前时为 1。`<`、`<=`、`>`、`>=`、`==` 和 `!=` 都由它得出（`a < b` 表示 `a.compare b < 0`），所以只有遵循 Compare 的 trail 才能比较，或者用作 `check` 的模式，而且只能和同一种 trail 的值比较。运算符只读取它的操作数，所以 `other` 是借用的（`@other`）。`Self` 表示这个 trail 本身（或遵循它的 trail）。
- **Numeric。** 遵循 Numeric 的 trail 表现得像一个数字：它要给出 `add`、`sub`、`mul` 和 `div`（每个都像 `add @other :: Self -> Self`）、`compare` 和 `textualize`，这样对同一种 trail 的两个值，`a + b` 就表示 `a.add b`。如果 trail 还给出了 `mod @other :: Self -> Self`，就可以使用 `%`（`a % b` 表示 `a.mod b`）；Numeric 并不要求它。不过，只有内置的数字会自动复制。目前只有内置 trail 才能遵循 Iterable 和 Array。
- **暂不支持。** 一个 trail 只能在它自己的 `trail ... follow ...:` 这一行里遵循其他 trail；在别处给已有的 trail（比如 String）加上新的 trail，以后才会支持。

trail 的名字在当前作用域中必须是唯一的，不能与任何其他外部或内部的 trail 或函数同名。

```
# 假设还有另一个文件 food.luna，它也包含一个 Fruit trail。
| food#Fruit > # 会导致错误，因为这里已经有一个 Fruit trail 了
| food > # 可以，因为你必须写 Int -> food.Fruit，这不会和我的混淆。
| food#Fruit > OtherFruit # 可以，这样改变了它的名字。

test = { x = "a", y = "b" } # 错误，编译器应该告诉用户这个未知的结构需要一个名字，并停止编译

test :: Fruit = { name = "orange" } # 正确

```
如果用户的 trail 遵循了 Numeric 这样的内置 trail，它也应该表现得像一个数字，但仍然只有内置的数字（int、float）会默认复制。

trail 的字段可以使用它自己的 trail，从而允许递归的 trail；但如果这样做，这个字段的类型会变成 T?，它可以是 void，以避免产生无穷无尽的链。

#### 在 trail 中声明函数

在 trail 内部，它的字段和函数都可以按名字使用（它们属于这个值本身），而 trail 的函数在一个值上调用：`t.print x`，或者 `(Test {}).print x`。没有函数体的函数（比如下面的 `compare`）要由遵循它的 trail 给出：缺少某个函数的 trail 不能创建值，而且 `{...}` 不能给出带参数的函数。字段的默认值不能调用 trail 的函数，因为这时值还没有创建出来。

trail 的函数可以做任何函数能做的事：它可以有多个定义，从上到下依次尝试（`describe n :: Int -> String = ...` 和 `describe n :: String -> String = ...`），可以用模式拆开数组（`total (x:xs) = x + total xs` 和 `total [] = 0`），也可以用在调用链里（`echo b.total reverse xs` 就是 `echo (b.total (reverse xs))`）。遵循另一个 trail 的 trail 可以给出同名函数的定义：它们会先被尝试，然后才是继承来的定义。
```
trail Test:
    print any :: Show -> Void = echo any

# 内置的 trail Compare，就像用 luna 写出来的样子（它是内置的，你不用自己写）
trail Compare:
    compare @other :: Self -> Int # 没有函数体：每个遵循 Compare 的 trail 都必须给出它
```

Ordering 应该是一个枚举，这以后会加入，现在可以先用 Int 代替。

#### void 与 maybe 类型

void 是唯一的“无”值，`echo` 把它打印为 `void`。一个函数如果在某些路径上给出值、在另一些路径上给出 void，它的类型就是 *maybe* 类型：`head [1, 2]` 是 `Int?`，因为 head 对空数组给出 void。编译器会自己推断出 maybe 类型。

- void 会穿过运算符：`head [] + 1` 是 void。
- 在需要真实值的地方（不接受 void 的参数、范围的结束值、声明的返回类型），maybe 值是错误的，直到你用 check 处理了 void 的情况：
```
first_or_zero a =
    h = head a
    check h:
        void -> 0;
        else -> h # 这里 h 是 Int，而不是 Int?
```
`void ->` 只匹配 void。

maybe 类型也可以写出来：在内置 trail 后面加 `?`。`half n :: Int -> Int?` 可能给出 void，`or_zero x :: Int? -> Int` 接受 void，字段 `nickname :: String?` 可以存放 void。你自己定义的 trail 还不能加 `?`（`Fruit?` 以后会支持）。

#### 一个值是否遵循某个 trail？`:?`

`value :? Trail` 在这个值遵循这个 trail 时为 true，就像 Java 里的 `instanceof`。每个值都遵循 Any，所以 `anything :? Any` 永远为 true。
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
    echo (a :? Fruit) # true：Apple 遵循 Fruit
    echo (a :? Show) # true：Fruit 遵循 Show
    echo (a :? Compare) # false
    h = head [1, 2]
    echo (h :? Int) # true：h 是一个 Int?，里面是 1
    echo (a :? Any) # true：一切都遵循 Any
```

- 右边的 trail 和签名里的写法一样：内置 trail（`Int`、`Numeric`、`Show`、`Iterable` 等）、程序定义的 trail（`Fruit`，或来自链接文件的 `food.Fruit`）、数组（`[Int]`）或者 maybe 类型（`Int?`）。
- 一个值遵循它自己的 trail，以及这个 trail 遵循的所有 trail，正如它的 `follow` 那一行（内置的 trail 则是 `src/std/std.luna`）所写的。数组在它的元素被声明为 `T` 时才遵循 `[T]`，而不是恰好都是 `T` 的时候：`[1, 2] :? [Numeric]` 为 true，但一个 `Int?` 数组即使里面没有 void，也不是 `:? [Int]`。
- 对大多数值，编译器就知道答案。只有可能属于几种 trail 的值，比如上面的 `Int?`，或者一个给出字符串或数字的 `check`，才在程序运行时检测。
- `:?` 只读取这个值，和 `==` 一样：`s :? String` 之后，`s` 仍然可以使用。
- `:?` 的优先级和 `==` 相同，也不能和它连写：`x + 1 :? Int` 检测的是 `x + 1`，而 `x :? Int == true` 需要加括号。
- 它不会改变变量的类型：在 `check x :? Int:` 的 `true -> ...` 分支里，`x` 仍是原来的类型。

### 多文件以及如何链接它们

有时你无法把所有代码都写在一个文件里，所以这里是大型项目的解决方案。

例如：

```
src - main.luna
    - entity
        - try.luna
        - entity.luna
    - test
        - test.luna
```
在 entity.luna 中：
```
pred a = a - 1
process a = a + 10
next a = a + 1
```
现在你想在 main.luna 中使用 pred：
```
# 查找的根目录是主入口文件所在的位置，在这个例子中，src 就是根路径。
# 因为 entity 和它所在的目录同名，所以这里只需要写 entity
| entity > et # 这一行必须放在文件的最上面，et 是 entity 的别名，可以省略。
# 但对于 try.luna，你必须写出完整路径
| entity/try > try 

echo et.pred 5 # 得到 4
```
只链接一部分：
```
| entity#pred, next > # 只链接 pred 和 next
# 如果你想给它们起别名
| entity#pred, next > p, n # 别名会与前面读到的符号一一对应

echo pred 5 # 得到 4
```

使用 ``lunac`` 时不需要写出所有文件，只需要提供 main.luna（或者其他包含 ``main`` 入口的文件），编译器会自动找到其他文件。

还有几条规则：

- 不写 `>` 时，整个文件以它的文件名来使用：写了 `| entity/try` 之后，就用 `try.pred`。
- 每个文件只能看到它自己的定义、它链接的文件，以及标准库。所以两个文件可以定义同名的符号，而被链接的文件看不到 main.luna 的定义，除非它链接了 main.luna。
- 被链接的文件也可以链接其他文件（它的路径同样从 main.luna 所在的文件夹开始），文件之间也可以互相链接。
- 一个文件中定义的名字不能再按名字链接进同一个文件：用 `>` 给链接进来的那个起另一个名字。

#### 文件私有函数

在函数声明的名字前加 `_`，只有声明它的文件能直接引用该函数。调用、递归和把函数作为值传递时，使用去掉这个标记的名字。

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

编译器会拒绝 `ops.double`、`ops._double` 和 `| math_ops#double`，使用别名也无法导入。私有函数不会自动导出到动态库，显式指定 `--export` 也会报错。同名重载必须具有相同的可见性。`trail` 方法遵循相同规则。参数、局部变量和字段名中的下划线仍是名字的一部分。

## 第 2 章 内置值与函数

有了数值、字符串和数组，我们还需要一些函数来帮助我们做更多事情。它们是用 luna 自己写的，在标准库里（`src/std/std.luna`，见第 4 章），建立在编译器提供的几个基本操作之上：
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
len 返回可迭代对象的长度。
head 取出可迭代对象的第一个元素，tail 取出剩下的部分。
init 取出除最后一个之外的所有元素，last 只取最后一个。
reverse 按相反的顺序给出元素。
没有元素时，head、tail、init 和 last 给出 void。
copy 给出 trail 遵循 Copy 的值的一份副本，所有内置的值都遵循它（见第 3 章和“trail 定义”）。
slice 给出从第一个位置开始、到第二个位置为止（不包括它）的元素；超出数组或字符串的位置会被移到它的两端，所以 `slice a 1 99` 就是第一个之后的所有元素。
at 和 `!!` 一样给出某个位置上的元素，但位置超出范围时会以 `IndexError` 结束程序，而不是给出 void，所以它的结果永远不是 void。

这些函数只读取交给它们的东西（是借用的），给出的是副本：`head names` 是第一个名字的副本，`names` 自己的元素一个不少。所以元素必须遵循 Copy。`!!` 给出的则是元素本身（见第 3 章）。

`len`、`slice`、`at` 和 `copy` 是只有机器才能对内置值做的少数几件事，所以由编译器提供。`src/std/std.luna` 把它们声明为内置 trail 的 `native` 函数，其中 `Self` 是值本身的类型，`Element` 是它的元素的类型（字符串的元素是字符串）；其余的一切都是在它们之上用 luna 写的：
```
trail Array follow Show, Copy, Iterable:
    native len :: Int
    native slice from to :: Int, Int -> Self
    native at i :: Int -> Element

head @a :: Iterable? = copy (a !! 0)
```
`echo` 也是这样用 luna 写的：它打印 `text x`，也就是这个值显示出来的样子（它的 `textualize`，或者没有遵循 Show 的 trail 的名字），再加一个换行。

字符串是字符的序列，而不是字节的序列：`len "héllo"` 是 5，`"héllo" !! 1` 是 `"é"`。

如果程序定义了与内置函数同名的函数（比如上面的 `head (x:xs) = x`），就会使用它自己的定义。

## 第 3 章 所有权

luna 没有垃圾回收，你也永远不需要自己释放内存。取而代之的是：每个值都恰好有一个所有者，也就是持有它的变量。当所有者用完时（它所在的函数结束，或者它所在的那一轮循环结束），这个值就会被释放。这和 Rust 的做法一样。

### 移动

把一个值交给别人就会**移动**它，旧的名字就不能再用了：
```
main =
    s = "hello"
    t = s # 字符串移动到 t
    echo t # hello
    echo s # 错误：s 的值已经被移走了
```
以下情况会移动一个值：

- 把它绑定到另一个名字（`t = s`）
- 把它传给函数（`f s`）
- 返回它，或者把它放进数组（`[s]`）
- 把它交给 `++`、`**`，或者遍历它的循环、列表推导式

移动不会复制任何东西：新的所有者得到的就是同一个值。所以 `x = x ++ [4]` 是在旧数组的基础上追加，而不是复制它。给一个名字赋新值（`s = "again"`）会让它重新可用。

数字则不同：`Int`、`Float`、`Boolean` 和 `Void` 的值（以及它们的混合，比如 `Numeric`）会被**复制**，因为复制一个数字的开销并不比移动它大。它们遵循 `Copy` *trail*，trail 是一种标记，说明某个类型能做什么：
```
n = 5
m = n
echo (n + m) # 10，n 仍然可用
```

### 借用

用 `@` 标记的参数只**借用**它的实参：调用者仍然保留它。
```
greet @name = "hello " + name

main =
    s = "luna"
    echo (greet s) # hello luna
    echo s # luna：greet 只是借用了 s
```
在函数内部，被借用的参数仍然属于调用者，所以它是只读的：

- 你可以读取它，也可以把它转借给另一个 `@` 参数：`total @a = sum a` 没有问题，因为 `sum` 也是借用
- 你不能给它赋新值：参数是 `@a` 时，函数体里写 `a = 1` 是错误的
- 你不能把它交出去：`keep @a = a` 和 `wrap @a = [a]` 都是错误的

想保留借来的东西，就要求一份副本：`keep @a = copy a`。`copy` 是 luna 复制字符串或数组的唯一方式，所以你总能看到复制发生在哪里。

同一个函数中参数个数相同的所有定义，必须借用相同的参数，因为调用无法事先知道它会走到哪个定义。

### 循环

遍历数组的循环会拿走这个数组：每个元素依次移动到循环变量中。想保留数组，就用 `@` 借用它：
```
main =
    names = ["ann", "bob"]
    loop n in @names: # 借用 names
        echo n
    echo names # 仍然可用
    loop n in names: # 拿走 names：每个元素移动到 n 中
        echo (n + "!")
```
列表推导式也是一样：`[len w | w in @names]` 借用 `names`，`[w + "!" | w in names]` 拿走它。遍历 `@names` 的循环变量是一个借来的元素：它不能被赋新值，也不能被交出去。

### 元素

`a !! i` 给你的是元素本身，它仍然在 `a` 里面，而不是一份副本。你可以读取它，但想保留它就需要复制：
```
main =
    names = ["ann", "bob"]
    echo (names !! 0) # 没问题：只是读取
    first = names !! 0 # 错误：这个元素仍然在 names 里面
    first = copy (names !! 0) # 没问题
    first = head names # 也没问题：head 给出的是副本
```
数字照常复制，所以 `x = [1, 2] !! 0` 没有问题。字段也一样：`t.name` 是字段本身，仍然在 `t` 里面，所以 `n = t.name` 是错误，而 `n = copy t.name` 没有问题。

### 借用期间

当某个东西被借用时，它的所有者必须保留它。在借用结束之前，你不能移动它，也不能给它赋新值：
```
f @x y = x + y

main =
    s = "x"
    echo (f s s) # 错误：f 借用 s 的同时，第二个 s 会把 s 移走
    names = ["ann"]
    loop n in @names:
        names = [] # 错误：names 正被循环借用
```

`Copy` 是内置 trail 之一（见第 1 章的“trail 定义”）。

## 第 4 章 标准库

用 `| http` 导入 [HTTP 库](docs/http.md)，发送和解析 HTTP 报文，或在本机启动服务器。客户端支持 HTTP、HTTPS、同步及异步调用和 UTF-8 正文。可以先运行[本地服务器](samples/http_server.luna)，再用[桌面客户端](samples/http_client.luna)发送中文消息。

[应用开发指南](docs/development.md)介绍异步任务、`Result`、泛型、`| json`、`| fs`、`| path` 和离线包管理。运行[高级控件示例](samples/views.luna)可以体验树、可滚动表格和模态对话框。

用 `| math` 导入随编译器分发的[数学库](docs/math.md)，可使用三角函数、幂、对数、插值和三维向量。例如 `math.length (math.vec3 3 4 0)` 返回 `5.0`。项目中的 `math.luna` 或 `math/math.luna` 优先。

这些函数是用 luna 本身写的（`src/std/std.luna`），随每个程序一起编译；只有程序用到的函数才会进入可执行文件。如果程序定义了同名的函数，就会改用它自己的定义。

| 函数 | 结果 | 它的数组或字符串 |
|---|---|---|
| `sqrt x` | 计算 Int 或 Float 的平方根，返回 Float。负数返回 NaN | |
| `abs x` | 与零的距离 | |
| `max a b`、`min a b` | 两个可以比较的值中较大的、较小的 | |
| `sum a`、`product a` | 总和（空数组为 0）、乘积（空数组为 1） | 借用 |
| `average a` | 平均值（浮点数），空数组为 void | 借用 |
| `maximum a`、`minimum a` | 最大、最小的元素，空数组为 void | 拿走 |
| `contains a x`、`count a x` | `a` 中是否有等于 `x` 的元素、有几个 | 借用 |
| `index_of a x` | 第一个等于 `x` 的元素的位置，没有则为 void | 借用 |
| `remove a x` | 不等于 `x` 的元素 | 拿走 |
| `take n a`、`drop n a` | 前 `n` 个元素、其后的元素 | 拿走 |
| `flatten a` | 把 `a` 中的数组连接起来：`flatten [[1], [2, 3]]` 是 `[1, 2, 3]` | 拿走 |
| `is_empty a` | 是否没有元素 | 借用 |
| `join a sep` | 用 `sep` 连接字符串：`join ["a", "b"] ", "` 是 `"a, b"` | 借用 |
| `split s sep` | 按字符 `sep` 分割出的各部分：`split "a,b" ","` 是 `["a", "b"]` | 借用 |
| `repeat s n` | 把 `s` 重复 `n` 次 | 借用 |

“借用”表示调用者保留这个数组（`@a`）；“拿走”表示它被移动进函数，因为结果是由它的元素构成的。

这些函数接受一个函数（见第 1 章的“函数作为值”），具名函数或 lambda 都可以：

| 函数 | 结果 | 它的数组或字符串 |
|---|---|---|
| `map f a` | 对每个元素应用 `f`：`map double [1, 2]` 是 `[2, 4]` | 拿走 |
| `filter p a` | 使 `p` 为真的元素：`filter (\x -> x > 1) [1, 2, 3]` 是 `[2, 3]` | 拿走 |
| `fold f acc a` | 从 `acc` 开始，依次对目前的结果和每个元素应用 `f`：`fold (\total x -> total + x) 0 [1, 2, 3]` 是 6 | 拿走 |
| `any p a`、`all p a` | `p` 是否对至少一个元素为真、是否对每个元素都为真 | 借用 |
| `find p a` | 第一个使 `p` 为真的元素（副本），没有则为 void | 借用 |

`filter`、`any`、`all` 和 `find` 把每个元素借给 `p`，`p` 只检测它。对数字来说任何函数都可以；对其他元素，`p` 必须借用它的参数：`filter (\@s -> len s > 3) words`。

### 排序

| 函数 | 结果 | 它的数组 |
|---|---|---|
| `sort a` | 从前到后排好的元素：数字从小到大，字符串按字典顺序，trail 的值按它的 `compare` | 拿走 |
| `sort_by key a` | 按 `key` 对每个元素给出的值排序：`sort_by (\x -> -x) [1, 3, 2]` 是 `[3, 2, 1]` | 拿走 |
| `sort_order a` | 排好序后各元素的位置：`sort_order [30, 10, 20]` 是 `[1, 2, 0]` | 借用 |
| `arrange a order` | 按 `order` 中的位置排列的元素：`arrange ["a", "b", "c"] [2, 0, 1]` 是 `["c", "a", "b"]` | 拿走 |

排序是稳定的：相等的元素（或相等的 key）保持原来的顺序。`key` 和上面的 `p` 一样借到每个元素，所以元素不是数字时它要借用自己的参数：`sort_by (\@p -> p.age) people`。`arrange` 把每个元素移动到新位置，不复制，所以 `order` 必须恰好列出每个位置一次；否则程序以 `ValueError` 结束。`sort` 就是 `arrange a (sort_order a)`，用 luna 写成（对位置做归并排序）。

比较值的函数（`max`、`min`、`maximum`、`minimum`、`contains`、`count`、`index_of`、`remove`）适用于每个遵循 Compare 的 trail，包括程序自己定义的：`max (Money {cents = 150}) (Money {cents = 999})`。把数字加起来的函数（`sum`、`product`、`average`、`abs`）从 0 或 1 开始，所以它们用于内置的数字。

### 映射

映射（map）给它的每个键一个值。它是用 luna 写的（`src/std/stdd.luna`），是一个按键的顺序排列的条目数组，所以 `[]` 就是空映射：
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

| 函数 | 结果 | 它的映射 |
|---|---|---|
| `put m key value` | `key` 持有 `value` 的映射：替换 `key` 原来的条目，或者在它的键所在的位置放入新条目 | 拿走 |
| `get m key` | `key` 持有的值（副本），没有则为 void | 借用 |
| `has_key m key` | `m` 是否有 `key` 的条目 | 借用 |
| `delete m key` | 去掉 `key` 的条目后的映射 | 拿走 |
| `keys m`、`values m` | 按键的顺序排列的键、值（副本） | 借用 |

每个条目都是一个 `Entry {key = ..., value = ...}`，这是库里的一个 trail，遵循 Show（`echo` 打印 `key: value`）和 Copy。映射是数组，所以它有 `len`，循环和列表推导式会遍历它的条目。键用 `<` 比较：数字、字符串，或者遵循 Compare 的 trail 的值。查找一个键时，每一步都把要看的条目减半（O(log n)）；`put` 和 `delete` 把条目移动到新位置，不复制它们（O(n)）。定义了自己的 `Entry` 的程序使用它自己的，库保留库的那个。

目前，`Entry` 的字段持有程序中所有映射存进去的一切（见第 1 章的“字段”）。数字和字符串的映射可以在一个程序里混用，但如果程序的映射持有 trail 的值，它的所有映射应当使用同样种类的键和值。

### 输入与输出

程序用下面这些函数读取输入、参数和文件，以及写入文件：

| 函数 | 给出什么 |
|---|---|
| `read_line` | 输入（stdin）的下一行，不含行尾；输入结束时给出 void |
| `read_all` | 剩下的全部输入，一次读完 |
| `print s` | 打印字符串 `s`，后面不加换行（`echo` 会加） |
| `args` | 程序启动时得到的参数，是一个字符串数组（不含程序自己的名字） |
| `read_file path` | 文件 `path` 的内容；读不了时给出 void |
| `write_file path text` | 让文件 `path` 的内容变成 `text`（文件不存在就创建，存在就替换原有内容）：给出是否成功 |
| `exit code` | 立刻结束程序，退出码是 `code`（0 表示一切正常） |
| `lines s` | `s` 的各行：`lines "a\nb\n"` 是 `["a", "b"]`（`\r\n` 行尾也可以） |
| `to_int s`、`to_float s` | `s` 里写的数字；不是数字时给出 void：`to_int "-42"` 是 -42，`to_float "2.5"` 是 2.5 |

```
main =
    print "what is your name? "
    name = read_line
    check name:
        void -> echo "goodbye";
        else -> echo ("hello " + name)
```
程序打印的内容会在它等待输入之前显示出来，所以你输入答案之前就能看到问题。`read_line`、`read_file`、`to_int` 和 `to_float` 可能给出 void，所以使用这个值之前要用 `check` 处理（见“void 与 maybe 类型”）。路径从程序运行时所在的文件夹开始。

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
`lunac sum.luna -r -- a.txt b.txt` 会编译它，并带着参数 `a.txt` 和 `b.txt` 运行它。

`read_line`、`read_all`、`print`、`args`、`read_file`、`write_file` 和 `exit` 要接触程序之外的东西，所以由运行时提供：`src/std/std.luna` 在它们前面写上 `native`，只声明签名，没有函数体（`native read_line :: String?`）。`concat parts` 也是这样，它把一个字符串数组连接成一个字符串，每个字符串只复制一次。只有标准库可以声明 native 函数。`lines`、`to_int` 和 `to_float` 和库里的其他函数一样，是用 luna 写的。

### 窗口

运行 `lunac samples/soft_gui.luna -r` 即可体验[新拟态控件示例](samples/soft_gui.luna)。用 `row`、`column` 和 `flex` 嵌套布局，`grow` 分配剩余空间，`styled` 设置圆角、字体大小和动画。示例中的 Motion 开关可以即时关闭或恢复过渡动画。详见 [GUI 文档](docs/gui.md)和[界面预览](docs/soft-gui.png)。

程序可以打开窗口、在里面绘图，并响应鼠标和键盘，用的是 `src/std/gui.luna` 里的函数（见 `docs/gui.md`）。每个像素都由 Luna 自己绘制，所以程序在每个系统上看起来都一样：在 macOS 上，窗口是一个 AppKit 窗口，它的像素通过 Metal 显示到屏幕上；在 Windows 上，它是一个 Win32 窗口。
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
