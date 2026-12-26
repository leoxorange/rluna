# Luna 3D 渲染器

简体中文 | [English](README.en.md)

## 交互视口与 F12 渲染

在 Windows x64 的仓库根目录执行下面的命令。普通 OBJ 和 CPU 渲染只需 Luna、仓库自带的计算模块和 Windows 系统库。

```powershell
cargo build --release
.\target\release\lunac.exe renderer/main.luna --console -o target/luna3d.exe
.\target\luna3d.exe renderer/assets/study.obj
```

1. 用 **Open file** 或 `O` 选择 OBJ 或 Blender 文件。视口会立即绘制实体预览，使用简化光照和材质底色。拖动旋转、滚轮缩放，空格开始或暂停自动旋转。
2. 右上角下拉框切换 **CPU / CUDA**。选择同时作用于视口和下一次 F12。无法初始化 CUDA 时视口会显示提示并继续使用 CPU。
3. 按 **F12** 或点 **Render**，新进程显示构建、光子追踪、采样进度与逐步清晰的结果。主窗口可继续操作。普通模型沿用当前视角，带场景配置的模型使用场景相机。F12 使用 1024 × 1024、每像素 128 次采样、4 次间接反弹，启用焦散时发射 16,777,216 个光子。方形成图与宽屏视口的左右取景范围不同。
4. 结果窗口中按 Esc 或关闭窗口可取消。完成后工作目录下会有 `Luna-<时间戳>.png`，文件名显示在进度栏中。需要自定义分辨率、精度或路径时使用下方离线命令。

### Blender 文件

```powershell
$env:LUNA_BLENDER = 'C:\Program Files\Blender Foundation\Blender 5.2\blender.exe'
.\target\luna3d.exe "D:\Models\scene.blend"
.\target\luna3d.exe --still "D:\Models\scene.blend" --backend=cpu --draft --output=target/scene.png
```

只有导入 `.blend` 才需要本机 Blender。可自动探测常见安装位置，其他位置用 `LUNA_BLENDER` 指定可执行文件。已在 Blender 5.2 测试。[导入脚本](importers/blender.py) 在后台禁用自动脚本执行，读取当前帧求值后的网格、修改器、实例、法线、活动 UV、材质槽及直接连接的 Principled BSDF 图片。中间 OBJ、MTL、场景和贴图保存在 `%TEMP%\Luna-*`，以便后续 F12 进程复用。关闭相关窗口后可清理。

有相机时导入透视视角、背景颜色、太阳和点光，面光及聚光近似为有半径的点光。没有相机时使用自动取景和默认灯光。复杂节点网络、程序纹理、体积、动画序列、正交相机及 Cycles 的特定选项无法完整转换。建议先烘焙图像贴图。Luna 自己执行渲染。

## 通用离线渲染

| [玻璃杯、水和焦散](assets/glass.obj) | [不透明几何体和软阴影](assets/study.obj) |
| --- | --- |
| ![玻璃杯](glass.png) | ![几何静物](study.png) |

在 Windows 仓库根目录运行以下命令。离线计算默认优先 CUDA，初始化不可用时使用 CPU，直接写入 PNG。

```powershell
cargo build --release
.\target\release\lunac.exe renderer/main.luna --console -o target/luna3d.exe
.\target\luna3d.exe --still renderer/assets/glass.obj --output=renderer/glass.png
.\target\luna3d.exe --still renderer/assets/study.obj --size=988 --samples=160 --output=renderer/study.png
.\target\luna3d.exe --still renderer/assets/cube.obj --draft --output=target/cube.png
```

也可以编译独立入口 `renderer/still.luna`。它与 `main.luna --still` 共用 [offline.luna](offline/offline.luna)，参数相同，省略 `--still` 即可。

| 离线参数 | 用途 |
| --- | --- |
| `--backend=auto\|cpu\|cuda` | 选择离线计算设备。显式指定 CUDA 时若不可用则报错 |
| `--bounces=N` | 0 至 16，默认 4。0 关闭间接反弹，玻璃仍可折射 |
| `--scene=路径` | 指定相机和灯光文件，优先于 OBJ 内的 `#luna_scene` |
| `--output=路径.png` | 写入或覆盖 PNG，父目录需存在。指定模型时默认写入 `target/still.png`。省略模型时使用玻璃杯并写入 `renderer/glass.png` |
| `--size=N` | 方形画幅边长，默认 1316 像素，取值 1 至 8192 |
| `--samples=N` | 每像素采样次数，默认 384，每次追踪三个波段 |
| `--photons=N` | 默认发射 402,653,184 个光子。0 关闭焦散。没有透明体、接收面或参与发射的方向光时自动跳过 |
| `--draft` | 658 像素、32 次采样、25,165,824 个光子，默认输出 `target/still-draft.png`。显式数值选项优先 |
| `--preview` | 保存后打开预览，CUDA 使用共享纹理。Esc 关闭，调整窗口尺寸时只缩放成图 |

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

