//! 照剧本推演场控（施工 LV-3）：读一份一行一条 JSON 的剧本（时间和事件），推演 `voice_floor::Floor`，把动作和「记一笔」
//! 按时间写出来。到了 `deadline()` 就交「到点了」。以后调数值时用。
//!
//! ```text
//! script <剧本.jsonl> [--seed <n>] [--text] [--until <毫秒>]
//!        [--player]                         播放自动扮演：「播这一句」立刻开始播，过了时长报播完，「停下」报被停下
//!        [--auto <first>,<length>,<count>]  后端也自动扮演：一轮开始后 first 毫秒出第一句，每句 length 毫秒长，
//!                                           隔 300 毫秒出下一句，一轮 count 句（带 --auto 时播放也自动扮演）
//! ```
//!
//! 剧本一行一条：`{"at": 毫秒, "event": 名字, ...}`；空行和 `//` 开头的行跳过。`at` 是事件到场控的时刻。事件的名字和字段：
//! `onset`、`pause`、`resume`、`quiet`（`real`：人声真实的时刻，施工 LV-6；不写就等于 `at`）、`judged`（`line`、`to`: ai / unsure / other / post、`end`，可以写 `speaker`）、
//! `written`（`id`、`kind`: plain / named / paid、`words`，可以写 `from`、`text`；施工 LV-36 起只建单位，要再写 `ready` 才能开轮）、
//! `follow`（`id`、`kind`（多一种 `owner`，施工 LV-43）、`words`，施工 LV-36）、`ready`、`withdraw`（`id`，施工 LV-36）、`mode`（`mode`: active / cautious）、
//! `round_started`、`tool_started`、`tool_returned`、`round_ended`（`round`）、`sentence`（`round`、`id`、`text`、
//! `duration`）、`play_started`、`play_ended`（`id`）、`play_stopped`（`id`、`played`）、`address`（`on`）、`hush`、`switch`（可以写
//! `plain_after`，施工 LV-17；`speak_max`，施工 LV-23）、`direct`（`round`，施工 LV-23）。
//!
//! 输出默认一行一条 JSON（`{"at", "in"}` 是交进去的事件，`{"at", "out"}` 是动作）；`--text` 写成给人看的时间线。

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::{Value, json};
use voice_floor::{Action, Event, Floor, FloorConfig, Judged, Kind, Mode, Sentence, To, Written};

struct Options {
    path: String,
    seed: u64,
    text: bool,
    until: Option<u64>,
    player: bool,
    auto: Option<(u64, u64, u64)>,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("script: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let options = parse(std::env::args().skip(1).collect())?;
    let source = std::fs::read_to_string(&options.path)
        .map_err(|error| format!("{}: {error}", options.path))?;
    let mut stage = Stage::new(&options);
    let mut last = 0;
    for (number, line) in source.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let value: Value =
            serde_json::from_str(line).map_err(|error| format!("line {}: {error}", number + 1))?;
        let at = value["at"]
            .as_u64()
            .ok_or(format!("line {}: no \"at\"", number + 1))?;
        let event = event(&value).map_err(|error| format!("line {}: {error}", number + 1))?;
        stage.schedule(at, event);
        last = last.max(at);
    }
    stage.until(options.until.unwrap_or(last + 60_000));
    for (at, item) in &stage.record {
        if options.text {
            println!("{}", text_line(*at, item));
        } else {
            let line = match item {
                Item::In(event) => json!({"at": at, "in": format!("{event:?}")}),
                Item::Out(action) => json!({"at": at, "out": format!("{action:?}")}),
            };
            println!("{line}");
        }
    }
    Ok(())
}

fn parse(args: Vec<String>) -> Result<Options, String> {
    let mut options = Options {
        path: String::new(),
        seed: 1,
        text: false,
        until: None,
        player: false,
        auto: None,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--seed" => options.seed = number(&value()?)?,
            "--until" => options.until = Some(number(&value()?)?),
            "--text" => options.text = true,
            "--player" => options.player = true,
            "--auto" => {
                let value = value()?;
                let parts: Vec<u64> = value.split(',').map(number).collect::<Result<_, _>>()?;
                let [first, length, count] = parts[..] else {
                    return Err("--auto takes <first>,<length>,<count>".to_string());
                };
                options.auto = Some((first, length, count));
                options.player = true;
            }
            _ if options.path.is_empty() && !arg.starts_with("--") => options.path = arg,
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    if options.path.is_empty() {
        return Err("usage: script <script.jsonl> [--seed n] [--text] [--until ms] [--player] [--auto first,length,count]".to_string());
    }
    Ok(options)
}

fn number(text: &str) -> Result<u64, String> {
    text.trim()
        .parse()
        .map_err(|_| format!("not a number: {text}"))
}

fn field<'a>(value: &'a Value, name: &str) -> Result<&'a Value, String> {
    value.get(name).ok_or(format!("no \"{name}\""))
}

