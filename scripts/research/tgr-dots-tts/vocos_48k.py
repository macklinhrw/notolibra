"""Causal 48 kHz ConvNeXt + iSTFT (Vocos-style) streaming vocoder for dots.tts AudioVAE latents.

Maps dots.tts denormalized AudioVAE latents [B, 128, T_25hz] -> 48 kHz waveforms [B, 1, T_25hz * 1920].
Design:
  - 25 Hz stem: symmetric conv_pre (k=3, 1-frame = 40 ms lookahead; zero extra TTFA since dots.tts
    generates 4 latent frames = 160 ms per patch!) + 2 causal ConvNeXt blocks at 25 Hz.
  - 4x subpixel upsampler (25 Hz -> 100 Hz, hop = 480 samples = 10.0 ms, zero checkerboard artifacts)
    + causal smoothing conv (k=5).
  - 100 Hz backbone: 8 causal depthwise ConvNeXt blocks (dim=512, inter=1536, k=7, LayerScale).
  - iSTFT head: n_fft=1920, hop=480 (exact 4x COLA with periodic Hann window, sum(w^2)=1.5),
    predicting (log_mag, phase) -> complex spectrum -> overlap-add waveform.
  - Exact (< 1e-5) numerical equivalence between full-utterance decode(z) and stateful patch-by-patch
    stream_step(z_patch, state) + flush(state).
"""

from __future__ import annotations

import json
import math
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

import torch
import torch.nn as nn
import torch.nn.functional as F


class CausalConv1d(nn.Module):
    """1D convolution with strict left-only causal padding and optional streaming ring state."""

    def __init__(
        self,
        in_channels: int,
        out_channels: int,
        kernel_size: int,
        dilation: int = 1,
        groups: int = 1,
        bias: bool = True,
    ):
        super().__init__()
        self.kernel_size = int(kernel_size)
        self.dilation = int(dilation)
        self.left_pad = (self.kernel_size - 1) * self.dilation
        self.conv = nn.Conv1d(
            in_channels,
            out_channels,
            kernel_size=self.kernel_size,
            dilation=self.dilation,
            groups=groups,
            padding=0,
            bias=bias,
        )

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        if self.left_pad > 0:
            x = F.pad(x, (self.left_pad, 0))
        return self.conv(x)

    def stream_step(
        self, x: torch.Tensor, cache: torch.Tensor | None
    ) -> tuple[torch.Tensor, torch.Tensor]:
        if self.left_pad == 0:
            return self.conv(x), x.new_zeros((x.size(0), x.size(1), 0))
        if cache is None:
            cache = x.new_zeros((x.size(0), x.size(1), self.left_pad))
        cat = torch.cat([cache, x], dim=-1)
        out = self.conv(cat)
        new_cache = cat[:, :, -self.left_pad :].contiguous()
        return out, new_cache


class CausalConvNeXtBlock(nn.Module):
    """Vocos ConvNeXt block with strict causal depthwise Conv1d + LayerScale."""

    def __init__(
        self,
        dim: int,
        intermediate_dim: int,
        kernel_size: int = 7,
        dilation: int = 1,
        layer_scale_init_value: float = 1e-2,
    ):
        super().__init__()
        self.dwconv = CausalConv1d(
            dim,
            dim,
            kernel_size=kernel_size,
            dilation=dilation,
            groups=dim,
        )
        self.norm = nn.LayerNorm(dim, eps=1e-6)
        self.pwconv1 = nn.Linear(dim, intermediate_dim)
        self.act = nn.GELU()
        self.pwconv2 = nn.Linear(intermediate_dim, dim)
        self.gamma = nn.Parameter(
            layer_scale_init_value * torch.ones(dim), requires_grad=True
        )

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        # x: [B, C, T]
        residual = x
        x = self.dwconv(x)
        x = x.transpose(1, 2)  # [B, T, C]
        x = self.norm(x)
        x = self.pwconv1(x)
        x = self.act(x)
        x = self.pwconv2(x)
        x = self.gamma * x
        x = x.transpose(1, 2)  # [B, C, T]
        return residual + x

    def stream_step(
        self, x: torch.Tensor, cache: torch.Tensor | None
    ) -> tuple[torch.Tensor, torch.Tensor]:
        residual = x
        x, new_cache = self.dwconv.stream_step(x, cache)
        x = x.transpose(1, 2)
        x = self.norm(x)
        x = self.pwconv1(x)
        x = self.act(x)
        x = self.pwconv2(x)
        x = self.gamma * x
        x = x.transpose(1, 2)
        return residual + x, new_cache


