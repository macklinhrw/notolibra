"""Offline test of learned word->tag associations for note tag suggestions.

Leave-one-out over a vault: hide a note's tags, rank the vault's tags for it
(1) like `rank_tags` in native/crates/note_model/src/suggest.rs does today
(named in text, shared words, tags on related notes, popularity), (2) by
words that notes carrying each tag use far more than the rest of the vault,
(3) both. Reports where the hidden tags land. Read-only; nothing in the app.

usage: python3 -I eval.py VAULT [--tag second-brain] [--show N]
"""
import math, os, re, sys, collections

STOP = set("""about above after again against also although always among another anything around because been before being below between both cannot could does doing done down during each either else enough even ever every everything few first from further gets getting give goes going gone good have having here however into itself just keep know last less like likely made make makes making many maybe might more most much must need needs never next nothing often once only other others ought over own part perhaps please quite rather really same says seem seems should since some something still such sure take than that their theirs them themselves then there these they thing things think this those though through thus together too under until upon used uses using very want wants well were what whatever when where whether which while will with within without would yeah your yours yourself lets it's that's don't doesn't can't isn't i'm i've we're you're""".split())
STOP |= set("monday tuesday wednesday thursday friday saturday sunday january february march april june july august september october november december".split())
UNIQUE = "unique-note"
WORD = re.compile(r"[\w']+")
INLINE_TAG = re.compile(r"(?<![\w&/])#([\w/\-]+)")
URL = re.compile(r"\S*://\S*|www\.\S+")
LINK = re.compile(r"\[\[([^\]|#^]+)[^\]]*\]\]")

def read_note(path):
    text = open(path, encoding="utf-8", errors="replace").read()
    tags, body = [], text
    if text.startswith("---\n"):
        end = text.find("\n---", 4)
        if end > 0:
            fm, body = text[4:end], text[end + 4:]
            m = re.search(r"^tags:(.*)$", fm, re.M)
            if m:
                rest = m.group(1).strip()
                if rest.startswith("["):
                    tags += [t.strip(" '\"") for t in rest.strip("[]").split(",")]
                elif rest:
                    tags.append(rest.strip("'\""))
                else:
                    for line in fm[m.end():].split("\n")[1:]:
                        if line.strip().startswith("["):
                            tags += [t.strip(" '\"") for t in line.strip().strip("[]").split(",")]
                            break
                        lm = re.match(r"^\s*-\s*(.*)$", line)
                        if not lm:
                            break
                        tags.append(lm.group(1).strip().strip("'\""))
    tags += INLINE_TAG.findall(body)
    links = [l.strip().split("/")[-1].lower() for l in LINK.findall(body)]
    body = INLINE_TAG.sub(" ", body)  # the tag itself is what we hide
    tags = {t.strip().lstrip("#").lower() for t in tags if t.strip().lstrip("#") and not t.strip().lstrip("#").isdigit()}
    return tags, body, links

def words_of(body):
    body = URL.sub(" ", body)
    out = collections.Counter()
    for w in WORD.findall(body.lower()):
        w = w.strip("'")
        if len(w) >= 4 and not w.isdigit() and w not in STOP:
            out[w] += 1
    return out

def keywords(counts, limit=40):
    return [w for w, _ in sorted(counts.items(), key=lambda kv: (-kv[1], -len(kv[0])))[:limit]]

def similar(a, b):
    if a == b: return True
    shared = 0
    for x, y in zip(a, b):
        if x != y: break
        shared += 1
    return shared >= 4 and shared + 1 >= min(len(a), len(b))

