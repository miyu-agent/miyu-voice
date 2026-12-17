use serde_json::{Value, json};

use super::{FILE, Journal, RECENT_MAX};

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("miyu-voice-trial-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn lines_are_json_and_only_the_newest_two_files_stay() {
    let dir = scratch("journal");
    let journal = Journal::with_limit(Some(&dir), 300);
    for n in 0..40 {
        journal.note("test", json!({"n": n}));
    }
    let current = std::fs::read_to_string(dir.join(FILE)).unwrap();
    let older = std::fs::read_to_string(dir.join(format!("{FILE}.1"))).unwrap();
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, [FILE.to_string(), format!("{FILE}.1")]);
    assert!(current.len() <= 300 && older.len() <= 300, "{current}");
    let parsed: Vec<Value> = current
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    // 最新的一条在现在这个文件的末尾，`.1` 里是紧挨着它的前面几条。
    assert_eq!(parsed.last().unwrap()["n"], 39);
    assert_eq!(parsed.last().unwrap()["kind"], "test");
    let first_now = parsed[0]["n"].as_u64().unwrap();
    let last_before: Value = serde_json::from_str(older.lines().last().unwrap()).unwrap();
    assert_eq!(last_before["n"].as_u64().unwrap() + 1, first_now);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_recent_ones_are_bounded_and_kept_without_a_folder() {
    let journal = Journal::new(None);
    for n in 0..1000 {
        journal.note("test", json!(n));
    }
    let recent = journal.recent();
    assert_eq!(recent.len(), RECENT_MAX);
    assert!(recent.last().unwrap().contains("\"value\":999"));
}
