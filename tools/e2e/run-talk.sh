#!/usr/bin/env bash
# 对话引擎对真核心的端到端（施工 LV-5；LV-55 起引擎在语音助手 voice-assistant 里，原来在试用包），照 run-turn.sh 搭：独立的数据根（调用的一方设好 MIYU_HOME，并且是空的）、
# 假的对话服务（fake_chat_talk.py，控制文件定每一轮怎么答）、假的合成服务（fake_tts_sine.py，回正弦波），把 voice-input、
# say、voice-assistant 三个包从目录装进去（语音助手照「一直在听」）。引擎的「麦克风」是拼好的 wav（MIYU_TALK_TEST_MIC，talk_mic.py 拼），放出来的声音经
# ALSA 的 file 插件写进管道，record_paced.py 照实时的速度读、每 10 毫秒量一次（同 gap.sh 的办法），talk_measure.py 找出一句句。
#   run-talk.sh roundtrip|duck|blip|stop|unsure|scene|paid|readout|saytool|saytext|banned|pace|runaway|aside|cap|people|
#               parallel|lanes|silent|stopall|ownerlane|longtask|longsilent|resume|resumeowner|typed|report|cleared|twice|
#               press|strict|giveway|recall|correct|look|leak|both|after
# 后三个是施工 LV-9 的场景：假的直播包（tools/e2e/fake-live，程序是 target/<PROFILE>/examples/fake_live）也装进去，它造 live:test 的
# 会话、经 conversation.scene 交给试用包、照脚本往会话里记文字并 conversation.write；试用包推来的字幕事件写进 $D/live/received.jsonl。
#   scene：切到 live:test 以后 3 秒来一条普通的文字（施工 LV-11：切换不带「让它停」的 30 秒，看它多久开始一轮）；之后打开
#   「对它说」，主播说一句、它回答；36 秒时假直播包关掉场景，主播再说一句（记在 talk:local）。
#   paid：场景里来一条付费的文字（words 是 ["样本观众"]），第一轮的回答故意不说名字，看场控补一轮。
#   readout：场景里来一条普通的文字，约 6 秒以后主播把同样的字念出来（录音里挑的一句，文字是它的识别结果）。
#   saytool：场景里 3 秒来一条普通文字，假模型不写回答、只调朗读工具 say；10 秒再来一条（施工 LV-12：语音照常播、不算「它选择不说」，
#   第二条不因为翻倍多等）。saytext：同上的第一条，假模型先写一句、再调 say，两句照先后播。
#   banned（施工 LV-14）：开场景时带禁词 ["样本禁词"]；3 秒一条文字，回答三句、中间一句带词；12 秒一条，三句全带；19 秒一条，回答一句
#   （看它不因为翻倍多等）。
#   pace（施工 LV-17）：开场景时带 plain_after_ms 6000，接着调 conversation.status；3 秒、6 秒各一条普通文字，各回答一句；
#   22 秒关掉场景，再调 conversation.status。结尾印两次 status 里的数，和「第一轮说完到第二轮开始」隔多久（不短于 6000）。
#   runaway（施工 LV-19；LV-43 改了，见最后一段，下面四行是原来的说法）：3 秒一条文字，假模型一直只调 history、不说话（工具结果以后
#   接着调，最多 9 次）；14 秒再来一条，回答一句。
#   看它在第 4 次回答以后收住（这一轮假模型收到 4 个请求）、推了一条 runaway、看到收住的那一笔马上调一次 miyu listen status、
#   第二条照常念出来。假模型交出工具调用以后等 HOLD 秒（默认 0.3，模拟模型流式写参数）再结束这次回答：12-17 试过 HOLD=0，四次回答
#   一共 40 毫秒，收住的「打断」到核心以前核心已经跑完第 4 个工具、发出了第 5 个请求（随即被打断，会话里没有第 5 次回答）。
#   aside（施工 LV-21）：3 秒一条文字，假模型的回答整句是括号里的旁白「（不插话。）」；8 秒再来一条，回答一句。看第一轮不合成、
#   不念、没有 saying、记成 silent（和空回答一样），第二条的间隔照空回答翻倍（离第一轮结束 8 秒），念了出来。
#   cap（施工 LV-23）：开场景时带 speak_max_ms 2500，接着调 conversation.status；3 秒一条文字，假模型回五句、每句七个字（假的合成
#   服务每个字 0.15 秒，一句约 1 秒）；16 秒再来一条，回答一句。看第一轮念了两句就收住（施工 LV-25：两句约 2 秒，第三句念了
#   会超过 2500，不开始；录音里第二轮以前两句）、假合成第一轮收到的请求不多于五个、推了一条 capped（dropped 是 3）、看到收住的
#   那一笔马上调一次 miyu listen status、第二轮的模型请求里有「prepared but not spoken」那一句，列的是没念的三句。
#   people（施工 LV-33）：「对它说」关着；经 head.py 调 package.call：people.enroll.start（小林、有描述、主人）以后每秒调一次
#   people.enroll.status 记进 $D/enroll-status.log，直到 done 或者 failed；麦克风 14 秒以后是主播的几段话（攒人声用）。再调
#   people.list、people.update（改描述）、people.remove，印 miyu listen status。结尾印 voiced_ms 是不是一直不降、最后的状态、
#   列表里这个人的描述和主人。
# 施工 LV-43（并行处理、串行播放；假模型的一项可以写 match，只给「这一轮的那几行」含这几个字的请求用），结尾经 units_report.py 印字幕
# 事件、开轮的先后、单位之间的空白、同时在写几条、分叉、venue.delivered、busy（施工 LV-60 起没有支线：同时在写的最多 1 条，
# 分叉、venue.delivered 都是 0）：
#   parallel：3 秒、3.1 秒两条，第一条假模型 4 秒才回、第二条马上回：照交来的先后第一条先播（施工 LV-60 起第二条等第一条那一轮
#   结束才在主线上开轮，原来在支线上先写好）。
#   lanes：3 秒起每 0.1 秒一条、一共九条，每条假模型 3 秒才回：照先后播，busy 见下（施工 LV-60 起一条接一条在主线上写，原来同时在写
#   的不超过 4 条：主线加 3 条支线）。
#   silent：三条，中间那条假模型调 stay_silent：只播两条，推 dropped（silent），第三条不被挡。
#   stopall：四条，第一条的回答很长；第一条播着的时候 miyu listen stop：后面三条都不播、推 dropped（stopped）。
#   ownerlane：「对它说」开着；12 秒一条文字（假模型 16 秒才回，主线一直写到 28 秒），20 秒主播对它说一句：主播的回答先播（施工
#   LV-60 起主播的轮等那一条的一轮结束才在主线上开：那一条没让出场，不打断；原来在支线上写）。
#   longtask：3 秒一条，假模型先说一句、再连调 3 次工具（每次之间等 2 秒）、最后再说一句；5 秒再来一条，马上回一句：第一条的头一句
#   先播，第二条在第一条那一轮结束以后才开轮（施工 LV-60；原来在支线上、第一条的工具还没跑完时就播了），照旧排在第一条最后那一句
#   （后续 T<序号>+1）前面播。
#   longsilent：3 秒一条，假模型一句不说、连调工具约 6 秒再说一句；4 秒来一条：第二条先播，第一条的那一句最后照样播（施工 LV-60
#   起第二条等第一条那一轮结束才开轮，原来在支线上不被挡）。
#   lanes 施工 LV-47 起：上限从 8 改成 3，第 4 条就回 busy（九条里播三条）。
# 施工 LV-47（被打断以后接着说）：
#   resume：场景、「对它说」关着；主播先说一句（14 秒），25 秒一条文字，回答三句（每句二十个字左右，三秒）；第二句开播以后 1 秒，第二段麦克风叠进一个
#   没登记的人说 3 秒（不是对 AI 说的）：第二句停下（字幕 said 的 outcome 是 held），那个人说完以后第二句从头再播、接着第三句；
#   这一轮没有 interrupted，宿主没有调 session.interrupt，会话里没有「听到了哪里」那句事实。
#   resumeowner：同上，但「对它说」开着（10 秒打开，文字 16 秒才来，免得打开时 AI 正在说被打断），叠进去的是主播对 AI 说的一句：
#   先回主播，再把第二、三句说完。
# 施工 LV-51（清空、打断和回报；要带 VL-4 的新核心：主人的头往沙盒关着的场所会话里说话，MIYU_BIN、MIYU_RESOURCES 指新编的那一份）：
#   typed：主人的头（head.py）往直播会话发一句，假模型回四句、句和句之间等 4 秒（核心那一轮一直在跑）；第二句开播 1 秒以后主人的头
#   session.interrupt：第二句停下、后面的不念，这一轮 interrupted，会话里没有「听到了哪里」。
#   report：主人的头发一句，假模型派一个子代理（子代理 10 秒才回）；回报回来以前来两条文字：回报开的那一轮排在两条文字后面播。
#   cleared（施工 LV-53）：头一条回一段很长的，第二条到了线、回合里自动压缩；主人的头 session.compact，来一条；刚补过又压一次（压不了：
#   nothing_to_compact）；再 /clear，再来一条：三条的请求里都有一份语音的说明，假直播包收到三次 cleared（why 是 auto、manual、clear）。
#   twice（施工 LV-53）：长回答、短一、短二，压一次（尾巴留着短一、短二，补的说明跟着短二那一组）；短三，再压一次：说明那一组还在
#   尾巴里，又补了一份，「两份吗」那一条的请求里看语音的说明有几份。假模型的窗口写小（20000）、最大输出 1000、压缩线 20%，不然压不了（nothing_to_compact）。
# paid、runaway 施工 LV-43 起改了：paid 另有一条普通文字同时在写，补谢照旧排在它前面；runaway 的那一条头一次调工具就让出场
# （撤掉），后台调满 40 批以后收住、推 dropped（runaway），第二条改在 5 秒来、照常播、不等它（假模型最多接着调 50 次）。施工 LV-60
# 起上限是 12 批（2026-12-18 改成 24 批），第二条等它被收住、在主线上开轮以后播（原来在支线上不等它）。
# 施工 LV-69、LV-70（文字交来先等着，场上空了才请写；普通的先让主播 4 秒、几条合成一轮）：
#   原来的场景里普通的文字都晚 4 秒开始写，两条不再同时在写；parallel、longtask、longsilent 这几个的先后不变。
#   report 的先后变了：两条普通的在等的时候子代理先回来，先说它，两条再合成一轮回。lanes、silent、stopall、
#   ownerlane 的文字改成点名的（named）：这几个看的是一条一轮的先后、上限 3、撤掉和「让它停」，普通的现在会合成一轮、有人说话会收回，
#   看不到这些（stopall 的第四条照旧回 busy：等着的点名的也算进上限）。resumeowner 的文字从 16 秒提前到 12 秒，开始写的时刻不变。
#   press（LV-69）：场景里 AI 说着长的一段，第二句开播 1 秒以后不带参数的 miyu listen：当场停下（印「已停下」），不打开「对它说」；6 秒
#   以后主播说一句，30 秒里不回。
#   strict：点名的一条，AI 说三句长的；说着的时候来一条点名的、一条付费的，再来一条点名的（没播完的已经有三件，回 busy）：
#   说完以前一次 session.respond 都没有，说完当场请付费的，说完再请点名的。结尾印每一条「上一句播完 → 开始写 → 开口」各隔多久。
#   giveway：AI 说着点名那一条的回答时来三条普通的：说完以后一轮回头两条（第三条来了不到 4 秒，还没等够），再回第三条；最后主播自己打
#   一条（external 是 live:owner）：当场写，direct。
#   recall：一条普通的在写（假模型 6 秒才回）的时候主播说一句：收回（打断那一轮），这时又来一条；主播说完以后两条一起重新请，
#   当前情况那一句是「有人说过话」的那一种，最后只播重新写的那一份。
# 施工 LV-76（被打断以后听过再决定接着说什么，上面 LV-47 那两个场景的后半句改了）：
#   resume：那个人的话认出来以后，回第一条的那一轮作废（interrupted，会话里有「听到了哪里」那句事实），静够以后另开一轮回那个人的那
#   一行，假模型选择不说：旧的第二、三句都不再播。resumeowner、duck：说的话是对 AI 说的，只回那一句，旧的不再说。
#   correct：和 resume 一样，先说话的是没登记的人，叠进去的是主播的一句（素材里没有「不对，是乙不是甲」，用现成的一句，假模型照收到
#   的那几个字回一句改口的话）：第二句停下以后不再出现，接着念的是改口的那一句，字幕的 round 带同一条弹幕。
# 施工 LV-79：
#   look：场景带 look，假直播包每次给一张画面（一条旁听的字）。4 秒一条点名的，14 秒主播对 AI 说一句（「对它说」开着），38 秒起安静
#   满 40 秒它自己开一轮。每一轮开轮以前恰好要一次，session.respond 的 to 最前面是画面，照样认得是哪一轮、念得出来；只有主播说的
#   那一轮 stage.look 带 owner。
# 施工 LV-81：
#   leak：4 秒、16 秒、28 秒各一条点名的。第一条的回答空行以后是来源和漏出来的内心话，第二条开头是 `……no action.</think>`，第三条先念
#   一段再有一个代码块、一行照抄的标记：各只念该念的（字幕的 saying 和录音里都没有别的）。
# 施工 LV-83：
#   both：场景、「对它说」开着；14 秒主播对 AI 说一句，隔 1 秒又说一句。假模型回头一句要 8 秒，听了两句的 1 秒：第二句认出来就打断那
#   一轮、马上重新写，不等它。只念听完两句以后写的，头一次写的没有出声。看打断、第二次开轮离第二句认出来多久。
# 施工 LV-84：
#   after：场景、「对它说」没开；14 秒主播说一句（不确定，静够了开一轮，AI 回一句），隔 9 秒又说一句，判成接它的话：第二轮的当前情况是
#   「可能是对观众说的」那一句，没有「just spoke to you」。
# 要的环境变量：MIYU_VOICE_E2E（暂存目录，绝对路径）、MIYU_HOME（空的数据根）、TALK_AUDIO（一男一女的 16 kHz 单声道录音，
# 男的是主播：LV-1 的素材，片段的时刻照它写死）、TALK_ASR（SenseVoice 模型目录）、TALK_VAD（silero_vad.onnx）、
# TALK_SPK（wespeaker_zh_cnceleb_resnet34.onnx）。可选：MIYU_BIN（默认 PATH 里的 miyu）、PROFILE（debug）、CHAT_PORT、TTS_PORT。
# 「压低和打断」「短促的一声」的人声是第二段麦克风（施工 LV-6：MIYU_TALK_TEST_MIC_AFTER 加 MIYU_TALK_TEST_MIC_CUE）：AI 的第二句
# 开始合成以后等 3 秒，脚本写下记号文件、记下这一刻（和录音同一个钟），试用包从下一块起把这一段叠进去。结尾印从记号到音量
# 压低、到声音停下（或者恢复）各隔多久；第二段文件开头的静音另外印出来（量的基准是记号文件出现的那一刻）。合成是一下子
# 都发出去的，所以「第二句开始合成以后 3 秒」落在第一句里；CUE_DELAY=<秒> 换一个等的时间。
set -u
S=${MIYU_VOICE_E2E:?set MIYU_VOICE_E2E to an absolute scratch folder}
: "${MIYU_HOME:?set MIYU_HOME to an empty data root}"
M=${MIYU_BIN:-miyu}
V=$(cd "$(dirname "$0")/../.." && pwd)
P=${PROFILE:-debug}
SC=${1:-}
case "$SC" in roundtrip|duck|blip|stop|unsure|scene|paid|readout|saytool|saytext|banned|pace|runaway|aside|cap|people|parallel|lanes|silent|stopall|ownerlane|longtask|longsilent|resume|resumeowner|typed|report|cleared|twice|press|strict|giveway|recall|correct|look|leak|both|after) ;; *) echo "usage: run-talk.sh roundtrip|duck|blip|stop|unsure|scene|paid|readout|saytool|saytext|banned|pace|runaway|aside|cap|people|parallel|lanes|silent|stopall|ownerlane|longtask|longsilent|resume|resumeowner|typed|report|cleared|twice|press|strict|giveway|recall|correct|look|leak|both|after" >&2; exit 2;; esac
LIVE=; case "$SC" in scene|paid|readout|saytool|saytext|banned|pace|runaway|aside|cap|parallel|lanes|silent|stopall|ownerlane|longtask|longsilent|resume|resumeowner|typed|report|cleared|twice|press|strict|giveway|recall|correct|look|leak|both|after) LIVE=1 ;; esac
case "$S" in /*) ;; *) echo "MIYU_VOICE_E2E must be absolute" >&2; exit 2;; esac
[ -z "$(ls -A "$MIYU_HOME" 2>/dev/null)" ] || { echo "MIYU_HOME is not empty: $MIYU_HOME" >&2; exit 2; }
SRC=${TALK_AUDIO:?}; ASR=${TALK_ASR:?}; VAD=${TALK_VAD:?}; SPK=${TALK_SPK:?}; KWS=${TALK_KWS:?}
CHAT=${CHAT_PORT:-18971}; TTS=${TTS_PORT:-18972}
D=$S/$SC
rm -rf -- "$D"; mkdir -p "$D/pkg"; mkfifo "$D/out.fifo"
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

# 麦克风：前面 14 秒安静（装包、登记、打开开关的工夫），再是主播的一句，后面照场景接。
HOST="$SRC@99.11-102.26"; HOST2="$SRC@141.67-144.212"; GUEST="$SRC@71.078-74.078"; BLIP="$SRC@46.5-46.9"
case $SC in
  roundtrip|stop|duck|blip) MIC=(silence:14 "$HOST" silence:40) ;;
  unsure) MIC=(silence:14 "$HOST2" silence:40) ;;
  scene) MIC=(silence:20 "$HOST" silence:22 "$HOST2" silence:30) ;;
  paid|saytool|saytext|banned|pace|runaway|aside|cap) MIC=(silence:60) ;;
  parallel|lanes|silent|stopall|longtask|longsilent|strict|giveway|leak) MIC=(silence:90) ;;
  # recall：主播在 14 秒开口（文字 8 秒来，12 秒请写，假模型写到 18 秒）。
  recall) MIC=(silence:14 "$HOST" silence:60) ;;
  look) MIC=(silence:14 "$HOST2" silence:80) ;;
  both) MIC=(silence:14 "$HOST" silence:1 "$HOST2" silence:60) ;;
  after) MIC=(silence:14 "$HOST" silence:9 "$HOST2" silence:60) ;;
  ownerlane) MIC=(silence:20 "$HOST" silence:50) ;;
  # resume：主播先说一句（这样后来的那个人不是「这里只有一个人、AI 刚说完」，判断不会当成在回 AI），再安静。
  resume) MIC=(silence:14 "$HOST" silence:80) ;;
  # correct：先说话的是另一个人，主播后来的那一句才不会当成「这里只有一个人，在回 AI」。
  correct) MIC=(silence:14 "$GUEST" silence:80) ;;
  typed|report|cleared|twice|press) MIC=(silence:120) ;;
  resumeowner) MIC=(silence:90) ;;
  readout) MIC=(silence:20 "$HOST" silence:30) ;;
  # 登记要攒 10 秒人声：LV-5 登记用的三段各两遍，再加两句主播。
  people) MIC=(silence:14 "$SRC@21.798-24.98" "$SRC@25.67-29.428" "$SRC@38.118-40.66" "$SRC@21.798-24.98" "$SRC@25.67-29.428" "$SRC@38.118-40.66" "$HOST" "$HOST2" silence:40) ;;
esac
# readout 里交进去的文字：上面 HOST 那一句在 LV-6 端到端里的识别结果（主播把这条文字念出来）。
READ_TEXT='那今天这期视频主要是请你来体验一下linux系统。'
python3 -I $V/tools/e2e/talk_mic.py $D/mic.wav "${MIC[@]}" > $D/mic.json || exit 1
AFTER=
case $SC in duck|resume) AFTER=$GUEST ;; blip) AFTER=$BLIP ;; resumeowner|press|correct) AFTER=$HOST2 ;; esac
if [ -n "$AFTER" ]; then
  python3 -I $V/tools/e2e/talk_mic.py $D/after.wav "$AFTER" > /dev/null || exit 1
  export MIYU_TALK_TEST_MIC_AFTER=$D/after.wav MIYU_TALK_TEST_MIC_CUE=$D/cue
fi
python3 -I $V/tools/e2e/talk_mic.py $D/enroll.wav "$SRC@21.798-24.98" "$SRC@25.67-29.428" "$SRC@38.118-40.66" > /dev/null || exit 1

# 每一轮怎么答：第一轮照场景，后面的都不出声（安静了很久、不确定的那几种轮不在这次要看的里面）。
# 长的回答：每句二十几个字（假的合成服务每个字 0.15 秒，一句三四秒），插进来的人声落在一句的中间。
LONG='["今天我们来完整地体验一下这个系统，从安装开始一步一步地做。", "先把安装盘准备好，然后在电脑的启动菜单里选择这个盘。", "接着会进入引导界面，在这里可以先试用再决定是否安装。", "安装的时候要选择语言、键盘布局和时区这几项设置。", "然后设置用户名和密码，等进度条走完就已经装好了。", "重启以后就能看到桌面，我们再一起装几个常用的软件。"]'
case $SC in
  roundtrip) FIRST='{"chunks": ["好的，我们今天就来体验一下。", "先装系统，再看看日常用的软件。", "有问题随时问我。"], "pause": 0.05}' ;;
  duck|blip|stop) FIRST='{"chunks": '"$LONG"', "pause": 0.05}' ;;
  unsure) FIRST='{"silent": true}' ;;
  # 第一轮回切换以后 3 秒来的那条普通文字，第二轮回主播。
  scene) FIRST='{"chunks": ["欢迎来到直播间。"], "pause": 0.05}, {"chunks": ["好的，我们今天就来体验一下。", "先装系统，再看看日常用的软件。", "有问题随时问我。"], "pause": 0.05}' ;;
  # 付费的那一轮故意不说名字；补的那一轮说。
  # 付费的那一轮故意不说名字；补的那一轮说（施工 LV-43：另有一条普通文字同时在写，各项照 match 认）。
  paid) FIRST='{"match": "送出了一个礼物", "chunks": ["谢谢你的礼物！", "祝你今天玩得开心。"], "pause": 0.05}, {"match": "普通的一条", "chunks": ["普通的回答。"], "delay": 1, "pause": 0.05}, {"match": "did not say", "chunks": ["谢谢样本观众！"], "pause": 0.05}' ;;
  readout) FIRST='{"tool": "stay_silent"}' ;;
  saytool) FIRST='{"tool": "say", "args": {"text": "好的，我们今天就来体验一下。"}}, {"chunks": ["第二条也看到了。"], "pause": 0.05}' ;;
  banned) FIRST='{"chunks": ["第一句很正常。", "第二句有样本禁词。", "第三句也正常。"], "pause": 0.05}, {"chunks": ["样本禁词一。", "又是样本禁词。", "还是样本禁词。"], "pause": 0.05}, {"chunks": ["第三条看到了。"], "pause": 0.05}' ;;
  saytext) FIRST='{"chunks": ["先说一句话。"], "pause": 0.05, "tool": "say", "args": {"text": "再念一句话吧。"}}' ;;
  pace) FIRST='{"chunks": ["第一条看到了。"], "pause": 0.05}, {"chunks": ["第二条看到了。"], "pause": 0.05}' ;;
  aside) FIRST='{"chunks": ["（不插话。）"], "pause": 0.05}, {"chunks": ["第二条看到了。"], "pause": 0.05}' ;;
  cap) FIRST='{"chunks": ["第一句说完了。", "第二句说完了。", "第三句说完了。", "第四句说完了。", "第五句说完了。"], "pause": 0.05}, {"chunks": ["第二条看到了。"], "pause": 0.05}' ;;
  runaway) FIRST='{"match": "??", "tool": "history", "args": {"query": "样本"}, "again": 50, "hold": '"${HOLD:-0.3}"'}, {"match": "第二条", "chunks": ["第二条看到了。"], "pause": 0.05}' ;;
  parallel) FIRST='{"match": "第一条慢", "chunks": ["第一条的回答。"], "delay": 4, "pause": 0.05}, {"match": "第二条快", "chunks": ["第二条的回答。"], "pause": 0.05}' ;;
  lanes) FIRST=$(python3 -I -c "import json; print(', '.join(json.dumps({'match': f'第{i}条', 'chunks': [f'回第{i}条。'], 'delay': 3, 'pause': 0.05}, ensure_ascii=False) for i in range(1, 10)))") ;;
  silent) FIRST='{"match": "第一条", "chunks": ["回第一条。"], "delay": 1, "pause": 0.05}, {"match": "第二条", "tool": "stay_silent"}, {"match": "第三条", "chunks": ["回第三条。"], "delay": 2, "pause": 0.05}' ;;
  stopall) FIRST='{"match": "第一条", "chunks": '"$LONG"', "pause": 0.05}, {"match": "第二条", "chunks": ["回第二条。"], "delay": 1, "pause": 0.05}, {"match": "第三条", "chunks": ["回第三条。"], "delay": 1, "pause": 0.05}, {"match": "第四条", "chunks": ["回第四条。"], "delay": 1, "pause": 0.05}' ;;
  ownerlane) FIRST='{"match": "慢的一条", "chunks": ["慢的回答。"], "delay": 16, "pause": 0.05}, {"match": "视频", "chunks": ["主人的回答。"], "pause": 0.05}' ;;
  longtask) FIRST='{"match": "第一条要查", "chunks": ["我去查一下。"], "tool": "history", "args": {"query": "样本"}, "again": 2, "again_delay": 2, "then": {"chunks": ["查到了，结果在这里。"], "pause": 0.05}}, {"match": "第二条", "chunks": ["第二条马上回。"], "pause": 0.05}' ;;
  # 被打断以后接着说（施工 LV-47）：三句各二十个字左右；没有 match 的那一项给别的请求（不确定的轮、主播的那一轮）。
  typed) FIRST='{"match": "说一段长的", "chunks": ["第一句话先说一下今天要做的几件事情。", "第二句话讲一讲安装系统之前要准备什么东西。", "第三句不该念出来。", "第四句也不该念。"], "pause": 4}' ;;
  report) FIRST='{"match": "派一个子代理", "tool": "subagent", "args": {"description": "子任务", "prompt": "子任务：只回一句。"}, "then": {"chunks": ["派出去了。"], "pause": 0.05}}, {"match": "子任务：只回一句", "chunks": ["子代理做完了。"], "delay": 10, "pause": 0.05}, {"match": "子代理做完了", "chunks": ["子代理回来了。"], "pause": 0.05}, {"match": "第一条", "chunks": ["回第一条。"], "delay": 1, "pause": 0.05}, {"match": "第二条", "chunks": ["回第二条。"], "delay": 1, "pause": 0.05}' ;;
  # 头一条回一段很长的（施工 LV-53：上下文要长过压完留的尾巴，才压得了）。
  cleared) LONG="$(printf '这是一段很长的回答%.0s' $(seq 150))说完了。嗯"
    FIRST='{"match": "清空以前", "chunks": ["'"$LONG"'"], "pause": 0.05, "prompt_tokens": 5500}, {"match": "自动压缩", "chunks": ["'"$LONG"'"], "pause": 0.05}, {"match": "压缩以后", "chunks": ["压缩以后的回答。嗯"], "pause": 0.05}, {"match": "清空以后", "chunks": ["清空以后的回答。嗯"], "pause": 0.05}' ;;
  twice) LONG="$(printf '这是一段很长的回答%.0s' $(seq 150))说完了。嗯"; MED="$(printf '中等长度的回答%.0s' $(seq 60))说完了。嗯"
    FIRST='{"match": "清空以前", "chunks": ["'"$LONG"'"], "pause": 0.05}, {"match": "短一", "chunks": ["'"$MED"'"], "pause": 0.05}, {"match": "短二", "chunks": ["'"$MED"'"], "pause": 0.05}, {"match": "短三", "chunks": ["'"$MED"'"], "pause": 0.05}, {"match": "两份吗", "chunks": ["两份吗的回答。嗯"], "pause": 0.05}' ;;
  resume) FIRST='{"match": "第一条", "chunks": ["第一句话先说一下今天要做的几件事情。", "第二句话讲一讲安装系统之前要准备什么东西。", "第三句话说完以后我们就正式开始动手装吧。"], "pause": 0.05}, {"tool": "stay_silent"}, {"tool": "stay_silent"}' ;;
  correct) FIRST='{"match": "第一条", "chunks": ["第一句话先说一下今天要做的几件事情。", "第二句话讲的是安装的时候要选甲这个盘。", "第三句话说完以后我们就正式开始动手装吧。"], "pause": 0.05}, {"match": "一旁辅助", "chunks": ["刚才说错了，应该选乙这个盘。"], "delay": 0.8, "pause": 0.05}, {"tool": "stay_silent"}' ;;
  resumeowner) FIRST='{"match": "第一条", "chunks": ["第一句话先说一下今天要做的几件事情。", "第二句话讲一讲安装系统之前要准备什么东西。", "第三句话说完以后我们就正式开始动手装吧。"], "pause": 0.05}, {"chunks": ["好的，主人的话我先回一下。"], "pause": 0.05}' ;;
  longsilent) FIRST='{"match": "第一条要查", "tool": "history", "args": {"query": "样本"}, "delay": 3, "again": 1, "again_delay": 3, "then": {"chunks": ["查好了。"], "pause": 0.05}}, {"match": "第二条", "chunks": ["第二条马上回。"], "pause": 0.05}' ;;
  people) FIRST='{"silent": true}' ;;
  press) FIRST='{"match": "第一条", "chunks": '"$LONG"', "pause": 0.05}, {"chunks": ["这一句不该念。"], "pause": 0.05}' ;;
  strict) FIRST='{"match": "先说一段", "chunks": ["第一句话先说一下今天要做的几件事情。", "第二句话讲一讲安装系统之前要准备什么东西。", "第三句话说完以后我们就正式开始动手装吧。"], "pause": 0.05}, {"match": "送出了一个礼物", "chunks": ["谢谢样本观众的礼物。"], "delay": 0.8, "pause": 0.05}, {"match": "第二条", "chunks": ["回第二条。"], "delay": 0.8, "pause": 0.05}, {"match": "第三条", "chunks": ["回第三条。"], "delay": 0.8, "pause": 0.05}' ;;
  giveway) FIRST='{"match": "先说一段", "chunks": ["第一句话先说一下今天要做的几件事情。", "第二句话讲一讲安装系统之前要准备什么东西。", "第三句话说完以后我们就正式开始动手装吧。"], "pause": 0.05}, {"match": "第一条", "chunks": ["头两条一起回了。"], "delay": 1, "pause": 0.05}, {"match": "第三条", "chunks": ["回第三条。"], "delay": 1, "pause": 0.05}, {"match": "主播自己", "chunks": ["看到主播打的字了。"], "pause": 0.05}' ;;
  both) FIRST='{"match": "体验一下", "chunks": ["头一次写的不该念。"], "delay": 8, "pause": 0.05}, {"match": "一旁辅助", "chunks": ["听完两句才回的。"], "pause": 0.05}' ;;
  after) FIRST='{"match": "体验一下", "chunks": ["那就一起来体验。"], "pause": 0.05}, {"match": "一旁辅助", "tool": "stay_silent"}' ;;
  leak) FIRST='{"match": "第一条", "chunks": ["可以玩，", "先装补丁。\n", "\nSome OS Has Landed ( https://example.com/a )\n\n我不用回。", "Actually I did reply. Fine."], "pause": 0.05}, {"match": "第二条", "chunks": ["……no act", "ion.</thi", "nk>装的时候语言没改吧？"], "pause": 0.05}, {"match": "第三条", "chunks": ["这样重启。\n```bash\nsudo reb", "oot\n```\n<another-line>You are replying to msg=1 only.</another-line>\n", "好了告诉我。"], "pause": 0.05}' ;;
  look) FIRST='{"match": "第一条", "chunks": ["看到第一条了。"], "pause": 0.05}, {"match": "一旁辅助", "chunks": ["好的，主人。"], "pause": 0.05}, {"chunks": ["大家怎么不说话了。"], "pause": 0.05}' ;;
  recall) FIRST='{"match": "第一条", "chunks": ["头一次写的不该念。"], "delay": 6, "pause": 0.05}, {"match": "第一条", "chunks": ["重新写的两条一起回。"], "pause": 0.05}' ;;
esac
echo "[$FIRST, {\"silent\": true}, {\"silent\": true}, {\"silent\": true}, {\"silent\": true}]" > $D/plan.json

# 先经 plug 转成 16 位整数再写：file 插件写 wav 头时不分整数和浮点（32 位浮点的头里也写成 PCM），量不准音量。
printf 'pcm.!default {\n    type plug\n    slave { pcm "rec"; format S16_LE }\n}\npcm.rec {\n    type file\n    slave.pcm { type null }\n    file "%s"\n    format wav\n}\n' $D/out.fifo > $D/alsa.conf
export ALSA_CONFIG_PATH=$D/alsa.conf MIYU_TALK_TEST_MIC=$D/mic.wav
# 假直播包起来以后才读脚本（装它的时候已经写好），环境变量要在核心起来以前设好（扩展照核心的环境起）。
[ -n "$LIVE" ] && { mkdir -p $D/live; export FAKE_LIVE_SCRIPT=$D/live/script.json; }
python3 -I $V/tools/e2e/record_paced.py $D/out.fifo $D > $D/record.log 2>&1 & PIDS+=($!)
python3 -I $V/tools/e2e/fake_chat_talk.py $CHAT $D/chat.log $D/plan.json & PIDS+=($!)
# 施工 LV-53：cleared 的长回答一个字念 2 毫秒（照常 150 毫秒，一千多字要念几分钟，后面的几条一直排着）。
PER_CHAR=0.15; case $SC in cleared|twice) PER_CHAR=0.002 ;; esac
python3 -I $V/tools/e2e/fake_tts_sine.py $TTS $D/tts.log $PER_CHAR & PIDS+=($!)
$M core > $D/core.log 2>&1 & PIDS+=($!)
for _ in $(seq 100); do $M core status >/dev/null 2>&1 && break; sleep 0.2; done
say "core: $($M core status --format json)"
c() { $M config set "$@" >/dev/null 2>>$D/config.err || say "config set $1 failed"; }
c providers.fake.base_url http://127.0.0.1:$CHAT/v1; c providers.fake.driver openai-chat; c models.chat fake/fake-model
# 施工 LV-53：cleared 要压得了：假模型的上下文窗口写小（20000）、最大输出 1000，压缩线 20%：压缩线 4000，压完留的尾巴 1000（请求
# 本身三千七百左右）。头一条回答报输入 5500（过线），第二条的回合里自动压缩；不提前压好（compaction.prepare 关）。
case $SC in cleared|twice) c providers.fake.models.fake-model.window 20000; c providers.fake.models.fake-model.max_output 1000; c compaction.line 20; c compaction.prepare false ;; esac

# 模型拷进各个包的缓存目录（下载的那一路不走）：写下「装好了」的记号。
place() { mkdir -p "$1"; cp --reflink=auto "${@:2}" "$1/"; touch "$1/.done"; }
place $MIYU_HOME/var/cache/voice-input/sense-voice-int8-2024-07-17 $ASR/model.int8.onnx $ASR/tokens.txt
place $MIYU_HOME/var/cache/voice-assistant/silero-vad "$VAD"
place $MIYU_HOME/var/cache/voice-assistant/wespeaker-zh-cnceleb-resnet34 "$SPK"
# 唤醒词的模型（施工 LV-55：语音助手起来要它；KWS 是解开的 sherpa-onnx-kws-zipformer-wenetspeech-3.3M-2024-01-01 目录）。
place $MIYU_HOME/var/cache/voice-assistant/kws-zipformer-wenetspeech-3.3M-2024-01-01 $KWS/encoder-epoch-12-avg-2-chunk-16-left-64.int8.onnx $KWS/decoder-epoch-12-avg-2-chunk-16-left-64.int8.onnx $KWS/joiner-epoch-12-avg-2-chunk-16-left-64.int8.onnx $KWS/tokens.txt
for id in voice-input say voice-assistant; do
  mkdir -p $D/pkg/$id/bin; cp $V/package/$id/package.toml $D/pkg/$id/; cp $V/target/$P/miyu-$id $D/pkg/$id/bin/
  # 包自带的页面（施工 LV-33：「认识的人」，LV-55 起在语音助手里）。
  [ -d $V/package/$id/page ] && cp -r $V/package/$id/page $D/pkg/$id/
done
for id in voice-input say; do $M pkg install --yes $D/pkg/$id 2>&1 | tail -1; done
c say.engine openai; c say.openai.base_url http://127.0.0.1:$TTS/v1; c say.openai.model fake-tts
$M pkg install --yes $D/pkg/voice-assistant 2>&1 | tail -1
# 施工 LV-55：试用包并进了语音助手，这些场景照「一直在听」跑（原来试用包就是一直在听）。
c voice-assistant.listening always
# 试用包说「running: true」的时候引擎已经起来、收音的线程马上开始喂：喂的起点不晚于这一刻（量第一句离那句话结束多久用）。
for _ in $(seq 100); do $M listen status 2>/dev/null | grep -q "running: true" && break; sleep 0.2; done
T0=$(date +%s.%N)
# 施工 LV-33 起新登记的人默认不是主人：带 --owner，和以前「头一个登记的人是主人」一样。
say "enroll: $($M listen enroll 阿明 --owner --wav $D/enroll.wav 2>&1)"
if [ -n "$LIVE" ]; then
  # 假直播包的脚本：时刻从 T0（喂麦克风的起点不晚于它）算。
  BANNED=; [ $SC = banned ] && BANNED=', "banned": ["样本禁词"]'
  [ $SC = pace ] && BANNED=', "plain_after_ms": 6000'
  [ $SC = cap ] && BANNED=', "speak_max_ms": 2500'
  STATUS='"do": "call", "method": "bus.call", "params": {"name": "conversation", "method": "status", "params": {}}'
  Z=$(python3 -I -c "import sys; print(int(float(sys.argv[1]) * 1000))" $T0)
  case $SC in
    scene) STEPS='{"after": 3000, "do": "post", "id": "live:u1002", "from": "样本观众", "text": "主播晚上好", "kind": "plain"}, {"at": 36000, "do": "scene", "on": false}' ;;
    paid) STEPS='{"at": 8000, "do": "post", "id": "live:u1001", "from": "样本观众", "text": "送出了一个礼物", "kind": "paid", "words": ["样本观众"]}, {"at": 8100, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "普通的一条", "kind": "plain"}' ;;
    parallel) STEPS='{"at": 3000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条慢", "kind": "plain"}, {"at": 3100, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "第二条快", "kind": "plain"}' ;;
    lanes) STEPS=$(python3 -I -c "import json; print(', '.join(json.dumps({'at': 3000 + i * 100, 'do': 'post', 'id': f'live:u10{i}', 'from': f'观众{i}', 'text': f'第{i}条', 'kind': 'named'}, ensure_ascii=False) for i in range(1, 10)))") ;;
    silent) STEPS='{"at": 3000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条", "kind": "named"}, {"at": 3100, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "第二条", "kind": "named"}, {"at": 3200, "do": "post", "id": "live:u1003", "from": "观众丙", "text": "第三条", "kind": "named"}' ;;
    stopall) STEPS='{"at": 3000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条", "kind": "named"}, {"at": 3100, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "第二条", "kind": "named"}, {"at": 3200, "do": "post", "id": "live:u1003", "from": "观众丙", "text": "第三条", "kind": "named"}, {"at": 3300, "do": "post", "id": "live:u1004", "from": "观众丁", "text": "第四条", "kind": "named"}' ;;
    ownerlane) STEPS='{"at": 12000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "慢的一条", "kind": "named"}' ;;
    longtask) STEPS='{"at": 3000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条要查", "kind": "plain"}, {"at": 5000, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "第二条", "kind": "plain"}' ;;
    typed) STEPS='{"at": 60000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "结尾的一条", "kind": "plain", "write": false}' ;;
    report) STEPS='{"at": 20000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条", "kind": "plain"}, {"at": 20500, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "第二条", "kind": "plain"}' ;;
    cleared) STEPS='{"at": 6000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "清空以前", "kind": "plain"}, {"at": 12000, "do": "post", "id": "live:u1004", "from": "观众丁", "text": "自动压缩", "kind": "plain"}, {"at": 52000, "do": "post", "id": "live:u1003", "from": "观众丙", "text": "压缩以后", "kind": "plain"}, {"at": 76000, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "清空以后", "kind": "plain"}' ;;
    twice) STEPS='{"at": 6000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "清空以前", "kind": "plain"}, {"at": 12000, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "短一", "kind": "plain"}, {"at": 18000, "do": "post", "id": "live:u1003", "from": "观众丙", "text": "短二", "kind": "plain"}, {"at": 44000, "do": "post", "id": "live:u1004", "from": "观众丁", "text": "短三", "kind": "plain"}, {"at": 70000, "do": "post", "id": "live:u1005", "from": "观众戊", "text": "两份吗", "kind": "plain"}' ;;
    resume|correct) STEPS='{"at": 25000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条", "kind": "plain"}' ;;
    resumeowner) STEPS='{"at": 12000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条", "kind": "plain"}' ;;
    longsilent) STEPS='{"at": 3000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条要查", "kind": "plain"}, {"at": 4000, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "第二条", "kind": "plain"}' ;;
    saytool) STEPS='{"at": 3000, "do": "post", "id": "live:u1001", "from": "样本观众", "text": "主播晚上好", "kind": "plain"}, {"at": 10000, "do": "post", "id": "live:u1002", "from": "样本观众", "text": "第二条", "kind": "plain"}' ;;
    banned) STEPS='{"at": 3000, "do": "post", "id": "live:u1001", "from": "样本观众", "text": "第一条", "kind": "plain"}, {"at": 12000, "do": "post", "id": "live:u1002", "from": "样本观众", "text": "第二条", "kind": "plain"}, {"at": 19000, "do": "post", "id": "live:u1003", "from": "样本观众", "text": "第三条", "kind": "plain"}' ;;
    saytext) STEPS='{"at": 3000, "do": "post", "id": "live:u1001", "from": "样本观众", "text": "主播晚上好", "kind": "plain"}' ;;
    runaway) STEPS='{"at": 3000, "do": "post", "id": "live:u1001", "from": "样本观众", "text": "??", "kind": "plain"}, {"at": 5000, "do": "post", "id": "live:u1002", "from": "样本观众", "text": "第二条", "kind": "plain"}' ;;
    aside) STEPS='{"at": 3000, "do": "post", "id": "live:u1001", "from": "样本观众", "text": "第一条", "kind": "plain"}, {"at": 8000, "do": "post", "id": "live:u1002", "from": "样本观众", "text": "第二条", "kind": "plain"}' ;;
    pace) STEPS='{"at": 0, '"$STATUS"', "save": "on"}, {"at": 3000, "do": "post", "id": "live:u1001", "from": "样本观众", "text": "第一条", "kind": "plain"}, {"at": 6000, "do": "post", "id": "live:u1002", "from": "样本观众", "text": "第二条", "kind": "plain"}, {"at": 22000, "do": "scene", "on": false}, {"after": 200, '"$STATUS"', "save": "off"}' ;;
    cap) STEPS='{"at": 0, '"$STATUS"', "save": "on"}, {"at": 3000, "do": "post", "id": "live:u1001", "from": "样本观众", "text": "第一条", "kind": "plain"}, {"at": 16000, "do": "post", "id": "live:u1002", "from": "样本观众", "text": "第二条", "kind": "plain"}' ;;
    press) STEPS='{"at": 6000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条", "kind": "named"}' ;;
    strict) STEPS='{"at": 4000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "先说一段", "kind": "named"}, {"at": 8000, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "第二条", "kind": "named"}, {"at": 9000, "do": "post", "id": "live:u1003", "from": "样本观众", "text": "送出了一个礼物", "kind": "paid", "words": ["样本观众"]}, {"at": 9500, "do": "post", "id": "live:u1004", "from": "观众丁", "text": "第三条", "kind": "named"}' ;;
    giveway) STEPS='{"at": 4000, "do": "post", "id": "live:u1000", "from": "观众零", "text": "先说一段", "kind": "named"}, {"at": 6000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条", "kind": "plain"}, {"at": 6100, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "第二条", "kind": "plain"}, {"at": 11500, "do": "post", "id": "live:u1003", "from": "观众丙", "text": "第三条", "kind": "plain"}, {"at": 32000, "do": "post", "id": "live:owner", "from": "主播", "text": "主播自己打的字", "kind": "plain"}' ;;
    both|after) STEPS='{"at": 1000, "do": "call", "method": "status", "params": {}}' ;;
    leak) STEPS='{"at": 4000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条", "kind": "named"}, {"at": 16000, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "第二条", "kind": "named"}, {"at": 28000, "do": "post", "id": "live:u1003", "from": "观众丙", "text": "第三条", "kind": "named"}' ;;
    look) STEPS='{"at": 4000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条", "kind": "named"}' ;;
    recall) STEPS='{"at": 8000, "do": "post", "id": "live:u1001", "from": "观众甲", "text": "第一条", "kind": "plain"}, {"at": 14000, "do": "post", "id": "live:u1002", "from": "观众乙", "text": "第二条", "kind": "plain"}' ;;
    readout) STEPS='{"at": 14000, "do": "post", "id": "live:u1001", "from": "样本观众", "text": "'"$READ_TEXT"'", "kind": "plain"}' ;;
  esac
  LOOK=; SEES=; [ $SC = look ] && { LOOK=', "fake-stage.look": {"picture": "屏幕上的字"}'; SEES=', "look": true'; }
  cat > $D/live/script.json <<JSON
{"out": "$D/live", "zero": $Z, "venue": "live:test", "provide": {"fake-stage.event": {}$LOOK},
 "steps": [{"at": 0, "do": "open", "save": "open"}, {"at": 0, "do": "scene", "on": true, "owner": "live:owner"$BANNED$SEES}, $STEPS]}
JSON
  mkdir -p $D/pkg/fake-live/bin; cp $V/tools/e2e/fake-live/package.toml $D/pkg/fake-live/; cp $V/target/$P/examples/fake_live $D/pkg/fake-live/bin/fake-live
  $M pkg install --yes $D/pkg/fake-live 2>&1 | tail -1
  for _ in $(seq 150); do grep -q '"names"' $D/live/calls.jsonl 2>/dev/null && break; sleep 0.2; done
  say "scene: $(grep '"method":"bus.call"' $D/live/calls.jsonl | head -1 | cut -c1-300)"
fi
# scene：「对它说」开着 15 秒没人说话会自己关掉（LV-2），主播在 20 秒处开口，所以等到 T0 加 10 秒再打开。
case $SC in scene|ownerlane|resumeowner|look) sleep "$(python3 -I -c "import sys, time; print(max(0.0, float(sys.argv[1]) + 10 - time.time()))" $T0)" ;; esac
case $SC in unsure|paid|readout|pace|runaway|aside|cap|people|parallel|lanes|silent|stopall|longtask|longsilent|resume|typed|report|cleared|twice|press|strict|giveway|recall|correct|leak|after) ;; *) say "talk: $($M listen on 2>&1)" ;; esac
say "status:"; $M listen status 2>&1 | sed -n '1,4p'

case $SC in
  stop)
    for _ in $(seq 300); do [ "$(cat $D/tts.log 2>/dev/null | grep -c .)" -ge 2 ] && break; sleep 0.1; done
    # 第一句合成好以后再等 4 秒（播着第二、三句），叫它停。
    sleep 4; STOP_AT=$(date +%s.%N); say "stop: $($M listen stop 2>&1) (asked at $STOP_AT)"; echo "$STOP_AT" > $D/stop_at
    sleep 8 ;;
  duck|blip)
    # 第二句开始合成（假的合成服务收到第二个请求）以后等 5 秒（CUE_DELAY 可以改；12-15 从 3 秒改成 5 秒，记号落在一句中间），写下记号文件。
    for _ in $(seq 600); do [ "$(cat $D/tts.log 2>/dev/null | grep -c .)" -ge 2 ] && break; sleep 0.1; done
    sleep ${CUE_DELAY:-5}; CUE_AT=$(date +%s.%N); : > $D/cue; echo "$CUE_AT" > $D/cue_at; say "cue written at $CUE_AT"
    sleep ${WAIT:-30} ;;
  scene) sleep ${WAIT:-54} ;;
  paid) sleep ${WAIT:-40} ;;
  saytool|saytext) sleep ${WAIT:-25} ;;
  banned) sleep ${WAIT:-28} ;;
  pace) sleep ${WAIT:-26} ;;
  aside) sleep ${WAIT:-25} ;;
  cap)
    # 看到收住的那一笔就马上调一次 miyu listen status（它的最近事件里要有这一笔）。
    for _ in $(seq 150); do grep -a -q 'Capped' $MIYU_HOME/var/lib/voice-assistant/talk.log 2>/dev/null && break; sleep 0.2; done
    $M listen status > $D/status-cap.txt 2>&1; say "status right after the cap: $(grep -c Capped $D/status-cap.txt) line(s) with Capped"
    sleep ${WAIT:-22} ;;
  runaway)
    # 施工 LV-43：后台调满 40 批以后收住，推 dropped（runaway）；看到它就马上调一次 miyu listen status。
    for _ in $(seq 300); do grep -a -q '"why":"runaway"' $D/live/received.jsonl 2>/dev/null && break; sleep 0.2; done
    $M listen status > $D/status-runaway.txt 2>&1; say "status right after the runaway: $(grep -c -E 'interrupt|cancel' $D/status-runaway.txt) line(s) with interrupt or cancel"
    sleep ${WAIT:-10} ;;
  parallel|silent|longsilent) sleep ${WAIT:-25} ;;
  typed|report|cleared|twice)
    # 主人的头（施工 LV-51）：直播会话的编号照假直播包造会话的回应。
    SID=$(python3 -I -c "
import json, sys
for line in open(sys.argv[1]):
    c = json.loads(line)
    if c.get('method') == 'venue.session' and c.get('result'):
        print(c['result']['session']); break
" $D/live/calls.jsonl)
    HH() { python3 -I $V/tools/e2e/head.py $MIYU_HOME "$@" | tee -a $D/head.log; }
    say "main session: $SID"
    HH 'session.list {}' > /dev/null
    case $SC in
      typed)
        sleep 4; HH "session.send {\"session\": \"$SID\", \"text\": \"说一段长的\"}"
        for _ in $(seq 400); do [ "$(grep -a -o '"kind":"saying"' $D/live/received.jsonl 2>/dev/null | wc -l)" -ge 2 ] && break; sleep 0.1; done
        sleep 1; STOP_AT=$(date +%s.%N); echo "$STOP_AT" > $D/stop_at
        HH "session.interrupt {\"session\": \"$SID\", \"queued\": \"keep\"}"
        sleep ${WAIT:-20} ;;
      report)
        python3 -I -c "import sys, time; time.sleep(max(0.0, float(sys.argv[1]) + 17 - time.time()))" $T0
        HH "session.send {\"session\": \"$SID\", \"text\": \"派一个子代理\"}"
        sleep ${WAIT:-35} ;;
      cleared)
        # 施工 LV-53：12 秒那一条到了线，回合里自动压缩；之后人的头压缩（session.compact；`command.run` 不认 `/compact`），来一条；
        # 刚补过说明又压一次；再清空，再来一条。假模型答不上摘要请求，核心重试几次，一次压缩十五秒上下。
        python3 -I -c "import sys, time; time.sleep(max(0.0, float(sys.argv[1]) + 34 - time.time()))" $T0
        HH "session.compact {\"session\": \"$SID\"}"
        python3 -I -c "import sys, time; time.sleep(max(0.0, float(sys.argv[1]) + 60 - time.time()))" $T0
        HH "session.compact {\"session\": \"$SID\"}"
        python3 -I -c "import sys, time; time.sleep(max(0.0, float(sys.argv[1]) + 68 - time.time()))" $T0
        HH "command.run {\"session\": \"$SID\", \"text\": \"/clear\"}"
        sleep ${WAIT:-25} ;;
      twice)
        # 施工 LV-53：压一次，尾巴留着短一、短二（补的说明跟着短二那一组）；来短三再压一次：说明那一组还在尾巴里，又补一份。
        python3 -I -c "import sys, time; time.sleep(max(0.0, float(sys.argv[1]) + 24 - time.time()))" $T0
        HH "session.compact {\"session\": \"$SID\"}"
        python3 -I -c "import sys, time; time.sleep(max(0.0, float(sys.argv[1]) + 50 - time.time()))" $T0
        HH "session.compact {\"session\": \"$SID\"}"
        sleep ${WAIT:-25} ;;
    esac ;;
  resume|resumeowner|correct)
    # 第二句开播（字幕事件里第二个 saying）以后 1 秒写下记号文件，叠进第二段麦克风。
    for _ in $(seq 400); do [ "$(grep -a -o '"kind":"saying"' $D/live/received.jsonl 2>/dev/null | wc -l)" -ge 2 ] && break; sleep 0.1; done
    sleep ${CUE_DELAY:-1}; CUE_AT=$(date +%s.%N); : > $D/cue; echo "$CUE_AT" > $D/cue_at; say "cue written at $CUE_AT"
    sleep ${WAIT:-30} ;;
  lanes) sleep ${WAIT:-60} ;;
  press)
    # 第二句开播以后 1 秒按一下（不带参数的 miyu listen）；再过 6 秒写下记号文件，叠进主播的一句。
    for _ in $(seq 400); do [ "$(grep -a -o '"kind":"saying"' $D/live/received.jsonl 2>/dev/null | wc -l)" -ge 2 ] && break; sleep 0.1; done
    sleep 1; STOP_AT=$(date +%s.%N); say "press: $($M listen 2>&1) (asked at $STOP_AT)"; echo "$STOP_AT" > $D/stop_at
    say "address after the press: $(python3 -I $V/tools/e2e/head.py $MIYU_HOME 'package.call {"package": "voice-assistant", "method": "conversation.status", "params": {}}' | grep -o '"address": [a-z]*')"
    sleep 6; CUE_AT=$(date +%s.%N); : > $D/cue; echo "$CUE_AT" > $D/cue_at; say "cue written at $CUE_AT"
    sleep ${WAIT:-20} ;;
  strict|recall) sleep ${WAIT:-40} ;;
  look) sleep ${WAIT:-52} ;;
  leak) sleep ${WAIT:-38} ;;
  both|after) sleep ${WAIT:-34} ;;
  giveway) sleep ${WAIT:-42} ;;
  ownerlane|longtask) sleep ${WAIT:-35} ;;
  stopall)
    # 第一条的回答合成了两句以后再等 3 秒（播着），叫它停。
    for _ in $(seq 300); do [ "$(cat $D/tts.log 2>/dev/null | grep -c .)" -ge 2 ] && break; sleep 0.1; done
    sleep 3; STOP_AT=$(date +%s.%N); say "stop: $($M listen stop 2>&1) (asked at $STOP_AT)"; echo "$STOP_AT" > $D/stop_at
    sleep ${WAIT:-12} ;;
  readout) sleep ${WAIT:-36} ;;
  people)
    H() { HEAD_FULL=1 python3 -I $V/tools/e2e/head.py $MIYU_HOME "package.call {\"package\": \"voice-assistant\", \"method\": \"$1\", \"params\": ${2:-{\}}}"; }
    say "start: $(H people.enroll.start '{"name": "小林", "note": "常来连麦的朋友", "owner": true}')"
    : > $D/enroll-status.log
    for _ in $(seq 75); do
      line=$(H people.enroll.status)
      echo "$(date +%s.%N) $line" >> $D/enroll-status.log
      case "$line" in *'"state": "done"'*|*'"state": "failed"'*) break;; esac
      sleep 1
    done
    H people.list > $D/people-list.txt; say "list: $(cat $D/people-list.txt)"
    ID=$(python3 -I -c "
import json, sys
people = json.loads(open(sys.argv[1]).read().split(' ', 1)[1])['people']
print(next((p['id'] for p in people if p['name'] == '小林'), ''))" $D/people-list.txt)
    say "update: $(H people.update '{"id": "'"$ID"'", "note": "主播的朋友，周末常来"}')"
    say "list after update: $(H people.list)"
    say "status:"; $M listen status 2>&1 | sed -n '3,6p'
    say "remove: $(H people.remove '{"id": "'"$ID"'"}')"
    say "list after remove: $(H people.list)"
    # 再等一会儿：看登记用的那几段话记进会话以后开没开一轮。
    sleep ${WAIT:-20} ;;
  *) sleep ${WAIT:-36} ;;
esac
say "the mic was fed from no later than $T0; mic layout (seconds from the start of feeding):"; cat $D/mic.json

echo "--- session (venue messages, turns, notes, tools)"
python3 -I - $MIYU_HOME <<'EOF'
import glob, json, sys, datetime
for f in sorted(glob.glob(sys.argv[1] + "/root/sessions/*/0*.jsonl")):
    print("== session", f.split("/sessions/")[1].split("/")[0])
    for line in open(f):
        e = json.loads(line)
        k, b = e["kind"], e.get("body", {})
        at = datetime.datetime.fromisoformat(e["at"].replace("Z", "+00:00")).timestamp()
        if k == "session.created":
            print(f"{at:.3f} seq={e['seq']} session.created venue={b.get('venue')}")
        elif k == "message.user":
            text = "".join(x.get("text", "") for x in b.get("blocks", []))
            print(f"{at:.3f} seq={e['seq']} message.user by={json.dumps(e['by'], ensure_ascii=False)} venue={json.dumps(b.get('venue'), ensure_ascii=False)} text={text}")
        elif k in ("turn.started", "turn.joined"):
            print(f"{at:.3f} seq={e['seq']} {k} triggers={b.get('triggers')} trigger={b.get('trigger')} tail={b.get('tail')}")
        elif k == "turn.ended":
            print(f"{at:.3f} seq={e['seq']} turn.ended turn={e.get('turn')} reason={b.get('reason')}")
        elif k == "context.injected" and b.get("kind") == "voice":
            print(f"{at:.3f} seq={e['seq']} note: {b.get('text')}")
        elif k == "message.assistant":
            print(f"{at:.3f} seq={e['seq']} assistant: {json.dumps(b.get('blocks'), ensure_ascii=False)[:160]} interrupted={b.get('interrupted')}")
        elif k == "tool.result":
            print(f"{at:.3f} seq={e['seq']} tool.result {b.get('status')} end_turn={b.get('end_turn')}")