def main():
    args = sys.argv[1:]
    vault = args[0]
    focus = args[args.index("--tag") + 1] if "--tag" in args else "second-brain"
    show = int(args[args.index("--show") + 1]) if "--show" in args else 8
    notes = []
    for root, dirs, files in os.walk(vault):
        dirs[:] = [d for d in dirs if not d.startswith(".")]
        for f in files:
            if f.endswith(".md"):
                p = os.path.join(root, f)
                tags, body, links = read_note(p)
                title = re.sub(r"^[\d_.-]{12,}\s*-?\s*", "", f[:-3])
                wc = words_of(title + "\n" + body)
                notes.append(dict(path=os.path.relpath(p, vault), stem=f[:-3].lower(), tags=tags, body=body.lower(), words=wc, wset=set(wc), links=links))
    N = len(notes)
    tag_count = collections.Counter(t for n in notes for t in n["tags"])
    df = collections.Counter(w for n in notes for w in n["wset"])
    co = collections.defaultdict(collections.Counter)  # word -> tag -> notes
    for n in notes:
        for w in n["wset"]:
            for t in n["tags"]:
                co[w][t] += 1
    idf = {w: math.log(N / c) for w, c in df.items()}
    # inverted index for "related candidates" (stand-in for the app's search)
    inv = collections.defaultdict(list)
    for i, n in enumerate(notes):
        for w in n["wset"]:
            inv[w].append(i)
    by_stem = {n["stem"]: i for i, n in enumerate(notes)}

    def learned(i):
        """Tag -> (score, top words): per word, smoothed log odds of the tag
        given the word vs without it, counts excluding this note."""
        n = notes[i]
        own = n["tags"]
        scores = collections.defaultdict(list)
        for w in n["wset"]:
            dfw = df[w] - 1
            if dfw < 2: continue
            for t, c in co[w].items():
                c_t = c - (t in own)
                n_t = tag_count[t] - (t in own)
                if c_t < 2 or n_t < 3 or t == UNIQUE: continue
                p_in = (c_t + 0.5) / (n_t + 1)
                p_out = (dfw - c_t + 0.5) / (N - 1 - n_t + 1)
                llr = math.log(p_in / p_out)
                if llr > 0: scores[t].append((llr * min(1.0, c_t / 3), w))
        out = {}
        for t, lst in scores.items():
            lst.sort(reverse=True)
            out[t] = (sum(s for s, _ in lst[:10]), [w for _, w in lst[:4]])
        return out

    # tf-idf vectors (log tf), unit length
    vec = []
    for n in notes:
        v = {w: (1 + math.log(c)) * idf[w] for w, c in n["words"].items() if df[w] >= 2}
        norm = math.sqrt(sum(x * x for x in v.values())) or 1
        vec.append({w: x / norm for w, x in v.items()})
    centroid = collections.defaultdict(collections.Counter)  # tag -> summed vectors
    for i, n in enumerate(notes):
        for t in n["tags"]:
            for w, x in vec[i].items():
                centroid[t][w] += x
    cnorm2 = {t: sum(x * x for x in c.values()) for t, c in centroid.items()}

    def rocchio(i):
        """Cosine of the note to each tag's summed note vectors (this note taken out)."""
        n, v = notes[i], vec[i]
        out = {}
        for t, c in centroid.items():
            if t == UNIQUE or tag_count[t] - (t in n["tags"]) < 2: continue
            mine = t in n["tags"]
            dot = sum(x * (c.get(w, 0) - (x if mine else 0)) for w, x in v.items())
            if dot <= 0: continue
            n2 = cnorm2[t] - (2 * sum(x * c.get(w, 0) for w, x in v.items()) - 1 if mine else 0)
            out[t] = dot / math.sqrt(max(n2, 1e-9))
        return out

    def knn(i, k=25):
        """Tags of the k most similar notes, weighted by similarity."""
        v = vec[i]
        sims = collections.Counter()
        for w, x in v.items():
            if df[w] > 1500: continue
            for j in inv[w]:
                if j != i: sims[j] += x * vec[j].get(w, 0)
        out = collections.Counter()
        for j, sim in sims.most_common(k):
            for t in notes[j]["tags"]:
                if t != UNIQUE: out[t] += sim
        return out

    def current(i):
        """Approximation of today's rank_tags."""
        n = notes[i]
        own = n["tags"]
        kws = keywords(n["words"])
        most = max(c - (t in own) for t, c in tag_count.items() if t != UNIQUE)
        # candidates: idf-weighted keyword overlap + links either way
        cand = collections.Counter()
        for w in kws:
            hits = inv[w]
            if len(hits) > 400: continue
            for j in hits:
                if j != i: cand[j] += 1 / math.log(math.e + len(hits))
        for l in n["links"]:
            j = by_stem.get(l)
            if j is not None and j != i: cand[j] += 2
        top = cand.most_common(20)
        best = top[0][1] if top else 0
        near = collections.Counter()
        for j, s in top:
            for t in notes[j]["tags"]: near[t] += s / best
        out = {}
        for t, c in tag_count.items():
            c -= t in own
            if c <= 0 or t == UNIQUE: continue
            s = math.log(1 + c) / math.log(1 + most)
            spaced = re.sub(r"[-_/]", " ", t)
            if (t in n["body"] or spaced in n["body"]) and (re.search(r"\b" + re.escape(t) + r"\b", n["body"]) or re.search(r"\b" + re.escape(spaced) + r"\b", n["body"])):
                s += 2
            else:
                parts = [p for p in re.split(r"\W+", spaced) if len(p) >= 4]
                found = sum(1 for p in parts if any(similar(w, p) for w in kws))
                if parts and found: s += 1.5 * found / len(parts)
            s += min(near[t], 3.0)
            out[t] = s
        return out

    def ranks(scores, own):
        order = sorted(scores, key=lambda t: (-scores[t], -tag_count[t], t))
        pos = {t: k + 1 for k, t in enumerate(order)}
        return {t: pos.get(t, 10**6) for t in own}

    targets = [i for i, n in enumerate(notes) if (n["tags"] - {UNIQUE}) and n["wset"] and not n["path"].startswith("Web bookmarks/")]
    results = collections.defaultdict(list)  # method -> [(note, tag, rank)]
    focus_rows = []
    for i in targets:
        own = notes[i]["tags"] - {UNIQUE}
        own = {t for t in own if tag_count[t] >= 3}  # a tag seen once or twice can't be learned
        if not own: continue
        cur = current(i)
        lr = learned(i)
        lscore = {t: v[0] for t, v in lr.items()}
        comb = dict(cur)
        top_l = max(lscore.values(), default=0) or 1
        for t, v in lscore.items():
            comb[t] = comb.get(t, 0) + 3.0 * v / top_l
        ro = rocchio(i); kn = knn(i)
        def mix(extra, w=3.0):
            m = dict(cur); top = max(extra.values(), default=0) or 1
            for t, v in extra.items(): m[t] = m.get(t, 0) + w * v / top
            return m
        rs = {"current": ranks(cur, own), "learned": ranks(lscore, own), "combined": ranks(comb, own),
              "rocchio": ranks(ro, own), "cur+rocchio": ranks(mix(ro), own), "cur+roc x8": ranks(mix(ro, 8.0), own), "cur+roc x20": ranks(mix(ro, 20.0), own), "knn": ranks(kn, own), "cur+knn": ranks(mix(kn), own)}
        for m, r in rs.items():
            for t, k in r.items():
                results[m].append((notes[i]["path"], t, k))
        if focus in own:
            focus_rows.append((notes[i]["path"], rs["current"][focus], rs["rocchio"][focus], rs["cur+rocchio"][focus], rs["cur+roc x8"][focus], rs["cur+roc x20"][focus], rs["knn"][focus], 0, lr.get(focus, (0, []))[1]))

    def summary(rows, label):
        print(f"\n{label}: {len(rows) // 3 if False else len([r for r in rows])} hidden tags")
    unique = lambda p: "01 Inbox" in p
    for scope, keep in [("all tagged notes", lambda p: True), ("unique notes (Inbox)", unique)]:
        print(f"\n== {scope} ==")
        print(f"{'method':10} {'n':>5} {'top1':>6} {'top5':>6} {'top10':>6} {'top30':>6} {'median':>7}")
        for m in ["current", "learned", "rocchio", "cur+rocchio", "cur+roc x8", "cur+roc x20", "knn"]:
            ks = sorted(k for p, t, k in results[m] if keep(p))
            if not ks: continue
            at = lambda x: sum(k <= x for k in ks) / len(ks)
            print(f"{m:10} {len(ks):5} {at(1):6.0%} {at(5):6.0%} {at(10):6.0%} {at(30):6.0%} {ks[len(ks)//2]:7}")
    names = ["current", "rocchio", "cur+rocchio", "cur+roc x8", "cur+roc x20", "knn"]
    print(f"\n== #{focus}: rank of the hidden tag per method; learned's top words ==")
    print(" ".join(f"{m[:11]:>11}" for m in names))
    focus_rows.sort(key=lambda r: r[0])
    for row in focus_rows:
        print(" ".join(f"{k:11}" for k in row[1:7]), " ", row[0][:60], "|", ", ".join(row[8]))
    for c, m in enumerate(names):
        ks = [r[1 + c] for r in focus_rows]
        if ks: print(f"{m:12} top5 {sum(k<=5 for k in ks)}/{len(ks)}  top10 {sum(k<=10 for k in ks)}/{len(ks)}")

main()
