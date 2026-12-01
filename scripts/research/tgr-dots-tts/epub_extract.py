"""Spine-ordered EPUB text & sentence extractor for exact audiobook alignment."""

from __future__ import annotations

import html
import json
import re
import warnings
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

from bs4 import BeautifulSoup, XMLParsedAsHTMLWarning

warnings.filterwarnings("ignore", category=XMLParsedAsHTMLWarning)

PUNCT_TRANS = str.maketrans(
    {
        "\u2018": "'",
        "\u2019": "'",
        "\u201a": "'",
        "\u201b": "'",
        "\u2032": "'",
        "\u201c": '"',
        "\u201d": '"',
        "\u201e": '"',
        "\u201f": '"',
        "\u2033": '"',
        "\u2013": "-",
        "\u2014": " -- ",
        "\u2015": " -- ",
        "\u2026": "...",
        "\u00a0": " ",
        "\u2009": " ",
        "\u200a": " ",
        "\u202f": " ",
        "\u200b": "",
        "\u200c": "",
        "\u200d": "",
        "\ufeff": "",
        "\u00ad": "",
    }
)

# Abbreviations that should not trigger sentence splits
ABBREV_RE = re.compile(
    r"\b(?:Mr|Mrs|Ms|Dr|Prof|Sr|Jr|St|Capt|Lt|Col|Gen|Sgt|Rev|Hon|vs|etc|e\.g|i\.e)\.$",
    re.IGNORECASE,
)


def normalize_text(text: str) -> str:
    text = html.unescape(text).translate(PUNCT_TRANS)
    # Collapse spaced ellipses like ". . ." -> "..."
    text = re.sub(r"\.\s+\.\s+\.", "...", text)
    # Clean spacing around em-dashes and punctuation
    text = re.sub(r"\s+--\s+", " — ", text)
    text = re.sub(r"\s+", " ", text).strip()
    return text


def split_sentences(paragraph: str) -> list[str]:
    """Split a paragraph into complete sentences while keeping closing quotes attached."""
    p = normalize_text(paragraph)
    if not p:
        return []
    # Insert newline after [.!?] optionally followed by closing quote/paren, before next sentence start
    marked = re.sub(r'([.!?]["\'\)\]]?)\s+(?=["\'\(\[]?[A-Z0-9])', r"\1\n", p)
    tokens = marked.split("\n")
    merged: list[str] = []
    for tok in tokens:
        tok = tok.strip()
        if not tok:
            continue
        if merged and ABBREV_RE.search(merged[-1]):
            merged[-1] = merged[-1] + " " + tok
        else:
            merged.append(tok)
    return merged


def _find_opf_path(zf: zipfile.ZipFile) -> str:
    if "META-INF/container.xml" in zf.namelist():
        root = ET.fromstring(zf.read("META-INF/container.xml"))
        for elem in root.iter():
            if elem.tag.endswith("rootfile") and elem.attrib.get("full-path"):
                return elem.attrib["full-path"]
    for name in zf.namelist():
        if name.lower().endswith(".opf"):
            return name
    raise FileNotFoundError("No OPF file found in EPUB")


def extract_epub_sentences(epub_path: str | Path) -> list[dict]:
    """Return spine-ordered sentences with doc index, paragraph index, text, and quote flag."""
    epub_path = Path(epub_path)
    sentences: list[dict] = []
    with zipfile.ZipFile(epub_path, "r") as zf:
        opf_path = _find_opf_path(zf)
        opf_dir = str(Path(opf_path).parent)
        if opf_dir == ".":
            opf_dir = ""
        opf_root = ET.fromstring(zf.read(opf_path))

        manifest: dict[str, str] = {}
        for item in opf_root.iter():
            if item.tag.endswith("item") and "id" in item.attrib and "href" in item.attrib:
                href = item.attrib["href"]
                full = f"{opf_dir}/{href}" if opf_dir else href
                manifest[item.attrib["id"]] = full

        spine_files: list[str] = []
        for itemref in opf_root.iter():
            if itemref.tag.endswith("itemref") and "idref" in itemref.attrib:
                path = manifest.get(itemref.attrib["idref"])
                if path and path in zf.namelist():
                    spine_files.append(path)

        sent_id = 0
        for doc_idx, sp in enumerate(spine_files):
            raw_html = zf.read(sp).decode("utf-8", errors="ignore")
            soup = BeautifulSoup(raw_html, "lxml")
            for tag in soup(["script", "style", "nav", "sup"]):
                tag.decompose()
            blocks = soup.find_all(["h1", "h2", "h3", "h4", "p", "blockquote", "div"])
            # Avoid double-counting nested divs that contain <p>
            seen_p_ids = set()
            para_idx = 0
            for blk in blocks:
                if blk.name == "div" and blk.find(["p", "h1", "h2", "h3", "h4", "blockquote", "div"]):
                    continue
                if id(blk) in seen_p_ids:
                    continue
                seen_p_ids.add(id(blk))
                txt = blk.get_text(" ", strip=True)
                if not txt:
                    continue
                is_heading = blk.name in {"h1", "h2", "h3", "h4"}
                for s in split_sentences(txt):
                    # Normalize ASCII double quotes / apostrophes cleanly
                    if len(s) < 2:
                        continue
                    sentences.append(
                        {
                            "sent_id": sent_id,
                            "doc_idx": doc_idx,
                            "doc_name": Path(sp).name,
                            "para_idx": para_idx,
                            "is_heading": is_heading,
                            "has_quote": ('"' in s),
                            "text": s,
                        }
                    )
                    sent_id += 1
                para_idx += 1
    return sentences


def word_norm(text: str) -> list[str]:
    """Lowercase alphanumeric word tokens for fuzzy alignment & WER."""
    t = text.translate(PUNCT_TRANS).lower()
    # Keep apostrophes inside contractions, strip everything else
    t = re.sub(r"[^a-z0-9'\s]", " ", t)
    t = re.sub(r"(?:^'|'$|\s'|'\s)", " ", t)
    return [w for w in t.split() if w]


if __name__ == "__main__":
    import sys

    for arg in sys.argv[1:]:
        sents = extract_epub_sentences(arg)
        tot_words = sum(len(word_norm(s["text"])) for s in sents)
        quote_pct = 100.0 * sum(1 for s in sents if s["has_quote"]) / max(1, len(sents))
        print(f"{Path(arg).name}: {len(sents):,} sentences, {tot_words:,} words, {quote_pct:.1f}% contain quotes")
        for sample in sents[40:46]:
            print(f"  [{sample['sent_id']}] ({sample['doc_name']}) q={int(sample['has_quote'])} | {sample['text']}")
