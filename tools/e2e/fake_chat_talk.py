# 假的 OpenAI 兼容对话服务（施工 LV-5，照 fake_chat.py 改的副本）：POST /v1/chat/completions 记下请求体，照「下一步怎么答」回。
#   python3 -I fake_chat_talk.py <端口> <日志> <控制文件>
# 控制文件是一个 JSON 列表，每来一个请求取走最前面的一项（取完写回去）；列表空了或者没有这个文件，回 DEFAULT。一项可以写：
#   {"chunks": ["好的，", "三点见。"], "delay": 0.0, "pause": 0.1}  流式回这几段字（delay 是开头等多久，pause 是段和段之间）
#   {"tool": "stay_silent"}                                       叫这件工具（没有参数）；请求里没给这件工具的当成空回答
#   {"tool": "say", "args": {"text": "…"}}                        叫这件工具，带这些参数（施工 LV-12）
#   {"chunks": ["…"], "tool": "say", "args": {…}}                 先流式回这几段字，再叫工具（施工 LV-12）
#   {"silent": true}                                              什么字都不回，直接结束
# 最后一条消息是工具结果的请求不取控制文件，回空的（工具说了结束这一轮的，核心本来就不该再来问）；不带工具的请求是核心的旁务
# （起标题），也不取控制文件。
import http.server, json, os, sys, threading, time

LOG = sys.argv[2]
PLAN = sys.argv[3]
DEFAULT = {"chunks": ["好的，", "三点见。", "明天", "再聊！"], "pause": 0.1}
LOCK = threading.Lock()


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
        after_tool = bool(messages) and messages[-1].get("role") == "tool"
        # 不带工具的是核心的旁务（起标题这类），不取控制文件，回一个固定的标题。
        if not offered:
            behavior = {"chunks": ["试用"], "side": True}
        elif after_tool:
            behavior = {"silent": True}
        else:
            behavior = next_behavior()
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
