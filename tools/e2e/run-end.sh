#!/usr/bin/env bash
# AI 自己结束一场语音对话（施工 VO-51）对真核心：`miyu listen on` 开对话，假麦克风（SenseVoice 带的 zh.wav，前面垫 20 秒安静）
# 说一句，认成字交给语音会话，假模型调 end_conversation。看：工具在语音会话的工具面里；这一轮完了马上弹「对话结束」（没调的要等
# 30 秒追问窗口过完）；开始响 wake，结束不响（提示音记录里没有 off）。NO_TOOL=1：假模型照常回字、不调工具，作对照。
# 用装好的 miyu（MIYU_BIN，默认 PATH 里的），包的程序照 PROFILE（默认 debug）取；暂存目录要有 zh.wav、vi-cache/ 里语音输入的
# 模型（见 README），va-cache/ 有的拷进去、没有的助手自己下。不碰真麦克风、音箱，数据根、HOME 都在沙箱里。
set -u
S=${MIYU_VOICE_E2E:?set MIYU_VOICE_E2E to a scratch folder}
M=${MIYU_BIN:-miyu}
V=$(cd "$(dirname "$0")/../.." && pwd)
B=$V/target/${PROFILE:-debug}
export MIYU_HOME=$S/end-home HOME=$S/end-user XDG_RUNTIME_DIR=$S/end-run ALSA_CONFIG_PATH=/dev/null
export MIYU_VOICE_TEST_NOTICES=$S/notices.log MIYU_VOICE_TEST_CHIMES=$S/chimes.log
rm -rf $MIYU_HOME $HOME $S/end-pkg $S/chat.log $S/notices.log $S/chimes.log
mkdir -p $MIYU_HOME $HOME $XDG_RUNTIME_DIR; chmod 700 $XDG_RUNTIME_DIR
export MIYU_VOICE_TEST_MIC=$S/zh.wav MIYU_VOICE_TEST_MIC_LEAD=20
for id in voice-input say voice-assistant; do mkdir -p $S/end-pkg/$id/bin; cp $V/package/$id/package.toml $S/end-pkg/$id/; cp $B/miyu-$id $S/end-pkg/$id/bin/; done
[ -n "${NO_TOOL:-}" ] || export FAKE_CHAT_TOOL=end_conversation FAKE_CHAT_ARGS='{}'
python3 -I $V/tools/e2e/fake_chat.py 18942 $S/chat.log & FC=$!
$M core start >/dev/null 2>&1
# 核心的进程号：环境里的 MIYU_HOME 是这个沙箱的那一个（停的时候只按进程号停）。
CP=$(for p in /proc/[0-9]*; do tr '\0' '\n' < $p/environ 2>/dev/null | grep -qx "MIYU_HOME=$MIYU_HOME" && [ "$(basename "$(readlink $p/exe)")" = miyu ] && echo ${p#/proc/}; done 2>/dev/null | head -1)
echo "--- core pid: ${CP:-none}"
trap 'kill $FC 2>/dev/null; [ -n "$CP" ] && kill $CP 2>/dev/null; wait 2>/dev/null' EXIT
mkdir -p $MIYU_HOME/var/cache/voice-input $MIYU_HOME/var/cache/voice-assistant
cp -r $S/vi-cache/* $MIYU_HOME/var/cache/voice-input/
[ -d $S/va-cache ] && cp -r $S/va-cache/* $MIYU_HOME/var/cache/voice-assistant/
c() { $M config set "$@" >/dev/null || echo "config set $1 failed"; }
c providers.fake.base_url http://127.0.0.1:18942/v1; c providers.fake.driver openai-chat; c models.chat fake/fake-model
for id in voice-input say voice-assistant; do $M pkg install --yes $S/end-pkg/$id 2>&1 | tail -1; done
for i in $(seq 120); do [ -n "$(ls $MIYU_HOME/root/sessions 2>/dev/null)" ] && break; sleep 1; done
sleep 3
# 等语音输入在总线上登记了 stt 再开对话（假麦克风 20 秒以后才开口）。
for i in $(seq 15); do $M bus list 2>/dev/null | grep -q '^stt' && break; sleep 1; done
echo "--- bus: $($M bus list 2>&1 | grep '^stt\|^tts' | tr '\n' ' ')"
echo "--- miyu listen on: $($M listen on 2>&1)"
on=$(date +%s); heard=""; ended=""
for i in $(seq 75); do
  [ -z "$heard" ] && grep -q '在想\|Thinking' $S/notices.log 2>/dev/null && heard=$(date +%s)
  grep -q '"对话结束"\|Conversation ended' $S/notices.log 2>/dev/null && { ended=$(date +%s); break; }
  sleep 1
done
echo "--- heard at +$(( ${heard:-$on} - on )) s, conversation ended at +$(( ${ended:-$on} - on )) s after miyu listen on (+0 means never; the follow-up window alone is 30 s)"
echo "--- tools offered to the model: $(python3 -I -c "import json,sys; print([t for t in (json.loads(l)['tools'] for l in open(sys.argv[1])) if t][-1:])" $S/chat.log 2>&1)"
echo "--- notices"; cat $S/notices.log 2>/dev/null
echo "--- chimes (no off)"; cat $S/chimes.log 2>/dev/null
echo "--- tool results"; python3 -I -c "import json,sys,glob; [print(json.dumps(e['body'],ensure_ascii=False)[:200]) for f in glob.glob(sys.argv[1]+'/root/sessions/*/0*.jsonl') for e in map(json.loads,open(f)) if e['kind']=='tool.result']" $MIYU_HOME
$M ask 你好 >/dev/null 2>&1
echo "--- requests with tools: [voice session?, end_conversation offered?]"
python3 -I -c "import json,sys; [print(' ', ['spoken' in json.dumps(r['messages']), 'end_conversation' in r['tools']]) for r in map(json.loads, open(sys.argv[1])) if r['tools']]" $S/chat.log
echo "--- assistant stderr"; tail -5 $MIYU_HOME/var/log/voice-assistant/stderr 2>/dev/null
