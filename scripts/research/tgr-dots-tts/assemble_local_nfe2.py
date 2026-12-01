#!/usr/bin/env python3
"""Assemble complete local ~/models/dots-tts-tgr-mini-28l-nfe2-v45 from local nfe3-v45 base + compact dit_only_v45_nfe2.safetensors."""

from __future__ import annotations

import json
import shutil
import time
from pathlib import Path

from safetensors import safe_open
from safetensors.torch import load_file, save_file


def main():
    src_dir = Path.home() / "models" / "dots-tts-tgr-mini-28l-nfe3-v45"
    dst_dir = Path.home() / "models" / "dots-tts-tgr-mini-28l-nfe2-v45"
    dit_path = Path("/tmp/v45_dit/dit_only_v45_nfe2.safetensors")
    ode_path = Path("/tmp/v45_dit/ode_schedule_nfe2.json")

    assert src_dir.is_dir(), f"Missing {src_dir}"
    assert dit_path.is_file(), f"Missing {dit_path}"
    assert ode_path.is_file(), f"Missing {ode_path}"

    dst_dir.mkdir(parents=True, exist_ok=True)
    # Copy metadata, tokenizer, anchors, speaker_encoder, vocos_48k_v3 (Vocos48kV4-TGR!)
    for item in src_dir.iterdir():
        if item.name in ("model.safetensors", "ode_schedule.json", ".cache", ".huggingface"):
            continue
        dst = dst_dir / item.name
        if item.is_dir():
            if dst.exists():
                shutil.rmtree(dst)
            shutil.copytree(item, dst)
        else:
            shutil.copy2(item, dst)

    shutil.copy2(ode_path, dst_dir / "ode_schedule.json")
    print(f"Copied support files + ode_schedule.json -> {dst_dir}", flush=True)

    t0 = time.perf_counter()
    print("Loading base BF16 model.safetensors...", flush=True)
    base_sd = load_file(str(src_dir / "model.safetensors"), device="cpu")
    dit_sd = load_file(str(dit_path), device="cpu")
    print(f"  base keys={len(base_sd)}, dit keys={len(dit_sd)}", flush=True)

    replaced = 0
    for k, v in dit_sd.items():
        assert k in base_sd, f"Unexpected DiT key {k}"
        assert base_sd[k].shape == v.shape, f"Shape mismatch on {k}: {base_sd[k].shape} vs {v.shape}"
        base_sd[k] = v.to(dtype=base_sd[k].dtype)
        replaced += 1
    assert replaced == len(dit_sd) == 248, f"Expected 248 replaced keys, got {replaced}"

    out_model = dst_dir / "model.safetensors"
    print(f"Saving assembled {out_model}...", flush=True)
    save_file(base_sd, str(out_model), metadata={"format": "pt"})
    dt = time.perf_counter() - t0
    print(f"DONE in {dt:.1f}s! {out_model} ({out_model.stat().st_size / (1024**3):.2f} GB, replaced {replaced} DiT tensors)", flush=True)

    # Sanity check
    with safe_open(str(out_model), framework="numpy") as f:
        print(f"Verified readable safetensors: {len(list(f.keys()))} keys", flush=True)
    print("ode_schedule.json:", json.loads((dst_dir / "ode_schedule.json").read_text()), flush=True)


if __name__ == "__main__":
    main()
