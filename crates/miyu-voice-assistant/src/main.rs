//! 语音助手（设计 20 第九节）：常驻后台，叫名字就能说，命令 `miyu listen`。施工 LV-55 起换上新的对话引擎（[`host`]，原来在
//! 试用包里）：两种听法，叫唤醒词才听（默认）或者一直在听、自己决定什么时候说；认识的人、总线上的 `conversation`（直播包用）
//! 也在这里。
//!
//! 核心照清单 `[process] args` 带 `serve` 拉起（[`service`]）；人敲 `miyu listen …` 时核心把后面的参数原样交过来：命令当本机的
//! 头连核心，调在跑的助手的方法。

mod capture;
mod choice;
mod cues;
mod ears;
mod echo;
mod failure;
mod finish;
mod keywords;
mod listen;
mod manifest;
mod migrate;
mod models;
mod notify;
#[cfg(test)]
mod reply;
mod service;
mod window;

use std::path::PathBuf;
use std::process::ExitCode;

use miyu_ext::Extension;
use miyu_voice_assistant::host;
use miyu_voice_assistant::host::{enroll, words};
use serde_json::{Value, json};
use voice_common::client::Client;

const USAGE: &str = "usage: miyu listen [on|off]                               start or end a conversation (no argument: toggle; while it
                                                      listens all the time: make it stop if it is speaking)
       miyu listen stop                               make it stop speaking
       miyu listen status                             the people enrolled, the session, the scene, the latest records
       miyu listen enroll NAME [--note TEXT] [--owner] [--wav FILE]
                                                      enroll a voice (no --wav: speak to the microphone until 10 seconds
                                                      of voice are collected)
       miyu listen wake-test <wake word>              how the wake word model will hear it
       miyu listen wake-test --wav FILE <wake word>   run a 16 kHz mono wav through the listener";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let call = match words.as_slice() {
        ["serve"] => {
            serve();
            return ExitCode::SUCCESS;
        }
        ["wake-test", ..] => return wake_test(&args[1..]),
        [] => ("listen", json!({"to": "toggle"})),
        [to @ ("on" | "off")] => ("listen", json!({"to": to})),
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
                    eprintln!("miyu listen: {why}");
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
            eprintln!("miyu listen: {why}");
            ExitCode::FAILURE
        }
    }
}

fn serve() {
    let dir = |key: &str| std::env::var_os(key).map(PathBuf::from);
    let Some(cache) = dir("MIYU_CACHE_DIR") else {
        eprintln!("miyu-voice-assistant: MIYU_CACHE_DIR is not set");
        std::process::exit(miyu_ext::EXIT_CONFIG);
    };
    let service = service::Service::new(cache, dir("MIYU_STATE_DIR"));
    let mut ext = Extension::new("miyu-voice-assistant", env!("CARGO_PKG_VERSION"));
    service.register(&mut ext);
    let on_ready = std::sync::Arc::clone(&service);
    ext.ready(move |core| {
        on_ready.reload(core);
        on_ready.start(core);
    });
    let on_config = std::sync::Arc::clone(&service);
    ext.on_config(move |changed, core| on_config.configured(changed, core));
    ext.run();
}

/// 连核心。
fn connect() -> Result<Client, String> {
    let home = std::env::var_os("MIYU_HOME")
        .map(PathBuf::from)
        .ok_or("MIYU_HOME is not set; run it as `miyu listen`.")?;
    // 状态里有给人看的字（麦克风、对话模型）：照人的系统语言要。
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.trim().is_empty());
    Client::connect(&home, "miyu-listen", locale.as_deref())
}

/// 调在跑的助手的 `method`。
fn call(core: &mut Client, method: &str, params: &Value) -> Result<Value, String> {
    core.call(
        "package.call",
        &json!({"package": "voice-assistant", "method": method, "params": params}),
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
        // 一直在听、场景里切一下是让它停了（施工 LV-69）：那一句照人的语言写好了。
        "listen" if answer["stopped"] == true => {
            println!("{}", answer["text"].as_str().unwrap_or("stopped"));
        }
        "listen" => println!(
            "{}",
            if answer["listening"] == true {
                "listening"
            } else {
                "not listening"
            }
        ),
        "stop" => println!("stopped"),
        _ => {
            println!("running: {}", answer["running"] == true);
            // 施工 LV-47 丁：麦克风那一行照人的语言写好了。
            if let Some(mic) = answer["mic"]["text"].as_str() {
                println!("{mic}");
            }
            // 选的对话模型不可用（施工 LV-65）：同上，照人的语言写好了。
            if let Some(model) = answer["model"]["text"].as_str() {
                println!("{model}");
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

/// `wake-test [--wav 文件] <词>`：模型没有就下，照模型的词表编，一行一种念法印出来；给了 wav 的，再整个过一遍听的那一套，
/// 印听到的（开发、调灵敏度用）。
fn wake_test(args: &[String]) -> ExitCode {
    let wav = args
        .iter()
        .position(|arg| arg == "--wav")
        .and_then(|at| args.get(at + 1));
    let mut words = Vec::new();
    let mut skip = false;
    for arg in args {
        if skip {
            skip = false;
        } else if arg == "--wav" {
            skip = true;
        } else {
            words.push(arg.as_str());
        }
    }
    let word = words.join(" ");
    let Some(cache) = std::env::var_os("MIYU_CACHE_DIR").map(PathBuf::from) else {
        eprintln!("miyu listen: MIYU_CACHE_DIR is not set");
        return ExitCode::FAILURE;
    };
    let models = models::Models::in_cache(&cache);
    if let Err(why) = models.ensure() {
        eprintln!("miyu listen: {why}");
        return ExitCode::FAILURE;
    }
    let vocabulary = match std::fs::read_to_string(&models.kws()[3]) {
        Ok(text) => keywords::tokens(&text),
        Err(error) => {
            eprintln!("miyu listen: {error}");
            return ExitCode::FAILURE;
        }
    };
    let lines = match keywords::encode(&word, &vocabulary) {
        Ok(lines) => lines,
        Err(why) => {
            eprintln!("{}", why.0);
            return ExitCode::FAILURE;
        }
    };
    for line in &lines {
        println!("{line}");
    }
    let Some(wav) = wav else {
        return ExitCode::SUCCESS;
    };
    match run_listener(&models, &lines, wav) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("miyu listen: {why}");
            ExitCode::FAILURE
        }
    }
}

/// 一个 wav 一帧帧喂给听的那一套，印听到的。
fn run_listener(models: &models::Models, lines: &[String], wav: &str) -> Result<(), String> {
    let bytes = std::fs::read(wav).map_err(|error| format!("{wav}: {error}"))?;
    let pcm = voice_common::audio::read_wav(&bytes).map_err(|why| why.0)?;
    if pcm.rate as usize != listen::RATE {
        return Err("give a 16 kHz wav".to_string());
    }
    let mut listener = listen::Listener::new(models, lines, listen::Sensitivity::default())?;
    let mut padded = pcm.samples;
    padded.extend(std::iter::repeat_n(0.0, listen::RATE * 2));
    for frame in padded.chunks(512) {
        for event in listener.feed(frame) {
            match event {
                listen::Event::Wake { keyword, rest } => {
                    println!(
                        "wake: {keyword} (then {} ms)",
                        rest.len() * 1000 / listen::RATE
                    );
                }
                listen::Event::Speech(audio) => {
                    println!("speech: {} ms", audio.len() * 1000 / listen::RATE);
                }
                listen::Event::Onset => println!("onset"),
            }
        }
    }
    Ok(())
}
