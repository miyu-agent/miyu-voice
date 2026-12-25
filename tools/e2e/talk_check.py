# run-talk.sh 一场判得对不对（施工 LV-91）：先印时间线，再一条条核对，最后一行是 PASS 或者 FAIL（退出码 1）。
#   python3 -I talk_check.py <场景> <记录目录> <数据根>
# `always` 是每个场景都要对的；每个场景自己的在同名的函数里。要对的数写在旁边，没过不放宽。
import json, os, re, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from talk_log import Run, text_of
from talk_scenes import HOST2_SAYS, HOST_SAYS, LONG, SCENES, SHORT3, THREE

FAILED = []
STAY = "Calling stay_silent keeps you silent this turn."
ANSWERED = "Chat messages someone else has answered, even in part, are finished; nothing is said about them."
STILL = "Whether they still fit depends on what was said since: a message someone else answered is finished, one that nobody answered is still open."
# 停下的时候，声音最晚多久没有了（录音里量，毫秒）。
STOPPED = 400
QUIET = 30_000


def ok(what, good, found=""):
    print(f"  {'ok  ' if good else 'BAD '} {what}" + (f" | {found}" if found != "" else ""))
    if not good:
        FAILED.append(what)


def always(run, name):
    """七类老毛病里每一场都看得到的几样。"""
    # 念完过一整句才算回过（规则 7）。
    spoke = {one["round"] for one in run.sayings if one["how"] == "finished"}
    paid = {seq for seq in run.writes if any(row.get("kind") == "paid" and row.get("seq") == seq for row in run.log)}
    again, given = [], {}
    # 看引擎每一轮收了哪几条，不看 `to`：当过触发的本来就不再进 `to`，照它数永远不会重复。
    # 序号是会话里的，换了会话会重复：连会话一起认。
    where = {row["round"]: row["session"] for row in run.responds}
    for _, round_, items in run.items:
        for id_ in items:
            given.setdefault((where.get(round_), id_), []).append(round_)
    for (_, seq), rounds in given.items():
        first = next((i for i, one in enumerate(rounds) if one in spoke), None)
        if seq not in paid and first is not None and rounds[first + 1:]:
            again.append((seq, rounds))
    ok("every item is answered in one round only (trouble 1, 2)", not again, again or "")
    twice = {(one["round"], one["id"]) for one in run.sayings if len([o for o in run.sayings if (o["round"], o["id"]) == (one["round"], one["id"])]) > 2}
    ok("no sentence is started more than twice (trouble 6)", not twice, twice or "")
    early = [(run.sec(row["at"]), one["text"][:12]) for row in run.opens for one in run.sayings if one["at"] < row["at"] < (one["end"] or 1e18) - 5]
    ok("nothing is written while it is speaking (trouble 5)", not early, early or "")
    voices = []
    for at, event, _ in run.turns:
        if m := re.match(r"Voice \{ voice: (\d+)", event):
            voices.append([int(m[1]), at, None])
        elif m := re.match(r"Hush \{ voice: (\d+)", event):
            for voice in voices:
                if voice[0] == int(m[1]):
                    voice[2] = at
    over = [(run.sec(one["at"]), one["text"][:12]) for one in run.sayings for _, since, end in voices if since + 5 < one["at"] < (end or 1e18) - 5]
    ok("it never starts a sentence while somebody is talking", not over, over or "")
    left = [seq for seq in run.writes if not run.settled.get(seq)]
    ok("every text has an outcome in the end", not left, left or "")
    many = {id_: got for id_, got in run.settled.items() if len(got) > 1}
    ok("no item has two outcomes", not many, many or "")
    # 录音里的声音都在「开播」到「停了」当中：前后各放半秒（声卡的缓冲）。
    stray = [run.sec(s["start"] * 1000) for s in run.sounds
             if not any(one["at"] - 500 < s["start"] * 1000 and s["end"] * 1000 < (one["end"] or 1e18) + 500 for one in run.sayings) and s["ms"] > 200]
    ok("no sound in the recording outside the sentences", not stray, stray or "")