EOF
echo "--- model requests (not the title ones): the last message"
python3 -I -c "
import json,sys
for l in open(sys.argv[1]):
    d=json.loads(l)
    if d['behavior'].get('side'): continue
    print(round(d['t'],3), json.dumps(d['messages'][-1]['content'], ensure_ascii=False)[-200:], '| answered', json.dumps(d['behavior'], ensure_ascii=False)[:80])
" $D/chat.log 2>/dev/null
echo "--- tts requests"
python3 -I -c "
import json,sys
for l in open(sys.argv[1]):
    d=json.loads(l); print(round(d['t'],3), d['n'], d['freq'], 'Hz', d['seconds'], 's', d['body'].get('input'), '| voice', d['body'].get('voice'))
" $D/tts.log 2>/dev/null
echo "--- speaker opens"; cat $D/opens.log 2>/dev/null
echo "--- sentences in the recording"; python3 -I $V/tools/e2e/talk_measure.py $D/frames.tsv 2>&1 | tee $D/measure.json
echo "--- the first sentence against the end of the fed speech"
python3 -I - $D $T0 <<'EOF'
import json, sys
d, t0 = sys.argv[1], float(sys.argv[2])
items = [json.loads(l) for l in open(d + "/mic.json")]
speech = [i for i in items if not i["item"].startswith("silence")]
said = [json.loads(l) for l in open(d + "/measure.json") if '"start"' in l]
# 只喂安静的场景（施工 LV-43 的几个）没有这一句，从开头算。
end = t0 + speech[0]["end"] if speech else t0
print(f"fed speech ends no later than {end:.3f}" if speech else "no speech was fed")
# 喂进去的那句话以后的第一句（scene 场景里切换以后先回了一条文字，那一句在主播开口以前）。
after = [s for s in said if s["start"] >= end]
if not speech:
    pass
