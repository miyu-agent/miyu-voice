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
# 最后一条消息是工具结果（或者工具结果后面只跟着当前情况那一句）的请求不取控制文件，回空的（工具说了结束这一轮的，核心本来就不该再来问；带 again 的照它接着叫）；
# 不带工具的请求是核心的旁务（起标题），也不取控制文件。
import http.server, json, os, sys, threading, time

LOG = sys.argv[2]
PLAN = sys.argv[3]
DEFAULT = {"chunks": ["好的，", "三点见。", "明天", "再聊！"], "pause": 0.1}
LOCK = threading.Lock()
# 带 again 的那一项：还要接着叫几次（施工 LV-19）。
AGAIN = {"behavior": None, "left": 0}


def next_behavior():
    with LOCK:
        try:
            with open(PLAN) as f:
                plan = json.load(f)
        except (OSError, ValueError):
            plan = []
        if not plan:
            return DEFAULT
        first = plan.pop(0)
        with open(PLAN + ".tmp", "w") as f:
            json.dump(plan, f, ensure_ascii=False)
        os.replace(PLAN + ".tmp", PLAN)
        return first


def after_tool_result(messages):
    """最后一条是工具结果；或者工具结果后面只跟着当前情况那一句（`tail` 接在每次请求的最末尾，是一条不带 `[msg=` 的 user）。"""
    if not messages:
        return False
    if messages[-1].get("role") == "tool":
        return True
    if len(messages) < 2 or messages[-2].get("role") != "tool" or messages[-1].get("role") != "user":
        return False
    content = messages[-1].get("content")
    if isinstance(content, list):
        content = "".join(part.get("text", "") for part in content if isinstance(part, dict))
    return "[msg=" not in str(content)


def sse(handler, chunk):
    handler.wfile.write(("data: " + json.dumps(chunk, ensure_ascii=False) + "\n\n").encode())
    handler.wfile.flush()


def chunk(delta, finish=None):
    out = {"id": "c1", "object": "chat.completion.chunk", "model": "fake",
           "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}
    if finish:
        out["usage"] = {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}
    return out


class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        messages = body.get("messages") or []
        offered = [t["function"]["name"] for t in body.get("tools") or []]
        after_tool = after_tool_result(messages)
        # 不带工具的是核心的旁务（起标题这类），不取控制文件，回一个固定的标题。
        if not offered:
            behavior = {"chunks": ["试用"], "side": True}
        elif after_tool:
            with LOCK:
                if AGAIN["left"] > 0:
                    AGAIN["left"] -= 1
                    behavior = dict(AGAIN["behavior"], again_left=AGAIN["left"])
                else:
                    behavior = {"silent": True}
        else:
            behavior = next_behavior()
            with LOCK:
                AGAIN["behavior"] = behavior if behavior.get("again") else None
                AGAIN["left"] = int(behavior.get("again", 0))
        with LOCK, open(LOG, "a") as f:
            f.write(json.dumps({"t": round(time.time(), 3), "path": self.path, "messages": messages,
                                "tools": offered, "behavior": behavior}, ensure_ascii=False) + "\n")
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
            sse(self, chunk({}, "tool_calls"))
        else:
            for piece in behavior.get("chunks", []) if not behavior.get("silent") else []:
                sse(self, chunk({"content": piece}))
                time.sleep(float(behavior.get("pause", 0.1)))
            sse(self, chunk({}, "stop"))
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()

    def log_message(self, *a):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