def chats(run, *texts):
    """这几条文字在会话里是第几条。"""
    return [run.seq(text) for text in texts]


def spoken_part(run, seqs):
    """这几条里不是文字的（人说的话）。"""
    return [seq for seq in seqs if seq not in run.writes]


def expect_said(run, *texts):
    ok("it said exactly this", run.said() == list(texts), run.said())


def finished(run):
    ok("every sentence was played to the end", all(one["how"] == "finished" for one in run.sayings), [one["how"] for one in run.sayings])


def fed_end(run, which=0):
    """喂进去的第几句话什么时候完（最晚）。"""
    fed = [part for part in run.mic if not part["item"].startswith("silence")]
    return run.zero + fed[which]["end"] * 1000


def silent_between(run, since, until, what):
    heard = [run.sec(s["start"] * 1000) for s in run.sounds if since < s["end"] * 1000 and s["start"] * 1000 < until]
    said = [one["text"] for one in run.sayings if since < one["at"] < until]
    ok(what, not heard and not said, (heard, said) if heard or said else "")


def roundtrip(run):
    expect_said(run, *SHORT3)
    finished(run)
    tail = run.tails()[0] if run.tails() else ""
    ok("the note counts one spoken line and the talk key", "1 spoken line (msg=" in tail and "The talk key was pressed before msg=" in tail and STAY in tail, tail)
    late = run.sayings[0]["at"] - fed_end(run) if run.sayings else None
    ok("it starts within 5 s of the end of the speech", late is not None and 0 < late < 5000, late)


def unsure(run):
    ok("one round for the spoken line", len(run.opens) == 1, len(run.opens))
    ok("it could stay silent, and did", len(run.requests) == 1 and "stay_silent" in run.requests[0]["tools"] and not run.sayings, run.said())
    ok("the line is settled as Silent", [got[0][1] for got in run.settled.values()] == ["Silent"], run.settled)


def breath(run):
    expect_said(run, "听完了才回的。")
    ok("both halves are one line", len(run.judged) == 1 and HOST_SAYS in run.judged[0] and HOST2_SAYS in run.judged[0], run.judged)


def both(run):
    expect_said(run, "听完两句才回的。")
    ok("one round for both lines", [len(row["to"]) for row in run.opens] == [2] and not run.interrupts, [row["to"] for row in run.opens])


def goon(run):
    expect_said(run, "听完两句才回的。")
    ok("two rounds, the first one interrupted", len(run.opens) == 2 and len(run.interrupts) == 1, (len(run.opens), len(run.interrupts)))
    ok("the second one takes both lines", [len(items) for _, _, items in run.items] == [1, 2], run.items)
    ok("the note counts both", len(run.tails()) == 2 and "2 spoken lines (msg=" in run.tails()[1], run.tails())


def restart(run):
    expect_said(run, "重新想过再回的。")
    first, second = chats(run, "第一条", "第二条")
    rounds = [(round_, items) for _, round_, items in run.items if first in items]
    ok("two rounds, the first one interrupted", len(rounds) == 2 and [row["round"] for row in run.interrupts] == [rounds[0][0]], rounds)
    got = rounds[-1][1] if rounds else []
    ok("the second one takes both texts and the spoken line", {first, second} <= set(got) and len(got) == 3, got)
    tail = run.tails()[-1] if run.tails() else ""
    ok("the note counts all three", "1 spoken line (msg=" in tail and "2 chat messages (msg=" in tail, tail)


def covered(run):
    expect_said(run, "听见主播回了再说的。")
    finished(run)
    first = chats(run, "第一条")[0]
    rounds = [(round_, items) for _, round_, items in run.items if first in items]
    ok("the round about it is interrupted, once", len(rounds) == 2 and [row["round"] for row in run.interrupts] == [rounds[0][0]], rounds)
    ok("the next one takes the text and what the streamer said", rounds and rounds[0][1] == [first] and len(rounds[-1][1]) == 2, rounds)
    ok("the text is answered once", [got[0][1] for seq, got in run.settled.items() if seq == first] == ["Answered"], run.settled)


