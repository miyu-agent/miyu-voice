//! 试用包 `voice-trial`（施工 LV-5，不发布）：在语音助手换上新的对话引擎（`voice-engine`）以前试用它。把引擎接上真的核心
//! （群场所 `talk:local` 的会话，[`desk`]）、总线上的识别和合成（[`parts`]）、本机的音箱和麦克风（[`capture`]）。
//!
//! 核心照清单 `[process] args` 带 `serve` 拉起（[`service`]）；人敲 `miyu talk …` 时核心把后面的参数原样交过来：命令当本机
//! 的头连核心，调在跑的那个进程的方法。

mod capture;
mod desk;
mod journal;
mod models;
mod notify;
mod parts;
mod people;
mod service;
mod settings;
mod turns;
mod words;

use std::path::PathBuf;
use std::process::ExitCode;

use miyu_ext::Extension;
use serde_json::{Value, json};

const USAGE: &str = "usage: miyu talk [on|off]                    turn \"talk to it\" on or off (no argument: toggle)
       miyu talk stop                       make it stop speaking
       miyu talk enroll NAME [--wav FILE]   enroll a voice (no --wav: record 10 s from the microphone)
       miyu talk status                     the switch, the enrolled voices, the session, the scene, the latest records";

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
        ["enroll", name] => ("enroll", json!({"name": name})),
        ["enroll", name, "--wav", wav] | ["enroll", "--wav", wav, name] => {
            let wav = std::path::absolute(wav).unwrap_or_else(|_| PathBuf::from(wav));
            (
                "enroll",
                json!({"name": name, "wav": wav.to_string_lossy()}),
            )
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

/// 连核心，调在跑的试用包的 `method`。
fn ask(method: &str, params: &Value) -> Result<Value, String> {
    let home = std::env::var_os("MIYU_HOME")
        .map(PathBuf::from)
        .ok_or("MIYU_HOME is not set; run it as `miyu talk`.")?;
    let mut core = voice_common::client::Client::connect(&home, "miyu-talk")?;
    core.call(
        "package.call",
        &json!({"package": "voice-trial", "method": method, "params": params}),
    )
}

/// 给人看的回答。
fn print(method: &str, answer: &Value) {
    match method {
        "talk" => println!("{}", if answer["on"] == true { "on" } else { "off" }),
        "stop" => println!("stopped"),
        "enroll" => println!(
            "enrolled {}{} ({} ms of voice)",
            answer["name"].as_str().unwrap_or_default(),
            if answer["owner"] == true {
                " (owner)"
            } else {
                ""
            },
            answer["ms"]
        ),
        _ => {
            println!("talk: {}", if answer["on"] == true { "on" } else { "off" });
            println!("running: {}", answer["running"] == true);
            let people: Vec<String> = answer["people"]
                .as_array()
                .map(|people| {
                    people
                        .iter()
                        .map(|person| {
                            let name = person["name"].as_str().unwrap_or_default();
                            if person["owner"] == true {
                                format!("{name} (owner)")
                            } else {
                                name.to_string()
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            println!("people: {}", people.join(", "));
            println!("session: {}", answer["session"].as_str().unwrap_or("-"));
            println!("scene: {}", answer["scene"].as_str().unwrap_or("-"));
            println!("recent:");
            for line in answer["recent"].as_array().into_iter().flatten() {
                println!("  {}", line.as_str().unwrap_or_default());
            }
        }
    }
}
