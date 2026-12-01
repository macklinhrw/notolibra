#!/usr/bin/env python3
"""Deterministic XHTML span parser for Beyond the Timescape (WuxiaWorld / Deathblade EPUBs).

Extracts verbatim prose spans with zero text rewriting, preserving:
  - HTML italics (<i>/<em>) as kind="italic" (key signal for inner thoughts in later chapters)
  - Direct dialogue quotes as kind="quote" (properly handling multi-paragraph open quotes)
  - Narrative prose as kind="narration" (with has_first_person flag for bare 1st-person thoughts)
  - Clean stripping of <script> ad blocks, <div class="schedule-text">, and Deathblade footnotes
"""

from __future__ import annotations

import argparse
import html
import json
import re
import xml.etree.ElementTree as ET
import zipfile
from html.parser import HTMLParser
from pathlib import Path

PUNCT_MAP = str.maketrans(
    {
        "\u2018": "'",
        "\u2019": "'",
        "\u201a": "'",
        "\u201b": "'",
        "\u201c": '"',
        "\u201d": '"',
        "\u201e": '"',
        "\u201f": '"',
        "\u2013": "-",
        "\u2014": " — ",
        "\u2015": " — ",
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

FIRST_PERSON_RE = re.compile(r"\b(?:I|I'm|I've|I'll|I'd|me|my|mine|myself)\b")
ABBREV_RE = re.compile(
    r"\b(?:Mr|Mrs|Ms|Dr|Prof|Sr|Jr|St|Capt|Lt|Col|Gen|Sgt|Rev|Hon|vs|etc|e\.g|i\.e)\.$",
    re.IGNORECASE,
)
FOOTNOTE_START_RE = re.compile(r"^\d+\.\s+.*☜")
TRANSLATOR_NOTE_START_RE = re.compile(
    r"^(?:Greetings everyone|Translator(?:'s)? [Nn]ote|TN:|Deathblade'?s [Nn]ote|Author'?s [Nn]ote)",
    re.IGNORECASE,
)


def norm_surface(text: str) -> str:
    t = html.unescape(text).translate(PUNCT_MAP)
    t = re.sub(r"\.\s+\.\s+\.", "...", t)
    t = re.sub(r"\s*--\s*", " — ", t)
    t = re.sub(r"\s+", " ", t).strip()
    return t


def clean_for_soar_tts(text: str) -> str:
    """Apply tgr_soar_v2 production punctuation cleaning (noexcl + shout caps softening)."""
    t = norm_surface(text)
    t = re.sub(r"\?{2,}", "?", t)
    t = re.sub(r"!{2,}", "!", t)
    t = re.sub(r"\?!|!\?", "?", t)
    t = re.sub(r'!"(\s+[a-z])', r',"\1', t)
    t = re.sub(r"!(\s+[a-z])", r",\1", t)
    t = re.sub(r"!\s*—", " —", t)
    t = t.replace("!", ".")

    # Soften ALL-CAPS shouted words (len >= 3) except Roman numerals / known acronyms
    def _uncaps(m: re.Match) -> str:
        w = m.group(0)
        if w in {"II", "III", "IV", "VI", "VII", "VIII", "IX", "XI", "XII"}:
            return w
        return w.lower()

    t = re.sub(r"\b[A-Z]{3,}\b", _uncaps, t)
    # Normalize compound xianxia terms for crisp pronunciation
    for src, dst in (
        (r"\bswordsages\b", "sword sages"),
        (r"\bswordsage\b", "sword sage"),
        (r"\bpeaklords\b", "peak lords"),
        (r"\bpeaklord\b", "peak lord"),
        (r"\bbasecamps\b", "base camps"),
        (r"\bbasecamp\b", "base camp"),
    ):
        t = re.sub(src, dst, t, flags=re.IGNORECASE)
    t = re.sub(r"\.{4,}", "...", t)
    t = re.sub(r"\s+", " ", t).strip()
    return t


class _ChapterHTMLParser(HTMLParser):
    """Extract ordered blocks (heading + paragraphs) with italic segment annotations."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.title: str = ""
        self.paragraphs: list[list[tuple[bool, str]]] = []
        self._skip_depth = 0
        self._in_heading = False
        self._heading_buf: list[str] = []
        self._in_p = False
        self._italic_depth = 0
        self._cur_p: list[tuple[bool, str]] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        t = tag.lower()
        attr_map = {k.lower(): (v or "") for k, v in attrs}
        cls = attr_map.get("class", "")
        if t in {"script", "style", "nav", "sup"} or "schedule-text" in cls:
            self._skip_depth += 1
            return
        if self._skip_depth > 0:
            return
        if t in {"h1", "h2", "h3"} and not self.title:
            self._in_heading = True
            self._heading_buf = []
        elif t == "p":
            self._in_p = True
            self._cur_p = []
        elif t in {"i", "em"} and self._in_p:
            self._italic_depth += 1
        elif t == "br" and self._in_p:
            self._cur_p.append((self._italic_depth > 0, " "))

    def handle_endtag(self, tag: str) -> None:
        t = tag.lower()
        if t in {"script", "style", "nav", "sup"}:
            self._skip_depth = max(0, self._skip_depth - 1)
            return
        if t == "div" and self._skip_depth > 0:
            self._skip_depth = max(0, self._skip_depth - 1)
            return
        if self._skip_depth > 0:
            return
        if t in {"h1", "h2", "h3"} and self._in_heading:
            self._in_heading = False
            cand = norm_surface("".join(self._heading_buf))
            if cand and not self.title:
                self.title = cand
        elif t == "p" and self._in_p:
            self._in_p = False
            if self._cur_p:
                self.paragraphs.append(self._cur_p)
            self._cur_p = []
        elif t in {"i", "em"} and self._in_p:
            self._italic_depth = max(0, self._italic_depth - 1)

    def handle_data(self, data: str) -> None:
        if self._skip_depth > 0:
            return
        if self._in_heading:
            self._heading_buf.append(data)
        elif self._in_p:
            self._cur_p.append((self._italic_depth > 0, data))


def _split_sentences(text: str) -> list[str]:
    marked = re.sub(r'([.!?]["\'\)\]]?)\s+(?=["\'\(\[]?[A-Z0-9])', r"\1\n", text)
    out: list[str] = []
    for tok in marked.split("\n"):
        tok = tok.strip()
        if not tok:
            continue
        if out and ABBREV_RE.search(out[-1]):
            out[-1] = out[-1] + " " + tok
        else:
            out.append(tok)
    return out


def _split_paragraph_into_spans(
    runs: list[tuple[bool, str]],
    para_idx: int,
    open_quote_carry: bool,
) -> tuple[list[dict], bool]:
    """Split a paragraph's (is_italic, text) runs into atomic spans while tracking multi-para quotes."""
    # Merge adjacent runs with the same italic flag
    merged_runs: list[tuple[bool, str]] = []
    for is_it, txt in runs:
        if merged_runs and merged_runs[-1][0] == is_it:
            merged_runs[-1] = (is_it, merged_runs[-1][1] + txt)
        else:
            merged_runs.append((is_it, txt))

    full_text = norm_surface("".join(t for _, t in merged_runs))
    if not full_text:
        return [], open_quote_carry

    # Check if the ENTIRE paragraph is italic (very common in Ch 400+ for Xu Qing's thoughts)
    non_ws_runs = [(is_it, norm_surface(t)) for is_it, t in merged_runs if norm_surface(t)]
    if non_ws_runs and all(is_it for is_it, _ in non_ws_runs):
        # Could still be a quoted italicized line or pure italic thought
        kind = "quote" if (full_text.startswith('"') and full_text.endswith('"')) else "italic"
        return [
            {
                "para_idx": para_idx,
                "kind": kind,
                "has_first_person": bool(FIRST_PERSON_RE.search(full_text)),
                "text": full_text,
            }
        ], False

    # Handle Deathblade multi-paragraph open quote (paragraph starts with '"' and has odd quote count,
    # or carried from previous paragraph without closing quote)
    spans: list[dict] = []
    # Tokenize by double quotes while keeping delimiters
    # First check if this is a clean continuation paragraph starting with '"' that does not close
    if full_text.startswith('"') and full_text.count('"') == 1:
        spans.append(
            {
                "para_idx": para_idx,
                "kind": "quote",
                "has_first_person": bool(FIRST_PERSON_RE.search(full_text)),
                "text": full_text + '"',
            }
        )
        return spans, True

    # Normal quote-splitting across paragraph (also detect embedded long italic segments)
    # Build segments from runs: if an italic run is >= 5 words and outside quotes, keep it as italic span
    if any(is_it and len(t.split()) >= 5 for is_it, t in non_ws_runs):
        for is_it, t in non_ws_runs:
            if is_it and len(t.split()) >= 5 and '"' not in t:
                spans.append(
                    {
                        "para_idx": para_idx,
                        "kind": "italic",
                        "has_first_person": bool(FIRST_PERSON_RE.search(t)),
                        "text": t,
                    }
                )
            else:
                sub, open_quote_carry = _split_plain_quotes(t, para_idx, open_quote_carry)
                spans.extend(sub)
        return spans, open_quote_carry

    return _split_plain_quotes(full_text, para_idx, open_quote_carry)


def _split_plain_quotes(text: str, para_idx: int, open_quote_carry: bool) -> tuple[list[dict], bool]:
    """Split text into alternating quote and narration spans; split narration if it mixes 1st-person thought."""
    spans: list[dict] = []
    # Pair up quotes cleanly
    parts = re.split(r'("[^"]*")', text)
    next_carry = False
    for part in parts:
        p = part.strip()
        if not p:
            continue
        if p.startswith('"') and p.endswith('"') and len(p) >= 2:
            spans.append(
                {
                    "para_idx": para_idx,
                    "kind": "quote",
                    "has_first_person": bool(FIRST_PERSON_RE.search(p)),
                    "text": p,
                }
            )
        elif p.startswith('"') and p.count('"') == 1:
            spans.append(
                {
                    "para_idx": para_idx,
                    "kind": "quote",
                    "has_first_person": bool(FIRST_PERSON_RE.search(p)),
                    "text": p + '"',
                }
            )
            next_carry = True
        else:
            # Narration: if this block mixes 1st-person sentences with 3rd-person sentences
            # (like Ch 1 p[45]: "After all these days..., at least I know... He folded the map..."),
            # split at sentence boundary so the 1st-person inner thought gets its own atomic span!
            sents = _split_sentences(p)
            fp_flags = [bool(FIRST_PERSON_RE.search(s)) for s in sents]
            if any(fp_flags) and not all(fp_flags):
                # Group consecutive sentences with the same 1st-person flag
                cur_fp = fp_flags[0]
                buf = [sents[0]]
                for s, fp in zip(sents[1:], fp_flags[1:]):
                    if fp == cur_fp:
                        buf.append(s)
                    else:
                        joined = " ".join(buf)
                        spans.append(
                            {
                                "para_idx": para_idx,
                                "kind": "narration",
                                "has_first_person": cur_fp,
                                "text": joined,
                            }
                        )
                        cur_fp = fp
                        buf = [s]
                joined = " ".join(buf)
                spans.append(
                    {
                        "para_idx": para_idx,
                        "kind": "narration",
                        "has_first_person": cur_fp,
                        "text": joined,
                    }
                )
            else:
                spans.append(
                    {
                        "para_idx": para_idx,
                        "kind": "narration",
                        "has_first_person": bool(FIRST_PERSON_RE.search(p)),
                        "text": p,
                    }
                )
    return spans, next_carry


def parse_chapter_xhtml(raw_html: str, spine_file: str) -> dict:
    parser = _ChapterHTMLParser()
    parser.feed(raw_html)
    title = parser.title or Path(spine_file).stem

    # Filter out post-chapter Deathblade footnotes and translator notes
    body_paras: list[list[tuple[bool, str]]] = []
    for runs in parser.paragraphs:
        plain = norm_surface("".join(t for _, t in runs))
        if not plain:
            continue
        if FOOTNOTE_START_RE.match(plain) or "☜" in plain:
            break
        if len(body_paras) > 10 and TRANSLATOR_NOTE_START_RE.match(plain):
            break
        # Strip inline footnote superscript digits stuck to punctuation only if preceded by non-space
        body_paras.append(runs)

    # Extract chapter number from title if present
    ch_m = re.search(r"Chapter\s+(\d+)", title, re.IGNORECASE)
    ch_num = int(ch_m.group(1)) if ch_m else None

    spans: list[dict] = [
        {
            "id": 0,
            "para_idx": -1,
            "kind": "title",
            "has_first_person": False,
            "text": title if title.endswith((".", "!", "?")) else f"{title}.",
            "tts_text": clean_for_soar_tts(title if title.endswith((".", "!", "?")) else f"{title}."),
        }
    ]

    open_carry = False
    for pi, runs in enumerate(body_paras):
        para_spans, open_carry = _split_paragraph_into_spans(runs, pi, open_carry)
        for sp in para_spans:
            sp["id"] = len(spans)
            sp["tts_text"] = clean_for_soar_tts(sp["text"])
            spans.append(sp)

    return {
        "chapter_num": ch_num,
        "spine_file": spine_file,
        "title": title,
        "n_paragraphs": len(body_paras),
        "n_spans": len(spans),
        "n_words": sum(len(s["text"].split()) for s in spans),
        "spans": spans,
    }


def list_epub_chapters(epub_path: Path) -> list[tuple[int | None, str, str]]:
    """Return [(chapter_num, spine_file, title), ...] in spine order."""
    out: list[tuple[int | None, str, str]] = []
    with zipfile.ZipFile(epub_path) as zf:
        names = set(zf.namelist())
        opf = [n for n in names if n.endswith(".opf")][0]
        opf_dir = str(Path(opf).parent)
        if opf_dir == ".":
            opf_dir = ""
        root = ET.fromstring(zf.read(opf))
        manifest = {}
        for elem in root.iter():
            if elem.tag.endswith("item") and "id" in elem.attrib and "href" in elem.attrib:
                href = elem.attrib["href"]
                full = f"{opf_dir}/{href}" if opf_dir else href
                manifest[elem.attrib["id"]] = full
        for elem in root.iter():
            if elem.tag.endswith("itemref") and elem.attrib.get("idref") in manifest:
                sp = manifest[elem.attrib["idref"]]
                if sp not in names:
                    continue
                raw = zf.read(sp).decode("utf-8", errors="ignore")
                tm = re.search(r"<h[1-3][^>]*>(.*?)</h[1-3]>", raw, re.S | re.I)
                title = norm_surface(re.sub(r"<[^>]+>", "", tm.group(1))) if tm else ""
                cm = re.search(r"Chapter\s+(\d+)", title, re.I)
                if cm:
                    out.append((int(cm.group(1)), sp, title))
    return out


def parse_chapters_from_epub(epub_path: Path, chapter_nums: list[int] | None = None) -> list[dict]:
    wanted = set(chapter_nums) if chapter_nums is not None else None
    index = list_epub_chapters(epub_path)
    results: list[dict] = []
    with zipfile.ZipFile(epub_path) as zf:
        for ch_num, sp, _ in index:
            if wanted is not None and ch_num not in wanted:
                continue
            raw = zf.read(sp).decode("utf-8", errors="ignore")
            results.append(parse_chapter_xhtml(raw, sp))
    return results


def main() -> None:
    ap = argparse.ArgumentParser(description="Parse Beyond the Timescape EPUB chapters into indexed atomic spans.")
    ap.add_argument("--epub", required=True, help="Path to Beyond the Timescape EPUB")
    ap.add_argument("--chapters", default="1,5,493", help="Comma-separated chapter numbers (or 'all')")
    ap.add_argument("--out", required=True, help="Output JSON path")
    args = ap.parse_args()

    ch_nums = None if args.chapters.strip().lower() == "all" else [int(x.strip()) for x in args.chapters.split(",") if x.strip()]
    parsed = parse_chapters_from_epub(Path(args.epub), ch_nums)
    out_p = Path(args.out)
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(parsed, indent=2, ensure_ascii=False), encoding="utf-8")
    for ch in parsed:
        n_q = sum(1 for s in ch["spans"] if s["kind"] == "quote")
        n_it = sum(1 for s in ch["spans"] if s["kind"] == "italic")
        n_fp = sum(1 for s in ch["spans"] if s["kind"] == "narration" and s["has_first_person"])
        print(
            f"Ch {ch['chapter_num']:>4} ({ch['spine_file']}): {ch['title']} | "
            f"{ch['n_words']} words | {ch['n_spans']} spans (quotes={n_q}, italics={n_it}, 1p_narr={n_fp})"
        )


if __name__ == "__main__":
    main()
