# Luna 数学库

[math.luna](../src/std/math.luna) 用 Luna 实现，随编译器一起分发。编译程序时只有使用到的函数才会生成机器码。用户项目不需要复制源码、安装数学库或加载额外的 DLL。

## 导入和使用

```luna
| math

main =
    angle = math.radians 30
    echo (math.sin angle)                  # 约 0.5
    echo (math.pow 2 10)                   # 1024.0
    echo (math.clamp 15 0 10)              # 10
    echo (math.lerp 20 80 0.25)            # 35.0
    v = math.vec3 3 4 0
    echo (math.length v)                   # 5.0
    echo (math.dot v (math.normalize v))   # 约 5.0
```

也可以使用文件别名或按名称导入。同一程序的各个文件共享同一个 `Vec3` 类型。

```luna
| math > m
| math#Vec3, vec3, sub, cross, normalize

# 根据三角形顶点的绕序求单位面法线。
normal @a @b @c :: Vec3, Vec3, Vec3 -> Vec3 =
    normalize (cross (sub b a) (sub c a))

main =
    n = normal (vec3 0 0 0) (vec3 1 0 0) (vec3 0 1 0)
    echo (m.dot n (vec3 0 0 1))           # 1.0
```

文件链接仍以入口文件的目录为根。若项目已有 `math.luna` 或 `math/math.luna`，`| math` 优先使用项目文件。两个文件都存在时，编译器会提示歧义。只有两者都不存在才加载内置数学模块。

## 标量

下表省略 `math.` 前缀。三角函数使用弧度。Luna 的 `Float` 是双精度浮点数，比较计算结果时应根据数值大小使用容差。

| 名称 | 作用和边界 |
| --- | --- |
| `pi`、`tau`、`e` | π、2π、自然对数的底数。全局常量 `PI` 仍可直接使用 |
| `abs x`、`min a b`、`max a b`、`sqrt x` | 复用已有标准库函数，负数的平方根为 NaN |
| `floor x`、`ceil x`、`round x` | 向下、向上、最近取整。正好在中点时 `round` 取较大的整数。结果需在 Int 范围内 |
| `radians degrees`、`degrees radians` | 角度转弧度、弧度转角度 |
| `sin x`、`cos x`、`tan x` | 正弦、余弦和正切。接近奇数倍 π/2 时正切对输入误差很敏感 |
| `asin x`、`acos x`、`atan x` | 反三角函数。前两者在 [-1, 1] 之外返回 NaN |
| `atan2 y x` | 按象限返回 [-π, π] 内的极角。原点返回 0 |
| `pow x y`、`exp x` | x 的 y 次幂、自然指数。0 的 0 次幂约定为 1。负数的非整数次幂返回 NaN |
| `ln x`、`log x`、`log2 x`、`log10 x` | 前两个都表示自然对数，后两个以 2 和 10 为底。零的对数为负无穷，负数返回 NaN |
| `hypot x y` | 计算直角三角形的斜边，先缩放以减少平方溢出和下溢 |
| `clamp x low high`、`saturate x` | 分别限制到 [low, high] 和 [0, 1]，要求 low ≤ high |
| `lerp a b t`、`smoothstep low high x` | 线性插值允许外推。平滑过渡要求 low < high，区间外返回 0 或 1 |

## 三维向量

`vec3 x y z` 接受整数或浮点数，返回具有 `x`、`y`、`z` 三个 Float 字段的 `Vec3`。向量遵循 `Copy`，运算函数借用输入。

| 名称 | 作用 |
| --- | --- |
| `add a b`、`sub a b`、`scale v k` | 向量和、向量差、按标量缩放 |
| `dot a b`、`cross a b` | 点积、右手系叉积 |
| `length_sq v`、`length v`、`distance a b` | 长度平方、长度、两点距离。只比较距离时可省去开方 |
| `normalize v` | 归一化，零向量保持为零 |
| `min3 a b`、`max3 a b` | 分别取每个分量的较小值或较大值，用于计算包围盒 |
| `lerp3 a b t`、`reflect v n` | 逐分量插值、对单位法线 n 反射 |

[OBJ 加载器](../renderer/importers/obj.luna) 通过分量极值计算模型包围盒，[相机](../renderer/scene/lighting.luna) 通过叉积和归一化构建坐标系。[回归用例](../tests/cases/math_lib.luna) 覆盖大角度、极端尺度、定义域和模块别名。
