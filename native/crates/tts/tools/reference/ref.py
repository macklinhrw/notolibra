"""NumPy reference of Paradee v2g: the release ONNX graph, folded, with the
.pdn weights; deterministic noise d(k) = 1.3 sin(0.7311 k), as pdn's
synthDet. The readable statement of what `src/native` computes.

    PDN=<v2g.pdn> ONNX=<paradee_v2g_noint8 folded by onnxruntime> CHECK=<check.json> \
      REFS=<folder of pdn renders, fp32_<i>.f32> python ref.py

Fold the ONNX file with onnxruntime (graph optimization level "basic",
`optimized_model_filepath`); the DSP matrices are read from it by name."""
import os
import sys
import numpy as np
import onnx
from onnx import numpy_helper
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pdnfile

PDN = os.environ['PDN']
ONNX = os.environ['ONNX']
f32 = np.float32
_, W = pdnfile.tensors(PDN)
_m = onnx.load(ONNX)
O = {i.name: numpy_helper.to_array(i) for i in _m.graph.initializer}
DUMP = {}


def ln(x, g, b, eps):  # x [T, C], over C
    x = x.astype(f32)
    mu = x.mean(-1, keepdims=True)
    var = ((x - mu) ** 2).mean(-1, keepdims=True)
    return ((x - mu) / np.sqrt(var + f32(eps)) * g + b).astype(f32)


def gelu(x):
    from math import erf
    v = np.vectorize(erf, otypes=[np.float64])
    return (0.5 * x * (1 + v(x.astype(np.float64) / np.sqrt(2)))).astype(f32)


def leaky(x):
    return np.where(x >= 0, x, f32(0.2) * x).astype(f32)


def conv1d(x, w, b=None, pad=0, dil=1, stride=1, groups=1):
    """x [Cin, T], w [Cout, Cin/groups, K]."""
    cin, t = x.shape
    cout, cg, k = w.shape
    xp = np.pad(x, ((0, 0), (pad, pad)))
    tout = (t + 2 * pad - dil * (k - 1) - 1) // stride + 1
    y = np.zeros((cout, tout), np.float64)
    og = cout // groups
    for g in range(groups):
        xs = xp[g * cg:(g + 1) * cg]
        ws = w[g * og:(g + 1) * og]
        for j in range(k):
            seg = xs[:, j * dil: j * dil + stride * (tout - 1) + 1: stride]
            y[g * og:(g + 1) * og] += ws[:, :, j] @ seg
    if b is not None:
        y += b[:, None]
    return y.astype(f32)


def convT_dw_s2(x, w, b):
    """ConvTranspose1d depthwise, k3, stride 2, pad 1, output_padding 1: [C, T] -> [C, 2T]."""
    c, t = x.shape
    full = np.zeros((c, 2 * t + 2), np.float64)  # (t-1)*2 + 3 = 2t+1, +outpad
    for i in range(t):
        for j in range(3):
            full[:, 2 * i + j] += x[:, i] * w[:, 0, j]
    y = full[:, 1:1 + 2 * t] + b[:, None]
    return y.astype(f32)


def convnext_block(x, p, k, dil, gamma=None):
    """x [T, C]: depthwise conv, LN, pw1, GELU, pw2 (+gamma), residual."""
    pad = dil * (k - 1) // 2
    h = conv1d(x.T, W[p + '.dw.w'], W[p + '.dw.b'], pad=pad, dil=dil, groups=x.shape[1]).T
    h = ln(h, W[p + '.ln.g'], W[p + '.ln.b'], 1e-5)
    h = gelu(h @ W[p + '.pw1'] + W[p + '.pw1.b'])
    h = h @ W[p + '.pw2'] + W[p + '.pw2.b']
    if gamma is not None:
        h = h * gamma
    return (x + h).astype(f32)


