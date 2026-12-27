# Luna 中间表示规范（LIR）

LIR 是带类型的静态单赋值（SSA）中间表示。用 `lunac hello.luna --emit=ir` 可以导出文本，用 `lunac hello.lir -o rebuilt` 可以从文本重新编译。已链接的文本可能包含目标平台的运行库和导入符号，重新编译时应保持相同的目标平台。

## 最小向量示例

把下面的程序保存为 `pair.lir`，运行 `lunac pair.lir -r`，应输出 `-2`。更多类型和内存操作见 [machine.lir](../tests/cases/machine.lir)。

```lir
func @luna.main() {
entry:
  %a = iconst i16 -1
  %b = iconst i16 2
  %v = pack v2i16 (%a, %b)
  %sum = iadd v2i16 %v, %v
  %first = extract i16 %sum, 0
  %word = sext %first to i64
  call void @rt.print_int(%word)
  call void @rt.print_newline()
  ret
}
```

## 模块

模块由 `extern`、`data` 和 `func` 声明组成。所有输入使用同一套类型规则。文本中的整数和布尔值之间必须显式转换。

分号起始的注释持续到行尾，空白和换行分隔词法单元。`@name` 是模块符号，`%v` 是函数内的值，块名只在函数内有效。下列文法中方括号表示可选项，花括号表示重复，带引号的字符按原样书写。

```text
module   = { extern | data | func }
extern   = "extern" @name [ "as" @alias ] "(" [ types ] ")" [ "->" type ]
data     = "data" @name "=" "{" item { "," item } "}"
item     = "i64" integer | "bytes" string | "zero" integer
func     = "func" @name "(" [ params ] ")" [ "->" type ] "{" block { block } "}"
block    = label [ "(" params ")" ] ":" { instruction } term
params   = %v ":" type { "," %v ":" type }
types    = type { "," type }
args     = %v { "," %v }
target   = label [ "(" [ args ] ")" ]
term     = "jmp" target | "br" %v "," target "," target | "ret" [ %v ] | "unreachable"
```

函数、数据和导入的本地名称不得重复。可执行文件从 `@rt.start` 开始。输入未定义该入口时，编译器会合入目标平台运行库，此时用户提供无参数、无返回值的 `@luna.main`。

## 类型与布局

| 写法 | 含义 | 内存字节数 |
|---|---|---|
| `i1` | 布尔值，字面量只允许 0 和 1 | 1 |
| `i8`、`i16`、`i32`、`i64` | 无内置符号属性的定宽整数，由指令选择有符号或无符号语义 | 1、2、4、8 |
| `f32`、`f64` | 二进制单精度、双精度浮点数 | 4、8 |
| `ptr` | 64 位标量地址 | 8 |
| `vN T`（实际写为 `v4f32` 等） | N 个同类型整数或浮点元素，按下标递增紧密存储 | N × 单元素字节数 |

N 只能取 2、4、8、16、32、64，逻辑总位宽最多 512 位。指针和向量不能充当向量元素。每个 `i1` 元素独占一个字节，读取低位。例如 `v4i1` 占 4 字节。`void` 只在无返回值的调用中使用，函数声明省略返回类型。

Luna 源码中的 `Boolean` 在参数、返回值、比较、分支和读写中使用 `i1`。已有数组、记录仍按 8 字节槽定位元素和字段。在运行库的字长接口处，布尔值零扩展为 `i64`，整数条件与 0 比较得到 `i1`。这些机器类型可直接用于 LIR，源码层的内置类型由前端另行定义。

## 指令

有结果的指令写为 `%v = 指令`。下表中 `T` 表示结果类型，存储指令中的 `T` 表示写入类型。默认整数类型为 `i64`，浮点类型为 `f64`，比较结果为 `i1`。向量算术逐元素进行，不隐式广播。普通二元运算的输入类型和结果类型相同。

