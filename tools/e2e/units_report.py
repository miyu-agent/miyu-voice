# 施工 LV-43：并行处理、串行播放的端到端怎么看。照记录目录里的几样（假直播包收到的字幕事件、调过的方法、假模型收到的请求、
# 录音里量出来的一句句、会话日志）印：
#   - 字幕事件的时间线（round 带 seqs、saying、said、dropped），开轮的先后；
#   - 两个单位之间的空白：后一轮的头一个 saying 离前一轮最后一个完整播完的 said 多少毫秒，照间隔表该落在哪（前一轮说了 15 秒以上
#     2000～4000，不然 1000～2500；主人的轮回刚说完话的人是 200～600），落不进的标出来（不改判定）；
#   - 字幕先后：一段的 saying 有没有排在上一段的 said 前面；
#   - 同时在写的条数（会话日志里各条线 turn.started 到 turn.ended 的区间最多叠几层）、分叉了几条支线、主线里 venue.delivered 的几行；
#   - conversation.write 回 busy 的是第几条。
#   python3 -I units_report.py <记录目录> <数据根>
import datetime, glob, json, sys

d, home = sys.argv[1], sys.argv[2]


def lines(path):
    """一行一个 JSON 的文件；读不了的、不是 JSON 的行（量句子的脚本混进来的说明）跳过。"""
    out = []
    try:
        rows = open(path).read().splitlines()
    except OSError:
        return out
    for row in rows:
        try:
            out.append(json.loads(row))
        except ValueError:
            pass
    return out


events = []
for item in lines(d + "/live/received.jsonl"):
    events += item["params"].get("events", [])
print("=== caption events")
for e in events:
    extra = {k: v for k, v in e.items() if k not in ("kind", "at")}
    print(e["at"], e["kind"], json.dumps(extra, ensure_ascii=False)[:140])

rounds = []
for e in events:
    if e["kind"] == "round" and e["state"] == "started":
        rounds.append(e["round"])
print("=== rounds in the order they started:", [(r, next((e.get("seqs") for e in events if e["kind"] == "round" and e["round"] == r), None)) for r in rounds])
print("=== dropped:", [(e["seq"], e["why"]) for e in events if e["kind"] == "dropped"])

print("=== gaps between units (first saying of a round after the last finished said of the round before)")
spoken = {}
for e in events:
    if e["kind"] == "saying":
        spoken[e["round"]] = spoken.get(e["round"], 0) + e.get("duration_ms", 0)
played = [r for r in rounds if any(e["kind"] == "saying" and e["round"] == r for e in events)]
for prev, nxt in zip(played, played[1:]):
    said = [e["at"] for e in events if e["kind"] == "said" and e["round"] == prev]
    first = [e["at"] for e in events if e["kind"] == "saying" and e["round"] == nxt]
    if not said or not first:
        continue
    gap = first[0] - max(said)
    low, high = (2000, 4000) if spoken.get(prev, 0) >= 15000 else (1000, 2500)
    verdict = "in range" if low - 20 <= gap <= high + 20 else f"OUT OF {low}-{high}"
    print(f"round {prev} -> {nxt}: {gap} ms ({verdict}; round {prev} spoke {spoken.get(prev, 0)} ms)")

order_ok = True
open_round = None
for e in events:
    if e["kind"] == "saying":
        if open_round is not None and open_round != e["round"]:
            order_ok = False
            print(f"!! saying of round {e['round']} at {e['at']} while round {open_round} had not said its sentence")
        open_round = e["round"]
    elif e["kind"] == "said":
        open_round = None
print("=== every saying came after the said before it:", order_ok)

print("=== sentences in the recording")
heard = [s for s in lines(d + "/measure.json") if "start" in s]
for a, b in zip(heard, heard[1:] + [None]):
    gap = f"; next starts {round((b['start'] - a['end']) * 1000)} ms later" if b else ""
    print(f"{a['start']:.3f} - {a['end']:.3f} ({round((a['end'] - a['start']) * 1000)} ms){gap}")

print("=== sessions: lanes, turns at the same time, venue.delivered")
spans, lanes, delivered = [], 0, []
for f in sorted(glob.glob(home + "/root/sessions/*/0*.jsonl")):
    sid = f.split("/sessions/")[1].split("/")[0]
    started = {}
    for e in lines(f):
        k, b = e["kind"], e.get("body", {})
        at = datetime.datetime.fromisoformat(e["at"].replace("Z", "+00:00")).timestamp()
        if k == "session.created" and b.get("parent"):
            lanes += 1
        elif k == "turn.started":
            started[e.get("turn")] = at
        elif k == "turn.ended" and e.get("turn") in started:
            spans.append((started.pop(e["turn"]), at, sid[-6:]))
        elif k == "venue.delivered":
            delivered.append((round(at, 3), b.get("line", "")[-6:], b.get("turn"), b.get("to"), b.get("text")))
points = sorted([(s, 1) for s, _, _ in spans] + [(e, -1) for _, e, _ in spans])
now = most = 0
for _, step in points:
    now += step
    most = max(most, now)
print(f"lanes forked: {lanes}; turns: {len(spans)}; most turns at the same time: {most}")
for row in delivered:
    print("venue.delivered", json.dumps(row, ensure_ascii=False))

print("=== conversation.write answered busy")
n = 0
for c in lines(d + "/live/calls.jsonl"):
    p = c.get("params") or {}
    if c.get("method") == "bus.call" and p.get("method") == "write":
        n += 1
        err = c.get("error")
        if err:
            data = json.dumps(err.get("data"), ensure_ascii=False)[:160]
            print(f"write #{n} (seq {p['params'].get('seq')}, {p['params'].get('text')}): {err.get('reason')} data={data}")
print(f"writes: {n}")