[MTL 读取器](importers/mtl.luna) 支持 `newmtl`、漫反射 `Kd`、高光 `Ks` / `Ns`、表面自发光 `Ke`、折射率 `Ni`、单位距离透射率 `Tf` 和不透明度 `d` / `Tr`。未给透明度时使用 `illum` 判断透明类别。带折射的封闭体应共享一致的介质标识。两种介质直接接触时只建一层界面，在材质块中使用 `#luna_boundary 内侧材质名 外侧材质名`。另可用 `#luna_dispersion 红偏差 蓝偏差`、`#luna_bump 强度 横向频率 纵向频率` 设置色散和细纹。参见 [glass.mtl](assets/glass.mtl)。

### 图片纹理与 PBR

OBJ 的 `vt` 可与顶点和法线分别编号，支持负数。贴图路径相对 MTL 所在目录。PNG、JPEG、BMP 等由 Windows GDI+ 解码，每个路径只在场景缓冲里保存一份。以左下角为 UV 原点，跨边界重复并使用双线性过滤。颜色贴图先从 sRGB 解码，数据贴图按线性值读取。

| MTL 字段 | 含义 |
| --- | --- |
| `Kd`、`map_Kd`、`Ks`、`map_Ks` | 底色和镜面反射因子，颜色与图片相乘 |
| `Pm`、`map_Pm`、`Pr`、`map_Pr` | 金属度、粗糙度。省略粗糙度时从 Ns 换算 |
| `Pc`、`Pcr`、`Ps`、`aniso` | 清漆强度、清漆粗糙度、织物光泽、各向异性 |
| `norm`、`#luna_normal 强度`、`bump -bm 强度 图片` | 切线空间法线或灰度高度贴图 |
| `Ke`、`map_Ke`、`map_AO` | 自发光和环境遮蔽 |
| `map_d`、`#luna_alpha 值` | 与底色图 alpha 相乘，低于 0.5 的区域裁掉 |
| `#luna_transmission 值` | 透射权重，覆盖 d/Tr 推导值，配合 Ni、Tf 使用 |
| `#luna_sss 权重 红半径 绿半径 蓝半径` | 次表面散射，每个波段的平均自由程使用场景单位 |

例如，在封闭、材质一致的网格上使用以下蜡质材质。按实际模型尺寸调整散射半径。自动取景的普通 OBJ 在离线场景中的包围半径约为 1.61。

```text
newmtl Wax
Kd 0.91 0.48 0.26
Pr 0.42
Ni 1.45
Pc 0.15
Pcr 0.2
#luna_sss 0.65 0.12 0.06 0.03
```

### 数据流和限制

[OBJ 解码器](importers/obj.luna) 与光栅预览共享。[Luna 构建 BVH](offline/bvh.luna) 后，将三角面、法线、材质、相机和光源[一起上传](offline/upload.luna)。[CUDA 内核](kernels/still.cu) 通过 BVH 求交，按独立法线插值。方向光的光子经过折射或反射后落在不透明网格上，每个接收三角形按面积分配独立的重心坐标光子图。相机路径计算软阴影、高光、菲涅耳反射、全反射与吸收。[PNG 编码](platform/png.luna) 使用系统 GDI+。

CPU 和 CUDA 共用 [路径追踪内核](kernels/still.cu)。直接光计算采用 GGX、Smith 遮蔽和 Schlick 菲涅耳项。间接光按材质分量采样反射和余弦加权漫反射，长路径通过俄罗斯轮盘终止。次表面在网格内部随机游走，最多 32 步。自发光网格可被路径命中，但没有针对网格光源的显式采样。极小或极大模型使用自定义相机时，应注意世界坐标下的射线偏移和单精度求交误差。

[玻璃杯模型](assets/glass.obj)、[材质](assets/glass.mtl) 和 [灯光](assets/glass.scene) 是可独立编辑的示例。仅在修改 [杯形剖面](examples/glass.luna) 后需要运行导出工具，以下命令会覆盖示例 OBJ。正常渲染不加载剖面或参考照片。

```powershell
.\target\release\lunac.exe renderer/export.luna --console -o target/export.exe -r
```

### CUDA 和 Direct3D 11 显存共享

[interop.luna](platform/interop.luna) 在窗口的 D3D11 设备上创建 BGRA8 纹理并注册给 CUDA。每次显示先映射纹理，将线性显存中的图像复制到映射数组，解除映射后用 D3D11 的 `CopyResource` 提交至交换链。纹理按窗口物理尺寸复用，关闭窗口前先注销。该通路用于 CUDA 的 `--preview` 和无界面叠加的视口。F12 为了显示进度和工具栏会定期回读合成后的像素。

