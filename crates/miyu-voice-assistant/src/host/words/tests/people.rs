//! 施工 LV-33 丁：认识的人那一句。引文从施工单里取，逐字对。

use super::super::{PEOPLE, one_line, people};
use crate::host::people::Person;

/// 施工单丁节里 `text` 代码块的引文。
fn quoted() -> String {
    let doc = include_str!("../../../../../../docs/construction/LV-33-认识的人.md");
    let section = doc.split_once("### 丁").map_or("", |(_, rest)| rest);
    let block = section.split_once("```text\n").map_or("", |(_, rest)| rest);
    block
        .split_once("\n```")
        .map_or("", |(text, _)| text)
        .to_string()
}

fn person(name: &str, note: &str, owner: bool) -> Person {
    Person {
        id: format!("id-{name}"),
        name: name.to_string(),
        note: note.to_string(),
        owner,
        enrolled_at: None,
        voice: vec![1.0],
    }
}

#[test]
fn the_sentence_is_the_quoted_one() {
    assert!(!quoted().is_empty());
    assert_eq!(PEOPLE, quoted());
}

/// 四种各一条：有描述的主人、有描述的普通人、没有描述的普通人（不列）、没有描述的主人（不带冒号）。
#[test]
fn each_kind_of_person_is_written_its_way() {
    let head = "Some of the people here have their voices enrolled, with a note about each: ";
    let said = |list: &[Person]| people(list).map(|text| text.replacen(head, "", 1));
    assert_eq!(
        said(&[person("小林", "主播本人", true)]).as_deref(),
        Some("小林 (owner): 主播本人")
    );
    assert_eq!(
        said(&[person("老王", "常来连麦的朋友", false)]).as_deref(),
        Some("老王: 常来连麦的朋友")
    );
    assert_eq!(said(&[person("阿青", "", false)]), None);
    assert_eq!(
        said(&[person("阿青", "", true)]).as_deref(),
        Some("阿青 (owner)")
    );
    let all = [
        person("老王", "常来连麦的朋友", false),
        person("阿青", "", false),
        person("小林", "主播本人 🎤", true),
        person("小满", " ", true),
    ];
    assert_eq!(
        people(&all).as_deref(),
        Some(
            "Some of the people here have their voices enrolled, with a note about each: 老王: 常来连麦的朋友; 小林 (owner): 主播本人 🎤; 小满 (owner)"
        )
    );
}

#[test]
fn notes_are_made_one_line_and_nobody_to_list_is_no_sentence() {
    let note = "常来连麦\n的朋友\r\n\t（周末）\u{7}";
    assert_eq!(one_line(note), "常来连麦 的朋友 （周末）");
    assert_eq!(
        people(&[person("老王", note, false)]).as_deref(),
        Some(
            "Some of the people here have their voices enrolled, with a note about each: 老王: 常来连麦 的朋友 （周末）"
        )
    );
    assert_eq!(people(&[]), None);
    assert_eq!(people(&[person("阿青", "\n", false)]), None);
}