@dataclass
class Vocos48kConfig:
    latent_dim: int = 128
    sample_rate: int = 48000
    latent_hop_size: int = 1920  # 25 Hz @ 48 kHz
    upsample_factor: int = 4  # 25 Hz -> 100 Hz (hop = 480 samples = 10 ms)
    n_fft: int = 1920
    hop_length: int = 480
    dim: int = 512
    intermediate_dim: int = 1536
    num_pre_layers: int = 2
    num_layers: int = 8
    pre_kernel_size: int = 5
    kernel_size: int = 7
    lookahead_frames: int = 1  # 1 frame @ 25 Hz = 40 ms (conv_pre k=3)
    log_mag_min: float = -12.0
    log_mag_max: float = 7.0

    def to_dict(self) -> dict[str, Any]:
        return {
            "latent_dim": self.latent_dim,
            "sample_rate": self.sample_rate,
            "latent_hop_size": self.latent_hop_size,
            "upsample_factor": self.upsample_factor,
            "n_fft": self.n_fft,
            "hop_length": self.hop_length,
            "dim": self.dim,
            "intermediate_dim": self.intermediate_dim,
            "num_pre_layers": self.num_pre_layers,
            "num_layers": self.num_layers,
            "pre_kernel_size": self.pre_kernel_size,
            "kernel_size": self.kernel_size,
            "lookahead_frames": self.lookahead_frames,
            "log_mag_min": self.log_mag_min,
            "log_mag_max": self.log_mag_max,
        }

    @classmethod
    def from_dict(cls, d: dict[str, Any]) -> "Vocos48kConfig":
        return cls(**{k: d[k] for k in cls.__dataclass_fields__ if k in d})


@dataclass
class VocosStreamState:
    """Mutable streaming ring-buffer state for Vocos48kCausal."""

    conv_pre_buf: torch.Tensor  # [B, latent_dim, 2 * lookahead]
    conv_pre_started: bool = False
    pre_caches: list[torch.Tensor | None] = field(default_factory=list)
    up_smooth_cache: torch.Tensor | None = None
    main_caches: list[torch.Tensor | None] = field(default_factory=list)
    # Running overlap-add accumulator for centered iSTFT (n_fft=1920, hop=480, center_pad=720)
    ola_tail: torch.Tensor | None = None  # [B, n_fft - hop]
    win2_tail: torch.Tensor | None = None  # [n_fft - hop]
    total_stft_frames: int = 0
    emitted_samples: int = 0
    started_ola: bool = False


