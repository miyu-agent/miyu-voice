# run-talk.sh 的一场里中途做的事：照 talk_scenes.py 的 `acts` 和 `talk`，到了时刻、或者第几句开播以后做，做完记进 acts.jsonl。
#   python3 -I talk_drive.py <场景> <记录目录> <数据根> <miyu> <零点（Unix 秒）>
# 做的事：cue（写下记号文件，叠进第二段麦克风）、press（不带参数的 miyu listen）、stop、on、head（主人的头调核心的一个方法，
# `$SID` 换成直播会话的编号）、people（登记、改、删一个人）。做完等到场景的 `until`。
import json, os, re, subprocess, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from talk_scenes import SCENES

name, folder, home, miyu, zero = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], float(sys.argv[5])
HERE = os.path.dirname(os.path.abspath(__file__))
TALK = f"{home}/var/lib/voice-assistant/talk.log"


def note(act, **more):
    line = {"at": round(time.time() * 1000), "act": act, **more}
    print(json.dumps(line, ensure_ascii=False)[:400], flush=True)
    with open(f"{folder}/acts.jsonl", "a") as f:
        f.write(json.dumps(line, ensure_ascii=False) + "\n")


def until(second):
    time.sleep(max(0.0, zero + second - time.time()))


def head(method, params):
    env = dict(os.environ, HEAD_FULL="1")
    run = subprocess.run([sys.executable, "-I", f"{HERE}/head.py", home, f"{method} {json.dumps(params, ensure_ascii=False)}"],
                         capture_output=True, text=True, env=env, check=False)
    _, _, answer = run.stdout.strip().partition(" ")
    try:
        return json.loads(answer)
    except ValueError:
        return {"unreadable": (run.stdout + run.stderr)[-300:]}


def ours(method, params):
    return head("package.call", {"package": "voice-assistant", "method": method, "params": params})


def session():
    for line in open(f"{folder}/live/calls.jsonl"):
        call = json.loads(line)
        if call.get("method") == "venue.session" and call.get("result"):
            return call["result"]["session"]
    return ""


def listen(*args):
    asked = round(time.time() * 1000)
    out = subprocess.run([miyu, "listen", *args], capture_output=True, text=True, check=False).stdout.strip()
    note("listen " + " ".join(args) if args else "press", asked=asked, out=out[-200:],
         address=ours("conversation.status", {}).get("address"))


def people():
    note("enroll", answer=ours("people.enroll.start", {"name": "小林", "note": "常来连麦的朋友", "owner": True}))
    for _ in range(75):
        status = ours("people.enroll.status", {})
        note("status", answer=status)
        if status.get("state") in ("done", "failed"):
            break
        time.sleep(1)
    listed = ours("people.list", {}).get("people", [])
    note("list", people=listed)
    one = next((person["id"] for person in listed if person["name"] == "小林"), "")
    ours("people.update", {"id": one, "note": "主播的朋友，周末常来"})
    note("updated", people=ours("people.list", {}).get("people", []))
    ours("people.remove", {"id": one})
    note("removed", people=ours("people.list", {}).get("people", []))


def do(what, *args):
    if what == "cue":
        open(f"{folder}/cue", "w").close()
        note("cue")
    elif what == "press":
        listen()
    elif what in ("stop", "on"):
        listen(what)
    elif what == "head":
        params = json.loads(json.dumps(args[1]).replace("$SID", session()))
        asked = round(time.time() * 1000)
        note(args[0], asked=asked, answer=head(args[0], params))
    elif what == "people":
        people()


def sayings():
    """每一句开播的时刻（Unix 秒）。"""
    try:
        text = open(TALK, encoding="utf-8", errors="replace").read()
    except OSError:
        return []
    return [int(at) / 1000 for at in re.findall(r'"at":(\d+),"entry":"Saying', text)]


scene = SCENES[name]
acts = list(scene["acts"])
if scene["talk"] is not None:
    acts.insert(0, {"at": scene["talk"], "act": ["on"]})
for act in acts:
    if "at" in act:
        until(act["at"])
    else:
        while len(said := sayings()) < act["saying"] and time.time() < zero + scene["until"]:
            time.sleep(0.05)
        if len(said) < act["saying"]:
            note("never", waited=act)
            continue
        time.sleep(max(0.0, said[act["saying"] - 1] + act["plus"] - time.time()))
    do(*act["act"])
until(scene["until"])
