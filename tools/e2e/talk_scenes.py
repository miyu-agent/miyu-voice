# run-talk.sh 的场景表（施工 LV-91）：每个场景喂什么声音、假模型怎么答、假直播包来什么、中途做什么。
#   python3 -I talk_scenes.py names                          印全部场景名
#   python3 -I talk_scenes.py about                          一行一个，印场景在看什么
#   python3 -I talk_scenes.py live <场景>                     有没有假直播包（印 1 或者空的）
#   python3 -I talk_scenes.py prepare <场景> <目录> <录音>     写 mic.args、after.args（talk_mic.py 的参数，一行一个）、plan.json
#   python3 -I talk_scenes.py script <场景> <目录> <零点毫秒>   写 live/script.json（假直播包照它做）
# 时刻都是从喂麦克风的起点算的秒。判得对不对在 talk_check.py，一个场景一个函数，名字一样。
import json, os, sys

# 录音里挑好的几句（TALK_AUDIO 是一男一女的录音，男的登记成主人）：起止时刻照那一份写死。
CLIPS = {"HOST": "99.11-102.26", "HOST2": "141.67-144.212", "GUEST": "71.078-74.078"}
ENROLL = ["21.798-24.98", "25.67-29.428", "38.118-40.66"]
# 没有字的一声：合成的，够打断；认字的最多认出一个字（「え。」），不到两个字的不算听清。真录音里剪一小段不行：换一种对齐，有时检测不到，有时认得出字。
BLIP = "vowel:0.45"
# 上面两句主播的话认出来的字里各挑几个，假模型和判定照它认。
HOST_SAYS, HOST2_SAYS = "体验一下", "一旁辅助"

THREE = ["第一句话先说一下今天要做的几件事情。", "第二句话讲一讲安装系统之前要准备什么东西。", "第三句话说完以后我们就正式开始动手装吧。"]
LONG = ["今天我们来完整地体验一下这个系统，从安装开始一步一步地做。", "先把安装盘准备好，然后在电脑的启动菜单里选择这个盘。",
        "接着会进入引导界面，在这里可以先试用再决定是否安装。", "安装的时候要选择语言、键盘布局和时区这几项设置。"]
SHORT3 = ["好的，我们今天就来体验一下。", "先装系统，再看看日常用的软件。", "有问题随时问我。"]
FAR = "这是一段很长的回答" * 150 + "说完了。嗯"
MIDDLE = "中等长度的回答" * 60 + "说完了。嗯"
SCENES = {}


def reply(match, *chunks, **more):
    """假模型的一项：这一轮新来的几条里有 `match` 这几个字的，流式回这几段。"""
    return {"match": match, "chunks": list(chunks), "pause": 0.05, **more}


def chat(at, text, sender="观众甲", kind="plain", **more):
    """来一条文字。每个人一个编号。"""
    who = "live:u" + str(sum(map(ord, sender)))
    return {"at": int(at * 1000), "do": "post", "id": who, "from": sender, "text": text, "kind": kind, **more}


def gift(at, sender="样本观众"):
    return chat(at, "送出了一个礼物", sender, "paid", words=[sender])


def scene(name, about, until, plan, mic=(), live=None, after=(), acts=(), talk=None, **more):
    """`until` 到第几秒收；`acts` 是中途做的几件（见 talk_drive.py）；`talk` 是第几秒打开「对它说」。"""
    SCENES[name] = {"about": about, "until": until, "plan": plan, "mic": list(mic), "live": live, "after": list(after),
                    "acts": list(acts), "talk": talk, **more}


def saying(n, plus, *act):
    """第 n 句开播以后再过 plus 秒做。"""
    return {"saying": n, "plus": plus, "act": list(act)}


def at(second, *act):
    return {"at": second, "act": list(act)}


# ---- 一来一回 ----
scene("roundtrip", "按了「对它说」，主人说一句，AI 回三句", 40, [reply(HOST_SAYS, *SHORT3)], mic=["silence:14", "HOST"], talk=4)
scene("unsure", "没有按键、没有叫名字的一句也交给它，它选择不说", 30, [{"match": HOST2_SAYS, "tool": "stay_silent"}],
      mic=["silence:14", "HOST2"])
scene("breath", "一句话中间停 0.2 秒不算说完：认成一句，回一次", 40, [reply(HOST_SAYS, "听完了才回的。")],
      mic=["silence:14", "HOST", "silence:0.2", "HOST2"], talk=4)
scene("both", "主人隔一秒又说一句：听完两句才想，一起回一次", 40, [reply(HOST_SAYS, "听完两句才回的。")],
      mic=["silence:14", "HOST", "silence:1", "HOST2"], talk=4)