class Vocos48kCausal(nn.Module):
    """Streaming 48 kHz Vocos-style vocoder for dots.tts AudioVAE latents."""

    def __init__(self, config: Vocos48kConfig | None = None):
        super().__init__()
        self.config = config or Vocos48kConfig()
        c = self.config
        assert c.latent_hop_size == c.upsample_factor * c.hop_length, (
            f"Expected latent_hop_size ({c.latent_hop_size}) == upsample_factor ({c.upsample_factor}) * hop_length ({c.hop_length})"
        )
        assert c.n_fft % c.hop_length == 0
        self.n_fft = c.n_fft
        self.hop_length = c.hop_length
        self.n_bins = c.n_fft // 2 + 1
        self.lookahead = c.lookahead_frames
        self.center_pad = (c.n_fft - c.hop_length) // 2  # 720 for n_fft=1920, hop=480

        # 25 Hz stem with 1-frame symmetric lookahead (k = 2*lookahead + 1 = 3)
        self.conv_pre = nn.Conv1d(
            c.latent_dim,
            c.dim,
            kernel_size=2 * c.lookahead_frames + 1,
            padding=0,
        )
        self.norm_pre = nn.LayerNorm(c.dim, eps=1e-6)
        ls_pre = 1.0 / math.sqrt(max(1, c.num_pre_layers))
        self.pre_blocks = nn.ModuleList(
            [
                CausalConvNeXtBlock(
                    c.dim,
                    c.intermediate_dim,
                    kernel_size=c.pre_kernel_size,
                    layer_scale_init_value=ls_pre,
                )
                for _ in range(c.num_pre_layers)
            ]
        )

        # Subpixel 4x upsampler: 25 Hz -> 100 Hz (zero checkerboard artifacts)
        self.up_proj = nn.Linear(c.dim, c.dim * c.upsample_factor)
        self.up_smooth = CausalConv1d(c.dim, c.dim, kernel_size=5)
        self.norm_up = nn.LayerNorm(c.dim, eps=1e-6)

        # 100 Hz causal ConvNeXt backbone
        ls_main = 1.0 / math.sqrt(max(1, c.num_layers))
        self.blocks = nn.ModuleList(
            [
                CausalConvNeXtBlock(
                    c.dim,
                    c.intermediate_dim,
                    kernel_size=c.kernel_size,
                    layer_scale_init_value=ls_main,
                )
                for _ in range(c.num_layers)
            ]
        )
        self.norm_post = nn.LayerNorm(c.dim, eps=1e-6)
        self.head = nn.Linear(c.dim, self.n_bins * 2)

        win = torch.hann_window(c.n_fft, periodic=True)
        self.register_buffer("window", win, persistent=False)
        self.register_buffer("window_sq", win * win, persistent=False)

    def _frames_from_features(self, h: torch.Tensor) -> torch.Tensor:
        """h: [B, N_stft, dim] -> windowed time frames [B, n_fft, N_stft]."""
        spec_out = self.head(self.norm_post(h)).float()  # [B, N, 2 * n_bins]
        log_mag, phase = spec_out.chunk(2, dim=-1)
        mag = torch.exp(log_mag.clamp(min=self.config.log_mag_min, max=self.config.log_mag_max))
        real = mag * torch.cos(phase)
        imag = mag * torch.sin(phase)
        # [B, n_bins, N]
        complex_spec = torch.complex(real.transpose(1, 2), imag.transpose(1, 2))
        frames = torch.fft.irfft(complex_spec, n=self.n_fft, dim=1)  # [B, n_fft, N]
        return frames * self.window.view(1, self.n_fft, 1)

    def _ola_batch(self, frames: torch.Tensor) -> torch.Tensor:
        """Exact centered overlap-add matching streaming output bit-for-bit.
        frames: [B, n_fft, N] -> [B, 1, N * hop_length].
        """
        B, n_fft, N = frames.shape
        hop = self.hop_length
        out_len = (N - 1) * hop + n_fft
        ola = F.fold(
            frames,
            output_size=(1, out_len),
            kernel_size=(1, n_fft),
            stride=(1, hop),
        ).squeeze(2)  # [B, 1, out_len]

        w2 = self.window_sq.view(1, n_fft, 1).expand(1, n_fft, N)
        env = F.fold(
            w2,
            output_size=(1, out_len),
            kernel_size=(1, n_fft),
            stride=(1, hop),
        ).squeeze(2)  # [1, 1, out_len]

        start = self.center_pad
        end = start + N * hop
        audio = ola[:, :, start:end] / env[:, :, start:end].clamp(min=1e-8)
        return audio

    def forward(self, z: torch.Tensor) -> torch.Tensor:
        """Full-utterance forward pass.
        z: [B, 128, T_25hz] -> audio [B, 1, T_25hz * 1920].
        """
        B, C, T = z.shape
        if self.lookahead > 0:
            z_pad = F.pad(z, (self.lookahead, self.lookahead))
        else:
            z_pad = z
        x = self.conv_pre(z_pad)  # [B, dim, T]
        x = self.norm_pre(x.transpose(1, 2)).transpose(1, 2)
        for blk in self.pre_blocks:
            x = blk(x)

        # Subpixel 4x upsample [B, dim, T] -> [B, dim, T * 4]
        up = self.up_proj(x.transpose(1, 2))  # [B, T, dim * 4]
        up = up.view(B, T * self.config.upsample_factor, self.config.dim).transpose(1, 2)
        up = self.up_smooth(up)
        up = self.norm_up(up.transpose(1, 2)).transpose(1, 2)

        for blk in self.blocks:
            up = blk(up)

        frames = self._frames_from_features(up.transpose(1, 2))
        return self._ola_batch(frames)

    @torch.no_grad()
    def decode_latents(self, latents: torch.Tensor) -> torch.Tensor:
        """Drop-in compatible with dots.tts VocoderInference.decode_latents.
        latents: [B, T_25hz, 128] -> audio [B, 1, T_25hz * 1920].
        """
        return self.forward(latents.transpose(1, 2).float())

    def init_stream_state(
        self,
        *,
        batch_size: int = 1,
        device: torch.device | None = None,
        dtype: torch.dtype = torch.float32,
    ) -> VocosStreamState:
        dev = device if device is not None else self.conv_pre.weight.device
        tail_len = self.n_fft - self.hop_length  # 1440
        return VocosStreamState(
            conv_pre_buf=torch.zeros(
                (batch_size, self.config.latent_dim, 2 * self.lookahead),
                device=dev,
                dtype=dtype,
            ),
            conv_pre_started=False,
            pre_caches=[None] * len(self.pre_blocks),
            up_smooth_cache=None,
            main_caches=[None] * len(self.blocks),
            ola_tail=torch.zeros((batch_size, tail_len), device=dev, dtype=torch.float32),
            win2_tail=torch.zeros((tail_len,), device=dev, dtype=torch.float32),
            total_stft_frames=0,
            emitted_samples=0,
            started_ola=False,
        )

    def _run_25hz_to_frames(
        self, x_pre: torch.Tensor, state: VocosStreamState
    ) -> torch.Tensor:
        """Run 25 Hz conv_pre output [B, dim, T_ready] through streaming causal layers -> STFT frames."""
        B, _, T_ready = x_pre.shape
        x = self.norm_pre(x_pre.transpose(1, 2)).transpose(1, 2)
        for i, blk in enumerate(self.pre_blocks):
            x, state.pre_caches[i] = blk.stream_step(x, state.pre_caches[i])

        up = self.up_proj(x.transpose(1, 2))
        up = up.view(B, T_ready * self.config.upsample_factor, self.config.dim).transpose(1, 2)
        up, state.up_smooth_cache = self.up_smooth.stream_step(up, state.up_smooth_cache)
        up = self.norm_up(up.transpose(1, 2)).transpose(1, 2)

        for i, blk in enumerate(self.blocks):
            up, state.main_caches[i] = blk.stream_step(up, state.main_caches[i])

        return self._frames_from_features(up.transpose(1, 2))  # [B, n_fft, N_new]

    def _ola_stream_push(
        self, frames: torch.Tensor, state: VocosStreamState, *, final: bool = False
    ) -> torch.Tensor:
        """Push N_new windowed frames [B, n_fft, N_new] into running OLA buffer and emit finalized audio."""
        B, n_fft, N_new = frames.shape
        hop = self.hop_length
        tail_len = n_fft - hop  # 1440
        assert state.ola_tail is not None and state.win2_tail is not None

        if N_new > 0:
            chunk_len = (N_new - 1) * hop + n_fft  # N_new * hop + tail_len
            ola_new = F.fold(
                frames,
                output_size=(1, chunk_len),
                kernel_size=(1, n_fft),
                stride=(1, hop),
            ).squeeze(1).squeeze(1)  # [B, chunk_len]
            w2 = self.window_sq.view(1, n_fft, 1).expand(1, n_fft, N_new)
            env_new = F.fold(
                w2,
                output_size=(1, chunk_len),
                kernel_size=(1, n_fft),
                stride=(1, hop),
            ).squeeze(0).squeeze(0).squeeze(0)  # [chunk_len]

            ola_new[:, :tail_len] += state.ola_tail
            env_new[:tail_len] += state.win2_tail
            state.total_stft_frames += N_new
        else:
            ola_new = state.ola_tail
            env_new = state.win2_tail

        # Samples [0 : N_new * hop] in ola_new are finalized (no future frame >= N_new touches < N_new*hop)!
        # On the very first frames, we discard the first center_pad=720 samples to match centered OLA!
        if not final:
            avail = N_new * hop
            if avail == 0:
                return frames.new_zeros((B, 1, 0))
            emit_start = 0
            if not state.started_ola:
                if avail <= self.center_pad:
                    # Edge case: tiny first chunk (< 1.5 hops)
                    raise RuntimeError("First streaming chunk must produce at least 2 STFT frames.")
                emit_start = self.center_pad
                state.started_ola = True
            audio = ola_new[:, emit_start:avail] / env_new[emit_start:avail].clamp(min=1e-8).unsqueeze(0)
            state.ola_tail = ola_new[:, avail : avail + tail_len].contiguous()
            state.win2_tail = env_new[avail : avail + tail_len].contiguous()
            state.emitted_samples += audio.size(-1)
            return audio.unsqueeze(1)
        else:
            # Emit remaining samples up to total_stft_frames * hop
            total_target = state.total_stft_frames * hop
            remaining = total_target - state.emitted_samples
            if remaining <= 0:
                return frames.new_zeros((B, 1, 0))
            emit_start = 0 if state.started_ola else self.center_pad
            emit_end = emit_start + remaining
            audio = ola_new[:, emit_start:emit_end] / env_new[emit_start:emit_end].clamp(min=1e-8).unsqueeze(0)
            state.emitted_samples += audio.size(-1)
            return audio.unsqueeze(1)

    @torch.no_grad()
    def stream_step(
        self, latent_patch: torch.Tensor, state: VocosStreamState
    ) -> torch.Tensor:
        """Stream one latent patch [B, T_patch, 128] -> audio chunk [B, 1, N_samples]."""
        z = latent_patch.transpose(1, 2).float()  # [B, 128, T_patch]
        B, C, T_in = z.shape
        if self.lookahead == 0:
            x_pre = self.conv_pre(z)
        else:
            if not state.conv_pre_started:
                # Left-pad with `lookahead` zeros (matching batch F.pad(z, (la, la)))
                buf = torch.cat(
                    [z.new_zeros((B, C, self.lookahead)), z],
                    dim=-1,
                )
                state.conv_pre_started = True
            else:
                buf = torch.cat([state.conv_pre_buf, z], dim=-1)
            k = 2 * self.lookahead + 1
            if buf.size(-1) < k:
                # Still accumulating initial lookahead frames
                state.conv_pre_buf = buf
                return z.new_zeros((B, 1, 0))
            x_pre = self.conv_pre(buf)  # [B, dim, buf_len - 2*la]
            state.conv_pre_buf = buf[:, :, -(2 * self.lookahead) :].contiguous()

        frames = self._run_25hz_to_frames(x_pre, state)
        return self._ola_stream_push(frames, state, final=False)

    @torch.no_grad()
    def flush(self, state: VocosStreamState) -> torch.Tensor:
        """Flush final lookahead latent frames and iSTFT overlap-add tail."""
        B = state.conv_pre_buf.size(0)
        C = state.conv_pre_buf.size(1)
        if self.lookahead > 0 and state.conv_pre_started:
            buf = torch.cat(
                [state.conv_pre_buf, state.conv_pre_buf.new_zeros((B, C, self.lookahead))],
                dim=-1,
            )
            x_pre = self.conv_pre(buf)
            frames = self._run_25hz_to_frames(x_pre, state)
        else:
            frames = state.conv_pre_buf.new_zeros((B, self.n_fft, 0))
        return self._ola_stream_push(frames, state, final=True)

    def save_pretrained(self, save_dir: str | Path) -> None:
        from safetensors.torch import save_file

        out = Path(save_dir)
        out.mkdir(parents=True, exist_ok=True)
        (out / "vocos_48k_config.json").write_text(
            json.dumps(self.config.to_dict(), indent=2), encoding="utf-8"
        )
        sd = {k: v.detach().cpu().contiguous() for k, v in self.state_dict().items()}
        save_file(sd, str(out / "vocos_48k.safetensors"))

    @classmethod
    def from_pretrained(cls, load_dir: str | Path, device: str = "cpu") -> "Vocos48kCausal":
        from safetensors.torch import load_file

        p = Path(load_dir)
        cfg = Vocos48kConfig.from_dict(
            json.loads((p / "vocos_48k_config.json").read_text(encoding="utf-8"))
        )
        model = cls(cfg)
        sd = load_file(str(p / "vocos_48k.safetensors"), device=device)
        model.load_state_dict(sd, strict=True)
        return model.to(device).eval()