fn uint(value: &Value, name: &str) -> Result<u64, String> {
    field(value, name)?
        .as_u64()
        .ok_or(format!("\"{name}\" is not a number"))
}

/// 听的事件带的人声真实的时刻：`real`，不写就等于到的时刻 `at`。
fn real(value: &Value) -> Result<u64, String> {
    match value.get("real") {
        Some(_) => uint(value, "real"),
        None => uint(value, "at"),
    }
}

fn string(value: &Value, name: &str, default: &str) -> String {
    value
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or(default)
        .to_string()
}

/// 剧本里的一行变成一个事件。
fn event(value: &Value) -> Result<Event, String> {
    let name = field(value, "event")?
        .as_str()
        .ok_or("\"event\" is not a string")?;
    Ok(match name {
        "onset" => Event::Onset { at: real(value)? },
        "pause" => Event::Pause { at: real(value)? },
        "resume" => Event::Resume { at: real(value)? },
        "quiet" => Event::Quiet { at: real(value)? },
        "judged" => Event::Judged(Judged {
            speaker: string(value, "speaker", "甲"),
            to: match string(value, "to", "unsure").as_str() {
                "ai" => To::Ai,
                "other" => To::Other,
                "post" => To::Post {
                    id: string(value, "post", "?"),
                    from: string(value, "from", "?"),
                },
                _ => To::Unsure,
            },
            line: string(value, "line", "?"),
            end: uint(value, "end")?,
        }),
        "written" => Event::Written(Written {
            id: string(value, "id", "?"),
            from: string(value, "from", "观众"),
            text: string(value, "text", ""),
            kind: kind(value),
        }),
        "follow" => Event::Follow {
            id: string(value, "id", "?"),
            kind: kind(value),
        },
        "ready" => Event::Ready {
            id: string(value, "id", "?"),
        },
        "withdraw" => Event::Withdraw {
            id: string(value, "id", "?"),
        },
        "mode" => Event::Mode(if string(value, "mode", "active") == "cautious" {
            Mode::Cautious
        } else {
            Mode::Active
        }),
        "round_started" => Event::RoundStarted {
            round: uint(value, "round")?,
        },
        "tool_started" => Event::ToolStarted {
            round: uint(value, "round")?,
        },
        "tool_returned" => Event::ToolReturned {
            round: uint(value, "round")?,
        },
        "round_ended" => Event::RoundEnded {
            round: uint(value, "round")?,
        },
        "sentence" => Event::Sentence(Sentence {
            round: uint(value, "round")?,
            id: uint(value, "id")?,
            text: string(value, "text", ""),
            duration: uint(value, "duration")?,
        }),
        "play_started" => Event::PlayStarted {
            id: uint(value, "id")?,
        },
        "play_ended" => Event::PlayEnded {
            id: uint(value, "id")?,
        },
        "play_stopped" => Event::PlayStopped {
            id: uint(value, "id")?,
            played: uint(value, "played")?,
        },
        "address" => Event::Address {
            on: value.get("on").and_then(Value::as_bool).unwrap_or(false),
        },
        "hush" => Event::Hush,
        "switch" => Event::Switch {
            plain_after: value.get("plain_after").and_then(Value::as_u64),
            speak_max: value.get("speak_max").and_then(Value::as_u64),
        },
        "direct" => Event::Direct {
            round: uint(value, "round")?,
        },
        other => return Err(format!("unknown event {other}")),
    })
}

