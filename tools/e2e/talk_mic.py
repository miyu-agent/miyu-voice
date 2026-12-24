# 拼一个测试用的「麦克风」文件（施工 LV-5）：16 kHz 单声道 16 位的 wav，照参数的先后接起来。
#   python3 -I talk_mic.py <输出.wav> <一段> <一段> …
# 一段写成 silence:<秒>；vowel:<秒>（合成的一声「诶」）；或者 <16 kHz 单声道 wav>@<起>-<止>（秒；不写 @ 的取整个文件）。
# 每一段在输出里从第几秒开始、到第几秒，印成一行 JSON（{"item", "start", "end"}），端到端脚本拿它算喂进去的时刻。
import array, json, math, sys, wave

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



def vowel(seconds):
    """合成的一声「诶」：160 Hz 的脉冲，中间稍稍扬起，过三个共振峰。要够响：AI 出声的时候，轻的会被回声消除压掉。"""
    count, now = int(seconds * RATE), 0.0
    wave_ = [0.0] * count
    while now < seconds:
        wave_[int(now * RATE)] += 1.0
        now += 1 / (160 * (1 + 0.12 * math.sin(math.pi * now / seconds)))
    for formant, width in ((530, 80), (1840, 120), (2480, 160)):
        r = math.exp(-math.pi * width / RATE)
        a, b, last, older = 2 * r * math.cos(2 * math.pi * formant / RATE), -r * r, 0.0, 0.0
        for i in range(count):
            wave_[i] += a * last + b * older
            last, older = wave_[i], last
    peak, ramp = max(map(abs, wave_)), int(0.015 * RATE)
    return array.array("h", [int(32767 * 0.9 * v / peak * min(1, i / ramp, (count - i) / ramp)) for i, v in enumerate(wave_)]).tobytes()


out = bytearray()
for item in sys.argv[2:]:
    begin = len(out) / 2 / RATE
    if item.startswith("silence:"):
        out += b"\0\0" * int(float(item.split(":", 1)[1]) * RATE)
    elif item.startswith("vowel:"):
        out += vowel(float(item.split(":", 1)[1]))
    else:
        out += read(item)
    print(json.dumps({"item": item, "start": round(begin, 3), "end": round(len(out) / 2 / RATE, 3)}, ensure_ascii=False))
with wave.open(sys.argv[1], "wb") as w:
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(RATE)
    w.writeframes(bytes(out))
