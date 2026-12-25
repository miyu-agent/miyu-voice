#!/usr/bin/env bash
# 语音助手「一直在听」对真核心的端到端（施工 LV-5；规则换成 LV-91 的）：
#   run-talk.sh <场景>        跑一个场景，最后一行是 PASS 或者 FAIL，没过的退出码是 1
#   run-talk.sh list          有哪些场景、各看什么（写在 talk_scenes.py，判得对不对在 talk_check.py）
# 数据根是独立的（调用的一方设好 MIYU_HOME，并且是空的）。对话服务、合成服务是假的（fake_chat_talk.py、fake_tts_sine.py），「麦克风」是
# 拼好的 wav（MIYU_TALK_TEST_MIC），放出来的声音经 ALSA 的 file 插件写进管道，record_paced.py 照实时的速度读：不开麦、不出声、不连外网。
# 要直播间的场景另装假的直播包（tools/e2e/fake-live，程序是 target/<PROFILE>/examples/fake_live），它收到的字幕事件写进 live/received.jsonl。
# 要的环境变量：MIYU_VOICE_E2E（暂存目录，绝对路径）、MIYU_HOME（空的数据根）、TALK_AUDIO（一男一女的 16 kHz 单声道录音，片段的
# 时刻写死在 talk_scenes.py）、TALK_ASR（SenseVoice 模型目录）、TALK_VAD（silero_vad.onnx）、TALK_SPK
# （wespeaker_zh_cnceleb_resnet34.onnx）、TALK_KWS（唤醒词模型目录）。可选：MIYU_BIN（默认 PATH 里的 miyu）、PROFILE（debug）、
# CHAT_PORT、TTS_PORT。先编好：cargo build -p miyu-voice-assistant -p miyu-voice-input -p miyu-say --bins --example fake_live
set -u
E=$(cd "$(dirname "$0")" && pwd); V=$(cd "$E/../.." && pwd)
py() { python3 -B -I "$E/$1" "${@:2}"; }
SC=${1:-list}
[ "$SC" = list ] && { py talk_scenes.py about; exit; }
case " $(py talk_scenes.py names) " in *" $SC "*) ;; *) echo "no such scene: $SC (run-talk.sh list)" >&2; exit 2;; esac
S=${MIYU_VOICE_E2E:?set MIYU_VOICE_E2E to an absolute scratch folder}
: "${MIYU_HOME:?set MIYU_HOME to an empty data root}"
case "$S" in /*) ;; *) echo "MIYU_VOICE_E2E must be absolute" >&2; exit 2;; esac
[ -z "$(ls -A "$MIYU_HOME" 2>/dev/null)" ] || { echo "MIYU_HOME is not empty: $MIYU_HOME" >&2; exit 2; }
SRC=${TALK_AUDIO:?}; ASR=${TALK_ASR:?}; VAD=${TALK_VAD:?}; SPK=${TALK_SPK:?}; KWS=${TALK_KWS:?}
M=${MIYU_BIN:-miyu}; P=${PROFILE:-debug}; CHAT=${CHAT_PORT:-18971}; TTS=${TTS_PORT:-18972}
LIVE=$(py talk_scenes.py live $SC)
D=$S/$SC
rm -rf -- "$D"; mkdir -p "$D/pkg" "$D/live"; mkfifo "$D/out.fifo"
# 放后台的直接起 python3，记下的才是它自己的 pid（经函数起的是外层的 shell）。
PIDS=()
say() { echo "[$(date +%H:%M:%S.%3N)] $*"; }
stop_all() {
  $M core stop >/dev/null 2>&1
  for pid in "${PIDS[@]}"; do kill "$pid" 2>/dev/null; done
  wait 2>/dev/null
}
trap stop_all EXIT
for port in $CHAT $TTS; do
  python3 -I -c "import socket,sys; s=socket.socket(); s.bind(('127.0.0.1', int(sys.argv[1])))" $port || { say "port $port is taken"; exit 1; }
done

# 喂的声音、登记用的声音、中途叠进去的第二段。
py talk_scenes.py prepare $SC $D "$SRC" || exit 1
mix() { mapfile -t parts < "$D/$1.args"; py talk_mic.py $D/$1.wav "${parts[@]}" > $D/$1.json || exit 1; }
mix mic; mix enroll
export MIYU_TALK_TEST_MIC=$D/mic.wav
[ -f $D/after.args ] && { mix after; export MIYU_TALK_TEST_MIC_AFTER=$D/after.wav MIYU_TALK_TEST_MIC_CUE=$D/cue; }

# 先经 plug 转成 16 位整数再写：file 插件写 wav 头时不分整数和浮点（32 位浮点的头里也写成 PCM），量不准音量。
printf 'pcm.!default {\n    type plug\n    slave { pcm "rec"; format S16_LE }\n}\npcm.rec {\n    type file\n    slave.pcm { type null }\n    file "%s"\n    format wav\n}\n' $D/out.fifo > $D/alsa.conf
export ALSA_CONFIG_PATH=$D/alsa.conf
# 假直播包起来以后才读脚本（装它的时候已经写好），环境变量要在核心起来以前设好（扩展照核心的环境起）。
export FAKE_LIVE_SCRIPT=$D/live/script.json
python3 -B -I $E/record_paced.py $D/out.fifo $D > $D/record.log 2>&1 & PIDS+=($!)
python3 -B -I $E/fake_chat_talk.py $CHAT $D/chat.log $D/plan.json & PIDS+=($!)
PER_CHAR=$(py talk_scenes.py field $SC per_char)
TTS_FAIL=$(py talk_scenes.py field $SC tts_fail) TTS_DELAY=$(py talk_scenes.py field $SC tts_delay) python3 -B -I $E/fake_tts_sine.py $TTS $D/tts.log ${PER_CHAR:-0.15} & PIDS+=($!)
$M core > $D/core.log 2>&1 & PIDS+=($!)
for _ in $(seq 100); do $M core status >/dev/null 2>&1 && break; sleep 0.2; done
say "core: $($M core status --format json)"
c() { $M config set "$@" >/dev/null 2>>$D/config.err || say "config set $1 failed"; }
c providers.fake.base_url http://127.0.0.1:$CHAT/v1; c providers.fake.driver openai-chat; c models.chat fake/fake-model
# 要压得了会话的两个场景：假模型的窗口写小、压缩线 20%（压完留的尾巴短于上下文），不提前压好。
if [ -n "$(py talk_scenes.py field $SC small_window)" ]; then
  c providers.fake.models.fake-model.window 20000; c providers.fake.models.fake-model.max_output 1000; c compaction.line 20; c compaction.prepare false
fi

# 模型拷进各个包的缓存目录（下载的那一路不走）：写下「装好了」的记号。
place() { mkdir -p "$1"; cp --reflink=auto "${@:2}" "$1/"; touch "$1/.done"; }
place $MIYU_HOME/var/cache/voice-input/sense-voice-int8-2024-07-17 $ASR/model.int8.onnx $ASR/tokens.txt
place $MIYU_HOME/var/cache/voice-assistant/silero-vad "$VAD"
place $MIYU_HOME/var/cache/voice-assistant/wespeaker-zh-cnceleb-resnet34 "$SPK"
KW=epoch-12-avg-2-chunk-16-left-64.int8.onnx
place $MIYU_HOME/var/cache/voice-assistant/kws-zipformer-wenetspeech-3.3M-2024-01-01 $KWS/encoder-$KW $KWS/decoder-$KW $KWS/joiner-$KW $KWS/tokens.txt
for id in voice-input say voice-assistant; do
  mkdir -p $D/pkg/$id/bin; cp $V/package/$id/package.toml $D/pkg/$id/; cp $V/target/$P/miyu-$id $D/pkg/$id/bin/
  [ -d $V/package/$id/page ] && cp -r $V/package/$id/page $D/pkg/$id/
done
for id in voice-input say; do $M pkg install --yes $D/pkg/$id 2>&1 | tail -1; done
c say.engine openai; c say.openai.base_url http://127.0.0.1:$TTS/v1; c say.openai.model fake-tts
$M pkg install --yes $D/pkg/voice-assistant 2>&1 | tail -1
c voice-assistant.listening always
# 报「running: true」的时候引擎已经起来、马上开始喂：喂的起点不晚于这一刻。
for _ in $(seq 100); do $M listen status 2>/dev/null | grep -q "running: true" && break; sleep 0.2; done
T0=$(date +%s.%N); echo "$T0" > $D/zero
say "enroll: $($M listen enroll 阿明 --owner --wav $D/enroll.wav 2>&1)"
if [ -n "$LIVE" ]; then
  py talk_scenes.py script $SC $D "$(python3 -I -c "import sys; print(int(float(sys.argv[1]) * 1000))" $T0)"
  mkdir -p $D/pkg/fake-live/bin; cp $E/fake-live/package.toml $D/pkg/fake-live/; cp $V/target/$P/examples/fake_live $D/pkg/fake-live/bin/fake-live
  $M pkg install --yes $D/pkg/fake-live 2>&1 | tail -1
fi

py talk_drive.py $SC $D $MIYU_HOME $M $T0
$M listen status > $D/status.txt 2>&1
py talk_measure.py $D/frames.tsv > $D/measure.json 2>&1
echo "--- stderr of the voice assistant"; tail -5 $MIYU_HOME/var/log/voice-assistant/stderr 2>/dev/null
py talk_check.py $SC $D $MIYU_HOME
