# 拼一个测试用的「麦克风」文件（施工 LV-5）：16 kHz 单声道 16 位的 wav，照参数的先后接起来。
#   python3 -I talk_mic.py <输出.wav> <一段> <一段> …
# 一段写成 silence:<秒>，或者 <16 kHz 单声道 wav>@<起>-<止>（秒；不写 @ 的取整个文件）。
# 每一段在输出里从第几秒开始、到第几秒，印成一行 JSON（{"item", "start", "end"}），端到端脚本拿它算喂进去的时刻。
import json, sys, wave

RATE = 16000


def read(spec):
    path, _, span = spec.partition("@")
    with wave.open(path, "rb") as w:
        if w.getframerate() != RATE or w.getnchannels() != 1 or w.getsampwidth() != 2:
            sys.exit(f"{path}: need a 16 kHz mono 16-bit wav")
        if span:
            start, end = (float(x) for x in span.split("-"))
            w.setpos(int(start * RATE))
            return w.readframes(int((end - start) * RATE))
        return w.readframes(w.getnframes())


out = bytearray()
for item in sys.argv[2:]:
    begin = len(out) / 2 / RATE
    if item.startswith("silence:"):
        out += b"\0\0" * int(float(item.split(":", 1)[1]) * RATE)
    else:
        out += read(item)
    print(json.dumps({"item": item, "start": round(begin, 3), "end": round(len(out) / 2 / RATE, 3)}, ensure_ascii=False))
with wave.open(sys.argv[1], "wb") as w:
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(RATE)
    w.writeframes(bytes(out))
