"""Reads a .pdn weight file (Paradee's pdn engine) into float32 arrays.
Formats inferred from the header and checked against the release ONNX
weights (every network tensor equal; see docs/research/paradee-engine.md)."""
import json, struct
import numpy as np

def load(path):
    b = open(path, 'rb').read()
    assert b[:4] == b'PDN1'
    n = struct.unpack('<I', b[4:8])[0]
    hdr = json.loads(b[8:8 + n]); blob = b[8 + n:]
    return hdr, blob

def decode(t, blob, variant):
    raw = blob[t['off']:t['off'] + t['nbytes']]
    dt = t['dtype']
    if dt == 'f32': return np.frombuffer(raw, '<f4').copy()
    if dt == 'f16': return np.frombuffer(raw, '<f2').astype(np.float32)
    if dt == 'i32': return np.frombuffer(raw, '<i4').copy()
    rows, cols, soff = t['rows'], t['cols'], t['soff']
    if dt == 'q8':
        codes = np.frombuffer(raw[:soff], np.uint8 if variant.get('u8') else np.int8).astype(np.float32)
        if variant.get('u8'): codes -= variant['u8']
        codes = codes.reshape(rows, cols)
        sc = np.frombuffer(raw[soff:soff + 2 * rows * t['ngroups']], '<f2').astype(np.float32).reshape(rows, t['ngroups'])
        return codes * np.repeat(sc, t['group'], axis=1)[:, :cols]
    if dt == 'q4':
        g = t['group']; ng = t['ngroups']
        nib = np.frombuffer(raw[:soff], np.uint8)
        lo, hi = nib & 15, nib >> 4
        both = np.stack([lo, hi] if not variant.get('hifirst') else [hi, lo], 1).reshape(-1)[:rows * cols].astype(np.float32)
        codes = np.where(both >= 8, both - 16, both).reshape(rows, cols)
        sc = np.frombuffer(raw[soff:soff + 2 * rows * ng], '<f2').astype(np.float32).reshape(rows, ng)
        return codes * np.repeat(sc, g, axis=1)[:, :cols]
    raise ValueError(dt)

def tensors(path, variant=None):
    hdr, blob = load(path)
    out = {}
    for t in hdr['tensors']:
        a = decode(t, blob, variant or {})
        if t['dtype'] in ('q8', 'q4'):
            if t['perm'] == [1, 0]:
                a = a.T  # stored [out][in]; shape is [in, out]
            a = a.reshape(t['shape'])
        else:
            a = a.reshape(t['shape'])
        out[t['name']] = a
    return hdr, out