def text_side(ids, speed=1.0):
    T = len(ids)
    x = W['t.emb'][ids] + W['t.pos'][:T]
    x = ln(x, W['t.ln.g'], W['t.ln.b'], 1e-12)
    h = (x @ W['t.inp'] + W['t.inp.b']).astype(f32)
    for _ in range(3):
        qkv = (h @ W['t.qkv'] + W['t.qkv.b']).reshape(T, 3, 4, 48)
        q, k, v = qkv[:, 0].transpose(1, 0, 2), qkv[:, 1].transpose(1, 0, 2), qkv[:, 2].transpose(1, 0, 2)
        s = (q @ k.transpose(0, 2, 1)) * f32(0.14433756470680237)
        s = np.exp(s - s.max(-1, keepdims=True)); s = s / s.sum(-1, keepdims=True)
        a = (s @ v).transpose(1, 0, 2).reshape(T, 192)
        h = ln(h + a @ W['t.o'] + W['t.o.b'], W['t.ln1.g'], W['t.ln1.b'], 1e-12)
        f = gelu(h @ W['t.f1'] + W['t.f1.b']) @ W['t.f2'] + W['t.f2.b']
        h = ln(h + f, W['t.ln2.g'], W['t.ln2.b'], 1e-12)
    DUMP['enc'] = h
    asr = (gelu(h @ W['t.asr1'] + W['t.asr1.b']) @ W['t.asr2'] + W['t.asr2.b']).astype(f32)  # [T, 512]
    d = (h @ W['t.din'] + W['t.din.b']).astype(f32)
    for i, dil in enumerate((1, 2, 4)):
        d = convnext_block(d, f't.db{i}', 5, dil)
    pa = ln(d, W['t.dnorm.g'], W['t.dnorm.b'], 1e-5)  # [T, 128]
    po = convnext_block(pa, 't.ub0', 5, 1)
    logits = po @ W['t.durp'] + W['t.durp.b']
    dur_f = (1 / (1 + np.exp(-logits.astype(np.float64)))).astype(f32).sum(-1)
    dur = np.maximum(np.floor(dur_f / f32(speed) + f32(0.5)), 1).astype(np.int64)
    DUMP['dur'] = dur
    F = int(dur.sum())
    ends = np.cumsum(dur)
    tok = np.array([(j >= ends).sum() for j in range(F)])
    starts = ends - dur
    ctx_mean = pa.mean(0)  # [128]
    q2 = np.stack([((np.arange(F) - starts[tok]) + 0.5) / dur[tok], dur[tok] / 10.0, 1.0 / dur[tok]]).astype(f32)
    qn = np.concatenate([pa[tok].T, q2, np.repeat(ctx_mean[:, None], F, 1)], 0).astype(f32)  # [259, F]
    c = conv1d(qn, W['t.ctxin.w'], W['t.ctxin.b'])  # [96, F]
    for i, dil in enumerate((1, 2, 4, 8)):
        c = convnext_block(c.T, f't.cb{i}', 3, dil).T
    # F0 / N predictor
    def ln_c(x, p):
        return ln(x.T, W[p + '.g'], W[p + '.b'], 1e-5).T
    h0 = c
    y = conv1d(leaky(ln_c(h0, 't.f0.n1')), W['t.f0.c1.w'], W['t.f0.c1.b'], pad=1)
    y = conv1d(leaky(ln_c(y, 't.f0.n2')), W['t.f0.c2.w'], W['t.f0.c2.b'], pad=1)
    ru = ((y + h0) * f32(0.7071067690849304)).astype(f32)
    y = convT_dw_s2(leaky(ln_c(ru, 't.f1.n1')), W['t.f1.pool.w'], W['t.f1.pool.b'])
    y = conv1d(y, W['t.f1.c1.w'], W['t.f1.c1.b'], pad=1)
    y = conv1d(leaky(ln_c(y, 't.f1.n2')), W['t.f1.c2.w'], W['t.f1.c2.b'], pad=1)
    sc = conv1d(np.repeat(ru, 2, axis=1), W['t.f1.sc.w'])
    rJ = ((y + sc) * f32(0.7071067690849304)).astype(f32)
    y = conv1d(leaky(ln_c(rJ, 't.f2.n1')), W['t.f2.c1.w'], W['t.f2.c1.b'], pad=1)
    y = conv1d(leaky(ln_c(y, 't.f2.n2')), W['t.f2.c2.w'], W['t.f2.c2.b'], pad=1)
    rV = ((y + rJ) * f32(0.7071067690849304)).astype(f32)
    f0 = (conv1d(rV, W['t.F0p.w'], W['t.F0p.b'])[0] * f32(100.0)).astype(f32)  # [2F]
    nn_ = conv1d(rV, W['t.Np.w'], W['t.Np.b'])[0]
    f0d = conv1d(f0[None], W['d.F0c.w'], W['d.F0c.b'], pad=1, stride=2)[0]  # [F]
    nd = conv1d(nn_[None], W['d.Nc.w'], W['d.Nc.b'], pad=1, stride=2)[0]
    DUMP['f0'] = f0
    return dict(asr=asr[tok].T.astype(f32), f0=f0, f0d=f0d, nd=nd, F=F)


