# 假的 OpenAI 兼容对话服务（施工 LV-5，照 fake_chat.py 改的副本）：POST /v1/chat/completions 记下请求体，照「下一步怎么答」回。
#   python3 -I fake_chat_talk.py <端口> <日志> <控制文件>
# 控制文件是一个 JSON 列表，每来一个请求取走最前面的一项（取完写回去）；列表空了或者没有这个文件，回 DEFAULT。一项可以写：
#   {"chunks": ["好的，", "三点见。"], "delay": 0.0, "pause": 0.1}  流式回这几段字（delay 是开头等多久，pause 是段和段之间）
#   {"tool": "stay_silent"}                                       叫这件工具（没有参数）；请求里没给这件工具的当成空回答
#   {"tool": "say", "args": {"text": "…"}}                        叫这件工具，带这些参数（施工 LV-12）
#   {"chunks": ["…"], "tool": "say", "args": {…}}                 先流式回这几段字，再叫工具（施工 LV-12）
#   {"silent": true}                                              什么字都不回，直接结束
#   {"tool": "history", "args": {…}, "again": 9}                   叫这件工具；之后最后一条是工具结果的请求，照样再叫它，最多 9 次
#                                                                 （施工 LV-19：一轮光调工具、不说话）；下一个不是工具结果的请求就不再接着叫
#   "hold": 0.3                                                   叫工具时，交出工具调用以后等这么久再结束这次回答（模拟流式写参数）
#   "match": "第二条"                                              只给「这一轮的那几行」（当前情况里写的那几条 msg 所在的行；没有这一句的是
#                                                                 最后一条带 [msg= 的人话加上最后一条人话）里含这几个字的请求用；不写
#                                                                 match 的照旧给最早来的请求
#   "status": 500, "times": 9                                      不回字，回这个 HTTP 状态；这一项用 times 次才拿走（不写是一次）
#   "again_delay": 2                                              带 again 的：之后每次接着叫以前等这么久（秒）
#   "prompt_tokens": 4500                                          施工 LV-53：结尾报的用量里输入算这么多（不写是 10）；用来让下一轮到压缩线
#   "then": {"chunks": ["…"]}                                     带 again 的：叫完了以后（最后一次工具结果之后）照这一项回字，不写的回空；
#                                                                 施工 LV-42 起不带 again 也行（叫一次工具，结果回来以后照它回字）
# 最后一条消息是工具结果（或者工具结果后面只跟着当前情况那一句）的请求不取控制文件，回空的（工具说了结束这一轮的，核心本来就不该再来问；带 again 的照它接着叫）；
# 不带工具的请求是核心的旁务（起标题），也不取控制文件。几条线同时在问时，带 again 的那一项照它的 match 认是哪一条线的。
import http.server, json, os, re, sys, threading, time

LOG = sys.argv[2]
PLAN = sys.argv[3]
DEFAULT = {"chunks": ["好的，", "三点见。", "明天", "再聊！"], "pause": 0.1}
LOCK = threading.Lock()
# 带 again 的那几项：还要接着叫几次（施工 LV-19；LV-43 起几条线可能同时在叫，照 match 分开记）。
AGAINS = []


def text_of(message):
    content = message.get("content")
    if isinstance(content, list):
        content = "".join(part.get("text", "") for part in content if isinstance(part, dict))
    return str(content or "")


def current_lines(messages):
    """这一轮的那几行：最后一条人话里有当前情况（turn-note）的，是它写的那几条 msg 所在的行；没有的（外面开的一轮、省掉了编号的）
    是最后一条带 [msg= 的人话加上最后一条人话。"""
    users = [text_of(m) for m in messages if m.get("role") == "user"]
    last = users[-1] if users else ""
    if "<turn-note>" in last:
        block = last.rsplit("<turn-note>", 1)[1].split("</turn-note>", 1)[0]
        # 新来的几条，和上一次没说完、再交的几条。
        listed = " ".join(one for one in block.split(". ") if one.startswith(("New since", "Your unfinished reply was to")))
        # 弹幕的编号后面可能跟着来了多久：`msg=101 sent 76 s ago`。
        ids = [one.split()[0] for group in re.findall(r"\(msg=([^)]*)\)", listed) for one in group.split(",") if one.strip()]
        rows = [row for u in users for row in u.splitlines() if any(f"[msg={i}]" in row for i in ids)]
        if rows:
            return "\n".join(rows)
    with_msg = [u for u in users if "[msg=" in u]
    lines = (with_msg or users or [""])[-1]
    return lines if lines == last else lines + "\n" + last