def thought_over(run, unsaid, *texts):
    """写好的 `unsaid` 没念，弹幕和主播的话一起又想了一次；那一次真的收到了三样：弹幕、主播的话、没念的那句，没当成听到过。"""
    seqs = chats(run, *texts)
    rounds = [(at, items) for at, _, items in run.items if seqs[0] in items]
    ok("thought about twice: alone, then with the spoken line and what came later", len(rounds) == 2 and rounds[0][1] == seqs[:1]
       and set(seqs) <= set(rounds[1][1]) and len(spoken_part(run, rounds[1][1])) == 1 and len(rounds[1][1]) == len(seqs) + 1, rounds)
    late = rounds[-1][0] - fed_end(run, 1)
    ok("it waits for the end of the speech, and not much longer", 0 < late < 5000, late)
    asked = run.asked()
    note = f"Nobody heard these sentences you prepared: “{unsaid}”. {STILL}"
    ok("the model is told once what it prepared, not that it was heard", asked.count(note) == 1 and "heard up to" not in asked
       and "You were interrupted" not in asked, note)
    tail = run.tails()[-1]
    ok("it is told that answered messages are finished, then what it leaves out", 0 < tail.find(ANSWERED) < tail.find("the other ones it leaves out")
       and "has an answer from you" not in tail, tail)
    ok("it sees both, and the text it wrote a reply to is not told as new", texts[0] in asked and HOST_SAYS in asked
       and re.search(r"1 spoken line \(msg=.* You wrote a reply to 1 chat message \(msg=", tail), tail)


def outcome(run, text, want):
    got = [one[1] for one in run.settled.get(run.seq(text), [])]
    ok(f"the text is settled once, as {want}", got == [want], got)


def waits(run):
    expect_said(run, "听到了再回的。")
    finished(run)
    thought_over(run, "没听到那句就写的不该念。", "第一条", "第二条")
    outcome(run, "第一条", "Answered")


def around(run):
    expect_said(run)
    thought_over(run, "没听到主播答就写的不该念。", "第一条")
    outcome(run, "第一条", "Silent")


def unrelated(run):
    expect_said(run, "壁纸在官网就能找到。")
    finished(run)
    thought_over(run, "壁纸在官网就能找到。", "第一条")
    outcome(run, "第一条", "Answered")


def silent(run):
    expect_said(run, "回第二条。")
    ok("one text alone: answered ones are finished, nothing about leaving out", all(ANSWERED in tail and "leaves out" not in tail for tail in run.tails()), run.tails())
    ok("dropped is pushed with why silent", run.dropped() == [(run.seq("第一条"), "silent")], run.dropped())


def once(run):
    expect_said(run, "回第一条。", "回第二条。", "回主播。", "回第三条。")
    ok("four rounds with one item each", [len(row["to"]) for row in run.opens] == [1, 1, 1, 1], [row["to"] for row in run.opens])
    ok("each request lists only the new line", all(tail.count("msg=") == 1 for tail in run.tails()), run.tails())


def stops_at_cue(run, line):
    cue = run.act("cue")["at"]
    cut = next((one for one in run.sayings if one["text"] == line and one["end"] and one["end"] > cue), None)
    ok("the sentence stops when the voice starts", cut is not None and cut["how"] == "held" and cut["end"] - cue < 1200,
       cut and (cut["how"], cut["end"] - cue))
    if cut:
        tail = [s["end"] * 1000 - cut["end"] for s in run.sounds if s["start"] * 1000 < cut["end"] + 100 and s["end"] * 1000 > cut["at"]]
        ok(f"the recording is quiet within {STOPPED} ms of that", bool(tail) and max(tail) < STOPPED, [round(one) for one in tail])
    return cut


