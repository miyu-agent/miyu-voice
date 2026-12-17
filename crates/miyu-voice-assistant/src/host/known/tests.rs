//! 施工 LV-33 乙：认识的人的方法，对着假的核心（开发包的 `FakeCore`）、假的引擎花名册、假的麦克风（直接往 [`Tap`] 里抄声音）、
//! 假的人声检测和声纹提取。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use miyu_ext::{Extension, FakeCore};
use serde_json::{Map, Value, json};
use voice_hear::{Embedder, RATE, Vad};

use super::{Ear, Known, Tools};
use crate::host::capture::Tap;
use crate::host::desk::Shared;
use crate::host::people::People;

/// 假的人声检测：一块里有幅度过 0.05 的采样就算有人声。
struct LoudVad(bool);

impl Vad for LoudVad {
    fn accept(&mut self, samples: &[f32]) {
        self.0 = samples.iter().any(|x| x.abs() > 0.05);
    }

    fn speaking(&self) -> bool {
        self.0
    }
}

/// 假的声纹提取：头一个采样和 1（声音的幅度不同，声纹就不同）。
struct FirstEmbedder;

impl Embedder for FirstEmbedder {
    fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        samples.first().map(|first| vec![*first, 1.0])
    }
}

/// 假的引擎花名册：一件件记下来。
#[derive(Default)]
struct FakeEar(Mutex<Vec<String>>);

impl Ear for FakeEar {
    fn enroll(&self, name: &str, voice: Vec<f32>) {
        self.0
            .lock()
            .unwrap()
            .push(format!("enroll {name} {}", voice[0]));
    }

    fn rename(&self, from: &str, to: &str) {
        self.0.lock().unwrap().push(format!("rename {from} {to}"));
    }

    fn forget(&self, name: &str) {
        self.0.lock().unwrap().push(format!("forget {name}"));
    }
}

struct Rig {
    core: FakeCore,
    known: Arc<Known>,
    ear: Arc<FakeEar>,
    tap: Tap,
    shared: Arc<Shared>,
}

fn tools() -> Tools {
    Box::new(|| {
        let vad: Box<dyn Vad + Send> = Box::new(LoudVad(false));
        let embedder: Box<dyn Embedder + Send> = Box::new(FirstEmbedder);
        Ok((vad, embedder))
    })
}

/// 起一套：`attached` 的已经接上引擎；多久没攒够算失败是 `limit`。
fn rig(attached: bool, limit: Duration) -> Rig {
    let tap: Tap = Arc::default();
    let shared = Arc::new(Shared::default());
    let known = Known::with_limit(
        People::load(None),
        Arc::clone(&tap),
        tools(),
        Arc::clone(&shared),
        limit,
    );
    let ear = Arc::new(FakeEar::default());
    if attached {
        known.attach(Arc::clone(&ear) as Arc<dyn Ear>);
    }
    let mut ext = Extension::new("t", "0");
    known.register(&mut ext);
    let core = FakeCore::start(ext, Map::new());
    Rig {
        core,
        known,
        ear,
        tap,
        shared,
    }
}

impl Rig {
    fn call(&self, method: &str, params: Value) -> Value {
        let mut request = json!({"method": method});
        request["params"] = params;
        self.core.request("method.call", request)
    }

    /// 假的麦克风说 `tenths` 个 0.1 秒、幅度是 `amplitude` 的声音（抄进 [`Tap`]，同收音的线程）；没在登记的抄不进去。
    fn speak(&self, tenths: usize, amplitude: f32) {
        let samples = tenths * RATE / 10;
        if let Some(copy) = self.tap.lock().unwrap().as_mut() {
            copy.extend(std::iter::repeat_n(amplitude, samples));
        }
    }