elif after:
    print(f"first sentence starts at {after[0]['start']:.3f}: at least {round((after[0]['start'] - end) * 1000)} ms later")
else:
    print("no sentence was played")
try:
    stop = float(open(d + "/stop_at").read())
    last = said[-1]
    print(f"miyu listen stop asked at {stop:.3f}; the last sound ended at {last['end']:.3f}: {round((last['end'] - stop) * 1000)} ms later")
except OSError:
    pass
try:
    cue = float(open(d + "/cue_at").read())
except OSError:
    cue = None
if cue is not None:
    # 第二段文件开头静多久：头一个均方根过 0.01 的 10 毫秒（和 talk_measure.py 不是同一种声音，只作参考）。
    import wave, struct
    with wave.open(d + "/after.wav", "rb") as w:
        raw = w.readframes(w.getnframes())
    values = struct.unpack(f"<{len(raw) // 2}h", raw)
    lead = None
    for i in range(0, len(values) - 160, 160):
        frame = values[i:i + 160]
        if (sum(v * v for v in frame) / 160) ** 0.5 / 32768 > 0.01:
            lead = i / 16
            break
    print(f"cue written at {cue:.3f}; the second part starts with {lead} ms of quiet (fed from the block after the cue, blocks are 32 ms)")
    ducked = [s for s in said if s.get("duck") and s["duck"]["at"] >= cue]
    if ducked:
        s = ducked[0]
        duck = s["duck"]
        print(f"cue -> duck: {round((duck['at'] - cue) * 1000)} ms (ratio {duck['ratio']})")
        if "stopped_after_ms" in duck:
            print(f"cue -> stop: {round((duck['at'] - cue) * 1000) + duck['stopped_after_ms']} ms (the sentence stopped {duck['stopped_after_ms']} ms after the duck)")
        if "back_after_ms" in duck:
            print(f"cue -> volume back: {round((duck['at'] - cue) * 1000) + duck['back_after_ms']} ms; that sentence ended at {s['end']:.3f}")
        later = [x for x in said if x["start"] > s["end"]]
        print(f"sentences after the ducked one: {len(later)}")
    else:
        print("no duck after the cue")
