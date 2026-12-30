# 關於 Luna

[English](readme.md) | [简体中文](readme.zh-CN.md) | 繁體中文

## 第 0 章 關於 luna

luna 是一門類似 haskell 的語言。它的核心理念是盡可能少用關鍵字，讓你寫下的一切看起來都像一條公式。資料流過你為它設計的管線，最後變成你想要的形狀。這就是這門語言的運作方式，也正因如此，luna 有一些和其他語言不同的地方。

### 使用編譯器

`lunac` 把一個 `.luna` 檔案編譯成可執行檔。它不依賴任何其他工具：不需要組譯器、連結器，也不需要 LLVM。

```
lunac hello.luna                       # 產生可執行檔 `hello`
lunac hello.luna -o out -r             # 產生 `out` 並執行它
lunac sum.luna -r -- a.txt b.txt       # 執行它，並傳給它參數 a.txt 和 b.txt
lunac hello.luna --target=windows-x64  # 產生 64 位元 Windows 程式 hello.exe
lunac hello.luna --emit=ast,ir,asm     # 同時輸出語法樹、中介表示（IR）和機器碼
```

目標平台有 `macos-arm64`（Apple 晶片的 Mac）、`windows-x64` 和 `linux-x64`（glibc 2.34+）。不寫 `--target` 時，lunac 會為它目前執行的系統編譯。

