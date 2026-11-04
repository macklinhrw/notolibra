"""Search experiments: score ranking variants offline against the test sets.

Reads a vault_embed store (passage vectors as the app made them), embeds
queries and any extra texts through a llama-server running the same model
(cached by text under ~/models/embeddings/lab-cache), takes the current
search's results from note_model's search_eval example, and prints each
variant's scores on the dev set (queries.json) and, when present, the
held-out set (queries-holdout.json).

    llama-server -m embeddinggemma-2-Q8_0.gguf --embedding --port 8091 &
    python3 scripts/search/lab.py --store ~/models/embeddings/stores/gemma.sqlite
"""

import argparse, hashlib, json, math, os, re, sqlite3, subprocess, sys, urllib.request
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import eval as E  # noqa: E402

CACHE = Path.home() / "models/embeddings/lab-cache"
DIMS = 512
# Each model's query prompt (embed::Model::query).
QUERY = {
    "gemma": "task: search result | query: {}",
    "qwen": "Instruct: Given a search query, retrieve relevant passages from the user's personal notes\nQuery:{}",
}


class Server:
    def __init__(self, url, name="vectors"):
        self.url = url
        CACHE.mkdir(parents=True, exist_ok=True)
        self.file = CACHE / f"{name}.npz"
        self.cache = {}
        if self.file.exists():
            z = np.load(self.file)
            self.cache = dict(zip(z["keys"].tolist(), z["vecs"]))
        self.dirty = False

    def embed(self, texts):
        keys = [hashlib.sha1(t.encode()).hexdigest() for t in texts]
        todo = [(k, t) for k, t in dict(zip(keys, texts)).items() if k not in self.cache]
        for i in range(0, len(todo), 64):
            batch = todo[i : i + 64]
            req = urllib.request.Request(f"{self.url}/v1/embeddings", json.dumps({"input": [t for _, t in batch]}).encode(), {"Content-Type": "application/json"})
            data = json.load(urllib.request.urlopen(req, timeout=600))["data"]
            for (k, _), d in zip(batch, data):
                v = np.asarray(d["embedding"], np.float32)[:DIMS]
                self.cache[k] = (v / np.linalg.norm(v)).astype(np.float16)
            self.dirty = True
            if i and i % 2048 == 0:
                print(f"  embedded {i}/{len(todo)}", file=sys.stderr)
        return np.stack([self.cache[k] for k in keys]).astype(np.float32) if keys else np.zeros((0, DIMS), np.float32)

    def save(self):
        if self.dirty:
            np.savez(self.file, keys=np.array(list(self.cache)), vecs=np.stack(list(self.cache.values())))


def load_store(path):
    db = sqlite3.connect(path)
    vec = {h: np.frombuffer(v, "<f2").astype(np.float32) for h, v in db.execute("select hash, vector from vectors")}
    rows, owner, spans = [], [], []
    for p, packed in db.execute("select path, passages from notes"):
        for i in range(0, len(packed), 24):
            rows.append(vec[packed[i : i + 16]])
            owner.append(p)
            spans.append((int.from_bytes(packed[i + 16 : i + 20], "little"), int.from_bytes(packed[i + 20 : i + 24], "little")))
    return np.stack(rows), np.array(owner), spans


def top_notes(scores, owner, n=50):
    """Best passage per note."""
    order = np.argsort(-scores)
    seen, out = set(), []
    for i in order:
        p = owner[i]
        if p not in seen:
            seen.add(p)
            out.append(p)
            if len(out) == n:
                break
    return out


def note_scores(scores, owner):
    best = {}
    for s, p in zip(scores, owner):
        if s > best.get(p, -9):
            best[p] = s
    return best


def score_table(name, runs_by_set, sets):
    line = f"{name:<34}"
    for set_name, queries in sets.items():
        ranked = runs_by_set[set_name]
        m = [E.metrics(ranked.get(q["id"], []), q["relevant"]) for q in queries]
        avg = lambda k: sum(x[k] for x in m) / len(m)
        line += f"  {set_name}: MRR {avg('mrr'):.3f} nDCG {avg('ndcg'):.3f} found {avg('found'):.2f}"
    return line


def per_kind(name, ranked, queries):
    out = []
    for kind in E.KINDS:
        qs = [q for q in queries if q["kind"] == kind]
        if qs:
            out.append(f"{kind} {sum(E.metrics(ranked.get(q['id'], []), q['relevant'])['mrr'] for q in qs) / len(qs):.2f}")
    return f"    {name:<30} " + "  ".join(out)