def told(run, answer, heard, unsaid, why="You were interrupted while speaking.", ways=1):
    """模型写 `answer` 的那一次真的收到了什么：没说完的三样事实都在，各只说一遍。"""
    asked = next((r for r in run.requests if answer in json.dumps(r["behavior"], ensure_ascii=False)), {"messages": []})
    whole = "\n".join(text_of(message) for message in asked["messages"])
    note = next((row for row in whole.splitlines() if why in row), "")
    ok("the model is told once why it stopped, how far it was heard and what was not spoken",
       whole.count(why) == 1 and whole.count("Your reply was heard up to") == 1 and f"heard up to “{heard}" in note
       and whole.count("Not spoken: ") == 1 and f"“{unsaid}" in note.partition("Not spoken: ")[2]
       and "prepared but not spoken" not in whole and "Nobody heard" not in whole and note.count("Changing it, going on with it and dropping it are all fine.") == ways, note or whole[-900:])


def cutin(run):
    cut = stops_at_cue(run, THREE[1])
    expect_said(run, THREE[0], THREE[1], "好的，主播。")
    ok("two rounds, the second one for the spoken line only", len(run.items) == 2 and len(spoken_part(run, run.items[1][2])) == len(run.items[1][2]) == 1,
       run.items)
    told(run, "好的，主播。", THREE[0], THREE[2])
    if cut and len(run.sayings) == 3:
        print("  the cut to the answer:", run.sayings[2]["at"] - cut["end"], "ms")


def cuthost(run):
    stops_at_cue(run, THREE[1])
    expect_said(run, THREE[0], THREE[1], "好的，主播。")
    ok("two rounds, each for what the streamer said", [len(row["to"]) for row in run.opens] == [1, 1], [row["to"] for row in run.opens])
    told(run, "好的，主播。", THREE[0], THREE[2])
    ok("nothing is said about a reply to chat", all("You wrote a reply" not in tail for tail in run.tails()), run.tails())


def correct(run):
    stops_at_cue(run, THREE[1])
    expect_said(run, THREE[0], THREE[1], "刚才说错了，应该选乙这个盘。", "回第二条。")


def given_again(run, text):
    """那条弹幕交了两次，第二次和主播的一句话一起，写明那次的回答没有人听到；回了一次。"""
    seq = run.seq(text)
    rounds = [items for _, _, items in run.items if seq in items]
    ok("the text is given twice, the second time with what the streamer said", len(rounds) == 2 and rounds[0] == [seq]
       and len(rounds[1]) == 2 and len(spoken_part(run, rounds[1])) == 1, rounds)
    tail = next((tail for tail in run.tails() if "You wrote a reply" in tail), "")
    ok("the note says which text the reply nobody heard was to, only the spoken line is new",
       "New since your last turn: 1 spoken line (msg=" in tail and "You wrote a reply to 1 chat message (msg=" in tail, tail)
    ok("the text is answered once", [one for _, one in run.settled.get(seq, [])] == ["Answered"], run.settled.get(seq))


def mended(run):
    stops_at_cue(run, THREE[0])
    expect_said(run, THREE[0], "刚才说错了，应该选乙这个盘。", "回第二条。")
    given_again(run, "第一条")
    told(run, "刚才说错了", THREE[0][:3], THREE[1])


def unread(run):
    expect_said(run, "重新说一遍结果。")
    finished(run)
    ok("the spoken line did not get into the round that had ended", len(run.joins) == 0 or "joined: false" in " ".join(event for _, event, _ in run.turns),
       run.joins)
    given_again(run, "第一条要查")


def unaware(run):
    expect_said(run, "重新说一遍结果。")
    steps = re.findall("joined: true|step: Wrote|step: Silent", " ".join(event for _, event, _ in run.turns))[1:4]
    ok("it wrote after a line joined too late, then chose silence, not knowing it went unheard", steps == ["joined: true", "step: Wrote", "step: Silent"], steps)
    given_again(run, "第一条要查")
    ok("before it thinks again it is told that nobody heard it", run.asked().count(f"Nobody heard these sentences you prepared: “头一次写的不该念。”. {STILL}") == 1, run.asked()[-900:])


