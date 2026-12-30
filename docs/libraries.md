# Luna 动态库与外部函数调用

Luna 通过系统加载器调用原生动态库。编译器可以直接生成动态库，不需要第三方链接器、LLVM 或 CUDA Toolkit。使用外部库的程序仍需在运行环境中找到那个库。没有调用动态加载接口的普通程序不会自动加载 CUDA。

## 两个项目共享一个库

在仓库根目录运行以下 PowerShell 命令。

```powershell
cargo build --release
$lc = ".\target\release\lunac.exe"
& $lc samples/dynamic/math.luna --shared -o target/math.dll
& $lc samples/dynamic/client.luna -o target/client.exe -r
```

[库项目](../samples/dynamic/math.luna) 无需 `main`。默认导出入口文件中有显式签名的顶层函数，跳过 `main`。加上 `--export=add,scale` 可以只公开指定函数。库的其他源码仍可沿用 Luna 的文件链接语法。

```luna
add a b :: Int, Int -> Int = a + b
scale x k bias :: Float, Int, Float -> Float = x * k + bias
```

[客户端](../samples/dynamic/client.luna) 加载库并取得函数地址。示例中的两个调用分别输出 `42` 和 `10.25`。更新同名库时，只要调用约定、参数和结果类型保持一致，就无需重新编译客户端。请先停止使用该库的程序再替换文件。

```luna
main =
    lib = dyn_open "math.dll"
    if lib == 0:
        exit 1
    f = dyn_symbol lib "scale"
    if f != 0:
        echo (dyn_float f 2.5 4 0.25)
    dyn_close lib
```

## 导出格式与限制

| 编译目标 | 产物 | 支持范围 |
| --- | --- | --- |
| `--target=windows-x64` | PE32+ `.dll` | 生成库及运行 Luna 客户端 |
| `--target=macos-arm64` | 带本地签名的 Mach-O `.dylib` | 生成库及运行 Luna 客户端 |
| `--target=linux-x64` | ELF64 `.so` | 使用 System V AMD64 调用约定 |

```sh
lunac samples/dynamic/math.luna --shared --target=macos-arm64 -o math.dylib
lunac samples/dynamic/math.luna --shared --target=linux-x64 -o math.so
```

在 macOS 上运行客户端时可用 `lunac samples/dynamic/client.luna -r -- "$PWD/math.dylib"`。在 Linux x64（glibc 2.34+）上可用 `lunac samples/dynamic/client.luna -r -- "$PWD/math.so"`。

第一版共享库只支持可独立执行的函数。参数为 `Int`（有符号 64 位整数）或 `Float`（双精度浮点数）。结果也可以是 `Void`。导出名必须唯一，限 ASCII 字母、数字和下划线。对外接口不支持重载、字符串、数组、闭包、对象或可空类型。编译器会拒绝需要进程运行时的操作，例如依赖 Luna 堆分配、I/O 或运行时错误处理的代码。这样调用方和库之间无需共享 Luna 堆或启动代码。

## 加载现有原生库

这是**不安全的底层接口**。动态库有运行程序的全部权限。只加载可信的文件，尽量使用绝对路径。不要把用户输入直接作为库名或函数地址。Windows 使用 `LoadLibraryExW`，仅用文件名时搜索程序目录和 System32。macOS 和 Linux 使用 `dlopen` 并启用 `RTLD_NOW | RTLD_LOCAL`。

| 调用 | 作用 |
| --- | --- |
| `dyn_open path` | 加载动态库，失败返回 0 |
| `dyn_symbol lib name` | 按名称查找符号，失败返回 0 |
| `dyn_call addr ...` | 调用返回 64 位整数或指针的函数 |
| `dyn_float addr ...` | 调用返回 C `double` 的函数 |
| `dyn_void addr ...` | 调用无返回值的函数 |
| `dyn_close lib` | 所有调用完成后卸载，传入 0 无操作 |

