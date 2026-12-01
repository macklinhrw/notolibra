"""Voice Discovery & Mixing Lab on tgr_soar_v2_1800:

Part A — Deep-mine the 1,508 sliced TGR quotes on /vol/characters/quotes_raw.jsonl:
  - Lower min_cluster_size=4 + deduplicate strictly against existing 7 voices & master_anchor
  - Also find extreme real TGR archetypes (highest-pitch female, deepest gruff bass, most distant)
  - Synthesize a clean audition clip on v2_1800 for the top 6 newly discovered rare TGR voices.

Part B — Voice Mixing, Vector Extrapolation & Baked Synthetic Anchors (2-stage production proof):
  - For each of 6 blended / extrapolated recipes in CAM++ space:
      Stage 1: Bake a clean 10-12s neutral anchor WAV using the custom CAM++ vector (via xvector_extractor hook)
      Stage 2: Synthesize a fresh dialogue excerpt using ONLY that baked WAV as a normal static prompt
               (zero Fedora engine changes required!).
"""

from __future__ import annotations

import json
import math
import time
from collections import Counter, defaultdict
from pathlib import Path

import modal

SCRIPT_DIR = Path(__file__).resolve().parent
app = modal.App("tgr-dots-vlab")
vol = modal.Volume.from_name("tts-tgr", create_if_missing=True)
VOL_ROOT = Path("/vol")

# Identical cached base layers as modal_dots.py (0s image rebuild!)
vlab_image = (
    modal.Image.debian_slim(python_version="3.12")
    .apt_install("ffmpeg", "git", "libsndfile1", "build-essential")
    .run_commands(
        "git clone --depth 1 https://github.com/studio-dots-ai/dots.tts.git /opt/dots.tts",
        "pip install --upgrade pip",
        (
            "pip install "
            "torch==2.8.0 torchaudio==2.8.0 transformers==4.57.0 accelerate==1.12.0 "
            "'huggingface-hub>=0.34.0,<1.0' safetensors tensorboard loguru 'langcodes[data]' "
            "einops librosa==0.11.0 soundfile==0.13.1 numpy==2.2.6 pydantic==2.12.5 "
            "PyYAML==6.0.3 torchdiffeq tqdm lingua-language-detector WeTextProcessing "
            "pyloudnorm scipy jiwer"
        ),
        "pip install --no-deps -e /opt/dots.tts",
        (
            "python3 -c \""
            "p='/opt/dots.tts/scripts/train_dots_tts.py'; "
            "s=open(p).read(); "
            "old='# model.set_cfg_droprate(\\n        #     cfg_droprate=self.cfg.train.cfg_droprate,\\n        #     xvec_drop_rate=self.cfg.train.xvec_drop_rate,\\n        # )'; "
            "new='model.set_cfg_droprate(\\n            cfg_droprate=self.cfg.train.cfg_droprate,\\n            xvec_drop_rate=self.cfg.train.xvec_drop_rate,\\n        )'; "
            "assert old in s, 'expected commented set_cfg_droprate block'; "
            "open(p,'w').write(s.replace(old,new,1))"
            "\""
        ),
    )
)


def _estimate_f0_stats_gpu(wav_48k_t, sr: int = 48000) -> tuple[float, float]:
    import torch

    x = wav_48k_t[::3] if sr == 48000 else wav_48k_t
    if x.numel() < 1024:
        return 0.0, 0.0
    frame_len, hop = 1024, 256
    frames = x.unfold(0, frame_len, hop)
    rms = frames.pow(2).mean(dim=1).sqrt()
    frames = frames - frames.mean(dim=1, keepdim=True)
    spec = torch.fft.rfft(frames, n=2048, dim=1)
    ac = torch.fft.irfft(spec.real.pow(2) + spec.imag.pow(2), n=2048, dim=1)
    ac0 = ac[:, 0].clamp_min(1e-12)
    # 70..380 Hz @ 16kHz -> lag 42..228
    lo, hi = 42, 228
    sub = ac[:, lo:hi] / ac0.unsqueeze(1)
    peak_val, peak_idx = sub.max(dim=1)
    voiced = (rms > 0.008) & (peak_val > 0.35)
    if voiced.sum() < 5:
        return 0.0, 0.0
    lags = (peak_idx[voiced] + lo).float()
    f0 = 16000.0 / lags
    q25, q50, q75 = torch.quantile(f0, torch.tensor([0.25, 0.50, 0.75], device=f0.device))
    return float(q50.item()), float((q75 - q25).item())


