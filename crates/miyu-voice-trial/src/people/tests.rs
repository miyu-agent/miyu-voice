use super::{PEOPLE_MAX, People};

#[test]
fn people_are_saved_as_numbers_and_the_first_is_the_owner() {
    let dir = std::env::temp_dir().join(format!("miyu-voice-trial-people-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut people = People::load(Some(&dir));
    assert_eq!(people.owner(""), None);
    assert!(people.enroll("阿青", vec![0.5, -0.25]).unwrap());
    assert!(people.enroll("小林", vec![1.0, 0.0]).unwrap());
    assert!(people.enroll("阿青", vec![0.0, 1.0]).unwrap());
    let again = People::load(Some(&dir));
    let names: Vec<&str> = again.list().iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["阿青", "小林"]);
    assert_eq!(again.list()[0].1, [0.0, 1.0]);
    assert_eq!(again.owner("").as_deref(), Some("阿青"));
    assert_eq!(again.owner("小林").as_deref(), Some("小林"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_roster_is_bounded() {
    let mut people = People::load(None);
    for n in 0..100 {
        people.enroll(&format!("p{n}"), vec![1.0]).unwrap();
    }
    assert_eq!(people.list().len(), PEOPLE_MAX);
}