使用 `--cpu=native` 可針對目前的 CPU 產生機器碼。發佈程式時建議使用預設設定，以相容目標平台上的其他處理器。詳見 [SIMD、FMA 和效能測試](docs/compiler.md#numeric-code-generation)。

使用 `--shared` 編譯獨立數值函式庫，透過 `dyn_open` 和 `dyn_symbol` 動態呼叫原生函式。詳見[動態函式庫及範例](docs/libraries.md)。

用兩次 `clock_us` 的差值測量耗時（微秒）。編譯時加 `--profile` 可在程式正常結束後從標準錯誤讀取函式呼叫次數和耗時。大型獨立浮點陣列運算預設最多分成 4 個工作，可用 `--threads=1` 比較單一工作的效能。

### 編輯器支援

`editors/vscode` 是一個 Visual Studio Code 擴充功能，可以為 luna 程式碼提供語法高亮。使用時，在這個儲存庫的根目錄把它連結到 VS Code 的擴充功能資料夾，然後重新載入 VS Code（Windows 和其他方式見 `editors/vscode/README.md`）：

```
ln -s "$PWD/editors/vscode" ~/.vscode/extensions/luna
```

## 第 1 章 基本語法

### 計算

```
echo (5 > 6) # false
echo (5 == 5) # true
echo (4 < 10) # true
foo :: Boolean = 5 > 6 # foo 是 false
echo (7 / 2) # 3.5，`/` 的結果一定是浮點數
echo (7 * 2) # 14，整數與整數做 + - * 仍是整數
echo (1 + 0.5) # 1.5，整數與浮點數運算得到浮點數
echo (7 % 3) # 1，餘數：`%` 用於兩個整數
echo (-7 % 3) # 2，餘數的正負號與右邊相同，就像 haskell 的 mod
echo (1 < 2 && 2 < 3) # true：兩邊都為真
echo (5 > 6 || 4 < 10) # true：有一邊為真
echo (!(5 > 6)) # true：`!` 把 false 變成 true，把 true 變成 false
```

`+` 也可以串接兩個字串：`"con" + "cat"` 是 `"concat"`。字串之間用 `<` 和 `>` 依字母順序比較。

`&&` 和 `||` 接受兩個布林值，優先順序低於比較運算子，`&&` 又高於 `||`：`a || b && c` 就是 `a || (b && c)`。只有當左邊不能決定結果時，才會計算右邊：在 `x != 0 && 10 / x > 1` 中，只有 `x` 不是 0 時才會做除法。`!b` 把一個布林值反過來。它的優先順序和 `-` 一樣，高於其他運算子：`!a && b` 就是 `(!a) && b`，`!even 3` 就是 `!(even 3)`。（`!!` 用來取陣列的元素，所以取反兩次要寫成 `!(!b)`。）

`%` 的優先順序和 `*`、`/` 一樣：`1 + 10 % 4 * 3` 是 7。它的結果介於 0 和右邊之間，所以即使 `i` 是 0，`(i - 1) % 12` 也仍然落在鐘面上。`x % 0` 會以 `ZeroDivisionError` 結束程式。

### 符號定義

```
sum = 1
foo = 10 + 8 * 7 # foo 是 66，空格不是必要的，只是為了好看
echo foo # foo 是 66
foo = (5 + 1)*6 # 現在 foo 變成 36，這樣就能輕鬆地重新定義 foo
echo foo # foo 是 36
```
這不只是變數定義。這門語言像 haskell 一樣運作：這裡的 sum 也可以看成一個函式，它不接受參數，但總是回傳 1。每一步計算都遵循四則運算；alpha 版本中還沒有更進階的運算。

定義從第 1 欄開始。重新定義一個符號會取代先前的定義（編譯器會發出警告）。值是常數的符號（例如上面的 `foo`）在編譯時就會算好，使用它沒有任何成本。會做事情的符號（例如 `banner = echo "welcome"`）則在每次使用時都會執行。

以 **#** 開頭表示單行註解。

我們還有一些方便使用的內建符號：
```
PI # 3.141592654...
infinite # 所有數字都比它小
-infinite # 所有數字都比它大
```
它們不能被重新定義。

### 陣列定義

這部分我想要 haskell 的風格。
和其他語言一樣，陣列位置從 0 開始，而且所有陣列都是不可變的。一個陣列的所有元素型別相同。
```
a = [1, 2, 3] # 這是一個陣列
b = a ++ [4, 5] # 這會建立一個新陣列 [1,2,3,4,5]，而不是修改舊陣列
c = [1, 2, 3] ** [4, 5] # [4, 10, 3]：逐一元素相乘，較長陣列多出的元素會保留下來
d = [0..5] # 這會建立陣列 [0, 1, 2, 3, 4]
```

`++` 和 `**` 會拿走交給它們的陣列：元素被移動到新陣列裡，所以沒有任何複製，執行 `b = a ++ [4, 5]` 之後 `a` 就不能再用了。第 3 章會說明這一點，以及如何保留 `a`。

#### 串列推導式

串列推導式依規則建構一個陣列：
```
a = [x | x in [0..5]] # [0, 1, 2, 3, 4]
a = [x * 2 | x in [0..5]] # [0, 2, 4, 6, 8]
a = [x * x| x in [0..5]] # [0, 1, 4, 9, 16]

# a 是 [0, 1, 4, 9, 16]
echo (a !! 4) # 取出陣列 a 中位置 4 的元素，也就是 16
echo (a !! 9) # void：沒有位置 9
```

`|` 後面是產生器（`x in ...`）和條件：
```
big = [x | x in [0..10], x > 5] # [6, 7, 8, 9]：只保留條件為真的元素
pairs = [x * y | x in [1..3], y in [10..12]] # [10, 11, 20, 22]：每個 x 搭配每個 y
flat = [y | part in [[1, 2], [3]], y in part] # [1, 2, 3]：後面的產生器可以使用前面的
firsts = [x | i, x in [5, 6, 7, 8], i < 2] # [5, 6]：`i, x` 同時給出 x 的位置
chars = [c | c in "héllo"] # ["h", "é", "l", "l", "o"]：字串是字元的序列
```
#### 惰性序列

一般區間和串列推導式會立即建構陣列。`[a..infinite]` 和 `lazy_range a b` 產生惰性序列 `Sequence`，後者不包含終點 `b`。只要有一個產生器使用序列，整個推導式就會按需產生元素。

```luna
main =
    odds = [x * x | x in [1..infinite], x % 2 == 1]
    echo prefix odds 2                # [1, 9]
    echo take 4 odds                  # [1, 9, 25, 49]
    echo take 3 (lazy_range 10 12)    # [10, 11]
```

建立序列時，Luna 會求值第一個資料來源並保存捕獲值的快照。走訪時才按產生器順序計算條件和結果。若內層產生器無限，外層就可能一直停在同一項。

`take n xs` 接收序列的所有權並回傳陣列，`prefix xs n` 借用序列。每次走訪都從頭計算，副作用也會重複發生。序列不快取結果。數量小於或等於零時不會請求任何元素。

`map`、`filter` 和 `drop` 保持惰性。`head`、`xs !! i`、`loop`、`any`、`all` 和 `find` 可以提前停止。若篩選條件始終不成立，尋找下一項的過程可能不會結束。`fold` 適用於能走訪完的序列。

陣列的內建函式請見下一章。

#### 陣列模式

有了陣列，我們就有了一種新的參數宣告方式：
```
# 這個例子展示內建函式 head 是如何運作的
head (x:xs) = x
head [] = void
```
(x:xs) 是一種特殊的參數模式，比對至少有一個元素的陣列：x 代表第一個元素，xs 代表剩下的部分。如果陣列只有一個元素，xs 就是 `[]`。你也可以寫 (x:y:xs)：x 仍然代表第一個，y 代表第二個，xs 代表剩下的部分。拆開陣列不複製任何東西：元素移動到 x 和 y 中，xs 是同一個陣列剩下的部分，就在原來的位置，所以用 (x:xs) 走訪一個很長的陣列的函式，每個元素只花一步。

head [] 比對空陣列，什麼也不做。

定義會由上而下依序嘗試，所以這樣也可以：
```
sum (x:xs) = x + sum xs
sum [] = 0
```
如果一個函式用 (x:xs) 拆開陣列，卻沒有為 `[]` 寫定義，編譯器會警告你：用空陣列呼叫它會讓程式停止。

### 條件

流程控制對任何語言都是必要的，所以我們為此準備了一套強大的機制。
```
foo = 5
pred a = a - 1
test _ = check _: # _ 是一個隱藏的參數符號，用於你不想取名字的參數，它只在這個函式裡有效
    1 -> echo "success";
    else -> test (pred _)

main = test foo
```
check 關鍵字的作用類似 kotlin 或 rust 中的 match。上面的程式碼會循環 5 次才輸出 success。
```
check [可列舉型別 | numeric | string]:
    條件1 -> [運算式];
    條件2 -> [運算式];
    else -> [運算式]
```
check 的主體必須縮排：每個分支各占一行，用 `;` 分隔。
如果檢查的是數值或字串，或是上面的分支沒有涵蓋所有情況，就必須寫 **else** 分支。對布林值的 check 如果同時有 `true ->` 和 `false ->`，就不需要 else：
```
sign n = check n < 0:
    true -> "negative";
    false -> "not negative"
```
check 可以巢狀放在分支裡，它的分支要縮排得更深。check 的最後一個分支後面沒有 `;`，巢狀的 check 也一樣這樣結束：下一行如果和外層分支對齊，就是外層的下一個分支。
```
both a b = check a:
    true -> check b:
        true -> "both";
        false -> "only a"
    false -> "not a"
```

### if

只有兩種情況時，用 `check` 就有點重了。`if` 接受一個布林值，執行兩個區塊中的一個：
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

- 區塊寫在 `if cond:` 下面的行，縮排要比 `if` 所在的行更深。`else:` 單獨占一行，和 `if` 所在的行對齊，它的區塊寫在下面。`else if cond:` 可以再加一個條件。
- 條件必須是 Boolean。maybe 值（`Boolean?`）需要先用 `check` 處理 void 的情況。
- 和 `check` 一樣，執行的那個區塊的最後一行就是 `if` 的值。只在意真的情況時可以省略 `else`；這時條件為假會得到 void，所以 `half n = if n % 2 == 0:` 下面寫 `n / 2`，得到的是 `Float?`。
- 區塊是一個獨立的作用域，和迴圈主體一樣：區塊裡建立的變數只在區塊裡存在。區塊給外面的變數一個新值，`if` 之後這個變數會保留這個值：`if x > 0:` 下面寫 `total = total + x` 就會累加到 `total`。
- `if` 可以巢狀放在區塊裡、`check` 的分支裡，或是放進括號：`echo (if n > 4:` ... `)`。
- 串列推導式裡的 `if` 不能給變數新值：推導式的每個元素都是獨立產生的。

### 迴圈

遞迴的成本很高，尤其是很深的遞迴，所以這裡有一種簡單的重複方式。
```
main =
    loop x in [0..5]: # [0..5] 表示 0, 1, 2, 3, 4
        echo x
    total = 0
    loop x in [1, 2, 3]: # 迴圈可以走訪陣列
        total = total + x
    echo total # 6
    loop i, c in "abc": # 也可以走訪字串；`i, c` 同時給出位置
        echo i # 0, 1, 2
```
迴圈主體必須縮排。

- 在迴圈主體裡建立的變數只存在於主體內，而且每一輪都是新的。
- 迴圈主體修改的外部變數（上面的 `total`）會把值從這一輪帶到下一輪，迴圈結束後也會保留。
- 走訪範圍的迴圈變數一定是整數：你可以給它另一個整數（`x = 40`），但給它字串是錯誤的。

`over` 立即結束迴圈，`jump` 跳過這一輪剩下的部分，繼續下一輪。兩者都作用於包住它們的最內層迴圈：
```
main =
    loop x in [1, 2, 3, 4, 5, 6]:
        if x % 2 == 0:
            jump # 跳過偶數
        if x > 4:
            over # 到 5 停下
        echo x # 1, 3
    loop i in [0..infinite]: # 0, 1, 2, ……只要迴圈還在繼續
        if i * i > 50:
            echo i # 8
            over
```
- `over` 和 `jump` 可以用在迴圈主體的任何地方，包括 `check` 或 `if` 裡面，但不能用在串列推導式裡，因為它不是迴圈。
- 迴圈主體修改的外部變數，會保留它在 `over` 或 `jump` 那一刻的值。
- 可以把 `[0..infinite]` 存到變數。直接用 `loop` 走訪這個區間時，編譯器使用計數器。可以用 `over` 或 `ret` 提前結束。區間上界為 64 位元有號整數的最大值，不含上界。

### 函式定義與呼叫

```
b = 10
sum a b = a + b
summon a = check a:
    1 -> summon (sum a 9);
    10 -> echo "summon successfully";
    else -> echo "summon failed"

main =
    summon 1 # 會輸出 summon successfully
    summon 2 # 會輸出 summon failed
```
現在 sum 接受兩個參數 **a** 和 **b**，回傳 a 加 b。
函式主體在另一個定義開始時結束。
可以看到，sum 上面已經有一個 b，但 sum 自己也有一個參數 b，並且在函式主體中使用了 b 這個符號。這叫作「名稱遮蔽」（全域作用域(參數作用域(函式主體作用域))）：尋找符號時會從最內層開始，一層一層往外直到全域；如果找遍了都找不到，就會拋出 「SymbolNotFoundError」 錯誤。
函式可以有多個定義（多載），只要參數個數不同或型別定義不同。

和其他語言一樣，**main** 函式是程式的進入點，缺少 main 函式是錯誤。這裡的範例程式碼只是為了示範，並不是真正的專案程式碼。

有了多載，函式定義還可以這樣玩：
```
test a :: Numeric -> Void = echo "winning"
test _ = echo "nothing left"
```
這個函式有兩個定義，所以 test 1 會輸出 winning，而其他參數會得到 nothing left，這可以看成模式比對。編譯器由上而下為呼叫者尋找正確的定義，test _ 接住其餘所有情況。

#### 呼叫

函式呼叫比任何運算子結合得都緊：`sum a 9 + 1` 就是 `(sum a 9) + 1`。

當呼叫給出的引數比函式接受的多時，多出來的引數會依每個函式接受的參數個數，由左到右分組：
```
echo sum [x | x in [1..101]] # 即 echo (sum [...])：5050
echo head tail [1, 2, 3] # 即 echo (head (tail [1, 2, 3]))：2
```
如果引數可以有不只一種分組方式，編譯器會要求你加上括號。

`echo` 也是一個函式（屬於標準函式庫，見第 2 章），只接受一個引數：一個名字、一個值、一個呼叫（例如 `echo sum xs`），或是括號裡的任何東西。所以 `echo (5 > 6)` 的括號是必要的。

#### ret

函式的最後一行就是它的回傳值。`ret value` 可以在任何地方（包括迴圈內部）提早離開函式，單獨的 `ret` 以 void 離開：
```
first_negative a =
    loop x in a:
        check x < 0:
            true -> ret x;
            false -> void
    void

main = echo (first_negative [3, -1, 4]) # -1
```
`ret` 不能在串列推導式裡使用。

#### 尾呼叫

每個呼叫都要等它裡面的呼叫結束，而它們都要占用堆疊上的空間，堆疊大約能容納幾萬個這樣的呼叫。比這更深的遞迴會以一個指出函式名稱的 `StackOverflowError` 結束程式。但是，如果一個呼叫的值就是函式的結果，之後再沒有別的事要做，它就處於*尾端位置*：這時函式會用新的參數重新開始，而不是再深入一層呼叫，所以它可以像迴圈一樣重複任意多次。
```
count n total = check n:
    0 -> total;
    else -> count (n - 1) (total + n) # 尾端位置：之後沒有別的事要做

depth n = check n:
    0 -> 0;
    else -> 1 + depth (n - 1) # 不在尾端位置：還要做 `1 +`

main =
    echo (count 1000000 0) # 500000500000
    echo (depth 1000000) # StackOverflowError: the calls of `depth` went too deep
```
- 尾端位置是函式的最後一行和 `ret` 的值，以及它們裡面的：`check` 的各個分支、`if` 區塊的最後一行，以及 `&&` 和 `||` 的右邊。
- 尾端遞迴可以跨越多個函式。編譯器會將符合條件的相互遞迴呼叫轉成跳轉，維持固定的堆疊空間。呼叫結果必須原樣回傳，且不能有待執行的清理操作或依賴目前堆疊框架的區域儲存空間。其他呼叫仍按一般方式執行。
- 函式借用的參數必須是函式自己借用的參數（或它的一部分）、數字或字面值；否則這次呼叫就是一般的呼叫，因為參數借用的東西必須活到呼叫返回為止。

### 函式作為值

函式也是值。不帶參數的函式名稱就是這個函式本身，它可以交給另一個函式，存進變數或陣列裡，之後再呼叫：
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
持有函式的變數可以像函式一樣呼叫：`f 21`。（沒有參數的函式仍然和以前一樣，用名稱就會呼叫它：它的名稱就是它的值。）單獨一行的函式值不會被呼叫，所以什麼也不做，編譯器會對此給出警告：`f = \ -> echo "hi"` 之後，單獨一行 `f` 什麼也不印，而 `f()` 會呼叫它（見下文）。

#### lambda

`\x -> x * 2` 是一個沒有名稱的函式，叫做 *lambda*。參數寫在 `\` 後面，函式本體寫在 `->` 後面：
```
main =
    echo map (\x -> x * x) [1, 2, 3] # [1, 4, 9]
    add = \a b -> a + b
    echo add 1 2 # 3
```
函式本體會盡量向後延伸，和 `ret` 的值一樣，所以作為參數的 lambda 要放在括號裡。參數可以是借用的（`\@s -> len s`），`ret` 會離開這個 lambda。放在括號裡的 lambda 也可以在寫它的地方直接呼叫：`[(\x -> x * 2) n | n in [0..5]]` 是 `[0, 2, 4, 6, 8]`。

lambda 也可以不接受參數：`\ -> echo "hi"`。任何沒有參數的東西，都在它後面緊接著（不留空格）寫 `()` 來呼叫：`hi()`、`btn.on_click()`、`(make_greeting "luna")()`。沒有參數的函式定義也這樣呼叫：對於 `banner = echo "banner"`，`banner()` 執行它，單獨寫 `banner` 也仍然執行它。luna 把每個值都看作一個沒有參數、總是給出這個值的函式（`a = 5` 就是這樣），所以對不是函式的值，`()` 給出這個值本身：`a()` 是 5。
```
banner = echo "banner"
make_greeting name = \ -> "hello " + name

main =
    hi = \ -> echo "hi"
    hi() # hi
    banner() # banner
    echo (make_greeting "luna")() # hello luna
```
`()` 必須緊跟在後面：帶空格的 `f ()` 是錯誤。用 `()` 呼叫接受參數的函式是錯誤，用參數呼叫不接受參數的函式也是錯誤。

lambda 可以使用外層函式的變數。它會*擷取*這些變數：把它們的值帶在身上，所以外層函式結束之後它仍然可以執行：
```
make_adder n = \x -> x + n

main =
    add3 = make_adder 3
    echo add3 4 # 7
    k = 10
    echo map (\x -> x + k) [1, 2] # [11, 12]
```
擷取遵循第 3 章的規則：

- 被擷取的值會移動進 lambda。數字會被複製，所以上面的 lambda 之後 `k` 仍然可用；字串或陣列則不會：`f = \x -> s + x` 之後，`s` 就不能再用了
- 在 lambda 裡面，它擷取的東西是向它借用的，因為它可能執行很多次：可以讀取，但不能交出去，也不能給新值（`\x -> copy s` 給出一個副本）
- lambda 不能擷取借用來的東西（`@` 參數、走訪 `@a` 的迴圈變數）：先把它複製到一個變數裡，再使用那個變數
- 在 trail 的函式裡，lambda 可以使用值的欄位：它像擷取變數一樣擷取它們

#### 函式值的呼叫

當一次呼叫的參數比函式接受的多時（見「呼叫」），函式名稱本身可以作為其中一個參數：`echo map double xs` 就是 `echo (map double xs)`。持有函式的變數只有在別的分組方式都不行時才參與分組：`echo add3 4` 就是 `echo (add3 4)`。由運算式給出的函式，要把運算式放在括號裡來呼叫：`(make_adder 3) 4`。

函式的 trail 是 `Function`：`apply f x :: Function, Int -> Int` 接受任何函式。函式遵循 `Copy`（複製一個函式會複製它擷取的東西），印出來是 `Function`，而且函式不能比較：對它們使用 `==` 是錯誤。

簽名也可以在括號裡寫出一個函式必須接受什麼、給出什麼：`(Int -> Int)` 接受一個 Int 並給出一個 Int，`(@String, Int -> Boolean)` 借用一個 String（`@`）、接受一個 Int 並給出一個 Boolean。
```
apply_int f x :: (Int -> Int), Int -> Int = f x
adder n :: Int -> (Int -> Int) = \x -> x + n
all_short p a :: (@String -> Boolean), [String] -> Boolean = all p a

main =
    echo apply_int (\x -> x + 1) 4 # 5
    echo apply_int (\x -> "no") 4 # 錯誤：argument 1 of `apply_int` must be (Int -> Int), but a lambda gives String when called that way
    echo all_short (\s -> len s < 3) ["a"] # 錯誤：... which borrows its argument 1 (`@`), but this is a lambda, which takes it
```
沒有參數的定義是一個值，它的 trail 可以是函式的 trail，不需要括號：`inc :: Int -> Int = \x -> x + 1` 像檢查宣告的結果一樣檢查這個 lambda，`inc 1` 是 2。（`name :: R` 是宣告值的唯一寫法；沒有 `name :: -> R`。）在 trail 裡也一樣：`a :: Int -> Int = double` 是一個函式的名稱，這裡是 `double` 的別名，而 `a n :: Int -> Int = ...` 是函式本身，兩者都用 `t.a 1` 呼叫。

和簽名裡的其他 trail 一樣，它們在給出函式的地方檢查：這個值可能是的每個函式都必須接受這麼多參數、借用標了 `@` 的參數，並且用這些 trail 的值呼叫時，給出結果 trail 的值。所以錯誤會回報在呼叫處，而不是在呼叫它的那個函式裡面。要寫出這個函式真正會被呼叫時的 trail：用 `Any` 呼叫的函式會針對任何值編譯。maybe（`(Int -> Int)?`，一個函式或 void）也同樣檢查；在陣列裡（`[(Int -> Int)]`），這個 trail 目前只說明元素是函式。

和所有函式一樣，作為值傳遞的函式會針對它收到的參數編譯，接收它的函式也是：`map double xs` 直接呼叫 `double`，不需要任何查找。一個變數也可以持有幾個函式中的某一個，一個陣列也可以持有好幾個函式；這時呼叫會在程式執行時選出正確的那個：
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
這些函式必須接受相同數量的參數，並借用相同的參數，就像同一個函式的各個定義那樣。

#### 欄位中的函式

trail 的欄位可以持有函式。宣告為 `Function` 的欄位接受任何函式，具名函式或 lambda 都可以。用函式的 trail 宣告的欄位，只接受宣告了完全相同 trail 的程式函式；在欄位裡不需要括號：`on_click :: Int -> Int`，或是 `on_key :: String, @Int -> Boolean`，表示借用第二個參數的函式。直接寫在那裡的 lambda 沒有宣告 trail，所以只能放進宣告為 `Function` 的欄位；在建立它的地方宣告了 trail 的 lambda，可以放進宣告了相同 trail 的欄位：`on_click = adder 10`，其中 `adder n :: Int -> (Int -> Int) = \x -> x + n`，或是 `on_click = inc`，其中 `inc :: Int -> Int = \x -> x + 1`。
```
double x :: Int -> Int = x * 2
triple x :: Int -> Int = x * 3

trail Button:
    label :: String
    on_click :: Int -> Int

trail Handler:
    run :: Function
    fire x = run x # 在 trail 自己的函式裡，用名稱呼叫這個欄位

main =
    buttons = [Button {label = "a", on_click = double}, Button {label = "b", on_click = triple}]
    loop b in @buttons:
        echo b.on_click 5 # 10，然後 15
    k = 100
    h = Handler {run = \x -> x + k}
    echo h.run 1 # 101
    echo h.fire 2 # 102
    Button {label = "c", on_click = \x -> x} # 錯誤：the field `on_click` of `Button` takes only functions declared `:: Int -> Int`
```
持有函式的欄位像 trail 的函式一樣呼叫：`b.on_click 5`。不管欄位持有哪個函式，值的 trail 都一樣：`buttons` 是一個 Button 陣列，其中各個 `on_click` 不同。編譯器知道整個程式裡存進某個欄位的每個函式，呼叫時執行這個值所持有的那個。所以一次呼叫必須適合存進這個欄位的每個函式：一個 Handler 的 `run = double`，另一個的 `run = shout`，那麼 `h.run "x"` 是程式的錯誤（`double` 的參數 1 必須是 Int），即使 `h` 正是持有 `shout` 的那個 Handler，因為程式裡沒有任何地方說明欄位持有的是哪個函式。接受不同參數的函式要放在不同的欄位裡。任何可能是幾個函式之一的值都是這樣，例如上面的 `pick`。宣告為 `Int -> Int` 的欄位只持有這樣宣告的函式，所以對它的呼叫依這個宣告檢查。

### trail 定義

trail 描述一類值：它包含什麼，以及它能做什麼。luna 沒有其他的型別：從 `5` 到一個水果，每個值都由 trail 來描述。trail 的名字以大寫字母開頭，例如 `Fruit` 或 `Int`。這只是一種風格，用來把 trail 和其他名字區分開來，並不是規則：`trail fruit` 也是正確的。

目前有這些內建 trail：

- Any（基礎 trail，其他所有 trail 都隱含地遵循它）
- Iterable（String、Array 或 Sequence）
- Sequence（惰性序列，遵循 Iterable 和 Copy）
- Show（可列印，它包含一個 textualize 函式，echo 會呼叫這個函式來取得可列印的 String）
- Compare（包含一個用於比較的 compare 函式）
- Copy（`copy` 的通行證：只有 trail 遵循 Copy 的值才能用 `copy x` 複製）
- Array（所有陣列，它遵循 Iterable、Show）
- Numeric（所有數字，例如整數和浮點數，它遵循 Show 和 Compare）
- Int（整數）
- Float（浮點數）
- String（字元序列）
- Boolean（true 和 false）
- Void（類似其他語言中的 null）
- Function（作為值使用的函式，見「函式作為值」）

所有持有值的內建 trail 都遵循 Copy，除了 Function 以外都遵循 Show（函式印出來是 `Function`），數字和字串還遵循 Compare；陣列在它的元素遵循這些 trail 時也遵循它們。這些 trail 是用 luna 寫在標準函式庫（`src/std/std.luna`）裡的：每個 trail 要求什麼（`trail Compare:` 要求 `compare @other :: Self -> Int`），以及內建的值遵循哪些 trail（`trail Int follow Numeric, Copy:`）。內建的值本身是機器值，由編譯器給出它們的函式，所以整數和浮點數仍然可以混合運算：`1 + 0.5` 是 1.5，因為它們都是數字。

```
sum a b :: Numeric, Numeric -> Numeric = a + b + 5 # 正確
sum "hello" 5 # 錯誤，"hello" 不是數字
```

任何函式的最後一行都會被當成回傳值，它的型別就是回傳型別。你也可以用 ret 關鍵字提早回傳。
可以用下面的程式碼定義一個回傳 void 的函式：
```
foo _ :: Any -> Void = 5
```
雖然這裡寫了 5，但因為這個函式的回傳型別是 void，所以什麼也不會回傳。離開這個函式時，5 會被丟棄。

#### 建立你自己的 trail

```
# 內建的 trail Show，就像用 luna 寫出來的樣子（它是內建的，你不用自己寫）
trail Show:
    textualize :: String # 沒有預設值：每個遵循 Show 的 trail 都必須給出它

trail Fruit follow Show:
    name :: String # name 沒有預設值，所以它是必要的：每個水果都必須給出 name
    peel :: Boolean = false # peel 有預設值，所以可以省略
    textualize = copy name

# 或是你想要一個更具體的 trail
trail Warehouse follow Show:
    rack :: [Fruit]
    textualize = "count:[" + rack.textualize + "]"
    # 如果你不想在這裡給出 textualize 的實作，可以省略，但這表示建立 Warehouse 的地方必須給出它的實作。

buy money :: Int -> Fruit = check true:
    money < 5 -> {name = 1}; # 錯誤，name 必須是字串
    money == 5 -> {peel = true}; # 錯誤，缺少必要的欄位
    money > 5 -> {name = "pineapple", peel = true}; # 正確
    else -> {name = "grape", money = 5} # 錯誤，不能加入多餘的欄位

main = 
    echo (buy 6).name
    echo buy 6
    t = buy 6
    n = t.name # 錯誤，除非複製，否則不能把值從 trail 結構中移出來
    n = copy t.name # 正確
    o = Fruit {name = "orange"} # trail 的名字說明了它是什麼
```

這定義了一個 trail Fruit，回傳型別就是 Fruit。

- **值。** `Fruit {name = "orange"}` 在任何地方都能建立一個 Fruit。單獨的 `{...}` 只能用在它的 trail 已知的地方：宣告的回傳 trail（`-> Fruit`，例如 `buy`）、宣告為 `:: Fruit` 的參數，或是宣告為 `test :: Fruit = {...}` 的全域符號。沒有預設值的欄位必須給出；給出 trail 中沒有的欄位，或是給出 trail 不對的值，都是錯誤。`Fruit {}` 使用所有預設值。
- **欄位。** `t.name` 讀取一個欄位。和 `a !! i` 一樣，它給出的是欄位本身，仍然在 `t` 裡面：你可以讀取它，想保留它就要複製（`copy t.name`）。用不說明值是什麼的 trail 宣告的欄位，例如 `Any`、`Array` 或 `[Any]`，持有程式存進去的東西：對於 `v :: Any`，`Box {v = 5}` 和 `Box {v = Fruit {...}}` 讓 `v` 成為 `Int` 或 `Fruit`，`b.v.name` 可以使用。程式中每個 `Box` 存進這種欄位的值，一次只能有一個 trail（`Fruit` 和 `Shop` 同時出現是錯誤）。
- **有預設值的欄位和沒有參數的函式是同一回事。** `peel :: Boolean = false` 和 `textualize = copy name` 都是一個名字加上一個值。這個值可以依名字使用其他欄位，這些欄位是借用的（想保留一個就要複製：`textualize = copy name`），並在建立值的時候、在它用到的欄位之後計算；`Fruit {...}` 也可以給出它自己的（`Fruit {name = "kiwi", textualize = "a kiwi"}`）。
- **follow。** `trail Apple follow Fruit:` 讓 Apple 擁有 Fruit 的欄位和函式，再加上它自己的，而且在參數或回傳值宣告為 `:: Fruit` 的地方都可以給出 Apple。（宣告為 `Fruit` 的欄位或陣列目前只能裝 Fruit：見「一次一種 trail」。）一個 trail 可以遵循多個 trail：`trail Box follow Show, Compare:`。
- **trail 作為參數。** `print any :: Show -> Void` 接受任何 trail 遵循 Show 的值；這個函式會為它用到的每個 trail 各編譯一次。
- **一次一種 trail。** 一個陣列只裝同一種 trail 的值，一個 `check` 的所有分支也給出同一種 trail：`[Fruit {name = "a"}, Warehouse {rack = []}]` 目前是錯誤的。
- **echo。** `echo` 用值的 `textualize` 印出它。trail 沒有遵循 Show 的值會印出它的 trail 名字（`Fruit`）。
- **Copy。** `copy x` 只接受 trail 遵循 Copy 的值，並逐一欄位地複製它，所以每個欄位也必須遵循 Copy。遵循 Copy 永遠不會改變程式的行為：`y = x` 仍然會移動 `x`。只有內建的 Int、Float、Boolean 和 Void 會自動複製。
- **Compare。** 遵循 Compare 的 trail 要給出 `compare @other :: Self -> Int`，在一個值上呼叫：`a.compare b` 在 `a` 在前時為 -1，相等時為 0，`b` 在前時為 1。`<`、`<=`、`>`、`>=`、`==` 和 `!=` 都由它得出（`a < b` 表示 `a.compare b < 0`），所以只有遵循 Compare 的 trail 才能比較，或是用作 `check` 的模式，而且只能和同一種 trail 的值比較。運算子只讀取它的運算元，所以 `other` 是借用的（`@other`）。`Self` 表示這個 trail 本身（或遵循它的 trail）。
- **Numeric。** 遵循 Numeric 的 trail 表現得像一個數字：它要給出 `add`、`sub`、`mul` 和 `div`（每個都像 `add @other :: Self -> Self`）、`compare` 和 `textualize`，這樣對同一種 trail 的兩個值，`a + b` 就表示 `a.add b`。如果 trail 還給出了 `mod @other :: Self -> Self`，就可以使用 `%`（`a % b` 表示 `a.mod b`）；Numeric 並不要求它。不過，只有內建的數字會自動複製。目前只有內建 trail 才能遵循 Iterable 和 Array。
- **暫不支援。** 一個 trail 只能在它自己的 `trail ... follow ...:` 這一行裡遵循其他 trail；在別處幫既有的 trail（例如 String）加上新的 trail，之後才會支援。

trail 的名字在目前的作用域中必須是唯一的，不能和任何其他外部或內部的 trail 或函式同名。

```
# 假設還有另一個檔案 food.luna，它也包含一個 Fruit trail。
| food#Fruit > # 會造成錯誤，因為這裡已經有一個 Fruit trail 了
| food > # 可以，因為你必須寫 Int -> food.Fruit，這不會和我的混淆。
| food#Fruit > OtherFruit # 可以，這樣改變了它的名字。

test = { x = "a", y = "b" } # 錯誤，編譯器應該告訴使用者這個未知的結構需要一個名字，並停止編譯

test :: Fruit = { name = "orange" } # 正確

```
如果使用者的 trail 遵循了 Numeric 這類內建 trail，它也應該表現得像一個數字，但仍然只有內建的數字（int、float）會預設複製。

trail 的欄位可以使用它自己的 trail，進而允許遞迴的 trail；但如果這樣做，這個欄位的型別會變成 T?，它可以是 void，以避免產生無窮無盡的鏈。

#### 在 trail 中宣告函式

在 trail 內部，它的欄位和函式都可以依名字使用（它們屬於這個值本身），而 trail 的函式在一個值上呼叫：`t.print x`，或是 `(Test {}).print x`。沒有函式主體的函式（例如下面的 `compare`）要由遵循它的 trail 給出：缺少某個函式的 trail 不能建立值，而且 `{...}` 不能給出帶參數的函式。欄位的預設值不能呼叫 trail 的函式，因為這時值還沒有建立出來。

trail 的函式可以做任何函式能做的事：它可以有多個定義，由上而下依序嘗試（`describe n :: Int -> String = ...` 和 `describe n :: String -> String = ...`），可以用模式拆開陣列（`total (x:xs) = x + total xs` 和 `total [] = 0`），也可以用在呼叫鏈裡（`echo b.total reverse xs` 就是 `echo (b.total (reverse xs))`）。遵循另一個 trail 的 trail 可以給出同名函式的定義：它們會先被嘗試，然後才是繼承來的定義。
```
trail Test:
    print any :: Show -> Void = echo any

# 內建的 trail Compare，就像用 luna 寫出來的樣子（它是內建的，你不用自己寫）
trail Compare:
    compare @other :: Self -> Int # 沒有函式主體：每個遵循 Compare 的 trail 都必須給出它
```

Ordering 應該是一個列舉，之後會加入，現在可以先用 Int 代替。

#### void 與 maybe 型別

void 是唯一的「無」值，`echo` 把它印成 `void`。一個函式如果在某些路徑上給出值、在另一些路徑上給出 void，它的型別就是 *maybe* 型別：`head [1, 2]` 是 `Int?`，因為 head 對空陣列給出 void。編譯器會自己推斷出 maybe 型別。

- void 會穿過運算子：`head [] + 1` 是 void。
- 在需要真實值的地方（不接受 void 的參數、範圍的結束值、宣告的回傳型別），maybe 值是錯誤的，直到你用 check 處理了 void 的情況：
```
first_or_zero a =
    h = head a
    check h:
        void -> 0;
        else -> h # 這裡 h 是 Int，而不是 Int?
```
`void ->` 只比對 void。

maybe 型別也可以寫出來：在內建 trail 後面加 `?`。`half n :: Int -> Int?` 可能給出 void，`or_zero x :: Int? -> Int` 接受 void，欄位 `nickname :: String?` 可以存放 void。你自己定義的 trail 還不能加 `?`（`Fruit?` 以後會支援）。

#### 一個值是否遵循某個 trail？`:?`

`value :? Trail` 在這個值遵循這個 trail 時為 true，就像 Java 裡的 `instanceof`。每個值都遵循 Any，所以 `anything :? Any` 永遠為 true。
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
    echo (h :? Int) # true：h 是一個 Int?，裡面是 1
    echo (a :? Any) # true：一切都遵循 Any
```

- 右邊的 trail 和簽名裡的寫法一樣：內建 trail（`Int`、`Numeric`、`Show`、`Iterable` 等）、程式定義的 trail（`Fruit`，或來自連結檔案的 `food.Fruit`）、陣列（`[Int]`）或者 maybe 型別（`Int?`）。
- 一個值遵循它自己的 trail，以及這個 trail 遵循的所有 trail，正如它的 `follow` 那一行（內建的 trail 則是 `src/std/std.luna`）所寫的。陣列在它的元素被宣告為 `T` 時才遵循 `[T]`，而不是剛好都是 `T` 的時候：`[1, 2] :? [Numeric]` 為 true，但一個 `Int?` 陣列即使裡面沒有 void，也不是 `:? [Int]`。
- 對大多數的值，編譯器就知道答案。只有可能屬於幾種 trail 的值，例如上面的 `Int?`，或者一個給出字串或數字的 `check`，才在程式執行時檢測。
- `:?` 只讀取這個值，和 `==` 一樣：`s :? String` 之後，`s` 仍然可以使用。
- `:?` 的優先順序和 `==` 相同，也不能和它連寫：`x + 1 :? Int` 檢測的是 `x + 1`，而 `x :? Int == true` 需要加括號。
- 它不會改變變數的型別：在 `check x :? Int:` 的 `true -> ...` 分支裡，`x` 仍是原來的型別。

### 多檔案以及如何連結它們

有時你沒辦法把所有程式碼都寫在一個檔案裡，所以這裡是大型專案的解決方案。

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
現在你想在 main.luna 中使用 pred：
```
# 搜尋的根目錄是主進入點檔案所在的位置，在這個例子中，src 就是根路徑。
# 因為 entity 和它所在的資料夾同名，所以這裡只需要寫 entity
| entity > et # 這一行必須放在檔案的最上面，et 是 entity 的別名，可以省略。
# 但對於 try.luna，你必須寫出完整路徑
| entity/try > try 

echo et.pred 5 # 得到 4
```
只連結一部分：
```
| entity#pred, next > # 只連結 pred 和 next
# 如果你想幫它們取別名
| entity#pred, next > p, n # 別名會和前面讀到的符號一一對應

echo pred 5 # 得到 4
```

使用 ``lunac`` 時不需要寫出所有檔案，只要提供 main.luna（或是其他包含 ``main`` 進入點的檔案），編譯器會自動找到其他檔案。

還有幾條規則：

- 不寫 `>` 時，整個檔案以它的檔名來使用：寫了 `| entity/try` 之後，就用 `try.pred`。
- 每個檔案只看得到它自己的定義、它連結的檔案，以及標準函式庫。所以兩個檔案可以定義同名的符號，而被連結的檔案看不到 main.luna 的定義，除非它連結了 main.luna。
- 被連結的檔案也可以連結其他檔案（它的路徑同樣從 main.luna 所在的資料夾開始），檔案之間也可以互相連結。
- 一個檔案中定義的名字不能再依名字連結進同一個檔案：用 `>` 幫連結進來的那個取另一個名字。

#### 檔案私有函式

在函式宣告的名稱前加 `_`，只有宣告它的檔案能直接引用該函式。呼叫、遞迴和將函式當作值傳遞時，使用去掉這個標記的名稱。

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

編譯器會拒絕 `ops.double`、`ops._double` 和 `| math_ops#double`，使用別名也無法匯入。私有函式不會自動匯出到動態函式庫，明確指定 `--export` 也會報錯。同名多載必須具有相同的可見性。`trail` 方法遵循相同規則。參數、區域變數和欄位名稱中的底線仍是名稱的一部分。

## 第 2 章 內建值與函式

有了數值、字串和陣列，我們還需要一些函式來幫我們做更多事情。它們是用 luna 自己寫的，在標準函式庫裡（`src/std/std.luna`，見第 4 章），建立在編譯器提供的幾個基本操作之上：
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
len 回傳可迭代物件的長度。
head 取出可迭代物件的第一個元素，tail 取出剩下的部分。
init 取出除了最後一個之外的所有元素，last 只取最後一個。
reverse 依相反的順序給出元素。
沒有元素時，head、tail、init 和 last 給出 void。
copy 給出 trail 遵循 Copy 的值的一份副本，所有內建的值都遵循它（見第 3 章和「trail 定義」）。
slice 給出從第一個位置開始、到第二個位置為止（不包括它）的元素；超出陣列或字串的位置會被移到它的兩端，所以 `slice a 1 99` 就是第一個之後的所有元素。
at 和 `!!` 一樣給出某個位置上的元素，但位置超出範圍時會以 `IndexError` 結束程式，而不是給出 void，所以它的結果永遠不是 void。

這些函式只讀取交給它們的東西（是借用的），給出的是副本：`head names` 是第一個名字的副本，`names` 自己的元素一個不少。所以元素必須遵循 Copy。`!!` 給出的則是元素本身（見第 3 章）。

`len`、`slice`、`at` 和 `copy` 是只有機器才能對內建值做的少數幾件事，所以由編譯器提供。`src/std/std.luna` 把它們宣告為內建 trail 的 `native` 函式，其中 `Self` 是值本身的型別，`Element` 是它的元素的型別（字串的元素是字串）；其餘的一切都是在它們之上用 luna 寫的：
```
trail Array follow Show, Copy, Iterable:
    native len :: Int
    native slice from to :: Int, Int -> Self
    native at i :: Int -> Element

head @a :: Iterable? = copy (a !! 0)
```
`echo` 也是這樣用 luna 寫的：它印出 `text x`，也就是這個值顯示出來的樣子（它的 `textualize`，或是沒有遵循 Show 的 trail 的名字），再加一個換行。

字串是字元的序列，而不是位元組的序列：`len "héllo"` 是 5，`"héllo" !! 1` 是 `"é"`。

如果程式定義了和內建函式同名的函式（例如上面的 `head (x:xs) = x`），就會使用它自己的定義。

## 第 3 章 所有權

luna 沒有垃圾回收，你也永遠不需要自己釋放記憶體。取而代之的是：每個值都恰好有一個擁有者，也就是持有它的變數。當擁有者用完時（它所在的函式結束，或是它所在的那一輪迴圈結束），這個值就會被釋放。這和 Rust 的做法一樣。

### 移動

把一個值交給別人就會**移動**它，舊的名字就不能再用了：
```
main =
    s = "hello"
    t = s # 字串移動到 t
    echo t # hello
    echo s # 錯誤：s 的值已經被移走了
```
以下情況會移動一個值：

- 把它綁定到另一個名字（`t = s`）
- 把它傳給函式（`f s`）
- 回傳它，或是把它放進陣列（`[s]`）
- 把它交給 `++`、`**`，或是走訪它的迴圈、串列推導式

移動不會複製任何東西：新的擁有者拿到的就是同一個值。所以 `x = x ++ [4]` 是在舊陣列的基礎上附加，而不是複製它。給一個名字新的值（`s = "again"`）會讓它重新可用。

數字則不同：`Int`、`Float`、`Boolean` 和 `Void` 的值（以及它們的混合，例如 `Numeric`）會被**複製**，因為複製一個數字的成本並不比移動它高。它們遵循 `Copy` *trail*，trail 是一種標記，說明某個型別能做什麼：
```
n = 5
m = n
echo (n + m) # 10，n 仍然可用
```

### 借用

用 `@` 標記的參數只**借用**它的引數：呼叫者仍然保有它。
```
greet @name = "hello " + name

main =
    s = "luna"
    echo (greet s) # hello luna
    echo s # luna：greet 只是借用了 s
```
在函式內部，被借用的參數仍然屬於呼叫者，所以它是唯讀的：

- 你可以讀取它，也可以把它轉借給另一個 `@` 參數：`total @a = sum a` 沒有問題，因為 `sum` 也是借用
- 你不能給它新的值：參數是 `@a` 時，函式主體裡寫 `a = 1` 是錯誤的
- 你不能把它交出去：`keep @a = a` 和 `wrap @a = [a]` 都是錯誤的

想保留借來的東西，就要求一份副本：`keep @a = copy a`。`copy` 是 luna 複製字串或陣列的唯一方式，所以你總是看得到複製發生在哪裡。

同一個函式中參數個數相同的所有定義，必須借用相同的參數，因為呼叫無法事先知道它會走到哪個定義。

### 迴圈

走訪陣列的迴圈會拿走這個陣列：每個元素依序移動到迴圈變數中。想保留陣列，就用 `@` 借用它：
```
main =
    names = ["ann", "bob"]
    loop n in @names: # 借用 names
        echo n
    echo names # 仍然可用
    loop n in names: # 拿走 names：每個元素移動到 n 中
        echo (n + "!")
```
串列推導式也一樣：`[len w | w in @names]` 借用 `names`，`[w + "!" | w in names]` 拿走它。走訪 `@names` 的迴圈變數是一個借來的元素：它不能被給予新的值，也不能被交出去。

### 元素

`a !! i` 給你的是元素本身，它仍然在 `a` 裡面，而不是一份副本。你可以讀取它，但想保留它就需要複製：
```
main =
    names = ["ann", "bob"]
    echo (names !! 0) # 沒問題：只是讀取
    first = names !! 0 # 錯誤：這個元素仍然在 names 裡面
    first = copy (names !! 0) # 沒問題
    first = head names # 也沒問題：head 給出的是副本
```
數字照常複製，所以 `x = [1, 2] !! 0` 沒有問題。欄位也一樣：`t.name` 是欄位本身，仍然在 `t` 裡面，所以 `n = t.name` 是錯誤，而 `n = copy t.name` 沒有問題。

### 借用期間

當某個東西被借用時，它的擁有者必須保有它。在借用結束之前，你不能移動它，也不能給它新的值：
```
f @x y = x + y

main =
    s = "x"
    echo (f s s) # 錯誤：f 借用 s 的同時，第二個 s 會把 s 移走
    names = ["ann"]
    loop n in @names:
        names = [] # 錯誤：names 正被迴圈借用
```

`Copy` 是內建 trail 之一（見第 1 章的「trail 定義」）。

## 第 4 章 標準函式庫

用 `| http` 匯入 [HTTP 函式庫](docs/http.md)，傳送和解析 HTTP 訊息，或在本機啟動伺服器。用戶端支援 HTTP、HTTPS、同步與非同步呼叫和 UTF-8 文字。可以先執行[本機伺服器](samples/http_server.luna)，再用[桌面用戶端](samples/http_client.luna)傳送中文訊息。

[應用程式開發指南](docs/development.md)介紹非同步工作、`Result`、泛型、`| json`、`| fs`、`| path` 及離線套件管理。執行[進階控制項範例](samples/views.luna)可以體驗樹狀檢視、可捲動表格和模態對話框。

用 `| math` 匯入隨編譯器提供的[數學函式庫](docs/math.md)，可使用三角函式、次方、對數、內插和三維向量。例如 `math.length (math.vec3 3 4 0)` 會傳回 `5.0`。專案中的 `math.luna` 或 `math/math.luna` 優先。

這些函式是用 luna 本身寫的（`src/std/std.luna`），會跟每個程式一起編譯；只有程式用到的函式才會進入可執行檔。如果程式定義了同名的函式，就會改用它自己的定義。

| 函式 | 結果 | 它的陣列或字串 |
|---|---|---|
| `sqrt x` | 計算 Int 或 Float 的平方根，傳回 Float。負數傳回 NaN | |
| `abs x` | 與零的距離 | |
| `max a b`、`min a b` | 兩個可以比較的值中較大的、較小的 | |
| `sum a`、`product a` | 總和（空陣列為 0）、乘積（空陣列為 1） | 借用 |
| `average a` | 平均值（浮點數），空陣列為 void | 借用 |
| `maximum a`、`minimum a` | 最大、最小的元素，空陣列為 void | 拿走 |
| `contains a x`、`count a x` | `a` 中是否有等於 `x` 的元素、有幾個 | 借用 |
| `index_of a x` | 第一個等於 `x` 的元素的位置，沒有則為 void | 借用 |
| `remove a x` | 不等於 `x` 的元素 | 拿走 |
| `take n a`、`drop n a` | 前 `n` 個元素、其後的元素 | 拿走 |
| `flatten a` | 把 `a` 中的陣列串接起來：`flatten [[1], [2, 3]]` 是 `[1, 2, 3]` | 拿走 |
| `is_empty a` | 是否沒有元素 | 借用 |
| `join a sep` | 用 `sep` 串接字串：`join ["a", "b"] ", "` 是 `"a, b"` | 借用 |
| `split s sep` | 依字元 `sep` 分割出的各部分：`split "a,b" ","` 是 `["a", "b"]` | 借用 |
| `repeat s n` | 把 `s` 重複 `n` 次 | 借用 |

「借用」表示呼叫者保有這個陣列（`@a`）；「拿走」表示它被移動進函式，因為結果是由它的元素構成的。

這些函式接受一個函式（見第 1 章的「函式作為值」），具名函式或 lambda 都可以：

| 函式 | 結果 | 它的陣列或字串 |
|---|---|---|
| `map f a` | 對每個元素套用 `f`：`map double [1, 2]` 是 `[2, 4]` | 拿走 |
| `filter p a` | 使 `p` 為真的元素：`filter (\x -> x > 1) [1, 2, 3]` 是 `[2, 3]` | 拿走 |
| `fold f acc a` | 從 `acc` 開始，依序對目前的結果和每個元素套用 `f`：`fold (\total x -> total + x) 0 [1, 2, 3]` 是 6 | 拿走 |
| `any p a`、`all p a` | `p` 是否對至少一個元素為真、是否對每個元素都為真 | 借用 |
| `find p a` | 第一個使 `p` 為真的元素（副本），沒有則為 void | 借用 |

`filter`、`any`、`all` 和 `find` 把每個元素借給 `p`，`p` 只檢測它。對數字來說任何函式都可以；對其他元素，`p` 必須借用它的參數：`filter (\@s -> len s > 3) words`。

### 排序

| 函式 | 結果 | 它的陣列 |
|---|---|---|
| `sort a` | 從前到後排好的元素：數字從小到大，字串依字典順序，trail 的值依它的 `compare` | 拿走 |
| `sort_by key a` | 依 `key` 對每個元素給出的值排序：`sort_by (\x -> -x) [1, 3, 2]` 是 `[3, 2, 1]` | 拿走 |
| `sort_order a` | 排好序後各元素的位置：`sort_order [30, 10, 20]` 是 `[1, 2, 0]` | 借用 |
| `arrange a order` | 依 `order` 中的位置排列的元素：`arrange ["a", "b", "c"] [2, 0, 1]` 是 `["c", "a", "b"]` | 拿走 |

排序是穩定的：相等的元素（或相等的 key）保持原來的順序。`key` 和上面的 `p` 一樣借到每個元素，所以元素不是數字時它要借用自己的參數：`sort_by (\@p -> p.age) people`。`arrange` 把每個元素移動到新位置，不複製，所以 `order` 必須恰好列出每個位置一次；否則程式以 `ValueError` 結束。`sort` 就是 `arrange a (sort_order a)`，用 luna 寫成（對位置做合併排序）。

比較值的函式（`max`、`min`、`maximum`、`minimum`、`contains`、`count`、`index_of`、`remove`）適用於每個遵循 Compare 的 trail，包括程式自己定義的：`max (Money {cents = 150}) (Money {cents = 999})`。把數字加起來的函式（`sum`、`product`、`average`、`abs`）從 0 或 1 開始，所以它們用於內建的數字。

### 映射

映射（map）給它的每個鍵一個值。它是用 luna 寫的（`src/std/stdd.luna`），是一個依鍵的順序排列的項目陣列，所以 `[]` 就是空映射：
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

| 函式 | 結果 | 它的映射 |
|---|---|---|
| `put m key value` | `key` 持有 `value` 的映射：取代 `key` 原來的項目，或是在它的鍵所在的位置放入新項目 | 拿走 |
| `get m key` | `key` 持有的值（副本），沒有則為 void | 借用 |
| `has_key m key` | `m` 是否有 `key` 的項目 | 借用 |
| `delete m key` | 去掉 `key` 的項目後的映射 | 拿走 |
| `keys m`、`values m` | 依鍵的順序排列的鍵、值（副本） | 借用 |

每個項目都是一個 `Entry {key = ..., value = ...}`，這是函式庫裡的一個 trail，遵循 Show（`echo` 印出 `key: value`）和 Copy。映射是陣列，所以它有 `len`，迴圈和列表推導式會走訪它的項目。鍵用 `<` 比較：數字、字串，或是遵循 Compare 的 trail 的值。尋找一個鍵時，每一步都把要看的項目減半（O(log n)）；`put` 和 `delete` 把項目移動到新位置，不複製它們（O(n)）。定義了自己的 `Entry` 的程式使用它自己的，函式庫保留函式庫的那個。

目前，`Entry` 的欄位持有程式中所有映射存進去的一切（見第 1 章的「欄位」）。數字和字串的映射可以在一個程式裡混用，但如果程式的映射持有 trail 的值，它的所有映射應該使用同樣種類的鍵和值。

### 輸入與輸出

程式用下面這些函式讀取輸入、參數和檔案，以及寫入檔案：

| 函式 | 給出什麼 |
|---|---|
| `read_line` | 輸入（stdin）的下一行，不含行尾；輸入結束時給出 void |
| `read_all` | 剩下的全部輸入，一次讀完 |
| `print s` | 印出字串 `s`，後面不加換行（`echo` 會加） |
| `args` | 程式啟動時得到的參數，是一個字串陣列（不含程式自己的名字） |
| `read_file path` | 檔案 `path` 的內容；讀不了時給出 void |
| `write_file path text` | 讓檔案 `path` 的內容變成 `text`（檔案不存在就建立，存在就取代原有內容）：給出是否成功 |
| `exit code` | 立刻結束程式，結束代碼是 `code`（0 表示一切正常） |
| `lines s` | `s` 的各行：`lines "a\nb\n"` 是 `["a", "b"]`（`\r\n` 行尾也可以） |
| `to_int s`、`to_float s` | `s` 裡寫的數字；不是數字時給出 void：`to_int "-42"` 是 -42，`to_float "2.5"` 是 2.5 |

```
main =
    print "what is your name? "
    name = read_line
    check name:
        void -> echo "goodbye";
        else -> echo ("hello " + name)
```
程式印出的內容會在它等待輸入之前顯示出來，所以你輸入答案之前就能看到問題。`read_line`、`read_file`、`to_int` 和 `to_float` 可能給出 void，所以使用這個值之前要用 `check` 處理（見「void 與 maybe 型別」）。路徑從程式執行時所在的資料夾開始。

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
`lunac sum.luna -r -- a.txt b.txt` 會編譯它，並帶著參數 `a.txt` 和 `b.txt` 執行它。

`read_line`、`read_all`、`print`、`args`、`read_file`、`write_file` 和 `exit` 要接觸程式之外的東西，所以由執行環境提供：`src/std/std.luna` 在它們前面寫上 `native`，只宣告簽名，沒有函式本體（`native read_line :: String?`）。`concat parts` 也是這樣，它把一個字串陣列串接成一個字串，每個字串只複製一次。只有標準函式庫可以宣告 native 函式。`lines`、`to_int` 和 `to_float` 和函式庫裡的其他函式一樣，是用 luna 寫的。

### 視窗

執行 `lunac samples/soft_gui.luna -r` 即可體驗[新擬態控制項範例](samples/soft_gui.luna)。用 `row`、`column` 和 `flex` 巢狀排列控制項，`grow` 分配剩餘空間，`styled` 設定圓角、字型大小和動畫。範例中的 Motion 開關可以即時關閉或恢復過渡動畫。詳見 [GUI 文件](docs/gui.md)和[介面預覽](docs/soft-gui.png)。

程式可以開啟視窗、在裡面繪圖，並回應滑鼠和鍵盤，用的是 `src/std/gui.luna` 裡的函式（見 `docs/gui.md`）。每個像素都由 Luna 自己繪製，所以程式在每個系統上看起來都一樣：在 macOS 上，視窗是一個 AppKit 視窗，它的像素透過 Metal 顯示到螢幕上；在 Windows 上，它是一個 Win32 視窗。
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