def press(run):
    act = run.act("press")
    ok("the press answers that it stopped", bool(act) and any(word in act["out"] for word in ("已停下", "stopped")), act and act["out"])
    ends = [s["end"] * 1000 - act["asked"] for s in run.sounds if s["start"] * 1000 < act["asked"]]
    ok("quiet within 600 ms of the key", bool(ends) and max(ends) < 600, round(max(ends)) if ends else None)
    silent_between(run, act["asked"] + 600, act["asked"] + QUIET, "not a sound in the 30 s after the key (trouble 4)")
    early = [run.sec(row["at"]) for row in run.opens if act["at"] < row["at"] < act["asked"] + QUIET - 50]
    ok("nothing is thought about in the 30 s either", not early, early or "")
    expect_said(run, LONG[0], LONG[1], "安静期过了才回。")
    told(run, "安静期过了才回。", LONG[0], LONG[2], "You were told to stop.", ways=0)
    ok("after that the text and the spoken line are answered together", len(run.opens) == 2 and len(run.opens[1]["to"]) == 2, [row["to"] for row in run.opens])


def stopthink(run):
    ok("it never said a word (trouble 4)", not run.sayings and not run.sounds, run.said())
    ok("one round, interrupted", len(run.opens) == 1 and len(run.interrupts) == 1, (len(run.opens), len(run.interrupts)))
    ok("all three are dropped with why stopped", sorted(run.dropped()) == sorted((seq, "stopped") for seq in run.writes), run.dropped())


def order(run):
    expect_said(run, *THREE, "谢谢样本观众的礼物，两条也看到了。")
    ok("two rounds, the three that came meanwhile are in the second one", [len(row["to"]) for row in run.opens] == [1, 3], [row["to"] for row in run.opens])
    if len(run.opens) == 2:
        ended = max(one["end"] for one in run.sayings if one["round"] == run.opens[0]["round"])
        gap = run.opens[1]["at"] - ended
        ok("the second one starts when the last sentence is over (trouble 5)", 0 <= gap < 1000, gap)
        ok("a gift is not optional", STAY not in run.tails()[1], run.tails()[1])


def noise(run):
    expect_said(run, LONG[0], LONG[1], LONG[1])
    ok("the second reading is cut as well, the rest is dropped", [one["how"] for one in run.sayings] == ["finished", "held", "held"], [one["how"] for one in run.sayings])
    ok("one round, the text counts as answered", len(run.opens) == 1 and [got[0][1] for got in run.settled.values()] == ["Answered"], run.settled)


def blip(run):
    expect_said(run, LONG[0], LONG[1], *LONG[1:])
    ok("held once, then everything is played", [one["how"] for one in run.sayings] == ["finished", "held"] + ["finished"] * 3, [one["how"] for one in run.sayings])
    ok("no other round", len(run.opens) == 1, len(run.opens))


def steady(run):
    ok("twelve texts came", len(run.writes) == 12, len(run.writes))
    waits = {seq: min([at for at, _, items in run.items if seq in items] or [1e18]) - came for seq, came in run.writes.items()}
    sixth = run.seq("第6号")
    ok("each one is thought about within 1 s (trouble 7)", max(wait for seq, wait in waits.items() if seq != sixth) < 1000, waits)
    # 第 6 条来的时候，核心还在为第 5 条自己重试（六次，一共约 31 秒）；那一轮报了出错、再过 2 秒就轮到它。
    ok("the one that came while the model was failing waits for that round only", waits[sixth] < 15_000, waits[sixth])
    done = {one["round"] for one in run.sayings if one["how"] == "finished"}
    mute = [seq for seq in run.writes if not done & set(run.rounds_with(seq)[-1:])]
    ok("all twelve are answered aloud in the end", not mute, mute or "")
    tries = [len(run.rounds_with(run.seq(f"第{n}号"))) for n in range(12)]
    ok("only the failed two are tried twice", tries == [1, 1, 1, 1, 1, 2, 1, 1, 1, 2, 1, 1], tries)


def work(run):
    expect_said(run, "我去查一下。", "查到了，结果在这里。", "回第二条。")
    ok("the spoken line joins the round that is working", len(run.joins) == 1 and run.joins[0]["round"] == run.opens[0]["round"], [row["to"] for row in run.joins])
    ok("nothing is interrupted", not run.interrupts, len(run.interrupts))
    ok("the other text waits for its own round", len(run.opens) == 2 and run.opens[1]["to"] == [run.seq("第二条")], [row["to"] for row in run.opens])


