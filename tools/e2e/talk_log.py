# 读 run-talk.sh 一场的记录（施工 LV-91）：talk.log 里的 Turn、Saying、Said、Judged、respond、interrupt，假直播包收到的字幕事件，假模型
# 收到的请求，会话日志，录下来的声音，中途做的事。给 talk_check.py 用。时刻都是 Unix 毫秒。
import datetime, glob, json, re

SAY = re.compile(r'Saying \{ round: (\d+), id: (\d+), text: (".*"), duration: (\d+) \}$')
SAID = re.compile(r"Said \{ round: (\d+), id: (\d+), finished: (true|false) \}")
HELD = re.compile(r"Held \{ round: (\d+), id: (\d+) \}")
TURN = re.compile(r"Turn \{ event: (.*), actions: \[(.*)\] \}$")
OPEN = re.compile(r"Open \{ round: (\d+), items: \[([\d, ]*)\]")
SETTLE = re.compile(r"Settle \{ id: (\d+), outcome: (\w+) \}")
# 人说的话在引擎里的编号从这里往上。
SPOKEN = 1 << 40


def rows(path):
    """一行一个 JSON 的文件；没有的、读不了的行跳过。"""
    out = []
    try:
        lines = open(path, encoding="utf-8", errors="replace").read().splitlines()
    except OSError:
        return out
    for line in lines:
        try:
            out.append(json.loads(line))
        except ValueError:
            pass
    return out


def text_of(message):
    content = message.get("content")
    if isinstance(content, list):
        content = "".join(part.get("text", "") for part in content if isinstance(part, dict))
    return str(content or "")


