//! The HTTP module uses the same loader as project sources. Exercise its
//! wire format with both Luna and independent TCP peers, on loopback only.
use rluna::diag::SourceFile;
use rluna::driver::{self, Input, Options};
use rluna::target::Target;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const SERVER: &str = r#"
| http
handle @r :: http.Request -> http.Response =
    if r.path == "/echo":
        ret http.Response {status = 201, body = r.query + "/" + r.body, headers = [http.header "X-Luna" (r.header "x-test")]}
    http.reply 404 "missing"
main =
    server = http.listen 0
    if server.error != "":
        echo server.error
        exit 1
    echo server.port
    loop step in [0..infinite]:
        if !http.serve_once server handle:
            over
    http.close server
"#;

const CLIENT: &str = r#"
| http
main =
    base = "http://localhost:" + at args 0
    a = http.get (base + "/none")
    echo a.status
    echo a.body
    b = http.send (http.Request {url = base + "/echo?a=1#ignore", method = "POST", body = "你好🌙", headers = [http.header "X-Test" "yes"]})
    echo b.status
    echo b.body
    echo b.header "x-luna"
    text_body = repeat "你" 6000
    c = http.post (base + "/echo") text_body
    echo (c.body == "/" + text_body)
    pending = http.get_async (base + "/none")
    echo (http.finish pending 5000).status
"#;

fn compile(name: &str, source: &str, target: Target) -> PathBuf {
    let file = SourceFile::new(format!("{name}.luna"), source);
    let opts = Options {
        target,
        ..Options::default()
    };
    let build =
        driver::compile(Input::Luna(&file), &opts).unwrap_or_else(|e| panic!("{}", e.message));
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("{name}-{}", target.name()))
        .with_extension(target.exe_extension());
    driver::write_executable(&path, &build.exe.unwrap()).unwrap();
    path
}

#[test]
fn local_module_wins() {
    let file = SourceFile::new("main.luna", "| http\nmain = echo http.local 4");
    for path in ["http.luna", "http/http.luna"] {
        let loader = |name: &str| (name == path).then(|| "local n = n".to_owned());
        driver::frontend_files(&file, &loader, &mut driver::Artifacts::default())
            .unwrap_or_else(|e| panic!("{}", e.message));
    }
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn exchange(port: u16, request: &[u8]) -> String {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(request).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

#[test]
fn loopback() {
    for target in Target::ALL {
        let server = compile("http-server", SERVER, target);
        let client = compile("http-client", CLIENT, target);
        if Target::host() != Some(target) {
            continue;
        }
        let mut server = Server(Command::new(server).stdout(Stdio::piped()).spawn().unwrap());
        let mut line = String::new();
        BufReader::new(server.0.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let port: u16 = line.trim().parse().expect("ephemeral server port");
        assert_ne!(port, 0);

        let invalid = exchange(
            port,
            b"GET / HTTP/1.1\r\nHost: local\r\nContent-Length: -1\r\n\r\n",
        );
        assert!(invalid.starts_with("HTTP/1.1 400 "), "{invalid}");
        // The UTF-8 bytes of a single character can occupy separate chunks.
        let chunks = exchange(port, b"POST /echo HTTP/1.1\r\nHost: local\r\nTransfer-Encoding: chunked\r\n\r\n1\r\n\xe4\r\n2\r\n\xbd\xa0\r\n0\r\n\r\n");
        assert!(chunks.starts_with("HTTP/1.1 201 Created\r\n"), "{chunks}");
        assert!(chunks.contains("Content-Length: 4\r\n"), "{chunks}");
        assert!(chunks.ends_with("\r\n\r\n/你"), "{chunks}");
        let head = exchange(port, b"HEAD /missing HTTP/1.1\r\nHost: local\r\n\r\n");
        assert!(head.contains("Content-Length: 7\r\n"), "{head}");
        assert!(head.ends_with("\r\n\r\n"), "{head}");

        let out = Command::new(client).arg(port.to_string()).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n"),
            "404\nmissing\n201\na=1/你好🌙\nyes\ntrue\n404\n"
        );
    }
}