    /// 等到 `status` 合 `until`（最多 5 秒），交回那一次的 `status`。
    fn wait(&self, until: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let status = self.call("people.enroll.status", json!({}));
            if until(&status) || Instant::now() > end {
                return status;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn people(&self) -> Vec<Value> {
        self.call("people.list", json!({}))["people"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    fn heard(&self) -> Vec<String> {
        self.ear.0.lock().unwrap().clone()
    }
}

fn reason(answer: &Value) -> &str {
    answer["error"]["data"]["code"].as_str().unwrap_or_default()
}

/// 新加、进度、登记中再开始、存下；重录（编号不变、声纹换了、名字跟着改）；改名重名、改描述和主人；删掉。
#[test]
fn enroll_rerecord_update_and_remove() {
    let rig = rig(true, Duration::from_mins(1));
    assert_eq!(rig.call("people.list", json!({})), json!({"people": []}));
    let started = rig.call(
        "people.enroll.start",
        json!({"name": " 老王 ", "note": "常来连麦的朋友", "owner": false}),
    );
    assert_eq!(started, json!({"target_ms": 10_000}));
    assert_eq!(
        rig.call("people.enroll.status", json!({}))["state"],
        "recording"
    );
    let busy = rig.call("people.enroll.start", json!({"name": "小林"}));
    assert_eq!(reason(&busy), "busy", "{busy}");
    rig.speak(10, 0.3);
    let first = rig.wait(|status| status["voiced_ms"].as_u64() >= Some(900));
    rig.speak(5, 0.0);
    rig.speak(20, 0.3);
    let second = rig.wait(|status| status["voiced_ms"].as_u64() >= Some(2_900));
    assert!(
        second["voiced_ms"].as_u64() > first["voiced_ms"].as_u64(),
        "{first} {second}"
    );
    assert!(
        second["voiced_ms"].as_u64() < Some(3_100),
        "静音不算人声：{second}"
    );
    assert_eq!(second["state"], "recording");
    assert!(
        second["level"].as_f64().unwrap_or_default() > 0.5,
        "{second}"
    );
    assert!(rig.people().is_empty(), "攒够以前什么都不存");
    rig.speak(75, 0.3);
    let done = rig.wait(|status| status["state"] == "done");
    assert_eq!(done["state"], "done", "{done}");
    assert!(done["voiced_ms"].as_u64() >= Some(10_000));
    let person = done["person"].clone();
    assert_eq!(rig.people(), std::slice::from_ref(&person));
    assert_eq!(
        (&person["name"], &person["note"], &person["owner"]),
        (&json!("老王"), &json!("常来连麦的朋友"), &json!(false))
    );
    assert!(person["enrolled_at"].as_u64().is_some());
    assert_eq!(rig.heard(), ["enroll 老王 0.3"]);
    let id = person["id"].as_str().unwrap_or_default().to_string();
    // 重录：名字改成王哥，描述、主人没给的不动。
    rig.call("people.enroll.start", json!({"name": "王哥", "id": id}));
    rig.speak(110, 0.5);
    let redone = rig.wait(|status| status["state"] == "done");
    assert_eq!(redone["person"]["id"], json!(id));
    assert_eq!(redone["person"]["name"], "王哥");
    assert_eq!(redone["person"]["note"], "常来连麦的朋友");
    assert_eq!(rig.people().len(), 1);
    assert_eq!(rig.heard()[1..], ["rename 老王 王哥", "enroll 王哥 0.5"]);
    // 再加一个，改成重名的不行；改描述、设成主人。
    rig.call("people.enroll.start", json!({"name": "小林"}));
    rig.speak(105, 0.4);
    let xiaolin = rig.wait(|status| status["state"] == "done")["person"].clone();
    let same = rig.call(
        "people.update",
        json!({"id": xiaolin["id"], "name": "王哥"}),
    );
    assert_eq!(reason(&same), "bad_name", "{same}");
    let updated = rig.call(
        "people.update",
        json!({"id": xiaolin["id"], "note": "主播本人", "owner": true}),
    );
    assert_eq!(
        (&updated["name"], &updated["note"], &updated["owner"]),
        (&json!("小林"), &json!("主播本人"), &json!(true))
    );
    assert_eq!(*rig.shared.owners.lock().unwrap(), ["小林"]);
    assert_eq!(
        rig.shared.people.lock().unwrap().as_deref(),
        Some(
            "Some of the people here have their voices enrolled, with a note about each: 王哥: 常来连麦的朋友; 小林 (owner): 主播本人"
        )
    );
    assert_eq!(rig.call("people.remove", json!({"id": id})), json!({}));
    assert_eq!(rig.heard().last().map(String::as_str), Some("forget 王哥"));
    assert_eq!(rig.people(), [updated]);
    assert_eq!(
        reason(&rig.call("people.remove", json!({"id": id}))),
        "not_found"
    );
    assert_eq!(rig.known.people().len(), 1);
}

/// 取消以后什么都不存，再喂声音也不存；回到 `idle`。
#[test]
fn cancel_saves_nothing() {
    let rig = rig(true, Duration::from_mins(1));
    rig.call("people.enroll.start", json!({"name": "老王"}));
    rig.speak(90, 0.3);
    rig.wait(|status| status["voiced_ms"].as_u64() >= Some(8_900));
    assert_eq!(rig.call("people.enroll.cancel", json!({})), json!({}));
    rig.speak(50, 0.3);
    std::thread::sleep(Duration::from_millis(300));
    let status = rig.call("people.enroll.status", json!({}));
    assert_eq!(status["state"], "idle", "{status}");
    assert!(rig.people().is_empty());
    assert!(rig.heard().is_empty());
}

/// 到了时限还没攒够：`failed`、原因 `too_quiet`，什么都不存。施工单的 60 秒是默认值。
#[test]
fn not_enough_voice_in_time_fails() {
    assert_eq!(super::LIMIT_MS, 60_000);
    let rig = rig(true, Duration::from_millis(400));
    rig.call("people.enroll.start", json!({"name": "老王"}));
    rig.speak(30, 0.0);
    rig.speak(20, 0.3);
    let failed = rig.wait(|status| status["state"] == "failed");
    assert_eq!(
        (&failed["state"], &failed["error"]),
        (&json!("failed"), &json!("too_quiet")),
        "{failed}"
    );
    assert!(rig.people().is_empty());
    assert!(rig.heard().is_empty());
}

/// 名字不对（空的、引擎的写法、重名）回 `bad_name`；没有这个编号回 `not_found`；引擎没起来回 `not_ready`。
#[test]
fn bad_requests_are_refused() {
    let rig = rig(false, Duration::from_mins(1));
    for name in [
        json!(""),
        json!("  "),
        json!("#2"),
        json!("阿青?"),
        json!(3),
    ] {
        let refused = rig.call("people.enroll.start", json!({"name": name}));
        assert_eq!(reason(&refused), "bad_name", "{name}: {refused}");
    }
    let missing = rig.call(
        "people.enroll.start",
        json!({"name": "老王", "id": "p-none"}),
    );
    assert_eq!(reason(&missing), "not_found", "{missing}");
    let long = rig.call(
        "people.enroll.start",
        json!({"name": "老王", "note": "字".repeat(201)}),
    );
    assert_eq!(reason(&long), "bad_params", "{long}");
    let off = rig.call("people.enroll.start", json!({"name": "老王"}));
    assert_eq!(reason(&off), "not_ready", "{off}");
    assert_eq!(rig.call("people.enroll.status", json!({}))["state"], "idle");
    assert_eq!(
        reason(&rig.call("people.update", json!({"id": "p-none"}))),
        "not_found"
    );
}
