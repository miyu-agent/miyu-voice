use std::path::PathBuf;
use std::time::{Duration, Instant};

use miyu_ext::{Extension, FakeCore};
use serde_json::{Map, Value, json};

use super::{KEY, params};
use crate::service::Service;

/// 包文件夹（仓库里的 `package/say`）。
fn package_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../package/say")
}

/// 施工 VL-1：那一句三种语言都有，占位只有 `{engine}`（核心照英文那一份查 `fields`，一个不多一个不少）。
#[test]
fn every_language_has_the_quota_sentence() {
    let name = KEY.rsplit('/').next().unwrap_or_default();
    for language in ["en", "zh", "ja"] {
        let path = package_dir().join("human").join(format!("{language}.json"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let human: Value = serde_json::from_str(&text).unwrap();
        let said = human["said"][name]
            .as_str()
            .unwrap_or_else(|| panic!("{language}: said.{name}"));
        assert_eq!(said.matches('{').count(), 1, "{language}: {said}");
        assert!(said.contains("{engine}"), "{language}: {said}");
    }
    assert_eq!(
        params("MiniMax"),
        json!({"key": "software/say/quota", "fields": {"engine": "MiniMax"}})
    );
}

/// 施工 VL-1：发通知要装的时候批的能力 `notify`；读得懂它和 `notice.post` 的核心是 2026.12.1 起。
#[test]
fn the_manifest_declares_notify() {
    let path = package_dir().join("package.toml");
    let manifest: toml_edit::DocumentMut = std::fs::read_to_string(&path).unwrap().parse().unwrap();
    let capabilities: Vec<&str> = manifest["process"]["capabilities"]
        .as_array()
        .map(|list| list.iter().filter_map(|one| one.as_str()).collect())
        .unwrap_or_default();
    assert!(capabilities.contains(&"notify"), "{capabilities:?}");
    assert_eq!(manifest["package"]["miyu"].as_str(), Some("2026.12.1-rc.1"));
}

/// 施工 VL-1：社区引擎回 `quota`，`tts.synthesize` 照样回 `quota`（不包成 `engine_failed`），并且给人发一条通知，写引擎的名字。
#[test]
fn a_quota_refusal_reaches_the_caller_and_the_person() {
    let mut config = Map::new();
    config.insert("say.engine".to_string(), json!("deepseek-tools"));
    let service = Service::new(&config);
    let mut ext = Extension::new("t", "0");
    service.register(&mut ext);
    let core = FakeCore::start(ext, config);
    core.answer("bus.call", |_| {
        Err(json!({"code": -32000, "message": "方法执行失败。",
                   "data": {"reason": "method_failed", "code": "quota",
                            "message": "DeepSeek text to speech failed (402: the DeepSeek balance is too low): Insufficient Balance"}}))
    });
    core.answer("package.info", |_| Ok(json!({"name": "DeepSeek"})));
    core.answer("notice.post", |_| Ok(json!({"posted": true})));
    let answer = core.request(
        "method.call",
        json!({"method": "tts.synthesize", "params": {"text": "好的。"}}),
    );
    assert_eq!(answer["error"]["data"]["code"], "quota", "{answer}");
    let until = Instant::now() + Duration::from_secs(5);
    let posted = loop {
        let posted: Vec<Value> = core
            .received()
            .into_iter()
            .filter(|line| line["method"] == "notice.post")
            .map(|line| line["params"].clone())
            .collect();
        if !posted.is_empty() || Instant::now() > until {
            break posted;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        posted,
        [json!({"key": "software/say/quota", "fields": {"engine": "DeepSeek"}})]
    );
}