def next_behavior(lines):
    with LOCK:
        try:
            with open(PLAN) as f:
                plan = json.load(f)
        except (OSError, ValueError):
            plan = []
        pick = None
        for i, item in enumerate(plan):
            match = item.get("match")
            if match is None or match in lines:
                pick = i
                break
        if pick is None:
            return DEFAULT
        # "times"：这一项用这么多次才拿走（施工 LV-91：连着出错）。
        first = plan[pick] if plan[pick].get("times", 1) > 1 else plan.pop(pick)
        if first.get("times", 1) > 1:
            first["times"] -= 1
        with open(PLAN + ".tmp", "w") as f:
            json.dump(plan, f, ensure_ascii=False)
        os.replace(PLAN + ".tmp", PLAN)
        return first


def planned(lines):
    """控制文件里有没有专门给这几行的一项。"""
    with LOCK:
        try:
            with open(PLAN) as f:
                return any(item.get("match") and item["match"] in lines for item in json.load(f))
        except (OSError, ValueError):
            return False


def after_tool_result(messages, fresh):
    """最后一条是工具结果，或者工具结果后面只跟着当前情况那一句、并进这一轮的一句话（施工 LV-91：`fresh` 说控制文件里另有一项给后面
    的那几行，是打断以后新开的一轮）。"""
    since = []
    for message in reversed(messages):
        if message.get("role") == "assistant":
            break
        since.append(message)
    if not any(message.get("role") == "tool" for message in since):
        return False
    return since[0].get("role") == "tool" or "[msg=" not in text_of(since[0]) or not fresh


def sse(handler, chunk):
    handler.wfile.write(("data: " + json.dumps(chunk, ensure_ascii=False) + "\n\n").encode())
    handler.wfile.flush()


def chunk(delta, finish=None, prompt=10):
    out = {"id": "c1", "object": "chat.completion.chunk", "model": "fake",
           "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}
    if finish:
        out["usage"] = {"prompt_tokens": prompt, "completion_tokens": 5, "total_tokens": prompt + 5}
    return out


class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        messages = body.get("messages") or []
        offered = [t["function"]["name"] for t in body.get("tools") or []]
        after_tool = after_tool_result(messages, body.get("messages") and planned(current_lines(messages)))
        # 不带工具的是核心的旁务（起标题这类），不取控制文件，回一个固定的标题。
        if not offered:
            behavior = {"chunks": ["试用"], "side": True}
        elif after_tool:
            whole = "".join(text_of(m) for m in messages if m.get("role") == "user")
            with LOCK:
                entry = next((a for a in AGAINS if a["match"] and a["match"] in whole), None) \
                    or next((a for a in AGAINS if not a["match"]), None)
                if entry and entry["left"] > 0:
                    entry["left"] -= 1
                    behavior = dict(entry["behavior"], again_left=entry["left"],
                                    delay=entry["behavior"].get("again_delay", 0), chunks=[])
                elif entry and entry["behavior"].get("then"):
                    behavior = dict(entry["behavior"]["then"])
                    AGAINS.remove(entry)
                else:
                    behavior = {"silent": True}
                    if entry:
                        AGAINS.remove(entry)
        else:
            behavior = next_behavior(current_lines(messages))
            # 施工 LV-42：只写 then、不写 again 的（叫一次工具，工具结果回来以后照 then 回字）也记下。
            if behavior.get("again") or behavior.get("then"):
                with LOCK:
                    match = behavior.get("match") or ""
                    AGAINS[:] = [a for a in AGAINS if a["match"] != match]
                    AGAINS.append({"match": match, "behavior": behavior, "left": int(behavior.get("again", 0))})
        with LOCK, open(LOG, "a") as f:
            f.write(json.dumps({"t": round(time.time(), 3), "path": self.path, "messages": messages,
                                "tools": offered, "behavior": behavior}, ensure_ascii=False) + "\n")
        if behavior.get("status"):
            self.send_response(int(behavior["status"]))
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        time.sleep(float(behavior.get("delay", 0)))
        tool = behavior.get("tool")
        if tool and tool in offered:
            for piece in behavior.get("chunks", []):
                sse(self, chunk({"content": piece}))
                time.sleep(float(behavior.get("pause", 0.1)))
            call = {"index": 0, "id": f"call_{int(time.time() * 1000)}", "type": "function",
                    "function": {"name": tool, "arguments": json.dumps(behavior.get("args", {}), ensure_ascii=False)}}
            sse(self, chunk({"tool_calls": [call]}))
            time.sleep(float(behavior.get("hold", 0)))
            sse(self, chunk({}, "tool_calls", int(behavior.get("prompt_tokens", 10))))
        else:
            for piece in behavior.get("chunks", []) if not behavior.get("silent") else []:
                sse(self, chunk({"content": piece}))
                time.sleep(float(behavior.get("pause", 0.1)))
            sse(self, chunk({}, "stop", int(behavior.get("prompt_tokens", 10))))
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()

    def log_message(self, *a):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
