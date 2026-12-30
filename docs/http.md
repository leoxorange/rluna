# Luna HTTP 库

用 `| http` 导入随编译器分发的 [http.luna](../src/std/http.luna)。它用 Luna 实现报文解析，通过动态库接口调用 Windows Winsock、macOS libSystem 或 Linux glibc。项目自己的 `http.luna`、`http/http.luna` 优先，因此请给导入此库的入口文件起其他名字。

## 在桌面应用中试用

从仓库根目录执行 `cargo build --release`，再用两个 PowerShell 终端分别运行下面的命令。

```powershell
.\target\release\lunac.exe samples/http_server.luna -o target/http_server.exe -r
```

```powershell
.\target\release\lunac.exe samples/http_client.luna -o target/http_client.exe -r
```

[本地服务器](../samples/http_server.luna) 监听 `127.0.0.1:8080`。打开 [桌面客户端](../samples/http_client.luna)，输入文字并按 Enter 或点击 Send。客户端将文字 POST 到 `/echo`，显示状态码和服务器返回的原文。在服务器终端按 Ctrl+C 停止。

## 客户端

```luna
| http

main =
    r = http.get "http://127.0.0.1:8080/"
    if r.error != "":
        echo r.error
    else:
        echo r.status
        echo r.header "Content-Type"
        echo r.body
```

`http.post url body` 发送文本。要指定请求方法和请求头，可以构造 `http.Request` 并调用 `http.send`。

```luna
| http

main =
    request = http.Request {
        url = "http://127.0.0.1:8080/echo?source=desktop",
        method = "POST",
        headers = [http.header "Content-Type" "application/json"],
        body = "{\"message\":\"你好\"}"}
    response = http.send request
    echo response.status
    echo response.body
```

- 客户端从 `url` 提取主机、端口、路径和查询串，忽略片段。HTTP 默认端口为 80，HTTPS 为 443，默认方法为 GET。域名使用 ASCII，路径和查询参数按原文发送，需要时请先做百分号编码。
- 响应包含 `status`、`reason`、`headers`、`body` 和 `error`。连接、格式或编码错误返回 `status = 0`，并设置 `error`。404、500 等 HTTP 响应保留实际状态码和正文。
- 请求和响应都支持 `.header "字段名"`，忽略大小写，返回第一个匹配值，缺失时返回空字符串。遍历 `.headers` 可以读取同名的多个字段。每个 `http.Header` 包含 `name` 和 `value`。
- 库负责 Host、Content-Length、Connection 和报文分帧。不要手动设置这些头、Transfer-Encoding 或 Expect。非空正文默认使用 `text/plain; charset=utf-8`。

## HTTPS 与异步请求

```luna
| http

main =
    task = http.get_async "https://example.com/"
    response = http.finish task 10000
    if response.error == "":
        echo response.status
    else:
        echo response.error
```

`get`、`post`、`send` 根据 URL 自动选择 HTTP 或 HTTPS。Linux 目前仅支持明文 HTTP，HTTPS 请求会返回错误。HTTPS 调用 Windows WinHTTP 或 macOS Foundation，由系统处理证书和主机名验证。系统还可能处理代理和重定向。响应的 `reason` 有时为空，业务逻辑应判断 `status`。

`http.get_async url`、`http.post_async url body`、`http.send_async request` 立即返回 `Task`。控制台程序用 `http.finish task` 取回响应，可在最后传入毫秒超时。窗口使用 `on_task task received`，在回调里调用 `http.unpack result`。完成回调运行在窗口线程上。参见[可取消的桌面客户端](../samples/http_client.luna)和[任务生命周期](development.md)。

## 本地服务器

```luna
| http

handle @request :: http.Request -> http.Response =
    if request.method == "POST" && request.path == "/echo":
        ret http.reply 200 request.body
    http.reply 404 "Not found"

main = http.serve 8080 handle
```

`http.serve port handler` 依次处理请求。处理函数读取 `method`、`path`、`query`、`headers`、`body`，返回 `http.reply status body` 或自定义的 `http.Response {status = 200, headers = [...], body = ...}`。格式错误的请求直接返回 400。收到 HEAD 时只发送响应头。

也可以自行控制生命周期。以下程序让系统分配端口，接收一次请求后关闭监听套接字。

```luna
| http

handle @r = http.reply 200 r.path

main =
    server = http.listen 0
    if server.error == "":
        echo server.port
        accepted = http.serve_once server handle
    else:
        echo server.error
    http.close server
```

`serve_once` 会阻塞等待下一次连接，无法接受连接时返回 `false`。用完后调用一次 `http.close`。监听地址固定为 IPv4 回环地址，其他设备不能通过局域网访问它。

## 单独解析报文

```luna
| http

main =
    r = http.parse_request "POST /echo?id=7 HTTP/1.1\r\nHost: localhost\r\nContent-Length: 6\r\n\r\n你好"
    echo r.path
    echo r.query
    echo r.body
    s = http.parse_response "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"
    echo s.body
```

两个函数都只读取第一条完整消息，解析失败时检查 `.error`。行尾使用 CRLF。按 [HTTP/1.1 报文分帧规则](https://www.rfc-editor.org/rfc/rfc9112.html#section-6.3)计算正文长度，用 `utf8_size` 获取字节数，`len` 返回字符数。解析器支持 Content-Length、chunked 分块和以关闭连接结束的响应，同时出现 Content-Length 和 Transfer-Encoding 时拒绝报文。

## 范围与限制

- 客户端支持 HTTP、HTTPS 和 UTF-8 文本，本地服务器仅提供明文 HTTP。每个本地连接处理一次请求。URL 解析器接受域名和 IPv4 地址。暂不提供二进制正文、协议升级和手动代理配置。
- 正文上限为 1 MiB。明文报文解析器限制起始行和头部合计最多 32 KiB，单行最多 8191 字节，完整输入最多 2 MiB。异步响应在传递前重建正文长度，移除分块传输头。
- 明文连接的单次读写超时为 5 秒，收发循环在两次调用间检查 15 秒的期限。DNS 和连接等待由系统决定。任务超时或取消会停止交付结果，已发出的请求仍可能到达服务器。
