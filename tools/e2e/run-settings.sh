#!/usr/bin/env bash
# 语音助手的配置页引用朗读的音色、语速、每个人格的音色（施工 VO-51，核心 PK-11）对真核心：装上三个包，看 config.schema 里这三项
# 在朗读、语音助手两组各一行（语音助手那一行带 declared_by say）；改一项以后从两组的行（同一个键）读到的是同一个值。
# MIYU_CORE 是编好的核心检出（debug、release 都行，PROFILE 照包的程序，默认 debug）；数据根、HOME 都在沙箱里，不碰真麦克风、音箱。
set -u
S=${MIYU_VOICE_E2E:?set MIYU_VOICE_E2E to a scratch folder}
CORE=${MIYU_CORE:?set MIYU_CORE to a built core checkout}
M=$CORE/target/${CORE_PROFILE:-debug}/miyu
V=$(cd "$(dirname "$0")/../.." && pwd)
B=$V/target/${PROFILE:-debug}
export MIYU_HOME=$S/set-home HOME=$S/set-user XDG_RUNTIME_DIR=$S/set-run MIYU_RESOURCES=$CORE/resources ALSA_CONFIG_PATH=/dev/null
export MIYU_VOICE_TEST_NOTICES=$S/set-notices.log MIYU_VOICE_TEST_CHIMES=$S/set-chimes.log
rm -rf $MIYU_HOME $HOME $S/set-pkg; mkdir -p $MIYU_HOME $HOME $XDG_RUNTIME_DIR; chmod 700 $XDG_RUNTIME_DIR
for id in voice-input say voice-assistant; do mkdir -p $S/set-pkg/$id/bin; cp $V/package/$id/package.toml $S/set-pkg/$id/; cp $B/miyu-$id $S/set-pkg/$id/bin/; done
$M core start >/dev/null 2>&1
# 核心的进程号：环境里的 MIYU_HOME 是这个沙箱的那一个（停的时候只按进程号停）。
CP=$(for p in /proc/[0-9]*; do tr '\0' '\n' < $p/environ 2>/dev/null | grep -qx "MIYU_HOME=$MIYU_HOME" && [ "$(basename "$(readlink $p/exe)")" = miyu ] && echo ${p#/proc/}; done 2>/dev/null | head -1)
trap '[ -n "$CP" ] && kill $CP 2>/dev/null; wait 2>/dev/null' EXIT
echo "--- core: $($M --version 2>&1 | head -1), pid ${CP:-none}"
mkdir -p $MIYU_HOME/var/cache/voice-assistant
[ -d $S/va-cache ] && cp -r $S/va-cache/* $MIYU_HOME/var/cache/voice-assistant/
for id in voice-input say voice-assistant; do echo "--- install $id: $($M pkg install --yes $S/set-pkg/$id 2>&1 | tail -1)"; done
rows() {
  HEAD_FULL=1 python3 -I $V/tools/e2e/head.py $MIYU_HOME 'config.schema {}' | python3 -I -c "
import json, sys
schema = json.loads(sys.stdin.read().partition(' ')[2])
for item in schema.get('items', []):
    if item.get('key') in ('say.voice', 'say.speed', 'say.personas'):
        print(' ', item['key'], '| group', item.get('group'), '| declared_by', item.get('declared_by'), '| type', item.get('type'))"
}
echo "--- config.schema rows for the three keys"; rows
c() { $M config set "$@" 2>&1 | tail -1; }
echo "--- change them (one key each, the page of either package writes it)"
c say.voice female-shaonv; c say.speed 1.3; c say.personas '[{"persona": "cat", "voice": "nova", "speed": 1.2}]'
echo "--- config.get"
HEAD_FULL=1 python3 -I $V/tools/e2e/head.py $MIYU_HOME 'config.get {"keys": ["say.voice", "say.speed", "say.personas"]}' | python3 -I -c "
import json, sys
got = json.loads(sys.stdin.read().partition(' ')[2])
for key, item in got['items'].items():
    print(' ', key, '=', json.dumps(item.get('value'), ensure_ascii=False))"
echo "--- the assistant's own config has none of them (it reads say.* with config.get if it needs to)"
grep -c 'voice-assistant\.\(voice\|speed\|personas\)' $MIYU_HOME/etc/config.toml 2>/dev/null || true
