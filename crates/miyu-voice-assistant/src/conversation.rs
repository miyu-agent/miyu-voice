//! 和她说话（设计 20 第九节「一个本机场所」「规程」第 3～5 步）：助手是 `voice` 平台的桥（清单 `[connection] platform`），
//! 场所 `voice:local` 里只有主人一个人（清单 `[connection] owner` 写的 `voice:owner` 是主人，核心照清单认，施工 VL-1；原来核心写死，VA-1）。会话一直续下去，
//! 终端、网页里看得到；`images=false`（说话看不到图）。
//!
//! 听到的一句照主人说话交过去（`session.send` 带 `as`）；她的回答照会话推来的增量一句句念（[`crate::reply`]）：一句句交
//! 总线上的 `tts.synthesize`，放这一句时下一句已经在合，合好的交 `tts.play`；念的时候半双工不收麦（第 7 步）。一轮完了、念完了，开 30 秒追问窗口（第 5 步）：窗口开着说话不用再叫她；
//! 她想、说的时候窗口一直开着，不计时。总线上没有 `tts`（没装、没配朗读）的只听不说，回答照样在各个头里看得到。
//!
//! 开口就打断（第 6 步，施工 VO-12）：她念的时候你一开口（「说话时可以打断 AI」开着，默认），排着没念的丢掉、停掉正在念的、
//! 打断这一轮，会话里补一块事实写明你听到哪一句为止、后面的没念出来（她下一轮知道你没听到后半截）。

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use miyu_ext::{Core, CoreError};
use serde_json::{Value, json};
use voice_common::blobs;
use voice_common::speaker::{PlayError, Speaker};

use crate::capture::Switches;
use crate::choice::Choice;
use crate::failure::{Failure, TurnFailure};
use crate::finish;
use crate::notify::{Identity, Notice, Notifier, Step};
use crate::reply::Reply;
use crate::window::Window;

/// 核心说这个会话没有了（`session_not_found`，核心 `docs/zh/reference/sessions.md`：删了的也这样回）：主人在终端、网页里把语音
/// 会话删了（施工 VO-54）。只认原因码，不认给人看的那一句。
#[must_use]
pub fn gone(error: &CoreError) -> bool {
    error.reason.as_deref() == Some("session_not_found")
}

/// 场所编号。
pub const VENUE: &str = "voice:local";
/// 主人在这个平台上的身份：带平台前缀。核心照清单 `[connection] owner` 认它是主人（施工 VL-1，原来核心写死，VA-1），两处要一样。
pub const OWNER: &str = "voice:owner";
/// 念完以后追问窗口开多久（第 5 步）。
pub const FOLLOW_UP: Duration = Duration::from_secs(30);

/// 打断时补的事实，`{heard}` 换成念完的最后一句（一句没念完的写 nothing）。记在 `docs/prompt-ledger.md`。
const INTERRUPTED_FACT: &str = "The person cut in while you were speaking. They heard your reply up to: {heard} The rest was not read aloud.";

/// 告诉她这一场是念出来的（第九节「告诉她这一轮是念出来的」）：客观写明，不指使；记在 `docs/prompt-ledger.md`。
const SPOKEN_FACT: &str = "This conversation is spoken: what you write is read aloud to the person, and they don't see the text.";

/// 一场谈话：会话编号、窗口、要念的句子。
pub struct Conversation {
    session: String,
    window: Arc<Mutex<Window>>,
    sentences: mpsc::Sender<Spoken>,
    sent: AtomicU64,
    /// 打断一次加一：排着的句子带着交出去时的数，对不上的不念。
    generation: Arc<AtomicU64>,
    /// 这一轮念完了的句子。
    played: Arc<Mutex<Vec<String>>>,
    /// 这一轮她说了的（一句句交出去念的连起来）：通知里跟着写。
    said: Mutex<String>,
    notifier: Arc<Notifier>,
    /// 这一轮的模型请求出没出错（施工 VL-1：出错结束的这一轮弹一条，原来什么都不说）。
    turn_failure: Mutex<TurnFailure>,
    /// 助手自己的音箱：她念的每一句从这放（回声消除要旁听，施工 VO-20）。
    speaker: Speaker,
}

/// 交给念的那个线程的。
enum Spoken {
    /// 一句，和交出去时的打断次数。
    Sentence(String, u64),
    /// 这一轮完了：念完剩下的就开窗口。
    TurnEnded,
}