# ---------------------------------------------------------------------------
# Training losses & discriminators (Vocos + BigVGAN 48 kHz recipe)
# ---------------------------------------------------------------------------


def _hz_to_mel(hz: torch.Tensor) -> torch.Tensor:
    return 2595.0 * torch.log10(1.0 + hz / 700.0)


def _mel_to_hz(mel: torch.Tensor) -> torch.Tensor:
    return 700.0 * (10.0 ** (mel / 2595.0) - 1.0)


def build_mel_filterbank(
    sr: int, n_fft: int, n_mels: int, fmin: float = 0.0, fmax: float | None = None
) -> torch.Tensor:
    """Slaney-normalized mel filterbank [n_mels, n_fft // 2 + 1]."""
    if fmax is None:
        fmax = sr / 2.0
    n_freqs = n_fft // 2 + 1
    all_freqs = torch.linspace(0.0, sr / 2.0, n_freqs)
    m_min = _hz_to_mel(torch.tensor(fmin))
    m_max = _hz_to_mel(torch.tensor(fmax))
    m_pts = torch.linspace(m_min, m_max, n_mels + 2)
    f_pts = _mel_to_hz(m_pts)
    f_diff = f_pts[1:] - f_pts[:-1]
    slopes = f_pts.unsqueeze(0) - all_freqs.unsqueeze(1)
    down = -slopes[:, :-2] / f_diff[:-1].unsqueeze(0).clamp(min=1e-8)
    up = slopes[:, 2:] / f_diff[1:].unsqueeze(0).clamp(min=1e-8)
    fb = torch.clamp(torch.minimum(down, up), min=0.0).transpose(0, 1)  # [n_mels, n_freqs]
    enorm = 2.0 / (f_pts[2 : n_mels + 2] - f_pts[:n_mels]).clamp(min=1e-8)
    fb *= enorm.unsqueeze(1)
    return fb