/// `kind`: plain / named / paid（带 `words`）。
fn kind(value: &Value) -> Kind {
    match string(value, "kind", "plain").as_str() {
        "named" => Kind::Named,
        "owner" => Kind::Owner,
        "paid" => Kind::Paid {
            words: value
                .get("words")
                .and_then(Value::as_array)
                .map(|words| {
                    words
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        },
        _ => Kind::Plain,
    }
}

enum Item {
    In(Event),
    Out(Action),
}

/// 推演：排着的事件和到点了按时间先后交；播放、后端可以自动扮演。
struct Stage {
    floor: Floor,
    scheduled: BTreeMap<(u64, u64), Event>,
    seq: u64,
    durations: BTreeMap<u64, u64>,
    player: bool,
    auto: Option<(u64, u64, u64)>,
    next_sentence: u64,
    playing: Option<(u64, u64, (u64, u64))>,
    round_keys: BTreeMap<u64, Vec<(u64, u64)>>,
    record: Vec<(u64, Item)>,
}

impl Stage {
    fn new(options: &Options) -> Stage {
        Stage {
            floor: Floor::new(FloorConfig::default(), options.seed),
            scheduled: BTreeMap::new(),
            seq: 0,
            durations: BTreeMap::new(),
            player: options.player,
            auto: options.auto,
            next_sentence: 1,
            playing: None,
            round_keys: BTreeMap::new(),
            record: Vec::new(),
        }
    }

    fn schedule(&mut self, at: u64, event: Event) -> (u64, u64) {
        self.seq += 1;
        self.scheduled.insert((at, self.seq), event);
        (at, self.seq)
    }

    fn until(&mut self, until: u64) {
        loop {
            let next_event = self.scheduled.keys().next().map(|(at, _)| *at);
            let next_tick = self.floor.deadline();
            let (at, event) = match (next_event, next_tick) {
                (Some(event), tick) if event <= until && tick.is_none_or(|tick| event <= tick) => {
                    let Some(((at, _), event)) = self.scheduled.pop_first() else {
                        break;
                    };
                    (at, event)
                }
                (_, Some(tick)) if tick <= until => (tick, Event::Tick),
                _ => break,
            };
            self.handle(at, event);
        }
    }

    fn handle(&mut self, at: u64, event: Event) {
        if let Event::Sentence(sentence) = &event {
            self.durations.insert(sentence.id, sentence.duration);
        }
        if let Event::PlayEnded { id } | Event::PlayStopped { id, .. } = &event
            && self.playing.is_some_and(|(playing, _, _)| playing == *id)
        {
            self.playing = None;
        }
        if event != Event::Tick {
            self.record.push((at, Item::In(event.clone())));
        }
        for action in self.floor.handle(at, event) {
            self.react(at, &action);
            self.record.push((at, Item::Out(action)));
        }
    }

    fn react(&mut self, at: u64, action: &Action) {
        match action {
            Action::Play { id } if self.player => {
                let duration = self.durations.get(id).copied().unwrap_or(1_000);
                self.schedule(at, Event::PlayStarted { id: *id });
                let key = self.schedule(at + duration, Event::PlayEnded { id: *id });
                self.playing = Some((*id, at, key));
            }
            Action::Stop if self.player => {
                if let Some((id, started, key)) = self.playing.take() {
                    self.scheduled.remove(&key);
                    self.schedule(
                        at,
                        Event::PlayStopped {
                            id,
                            played: at - started,
                        },
                    );
                }
            }
            Action::Start(start) => {
                let Some((first, length, count)) = self.auto else {
                    return;
                };
                let round = start.round;
                let mut keys = vec![self.schedule(at, Event::RoundStarted { round })];
                for index in 0..count {
                    let id = self.next_sentence;
                    self.next_sentence += 1;
                    let sentence = Sentence {
                        round,
                        id,
                        text: format!("第{id}句"),
                        duration: length,
                    };
                    keys.push(self.schedule(at + first + index * 300, Event::Sentence(sentence)));
                }
                let end = at + first + count.saturating_sub(1) * 300 + 1;
                keys.push(self.schedule(end, Event::RoundEnded { round }));
                self.round_keys.insert(round, keys);
            }
            Action::Interrupt { round, .. } => {
                for key in self.round_keys.remove(round).unwrap_or_default() {
                    self.scheduled.remove(&key);
                }
            }
            _ => {}
        }
    }
}

/// 给人看的一行：时间（秒）、收还是做、内容。
fn text_line(at: u64, item: &Item) -> String {
    let mut line = String::new();
    let seconds = format!("{}.{:03}", at / 1_000, at % 1_000);
    match item {
        Item::In(event) => {
            let _ = write!(line, "{seconds:>9}  收  {event:?}");
        }
        Item::Out(Action::Log(note)) => {
            let _ = write!(
                line,
                "{seconds:>9}        记一笔 {:?} / {:?} / 等了 {} 毫秒",
                note.what, note.why, note.waited
            );
        }
        Item::Out(action) => {
            let _ = write!(line, "{seconds:>9}  做  {action:?}");
        }
    }
    line
}
