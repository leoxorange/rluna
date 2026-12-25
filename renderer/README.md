# Luna 3D 软件渲染器

简体中文 | [English](README.en.md)

这个 Windows 示例会显示一个自动旋转的三叶结。模型由 600 个顶点和 1,200 个三角形组成。顶点变换、光照、裁剪和扫描线区间生成都用 Luna 实现。标准 GUI 库负责窗口、输入、文字和底层像素绘制。整个 3D 渲染过程使用 CPU。

## 编译与运行

在仓库根目录打开 PowerShell，先运行 `cargo build --release` 更新编译器。渲染器使用新版标准库的 `sqrt` 计算向量长度。然后编译并启动渲染器。

```powershell
.\target\release\lunac.exe renderer/main.luna -o target/luna3d.exe -r
```

在本机运行时，可在编译命令中加入 `--cpu=native`。如需启用融合乘加，再加 `--fast-math`，这可能改变浮点舍入结果。分发程序时建议保留默认设置。详见[编译器数值优化说明](../docs/compiler.md#numeric-code-generation)。

下次可以直接运行 `.\target\luna3d.exe`。修改 Luna 源码后，请重新编译。

### 帧率和性能分析

默认不限帧。启动时加 `--fps=60` 可将自动旋转的目标设为每秒 60 帧。`--fps=0` 取消限制。旋转速度根据实际经过的时间计算。暂停后窗口等待事件，拖动、按键或调整大小仍会触发重绘。

```powershell
.\target\luna3d.exe --fps=60
.\target\release\lunac.exe renderer/main.luna --cpu=native --console -o target/viewbench.exe -r -- --benchmark
.\target\viewbench.exe --benchmark --fps=60
.\target\release\lunac.exe renderer/main.luna --cpu=native --profile -o target/viewprof.exe -r -- --smoke
```

`--benchmark` 让窗口自动旋转约 3 秒，输出每秒提交的平均帧数后关闭。测量包含绘制、提交和限帧等待。比较时保持窗口尺寸一致，避免拖动或暂停。帧率统计无法反映显示器实际刷新的次数。

`--profile` 是编译选项。程序正常结束后会向标准错误输出函数名、调用次数和包含子调用的耗时（微秒）。计时本身有开销，请用普通构建测帧率。编译时可用 `--threads=1` 关闭并行，或用 `--threads=8` 最多启用 8 个任务。默认最多 4 个任务，支持范围为 1 到 16。窗口事件和 `present` 由主线程处理。

| 操作 | 效果 |
| --- | --- |
| 按住鼠标左键拖动 | 暂停自动旋转，手动调整观察角度 |
| 方向键 | 小幅旋转模型 |
| 鼠标滚轮 | 拉近或拉远模型 |
| 空格键 | 暂停或继续自动旋转 |
| R | 重置视角和距离，恢复自动旋转 |
| H | 显示或隐藏帧率、三角形数量和操作提示 |
| Esc | 关闭窗口 |

## 换成自己的模型

在 [main.luna](main.luna) 的 `main` 函数之前添加以下定义，创建一个三角形。

```luna
example =
    vertices = [e.vec (-2.0) (-1.5) 0.0, e.vec 0.0 1.5 0.0, e.vec 2.0 (-1.5) 0.0]
    e.Mesh {vertices = vertices, faces = [e.face 0 1 2 0.5]}
```

把 `main` 中的 `mesh = knot 60 10` 改成 `mesh = example`，重新编译运行。按空格暂停后，用方向键观察三角形的正反面。

- `e.vec x y z` 定义一个顶点。相机朝向 Z 轴正方向，Y 轴正方向朝上。
- `e.face 0 1 2 0.5` 依次引用顶点数组中下标为 0、1、2 的顶点。最后一个参数控制色调，取值从 0.0（青色）到 1.0（紫色）。
- 顶点的排列顺序决定面的朝向。按右手定则，向量 `B - A` 与 `C - A` 的叉积应指向模型外侧。渲染器会剔除背面，所以单个三角形转到背对相机时会消失。

在自己的窗口中使用渲染器时，先清空画布，再调用 `e.render canvas mesh yaw pitch distance`，最后调用 `present w` 显示画面。模型先绕 Y 轴旋转 `yaw`，再绕 X 轴旋转 `pitch`，两个角度都用弧度表示。最后沿 Z 轴正方向平移 `distance`。

## 一帧画面是怎样生成的

1. [main.luna](main.luna) 沿三叶结曲线生成一圈圈圆形截面，用三角形连接相邻截面。窗口事件和计时器决定每帧的旋转角度与距离。
2. [engine.luna](engine.luna) 将顶点变换到相机坐标系，剔除背面，根据法线计算每个面的颜色。对于穿过近裁剪面的三角形，先裁掉离相机过近的部分，再做透视投影。
3. [raster.luna](raster.luna) 沿中间顶点所在的水平线拆分三角形，逐行计算每个三角形覆盖的像素区间。

当多个三角形覆盖同一行时，渲染器用深度倒数 `q = 1 / z` 判断遮挡。**q 越大，表面越靠近相机。** 扫描线区间 `DepthSpan` 包含左右边界、颜色、深度倒数的初值和斜率。GUI 运行时的 [gui_depth_rows](../src/runtime/gui.lir) 每 8 行分一块，交错分配给各个任务。每个任务只写自己的行，并反复使用一行深度和颜色缓冲区。对同一像素，保留正深度倒数最大的颜色，平局时保留先到的颜色。连续同色像素合并绘制，空白区域保留原背景。所有任务结束后，主线程再叠加文字并提交画面。

`visible` 保留为无需打开窗口的参考实现，供几何测试使用。[窗口深度测试](../tests/cases/window_depth.luna) 逐像素检查平局、深度交叉、裁剪、空行及末尾不足 8 行的分块。

当前实现支持不透明三角形，采用平面着色，每个逻辑像素采样一次。暂不支持纹理、透明混合和抗锯齿。

## 运行测试

[测试程序](test.luna) 无需打开窗口，可验证透视投影、遮挡关系、共边覆盖、裁剪和背面剔除等行为。通过后会输出 `Renderer tests passed`。

```powershell
.\target\release\lunac.exe renderer/test.luna -o target/rtest.exe --console -r
```

Windows 窗口测试使用默认三叶结模型。若已替换模型，先恢复 `mesh = knot 60 10`。测试会从三个角度渲染并读取窗口像素，检查模型覆盖范围，再模拟鼠标和键盘操作，最后自动关闭窗口。

```powershell
.\target\release\lunac.exe renderer/main.luna -o target/renderer.exe --console -r -- --smoke
```