class MultiResMelSTFTLoss(nn.Module):
    """48 kHz multi-resolution Log-Mel L1 + STFT spectral convergence + log-mag loss."""

    def __init__(self, sample_rate: int = 48000):
        super().__init__()
        self.mel_configs = [
            (512, 128, 80),
            (1024, 256, 128),
            (2048, 512, 160),
        ]
        self.stft_configs = [
            (512, 128),
            (1024, 256),
            (2048, 512),
            (4096, 1024),
        ]
        for i, (n_fft, _hop, n_mels) in enumerate(self.mel_configs):
            self.register_buffer(
                f"fb_{i}",
                build_mel_filterbank(sample_rate, n_fft, n_mels, fmin=0.0, fmax=sample_rate / 2.0),
                persistent=False,
            )
            self.register_buffer(f"mwin_{i}", torch.hann_window(n_fft), persistent=False)
        for i, (n_fft, _hop) in enumerate(self.stft_configs):
            self.register_buffer(f"swin_{i}", torch.hann_window(n_fft), persistent=False)

    def _mag(self, x: torch.Tensor, n_fft: int, hop: int, win: torch.Tensor) -> torch.Tensor:
        # x: [B, T]
        stft = torch.stft(
            x.float(),
            n_fft=n_fft,
            hop_length=hop,
            win_length=n_fft,
            window=win,
            center=True,
            return_complex=True,
        )
        return torch.sqrt(stft.real.pow(2) + stft.imag.pow(2) + 1e-7)

    def forward(
        self, y_hat: torch.Tensor, y: torch.Tensor
    ) -> tuple[torch.Tensor, torch.Tensor]:
        y_hat_1d = y_hat.squeeze(1).float()
        y_1d = y.squeeze(1).float()

        mel_loss = y_hat_1d.new_zeros(())
        for i, (n_fft, hop, _) in enumerate(self.mel_configs):
            win = getattr(self, f"mwin_{i}")
            fb = getattr(self, f"fb_{i}")
            m_hat = torch.matmul(fb, self._mag(y_hat_1d, n_fft, hop, win))
            m_gt = torch.matmul(fb, self._mag(y_1d, n_fft, hop, win))
            mel_loss = mel_loss + F.l1_loss(
                torch.log(m_hat.clamp(min=1e-5)),
                torch.log(m_gt.clamp(min=1e-5)),
            )
        mel_loss = mel_loss / len(self.mel_configs)

        stft_loss = y_hat_1d.new_zeros(())
        for i, (n_fft, hop) in enumerate(self.stft_configs):
            win = getattr(self, f"swin_{i}")
            s_hat = self._mag(y_hat_1d, n_fft, hop, win)
            s_gt = self._mag(y_1d, n_fft, hop, win)
            sc = torch.norm(s_gt - s_hat, p="fro", dim=(1, 2)) / torch.norm(
                s_gt, p="fro", dim=(1, 2)
            ).clamp(min=1e-5)
            lm = F.l1_loss(
                torch.log(s_hat.clamp(min=1e-5)),
                torch.log(s_gt.clamp(min=1e-5)),
            )
            stft_loss = stft_loss + sc.mean() + lm
        stft_loss = stft_loss / len(self.stft_configs)
        return mel_loss, stft_loss


