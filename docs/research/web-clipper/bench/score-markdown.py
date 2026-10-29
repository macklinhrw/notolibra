"""Counts structures in Defuddle's cleaned HTML and in each converter's
Markdown (the Rust converters, and Defuddle's own Turndown-based Markdown
for the WCXB pages), and reports what each keeps and what it leaves as raw
HTML or MathML.

    python3 -I bench/score-markdown.py <data dir>
"""
import json, re, sys
from pathlib import Path

data = Path(sys.argv[1])
md = data / 'md'
inputs = json.loads((md / 'input.json').read_text())
tools = ['htmd', 'html-to-markdown-rs', 'fast_html2md', 'mdka', 'web_note']
outputs = {t: json.loads((md / f'{t}.json').read_text()) for t in tools}
full = json.loads((data / 'out' / 'chrome-defuddle-full-output.json').read_text())
outputs['defuddle (turndown)'] = {f'w:{k}': v for k, v in full.items()}

def html_counts(h):
    pre = re.findall(r'<pre\b[^>]*>(?:\s*<code\b[^>]*>)?', h)
    return {
        'headings': len(re.findall(r'<h[1-6]\b', h)),
        'code': len(pre),
        'codeLang': sum(1 for p in pre if re.search(r'data-lang="[^"]+"|language-[a-z0-9]', p)),
        'tables': len(re.findall(r'<table\b', h)),
        'images': len(re.findall(r'<img\b', h)),
        'links': len(re.findall(r'<a\b[^>]*href=', h)),
        'math': len(re.findall(r'<math\b', h)),
        'footnotes': len(re.findall(r'<sup\b[^>]*id="fnref', h)),
    }

def md_counts(m):
    lines = m.split('\n')
    fences = [l for l in lines if re.match(r'^\s*(```|~~~)', l)]
    return {
        'headings': sum(1 for l in lines if re.match(r'^#{1,6}\s', l)),
        'code': len(fences) // 2,
        'codeLang': sum(1 for l in fences if re.match(r'^\s*(```|~~~)\s*[A-Za-z0-9+#-]+', l)),
        'tables': sum(1 for l in lines if re.match(r'^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)+\|?\s*$', l)),
        'images': len(re.findall(r'!\[[^\]]*\]\(', m)),
        'links': len(re.findall(r'(?<!!)\[[^\]]*\]\([^)]+\)', m)),
        'math': len(re.findall(r'\$\$[\s\S]+?\$\$', m)) + len(re.findall(r'(?<![\$\\])\$(?!\$)[^\$\n]+?(?<![\\])\$(?!\$)', m)),
        'footnotes': len(re.findall(r'\[\^[^\]]+\](?!:)', m)),
        'raw html': len(re.findall(r'</?(?:div|span|table|tr|td|math|mi|mo|mn|mrow|sup|sub|figure|details)\b', m)),
    }

kinds = ['headings', 'code', 'codeLang', 'tables', 'images', 'links', 'math', 'footnotes']
ref = {k: html_counts(v) for k, v in inputs.items()}
print(f"{'kept (mean min(md,html)/html)':32}" + ''.join(f'{k:>10}' for k in kinds) + f"{'raw html':>10}")
for tool, outs in outputs.items():
    row, raw = [], 0
    for k in kinds:
        vals = [min(md_counts(outs[i])[k], ref[i][k]) / ref[i][k] for i in outs if i in ref and ref[i][k]]
        row.append(sum(vals) / len(vals) if vals else None)
    raw = sum(md_counts(o)['raw html'] for o in outs.values()) / max(1, len(outs))
    print(f'{tool:32}' + ''.join(f'{v:10.2f}' if v is not None else f"{'-':>10}" for v in row) + f'{raw:10.2f}')
n = {k: sum(1 for i in ref if ref[i][k]) for k in kinds}
print(f"{'pages with any':32}" + ''.join(f'{n[k]:>10}' for k in kinds))
