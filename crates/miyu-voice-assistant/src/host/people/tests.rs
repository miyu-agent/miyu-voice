use serde_json::{Value, json};

use super::{Change, PEOPLE_MAX, People};

/// 每条测试自己的目录（进程号加名字），先清掉。
fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "miyu-voice-trial-people-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn saved(dir: &std::path::Path) -> Value {
    serde_json::from_slice(&std::fs::read(dir.join(super::FILE)).unwrap()).unwrap()
}

/// LV-33 以前的文件：只有名字和声纹。
fn write_old(dir: &std::path::Path) {
    let old = json!({"people": [{"name": "阿青", "voice": [0.5, -0.25]}, {"name": "小林", "voice": [1.0, 0.0]}]});
    std::fs::write(dir.join(super::FILE), old.to_string()).unwrap();
}

/// 施工 LV-33 甲：以前的文件读进来，没有的三样照空的描述、不是主人、时刻不知道；`owner_voice` 没写的头一个是主人，写回去；
/// 再读一遍不变，不再照旧的规则改。
#[test]
fn an_old_file_gets_the_first_person_as_owner_once() {
    let dir = dir("old-first");
    write_old(&dir);
    let mut people = People::load(Some(&dir));
    assert!(
        people
            .list()
            .iter()
            .all(|person| !person.owner && person.note.is_empty())
    );
    assert!(
        people
            .list()
            .iter()
            .all(|person| person.enrolled_at.is_none())
    );
    assert!(people.migrate("").unwrap());
    assert_eq!(people.owners(), ["阿青"]);
    let file = saved(&dir);
    assert_eq!(file["version"], 2);
    assert_eq!(file["people"][0]["owner"], true);
    assert_eq!(file["people"][1]["owner"], false);
    assert_eq!(file["people"][0]["enrolled_at"], Value::Null);
    let mut again = People::load(Some(&dir));
    assert_eq!(again, people);
    // 之后的 owner_voice 不再看。
    assert!(!again.migrate("小林").unwrap());
    assert_eq!(again.owners(), ["阿青"]);
    assert_eq!(saved(&dir), file);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `owner_voice` 写了名字的是那个人；写的名字没登记的谁都不是主人。
#[test]
fn an_old_file_follows_owner_voice() {
    let dir = dir("old-named");
    write_old(&dir);
    let mut people = People::load(Some(&dir));
    assert!(people.migrate(" 小林 ").unwrap());
    assert_eq!(people.owners(), ["小林"]);
    write_old(&dir);
    let mut people = People::load(Some(&dir));
    assert!(people.migrate("没登记的人").unwrap());
    assert!(people.owners().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn people_are_saved_with_ids_notes_owners_and_times() {
    let dir = dir("add");
    let mut people = People::load(Some(&dir));
    assert!(!people.migrate("").unwrap(), "空的不算以前的文件");
    let laowang = people
        .add(
            "老王".to_string(),
            "常来连麦的朋友 🎤".to_string(),
            false,
            vec![1.0, 0.0],
            1_000,
        )
        .unwrap();
    let xiaolin = people
        .add(
            "小林".to_string(),
            String::new(),
            true,
            vec![0.0, 1.0],
            1_000,
        )
        .unwrap();
    assert_ne!(laowang.id, xiaolin.id, "同一毫秒登记的编号也不一样");
    assert_eq!(laowang.enrolled_at, Some(1_000));
    let again = People::load(Some(&dir));
    assert_eq!(again.list(), people.list());
    assert_eq!(again.owners(), ["小林"]);
    assert_eq!(
        again.list()[0].shown(),
        json!({"id": laowang.id, "name": "老王", "note": "常来连麦的朋友 🎤", "owner": false, "enrolled_at": 1000})
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn names_are_checked_and_unique() {
    let mut people = People::load(None);
    let laowang = people
        .add("老王".to_string(), String::new(), false, vec![1.0], 1)
        .unwrap();
    assert_eq!(people.check_name("  小林 ", None).unwrap(), "小林");
    let long: String = "长".repeat(65);
    for bad in [
        "",
        "  ",
        "#2",
        "阿青?",
        "阿青？",
        "老\n王",
        long.as_str(),
        "老王",
    ] {
        assert_eq!(
            people.check_name(bad, None).unwrap_err().0,
            "bad_name",
            "{bad:?}"
        );
    }
    // 自己的名字不算重名。
    assert_eq!(
        people.check_name("老王", Some(&laowang.id)).unwrap(),
        "老王"
    );
    assert!(People::check_note(&"字".repeat(200)).is_ok());
    assert_eq!(
        People::check_note(&"字".repeat(201)).unwrap_err().0,
        "bad_params"
    );
}

#[test]
fn change_and_remove_go_by_id() {
    let mut people = People::load(None);
    let laowang = people
        .add("老王".to_string(), String::new(), false, vec![1.0], 1)
        .unwrap();
    let change = Change {
        name: Some("王哥".to_string()),
        voice: Some(vec![0.5]),
        ..Change::default()
    };
    let (changed, before) = people.change(&laowang.id, change, 9).unwrap();
    assert_eq!(before, "老王");
    assert_eq!(
        (
            changed.id.as_str(),
            changed.name.as_str(),
            changed.voice.as_slice(),
            changed.enrolled_at
        ),
        (laowang.id.as_str(), "王哥", [0.5].as_slice(), Some(9))
    );
    assert_eq!(
        people.change("p-none", Change::default(), 9).unwrap_err().0,
        "not_found"
    );
    assert_eq!(people.remove(&laowang.id).unwrap().name, "王哥");
    assert_eq!(people.remove(&laowang.id).unwrap_err().0, "not_found");
    assert!(people.list().is_empty());
}

#[test]
fn the_roster_is_bounded() {
    let mut people = People::load(None);
    for n in 0..PEOPLE_MAX {
        people
            .add(format!("p{n}"), String::new(), false, vec![1.0], 1)
            .unwrap();
    }
    assert_eq!(
        people
            .add("多一个".to_string(), String::new(), false, vec![1.0], 1)
            .unwrap_err()
            .0,
        "full"
    );
    assert_eq!(people.list().len(), PEOPLE_MAX);
}
