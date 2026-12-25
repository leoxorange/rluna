# Luna 3D 渲染器

简体中文 | [English](README.en.md)

## 离线静物渲染

![Luna 渲染的玻璃杯、水和桌面焦散](glass.png)

在 Windows 仓库根目录打开 PowerShell。需要 NVIDIA 驱动和兼容的 CUDA 设备，默认无需打开窗口。

```powershell
cargo build --release
.\target\release\lunac.exe renderer/still.luna --console -o target/still.exe
.\target\still.exe
```

默认覆盖 [glass.png](glass.png)，分辨率为 1316 × 1316。每个像素采样 768 次，每次追踪红、绿、蓝三个波段。光子阶段发射 1,610,612,736 条光线，使用 2048 × 2048 的桌面辐照度图。用 `--draft` 快速生成 658 × 658 的 `target/glass-test.png`。用 `--preview` 预览成图，按 Esc 关闭。调整窗口大小时只缩放成图。

### 场景和算法

- [glass.luna](model/glass.luna) 定义玻璃外壁、内壁、圆唇、凹底和水面剖面。剖面绕竖轴旋转，内核直接求光线与圆台或圆环平面的交点。修改剖面后只需重新编译 Luna 入口。
- [still.luna](still.luna) 设置日光方向、相机和折射率，管理显存并分批提交任务。玻璃和水的基准折射率分别为 1.516 和 1.333。
- [still.cu](render/still.cu) 先从光源发射光子，累计透过杯壁和水面的焦散。再从相机反向追踪光线，按菲涅耳反射率选择反射或折射，处理全反射、吸收和三波段色散。最后压缩高光并由 [png.luna](render/png.luna) 调用系统 GDI+ 写入 PNG。
- [sample.jpg](sample.jpg) 仅作构图和光照参考，程序不会读取它。杯形、窗户、灯位和材质依据单张照片估算。环境光、窗框投影和玻璃微表面采用程序化近似。此离线路径目前专用于这组旋转曲面，通用 OBJ 查看器使用下方的光栅化路径。

分发时把 [still.ptx](render/still.ptx) 放在程序旁边。仅当修改设备代码时才需要用支持 NVPTX 的 Clang 重新生成 PTX。

```powershell
clang++ -std=c++17 -x cuda --cuda-device-only -nocudainc -nocudalib --cuda-gpu-arch=sm_75 -Xclang -target-feature -Xclang +ptx70 -S -O3 -ffp-contract=fast renderer/render/still.cu -o renderer/render/still.ptx
```

### CUDA 和 Direct3D 11 显存共享

[interop.luna](render/interop.luna) 在窗口的 D3D11 设备上创建 BGRA8 纹理并注册给 CUDA。每次显示先映射纹理，将线性显存中的图像复制到映射数组，解除映射后用 D3D11 的 `CopyResource` 提交至交换链。纹理按窗口物理尺寸复用，关闭窗口前先注销。预览不经过 CPU 像素缓冲区，保存 PNG 时回读一次成图。

以下命令要求 CUDA 和 D3D11 能在同一设备上工作。`--check-dx` 在保存后提交一帧并退出。[test_dx.luna](test_dx.luna) 在两个不同尺寸的窗口上各提交三帧，再重新映射纹理，逐像素对比原始显存和共享纹理。测试专用的反向复制不进入正常显示路径。

```powershell
.\target\still.exe --draft --check-dx
.\target\release\lunac.exe renderer/test_dx.luna --console -o target/test_dx.exe -r
```

## OBJ 模型查看器

在 Windows 上载入一个 OBJ 模型，实时旋转、缩放并观察遮挡和光照。省略文件名时显示内置三叶结，共 600 个顶点、1,200 个三角形。左上角的 `CUDA` 或 `CPU` 表示当前实际负责渲染计算的后端。

### 快速开始

在仓库根目录打开 PowerShell，构建编译器和查看器，再打开示例立方体。

```powershell
cargo build --release
.\target\release\lunac.exe renderer/main.luna -o target/luna3d.exe
.\target\luna3d.exe renderer/assets/cube.obj
```

也可以把 OBJ 文件拖到 `luna3d.exe` 图标上，或直接传入带引号的路径。

```powershell
.\target\luna3d.exe "D:\Models\my car.obj" --backend=cuda
.\target\luna3d.exe --backend=cpu --fps=60
```

| 启动参数 | 行为 |
| --- | --- |
| `--backend=auto` | 默认选择第一块 CUDA 设备。如果驱动、内核或显存不可用，则用 CPU 渲染。运行中出错时也会回退。 |
| `--backend=cuda` | 强制使用 CUDA，失败返回 1，适合测试 GPU 性能。 |
| `--backend=cpu` | 跳过 CUDA 驱动加载，使用 Luna 的分块光栅化。 |
| `--fps=N` | 设置自动旋转的目标帧率。默认值 0 表示不限帧。 |

