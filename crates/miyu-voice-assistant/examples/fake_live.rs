//! 只给端到端测试用的假直播包（施工 LV-9），不发布。清单在 `tools/e2e/fake-live/package.toml`：平台 `live`，
//! `owner = "live:owner"`，在总线上提供 `fake-stage` 的方法 `event`。
//!
//! 起来以后照一份脚本文件（JSON）做事。脚本的路径是命令行 `serve <脚本>` 的第二个参数，没写时读环境变量 `FAKE_LIVE_SCRIPT`：
//!
//! ```json
//! {"out": "/绝对路径/目录", "zero": 1797336249934, "venue": "live:test",
//!  "provide": {"fake-stage.event": {}}, "tools": [],
//!  "steps": [{"at": 0, "do": "open"}, {"at": 0, "do": "scene", "on": true, "owner": "live:owner"},
//!            {"at": 5000, "do": "post", "id": "live:u1001", "from": "样本观众", "text": "…", "kind": "paid", "words": ["样本观众"]},
//!            {"at": 30000, "do": "scene", "on": false}]}
//! ```
//!
//! - `at`：离 `zero`（Unix 毫秒；没写时是程序连上核心的那一刻）多少毫秒做这一步；照先后一步步做，早到了就等。`after`：至少
//!   先等这么多毫秒再做（从上一步做完算）。
//! - `open`：造群场所 `venue` 的会话（沙盒关掉，不显示图片），把 `venue.plugins` 报成空的。
//! - `scene`：调 `conversation.scene`（`notify` 是 `fake-stage`，写了 `banned`、`plain_after_ms`、`speak_max_ms` 的照样带上），没就绪的每 500 毫秒重试，最多 `retry` 秒（默认 60）；
//!   打开成功以后把回应里的 `plugins` 报进 `venue.plugins`。
//! - `post`：往会话里记一条旁听的文字（`as` 是 `id`，`venue.ambient` 是真），再调 `conversation.write`（施工 LV-43 起带 `msg`、
//!   `external`，回 `busy` 的照样记进 `calls.jsonl`）。写 `"ambient": false` 的记成不旁听的一句（核心当场开一轮：「别人开的
//!   轮」）；写 `"write": false` 的不调 `conversation.write`。
//! - `call`：调核心的任意方法（`method`、`params`，`save` 记下回应），`wait`：等别人调到自己的方法 `method`（`save` 记下参数），
//!   `method` 写成 `event:<种类>` 的等会话推来的那一种事件（`save` 记下推送的参数）。
//!   参数里写成 `$名字.路径` 的字符串换成记下的值（例如 `$open.session`、`$w.events.0`）。这两种给探针用（验收第 1 条）。
//! - `provide`：自己登记的方法和固定的回应；回应写成 `{"picture": "<字>"}` 的是给一张画面（施工 LV-79）：往参数里的
//!   `session` 记一条旁听的字（第几张接在后面；参数带 `owner` 的记成主人说的，不然是 `live:screen`），回
//!   `{"seq": <它的序号>}`。
//! - `tools`：登记的工具（`name`、`description`、`plugin`），调了就结束这一轮、什么都不回。
//!
//! 调用和回应写进 `out/calls.jsonl`，别人调到的方法（例如 `fake-stage.event`）原样写进 `out/received.jsonl`，会话推来的事件写进
//! `out/pushed.jsonl`。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use miyu_ext::{Core, Extension, Method, Reply, Tool};
use serde_json::{Map, Value, json};

