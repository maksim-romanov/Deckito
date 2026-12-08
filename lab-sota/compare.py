"""Run one pretrained interpolation model on the clip triplets and dump per-triplet PSNR and time.

    uv run python compare.py rife426 > ../data/results/rife426.json
"""

import json
import sys
import time
from pathlib import Path

import numpy as np
import torch

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "reference" / "src"))
from fgref.clips import triplets  # noqa: E402
from fgref.metrics import psnr  # noqa: E402

CLIPS = ("part2", "forest_fog", "horse_rain")
MODELS = ROOT / "data" / "models"
REPOS = ROOT / "data" / "repos"
DIVISOR = 64
DIVISORS = {"rife425l": 128}


def to_tensor(image: np.ndarray) -> torch.Tensor:
    return torch.from_numpy(image.transpose(2, 0, 1).copy()).unsqueeze(0).float()


def pad_to(tensor: torch.Tensor, divisor: int) -> tuple[torch.Tensor, tuple[int, int]]:
    height, width = tensor.shape[2:]
    pad_height = (-height) % divisor
    pad_width = (-width) % divisor
    return torch.nn.functional.pad(tensor, (0, pad_width, 0, pad_height), mode="replicate"), (height, width)


def load_rife(name: str):
    sys.path.insert(0, str(REPOS / "Practical-RIFE"))
    sys.path.insert(0, str(MODELS / "rife" / name))
    from train_log.RIFE_HDv3 import Model
    model = Model()
    model.load_model(str(MODELS / "rife" / name / "train_log"), -1)
    model.eval()
    return lambda first, second: model.inference(first, second, 0.5)


def load_ifrnet(size: str):
    sys.path.insert(0, str(REPOS / "IFRNet"))
    module, checkpoint = {"": ("IFRNet", "IFRNet/IFRNet_Vimeo90K.pth"),
                          "s": ("IFRNet_S", "IFRNet_small/IFRNet_S_Vimeo90K.pth"),
                          "l": ("IFRNet_L", "IFRNet_large/IFRNet_L_Vimeo90K.pth")}[size]
    Model = __import__(f"models.{module}", fromlist=["Model"]).Model
    model = Model().eval()
    model.load_state_dict(torch.load(MODELS / "ifrnet" / "x" / "checkpoints" / checkpoint, weights_only=True))
    embedding = torch.tensor(0.5).view(1, 1, 1, 1).float()
    return lambda first, second: model.inference(first, second, embedding)


def load_ema(name: str):
    import os
    repo = REPOS / "EMA-VFI"
    os.chdir(repo)
    sys.path.insert(0, str(repo))
    ckpt = repo / "ckpt"
    if not ckpt.exists():
        ckpt.symlink_to(MODELS / "ema-vfi")
    import config as cfg
    from Trainer import Model
    small = name == "ours_small"
    cfg.MODEL_CONFIG["LOGNAME"] = name
    cfg.MODEL_CONFIG["MODEL_ARCH"] = cfg.init_model_config(F=16 if small else 32,
                                                           depth=[2, 2, 2, 2, 2] if small else [2, 2, 2, 4, 4])
    model = Model(-1)
    model.load_model()
    model.eval()
    model.device()
    return lambda first, second: model.inference(first, second, TTA=False, fast_TTA=False)


LOADERS = {"rife425l": lambda: load_rife("rife-4.25-lite"), "rife426": lambda: load_rife("rife-4.26"),
           "ifrnet_s": lambda: load_ifrnet("s"), "ifrnet": lambda: load_ifrnet(""),
           "ifrnet_l": lambda: load_ifrnet("l"), "ema_small": lambda: load_ema("ours_small"),
           "ema": lambda: load_ema("ours")}


def main() -> None:
    name = sys.argv[1]
    run = LOADERS[name]()
    results = {}
    with torch.no_grad():
        for clip in CLIPS:
            scores, seconds = [], []
            for previous, middle, current in triplets(ROOT / "data" / "raw" / f"{clip}.mp4", width=480, gap=2, samples=4):
                first, (height, width) = pad_to(to_tensor(previous), DIVISORS.get(name, DIVISOR))
                second, _ = pad_to(to_tensor(current), DIVISORS.get(name, DIVISOR))
                start = time.time()
                prediction = run(first, second)
                seconds.append(time.time() - start)
                image = prediction[0, :, :height, :width].clamp(0, 1).permute(1, 2, 0).numpy()
                scores.append(psnr(image, middle) - psnr(0.5 * (previous + current), middle))
            results[clip] = {"gain": float(np.mean(scores)), "seconds": float(np.mean(seconds)), "n": len(scores)}
    print(json.dumps(results))


if __name__ == "__main__":
    main()