scene("goon", "它在想的时候主人又说一句：头一句的那一轮作废，两句一起重新想", 45,
      [reply(HOST_SAYS, "头一次写的不该念。", delay=8), reply(HOST2_SAYS, "听完两句才回的。")],
      mic=["silence:14", "HOST", "silence:5", "HOST2"], talk=4)
scene("restart", "它在想怎么回弹幕的时候主播按了「对它说」再说一句，又来一条：作废，三条一起重新想", 45,
      [{"match": HOST2_SAYS, "tool": "stay_silent"}, reply("第一条", "头一次写的不该念。", delay=9), reply("第一条", "重新想过再回的。")],
      # 先说一句把认字的模型叫醒：头一句要另外装模型，慢的时候超过规则 1 等的 3 秒，看到的就是另一件事了。
      mic=["silence:6", "HOST2", "silence:15", "HOST"], live=[chat(19, "第一条"), chat(25, "第二条", "观众乙")], talk=20)
scene("waits", "它在想怎么回弹幕的时候主播说了一句，没有叫它：不当场作废，写好了等说完，不念，和那句话、后来的一条一起重新想", 50,
      [{"match": HOST2_SAYS, "tool": "stay_silent"}, reply("第一条", "没听到那句就写的不该念。", delay=6), reply("第二条", "听到了再回的。")],
      mic=["silence:6", "HOST2", "silence:15", "HOST"], live=[chat(19, "第一条"), chat(25, "第二条", "观众乙")])
scene("around", "它在想怎么回弹幕的时候主播绕着答了，读音认不出：写好的不念，和主播的话一起重新想，它选择不说", 45,
      [{"match": HOST2_SAYS, "tool": "stay_silent"}, reply("第一条", "没听到主播答就写的不该念。", delay=9), {"match": "第一条", "tool": "stay_silent"}],
      mic=["silence:6", "HOST2", "silence:15", "HOST"], live=[chat(19, "第一条：没装过的人怎么办")])
scene("unrelated", "它在想怎么回弹幕的时候主播说了无关的话：写好的不念，重新想以后原样再写一遍，念一遍", 45,
      [{"match": HOST2_SAYS, "tool": "stay_silent"}, reply("第一条", "壁纸在官网就能找到。", delay=9), reply("第一条", "壁纸在官网就能找到。")],
      mic=["silence:6", "HOST2", "silence:15", "HOST"], live=[chat(19, "第一条：壁纸哪里找的")])
scene("covered", "它在想怎么回弹幕的时候主播自己回了那条，没有叫它：作废，那条和主播的话一起重新想", 45,
      [{"match": HOST2_SAYS, "tool": "stay_silent"}, reply("第一条", "头一次写的不该念。", delay=9), reply("第一条", "听见主播回了再说的。")],
      mic=["silence:6", "HOST2", "silence:15", "HOST"], live=[chat(19, "第一条：在哪里体验")])
scene("silent", "一条它选择不说，下一条照常回", 25, [{"match": "第一条", "tool": "stay_silent"}, reply("第二条", "回第二条。")],
      live=[chat(4, "第一条"), chat(10, "第二条", "观众乙")])

# ---- 直播里真的出过的七类毛病 ----
scene("once", "毛病一，回过的弹幕又回：弹幕、人说的话隔开来，每一条只交给它一次，之后安静着不再开口", 75,
      [reply("第一条", "回第一条。"), reply("第二条", "回第二条。"), reply(HOST_SAYS, "回主播。"), reply("第三条", "回第三条。")],
      mic=["silence:20", "HOST"], live=[chat(4, "第一条"), chat(12, "第二条", "观众乙"), chat(34, "第三条", "观众丙")])
scene("cutin", "毛病二，一句话回两遍：念到第二句主播开口，当场停，那一条算回过了，下一轮只回主播", 50,
      [reply("第一条", *THREE), reply(HOST2_SAYS, "好的，主播。")], live=[chat(6, "第一条")], after=["HOST2"], acts=[saying(2, 1, "cue")])
scene("cuthost", "回主播的话念到第二句，主播又开口：当场停，下一轮知道是被打断的、听到了哪里、哪几句没念", 55,
      [reply(HOST2_SAYS, "好的，主播。"), reply(HOST_SAYS, *THREE)], mic=["silence:6", "HOST"], after=["HOST2"], acts=[saying(2, 1, "cue")])