EOF
if [ -n "$LIVE" ]; then
  echo "--- fake live: calls (method, result or error)"
  python3 -I -c "
import json,sys
for l in open(sys.argv[1]):
    d=json.loads(l)
    if 'method' in d: print(d['at'], d['method'], json.dumps(d['params'], ensure_ascii=False)[:160], '->', json.dumps(d.get('result', d.get('error')), ensure_ascii=False)[:160])
" $D/live/calls.jsonl
  echo "--- fake live: events pushed by the trial (fake-stage.event)"
  python3 -I -c "
import json,sys
for l in open(sys.argv[1]):
    d=json.loads(l)
    for e in d['params'].get('events', []): print(d['at'], json.dumps(e, ensure_ascii=False))
" $D/live/received.jsonl 2>/dev/null
  case $SC in paid|runaway|saytool|saytext|aside|parallel|lanes|silent|stopall|ownerlane|longtask|longsilent|resume|resumeowner|typed|report|cleared|twice|duck|blip|stop|scene|readout|banned|pace|cap|press|strict|giveway|recall|correct|look|leak|both|after)
    echo "--- units (LV-43): caption events, order, gaps, lanes, busy"
    python3 -I $V/tools/e2e/units_report.py $D $MIYU_HOME ;;
  esac
  case $SC in typed|report|cleared|twice)
    echo "--- LV-51: cleared events, the voice note after the clear, the turns"
    echo "cleared events: $(grep -a -o '"kind":"cleared"[^}]*' $D/live/received.jsonl 2>/dev/null | head -5 | tr '\n' ' ')"
    echo "voice notes in the sessions: $(cat $MIYU_HOME/root/sessions/*/0*.jsonl 2>/dev/null | grep -a -c 'Replies in this session are spoken aloud')"
    python3 -I - $D/chat.log <<'PY'
