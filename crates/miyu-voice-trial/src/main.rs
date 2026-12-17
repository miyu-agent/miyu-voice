//! 试用包 `voice-trial`（施工 LV-5，不发布）：在语音助手换上新的对话引擎（`voice-engine`）以前试用它。把引擎接上真的核心
//! （群场所 `talk:local` 的会话，[`desk`]）、总线上的识别和合成（[`parts`]）、本机的音箱和麦克风（[`capture`]）。
//!
//! 核心照清单 `[process] args` 带 `serve` 拉起（[`service`]）；人敲 `miyu talk …` 时核心把后面的参数原样交过来：命令当本机
//! 的头连核心，调在跑的那个进程的方法。

mod capture;
mod desk;
mod engine;
mod enroll;
mod journal;
mod known;
mod mic;
mod models;
mod notify;
mod parts;
mod people;
mod service;
mod settings;
mod turns;
mod words;
mod writing;

use std::path::PathBuf;
use std::process::ExitCode;

use miyu_ext::Extension;
use serde_json::{Value, json};
use voice_common::client::Client;

const USAGE: &str = "usage: miyu talk [on|off]       turn \"talk to it\" on or off (no argument: toggle)
       miyu talk stop          make it stop speaking
       miyu talk enroll NAME [--note TEXT] [--owner] [--wav FILE]
                               enroll a voice, or record it again for someone already enrolled (no --wav: speak to the
                               microphone until 10 seconds of voice are collected)
       miyu talk status        the switch, the people enrolled, the session, the scene, the latest records";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let call = match words.as_slice() {
        ["serve"] => {
            serve();
            return ExitCode::SUCCESS;
        }
        [] => ("talk", json!({"to": "toggle"})),
        [to @ ("on" | "off")] => ("talk", json!({"to": to})),
        ["stop"] => ("stop", json!({})),
        ["status"] => ("status", json!({})),
        ["enroll", rest @ ..] => {
            let Some(params) = enroll_params(rest) else {
                eprintln!("{USAGE}");
                return ExitCode::FAILURE;
            };
            return match enroll(&params) {
                Ok(()) => ExitCode::SUCCESS,
                Err(why) => {
                    eprintln!("miyu talk: {why}");
                    ExitCode::FAILURE
                }
            };
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match ask(call.0, &call.1) {
        Ok(answer) => {
            print(call.0, &answer);
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("miyu talk: {why}");
            ExitCode::FAILURE
        }
    }
}

fn serve() {
    let dir = |key: &str| std::env::var_os(key).map(PathBuf::from);
    let Some(cache) = dir("MIYU_CACHE_DIR") else {
        eprintln!("miyu-voice-trial: MIYU_CACHE_DIR is not set");
        std::process::exit(miyu_ext::EXIT_CONFIG);
    };
    let service = service::Service::new(cache, dir("MIYU_STATE_DIR").as_deref());
    let mut ext = Extension::new("miyu-voice-trial", env!("CARGO_PKG_VERSION"));
    service.register(&mut ext);
    ext.ready(move |core| service.start(core));
    ext.run();
}

/// 连核心。
fn connect() -> Result<Client, String> {
    let home = std::env::var_os("MIYU_HOME")
        .map(PathBuf::from)
        .ok_or("MIYU_HOME is not set; run it as `miyu talk`.")?;
    Client::connect(&home, "miyu-talk")
}

/// 调在跑的试用包的 `method`。
fn call(core: &mut Client, method: &str, params: &Value) -> Result<Value, String> {
    core.call(
        "package.call",
        &json!({"package": "voice-trial", "method": method, "params": params}),
    )
}

/// 连核心，调一次 `method`。
fn ask(method: &str, params: &Value) -> Result<Value, String> {
    call(&mut connect()?, method, params)
}

/// `enroll` 后面的参数：名字（头一个不是选项的），`--note TEXT`、`--owner`、`--wav FILE`。认不得的、少了名字的交回 `None`。
fn enroll_params(words: &[&str]) -> Option<Value> {
    let mut params = json!({});
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        match *word {
            "--owner" => params["owner"] = true.into(),
            "--note" => params["note"] = (*rest.next()?).into(),
            "--wav" => {
                let wav = rest.next()?;
                let wav = std::path::absolute(wav).unwrap_or_else(|_| PathBuf::from(wav));
                params["wav"] = wav.to_string_lossy().into_owned().into();
            }
            name if !name.starts_with("--") && params.get("name").is_none() => {
                params["name"] = name.into();
            }
            _ => return None,
        }
    }
    params.get("name").is_some().then_some(params)
}

/// 登记（施工 LV-33：调页面用的同一套方法）：已经有这个名字的人就是给他重录；开始以后每秒印一行进度，直到录好或者失败。
fn enroll(params: &Value) -> Result<(), String> {
    let mut core = connect()?;
    let mut params = params.clone();
    let people = call(&mut core, "people.list", &json!({}))?;
    if let Some(id) = people["people"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|person| person["name"] == params["name"])
        .and_then(|person| person["id"].as_str())
    {
        params["id"] = id.into();
    }
    call(&mut core, "people.enroll.start", &params)?;
    let seconds = |ms: &Value| ms.as_f64().unwrap_or_default() / 1000.0;
    for _ in 0..=enroll::LIMIT_MS / 1000 + 10 {
        let status = call(&mut core, "people.enroll.status", &json!({}))?;
        match status["state"].as_str() {
            Some("done") => {
                let person = &status["person"];
                let owner = if person["owner"] == true {
                    " (owner)"
                } else {
                    ""
                };
                println!(
                    "enrolled {}{owner} ({} ms of voice)",
                    person["name"].as_str().unwrap_or_default(),
                    status["voiced_ms"]
                );
                return Ok(());
            }
            Some("failed") => {
                return Err(format!(
                    "enrollment failed: {}",
                    status["error"].as_str().unwrap_or_default()
                ));
            }
            Some("recording") => println!(
                "recording: {:.1} s of {:.1} s of voice, level {:.2}",
                seconds(&status["voiced_ms"]),
                seconds(&status["target_ms"]),
                status["level"].as_f64().unwrap_or_default()
            ),
            _ => return Err("the enrollment was cancelled".to_string()),
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    Err("the enrollment did not finish".to_string())
}

/// 给人看的回答。
fn print(method: &str, answer: &Value) {
    match method {
        "talk" => println!("{}", if answer["on"] == true { "on" } else { "off" }),
        "stop" => println!("stopped"),
        _ => {
            println!("talk: {}", if answer["on"] == true { "on" } else { "off" });
            println!("running: {}", answer["running"] == true);
            // 施工 LV-47 丁：麦克风那一行照人的语言写好了。
            if let Some(mic) = answer["mic"]["text"].as_str() {
                println!("{mic}");
            }
            let people = answer["people"].as_array().cloned().unwrap_or_default();
            println!("people: {}", people.len());
            for person in &people {
                let owner = if person["owner"] == true {
                    " (owner)"
                } else {
                    ""
                };
                let note = person["note"].as_str().unwrap_or_default();
                let note = if note.is_empty() {
                    String::new()
                } else {
                    format!(": {}", words::one_line(note))
                };
                println!(
                    "  {}{owner}{note}",
                    person["name"].as_str().unwrap_or_default()
                );
            }
            println!("session: {}", answer["session"].as_str().unwrap_or("-"));
            println!("scene: {}", answer["scene"].as_str().unwrap_or("-"));
            println!("recent:");
            for line in answer["recent"].as_array().into_iter().flatten() {
                println!("  {}", line.as_str().unwrap_or_default());
            }
        }
    }
}
