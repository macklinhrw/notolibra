"""Score search methods against scripts/search/queries.json.

Methods:
- current: the app's search as the palette orders it (pages, then the notes
  of block hits), from note_model's search_eval example.
- each --rust name=file: rankings from vault_embed's eval example, which
  embeds the vault with the app's own code (index, passages, store, model).
- name+current: the two fused by reciprocal rank fusion.

    cargo build --release -p note_model --example search_eval
    cargo run --release -p vault_embed --example eval -- <vault> \
        scripts/search/queries.json gemma <gguf> <store> > gemma.json
    python3 scripts/search/eval.py --rust gemma=gemma.json [--show]

Metrics are over notes, at 10 results: MRR (1/rank of the first relevant
note), nDCG (graded 2/1), hit@1, and found@10 (a best answer in the top 10).
"""

import argparse, json, math, os, subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
NATIVE = HERE.parent.parent / "native"
KINDS = ["known", "typo", "topic", "question", "cross"]


def lexical(vault, queries_file):
    exe = NATIVE / "target/release/examples/search_eval"
    out = subprocess.run([str(exe), str(vault)], env={**os.environ, "QUERIES": str(queries_file)}, capture_output=True, text=True, check=True)
    return json.loads(out.stdout)


def dedupe(paths):
    seen = set()
    return [p for p in paths if not (p in seen or seen.add(p))]


def rrf(*rankings, k=60):
    score = {}
    for ranking in rankings:
        for r, p in enumerate(ranking):
            score[p] = score.get(p, 0) + 1 / (k + r + 1)
    return sorted(score, key=lambda p: -score[p])


def metrics(ranking, relevant, k=10):
    top = ranking[:k]
    rr = next((1 / (i + 1) for i, p in enumerate(top) if p in relevant), 0.0)
    dcg = sum((2 ** relevant.get(p, 0) - 1) / math.log2(i + 2) for i, p in enumerate(top))
    ideal = sum((2 ** g - 1) / math.log2(i + 2) for i, g in enumerate(sorted(relevant.values(), reverse=True)[:k]))
    best = [p for p, g in relevant.items() if g == max(relevant.values())]
    return {"mrr": rr, "ndcg": dcg / ideal, "hit1": float(bool(top) and top[0] in relevant), "found": float(any(p in top for p in best))}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--vault", required=True, help="the vault the queries were written for")
    ap.add_argument("--queries", required=True, help='JSON: {"queries": [{"q": ..., "relevant": {path: grade}}]} (docs/vault-embeddings.md)')
    ap.add_argument("--rust", action="append", default=[], help="name=file: rankings from vault_embed's eval example")
    ap.add_argument("--show", action="store_true", help="mark each query's top 10 per method (* relevant)")
    a = ap.parse_args()
    queries = json.load(open(a.queries))["queries"]

    lex = lexical(Path(a.vault).expanduser(), a.queries)
    runs = {"current": {i: v["ranked"] for i, v in lex.items()}}
    for spec in a.rust:
        name, file = spec.split("=", 1)
        runs[name] = json.load(open(file))
    for spec in a.rust:
        name = spec.split("=", 1)[0]
        runs[f"{name}+current"] = {q["id"]: rrf(runs[name][q["id"]], runs["current"][q["id"]]) for q in queries}
        # The palette's two candidate layouts.
        additive, fused = {}, {}
        for q in queries:
            l, meaning = lex[q["id"]], runs[name][q["id"]]
            pages = [p for p, _ in l["pages"]]
            # Pages (6), then By meaning (6, not already shown), then blocks' notes.
            shown = pages[:6] + [p for p in meaning if p not in pages[:6]][:6]
            additive[q["id"]] = dedupe(shown + l["blocks"])
            # Exact and prefix title matches lead; then title matches and
            # meaning fused; then blocks' notes.
            lead = [p for p, score in l["pages"] if score <= 1]
            rest = rrf([p for p, score in l["pages"] if score > 1], meaning)
            fused[q["id"]] = dedupe(lead + rest + l["blocks"])
        runs[f"{name} palette+"] = additive
        runs[f"{name} palette="] = fused

    print(f"{len(queries)} queries\n")
    print(f"{'method':<18} {'MRR':>6} {'nDCG':>6} {'hit@1':>6} {'found':>6}   " + " ".join(f"{k:>8}" for k in KINDS))
    for name, ranked in runs.items():
        m = {q["id"]: metrics(ranked.get(q["id"], []), q["relevant"]) for q in queries}
        avg = lambda key, ids: sum(m[i][key] for i in ids) / max(1, len(ids))
        ids = [q["id"] for q in queries]
        per = " ".join(f"{avg('mrr', [q['id'] for q in queries if q['kind'] == k]):>8.2f}" for k in KINDS)
        print(f"{name:<18} {avg('mrr', ids):>6.3f} {avg('ndcg', ids):>6.3f} {avg('hit1', ids):>6.2f} {avg('found', ids):>6.2f}   {per}")
    counts = {k: sum(q["kind"] == k for q in queries) for k in KINDS}
    print("\nper-kind columns: MRR; queries per kind: " + ", ".join(f"{k} {n}" for k, n in counts.items()))
    if a.show:
        for q in queries:
            print(f"\n{q['id']}: {q['query']}")
            for name, ranked in runs.items():
                marks = "".join("*" if p in q["relevant"] else "." for p in ranked.get(q["id"], [])[:10])
                print(f"  {name:<18} {marks}")


if __name__ == "__main__":
    main()
