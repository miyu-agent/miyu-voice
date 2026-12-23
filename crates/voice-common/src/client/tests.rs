//! 握手报不报人的系统语言（施工 LV-65：`miyu listen status` 里给人看的字照这个语言写），对着一个只回握手的假核心（套接字，只在 Unix 上测）。
#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;

use serde_json::{Value, json};

use super::Client;

/// 照 `locale` 连一次，交回假核心收到的 `hello` 的参数。
fn hello(name: &str, locale: Option<&str>) -> Value {
    let home = std::env::temp_dir().join(format!("miyu-vc-{name}-{}", std::process::id()));
    std::fs::create_dir_all(home.join("run")).unwrap();
    let socket = home.join("s");
    let listener = UnixListener::bind(&socket).unwrap();
    std::fs::write(home.join("run/socket"), socket.to_str().unwrap()).unwrap();
    std::fs::write(home.join("run/token"), "t\n").unwrap();
    let core = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(stream.try_clone().unwrap())
            .read_line(&mut line)
            .unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        let answer = json!({"jsonrpc": "2.0", "id": request["id"], "result": {}});
        writeln!(stream, "{answer}").unwrap();
        request["params"].clone()
    });
    Client::connect(&home, "test", locale).unwrap();
    let _ = std::fs::remove_dir_all(&home);
    core.join().unwrap()
}

#[test]
fn the_handshake_names_the_locale_only_when_there_is_one() {
    assert_eq!(hello("zh", Some("zh_CN.UTF-8"))["locale"], "zh_CN.UTF-8");
    assert!(hello("none", None).get("locale").is_none());
}