class Run:
    def __init__(self, folder, home):
        talk = f"{home}/var/lib/voice-assistant/talk.log"
        # 留下来的一份记录（talk.log 就在里面）也能读：数据根写成那个目录。
        self.log = rows(talk + ".1") + rows(talk) or rows(f"{home}/talk.log")
        self.zero = float(open(f"{folder}/zero").read()) * 1000
        self.sayings, self.turns, self.settled = [], [], {}
        self.items = []  # 每一轮：什么时候开的、交给它的几条（引擎的编号；文字的就是它在会话里的序号）
        for row in self.log:
            entry = row.get("entry") or ""
            if m := SAY.match(entry):
                self.sayings.append({"at": row["at"], "round": int(m[1]), "id": int(m[2]), "text": json.loads(m[3]), "ms": int(m[4]),
                                     "end": None, "how": "never ended"})
            elif m := HELD.match(entry):
                self.close(row["at"], m, "held")
            elif m := SAID.match(entry):
                self.close(row["at"], m, "finished" if m[3] == "true" else "stopped")
            elif m := TURN.match(entry):
                self.turns.append((row["at"], m[1], m[2]))
                for one in OPEN.finditer(m[2]):
                    self.items.append((row["at"], int(one[1]), [int(id_) for id_ in one[2].split(",") if id_.strip()]))
                for id_, outcome in SETTLE.findall(m[2]):
                    self.settled.setdefault(int(id_), []).append((row["at"], outcome))
        self.responds = [row for row in self.log if row.get("kind") == "respond"]
        self.opens = [row for row in self.responds if not row.get("join")]
        self.joins = [row for row in self.responds if row.get("join")]
        self.interrupts = [row for row in self.log if row.get("kind") == "interrupt"]
        self.judged = [row["entry"] for row in self.log if (row.get("entry") or "").startswith("Judged")]
        self.writes = {row["seq"]: row["at"] for row in self.log if row.get("kind") in ("plain", "named", "paid") and "seq" in row}
        self.events = [event for row in rows(f"{folder}/live/received.jsonl") or rows(f"{folder}/received.jsonl")
                       if (row.get("params") or {}).get("events") for event in row["params"]["events"]]
        self.calls = rows(f"{folder}/live/calls.jsonl") or rows(f"{folder}/calls.jsonl")
        self.looks = [row for row in rows(f"{folder}/live/received.jsonl") or rows(f"{folder}/received.jsonl")
                      if row.get("method") == "fake-stage.look"]
        self.acts = rows(f"{folder}/acts.jsonl")
        chats = rows(f"{folder}/chat.log")
        self.requests = [r for r in chats if not r["behavior"].get("side")]
        self.tts = [r["body"].get("input", "") for r in rows(f"{folder}/tts.log")]
        self.sounds = [s for s in rows(f"{folder}/measure.json") if "start" in s and s["start"] * 1000 > self.zero + 3500]
        self.mic = rows(f"{folder}/mic.json")
        self.sessions = {}
        for path in sorted(glob.glob(f"{home}/root/sessions/*/0*.jsonl")) or sorted(glob.glob(f"{home}/sessions/*.jsonl")):
            for event in rows(path):
                event["ms"] = datetime.datetime.fromisoformat(event["at"].replace("Z", "+00:00")).timestamp() * 1000
                self.sessions.setdefault(path, []).append(event)

    def close(self, at, match, how):
        for one in reversed(self.sayings):
            if (one["round"], one["id"]) == (int(match[1]), int(match[2])) and one["end"] is None:
                one["end"], one["how"] = at, how
                return

    def of(self, session):
        """这个会话的日志。"""
        return next((events for path, events in self.sessions.items() if session and session in path), [])

    def seq(self, text, session=None):
        """文字里有这几个字的那一条，在会话里是第几条。"""
        for events in [self.of(session)] if session else self.sessions.values():
            for event in events:
                said = "".join(b.get("text", "") for b in event.get("body", {}).get("blocks", []) if isinstance(b, dict))
                if event["kind"] == "message.user" and text in said:
                    return event["seq"]
        return None

    def rounds_with(self, seq):
        """交给了它这一条的几轮（并进去的也算），照先后。"""
        opened = {round_ for _, round_, items in self.items if seq in items}
        return sorted(opened | {row["round"] for row in self.responds if seq in (row.get("to") or [])})

    def asked(self):
        """最后一次请求里的字，全部接起来。"""
        return "\n".join(text_of(message) for message in self.requests[-1]["messages"])

    def tails(self):
        """每一轮写给它的「当前情况」，照先后。"""
        out = [(event["ms"], event["body"].get("tail") or "") for events in self.sessions.values() for event in events
               if event["kind"] == "turn.started"]
        return [tail for _, tail in sorted(out)]

    def notes(self):
        """往会话里记的事实。"""
        return [str(event["body"].get("text")) for events in self.sessions.values() for event in events
                if event["kind"] == "context.injected" and event["body"].get("kind") == "voice"]

    def said(self):
        return [one["text"] for one in self.sayings]

    def act(self, name):
        return next((act for act in self.acts if act["act"] == name), None)

    def dropped(self):
        return [(event["seq"], event["why"]) for event in self.events if event["kind"] == "dropped"]

    def sec(self, ms):
        return round((ms - self.zero) / 1000, 2)

    def timeline(self):
        """照先后印这一场发生的事。"""
        out = [(at, f"text   seq={seq}") for seq, at in self.writes.items()]
        out += [(r["at"], f"{'join  ' if r.get('join') else 'think '} round={r['round']} to={r['to']} direct={r['direct']}") for r in self.responds]
        out += [(r["at"], f"cancel round={r['round']}") for r in self.interrupts]
        out += [(one["at"], f"say    round={one['round']} {one['text'][:40]} -> {one['how']}"
                 + (f" after {one['end'] - one['at']} ms" if one["end"] else "")) for one in self.sayings]
        out += [(act["at"], f"act    {json.dumps(act, ensure_ascii=False)[:160]}") for act in self.acts]
        out += [(at, f"voice  {event}") for at, event, _ in self.turns if event.startswith(("Voice", "Hush", "Heard", "Unheard", "Stop", "Foreign"))]
        out += [(events[0], f"settle {id_} {events[1]}") for id_, got in self.settled.items() for events in got]
        out += [(r["t"] * 1000, f"model  <- {json.dumps(r['behavior'], ensure_ascii=False)[:110]}") for r in self.requests]
        return [f"{self.sec(at):8.2f}  {what}" for at, what in sorted(out, key=lambda pair: pair[0])]