def _normalize_lufs(wav, sr: int = 48000, target_lufs: float = -20.0, peak_limit_db: float = -1.5):
    import numpy as np
    import pyloudnorm as pyln

    meter = pyln.Meter(sr)
    loudness = meter.integrated_loudness(wav.astype(np.float64))
    if math.isfinite(loudness) and loudness > -60.0:
        gain_db = max(-12.0, min(12.0, target_lufs - loudness))
        out = wav * (10.0 ** (gain_db / 20.0))
    else:
        out = wav.copy()
    peak_lin = 10.0 ** (peak_limit_db / 20.0)
    mx = float(np.max(np.abs(out)))
    if mx > peak_lin:
        out = out * (peak_lin / mx)
    return out.astype(np.float32)


@app.function(
    image=vlab_image,
    gpu=["H100", "H200", "B200", "A100-80GB", "L40S"],
    cpu=4,
    memory=32768,
    timeout=1800,
    volumes={str(VOL_ROOT): vol},
    secrets=[modal.Secret.from_name("huggingface")],
)
def run_voice_lab() -> dict:
    from concurrent.futures import ThreadPoolExecutor

    import librosa
    import numpy as np
    import soundfile as sf
    import torch
    from scipy.cluster.hierarchy import fcluster, linkage
    from scipy.signal import resample_poly
    from scipy.spatial.distance import pdist

    from dots_tts.runtime import DotsTtsRuntime
    from dots_tts.utils.util import seed_everything

    t0 = time.time()
    model_path = "/vol/runs/tgr_soar_v2/checkpoint-00001800/model"
    runtime = DotsTtsRuntime.from_pretrained(
        model_path,
        precision="bfloat16",
        optimize=False,
        max_generate_length=420,
    )
    model = runtime.model
    xvec_extractor = model.xvector_extractor

    def get_raw_xvec_tensor(wav_48k: np.ndarray) -> torch.Tensor:
        with torch.inference_mode():
            return xvec_extractor(torch.from_numpy(wav_48k).unsqueeze(0).unsqueeze(0).to("cuda")).detach().float()

    def get_unit_emb(wav_48k: np.ndarray) -> np.ndarray:
        e = get_raw_xvec_tensor(wav_48k).cpu().numpy().reshape(-1)
        return e / (np.linalg.norm(e) + 1e-12)

    def meas_f0(wav_48k: np.ndarray) -> float:
        w16 = resample_poly(wav_48k, 1, 3).astype(np.float32)
        f0 = librosa.yin(w16, fmin=65, fmax=400, sr=16000)
        voiced = f0[(f0 > 70) & (f0 < 380)]
        return round(float(np.median(voiced)), 1) if len(voiced) >= 10 else 0.0

    # Load existing 8 anchors (master_narrator + voice_01..voice_07)
    clusters_v1 = json.loads((VOL_ROOT / "characters" / "clusters.json").read_text(encoding="utf-8"))
    by_id = {c["cluster_id"]: c for c in clusters_v1["clusters"]}
    anchor_paths = {
        "master": VOL_ROOT / "dataset" / "anchors" / "master_anchor.wav",
        **{f"voice_{i:02d}": VOL_ROOT / "characters" / "samples" / f"voice_{i:02d}" / f"voice_{i:02d}_anchor.wav" for i in range(1, 8)},
    }
    anchor_texts = {
        "master": (VOL_ROOT / "dataset" / "anchors" / "master_anchor.txt").read_text(encoding="utf-8").strip(),
        **{f"voice_{i:02d}": by_id[f"voice_{i:02d}"]["samples"][0]["text"] for i in range(1, 8)},
    }

    raw_xvecs: dict[str, torch.Tensor] = {}
    unit_embs: dict[str, np.ndarray] = {}
    existing_f0s: dict[str, float] = {}
    for k, p in anchor_paths.items():
        w, _ = sf.read(str(p), dtype="float32")
        t_x = get_raw_xvec_tensor(w)
        raw_xvecs[k] = t_x
        e = t_x.cpu().numpy().reshape(-1)
        unit_embs[k] = e / (np.linalg.norm(e) + 1e-12)
        existing_f0s[k] = meas_f0(w)

    mean_xvec_norm = float(np.mean([float(torch.linalg.norm(v).item()) for v in raw_xvecs.values()]))
    existing_mat = np.stack([unit_embs[k] for k in sorted(unit_embs.keys())], axis=0)
    existing_keys = sorted(unit_embs.keys())

    # =========================================================================
    # PART A: Deep-mine all 1,508 quotes for rare distinct real TGR voices
    # =========================================================================
    out_lab = VOL_ROOT / "voice_lab"
    mined_dir = out_lab / "mined"
    mixed_dir = out_lab / "mixed"
    mined_dir.mkdir(parents=True, exist_ok=True)
    mixed_dir.mkdir(parents=True, exist_ok=True)

    quotes = [
        json.loads(line)
        for line in (VOL_ROOT / "characters" / "quotes_raw.jsonl").read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    print(f"[Part A] Embedding {len(quotes):,} quotes to mine rare TGR archetypes ...", flush=True)

    def _read_wav(p: str):
        w, sr = sf.read(p, dtype="float32")
        if w.ndim > 1:
            w = w.mean(axis=1)
        return w, sr

    q_embs, q_f0s = [], []
    with ThreadPoolExecutor(max_workers=8) as pool:
        for base in range(0, len(quotes), 128):
            batch = quotes[base : base + 128]
            loaded = list(pool.map(_read_wav, [r["audio"] for r in batch]))
            for wav, sr in loaded:
                wt = torch.from_numpy(wav).to("cuda", non_blocking=True)
                with torch.inference_mode():
                    e = xvec_extractor(wt.unsqueeze(0).unsqueeze(0)).detach().cpu().float().numpy().reshape(-1)
                    f0_m, _ = _estimate_f0_stats_gpu(wt, sr)
                e /= np.linalg.norm(e) + 1e-12
                q_embs.append(e)
                q_f0s.append(f0_m)

    embs_arr = np.stack(q_embs, axis=0)
    f0_arr = np.array(q_f0s)
    f0_narr = existing_f0s["master"]

    valid_idxs = [i for i in range(len(quotes)) if f0_arr[i] > 65]
    sub_embs = embs_arr[valid_idxs]
    sub_f0 = f0_arr[valid_idxs]
    f0_z = np.clip((sub_f0 - f0_narr) / 55.0, -2.5, 3.0)[:, None] * 0.30
    feat = np.concatenate([sub_embs, f0_z], axis=1)
    feat /= np.linalg.norm(feat, axis=1, keepdims=True) + 1e-12

    dists = pdist(feat, metric="cosine")
    Z = linkage(dists, method="average")
    raw_labels = fcluster(Z, t=0.25, criterion="distance")

    groups: dict[int, list[int]] = defaultdict(list)
    for pos, lbl in enumerate(raw_labels):
        groups[int(lbl)].append(valid_idxs[pos])

    # Keep clusters of size >= 4 that are genuinely distinct from existing 8 anchors
    novel_clusters = []
    for lbl, idxs in groups.items():
        if len(idxs) < 4:
            continue
        c_emb = embs_arr[idxs].mean(axis=0)
        c_emb /= np.linalg.norm(c_emb) + 1e-12
        c_f0 = float(np.median(f0_arr[idxs]))
        sims_ex = existing_mat @ c_emb
        best_ex_i = int(np.argmax(sims_ex))
        max_sim_ex = float(sims_ex[best_ex_i])
        nearest_ex = existing_keys[best_ex_i]
        # Require distinct timbre (sim < 0.85) OR noticeably different pitch (>= 20 Hz)
        if max_sim_ex >= 0.85 and abs(c_f0 - existing_f0s[nearest_ex]) < 20.0:
            continue
        # Must have at least one clean >= 4.5s anchor candidate
        long_idxs = [i for i in idxs if float(quotes[i].get("duration_s", 0)) >= 4.5]
        if not long_idxs:
            continue
        novel_clusters.append({
            "idxs": idxs,
            "long_idxs": long_idxs,
            "emb": c_emb,
            "f0": c_f0,
            "max_sim_ex": max_sim_ex,
            "nearest_ex": nearest_ex,
        })

    # Deduplicate novel clusters against each other (keep most distinct & cleanest!)
    # Score combines novelty (1 - max_sim_ex) + cluster size + pitch diversity
    novel_clusters.sort(key=lambda c: (-(1.0 - c["max_sim_ex"]) - 0.015 * min(len(c["idxs"]), 15)))
    selected_novel = []
    for cl in novel_clusters:
        if any(float(np.dot(cl["emb"], s["emb"])) > 0.84 and abs(cl["f0"] - s["f0"]) < 15.0 for s in selected_novel):
            continue
        selected_novel.append(cl)
        if len(selected_novel) >= 6:
            break

    # Sort selected novel voices by F0 ascending (deepest bass -> highest female!)
    selected_novel.sort(key=lambda c: c["f0"])

    audition_line = (
        "\"You shouldn't have come back to this city alone. "
        "Half the guild already knows your name, and the gates close before midnight.\""
    )

    mined_results = []
    for rank, cl in enumerate(selected_novel):
        vid = f"rare_{rank + 1:02d}"
        c_emb = cl["emb"]
        # Pick best anchor clip (>= 4.5s, highest sim to cluster centroid, prefers 6-11s)
        best_i = max(
            cl["long_idxs"],
            key=lambda i: float(np.dot(embs_arr[i], c_emb)) - 0.02 * abs(float(quotes[i]["duration_s"]) - 8.0),
        )
        q = quotes[best_i]
        anc_wav, sr = sf.read(q["audio"], dtype="float32")
        if anc_wav.ndim > 1:
            anc_wav = anc_wav.mean(axis=1)
        anc_norm = _normalize_lufs(anc_wav, sr=sr, target_lufs=-20.0)
        anc_out = mined_dir / f"{vid}_anchor.wav"
        sf.write(str(anc_out), anc_norm, sr, subtype="PCM_16")

        hints = Counter(quotes[i].get("speaker_hint") for i in cl["idxs"] if quotes[i].get("speaker_hint"))
        books = Counter(quotes[i]["book"] for i in cl["idxs"])

        # Synthesize audition line using v2_1800 prompted by this newly mined real anchor
        seed_everything(42)
        res = runtime.generate(
            text=audition_line,
            prompt_audio_path=str(anc_out),
            prompt_text=q["text"],
            num_steps=10,
            guidance_scale=1.05,
            speaker_scale=1.5,
        )
        gen_wav = _normalize_lufs(res["audio"].detach().float().cpu().squeeze().numpy(), sr=int(res["sample_rate"]))
        gen_out = mined_dir / f"{vid}_synth.wav"
        sf.write(str(gen_out), gen_wav, int(res["sample_rate"]), subtype="PCM_16")
        gen_emb = get_unit_emb(gen_wav)

        info = {
            "voice_id": vid,
            "cluster_clips": len(cl["idxs"]),
            "cluster_f0_hz": round(cl["f0"], 1),
            "anchor_f0_hz": meas_f0(anc_norm),
            "synth_f0_hz": meas_f0(gen_wav),
            "anchor_dur_s": round(len(anc_norm) / float(sr), 2),
            "anchor_book": q["book"],
            "anchor_text": q["text"],
            "speaker_hints": [k for k, _ in hints.most_common(3)],
            "books": dict(books),
            "nearest_existing": cl["nearest_ex"],
            "sim_to_nearest_existing": round(cl["max_sim_ex"], 4),
            "synth_sim_to_anchor": round(float(np.dot(gen_emb, get_unit_emb(anc_norm))), 4),
            "synth_sim_to_master": round(float(np.dot(gen_emb, unit_embs["master"])), 4),
            "anchor_vol": str(anc_out),
            "synth_vol": str(gen_out),
        }
        print(
            f"  [Mined {vid}] clips={info['cluster_clips']:2d} | f0={info['cluster_f0_hz']:5.1f}Hz (synth {info['synth_f0_hz']:5.1f}Hz) "
            f"| nearest={info['nearest_existing']}({info['sim_to_nearest_existing']:.3f}) "
            f"| synth_sim={info['synth_sim_to_anchor']:.3f} vs master={info['synth_sim_to_master']:.3f} | hints={info['speaker_hints']}",
            flush=True,
        )
        mined_results.append(info)

    # =========================================================================
    # PART B: Voice Mixing, Extrapolation & 2-Stage Baked Synthetic Anchors
    # =========================================================================
    print("\n[Part B] Baking 6 mixed/extrapolated synthetic anchors & testing static reuse ...", flush=True)

    def make_blended_xvec(weights: dict[str, float]) -> torch.Tensor:
        vec = np.zeros_like(unit_embs["master"])
        for k, w in weights.items():
            vec = vec + float(w) * unit_embs[k]
        vec = vec / (np.linalg.norm(vec) + 1e-12)
        return torch.from_numpy(vec * mean_xvec_norm).unsqueeze(0).to(device="cuda", dtype=torch.float32)

    bake_neutral_text = (
        "When the fog lifted over the harbor, only three trading ships remained tied along the stone pier. "
        "The dockmaster checked his ledger twice, nodded once to the watchman, and walked back inside."
    )

    recipes = [
        {
            "id": "mix_01_bright_female_extrap",
            "label": "Extrapolated bright female (voice_05 + 0.45*(voice_05 - master), pure g_cond)",
            "weights": {"voice_05": 1.45, "master": -0.45},
            "cadence_anchor": None,
            "test_line": (
                "\"Don't look back at the cliff. Keep following the ridge trail, and we will reach the temple lamps before the storm breaks.\""
            ),
        },
        {
            "id": "mix_02_regal_female_cross",
            "label": "Cross-conditioned regal woman (0.75*voice_05 + 0.25*voice_07 g_cond, voice_05 cadence)",
            "weights": {"voice_05": 0.75, "voice_07": 0.25},
            "cadence_anchor": "voice_05",
            "test_line": (
                "\"You dare bring a half-finished bargain into my hall? Sit down, pour the tea, and tell me what you are really hiding.\""
            ),
        },
        {
            "id": "mix_03_deep_boss_extrap",
            "label": "Extrapolated deep bass commander (voice_06 + 0.50*(voice_06 - master), pure g_cond)",
            "weights": {"voice_06": 1.50, "master": -0.50},
            "cadence_anchor": None,
            "test_line": (
                "\"Burn the bridge behind us. No soldier crosses back into that valley until the northern gate falls.\""
            ),
        },
        {
            "id": "mix_04_gravelly_antihero",
            "label": "Blended cold antihero (0.50*voice_04 + 0.50*voice_06, pure g_cond)",
            "weights": {"voice_04": 0.50, "voice_06": 0.50},
            "cadence_anchor": None,
            "test_line": (
                "\"Keep your silver. I didn't pull you out of that cellar out of kindness, and you're going to owe me something far more useful.\""
            ),
        },
        {
            "id": "mix_05_ancient_elder",
            "label": "Blended ancient sage (0.45*voice_06 + 0.55*voice_07, voice_07 cadence)",
            "weights": {"voice_06": 0.45, "voice_07": 0.55},
            "cadence_anchor": "voice_07",
            "test_line": (
                "\"Five hundred years pass like dust on a windowsill. Men fight over empires, and the mountain scarcely remembers their names.\""
            ),
        },
        {
            "id": "mix_06_young_protagonist",
            "label": "Blended youthful teen lead (0.65*voice_02 + 0.35*voice_05, pure g_cond)",
            "weights": {"voice_02": 0.65, "voice_05": 0.35},
            "cadence_anchor": None,
            "test_line": (
                "\"Wait — did you see that violet light drop behind the magistrate's wall? If we hurry, we can get there before the patrols wake up.\""
            ),
        },
    ]

    mixed_results = []
    orig_xvec = model.xvector_extractor
    orig_xvec_forward = orig_xvec.forward
    vol.commit()  # persist Part A before Part B!
    for rec in recipes:
        rid = rec["id"]
        target_xvec = make_blended_xvec(rec["weights"])
        target_unit = (target_xvec.detach().cpu().numpy().reshape(-1))
        target_unit /= np.linalg.norm(target_unit) + 1e-12

        # Stage 1: Bake clean 10-12s neutral synthetic anchor WAV
        # Clear any prompt conditioning caches on model so custom xvec is always recomputed
        for attr in dir(model):
            if "cache" in attr.lower():
                obj = getattr(model, attr, None)
                if isinstance(obj, dict):
                    obj.clear()

        called = [0]

        def _custom_forward(*args, _tv=target_xvec, _c=called, **kwargs):
            _c[0] += 1
            return _tv

        orig_xvec.forward = _custom_forward
        try:
            seed_everything(42)
            if rec["cadence_anchor"] is None:
                # Pure g_cond bake (prompt_text=None -> use_prompt_prefill=False, uses ONLY our blended g_cond!)
                bake_res = runtime.generate(
                    text=bake_neutral_text,
                    prompt_audio_path=str(anchor_paths["master"]),
                    prompt_text=None,
                    num_steps=10,
                    guidance_scale=1.05,
                    speaker_scale=1.5,
                )
            else:
                ca = rec["cadence_anchor"]
                bake_res = runtime.generate(
                    text=bake_neutral_text,
                    prompt_audio_path=str(anchor_paths[ca]),
                    prompt_text=anchor_texts[ca],
                    num_steps=10,
                    guidance_scale=1.05,
                    speaker_scale=1.5,
                )
            assert called[0] >= 1, f"Custom xvec hook did not fire for {rid} (stale cache!)"
        finally:
            orig_xvec.forward = orig_xvec_forward
            for attr in dir(model):
                if "cache" in attr.lower():
                    obj = getattr(model, attr, None)
                    if isinstance(obj, dict):
                        obj.clear()

        baked_wav = _normalize_lufs(bake_res["audio"].detach().float().cpu().squeeze().numpy(), sr=int(bake_res["sample_rate"]))
        baked_path = mixed_dir / f"{rid}_baked_anchor.wav"
        sf.write(str(baked_path), baked_wav, int(bake_res["sample_rate"]), subtype="PCM_16")
        baked_emb = get_unit_emb(baked_wav)

        # Stage 2: Normal production synthesis using ONLY the baked anchor WAV + text (standard static prompt!)
        seed_everything(108)
        test_res = runtime.generate(
            text=rec["test_line"],
            prompt_audio_path=str(baked_path),
            prompt_text=bake_neutral_text,
            num_steps=10,
            guidance_scale=1.05,
            speaker_scale=1.5,
        )
        test_wav = _normalize_lufs(test_res["audio"].detach().float().cpu().squeeze().numpy(), sr=int(test_res["sample_rate"]))
        test_path = mixed_dir / f"{rid}_test.wav"
        sf.write(str(test_path), test_wav, int(test_res["sample_rate"]), subtype="PCM_16")
        test_emb = get_unit_emb(test_wav)

        sims_to_ex = existing_mat @ test_emb
        best_ex_i = int(np.argmax(sims_to_ex))

        m_info = {
            "id": rid,
            "label": rec["label"],
            "baked_f0_hz": meas_f0(baked_wav),
            "test_f0_hz": meas_f0(test_wav),
            "baked_dur_s": round(len(baked_wav) / 48000.0, 2),
            "test_dur_s": round(len(test_wav) / 48000.0, 2),
            "baked_vs_target_vec_sim": round(float(np.dot(baked_emb, target_unit)), 4),
            "test_vs_baked_lock_sim": round(float(np.dot(test_emb, baked_emb)), 4),
            "test_vs_master_sim": round(float(np.dot(test_emb, unit_embs["master"])), 4),
            "nearest_existing": existing_keys[best_ex_i],
            "sim_to_nearest_existing": round(float(sims_to_ex[best_ex_i]), 4),
            "baked_vol": str(baked_path),
            "test_vol": str(test_path),
        }
        print(
            f"  [Mixed {rid}] f0={m_info['test_f0_hz']:5.1f}Hz | lock_sim={m_info['test_vs_baked_lock_sim']:.4f} "
            f"| vs_target={m_info['baked_vs_target_vec_sim']:.4f} | vs_master={m_info['test_vs_master_sim']:.4f} "
            f"| nearest={m_info['nearest_existing']}({m_info['sim_to_nearest_existing']:.3f})",
            flush=True,
        )
        mixed_results.append(m_info)

    summary = {
        "mined_rare_voices": mined_results,
        "mixed_baked_voices": mixed_results,
        "elapsed_s": round(time.time() - t0, 1),
    }
    (out_lab / "voice_lab_summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    vol.commit()
    return summary


@app.local_entrypoint()
def main():
    res = run_voice_lab.remote()
    out_p = SCRIPT_DIR / "out" / "voice_lab_summary.json"
    out_p.write_text(json.dumps(res, indent=2), encoding="utf-8")
    print(f"\nVoice Lab complete in {res['elapsed_s']}s -> {out_p}")