地址后可传 0 到 12 个参数。`Int` 和指针走整数调用约定，`Float` 走双精度调用约定。参数类型来自实参，因此 `4` 和 `4.0` 不能随意互换。对于 Windows 上的 32 位整数返回值，只使用低 32 位。示例中的 `success` 只检查 CUDA 状态码的低 32 位。

库加载与符号查找不会验证函数签名。禁止传入失效或伪造的句柄、越界地址，或在卸载库后继续调用旧地址。空地址调用会以错误退出，错误的签名和其他无效地址可能导致进程崩溃或数据损坏。不要直接用这些函数传递 C `float`、按值传递的结构体、可变参数或回调。

### 缓冲区

| 调用 | 作用 |
| --- | --- |
| `dyn_alloc bytes` | 按字节分配清零缓冲区，大小必须为正 |
| `dyn_cstr s` | 分配以零结尾的 UTF-8 副本 |
| `dyn_os_string s` | 分配以零结尾的系统字符串，Windows 使用 UTF-16，macOS 和 Linux 使用 UTF-8 |
| `dyn_os_text ptr` | 将以零结尾的系统字符串复制为 Luna 字符串 |
| `dyn_text ptr` | 从有效的零结尾 UTF-8 地址复制到 Luna 字符串 |
| `dyn_utf8 ptr bytes` | 从可读地址复制指定字节数，保留内嵌的零字节，UTF-8 编码无效时返回 void |
| `dyn_read8 ptr` | 读取一个无符号字节，返回 0 到 255 |
| `dyn_copy_bytes dst src bytes` | 从低地址向高地址逐字节复制，调用方保证源和目标范围有效。若两者重叠，目标起点应在源起点之前 |
| `dyn_read32 ptr`、`dyn_write32 ptr value` | 读写 4 字节整数，读时符号扩展 |
| `dyn_read ptr`、`dyn_write ptr value` | 读写 8 字节整数或指针 |
| `dyn_read_float ptr`、`dyn_write_float ptr value` | 读写 8 字节双精度浮点数 |
| `dyn_free ptr` | 只释放 `dyn_alloc`、`dyn_os_string` 或 `dyn_cstr` 返回的原始地址，每次分配只释放一次 |

传出参数应按原生接口要求分配足够的空间。偏移量以字节为单位，调用方负责检查范围和对齐。库返回的资源按库自己的规则释放，GPU 显存地址不能作为主机指针读写。

## 验证 CUDA 驱动

```powershell
.\target\release\lunac.exe samples/dynamic/cuda.luna -o target/cuda.exe -r
```

[示例](../samples/dynamic/cuda.luna) 通过普通 API 查找 NVIDIA 驱动函数，读取版本与设备名称，在显存中填充 1,025 个整数，复制回主机逐项校验，最后释放显存和上下文。驱动缺失时程序会打印提示并正常退出。编译器没有 CUDA 专用类型、关键字或着色器后端。

## 窗口显示

Windows 默认尝试由系统 Direct3D 11 硬件设备和 DXGI 交换链显示画面，初始化失败时使用 GDI。`gui_gpu_active w.id` 返回窗口当前是否使用 GPU 显示。设置环境变量 `LUNA_GUI_SOFTWARE` 为非空值即可在新建窗口时强制使用 GDI。macOS 延用 Metal。

```powershell
.\target\release\lunac.exe samples/dynamic/present.luna --console -o target/present.exe -r
$env:LUNA_GUI_SOFTWARE = "1"
.\target\present.exe
Remove-Item Env:LUNA_GUI_SOFTWARE
```

窗口仍由操作系统管理。常规绘图命令和文字仍在 CPU 上执行。[3D 渲染器](../renderer/README.md) 可以独立选择 CUDA 或 CPU 做光栅化。带文字的渲染路径把结果读回窗口像素缓冲区，随后由 Luna 绘制文字。静态预览和隐藏文字的 CUDA 查看器可通过 `gui_d3d_device` 借用设备，在解除 CUDA 映射后用 `gui_present_texture` 提交共享纹理。共享纹理不会更新 `gui_pixel` 读取的 CPU 缓冲区。普通 GUI 程序不需要 CUDA。