impl Conversation {
    /// 找回或者造这个场所的会话（`choice` 是造的时候用的人格、预设，`fresh` 是不找回、另开一个），订阅它的事件；新造的记一条
    /// 「这一场是念出来的」。
    ///
    /// # Errors
    ///
    /// 核心拒了（没批 `act_for_external`、`events.read`，人格、预设不在了）。
    pub fn open(
        core: &Core,
        choice: &Choice,
        fresh: bool,
        switches: &Switches,
        notifier: &Arc<Notifier>,
        speaker: &Speaker,
    ) -> Result<Arc<Conversation>, String> {
        // 结束对话的工具只在这个场所里给（场所插件，核心只记在内存里：每次连上都报一次）。
        if let Err(error) = core.call(
            "venue.plugins",
            json!({"venue": VENUE, "on": [finish::PLUGIN]}),
        ) {
            eprintln!("miyu-voice-assistant: venue.plugins: {error}");
        }
        let opened = core
            .call("venue.session", choice.session_params(VENUE, OWNER, fresh))
            .map_err(|error| format!("venue.session: {error}"))?;
        let session = opened["session"].as_str().unwrap_or_default().to_string();
        if opened["created"] == true {
            core.call(
                "session.note",
                json!({"session": session, "facts": [{"kind": "voice", "text": SPOKEN_FACT}]}),
            )
            .map_err(|error| format!("session.note: {error}"))?;
        }
        let subscribed = core
            .call("subscribe", json!({"stream": "events", "session": session}))
            .map_err(|error| format!("subscribe: {error}"))?;
        // 照会话的人格念（朗读的配置里每个人格一种音色，设计 20 第六节）；没有人格的用默认音色。
        let persona = subscribed["persona"].as_str().map(str::to_string);
        // 通知署这个人格的名字、带它的头像（施工 VO-16）；换成没有人格的会话（VO-44）署回 Miyu。
        notifier.set_identity(
            persona
                .as_deref()
                .map_or_else(Identity::default, |persona| Identity::of(core, persona)),
        );
        let window = Arc::new(Mutex::new(Window::default()));
        let (sentences, queue) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let played = Arc::new(Mutex::new(Vec::new()));
        speak_in_turn(
            core.clone(),
            switches.clone(),
            Turn {
                window: Arc::clone(&window),
                generation: Arc::clone(&generation),
                played: Arc::clone(&played),
                persona,
                speaker: speaker.clone(),
            },
            queue,
            Arc::clone(notifier),
        );
        Ok(Arc::new(Conversation {
            session,
            window,
            sentences,
            sent: AtomicU64::new(0),
            generation,
            played,
            said: Mutex::new(String::new()),
            notifier: Arc::clone(notifier),
            turn_failure: Mutex::new(TurnFailure::default()),
            speaker: speaker.clone(),
        }))
    }

    /// 换了会话（人格、预设改了另开的）：不再收这一个的事件。
    pub fn unsubscribe(&self, core: &Core) {
        if let Err(error) = core.call(
            "unsubscribe",
            json!({"stream": "events", "session": self.session}),
        ) {
            eprintln!("miyu-voice-assistant: unsubscribe: {error}");
        }
    }

    /// 关了对话（`miyu listen off`）：追问窗口收掉；她还在想、在说的，打断这一轮（同开口就打断），完了也不再开窗口。
    pub fn close(&self, core: &Core) {
        if self
            .window
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .close()
        {
            self.barge_in(core);
        }
    }

    /// 她自己结束对话（`end_conversation`，施工 VO-51）：不打断，这一轮说的照样念完，完了不开追问窗口。不是这一场的会话
    /// （另开了会话以后，旧会话在别的头里接着聊）交回 `false`、什么都不做。
    pub fn finish(&self, session: &str) -> bool {
        if session != self.session {
            return false;
        }
        self.window
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .close();
        true
    }

    /// 窗口现在开着没有（收麦的线程照它决定要不要唤醒词）。
    #[must_use]
    pub fn window_open(&self) -> bool {
        self.window
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .open()
    }

    /// 听到的一句交给她（照主人说的）。她正忙的，核心照回合中途来的消息排（第 6 步后半）。
    ///
    /// # Errors
    ///
    /// 核心拒了：原样交回，会话没了（[`gone`]）的由助手另找一个（施工 VO-54）。
    pub fn say(&self, core: &Core, text: &str) -> Result<(), CoreError> {
        let n = self.sent.fetch_add(1, Ordering::Relaxed);
        let msg = format!("{}-{n}", std::process::id());
        core.call(
            "session.send",
            json!({"session": self.session, "text": text,
                   "as": {"external": OWNER}, "venue": {"msg": msg}}),
        )
        .map(drop)
    }

    /// 她说的一句：记进这一轮说了的、通知跟着写，交出去念。
    fn sentence(&self, text: String) -> Spoken {
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        said.push_str(&text);
        self.notifier.show(Notice::Reply {
            text: said.clone(),
            done: false,
        });
        Spoken::Sentence(text, self.generation.load(Ordering::SeqCst))
    }