scene("correct", "毛病三，纠正以后重放旧话：念到一半被纠正，以后的几轮都不再念旧的", 60,
      [reply("第一条", *THREE), reply(HOST2_SAYS, "刚才说错了，应该选乙这个盘。"), reply("第二条", "回第二条。")],
      live=[chat(6, "第一条"), chat(38, "第二条", "观众乙")], after=["HOST2"], acts=[saying(2, 1, "cue")])
scene("mended", "回弹幕的头一句念到一半主播纠正了它：说错的话不再念，那条弹幕和主播的话一起再交一次，写明那次的回答没有人听到", 55,
      [reply("第一条", *THREE), reply(HOST2_SAYS, "刚才说错了，应该选乙这个盘。"), reply("第二条", "回第二条。")],
      live=[chat(6, "第一条"), chat(36, "第二条", "观众乙")], after=["HOST2"], acts=[saying(1, 1, "cue")])
scene("press", "毛病四，按键闭嘴后又说：说着的时候按键，30 秒里来弹幕、有人说话都不出声，过了才回", 65,
      [reply("第一条", *LONG), reply("第二条", "安静期过了才回。")],
      live=[chat(6, "第一条"), chat(17, "第二条", "观众乙")], after=["HOST2"], acts=[saying(2, 1, "press"), saying(2, 7, "cue")])
scene("stopthink", "毛病四，它还在想、又排着几条的时候叫它停：一句都不出声，几条都不回", 50, [reply("第一条", "停了以后不该念。", delay=8)],
      live=[chat(5, "第一条"), chat(6, "第二条", "观众乙"), chat(6.2, "第三条", "观众丙", "named")], acts=[at(9, "stop")])
scene("order", "毛病五，弹幕一到就提前写好：说着的时候来的三条，说完才一起交给它", 45,
      [reply("先说一段", *THREE), reply("第二条", "谢谢样本观众的礼物，两条也看到了。")],
      live=[chat(4, "先说一段"), chat(6, "第二条", "观众乙"), gift(7), chat(8, "第三条", "观众丙")])
scene("noise", "毛病六，一句从头念十遍：没有字的短声一再打断，同一句最多念两遍", 45, [reply("第一条", *LONG)],
      live=[chat(4, "第一条")], after=[BLIP] + ["silence:2.2", BLIP] * 5, acts=[saying(2, 1, "cue")])
scene("blip", "没有字的一声只打断一次：那一句从头再念，后面照念", 45, [reply("第一条", *LONG)],
      live=[chat(4, "第一条")], after=[BLIP], acts=[saying(2, 1, "cue")])
scene("steady", "毛病七，几分钟一条弹幕都不收：四分钟里每 20 秒一条，中间头脑连着出错半分钟、合成出错一次，条条都回", 255,
      [reply("第5号", "这一次出错。", status=500, times=6)] + [reply(f"第{n}号", f"回第{n}号。", times=2) for n in range(12)],
      live=[chat(5 + 20 * n, f"第{n}号", f"观众{n}") for n in range(12)], tts_fail=8)

# ---- 活干着的时候 ----
scene("work", "它在用工具的时候主播说一句：并进那一轮；来的弹幕等那一轮完了再回", 60,
      [reply("第一条要查", "我去查一下。", tool="history", args={"query": "样本"}, again=6, again_delay=2.5,
             then={"chunks": ["查到了，结果在这里。"], "pause": 0.05}), reply("第二条", "回第二条。")],
      mic=["silence:12", "HOST"], live=[chat(6, "第一条要查"), chat(9, "第二条", "观众乙")])
scene("unread", "查好了、还没合成好的时候主播说了一句：写好的不念了，那条弹幕没有回过，和主播的话一起再交一次", 75,
      [{"match": HOST2_SAYS, "tool": "stay_silent"},
       reply("第一条要查", tool="history", args={"query": "样本"}, then={"chunks": ["头一次写的不该念。"], "pause": 0.05}),
       reply("第一条要查", "重新说一遍结果。")],
      mic=["silence:6", "HOST2", "silence:15", "HOST"], live=[chat(22, "第一条要查")], tts_delay=9)
scene("unaware", "做完了才并进来一句，它又看了一次，不知道写好的那句已经作废，选了不说：那条弹幕没有回过，写明没有人听到，再交一次", 65,
      [{"match": HOST2_SAYS, "tool": "stay_silent"},
       reply("第一条要查", tool="history", args={"query": "样本"}, then={"chunks": ["头一次写的不该念。"], "pause": 0.05, "delay": 8}),
       {"match": "第一条要查", "tool": "stay_silent", "delay": 1}, reply("第一条要查", "重新说一遍结果。")],
      mic=["silence:6", "HOST2", "silence:15", "HOST", "silence:2.9", "HOST2"], live=[chat(22, "第一条要查")])
