# Luna 应用开发指南

从仓库根目录运行 `cargo build --release`。下文用 `lunac` 代指 Windows 上的 `.\target\release\lunac.exe` 或 macOS、Linux 上的 `./target/release/lunac`。源代码和示例使用 UTF-8。

## 任务、超时和取消

```luna
main =
    jobs = [async (\_ -> "page " + text i) | i in [1..4]]
    results = await_all jobs
    loop item in @results:
        if item.ok:
            echo item.value
        else:
            echo item.error
    echo (await (delay 200) 10).error
```

`async` 接受一个函数，将它和所捕获的值交给系统线程池。函数接收一个占位参数 0，返回拥有所有权的字符串。可将结构化数据编码成 JSON。并行执行的任务按提交顺序从 `await_all` 返回结果。

| 调用 | 行为 |
| --- | --- |
| `ready job` | 非阻塞检查任务是否已结束或失效 |
| `task_has_result job` | 非阻塞检查是否有可领取的结果。任务取消或结果已领取时返回 `false` |
| `await job` | 等待并取回结果，消耗任务句柄 |
| `await job 5000` | 最多等待约 5000 毫秒，超时取消交付并返回失败 |
| `cancel job` | 丢弃结果，通知工作函数取消 |
| `task_cancelled` | 在工作函数中检查是否收到取消通知 |
| `delay ms` | 创建定时任务，等待期间不占用工作线程 |
| `task_sleep ms` | 暂停当前线程，支持协作取消 |

每个任务都需要被接收或取消一次。取消是协作式的，已经发出的系统调用可以继续运行，文件写入等副作用不会被撤销。长循环应定期检查 `task_cancelled`。窗口、绘制和输入留在主线程，耗时计算和文件、网络操作交给后台。在视图中使用 `on_task job callback`，不要在按钮回调里等待慢请求。详见[桌面客户端](../samples/http_client.luna)和 [HTTP / HTTPS](http.md)。

## 错误与类型推导

文本 I/O 和任务使用 `Result`，由 `success text` 或 `failure message` 构建。失败时提供非空错误说明。检查 `.ok` 后读取 `.value` 或 `.error`，空文本也可以成功返回。HTTP 响应和 JSON 值有自己的类型，详见各自的字段。

```luna
positive n :: Int -> Result<Int, String> =
    if n > 0:
        ret Result<Int, String> {value = n}
    Result<Int, String> {error = "expected a positive number"}

main =
    r = positive 3
    if r.ok:
        echo r.value
    else:
        echo r.error
```

带类型的 `Result<T, E>` 有两个可选字段，构造时只填写其中一个。仅当值存在且错误为空时 `.ok` 为真。可以用 `check` 处理字段的 `void` 分支。使用内置类型实参的结果可跨模块传递。

```luna
trail Pair<A, B> follow Copy:
    first :: A
    second :: B

identity<T> x :: T -> T = x
first<T> @items :: [T] -> T = at items 0

main =
    p = Pair<Int, String> {first = 1, second = "hello"}
    echo identity (copy p.second)
    echo first [1, 2, 3]
```

泛型函数从实参推导类型变量，支持 `T` 和 `[T]` 等数组位置，同一变量在参数和返回值中必须一致。普通泛型 trail 模板在定义文件中实例化。类型实参使用具体类型名，目前不支持嵌套泛型或跨文件导入模板。

## JSON 和文件

```luna
| fs
| path
| json

main =
    file = path.join "." "settings.json"
    content = fs.finish (fs.read_async file) 3000
    if !content.ok:
        echo content.error
    else:
        root = json.parse content.value
        if root.ok:
            echo (json.get root "theme").value
        else:
            echo root.error
```

`json.parse` 返回 `json.Value`。成功时，`kind` 为 `object`、`array`、`string`、`number`、`boolean` 或 `null`。标量的 `value` 是文本，数字保留原始写法。对象用 `keys` 和 `children` 保存顺序。用 `json.get node "name"` 取第一个同名字段，或用 `json.get node 0` 取数组元素。无效输入和找不到的字段会返回 `.ok == false`，解析错误包含字节偏移。嵌套深度上限为 96。

用 `json.stringify` 输出紧凑文本。例如 `json.stringify (json.object [json.field "theme" (json.string "soft")])` 得到 `{"theme":"soft"}`。还可使用 `json.array`、`json.boolean`、`json.number` 和 `json.null`。详见[读写示例](../tests/cases/json_values.luna)。

| 模块 | 接口 |
| --- | --- |
| `fs` | `cwd`、`exists`、`is_dir`、`list`、`mkdir`、`mkdirs`、`rename`、`remove_file`、`remove_dir` |
| `fs` | `read`、`write`、`read_async`、`write_async`、`finish`、`unpack` |
| `path` | `normalize`、`absolute`、`join`、`parent`、`name`、`stem`、`extension` |

`fs.list dir` 提供排序后的 `.names` 和 `.ok`、`.error`。`exists`、`is_dir` 返回布尔值。同步文本和目录操作使用 `Result`，异步操作用 `fs.finish job` 等待，或在窗口回调里使用 `fs.unpack result`。写入和重命名可以覆盖目标文件，`remove_dir` 只删除空目录。`path.absolute` 判断是否为绝对路径，`normalize` 做词法化简并统一为斜杠，不读取磁盘，也不解析符号链接。

## 离线源码包

假设已有相邻的 `calc/` 和 `app/` 目录，编译器在 PATH 中。在 `calc/` 运行 `lunac pkg init calc 1.0.0`，新建 `calc.luna`，内容为 `double n = n * 2`。在 `app/` 创建 `main.luna`。

```luna
| calc
main = echo calc.double 21
```

在 `app/` 依次执行以下命令。

```sh
lunac pkg init app
lunac pkg add ../calc
lunac pkg list
lunac main.luna -r
lunac pkg pack dist
lunac pkg remove calc
lunac dist/main.luna -r
```

两次运行都应输出 42。`luna.pkg` 保存包名、三段数字版本和本地依赖路径，路径相对清单所在目录。默认版本为 0.1.0。编译时检查直接和间接依赖，遇到版本变化、同名不同来源或依赖环时报告错误。再次执行 `add` 可更新版本。版本固定不校验文件内容。本地模块优先于包和内置模块。

`pack` 要求目标目录尚不存在。它复制项目根目录的 `.luna` 文件、同名源码目录、具有同名入口的模块目录，以及 `vendor/` 中各依赖的入口和同名源码目录。依赖包 `calc` 的辅助源码放在 `calc/` 下，用 `| calc/helper` 导入。静态资源需要另外分发。目前支持本地目录和离线源码快照，没有远程仓库。