    /// 开口就打断（第 6 步）：排着的不念、停掉正在念的、打断这一轮（排着队的话留着，你说的这句认出来接着交），补一块事实写明听到
    /// 哪一句为止。没在念的什么都不做（她还在想时说话，照回合中途来的消息排）。
    pub fn barge_in(&self, core: &Core) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.speaker.stop();
        // 她用朗读工具（`say`）自己放的那种也停。
        let _ = core.call("bus.call", json!({"name": "tts", "method": "stop"}));
        // 一轮已经完了的回 not_running：照样补事实。
        let _ = core.call(
            "session.interrupt",
            json!({"session": self.session, "queued": "keep"}),
        );
        let heard = self
            .played
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last()
            .map_or_else(
                || "nothing.".to_string(),
                |last| format!("\u{201c}{last}\u{201d}"),
            );
        let text = INTERRUPTED_FACT.replace("{heard}", &heard);
        if let Err(error) = core.call(
            "session.note",
            json!({"session": self.session, "facts": [{"kind": "voice", "text": text}]}),
        ) {
            eprintln!("miyu-voice-assistant: session.note: {error}");
        }
    }

    /// 会话推来的一条事件：她的回答一句句交出去念；一轮开始、结束照着开关窗口。
    pub fn event(&self, reply: &mut Reply, session: &str, event: &Value) {
        if session != self.session {
            return;
        }
        let body = &event["body"];
        let failed = self
            .turn_failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .seen(event["kind"].as_str().unwrap_or_default(), body);
        if let Some(notice) = failed {
            self.notifier.show(notice);
        }
        match event["kind"].as_str() {
            Some("turn.started") => self
                .window
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .turn_started(),
            Some("model.delta") => {
                let index = body["index"].as_u64().unwrap_or(0);
                if let Some(kind) = body["start"].as_str() {
                    reply.start(index, kind);
                } else if let Some(text) = body["text"].as_str()
                    && let Some(sentence) = reply.text(index, text)
                {
                    let _ = self.sentences.send(self.sentence(sentence));
                }
            }
            // 一次模型响应写完：块的编号下一次从头数。
            Some("message.assistant") => {
                if let Some(rest) = reply.finish() {
                    let _ = self.sentences.send(self.sentence(rest));
                }
            }
            Some("turn.ended") => {
                if let Some(rest) = reply.finish() {
                    let _ = self.sentences.send(self.sentence(rest));
                }
                let said =
                    std::mem::take(&mut *self.said.lock().unwrap_or_else(PoisonError::into_inner));
                if !said.is_empty() {
                    self.notifier.show(Notice::Reply {
                        text: said,
                        done: true,
                    });
                }
                let _ = self.sentences.send(Spoken::TurnEnded);
            }
            _ => {}
        }
    }
}

/// 念的那个线程共用的：窗口、打断次数、念完了的句子。
struct Turn {
    window: Arc<Mutex<Window>>,
    generation: Arc<AtomicU64>,
    played: Arc<Mutex<Vec<String>>>,
    /// 会话的人格：念的时候交给 `tts`，照它挑音色。
    persona: Option<String>,
    speaker: Speaker,
}

/// 合好、排着放的。
enum Ready {
    /// 一句：合好的音频（blob）、原文、交出去时的打断次数。
    Sentence(String, String, u64),
    /// 这一轮完了。
    TurnEnded,
}

/// 念的那两个线程（施工 VO-15）：合成的一个照先后交总线上的 `tts.synthesize`，合好的排给放的一个从助手自己的音箱放；放这一句
/// 的时候下一句已经在合，句子之间不再等合成（原来一句放完才去合下一句，云端合成一两秒，句与句之间断一下）。
///
/// 还有没念完的句子（在合的、排着的、在放的）就算她在说话：麦照收、过回声消除，好听得见打断（关了「说话时可以打断 AI」的不收）；一轮完了、念完了开
/// 追问窗口。合不了、放不了（没装、没配朗读，没有音箱）的这一轮只听不说，说一次就不再试，下一轮重新试。
fn speak_in_turn(
    core: Core,
    switches: Switches,
    turn: Turn,
    queue: mpsc::Receiver<Spoken>,
    notifier: Arc<Notifier>,
) {
    let (ready, to_play) = mpsc::channel::<Ready>();
    let speaking = Arc::new(Speaking {
        notifier,
        switches,
        unsaid: AtomicUsize::new(0),
        mute: AtomicBool::new(false),
    });
    let synthesizing = (core.clone(), Arc::clone(&speaking));
    let (generation, persona) = (Arc::clone(&turn.generation), turn.persona.clone());
    std::thread::spawn(move || {
        synthesize_ahead(
            &synthesizing.0,
            &synthesizing.1,
            &generation,
            persona.as_deref(),
            queue,
            &ready,
        );
    });
    std::thread::spawn(move || play_in_order(&core, &speaking, &turn, to_play));
}