def trunk(t):
    asr, f0d, nd = t['asr'], t['f0d'], t['nd']
    def norm(x, p):
        return (x * W[p + '.a'][:, None] + W[p + '.c'][:, None]).astype(f32)
    s5 = np.concatenate([asr, f0d[None], nd[None]], 0)
    y = conv1d(leaky(norm(s5, 'd.enc.n1')), W['d.enc.c1.w'], W['d.enc.c1.b'], pad=1)
    y = conv1d(leaky(y), W['d.enc.c2.w'], W['d.enc.c2.b'], pad=1)
    x = ((y + conv1d(s5, W['d.enc.sc.w'])) * f32(0.7071067690849304)).astype(f32)
    res = conv1d(asr, W['d.asr_res.w'], W['d.asr_res.b'])
    for i in range(3):
        sf = np.concatenate([x, res, f0d[None], nd[None]], 0)
        p = f'd.dec{i}'
        y = conv1d(leaky(norm(sf, p + '.n1')), W[p + '.c1.w'], W[p + '.c1.b'], pad=1)
        y = conv1d(leaky(y), W[p + '.c2.w'], W[p + '.c2.b'], pad=1)
        x = ((y + conv1d(sf, W[p + '.sc.w'])) * f32(0.7071067690849304)).astype(f32)
    sJ = np.concatenate([x, res, f0d[None], nd[None]], 0)
    y = convT_dw_s2(leaky(norm(sJ, 'd.dec3.n1')), W['d.dec3.pool.w'], W['d.dec3.pool.b'])
    y = conv1d(y, W['d.dec3.c1.w'], W['d.dec3.c1.b'], pad=1)
    y = conv1d(leaky(y), W['d.dec3.c2.w'], W['d.dec3.c2.b'], pad=1)
    sc = conv1d(np.repeat(sJ, 2, axis=1), W['d.dec3.sc.w'])
    x = ((y + sc) * f32(0.7071067690849304)).astype(f32)  # [64, 2F]
    DUMP['trunk'] = x
    return x


def head(x):
    h = conv1d(x, W['h.inp.w'], W['h.inp.b'], pad=3).T  # [2F, 160]
    h = ln(h, W['h.norm0.g'], W['h.norm0.b'], 1e-5)
    for i in range(4):
        h = convnext_block(h, f'h.b{i}', 7, 1, gamma=W[f'h.b{i}.gamma'])
    h = ln(h, W['h.norm1.g'], W['h.norm1.b'], 1e-5)
    u = (h @ W['h.out'] + W['h.out.b']).astype(f32)  # [2F, 642]
    DUMP['head'] = u
    return u


def det_noise(n):
    k = np.arange(1, n + 1, dtype=np.float64)
    return (1.3 * np.sin(0.7311 * k)).astype(f32)