/// 别人调到的方法：照先后记着，`wait` 一步拿走。
#[derive(Default)]
struct Inbox {
    calls: Mutex<Vec<(String, Value)>>,
    arrived: Condvar,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args
        .get(1)
        .cloned()
        .or_else(|| std::env::var("FAKE_LIVE_SCRIPT").ok());
    let Some(script) = path.and_then(|path| std::fs::read_to_string(path).ok()) else {
        eprintln!("fake-live: no script (serve <script> or FAKE_LIVE_SCRIPT)");
        std::process::exit(2);
    };
    let Ok(script) = serde_json::from_str::<Value>(&script) else {
        eprintln!("fake-live: the script is not JSON");
        std::process::exit(2);
    };
    let out = PathBuf::from(script["out"].as_str().unwrap_or("."));
    let inbox = Arc::new(Inbox::default());
    let mut ext = Extension::new("fake-live", "0.1.0");
    for (method, answer) in script["provide"].as_object().cloned().unwrap_or_default() {
        let (out, inbox, name) = (out.clone(), Arc::clone(&inbox), method.clone());
        let taken = std::sync::atomic::AtomicU64::new(0);
        ext.method_with(Method::new(&method), move |params, from, core| {
            append(
                &out,
                "received.jsonl",
                &json!({"at": now(), "method": name, "from": from, "params": params}),
            );
            inbox
                .calls
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((name.clone(), params.clone()));
            inbox.arrived.notify_all();
            if let Some(text) = answer["picture"].as_str() {
                let n = taken.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                return Ok(picture(core, &out, params, &format!("{text}{n}")));
            }
            Ok(answer.clone())
        });
    }
    for tool in script["tools"].as_array().cloned().unwrap_or_default() {
        let name = tool["name"].as_str().unwrap_or("tool").to_string();
        let plugin = tool["plugin"].as_str().unwrap_or_default().to_string();
        let spec = Tool::new(&name, tool["description"].as_str().unwrap_or_default())
            .schema(json!({"type": "object", "properties": {}}))
            .access("venue")
            .venues(&["group"])
            .plugin(&plugin);
        let out = out.clone();
        ext.tool(spec, move |_, call| {
            append(
                &out,
                "received.jsonl",
                &json!({"at": now(), "tool": name, "session": call.session()}),
            );
            Reply::blocks(Vec::new()).end_turn()
        });
    }
    let pushed = out.clone();
    let events = Arc::clone(&inbox);
    ext.on("event", move |params, _| {
        append(&pushed, "pushed.jsonl", params);
        // `wait` 也能等会话推来的某一种事件：`method` 写 `event:<种类>`（例如 `event:tool.result`，施工 LV-12）。
        let kind = format!(
            "event:{}",
            params["event"]["kind"].as_str().unwrap_or_default()
        );
        events
            .calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((kind, params.clone()));
        events.arrived.notify_all();
        Value::Null
    });
    ext.ready(move |core| run(core, &script, &out, &inbox));
    ext.run();
}

/// 记一张画面，交回它的序号；记不成是 `{}`。
fn picture(core: &Core, out: &Path, params: &Value, text: &str) -> Value {
    let who = if params["owner"] == true {
        "live:owner"
    } else {
        "live:screen"
    };
    let line = json!({"session": params["session"], "text": text, "as": {"external": who},
                      "venue": {"msg": format!("screen-{}", now()), "ambient": true, "name": "画面"}});
    match call(core, out, "session.send", &line) {
        Ok(sent) => json!({"seq": sent["events"][0]}),
        Err(()) => json!({}),
    }
}

/// 照脚本一步步做。
fn run(core: &Core, script: &Value, out: &Path, inbox: &Inbox) {
    let zero = script["zero"].as_u64().unwrap_or_else(now);
    let venue = script["venue"].as_str().unwrap_or("live:test").to_string();
    let mut vars: Map<String, Value> = Map::new();
    let mut sent = 0u64;
    for step in script["steps"].as_array().cloned().unwrap_or_default() {
        let at = zero.saturating_add(step["at"].as_u64().unwrap_or(0));
        let wait = at
            .saturating_sub(now())
            .max(step["after"].as_u64().unwrap_or(0));
        if wait > 0 {
            std::thread::sleep(Duration::from_millis(wait));
        }
        let save = step["save"].as_str().map(str::to_string);
        let got = match step["do"].as_str().unwrap_or_default() {
            "open" => open(core, out, &venue),
            "scene" => scene(core, out, &venue, &step, &vars),
            "post" => {
                sent += 1;
                post(core, out, &step, &vars, sent)
            }
            "call" => {
                let method = step["method"].as_str().unwrap_or_default();
                call(core, out, method, &resolve(&step["params"], &vars)).ok()
            }
            "wait" => Some(wait_for(inbox, step["method"].as_str().unwrap_or_default())),
            other => {
                append(
                    out,
                    "calls.jsonl",
                    &json!({"at": now(), "unknown_step": other}),
                );
                None
            }
        };
        if let (Some(name), Some(got)) = (save, got) {
            vars.insert(name, got);
        }
    }
    append(out, "calls.jsonl", &json!({"at": now(), "done": true}));
}

/// 造会话，`venue.plugins` 报成空的。交回 `venue.session` 的回应，并记成 `$open`。
fn open(core: &Core, out: &Path, venue: &str) -> Option<Value> {
    let _ = call(
        core,
        out,
        "venue.plugins",
        &json!({"venue": venue, "on": []}),
    );
    let params = json!({"venue": venue, "kind": "group", "images": false, "sandbox": false});
    call(core, out, "venue.session", &params).ok()
}

