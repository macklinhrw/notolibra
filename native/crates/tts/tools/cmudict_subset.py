"""Writes assets/cmudict-extra.txt.gz: CMUdict's first pronunciation of each
word that misaki's lexicons (either case) don't hold, as `word<TAB>ARPAbet`.

    python3 -I tools/cmudict_subset.py <cmudict.dict> <us_gold.fc.txt> <us_silver.fc.txt>

Run from crates/tts. The lexicons are the bundle's plain files (the gzipped
copies in assets/ hold the same text).
"""
import gzip, sys

def keys(path):
    out, prev = set(), ""
    for line in open(path, encoding="utf8").read().split("\n"):
        t = line.find("\t")
        if t < 0:
            continue
        p = ord(line[0]) - 48
        k = (prev[:p] if p else "") + line[1:t]
        out.add(k.lower())
        prev = k
    return out

cmu, gold, silver = sys.argv[1:4]
known = keys(gold) | keys(silver)
rows = []
for line in open(cmu, encoding="utf8"):
    line = line.split("#")[0].strip()
    if not line:
        continue
    word, _, phones = line.partition(" ")
    if "(" in word or word in known or not word.replace("'", "").isalpha():
        continue
    rows.append(f"{word}\t{phones}")
with gzip.open("assets/cmudict-extra.txt.gz", "wt", encoding="utf8", compresslevel=9) as f:
    f.write("\n".join(rows) + "\n")
print(len(rows), "words")