| 语法 | 规则 |
|---|---|
| `iconst [T] n`、`fconst [T] x` | 标量常量。窄整数截取低位，`i1` 单独校验 |
| `op [T] %a, %b` | 整数指令有 `iadd isub imul sdiv srem udiv urem smin smax and or xor shl shr sar`。加减乘按位宽回绕，移位量对元素位宽取模。除数须非零，有符号除法应避免最小值除以 −1 |
| `op [T] %a, %b` | 浮点指令有 `fadd fsub fmul fdiv`。另有 `fsqrt [T] %a` 和 `fmadd [T] %a, %b, %c`，后者允许融合乘加 |
| `icmp [T] cond %a, %b` | 同类型整数或地址比较，条件为 `eq ne slt sle sgt sge ult ule ugt uge` |
| `fcmp [T] cond %a, %b` | 同类型浮点比较，条件为 `eq ne lt le gt ge` |
| `pack T (%a, %b, …)`、`extract T %v, k` | 用恰好 N 个标量组装向量，或按从 0 开始的常量下标取元素 |
| `op %v to T` | `trunc` 截断整数，`zext` 零扩展，`sext` 符号扩展，`fptrunc` 和 `fpext` 转换浮点精度，`bitcast` 在不同但等位宽的元素类型间保留位模式。所有转换保持元素数 |
| `op [T] %v` | `sitofp` 将有符号整数转为浮点数，`fptosi` 向零取整，`floori` 向下取整。浮点转整数应保证结果可表示 |
| `alloca [T] n`、`addr [T] @name` | 分配 n 字节栈空间或取得符号地址，默认返回 `i64`，可显式指定 `ptr`。导入符号的地址指向导入槽 |
| `iadd ptr %p, %n`、`isub ptr %p, %n` | 地址加减 `i64` 字节偏移 |
| `load T %p, off`、`store T %p, off, %v` | 基址为 `ptr` 或 `i64`，常量偏移以字节计，小端布局。字节访问指令中的 `u8` 读一个字节并零扩展为 `i64`，写入其低字节 |
| `call T @name(args)`、`callptr T %p(args)` | 直接调用须与声明匹配，间接调用由调用方保证签名正确。`extern` 和 `callptr` 只支持标量签名 |

比较的结果类型为 `i1` 或元素数相同的掩码，例如 `icmp v4i1 slt %a, %b`。掩码必须先取出标量条件才能用于分支。将布尔值转换成数字 0 或 1 时应使用 `zext`，有符号扩展会把 `i1` 的 1 扩展为全 1。

数组专用指令 `fmap` 和 `kernel` 的参数及布局见[编译器说明](compiler.md#lir--the-intermediate-representation-lir)。

## 控制流、验证与优化

每个值只定义一次。首块的参数由函数签名给出，禁止跳回首块。其余块的参数由跳转边传入，个数和类型必须逐一相同。块参数在块首定义，普通值在对应指令后可用。同一块中先定义再使用。对从入口可达的块，跨块引用的定义必须支配使用点，即从入口到使用点的每条路径都经过该定义。跳转实参的使用点在发出跳转的块末尾。

每块恰有一个终结指令。`br` 只接受标量 `i1`，1 选择第一目标，0 选择第二目标。`ret` 必须匹配函数签名。`unreachable` 表示执行不应到达此处。

编译器在优化前后校验模块。跨函数条件常量传播沿可执行边合并块参数、直接调用参数和返回值，保留具有副作用的调用。导出函数和地址被取用的函数须考虑未知调用方。全局值编号仅复用支配当前使用点的表达式。循环不变量外提要求存在直接跳到循环头的前置块，跳过内存读写、调用和整数除余等操作。

## 后端边界

两个后端共用类型降级逻辑。普通定长向量目前展开为标量操作，内部直接调用按顺序展开参数，向量返回值写入调用方提供的缓冲区。这是编译器内部约定。数组专用指令仍可使用硬件 SIMD。当前 `f32` 算术通过 `f64` 计算后逐条舍入到单精度。

扩展机器类型时，从 [types.rs](../src/lir/types.rs) 定义元素种类、位宽与合法形状，在 [verify.rs](../src/lir/verify.rs) 明确指令约束，在 [legal.rs](../src/lir/legal.rs) 定义存储和调用约定，并补充文本往返与目标运行测试。