/// 打开或者关掉场景；没就绪的重试。
fn scene(
    core: &Core,
    out: &Path,
    venue: &str,
    step: &Value,
    vars: &Map<String, Value>,
) -> Option<Value> {
    let on = step["on"].as_bool().unwrap_or(true);
    let session = vars
        .get("open")
        .map_or(Value::Null, |open| open["session"].clone());
    let mut params = json!({"on": on});
    if on {
        params = json!({"on": true, "venue": venue, "session": session,
                        "owner": step["owner"].as_str().unwrap_or("live:owner"), "notify": "fake-stage"});
        // 念之前的禁词（施工 LV-14）、普通的文字要等多久（施工 LV-17）、一轮最多说多久（施工 LV-23）：步子里写了就照样带上。
        for field in ["banned", "plain_after_ms", "speak_max_ms", "look"] {
            if let Some(value) = step.get(field) {
                params[field] = value.clone();
            }
        }
    }
    let retry = step["retry"].as_u64().unwrap_or(60) * 1000;
    let began = now();
    let answer = loop {
        match call(
            core,
            out,
            "bus.call",
            &json!({"name": "conversation", "method": "scene", "params": params}),
        ) {
            Ok(answer) => break answer,
            Err(()) if now().saturating_sub(began) < retry => {
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(()) => return None,
        }
    };
    if on {
        let plugins = answer["plugins"].clone();
        let _ = call(
            core,
            out,
            "venue.plugins",
            &json!({"venue": venue, "on": plugins}),
        );
    }
    Some(answer)
}

/// 记一条旁听的文字，再告诉引擎的宿主。
fn post(
    core: &Core,
    out: &Path,
    step: &Value,
    vars: &Map<String, Value>,
    sent: u64,
) -> Option<Value> {
    let session = vars
        .get("open")
        .map_or(Value::Null, |open| open["session"].clone());
    let from = step["from"].clone();
    let text = step["text"].clone();
    let msg = format!("fake-live-{}-{sent}", now());
    let ambient = step["ambient"].as_bool().unwrap_or(true);
    let mut venue = json!({"msg": msg, "name": from});
    if ambient {
        venue["ambient"] = true.into();
    }
    let params =
        json!({"session": session, "text": text, "as": {"external": step["id"]}, "venue": venue});
    let seq = call(core, out, "session.send", &params).ok()?["events"][0].clone();
    if step["write"].as_bool() == Some(false) {
        return Some(seq);
    }
    let mut write = json!({"seq": seq, "from": from, "text": text, "kind": step["kind"].as_str().unwrap_or("plain"),
                           "msg": msg, "external": step["id"]});
    if let Some(words) = step.get("words") {
        write["words"] = words.clone();
    }
    call(
        core,
        out,
        "bus.call",
        &json!({"name": "conversation", "method": "write", "params": write}),
    )
    .ok()
}

/// 调一次核心，参数和回应（或者错误）写进 `calls.jsonl`。
fn call(core: &Core, out: &Path, method: &str, params: &Value) -> Result<Value, ()> {
    let answer = core.call_within(method, params.clone(), Duration::from_secs(40));
    let line = match &answer {
        Ok(result) => json!({"at": now(), "method": method, "params": params, "result": result}),
        Err(error) => json!({"at": now(), "method": method, "params": params,
                             "error": {"reason": error.reason, "message": error.message, "data": error.data}}),
    };
    append(out, "calls.jsonl", &line);
    answer.map_err(|_| ())
}

/// 等别人调到 `method`，交回它的参数（拿走那一条）。
fn wait_for(inbox: &Inbox, method: &str) -> Value {
    let mut calls = inbox.calls.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if let Some(at) = calls.iter().position(|(name, _)| name == method) {
            return calls.remove(at).1;
        }
        calls = inbox
            .arrived
            .wait(calls)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

/// 把 `$名字.路径` 的字符串换成记下的值。
fn resolve(value: &Value, vars: &Map<String, Value>) -> Value {
    match value {
        Value::String(text) if text.starts_with('$') => {
            let mut parts = text.trim_start_matches('$').split('.');
            let mut got = parts
                .next()
                .and_then(|name| vars.get(name))
                .cloned()
                .unwrap_or(Value::Null);
            for part in parts {
                got = match part.parse::<usize>() {
                    Ok(index) => got[index].clone(),
                    Err(_) => got[part].clone(),
                };
            }
            got
        }
        Value::Array(items) => Value::Array(items.iter().map(|item| resolve(item, vars)).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), resolve(item, vars)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// 往 `out` 下的文件追加一行 JSON。
fn append(out: &Path, file: &str, line: &Value) {
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out.join(file))
    {
        // 一次写完：几个方法会同时被调，分几次写的话两行会交错。
        let _ = file.write_all(format!("{line}\n").as_bytes());
    }
}