import json, sys
for line in open(sys.argv[1]):
    r = json.loads(line)
    if not r.get("tools"):
        continue
    last = json.dumps(r["messages"][-1], ensure_ascii=False)
    whole = json.dumps(r["messages"], ensure_ascii=False)
    for word in ("自动压缩", "压缩以后", "清空以后", "短三", "两份吗"):
        if word in last:
            note = whole.find("Replies in this session are spoken aloud")
            check = whole.find("</conversation-checkpoint>")
            where = "none" if note < 0 else ("after the checkpoint" if check >= 0 and note > check else "no checkpoint before it" if check < 0 else "before the checkpoint")
            print(f"the request for {word}: voice notes in it: {whole.count('Replies in this session are spoken aloud')} ({where})")
PY
    grep -a -E '"kind":"(start|delete|cleared)"|Stopped|Round \{' $MIYU_HOME/var/lib/voice-assistant/talk.log 2>/dev/null | cut -c1-200 | tail -25 ;;
  esac
  case $SC in resume|resumeowner|duck|typed|correct)
    echo "--- resume (LV-47): held, interrupts, the heard fact"
    echo "said held: $(grep -a -o '"outcome":"held"' $D/live/received.jsonl 2>/dev/null | wc -l)"
    echo "round interrupted: $(grep -a -o '"state":"interrupted"' $D/live/received.jsonl 2>/dev/null | wc -l)"
    echo "session.interrupt by the trial: $(grep -a -c '"kind":"interrupt"' $MIYU_HOME/var/lib/voice-assistant/talk.log 2>/dev/null)"
    echo "the heard fact in the sessions: $(cat $MIYU_HOME/root/sessions/*/0*.jsonl 2>/dev/null | grep -a -c 'cut in while you were speaking')"
    # 施工 LV-76：停下的那一句以后有没有再播过、后来念的是什么、那一轮的当前情况。
    python3 -I - $D <<'EOF'
