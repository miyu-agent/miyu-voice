# 量录下来的声音（施工 LV-5）：读 record_paced.py 写的 frames.tsv，找出一句句正弦波（假的合成服务回的），印每一句的起止、
# 频率、音量，句和句之间的空隙，以及一句里音量压低（低于这一句开头音量的 0.6 倍）的地方：压了多少、多久以后恢复或者停了。
#   python3 -I talk_measure.py <frames.tsv>
# 一行一句 JSON，最后一行是汇总。时刻是 Unix 秒（放出来的时刻），和会话、假服务的日志同一个钟。
import json, statistics, sys

LOUD = 0.02  # 均方根高过它算有声音（正弦波幅度 0.5 的均方根约 0.35，压到四分之一约 0.09）
JUMP = 60  # 频率跳过这么多赫兹算换了一句

rows = []
for line in open(sys.argv[1]):
    t, rms, zc = line.split("\t")[:3]
    rows.append((float(t), float(rms), int(zc)))


def freq(i):
    window = rows[max(0, i - 2): i + 2]
    return sum(r[2] for r in window) / 2 / (0.01 * len(window))


segments = []
current = None
for i, (t, rms, _) in enumerate(rows):
    loud = rms > LOUD and (i == 0 or t - rows[i - 1][0] < 0.05)
    f = freq(i) if rms > LOUD else 0
    if current and loud and abs(f - current["f"]) > JUMP:
        # 频率变了要连着 3 格才算换句（过零数在压低、停下的边上会抖）。
        ahead = [freq(j) for j in range(i, min(i + 3, len(rows))) if rows[j][1] > LOUD]
        if len(ahead) == 3 and all(abs(x - current["f"]) > JUMP for x in ahead):
            segments.append(current)
            current = None
    if loud:
        if current is None:
            current = {"start": t, "frames": [], "f": f}
        current["frames"].append((t, rms))
        current["end"] = t + 0.01
        fs = [freq(j) for j in range(i - len(current["frames"]) + 1, i + 1)]
        current["f"] = statistics.median(fs[-20:])
    elif current:
        segments.append(current)
        current = None
if current:
    segments.append(current)

out = []
for s in segments:
    if s["end"] - s["start"] < 0.05:
        continue
    levels = [r for _, r in s["frames"]]
    head = statistics.median(levels[: min(10, len(levels))])
    item = {"start": round(s["start"], 3), "end": round(s["end"], 3), "ms": round((s["end"] - s["start"]) * 1000),
            "hz": round(s["f"]), "rms": round(head, 3)}
    ducked = [(t, r) for t, r in s["frames"] if r < 0.6 * head]
    # 一句末尾那一格常常只有半格的声音：至少连着 3 格（30 毫秒）低下去才算压低。
    if len(ducked) >= 3:
        first = ducked[0][0]
        low = statistics.median([r for _, r in ducked])
        back = [t for t, r in s["frames"] if t > first and r > 0.8 * head]
        item["duck"] = {"at": round(first, 3), "ratio": round(low / head, 3), "frames": len(ducked)}
        if back:
            item["duck"]["back_after_ms"] = round((back[0] - first) * 1000)
        else:
            item["duck"]["stopped_after_ms"] = round((s["end"] - first) * 1000)
    out.append(item)
    print(json.dumps(item))
gaps = [round((b["start"] - a["end"]) * 1000) for a, b in zip(out, out[1:])]
print(json.dumps({"sentences": len(out), "gaps_ms": gaps}))