def worklimit(run):
    expect_said(run, "回第二条。")
    began = next((at for at, event, _ in run.turns if "step: Working" in event), None)
    took = run.interrupts[0]["at"] - began if run.interrupts and began else None
    ok("the work is ended after 120 s", took is not None and 119_000 < took < 122_000, took)


def report(run):
    back = [text for text in run.said() if text == "子代理回来了。"]
    ok("the report is told once", len(back) == 1, run.said())
    ok("the first answer is told", run.said()[:1] == ["派出去了。"], run.said())
    for text in ("第一条", "第二条"):
        rounds = run.rounds_with(run.seq(text))
        ok(f"{text} is answered", bool(rounds) and any(one["round"] == rounds[-1] for one in run.sayings), rounds)


def typed(run):
    stop = run.act("session.interrupt")
    expect_said(run, THREE[0], THREE[1], "回结尾的一条。")
    ends = [s["end"] * 1000 - stop["asked"] for s in run.sounds if s["start"] * 1000 < stop["asked"]]
    ok("quiet within 600 ms of the interrupt", bool(ends) and max(ends) < 600, round(max(ends)) if ends else None)


def paid(run):
    expect_said(run, THREE[0], "谢谢你的礼物！", "祝你今天玩得开心。", "谢谢样本观众！")
    first, gift, plain = chats(run, "先说一段", "送出了一个礼物", "普通的一条")
    items = [items for _, _, items in run.items]
    ok("the gift is given again, the other text is not", items == [[first], [gift, plain], [gift]], items)
    # 礼物那一条已经当过触发，这一句是当事实记的（请求末尾那一份是空的）：看模型最后一次真的收到了什么。
    note = "did not say the name of the sender of a gift or paid message: 样本观众."
    seen = [sum(note in text_of(message) for message in request["messages"]) for request in run.requests]
    ok("the last request names who to thank, the others do not", seen == [0, 0, 1], seen)


def unthanked(run):
    ok("three rounds, no more", len(run.opens) == 3, len(run.opens))
    ok("the outcome is Dropped", [got[-1][1] for got in run.settled.values()] == ["Dropped"], run.settled)


def saytool(run):
    expect_said(run, "好的，我们今天就来体验一下。", "回第二条。")
    finished(run)
    ok("neither counts as silent", not run.dropped(), run.dropped())


def saytext(run):
    expect_said(run, "先说一句话。", "再念一句话吧。")
    finished(run)


def banned(run):
    expect_said(run, "第一句很正常。", "第三句也正常。", "第三条看到了。")
    ok("three sentences are withheld", [e["kind"] for e in run.events].count("withheld") == 3)
    ok("withheld sentences are told as facts, not as open", "were prepared but not spoken: “" in run.asked() and "Nobody heard" not in run.asked(), run.asked()[-600:])
    ok("no caption shows the word", not any("样本禁词" in json.dumps(e, ensure_ascii=False) for e in run.events if e["kind"] == "saying"))


def aside(run):
    expect_said(run, "第二条看到了。")
    ok("the aside is not even synthesized", run.tts == ["第二条看到了。"], run.tts)


def leak(run):
    expect_said(run, "可以玩，先装补丁。", "装的时候语言没改吧？", "这样重启。", "好了告诉我。")


def scene(run):
    expect_said(run, "欢迎来到直播间。", "回到平时了。")
    venues = {}
    for path, events in run.sessions.items():
        for event in events:
            if event["kind"] == "session.created":
                venues[event["body"].get("venue")] = path
    live = venues.get("live:test", "")
    ok("the text is answered in the session of the live room", len(run.opens) == 2 and run.opens[0]["session"] in live, venues)
    ok("the spoken line after that is in another one", len(run.opens) == 2 and run.opens[1]["session"] not in live, [row["session"] for row in run.opens])