用鼠标左键拖动可暂停旋转并手动调整角度，方向键微调，滚轮缩放。空格暂停或继续，`R` 重置，`H` 切换信息和提示，`Esc` 关闭窗口。暂停后窗口等待输入或尺寸变化。

## 三个模块

[main.luna](main.luna) 解析命令行，为选中的模型创建一个渲染会话，退出时释放资源。

| 模块 | 职责 |
| --- | --- |
| [model](model/) | [obj.luna](model/obj.luna) 读取文件，[trefoil.luna](model/trefoil.luna) 生成内置模型，两者都返回 [Mesh](model/mesh.luna)。 |
| [render](render/) | [render.luna](render/render.luna) 选择后端，提供 `open`、`draw`、`name`、`close` 和逐像素校验。 |
| [window](window/viewer.luna) | 管理窗口、相机、输入、帧率和文字叠加，最后调用 `present`。 |

OBJ 读取器识别 `v` 和 `f`，支持正负顶点索引以及 `v/vt`、`v//vn`、`v/vt/vn` 写法。顶点需在引用前声明。载入时按包围盒居中，等比缩放到半径 3.5，按面计算法线，双面显示。凸多边形采用扇形三角化。复杂凹面请先在建模工具中三角化。当前忽略材质、贴图和文件中的法线，不提供模型编辑。非法位置索引会报告行号，文件或参数错误返回 2。

## 渲染计算和显示

- [CPU](render/cpu.luna) 对共享顶点做变换，计算面光照、近面裁剪和透视投影。[raster.luna](render/raster.luna) 生成扫描带，交给 `gui_depth_rows` 按每块 8 行并行做深度测试。
- [CUDA](render/cuda.luna) 通过 Luna [动态库接口](../docs/libraries.md) 加载系统的 `nvcuda.dll`。模型只上传一次。每帧由 [三个内核](render/scene.cu) 依次变换顶点、裁剪并光栅化三角形、输出窗口像素。每个三角形使用一个线程块，通过 64 位原子最大值比较正深度倒数和面编号。窗口扩大时按需扩充显存。
- 使用 `--no-hud` 或按 `H` 隐藏文字后，CUDA 会尝试通过共享纹理显示。需要文字叠加、像素校验或设备不兼容时使用 CPU 可读画布。详见[窗口显示](../docs/libraries.md#窗口显示)。

### 部署与内核更新

分发时把 [scene.ptx](render/scene.ptx) 和程序放在同一目录。仓库内输出到 `target/` 或 `renderer/` 时也会自动查找源码目录中的 PTX。请只使用可信的内核文件。

预生成模块使用 PTX 7.0，目标为 `sm_75`，需要能加载它的 NVIDIA 驱动和计算能力 7.5 或以上的设备。运行和编译 Luna 程序都不需要安装 CUDA Toolkit。只有修改 [scene.cu](render/scene.cu) 后才需要使用带 NVPTX 后端的 Clang 重新生成模块。

```powershell
clang++ -std=c++17 -x cuda --cuda-device-only -nocudainc -nocudalib --cuda-gpu-arch=sm_75 -Xclang -target-feature -Xclang +ptx70 -S -O3 -ffp-contract=off renderer/render/scene.cu -o renderer/render/scene.ptx
```

## 回归测试和性能测量

用 `--console` 编译以查看诊断信息和帧率。用 `--cpu=native` 启用本机 CPU 指令优化。需要分发时可省略此项。

```powershell
.\target\release\lunac.exe renderer/test.luna --console -o target/rtest.exe -r
.\target\release\lunac.exe renderer/main.luna --cpu=native --console -o target/viewbench.exe
.\target\viewbench.exe --smoke
.\target\viewbench.exe --verify
.\target\viewbench.exe renderer/assets/cube.obj --verify
.\target\viewbench.exe --backend=cpu --benchmark
.\target\viewbench.exe --backend=cuda --benchmark
```

- [test.luna](test.luna) 无需窗口或显卡，检查几何、遮挡、共边、裁剪和 OBJ 解析。
- `--smoke` 测量三个视角的像素覆盖，模拟拖动、缩放、暂停、隐藏提示、重置和退出。
- `--verify` 要求 CUDA 可用。它在绘制文字前逐像素比较四个视角，包括近距离视角。GPU 深度键采用单精度，CPU 深度为双精度，近乎共面的三角形可能有细微差异。任一帧差异超过 0.1% 则返回 1。
- `--benchmark` 运行约 3 秒，报告实际后端和平均提交帧率。计时包括渲染、回读、文字、窗口提交和限帧等待，不含模型载入和 CUDA 初始化。比较时使用相同的模型、窗口大小和 DPI，保持不限帧且不要操作窗口。显示器刷新率可能低于提交帧率。

需要分析函数耗时时可以在编译命令中加入 `--profile`。计时会带来额外开销，比较帧率时应关闭。CPU 并行任务数可通过编译选项 `--threads=1` 至 `--threads=16` 调整。
