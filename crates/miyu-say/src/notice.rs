//! 余额用完时告诉人（施工 VL-1，核心 `docs/zh/reference/extensions.md` 的 `notice.post`）：合成回 `quota` 的，给人发一条系统通知
//! 「余额不足：<引擎>」（界面在前面写包名「朗读」，这一句不再重复，2026-12-12 主人照推荐定）。那一句写在包文件夹的 `human/<语言>.json` 的 `said` 里，核心照人的语言换字，同一句 10 分钟最多推
//! 一次（限流在核心）。另开线程发，不等核心回：发不成只记一行，合成照旧回 `quota`。

use miyu_ext::Core;
use serde_json::{Value, json};

use crate::settings;

/// 那一句的编号：`software/<包>/<名字>`，模板在 `package/say/human/<语言>.json` 的 `said.quota`。
pub const KEY: &str = "software/say/quota";

/// `notice.post` 的参数：`engine` 是给人看的引擎名字。
#[must_use]
pub fn params(engine: &str) -> Value {
    json!({"key": KEY, "fields": {"engine": engine}})
}

/// 发通知，马上回：`engine` 是配置里的引擎（内置的编号、社区引擎的包编号），通知里写它给人看的名字。
pub fn post(core: &Core, engine: &str) {
    let (core, engine) = (core.clone(), engine.to_string());
    std::thread::spawn(move || {
        let name = engine_name(&core, &engine);
        if let Err(error) = core.call("notice.post", params(&name)) {
            eprintln!("miyu-say: notice.post: {error}");
        }
    });
}

/// 给人看的引擎名字：内置的照 `data/engines.json`，社区引擎照 `package.info` 的包名字（问不到的写编号），都照核心给的语言。
fn engine_name(core: &Core, engine: &str) -> String {
    let language = core.language();
    if let Some(name) = settings::built_in_choices(&language)
        .iter()
        .find(|choice| choice["value"] == engine)
        .and_then(|choice| choice["name"].as_str())
    {
        return name.to_string();
    }
    core.call("package.info", json!({"package": engine, "source": false}))
        .ok()
        .and_then(|info| voice_common::plugs::name_in(&info))
        .unwrap_or_else(|| engine.to_string())
}

#[cfg(test)]
mod tests;
