# 实时的假音箱，带录音（施工 LV-5，照 pace.py 改的副本）：ALSA 的 file 插件把放出来的 wav 写进管道，这里照 wav 头里的
# 每秒字节数读（放 2 秒的就真要 2 秒），同时把每 10 毫秒的声音量成一行：这段声音「放出来」的时刻、均方根、过零次数。
#   python3 -I record_paced.py <管道> <输出目录>
# 输出目录里：frames.tsv（t、rms、peak、crossings，单声道合成以后算），opens.log（每次打开、关上的时刻和格式），
# audio-<n>.raw（第 n 次打开放出来的原样数据，每次最多 64 MiB）。
# 管道的缓冲调到最小（4 KiB），写的一头最多超前这么多；「放出来」的时刻照「上一块放完的时刻」和「读到的时刻」取晚的算，
# 写得比实时慢的（欠载）也不会把时刻算早。
import fcntl, json, os, struct, sys, time

fifo, out = sys.argv[1], sys.argv[2]
os.makedirs(out, exist_ok=True)
frames = open(os.path.join(out, "frames.tsv"), "a", buffering=1)
opens = open(os.path.join(out, "opens.log"), "a", buffering=1)


def header(f):
    """读到 data 块为止，交回 (格式, 声道, 采样率, 位深)。"""
    if f.read(12)[:4] != b"RIFF":
        return None
    fmt = None
    while True:
        head = f.read(8)
        if len(head) < 8:
            return None
        kind, size = head[:4], struct.unpack("<I", head[4:])[0]
        if kind == b"data":
            return fmt
        body = f.read(size + (size % 2))
        if kind == b"fmt ":
            tag, channels, rate, _, _, bits = struct.unpack("<HHIIHH", body[:16])
            fmt = (tag, channels, rate, bits)


def samples(chunk, tag, bits):
    if tag == 3 and bits == 32:
        return struct.unpack(f"<{len(chunk) // 4}f", chunk[: len(chunk) // 4 * 4])
    if bits == 16:
        return [v / 32768 for v in struct.unpack(f"<{len(chunk) // 2}h", chunk[: len(chunk) // 2 * 2])]
    if bits == 32:
        return [v / 2147483648 for v in struct.unpack(f"<{len(chunk) // 4}i", chunk[: len(chunk) // 4 * 4])]
    return []


while True:
    with open(fifo, "rb", buffering=0) as f:
        try:
            fcntl.fcntl(f.fileno(), fcntl.F_SETPIPE_SZ, 4096)
        except OSError:
            pass
        fmt = header(f)
        if not fmt:
            continue
        tag, channels, rate, bits = fmt
        width = bits // 8 * channels
        window = rate // 100
        opened = time.time()
        opens.write(json.dumps({"open": round(opened, 3), "tag": tag, "channels": channels, "rate": rate, "bits": bits}) + "\n")
        raw = open(os.path.join(out, f"audio-{sum(1 for _ in open(os.path.join(out, 'opens.log')))}.raw"), "wb")
        kept = 0
        clock = opened
        pending = []
        crossings = 0
        sumsq = 0.0
        last = 0.0
        played = 0
        leftover = b""
        while True:
            chunk = f.read(4096)
            if not chunk:
                break
            now = time.time()
            if kept < 64 << 20:
                raw.write(chunk)
                kept += len(chunk)
            chunk = leftover + chunk
            whole = len(chunk) // width * width
            leftover = chunk[whole:]
            values = samples(chunk[:whole], tag, bits)
            # 这一块从什么时候开始放：上一块放完的时刻和读到的时刻取晚的。
            clock = max(clock, now)
            for i in range(0, len(values), channels):
                v = sum(values[i:i + channels]) / channels
                pending.append(v)
                if len(pending) == window:
                    rms = (sum(x * x for x in pending) / window) ** 0.5
                    peak = max(abs(x) for x in pending)
                    zc = sum(1 for a, b in zip([last] + pending[:-1], pending) if (a < 0) != (b < 0))
                    last = pending[-1]
                    t = clock + played / rate
                    frames.write(f"{t:.3f}\t{rms:.4f}\t{zc}\t{peak:.4f}\n")
                    played += window
                    pending = []
            ahead = clock + played / rate - time.time()
            # played 是从 clock 起算的：clock 往前挪的时候一起清零。
            clock, played = clock + played / rate, 0
            if ahead > 0:
                time.sleep(ahead)
        raw.close()
        opens.write(json.dumps({"close": round(time.time(), 3)}) + "\n")
