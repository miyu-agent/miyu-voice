//! 探针（施工 LV-36 第六节）：只给实测用，不发布、不提交。清单在 `tools/e2e/probe-lanes/package.toml`，能力和平台照试用包抄
//! （`audio.record`、`audio.play`、`packages.call`、`act_for_external`、`events.read`、`sessions.drive`、`tools`；平台 `talk`、`live`），
//! 所以它调得通的，试用包也调得通。
//!
//! 起来以后照一份步骤文件（JSON）一步步调核心，路径是命令行 `serve <文件>` 的第二个参数，没写时读环境变量 `PROBE_SCRIPT`：
//!
//! ```json
//! {"out": "/绝对路径/目录", "provide": {"conversation.scene": {"plugins": []}},
//!  "steps": [{"do": "wait", "method": "conversation.scene", "save": "scene"},
//!            {"do": "set", "name": "main", "value": "$scene.session"},
//!            {"do": "call", "method": "session.fork", "params": {"session": "$main", "seal_after": 1}, "save": "f1"},
//!            {"do": "wait", "method": "event:turn.ended", "match": {"session": "$f1.session"}, "timeout": 30000},
//!            {"do": "sleep", "ms": 500}, {"do": "note", "text": "…"}]}
//! ```
//!
//! - `call`：调核心的方法（`method`、`params`），`save` 记下回应（被拒的记下 `{"error": …}`）；`spawn: true` 的另起一个线程调，
//!   不等回应（回应照样写进记录，不记变量）。
//! - `wait`：等别人调到自己登记的方法 `method`，或者 `event:<种类>` 等会话推来的那一种事件；`match` 是「路径 → 值」，推送的参数里
//!   那几处都相等才算（例如 `{"session": "$f1.session"}`）；`timeout` 毫秒（默认 30000），等不到记一行 `timeout` 接着往下走。
//! - `set`：把 `value`（可以引用）记成 `name`；`sleep`：等 `ms` 毫秒；`note`：往记录里写一行说明。
//! - 参数里写成 `$名字.路径` 的字符串换成记下的值（`$f1.session`、`$sent.events.0`）。
//! - `label`：每一步可以写，原样写进记录。
//!
//! 每一步（方法、参数、回应或者错误的 `code`、`reason`、`message`、`data` 原样）写进 `out/probe.jsonl`；别人调到的方法写进
//! `out/received.jsonl`；会话推来的事件原样写进 `out/pushed.jsonl`。
//!
//! 只管照文件调、照实记，不判对错。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use miyu_ext::{Core, Extension, Method};
use serde_json::{Map, Value, json};

/// 别人调到的方法和推来的事件：照先后记着，`wait` 一步拿走。
#[derive(Default)]
struct Inbox {
    items: Mutex<Vec<(String, Value)>>,
    arrived: Condvar,
}