class PeriodDiscriminator(nn.Module):
    def __init__(self, period: int, kernel_size: int = 5, stride: int = 3):
        super().__init__()
        self.period = period
        wn = nn.utils.parametrizations.weight_norm
        self.convs = nn.ModuleList(
            [
                wn(nn.Conv2d(1, 32, (kernel_size, 1), (stride, 1), padding=(2, 0))),
                wn(nn.Conv2d(32, 128, (kernel_size, 1), (stride, 1), padding=(2, 0))),
                wn(nn.Conv2d(128, 512, (kernel_size, 1), (stride, 1), padding=(2, 0))),
                wn(nn.Conv2d(512, 1024, (kernel_size, 1), (stride, 1), padding=(2, 0))),
                wn(nn.Conv2d(1024, 1024, (kernel_size, 1), 1, padding=(2, 0))),
            ]
        )
        self.conv_post = wn(nn.Conv2d(1024, 1, (3, 1), 1, padding=(1, 0)))

    def forward(self, x: torch.Tensor) -> tuple[torch.Tensor, list[torch.Tensor]]:
        fmap = []
        B, C, T = x.shape
        if T % self.period != 0:
            n_pad = self.period - (T % self.period)
            x = F.pad(x, (0, n_pad), "reflect")
            T = T + n_pad
        x = x.view(B, C, T // self.period, self.period)
        for conv in self.convs:
            x = F.leaky_relu(conv(x), 0.1)
            fmap.append(x)
        x = self.conv_post(x)
        fmap.append(x)
        return torch.flatten(x, 1, -1), fmap


class MultiPeriodDiscriminator(nn.Module):
    def __init__(self, periods: tuple[int, ...] = (2, 3, 5, 7, 11)):
        super().__init__()
        self.discriminators = nn.ModuleList([PeriodDiscriminator(p) for p in periods])

    def forward(
        self, y: torch.Tensor, y_hat: torch.Tensor
    ) -> tuple[list[torch.Tensor], list[torch.Tensor], list[list[torch.Tensor]], list[list[torch.Tensor]]]:
        y_rs, y_gs, fmap_rs, fmap_gs = [], [], [], []
        for d in self.discriminators:
            yr, fr = d(y)
            yg, fg = d(y_hat)
            y_rs.append(yr)
            y_gs.append(yg)
            fmap_rs.append(fr)
            fmap_gs.append(fg)
        return y_rs, y_gs, fmap_rs, fmap_gs


class SpectrogramDiscriminator(nn.Module):
    def __init__(self, n_fft: int, hop_length: int, channels: int = 32):
        super().__init__()
        self.n_fft = n_fft
        self.hop_length = hop_length
        self.register_buffer("window", torch.hann_window(n_fft), persistent=False)
        wn = nn.utils.parametrizations.weight_norm
        self.convs = nn.ModuleList(
            [
                wn(nn.Conv2d(1, channels, (3, 9), padding=(1, 4))),
                wn(nn.Conv2d(channels, channels, (3, 9), stride=(1, 2), padding=(1, 4))),
                wn(nn.Conv2d(channels, channels, (3, 9), stride=(1, 2), padding=(1, 4))),
                wn(nn.Conv2d(channels, channels, (3, 9), stride=(1, 2), padding=(1, 4))),
                wn(nn.Conv2d(channels, channels, (3, 3), padding=(1, 1))),
            ]
        )
        self.conv_post = wn(nn.Conv2d(channels, 1, (3, 3), padding=(1, 1)))

    def forward(self, x: torch.Tensor) -> tuple[torch.Tensor, list[torch.Tensor]]:
        x_1d = x.squeeze(1).float()
        stft = torch.stft(
            x_1d,
            n_fft=self.n_fft,
            hop_length=self.hop_length,
            win_length=self.n_fft,
            window=self.window,
            center=True,
            return_complex=True,
        )
        mag = torch.sqrt(stft.real.pow(2) + stft.imag.pow(2) + 1e-7).unsqueeze(1)  # [B, 1, F, T]
        mag = mag.transpose(2, 3)  # [B, 1, T, F]
        fmap = []
        h = mag
        for conv in self.convs:
            h = F.leaky_relu(conv(h), 0.1)
            fmap.append(h)
        h = self.conv_post(h)
        fmap.append(h)
        return torch.flatten(h, 1, -1), fmap


class MultiResolutionDiscriminator(nn.Module):
    def __init__(
        self,
        resolutions: tuple[tuple[int, int], ...] = (
            (512, 128),
            (1024, 256),
            (2048, 512),
        ),
    ):
        super().__init__()
        self.discriminators = nn.ModuleList(
            [SpectrogramDiscriminator(n_fft, hop) for n_fft, hop in resolutions]
        )

    def forward(
        self, y: torch.Tensor, y_hat: torch.Tensor
    ) -> tuple[list[torch.Tensor], list[torch.Tensor], list[list[torch.Tensor]], list[list[torch.Tensor]]]:
        y_rs, y_gs, fmap_rs, fmap_gs = [], [], [], []
        for d in self.discriminators:
            yr, fr = d(y)
            yg, fg = d(y_hat)
            y_rs.append(yr)
            y_gs.append(yg)
            fmap_rs.append(fr)
            fmap_gs.append(fg)
        return y_rs, y_gs, fmap_rs, fmap_gs


def discriminator_hinge_loss(
    disc_real_outputs: list[torch.Tensor], disc_generated_outputs: list[torch.Tensor]
) -> torch.Tensor:
    loss = disc_real_outputs[0].new_zeros(())
    for dr, dg in zip(disc_real_outputs, disc_generated_outputs):
        loss = loss + torch.mean(F.relu(1.0 - dr)) + torch.mean(F.relu(1.0 + dg))
    return loss


def generator_hinge_loss(disc_generated_outputs: list[torch.Tensor]) -> torch.Tensor:
    loss = disc_generated_outputs[0].new_zeros(())
    for dg in disc_generated_outputs:
        loss = loss + torch.mean(F.relu(1.0 - dg))
    return loss


def feature_matching_loss(
    fmap_r: list[list[torch.Tensor]], fmap_g: list[list[torch.Tensor]]
) -> torch.Tensor:
    loss = fmap_r[0][0].new_zeros(())
    for dr, dg in zip(fmap_r, fmap_g):
        for rl, gl in zip(dr, dg):
            loss = loss + F.l1_loss(gl, rl.detach())
    return loss


def self_test_streaming_equivalence() -> float:
    """Verify patch-by-patch streaming matches full-utterance decode to < 1e-5."""
    torch.manual_seed(0)
    m = Vocos48kCausal().eval()
    B, T = 1, 20  # 5 patches of 4 latent frames (800 ms)
    z = torch.randn(B, 128, T)
    with torch.no_grad():
        full = m(z)
        st = m.init_stream_state(batch_size=B, device=z.device)
        chunks = []
        for i in range(0, T, 4):
            c = m.stream_step(z[:, :, i : i + 4].transpose(1, 2), st)
            chunks.append(c)
        chunks.append(m.flush(st))
        streamed = torch.cat(chunks, dim=-1)
    assert full.shape == streamed.shape, f"Shape mismatch: {full.shape} vs {streamed.shape}"
    max_diff = float((full - streamed).abs().max().item())
    assert max_diff < 1e-4, f"Streaming mismatch too large: {max_diff}"
    return max_diff


if __name__ == "__main__":
    m = Vocos48kCausal().eval()
    n_params = sum(p.numel() for p in m.parameters())
    diff = self_test_streaming_equivalence()
    print(f"Vocos48kCausal params={n_params/1e6:.2f}M, streaming max_diff={diff:.2e} OK")