/// 两个线程共用的：还有几句没念完（在合的、排着的、在放的，有就算她在说话），这一轮还念不念。
struct Speaking {
    notifier: Arc<Notifier>,
    switches: Switches,
    unsaid: AtomicUsize,
    mute: AtomicBool,
}

impl Speaking {
    /// 要念一句了：算她在说话。
    fn begin(&self) {
        self.unsaid.fetch_add(1, Ordering::SeqCst);
        self.switches.speaking.store(true, Ordering::SeqCst);
    }

    /// 念不成（合不了、放不了）：这一轮只听不说，通知里说一次为什么。
    fn fail(&self, failure: Failure) {
        eprintln!("miyu-voice-assistant: tts: {}", failure.why);
        if !self.mute.swap(true, Ordering::SeqCst) {
            self.notifier.show(failure.notice(Step::Speech));
        }
    }

    /// 一句念完、丢掉、念不成：最后一句的话她不说了。
    fn end(&self) {
        if self.unsaid.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.switches.speaking.store(false, Ordering::SeqCst);
        }
    }
}

/// 合成的线程：一句句交 `tts.synthesize`（wav），合好的交给放的线程；打断过的（打断次数对不上）、这一轮不念了的跳过。
fn synthesize_ahead(
    core: &Core,
    speaking: &Speaking,
    generation: &AtomicU64,
    persona: Option<&str>,
    queue: mpsc::Receiver<Spoken>,
    ready: &mpsc::Sender<Ready>,
) {
    for spoken in queue {
        match spoken {
            Spoken::Sentence(sentence, mine) => {
                if speaking.mute.load(Ordering::SeqCst) || mine != generation.load(Ordering::SeqCst)
                {
                    continue;
                }
                speaking.begin();
                let synthesized = core.call(
                    "bus.call",
                    json!({"name": "tts", "method": "synthesize",
                           "params": {"text": sentence, "persona": persona, "format": "wav"}}),
                );
                match synthesized {
                    Ok(answer) if answer["audio"].is_string() => {
                        let audio = answer["audio"].as_str().unwrap_or_default().to_string();
                        let _ = ready.send(Ready::Sentence(audio, sentence, mine));
                    }
                    other => {
                        let failure = other.map_or_else(
                            |error| Failure::of(&error),
                            |answer| Failure::from(answer.to_string()),
                        );
                        speaking.fail(failure);
                        speaking.end();
                    }
                }
            }
            Spoken::TurnEnded => {
                speaking.mute.store(false, Ordering::SeqCst);
                let _ = ready.send(Ready::TurnEnded);
            }
        }
    }
}

/// 放的线程：照先后从助手自己的音箱放（施工 VO-20：原来交 `tts.play`，回声消除旁听不到别的进程放的）；放完的记下（打断时写明听到哪一句）；一轮完了开追问窗口。
fn play_in_order(core: &Core, speaking: &Speaking, turn: &Turn, to_play: mpsc::Receiver<Ready>) {
    for next in to_play {
        match next {
            Ready::Sentence(audio, sentence, mine) => {
                if !speaking.mute.load(Ordering::SeqCst)
                    && mine == turn.generation.load(Ordering::SeqCst)
                {
                    if std::env::var_os("MIYU_VOICE_MEASURE").is_some() {
                        eprintln!("miyu-voice-assistant: measure: speaking \"{sentence}\"");
                    }
                    match play(core, &turn.speaker, &audio) {
                        Ok(true) => turn
                            .played
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .push(sentence),
                        Ok(false) => {}
                        Err(why) => speaking.fail(Failure::from(why)),
                    }
                }
                speaking.end();
            }
            Ready::TurnEnded => {
                turn.played
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clear();
                turn.window
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .turn_ended(FOLLOW_UP);
            }
        }
    }
}

/// 放合好的一句（`audio` 是 blob 编号）：从助手自己的音箱放，放完交回 `true`，被打断停了的交回 `false`。
fn play(core: &Core, speaker: &Speaker, audio: &str) -> Result<bool, String> {
    let bytes = blobs::get(core, audio)?;
    speaker.play(bytes).map_err(|error| match error {
        PlayError::BadAudio(why) | PlayError::NoSpeaker(why) => why,
    })
}
