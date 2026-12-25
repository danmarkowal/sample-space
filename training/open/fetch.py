"""fetch.py <url> <out> [parts] [limit bytes]: downloads in parallel ranges, resuming finished parts."""
import sys, os, time, urllib.request, concurrent.futures as cf
url, out = sys.argv[1:3]; parts = int(sys.argv[3]) if len(sys.argv) > 3 else 8; limit = int(float(sys.argv[4])) if len(sys.argv) > 4 else None
def get(a, b, tries=12):
    for t in range(tries):
        try:
            q = urllib.request.Request(url, headers={'Range': f'bytes={a}-{b}', 'User-Agent': 'curl/8'})
            with urllib.request.urlopen(q, timeout=60) as r:
                total = int(r.headers['Content-Range'].split('/')[1]); d = r.read()
            if len(d) == min(b, total - 1) - a + 1: return d, total
        except Exception as e:
            err = e
            if "429" in str(e): print("429", a, e.headers.get("Retry-After"), flush=True); time.sleep(20)
        time.sleep(3 * (t + 1))
    print("gave up", a, err, flush=True); raise err
total = get(0, 0)[1]; size = min(total, limit or total); step = 16 << 20
if not os.path.exists(out + '.part'): open(out + '.part', 'wb').truncate(size)
done = set(map(int, open(out + '.done').read().split())) if os.path.exists(out + '.done') else set()
log = open(out + '.done', 'a'); f = open(out + '.part', 'r+b'); t0 = time.time()
def one(i): return i, get(i, min(i + step, size) - 1)[0]
with cf.ThreadPoolExecutor(parts) as ex:
    for r in cf.as_completed([ex.submit(one, i) for i in range(0, size, step) if i not in done]):
        i, d = r.result(); f.seek(i); f.write(d); f.flush(); log.write(f'{i}\n'); log.flush()
f.close(); os.rename(out + '.part', out); print(out, size / 1e6, 'MB', round(time.time() - t0), 's')