import json, sys
events = [e for l in open(sys.argv[1] + "/live/received.jsonl") for e in json.loads(l)["params"].get("events", [])]
held = [i for i, e in enumerate(events) if e["kind"] == "said" and e["outcome"] == "held"]
if held:
    first = events[held[0]]
    later = [e for e in events[held[0]:] if e["kind"] == "saying"]
    old = [e["text"] for e in later if e["round"] == first["round"]]
    print(f"said again by the interrupted round {first['round']} after it was held: {old}")
    print(f"said by later rounds: {[(e['round'], e['text']) for e in later if e['round'] != first['round']]}")
    print(f"rounds: {[(e['round'], e['state'], e.get('seqs')) for e in events if e['kind'] == 'round']}")
EOF
    echo "the cut-off tail in the sessions: $(cat $MIYU_HOME/root/sessions/*/0*.jsonl 2>/dev/null | grep -a -c 'You were cut off before you finished')"
    grep -a -E 'Park|Resume|Hold|CutOff' $MIYU_HOME/var/lib/voice-assistant/talk.log 2>/dev/null | grep -a -o '"at":[0-9]*,"entry":"Floor(Note { what: [A-Za-z]*([0-9]*)' | cut -c1-120 ;;
  esac
  if [ $SC = both ]; then
    echo "--- both (LV-83): both lines judged, started over, said"
    grep -a -o -E '"at":[0-9]*,"entry":"(Floor\(Note \{ what: (Merge|Interrupt|Start|Unsaid)|Saying|Judged)[^}]*' $MIYU_HOME/var/lib/voice-assistant/talk.log | cut -c1-200
    grep -a -h -o 'These sentences were prepared but not spoken[^"]*' $MIYU_HOME/root/sessions/*/0*.jsonl
  fi
  if [ $SC = after ]; then
    echo "--- after (LV-84): why each line was for the AI, the notes in the sessions"
    grep -a -o -E '"entry":"Judged[^}]*\}' $MIYU_HOME/var/lib/voice-assistant/talk.log | cut -c1-200
    grep -a -h -o -E '[^ >"]+ (spoke right after you did|just spoke to you)[^<"]*|It is unclear whether[^<"]*' $MIYU_HOME/root/sessions/*/0*.jsonl | sort | uniq -c
  fi
  if [ $SC = look ]; then
    echo "--- look (LV-79): asked, answered, responded"
    python3 -I - $D $MIYU_HOME <<'EOF'