以下命令要求 CUDA 和 D3D11 能在同一设备上工作。`--check-dx` 在保存后提交一帧并退出。[test_dx.luna](test_dx.luna) 在两个不同尺寸的窗口上各提交三帧，再重新映射纹理，逐像素对比原始显存和共享纹理。测试专用的反向复制不进入正常显示路径。

```powershell
.\target\still.exe --draft --check-dx
.\target\release\lunac.exe renderer/test_dx.luna --console -o target/test_dx.exe -r
```

## 视口选项

在 Windows 上载入一个 OBJ 模型，实时旋转、缩放并观察遮挡和光照。省略文件名时显示内置三叶结，共 600 个顶点、1,200 个三角形。右上角的 `CUDA` 或 `CPU` 表示当前实际负责渲染计算的后端。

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

## 目录结构

[main.luna](main.luna) 解析命令行，为选中的模型创建一个渲染会话，退出时释放资源。

| 模块 | 职责 |
| --- | --- |
| [importers](importers/) | 处理 OBJ、MTL 和可选 Blender 导入。 |
| [scene](scene/) | 网格、材质、相机和灯光数据。 |
| [viewport](viewport/) | 窗口事件、工具栏、CPU 光栅化和后端切换。 |
| [offline](offline/) | BVH、图片解码、场景打包、离线调度和进度窗口。 |
| [platform](platform/) | Win32 文件选择与子进程、动态库、CUDA 驱动、D3D11 和 PNG。 |
| [kernels](kernels/) 与 [bin](bin/) | 共享计算源码、构建脚本与预编译模块。 |
| [examples](examples/) 与 [assets](assets/) | 示例几何生成器与可直接加载的模型。 |
| [tests](tests/) | 跨后端成图测试及 Blender 测试场景生成器。 |

OBJ 读取器识别 `v` 和 `f`，支持正负顶点索引以及 `v/vt`、`v//vn`、`v/vt/vn` 写法。顶点需在引用前声明。载入时按包围盒居中，等比缩放到半径 3.5，按面计算法线，双面显示。凸多边形采用扇形三角化。复杂凹面请先在建模工具中三角化。预览读取 MTL 漫反射颜色，使用简化光照。顶点法线、透明材质和场景灯光由离线路径处理。非法位置索引会报告行号，文件或参数错误返回 2。

## 渲染计算和显示

- [CPU](viewport/cpu.luna) 对共享顶点做变换，计算面光照、近面裁剪和透视投影。[raster.luna](viewport/raster.luna) 生成扫描带，交给 `gui_depth_rows` 按每块 8 行并行做深度测试。
- [CUDA](platform/cuda.luna) 通过 Luna [动态库接口](../docs/libraries.md) 加载系统的 `nvcuda.dll`。模型只上传一次。每帧由 [三个内核](kernels/scene.cu) 依次变换顶点、裁剪并光栅化三角形、输出窗口像素。每个三角形使用一个线程块，通过 64 位原子最大值比较正深度倒数和面编号。窗口扩大时按需扩充显存。
- 使用 `--no-hud` 或按 `H` 隐藏文字后，CUDA 会尝试通过共享纹理显示。需要文字叠加、像素校验或设备不兼容时使用 CPU 可读画布。详见[窗口显示](../docs/libraries.md#窗口显示)。

### 部署与内核更新

分发时将 [bin](bin/) 文件夹放到程序旁边，保留 `bin/luna_cpu.dll`、`bin/scene.ptx`、`bin/still.ptx`。如需导入 Blender，附带 `importers/blender.py`。仓库内可输出到 `target/` 或 `renderer/`。CPU 离线模块由同一份内核源代码编译，使用 Windows 线程和系统数学库。CUDA 模块为 PTX 7.0、sm_75，需要兼容的驱动和设备。无需 CUDA Toolkit。

修改内核后使用带 NVPTX 的 Clang 和 lld-link 重新生成三个文件。

```powershell
.\renderer\kernels\build.ps1
```

## 回归测试和性能测量

用 `--console` 编译以查看诊断信息和帧率。用 `--cpu=native` 启用本机 CPU 指令优化。需要分发时可省略此项。

```powershell
.\target\release\lunac.exe renderer/test.luna --console -o target/rtest.exe -r
.\target\release\lunac.exe renderer/main.luna --cpu=native --console -o target/viewbench.exe
.\renderer\tests\regression.ps1
.\renderer\tests\regression.ps1 -Cuda -Windows -Blender $env:LUNA_BLENDER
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
