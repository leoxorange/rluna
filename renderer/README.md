# Luna 3D 渲染器

简体中文 | [English](README.en.md)

## 通用 OBJ 离线渲染

| [玻璃杯、水和焦散](assets/glass.obj) | [不透明几何体和软阴影](assets/study.obj) |
| --- | --- |
| ![玻璃杯](glass.png) | ![几何静物](study.png) |

在 Windows 仓库根目录运行以下命令。离线计算需要 NVIDIA 驱动和兼容的 CUDA 设备，默认直接写入 PNG。

```powershell
cargo build --release
.\target\release\lunac.exe renderer/main.luna --console -o target/luna3d.exe
.\target\luna3d.exe --still renderer/assets/glass.obj --output=renderer/glass.png
.\target\luna3d.exe --still renderer/assets/study.obj --size=988 --samples=160 --output=renderer/study.png
.\target\luna3d.exe --still renderer/assets/cube.obj --draft --output=target/cube.png
```

也可以编译独立入口 `renderer/still.luna`。它与 `main.luna --still` 共用 [offline.luna](render/offline.luna)，参数相同，省略 `--still` 即可。

| 离线参数 | 用途 |
| --- | --- |
| `--scene=路径` | 指定相机和灯光文件，优先于 OBJ 内的 `#luna_scene` |
| `--output=路径.png` | 写入或覆盖 PNG，父目录需存在。指定模型时默认写入 `target/still.png`。省略模型时使用玻璃杯并写入 `renderer/glass.png` |
| `--size=N` | 方形画幅边长，默认 1316 像素，取值 1 至 8192 |
| `--samples=N` | 每像素采样次数，默认 384，每次追踪三个波段 |
| `--photons=N` | 默认发射 402,653,184 个光子。0 关闭焦散。没有透明体、接收面或参与发射的方向光时自动跳过 |
| `--draft` | 658 像素、32 次采样、25,165,824 个光子，默认输出 `target/still-draft.png`。显式数值选项优先 |
| `--preview` | 保存后打开共享纹理预览。Esc 关闭，调整窗口尺寸时只缩放成图 |

### 如何搭建自己的场景

1. 在 OBJ 中声明顶点、法线和面，使用 `mtllib my.mtl` 与 `usemtl Red` 绑定材质。OBJ 的相对引用从模型所在目录解析。没有材质时使用默认漫反射表面。
2. 普通 OBJ 默认按 Y 向上、居中、自动缩放取景。如需保留原始坐标，在 OBJ 里写一行 `#luna_scene my.scene` 或传入 `--scene=my.scene`。后者相对工作目录解析。场景坐标以 Z 向上，长度单位由模型决定。
3. 按 [study.scene](assets/study.scene) 设置相机和光源。修改 OBJ、MTL 或场景文件后直接重新运行程序。可移植的几何和材质使用标准语法，其他 OBJ 软件通常会忽略 `#luna_` 注释。

每行一个场景指令，分量以空格分隔，颜色为线性 RGB。光源可以重复，显式场景只使用列出的光源。

| 指令 | 参数顺序 |
| --- | --- |
| `camera` | 眼睛位置 XYZ、目标 XYZ、向上向量 XYZ、焦距与画幅宽度之比、光轴横纵位置（画幅中心为 0.5 0.5） |
| `sky` / `ground` / `ambient` | 上半球、下半球、漫反射环境光各自的 RGB |
| `sun` | 光线传播方向 XYZ、RGB、角半径正切、焦散权重 |
| `point` | 位置 XYZ、RGB 强度、半径。光照随距离平方衰减 |
| `panel` | 指向环境亮斑的方向 XYZ、RGB、角宽度。用于背景和反射 |

[MTL 读取器](model/mtl.luna) 支持 `newmtl`、漫反射 `Kd`、高光 `Ks` / `Ns`、表面自发光 `Ke`、折射率 `Ni`、单位距离透射率 `Tf` 和不透明度 `d` / `Tr`。未给透明度时使用 `illum` 判断透明类别。带折射的封闭体应共享一致的介质标识。两种介质直接接触时只建一层界面，在材质块中使用 `#luna_boundary 内侧材质名 外侧材质名`。另可用 `#luna_dispersion 红偏差 蓝偏差`、`#luna_bump 强度 横向频率 纵向频率` 设置色散和细纹。参见 [glass.mtl](assets/glass.mtl)。

### 数据流和限制

[OBJ 解码器](model/obj.luna) 与光栅预览共享。[Luna 构建 BVH](render/bvh.luna) 后，将三角面、法线、材质、相机和光源[一起上传](render/upload.luna)。[CUDA 内核](render/still.cu) 通过 BVH 求交，按独立法线插值。方向光的光子经过折射或反射后落在不透明网格上，每个接收三角形按面积分配独立的重心坐标光子图。相机路径计算软阴影、高光、菲涅耳反射、全反射与吸收。[PNG 编码](render/png.luna) 使用系统 GDI+。

当前没有图片贴图、任意漫反射多次弹射或自发光网格采样。点光源只参与直接照明。极小或极大模型使用自定义相机时，应注意世界坐标下的射线偏移和单精度求交误差。

[玻璃杯模型](assets/glass.obj)、[材质](assets/glass.mtl) 和 [灯光](assets/glass.scene) 是可独立编辑的示例。仅在修改 [杯形剖面](model/glass.luna) 后需要运行导出工具，以下命令会覆盖示例 OBJ。正常渲染不加载剖面或参考照片。

```powershell
.\target\release\lunac.exe renderer/export.luna --console -o target/export.exe -r
```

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
.\target\release\lunac.exe renderer/main.luna --console -o target/luna3d.exe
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

OBJ 读取器识别 `v` 和 `f`，支持正负顶点索引以及 `v/vt`、`v//vn`、`v/vt/vn` 写法。顶点需在引用前声明。载入时按包围盒居中，等比缩放到半径 3.5，按面计算法线，双面显示。凸多边形采用扇形三角化。复杂凹面请先在建模工具中三角化。预览读取 MTL 漫反射颜色，使用简化光照。顶点法线、透明材质和场景灯光由离线路径处理。非法位置索引会报告行号，文件或参数错误返回 2。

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