scene("worklimit", "不是主人要的活做满两分钟收住，等着的一条照回", 150,
      [{"match": "一直查", "tool": "history", "args": {"query": "样本"}, "again": 500, "again_delay": 1}, reply("第二条", "回第二条。")],
      live=[chat(4, "一直查"), chat(6, "第二条", "观众乙")])
scene("report", "子代理的回报开的一轮也念出来；这当中来的两条弹幕各回一次", 50,
      [{"match": "派一个子代理", "tool": "subagent", "args": {"description": "子任务", "prompt": "子任务：只回一句。"},
        "then": {"chunks": ["派出去了。"], "pause": 0.05}},
       reply("子任务：只回一句", "子代理做完了。", delay=10), reply("子代理做完了", "子代理回来了。"),
       reply("第一条", "弹幕回好了。", delay=1), reply("第二条", "弹幕回好了。", delay=1)],
      live=[chat(20, "第一条"), chat(20.5, "第二条", "观众乙")],
      acts=[at(14, "head", "session.send", {"session": "$SID", "text": "派一个子代理"})])
scene("typed", "主人在网页上打字开的一轮：写好一句念一句，网页上打断以后不再念", 60,
      [reply("说一段长的", *THREE, "第四句不该念。", pause=4), reply("结尾的一条", "回结尾的一条。")], live=[chat(42, "结尾的一条")],
      acts=[at(8, "head", "session.send", {"session": "$SID", "text": "说一段长的"}),
            saying(2, 1, "head", "session.interrupt", {"session": "$SID", "queued": "keep"})])

# ---- 付费的 ----
scene("paid", "礼物和一条弹幕一起回，名字没念到：再来一轮补上，只补礼物那一条", 40,
      [reply("先说一段", THREE[0]), reply("普通的一条", "谢谢你的礼物！", "祝你今天玩得开心。"), reply("送出了一个礼物", "谢谢样本观众！")],
      live=[chat(4, "先说一段"), gift(5), chat(5.1, "普通的一条", "观众乙")])
scene("unthanked", "名字一直念不到：最多三轮，然后不再补", 45, [reply("送出了一个礼物", "谢谢你的礼物！") for _ in range(6)], live=[gift(4)])

# ---- 念什么 ----
scene("saytool", "只调朗读工具 say：照样念，下一条照常回", 28,
      [{"match": "第一条", "tool": "say", "args": {"text": "好的，我们今天就来体验一下。"}}, reply("第二条", "回第二条。")],
      live=[chat(4, "第一条"), chat(14, "第二条", "观众乙")])
scene("saytext", "先写一句再调 say：两句照先后念", 25, [reply("第一条", "先说一句话。", tool="say", args={"text": "再念一句话吧。"})],
      live=[chat(4, "第一条")])
scene("banned", "带禁词的句子不念、不上字幕，别的照念", 32,
      [reply("第一条", "第一句很正常。", "第二句有样本禁词。", "第三句也正常。"), reply("第二条", "样本禁词一。", "又是样本禁词。"),
       reply("第三条", "第三条看到了。")],
      live=[chat(4, "第一条"), chat(13, "第二条", "观众乙"), chat(20, "第三条", "观众丙")], opening={"banned": ["样本禁词"]})
scene("aside", "整句是括号里的旁白：不念、不上字幕，下一条照常回", 25, [reply("第一条", "（不插话。）"), reply("第二条", "第二条看到了。")],
      live=[chat(4, "第一条"), chat(10, "第二条", "观众乙")])
scene("leak", "回答里漏出来的来源、内心话、标记、代码块都不念", 45,
      [reply("第一条", "可以玩，", "先装补丁。\n", "\nSome OS Has Landed ( https://example.com/a )\n\n我不用回。", "Actually I did reply. Fine."),
       reply("第二条", "……no act", "ion.</thi", "nk>装的时候语言没改吧？"),
       reply("第三条", "这样重启。\n```bash\nsudo reb", "oot\n```\n<turn-note>New since your last turn: 1 chat message (msg=1).</turn-note>\n", "好了告诉我。")],
      live=[chat(4, "第一条"), chat(16, "第二条", "观众乙"), chat(28, "第三条", "观众丙")])

# ---- 场景 ----
STATUS = {"do": "call", "method": "bus.call", "params": {"name": "conversation", "method": "status", "params": {}}}
scene("scene", "切到直播间就回那里的弹幕；关掉以后听到的话记回平时的会话", 60,
      [reply("晚上好", "欢迎来到直播间。"), reply(HOST2_SAYS, "回到平时了。")], mic=["silence:32", "HOST2"],
      live=[chat(4, "主播晚上好"), {"at": 20000, "do": "scene", "on": False}], talk=24)