impl Inbox {
    fn push(&self, name: String, params: Value) {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((name, params));
        self.arrived.notify_all();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args
        .get(1)
        .cloned()
        .or_else(|| std::env::var("PROBE_SCRIPT").ok());
    let Some(script) = path.and_then(|path| std::fs::read_to_string(path).ok()) else {
        eprintln!("probe: no script (serve <script> or PROBE_SCRIPT)");
        std::process::exit(2);
    };
    let Ok(script) = serde_json::from_str::<Value>(&script) else {
        eprintln!("probe: the script is not JSON");
        std::process::exit(2);
    };
    let out = PathBuf::from(script["out"].as_str().unwrap_or("."));
    let inbox = Arc::new(Inbox::default());
    let mut ext = Extension::new("probe", "0.1.0");
    for (method, answer) in script["provide"].as_object().cloned().unwrap_or_default() {
        let (out, inbox, name) = (out.clone(), Arc::clone(&inbox), method.clone());
        ext.method_with(Method::new(&method), move |params, from, _| {
            append(
                &out,
                "received.jsonl",
                &json!({"at": now(), "method": name, "from": from, "params": params}),
            );
            inbox.push(name.clone(), params.clone());
            Ok(answer.clone())
        });
    }
    let pushed = out.clone();
    let events = Arc::clone(&inbox);
    ext.on("event", move |params, _| {
        append(
            &pushed,
            "pushed.jsonl",
            &json!({"at": now(), "params": params}),
        );
        let kind = format!(
            "event:{}",
            params["event"]["kind"].as_str().unwrap_or_default()
        );
        events.push(kind, params.clone());
        Value::Null
    });
    ext.ready(move |core| run(core, &script, &out, &inbox));
    ext.run();
}

/// 照步骤文件一步步做。
fn run(core: &Core, script: &Value, out: &Path, inbox: &Inbox) {
    let mut vars: Map<String, Value> = Map::new();
    append(out, "probe.jsonl", &json!({"at": now(), "start": true}));
    for (index, step) in script["steps"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .enumerate()
    {
        let label = step["label"].clone();
        let save = step["save"].as_str().map(str::to_string);
        let got = match step["do"].as_str().unwrap_or_default() {
            "call" => {
                let method = step["method"].as_str().unwrap_or_default().to_string();
                let params = resolve(&step["params"], &vars);
                if step["spawn"].as_bool() == Some(true) {
                    let (core, out) = (core.clone(), out.to_path_buf());
                    std::thread::spawn(move || {
                        call(&core, &out, index, &label, &method, &params, true);
                    });
                    None
                } else {
                    Some(call(core, out, index, &label, &method, &params, false))
                }
            }
            "wait" => {
                let method = step["method"].as_str().unwrap_or_default();
                let wanted = resolve(&step["match"], &vars);
                let timeout = step["timeout"].as_u64().unwrap_or(30_000);
                let got = wait_for(inbox, method, &wanted, Duration::from_millis(timeout));
                let line = match &got {
                    Some(params) => {
                        json!({"at": now(), "i": index, "label": label, "wait": method, "match": wanted, "got": params})
                    }
                    None => {
                        json!({"at": now(), "i": index, "label": label, "wait": method, "match": wanted, "timeout": timeout})
                    }
                };
                append(out, "probe.jsonl", &line);
                got
            }
            "set" => Some(resolve(&step["value"], &vars)),
            "sleep" => {
                std::thread::sleep(Duration::from_millis(step["ms"].as_u64().unwrap_or(0)));
                None
            }
            "note" => {
                append(
                    out,
                    "probe.jsonl",
                    &json!({"at": now(), "i": index, "note": step["text"]}),
                );
                None
            }
            other => {
                append(
                    out,
                    "probe.jsonl",
                    &json!({"at": now(), "i": index, "unknown_step": other}),
                );
                None
            }
        };
        let name = save.or_else(|| {
            (step["do"] == "set")
                .then(|| step["name"].as_str().map(str::to_string))
                .flatten()
        });
        if let (Some(name), Some(got)) = (name, got) {
            vars.insert(name, got);
        }
    }
    // 留一会儿收尾的推送，再写「做完了」。
    std::thread::sleep(Duration::from_millis(
        script["linger"].as_u64().unwrap_or(1000),
    ));
    append(out, "probe.jsonl", &json!({"at": now(), "done": true}));
}

/// 调一次核心，方法、参数、回应或者错误（`code`、`reason`、`message`、`data` 原样）写进 `probe.jsonl`。被拒的交回
/// `{"error": …}`，照样能记成变量。
fn call(
    core: &Core,
    out: &Path,
    index: usize,
    label: &Value,
    method: &str,
    params: &Value,
    spawned: bool,
) -> Value {
    let began = now();
    let answer = core.call_within(method, params.clone(), Duration::from_secs(40));
    let (line, value) = match answer {
        Ok(result) => (
            json!({"at": now(), "sent_at": began, "i": index, "label": label, "spawned": spawned,
                   "method": method, "params": params, "result": result}),
            result,
        ),
        Err(error) => {
            let error = json!({"code": error.code, "reason": error.reason, "message": error.message, "data": error.data});
            (
                json!({"at": now(), "sent_at": began, "i": index, "label": label, "spawned": spawned,
                       "method": method, "params": params, "error": error}),
                json!({"error": error}),
            )
        }
    };
    append(out, "probe.jsonl", &line);
    value
}

/// 等 `name`（`match` 里的几处都相等的），交回它的参数（拿走那一条）；到时候没等到的交回 `None`。
fn wait_for(inbox: &Inbox, name: &str, wanted: &Value, timeout: Duration) -> Option<Value> {
    let deadline = Instant::now() + timeout;
    let mut items = inbox.items.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if let Some(at) = items
            .iter()
            .position(|(got, params)| got == name && matches(params, wanted))
        {
            return Some(items.remove(at).1);
        }
        let left = deadline.checked_duration_since(Instant::now())?;
        items = inbox
            .arrived
            .wait_timeout(items, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

/// `wanted` 是「点隔开的路径 → 值」，`params` 里那几处都相等。
fn matches(params: &Value, wanted: &Value) -> bool {
    let Some(wanted) = wanted.as_object() else {
        return true;
    };
    wanted.iter().all(|(path, value)| {
        let mut got = params;
        for part in path.split('.') {
            got = match part.parse::<usize>() {
                Ok(index) => &got[index],
                Err(_) => &got[part],
            };
        }
        got == value
    })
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
        let _ = writeln!(file, "{line}");
    }
}