class Reranker:
    """A llama-server with --reranking; scores cached by (name, query, text)."""

    def __init__(self, name, url):
        self.name, self.url = name, url
        self.file = CACHE / f"rerank-{name}.json"
        self.cache = json.load(open(self.file)) if self.file.exists() else {}
        self.dirty = False

    def scores(self, query, docs):
        keys = [hashlib.sha1(f"{query}\0{d}".encode()).hexdigest() for d in docs]
        todo = [i for i, k in enumerate(keys) if k not in self.cache]
        if todo:
            body = {"query": query, "documents": [docs[i] for i in todo]}
            req = urllib.request.Request(f"{self.url}/v1/rerank", json.dumps(body).encode(), {"Content-Type": "application/json"})
            for r in json.load(urllib.request.urlopen(req, timeout=600))["results"]:
                self.cache[keys[todo[r["index"]]]] = r["relevance_score"]
            self.dirty = True
        return [self.cache[k] for k in keys]

    def save(self):
        if self.dirty:
            json.dump(self.cache, open(self.file, "w"))


FRONT = re.compile(r"\A---\n(.*?)\n---\n", re.S)


def aliases_of(text):
    m = FRONT.match(text)
    if not m:
        return []
    block = m.group(1)
    a = re.search(r"^aliases:\s*\[(.*?)\]\s*$", block, re.M)
    if a:
        return [x.strip().strip("'\"") for x in a.group(1).split(",") if x.strip()]
    a = re.search(r"^aliases:\s*\n((?:\s*-\s*.*\n?)+)", block, re.M)
    return [l.strip()[1:].strip().strip("'\"") for l in a.group(1).splitlines() if l.strip().startswith("-")] if a else []


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--vault", default=str(Path.home() / "Documents/obsidian/roam"))
    ap.add_argument("--store", default=str(Path.home() / "models/embeddings/stores/gemma.sqlite"))
    ap.add_argument("--server", default="http://127.0.0.1:8091")
    ap.add_argument("--model", default="gemma", choices=list(QUERY))
    ap.add_argument("--dims", type=int, default=512)
    ap.add_argument("--kinds", action="store_true", help="per-kind MRR for each variant")
    ap.add_argument("--rerank", action="append", default=[], help="name=url of a llama-server --reranking")
    ap.add_argument("--dump", help="write every variant's rankings to this JSON file")
    ap.add_argument("--depth", type=int, default=30, help="notes reranked")
    a = ap.parse_args()
    vault = Path(a.vault).expanduser()
    sets = {"dev": json.load(open(HERE / "queries.json"))["queries"]}
    if (HERE / "queries-holdout.json").exists():
        sets["held"] = json.load(open(HERE / "queries-holdout.json"))["queries"]
    global DIMS
    DIMS = a.dims
    server = Server(a.server, "vectors" if a.model == "gemma" else f"vectors-{a.model}")
    ask = lambda t: QUERY[a.model].format(t)
    M, owner, spans = load_store(a.store)
    notes = sorted(set(owner.tolist()))
    print(f"{len(notes)} notes, {len(owner)} passages", file=sys.stderr)

    # Title passages: the note's folders and aliases under its title.
    texts = {}
    for p in notes:
        try:
            body = (vault / p).read_text(errors="replace")
        except OSError:
            body = ""
        folders = " › ".join(Path(p).parent.parts)
        al = aliases_of(body)
        title = Path(p).stem
        texts[p] = (title, folders + (("\naliases: " + ", ".join(al)) if al else ""))
    T = server.embed([f"title: {t} | text: {x}" if a.model == "gemma" else f"{t}\n{x}" for t, x in texts.values()])
    tnotes = np.array(list(texts))
    server.save()

    # Hubness (CSLS): each passage's mean similarity to its k nearest probe
    # queries. Probes: 1,000 note titles, asked as queries.
    rng = np.random.default_rng(0)
    probe_titles = [Path(p).stem for p in rng.choice(notes, 1000, replace=False)]
    P = server.embed([ask(t) for t in probe_titles])
    server.save()
    def hub(X, k=10, probes=None):
        sims = X @ (P if probes is None else probes).T
        return np.sort(sims, axis=1)[:, -k:].mean(axis=1)
    hubs = {k: hub(M, k) for k in (5, 10, 25, 50)}
    HM, HT = hubs[10], hub(T)
    # Probes asked as questions instead of titles.
    P2 = server.embed(["task: question answering | query: " + t for t in probe_titles])
    server.save()
    HQA = hub(M, 10, P2)

    from collections import Counter
    counts = Counter(owner.tolist())
    rerankers = [Reranker(*spec.split("=", 1)) for spec in a.rerank]
    files = {}
    def passage(i):
        p = owner[i]
        if p not in files:
            try:
                files[p] = (vault / p).read_bytes()
            except OSError:
                files[p] = b""
        start, end = spans[i]
        return files[p][start:end].decode(errors="replace")

    variants = {}
    lexes = {}
    for set_name, queries in sets.items():
        qfile = HERE / ("queries.json" if set_name == "dev" else "queries-holdout.json")
        lex = E.lexical(vault, qfile)
        lexes[set_name] = lex
        Q = server.embed([ask(q["query"]) for q in queries])
        server.save()
        S = Q @ M.T
        ST = Q @ T.T
        QA = server.embed(["task: question answering | query: " + q["query"] for q in queries])
        server.save()
        SQA = QA @ M.T
        for qi, q in enumerate(queries):
            qid = q["id"]
            best = note_scores(S[qi], owner)
            titles = dict(zip(tnotes.tolist(), ST[qi].tolist()))
            def put(name, ranking):
                variants.setdefault(name, {}).setdefault(set_name, {})[qid] = ranking
            rank = lambda d: sorted(d, key=lambda p: -d[p])[:50]
            put("current", lex[qid]["ranked"])
            put("emb", rank(best))
            for k, H in hubs.items():
                for lam in (0.2, 0.3, 0.4):
                    put(f"emb-hub k{k} l{lam}", rank(note_scores(S[qi] - lam * H, owner)))
            # Long notes get more chances at a high best passage.
            hb = note_scores(S[qi] - 0.3 * HM, owner)
            for beta in (0.005, 0.01, 0.02, 0.03):
                put(f"hub-len log b{beta}", rank({p: v - beta * math.log(counts[p]) for p, v in hb.items()}))
                put(f"hub-len sqrtlog b{beta}", rank({p: v - beta * 2 * math.sqrt(math.log(counts[p]) + 1e-9) for p, v in hb.items()}))
            hl = {p: v - 0.01 * math.log(counts[p]) for p, v in hb.items()}
            pages_scored = lex[qid]["pages"]
            # Pages ordered by tier, then by meaning within a tier; tiers 0-1
            # (exact, prefix) unchanged.
            reordered = sorted(pages_scored, key=lambda ps: (ps[1], -hl.get(ps[0], -9) if ps[1] >= 2 else 0))
            lex[qid]["pages_by_meaning"] = reordered
            put("hl", rank(hl))
            put("qa-prompt hub k10 l0.3", rank(note_scores(SQA[qi] - 0.3 * HQA, owner)))
            # Reranking: the top notes by hubness-corrected best passage, each
            # given to the reranker as its title, folders and best passage.
            hs = S[qi] - 0.3 * HM
            order = np.argsort(-hs)
            cands, seen = [], set()
            for i in order:
                p = owner[i]
                if p not in seen:
                    seen.add(p)
                    cands.append((p, i))
                    if len(cands) == a.depth:
                        break
            docs = [f"{Path(p).stem}\n{texts[p][1]}\n\n{passage(i)[:1500]}" for p, i in cands]
            emb_order = [p for p, _ in cands]
            for rr in rerankers:
                sc = rr.scores(q["query"], docs)
                by_rr = [p for _, p in sorted(zip(sc, emb_order), key=lambda t: -t[0])]
                put(f"rerank:{rr.name}", by_rr + [p for p in rank(note_scores(hs, owner)) if p not in set(by_rr)])
                put(f"rerank:{rr.name}+emb rrf", E.rrf(by_rr, emb_order, k=10))
    for rr in rerankers:
        rr.save()
    for set_name, queries in sets.items():
        for q in queries:
            l = lexes[set_name][q["id"]]
            pages = [p for p, _ in l["pages_by_meaning"]][:6]
            meaning = [p for p in variants["hl"][set_name][q["id"]] if p not in pages][:6]
            variants.setdefault("palette pages-by-meaning [hl]", {}).setdefault(set_name, {})[q["id"]] = E.dedupe(pages + meaning + l["blocks"])
    for cap in (2, 3, 4):
        for set_name, queries in sets.items():
            for q in queries:
                l = lexes[set_name][q["id"]]
                strong = any(t <= 1 for _, t in l["pages"])
                pages = [p for p, _ in l["pages"]][: 6 if strong else cap]
                meaning = [p for p in variants["hl"][set_name][q["id"]] if p not in pages][:6]
                variants.setdefault(f"palette weak-pages cap{cap} [hl]", {}).setdefault(set_name, {})[q["id"]] = E.dedupe(pages + meaning + l["blocks"])
    # Each meaning ranking inside the palette: Pages (6), then it (6), then blocks.
    for name in [n for n in variants if n != "current"]:
        for set_name, queries in sets.items():
            for q in queries:
                l = lexes[set_name][q["id"]]
                pages = [p for p, _ in l["pages"]][:6]
                meaning = [p for p in variants[name][set_name][q["id"]] if p not in pages][:6]
                variants.setdefault(f"palette[{name}]", {}).setdefault(set_name, {})[q["id"]] = E.dedupe(pages + meaning + l["blocks"])
    if a.dump:
        json.dump(variants, open(a.dump, "w"))
    for name, by_set in variants.items():
        print(score_table(name, by_set, sets))
        if a.kinds:
            for set_name, queries in sets.items():
                print(per_kind(set_name, by_set[set_name], queries))


if __name__ == "__main__":
    main()
