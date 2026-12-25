# 假的 OpenAI 兼容合成服务（施工 LV-5，照 fake_tts.py 改的副本）：POST /v1/audio/speech 记下请求体，回一段正弦波 wav
# （16 kHz 单声道 16 位，幅度 0.5），时长和字数成正比，好在录下来的声音里量每一句的起止和音量。
#   python3 -I fake_tts_sine.py <端口> <日志> [每个字几秒，默认 0.15]
# 第 n 个请求（从 0 数）的频率是 400 + 100 × (n mod 5) 赫兹，相邻两句频率不同，连着播也分得开；日志里记着每一句用的频率。
import http.server, json, math, os, struct, sys, threading, time

LOG = sys.argv[2]
PER_CHAR = float(sys.argv[3]) if len(sys.argv) > 3 else 0.15
RATE = 16000
LOCK = threading.Lock()
COUNT = [0]


def wav(seconds, freq):
    n = int(RATE * seconds)
    frames = bytearray()
    for i in range(n):
        frames += struct.pack("<h", int(16384 * math.sin(2 * math.pi * freq * i / RATE)))
    data = bytes(frames)
    return b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 1, 1, RATE, RATE * 2, 2, 16) + b"data" + struct.pack("<I", len(data)) + data


class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        text = body.get("input", "")
        chars = sum(1 for c in text if not c.isspace())
        seconds = max(0.5, round(chars * PER_CHAR, 2))
        with LOCK:
            n = COUNT[0]
            COUNT[0] += 1
        freq = 400 + 100 * (n % 5)
        with LOCK, open(LOG, "a") as f:
            f.write(json.dumps({"t": round(time.time(), 3), "n": n, "freq": freq, "seconds": seconds,
                                "path": self.path, "body": body}, ensure_ascii=False) + "\n")
        time.sleep(float(os.environ.get("TTS_DELAY") or 0))
        # TTS_FAIL=n：第 n 个请求（从 0 数）出错（施工 LV-91）。
        if str(n) == os.environ.get("TTS_FAIL"):
            self.send_response(500)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        out = wav(seconds, freq)
        self.send_response(200)
        self.send_header("Content-Type", "audio/wav")
        self.send_header("Content-Length", str(len(out)))
        self.end_headers()
        self.wfile.write(out)

    def log_message(self, *a):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