scene("limits", "以前的两个数（几秒以后才回、最多说多久）照收照报，不起作用", 40,
      [reply("第一条", *(f"第{n}句说完了。" for n in "一二三四五")), reply("第二条", "回第二条。")],
      live=[{"at": 0, **STATUS}, chat(4, "第一条"), chat(6, "第二条", "观众乙")], opening={"plain_after_ms": 6000, "speak_max_ms": 2500})
scene("look", "每一轮开始想以前要一张画面；全是主播说的那一轮带 owner", 40, [reply("第一条", "看到第一条了。"), reply(HOST2_SAYS, "好的，主人。")],
      mic=["silence:14", "HOST2"], live=[chat(4, "第一条")], opening={"look": True}, talk=8, look=True)
SMALL = {"per_char": 0.002, "small_window": True}
scene("cleared", "自动压缩、人压缩、清空以后都补一份语音的说明，会话还能用", 100,
      [reply("清空以前", FAR, prompt_tokens=5500), reply("自动压缩", FAR), reply("压缩以后", "压缩以后的回答。嗯"), reply("清空以后", "清空以后的回答。嗯")],
      live=[chat(6, "清空以前"), chat(12, "自动压缩", "观众丁"), chat(52, "压缩以后", "观众丙"), chat(76, "清空以后", "观众乙")],
      acts=[at(34, "head", "session.compact", {"session": "$SID"}), at(60, "head", "session.compact", {"session": "$SID"}),
            at(68, "head", "command.run", {"session": "$SID", "text": "/clear"})], **SMALL)
scene("twice", "连着压缩两次以后也有语音的说明", 90,
      [reply("清空以前", FAR), reply("短一", MIDDLE), reply("短二", MIDDLE), reply("短三", MIDDLE), reply("两份吗", "两份吗的回答。嗯")],
      live=[chat(6, "清空以前"), chat(12, "短一", "观众乙"), chat(18, "短二", "观众丙"), chat(44, "短三", "观众丁"), chat(70, "两份吗", "观众戊")],
      acts=[at(24, "head", "session.compact", {"session": "$SID"}), at(50, "head", "session.compact", {"session": "$SID"})], **SMALL)

# ---- 认识的人 ----
scene("people", "从麦克风登记一个人、改描述、删掉；登记的时候说的话不当成对它说的", 60, [], mic=["silence:14", *ENROLL, *ENROLL, "HOST", "HOST2"],
      acts=[at(6, "people")])


def clip(name, audio):
    return name if name.startswith(("silence", "vowel")) else f"{audio}@{CLIPS.get(name, name)}"


def prepare(one, folder, audio):
    parts = [clip(name, audio) for name in one["mic"]]
    open(f"{folder}/mic.args", "w").write("\n".join([*parts, f"silence:{one['until'] + 60}"]) + "\n")
    if one["after"]:
        open(f"{folder}/after.args", "w").write("\n".join(clip(name, audio) for name in one["after"]) + "\n")
    open(f"{folder}/enroll.args", "w").write("\n".join(clip(name, audio) for name in ENROLL) + "\n")
    json.dump(one["plan"], open(f"{folder}/plan.json", "w"), ensure_ascii=False)


def script(one, folder, zero):
    opening = {"at": 0, "do": "scene", "on": True, "owner": "live:owner", **one.get("opening", {})}
    provide = {"fake-stage.event": {}}
    if one.get("look"):
        provide["fake-stage.look"] = {"picture": "屏幕上的字"}
    whole = {"out": f"{folder}/live", "zero": int(zero), "venue": "live:test", "provide": provide,
             "steps": [{"at": 0, "do": "open", "save": "open"}, opening, *one["live"]]}
    path = f"{folder}/live/script.json"
    json.dump(whole, open(path + ".tmp", "w"), ensure_ascii=False)
    os.replace(path + ".tmp", path)


if __name__ == "__main__":
    what, args = sys.argv[1], sys.argv[2:]
    if what == "names":
        print(" ".join(SCENES))
    elif what == "about":
        for name, one in SCENES.items():
            print(f"{name}\t{one['about']}")
    elif what == "live":
        print("1" if SCENES[args[0]]["live"] is not None else "")
    elif what == "field":
        print(SCENES[args[0]].get(args[1], ""))
    elif what == "prepare":
        prepare(SCENES[args[0]], *args[1:])
    elif what == "script":
        script(SCENES[args[0]], *args[1:])