import json, sys
d, home = sys.argv[1:]
asked = [json.loads(l) for l in open(d + "/live/received.jsonl") if '"fake-stage.look"' in l]
print("asked:", [(a["params"].get("owner"), sorted(a["params"])) for a in asked])
rows = [json.loads(l) for l in open(home + "/var/lib/voice-assistant/talk.log")]
print("got:", [(r["got"], r["ms"]) for r in rows if r["kind"] == "look"])
print("responds:", [r["to"] for r in rows if r["kind"] == "respond"])
events = [e for l in open(d + "/live/received.jsonl") for e in (json.loads(l).get("params") or {}).get("events", [])]
print("rounds:", [(e["round"], e["state"], e.get("seqs")) for e in events if e["kind"] == "round"])
print("said:", [e["text"] for e in events if e["kind"] == "saying"])
EOF
  fi
  if [ $SC = pace ]; then
    echo "--- pace (LV-17): plain_after_ms in conversation.status, and the gap between the two plain rounds"
    python3 -I - $D <<'EOF'
import json, sys
d = sys.argv[1]
for l in open(d + "/live/calls.jsonl"):
    c = json.loads(l)
    p = c.get("params") or {}
    if c.get("method") == "bus.call" and p.get("method") in ("scene", "status"):
        r = c.get("result", c.get("error")) or {}
        shown = f"plain_after_ms = {r.get('plain_after_ms')}" if p["method"] == "status" else json.dumps(r, ensure_ascii=False)[:80]
        print(c["at"], p["method"], json.dumps(p.get("params"), ensure_ascii=False)[:120], "->", shown)
