use std::path::PathBuf;

use toml_edit::{DocumentMut, Item, Table};

/// 读仓库里一个包的清单。
fn manifest(package: &str) -> DocumentMut {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../package")
        .join(package)
        .join("package.toml");
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .parse()
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// 清单里的一张表，`path` 是一层层的键；没有的是 `None`。
fn table<'a>(manifest: &'a DocumentMut, path: &[&str]) -> Option<&'a Table> {
    let mut table = manifest.as_table();
    for key in path {
        table = table.get(key)?.as_table()?;
    }
    Some(table)
}

/// 施工 VO-51（项目主人 12-02：「在语音助手的配置页配置声音更合理」）：语音助手的配置页引用朗读的默认音色、语速、每个人格的
/// 音色（核心 PK-11 的 `from`），两边改的是同一项。只写 `from`、`type`，类型和朗读清单里的一样；朗读在 `[depends]` 里；
/// 旧核心读不懂 `from`，最低版本写第一个带 PK-11 的核心。
#[test]
fn the_assistant_page_shows_the_voice_settings_of_say() {
    let assistant = manifest("voice-assistant");
    let say = manifest("say");
    let prefix = table(&say, &["package"])
        .and_then(|package| package.get("prefix")?.as_str())
        .unwrap_or("say");
    let depends: Vec<&str> = table(&assistant, &["depends"])
        .and_then(|depends| depends.get("packages")?.as_array())
        .map(|packages| packages.iter().filter_map(|one| one.as_str()).collect())
        .unwrap_or_default();
    assert!(depends.contains(&"say"), "{depends:?}");
    for name in ["voice", "speed", "personas"] {
        let reference = table(&assistant, &["settings", name])
            .unwrap_or_else(|| panic!("voice-assistant has no settings.{name}"));
        let keys: Vec<&str> = reference.iter().map(|(key, _)| key).collect();
        assert_eq!(
            keys,
            ["from", "type"],
            "settings.{name}: only from and type"
        );
        assert_eq!(
            reference.get("from").and_then(Item::as_str),
            Some(format!("{prefix}.{name}").as_str())
        );
        let declared = table(&say, &["settings", name])
            .and_then(|setting| setting.get("type")?.as_str())
            .unwrap_or_else(|| panic!("say has no settings.{name}"));
        assert_eq!(
            reference.get("type").and_then(Item::as_str),
            Some(declared),
            "settings.{name}"
        );
    }
}

/// 施工 VL-1（核心不再写死语音助手）（LV-55 起平台多了 `live`）：清单写明 `voice` 平台上的主人是 `voice:owner`（和程序替主人说话用的那个号是同一个），
/// 语音会话在本机会话列表里的组名三种语言都有；读得懂这两格的核心是 2026.12.1 起（再旧的拒这份清单）。
#[test]
fn the_manifest_names_the_owner_and_the_session_group() {
    let assistant = manifest("voice-assistant");
    let connection = table(&assistant, &["connection"]).expect("[connection]");
    // 施工 LV-55：平台另有 `live`（直播包交来的直播间会话），语音的还是头一个。
    let platforms: Vec<&str> = connection
        .get("platform")
        .and_then(Item::as_array)
        .map(|platforms| platforms.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    assert_eq!(platforms, ["voice", "live"]);
    assert_eq!(
        connection.get("owner").and_then(Item::as_str),
        Some(crate::service::OWNER)
    );
    let sessions = connection
        .get("sessions")
        .and_then(Item::as_inline_table)
        .expect("connection.sessions");
    for (language, name) in [
        ("en", "Voice assistant"),
        ("zh", "语音助手"),
        ("ja", "音声アシスタント"),
    ] {
        assert_eq!(sessions.get(language).and_then(|v| v.as_str()), Some(name));
    }
    assert_eq!(
        table(&assistant, &["package"]).and_then(|package| package.get("miyu")?.as_str()),
        Some("2026.12.1-rc.1"),
        "the first core that reads [connection] owner and sessions (VL-1)"
    );
}