def limits(run):
    expect_said(run, *(f"第{n}句说完了。" for n in "一二三四五"), "回第二条。")
    status = next((c["result"] for c in run.calls if (c.get("params") or {}).get("method") == "status" and c.get("result")), {})
    ok("both numbers are taken and reported", (status.get("plain_after_ms"), status.get("speak_max_ms")) == (6000, 2500), status)
    wait = run.opens[0]["at"] - run.writes[run.seq("第一条")]
    ok("the first text does not wait", wait < 1000, wait)


def look(run):
    expect_said(run, "看到第一条了。", "好的，主人。")
    ok("one picture for each round", len(run.looks) == len(run.opens) == 2, (len(run.looks), len(run.opens)))
    ok("only the round for the owner's words says owner", [bool(one["params"].get("owner")) for one in run.looks] == [False, True], [one["params"].get("owner") for one in run.looks])
    ok("each round is given its picture", all(len(row["to"]) == 2 for row in run.opens), [row["to"] for row in run.opens])


INTRO = "Replies in this session are spoken aloud"


def notes_in(run, text):
    """问到这几个字的那次请求里有几份语音的说明。"""
    for request in run.requests:
        if request["tools"] and text in json.dumps(request["messages"][-1], ensure_ascii=False):
            return json.dumps(request["messages"], ensure_ascii=False).count(INTRO)
    return None


def cleared(run):
    whys = [event.get("why") for event in run.events if event["kind"] == "cleared"]
    ok("three cleared events", whys == ["auto", "manual", "clear"], whys)
    for text in ("压缩以后", "清空以后"):
        ok(f"the request for {text} has the note about speech once", notes_in(run, text) == 1, notes_in(run, text))
        ok(f"{text} is answered", any(f"{text}的回答" in said for said in run.said()))


def twice(run):
    whys = [event.get("why") for event in run.events if event["kind"] == "cleared"]
    ok("compacted by the person twice, once by the core in between", whys == ["manual", "auto", "manual"], whys)
    ok("the last request has the note about speech once", notes_in(run, "两份吗") == 1, notes_in(run, "两份吗"))
    ok("it is answered", any("两份吗的回答" in said for said in run.said()))


def people(run):
    states = [act["answer"] for act in run.acts if act["act"] == "status"]
    voiced = [state.get("voiced_ms", 0) for state in states]
    ok("the voice adds up and never goes back", voiced == sorted(voiced) and voiced[-1] > voiced[0], (voiced[0], voiced[-1]))
    ok("it ends with done", states[-1].get("state") == "done", states[-1].get("state"))

    def one(act):
        return next((p for p in run.act(act)["people"] if p["name"] == "小林"), None)

    ok("the person is in the list with the note and as an owner", bool(one("list")) and one("list")["note"] == "常来连麦的朋友" and one("list")["owner"] is True, one("list"))
    ok("the note can be changed", bool(one("updated")) and one("updated")["note"] == "主播的朋友，周末常来", one("updated"))
    ok("the person can be removed", one("removed") is None, one("removed"))
    done = run.acts[[act["act"] for act in run.acts].index("list")]["at"]
    early = [run.sec(row["at"]) for row in run.opens if row["at"] < done]
    ok("what is said while enrolling is not given to the model", not early, early or "")


if __name__ == "__main__":
    name, folder, home = sys.argv[1:]
    run = Run(folder, home)
    print("--- timeline (seconds from the start of the microphone)")
    print("\n".join(run.timeline()))
    print("--- notes at the start of each round")
    print("\n".join(run.tails()))
    print(f"--- checks: {name}, {SCENES[name]['about']}")
    try:
        ok("something was asked of the model", bool(run.requests))
        always(run, name)
        globals()[name](run)
    except Exception as error:  # 记录缺了一块也要印出是哪里，算没过。
        import traceback
        traceback.print_exc()
        ok("the checks ran to the end", False, repr(error))
    print(f"{'FAIL' if FAILED else 'PASS'} {name}" + (f": {'; '.join(FAILED)}" if FAILED else ""))
    sys.exit(1 if FAILED else 0)