events = []
for l in open(d + "/live/received.jsonl"):
    events += json.loads(l)["params"].get("events", [])
started = [e for e in events if e["kind"] == "round" and e["state"] == "started"]
if len(started) < 2:
    print(f"only {len(started)} round(s) started")
    sys.exit()
first, second = started[0], started[1]
said = [e["at"] for e in events if e["kind"] == "said" and e["round"] == first["round"]]
if not said:
    print(f"round {first['round']} said nothing")
    sys.exit()
gap = second["at"] - max(said)
# 两个时刻是各自读墙钟、截成毫秒记下的，同一时刻的两个戳会差 1 毫秒，所以放 5 毫秒的余量。
verdict = "not shorter than 6000" if gap >= 6000 - 5 else "SHORTER than 6000"
print(f"round {first['round']} last said at {max(said)}; round {second['round']} started at {second['at']}: {gap} ms later ({verdict})")
# 录音里的声音（比「播完了」早一点结束）：第二轮开始以前的最后一句结束到第二轮开始。
heard = [json.loads(l) for l in open(d + "/measure.json") if '"start"' in l]
before = [s for s in heard if s["end"] * 1000 <= second["at"]]
if before:
    print(f"in the recording the last sound before round {second['round']} ended {round(second['at'] - before[-1]['end'] * 1000)} ms before it started")
EOF
  fi
  if [ $SC = runaway ]; then
    echo "--- runaway (LV-19): model requests, events"
    python3 -I - $D <<'PY'
import json, sys
d = sys.argv[1]
reqs = [json.loads(l) for l in open(d + "/chat.log")]
reqs = [r for r in reqs if not r["behavior"].get("side")]
tools = [r for r in reqs if r["behavior"].get("tool") == "history"]
text = [r for r in reqs if r["behavior"].get("chunks")]
other = len(reqs) - len(tools) - len(text)
print(f"model requests: {len(reqs)}; answered with the history tool: {len(tools)}; with text: {len(text)}; other: {other}")
events = []
for l in open(d + "/live/received.jsonl"):
    events += json.loads(l)["params"].get("events", [])
print("runaway events (LV-43: none expected):", [e for e in events if e["kind"] == "runaway"])
print("dropped events:", [e for e in events if e["kind"] == "dropped"])
print("round events:", [(e["round"], e["state"]) for e in events if e["kind"] == "round"])
print("saying:", [(e["round"], e["text"]) for e in events if e["kind"] == "saying"])
if tools and text:
    print(f"last history answer at {tools[-1]['t']:.3f}; the text answer at {text[0]['t']:.3f}")
PY
    echo "--- miyu listen status right after the runaway (lines with interrupt or cancel)"; grep -a -E 'interrupt|cancel' $D/status-runaway.txt | cut -c1-300
  fi
  if [ $SC = aside ]; then
    echo "--- aside (LV-21): tts requests, events, the gap before the second round"
    python3 -I - $D <<'PY'
import json, sys
d = sys.argv[1]
try:
    tts = [json.loads(l) for l in open(d + "/tts.log")]
except OSError:
    tts = []
print(f"tts requests: {len(tts)}:", [r["body"].get("input") for r in tts])
events = []
for l in open(d + "/live/received.jsonl"):
    events += json.loads(l)["params"].get("events", [])
rounds = [(e["round"], e["state"], e["at"]) for e in events if e["kind"] == "round"]
print("round events:", [(r, s) for r, s, _ in rounds])
print("saying:", [(e["round"], e["text"]) for e in events if e["kind"] == "saying"])
print("said:", [(e["round"], e["outcome"]) for e in events if e["kind"] == "said"])
print("withheld:", [e for e in events if e["kind"] == "withheld"])
first = rounds[0][0] if rounds else None
print(f"events of round {first} other than round:", [e["kind"] for e in events if e.get("round") == first and e["kind"] != "round"])
silent = [at for r, s, at in rounds if r == first and s == "silent"]
second = [at for r, s, at in rounds if r != first and s == "started"]
if silent and second:
    print(f"round {first} silent at {silent[0]}; the next round started at {second[0]}: {second[0] - silent[0]} ms later")
PY
  fi
  if [ $SC = cap ]; then
    echo "--- cap (LV-23): status, tts requests, events, sentences in the recording, the next model request"
    python3 -I - $D <<'PY'
import json, sys
d = sys.argv[1]
for l in open(d + "/live/calls.jsonl"):
    c = json.loads(l)
    p = c.get("params") or {}
    if c.get("method") == "bus.call" and p.get("method") == "status":
        r = c.get("result", c.get("error")) or {}
        print(c["at"], "status -> speak_max_ms =", r.get("speak_max_ms"))
first = ["第一句说完了。", "第二句说完了。", "第三句说完了。", "第四句说完了。", "第五句说完了。"]
try:
    tts = [json.loads(l) for l in open(d + "/tts.log")]
except OSError:
    tts = []
inputs = [r["body"].get("input") for r in tts]
print(f"tts requests: {len(tts)}; of the first round: {sum(1 for i in inputs if i in first)}:", inputs)
events = []
for l in open(d + "/live/received.jsonl"):
    events += json.loads(l)["params"].get("events", [])
print("capped events:", [e for e in events if e["kind"] == "capped"])
print("round events:", [(e["round"], e["state"]) for e in events if e["kind"] == "round"])
print("saying:", [(e["round"], e["text"]) for e in events if e["kind"] == "saying"])
print("said:", [(e["round"], e["id"], e["outcome"]) for e in events if e["kind"] == "said"])
started = [e for e in events if e["kind"] == "round" and e["state"] == "started"]
heard = [json.loads(l) for l in open(d + "/measure.json") if '"start"' in l]
if len(started) >= 2:
    before = [s for s in heard if s["end"] * 1000 <= started[1]["at"]]
    print(f"sentences in the recording before round {started[1]['round']} started: {len(before)}",
          [(round(s["start"], 3), round(s["end"] - s["start"], 3), s.get("f")) for s in before])
else:
    print(f"only {len(started)} round(s) started; sentences in the recording: {len(heard)}")
reqs = [json.loads(l) for l in open(d + "/chat.log")]
reqs = [r for r in reqs if not r["behavior"].get("side")]
print(f"model requests: {len(reqs)}")
for i, r in enumerate(reqs):
    texts = []
    for m in r["messages"]:
        c = m.get("content")
        if isinstance(c, list):
            c = " ".join(x.get("text", "") for x in c if isinstance(x, dict))
        if isinstance(c, str) and "prepared but not spoken" in c:
            texts.append(c[c.find("These sentences"):][:200])
    print(f"request {i + 1} answered {json.dumps(r['behavior'], ensure_ascii=False)[:60]}; prepared-but-not-spoken: {texts}")
PY
    echo "--- miyu listen status right after the cap (lines with Capped)"; grep -a Capped $D/status-cap.txt | cut -c1-300
  fi
  echo "--- trial journal: judged lines and scene notes"
  grep -a -E '"kind":"(scene|write|start|respond|voice|cancel)"|Judged|Withheld|Banned|Aside|Capped|"kind":"(interrupt|delete)"' $MIYU_HOME/var/lib/voice-assistant/talk.log 2>/dev/null | cut -c1-400
fi
if [ $SC = people ]; then
  echo "--- people (LV-33): enrollment status once a second, then the list"
  python3 -I - $D <<'PY'
import json, sys
d = sys.argv[1]
rows = []
for l in open(d + "/enroll-status.log"):
    at, rest = l.split(" ", 1)
    rows.append((float(at), json.loads(rest.split(" ", 1)[1])))
for at, s in rows:
    print(f"{at:.3f} state={s.get('state')} voiced_ms={s.get('voiced_ms')} target_ms={s.get('target_ms')} level={s.get('level', 0):.2f}"
          + (f" error={s['error']}" if 'error' in s else ""))
voiced = [s.get("voiced_ms", 0) for _, s in rows]
print("voiced_ms never went down:", all(b >= a for a, b in zip(voiced, voiced[1:])), "; went up:", len(voiced) > 1 and voiced[-1] > voiced[0])
print("last state:", rows[-1][1].get("state") if rows else None, "; person:", json.dumps(rows[-1][1].get("person"), ensure_ascii=False) if rows else None)
people = json.loads(open(d + "/people-list.txt").read().split(" ", 1)[1])["people"]
one = [p for p in people if p["name"] == "小林"]
print("in the list:", json.dumps(one, ensure_ascii=False), "; note and owner as asked:", bool(one) and one[0]["note"] == "常来连麦的朋友" and one[0]["owner"] is True)
PY
  echo "--- trial journal: people, rounds started while enrolling"
  grep -a -E '"kind":"(people|respond|start)"|Judged' $MIYU_HOME/var/lib/voice-assistant/talk.log 2>/dev/null | cut -c1-300
fi
echo "--- trial stderr"; tail -5 $MIYU_HOME/var/log/voice-assistant/stderr 2>/dev/null
echo "--- notifications or chimes in the core log: $(grep -c -i -E 'notice|chime' $D/core.log)"