def dsp(u, f0, noise_layout='bins'):
    """u [2F, 642] head rows, f0 [2F] Hz -> waveform [600F]."""
    F2 = u.shape[0]
    u7 = u.reshape(-1, 321)
    u7 = np.concatenate([u7, u7[-1:]], 0)  # [4F+1, 321]
    fr = u7.shape[0]
    ux = u7.T
    uz = ux[:320].reshape(4, 80, fr)
    A, RE, IM, NG = uz[0], uz[1], uz[2], uz[3]
    ub = (np.tanh(ux[320]) * f32(0.5)).astype(f32)
    us = np.concatenate([np.repeat(f0, 2), f0[-1:]])
    uu = ub / np.maximum(us, f32(60.0))
    # Harmonic source.
    N = F2 * 300
    vo = f0.astype(np.float64) * 300.0 / 24000.0
    vA = np.cumsum(vo)
    vD = (vA - np.floor(vA)).astype(f32)
    n = np.arange(N, dtype=f32)
    vc = (n + f32(0.5)) / f32(300.0) - f32(0.5)
    vl = np.minimum(np.maximum(np.floor(vc), 0).astype(np.int64), F2 - 1)
    vy = np.clip(vc - vl.astype(f32), 0, 1).astype(f32)
    vu = np.concatenate([vo[1:], [0.0]]).astype(f32)
    vF = vD[vl] + vy * vu[vl]
    vI = vF - np.floor(vF + f32(0.5))
    vJ = (vI * f32(3.1415927410125732)).astype(f32)
    wd = np.sin(vJ)
    wh = np.where(wd == 0, f32(1.0), wd)
    harm = np.arange(1, 65, dtype=f32)
    K = ((f0[:, None] * harm[None, :] < 11000.0).sum(1) * (f0 > 10.0)).astype(f32)
    Ks = np.repeat(K, 300)
    src = (np.sin(Ks * vJ) * f32(0.1) * np.sin((Ks + 1) * vJ) / wh).astype(f32)
    # STFT, radix 2: blocks of 150 with reflect padding.
    p = O['p'].reshape(-1)
    pad_l, pad_r = int(p[2]), int(p[5])
    sp = np.pad(src, (pad_l, pad_r), mode='reflect')
    wn = len(sp) // 150
    blocks = sp.reshape(wn, 150).T  # [150, wn]
    g = O['g'].reshape(150, 1); iw = O['i'].reshape(150, 1)
    a = blocks[:, :wn - 1] * g
    b = blocks[:, 1:wn] * iw
    xp, xs = a - b, a + b
    noise_t0 = det_noise(2 * 76 * fr).reshape(2, 76, fr)
    noise_t1 = det_noise(2 * 75 * fr).reshape(2, 75, fr)

    def half(M, sgn, omega, DFTc, DFTs, Ic, Is, nscale, nz, xsig):
        xy = (M @ RE).astype(f32)
        xv = ((M @ IM) * sgn).astype(f32)
        ang = omega * uu[None, :]
        c, s = np.cos(ang).astype(f32), np.sin(ang).astype(f32)
        mag = np.exp(np.minimum(M @ A, 6.0)).astype(f32)
        nrm = np.maximum(np.sqrt(xy * xy + xv * xv), f32(1e-4))
        J = mag / nrm
        hr = J * (xy * c - xv * s)
        hi = J * (xy * s + xv * c)
        Xr = DFTc @ xsig
        Xi = DFTs @ xsig
        ng = np.exp(np.minimum(M @ NG, 6.0)).astype(f32)
        yr = hr * Xr - hi * Xi + ng * nz[0] * nscale
        yi = hr * Xi + hi * Xr + ng * nz[1] * nscale
        return Ic @ yr + Is @ yi  # [150, fr]

    odd = half(O['lU'], O['lV'], O['n'], O['8V'], O['94'], O['9d'], O['9m'], O['lB'], noise_t1, xp)
    even = half(O['lK'], O['lL'], O['m'], O['8l'], O['8u'], O['8D'], O['8M'], O['k'], noise_t0, xs)
    # Overlap-add.
    s1 = (even + odd) * g
    s2 = (even - odd) * iw
    out = np.zeros((150, fr + 1), np.float64)
    out[:, :fr] += s1
    out[:, 1:] += s2
    h = O['h'].reshape(150, 1); j = O['j'].reshape(150, 1)
    wsum = np.zeros((150, fr + 1)); wsum[:, :fr] += h; wsum[:, 1:] += j
    out = out / np.maximum(wsum, 1e-8)
    y = out.T.reshape(-1)
    return y[150:150 + N].astype(f32)


def synth(ids, speed=1.0):
    t = text_side(np.array(ids), speed)
    x = trunk(t)
    u = head(x)
    return dsp(u, t['f0'])


if __name__ == '__main__':
    import json
    check = json.load(open(os.environ['CHECK']))
    for i, ids in enumerate(check['ids']):
        y = synth(ids)
        ref = np.fromfile(os.path.join(os.environ['REFS'], f'fp32_{i}.f32'), '<f4')
        n = min(len(y), len(ref))
        err = np.sqrt(((y[:n] - ref[:n]) ** 2).sum() / (ref[:n] ** 2).sum())
        print(i, 'len', len(y), len(ref), 'rel rms', err, 'dur sum', DUMP['dur'].sum())
