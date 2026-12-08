"""Full-frame comparison at 1280x800: average, classical pipeline, and the trained network.

    uv run python -m student.evaluate base
"""

import sys

import numpy as np
import torch

from student.data import DECK, HOLDOUT_CLIPS, TRAIN_CLIPS
from student.model import FlowStudent
from student.train import MODELS

from fgref.clips import triplets  # noqa: E402
from fgref.flow import estimate_flow_dis  # noqa: E402
from fgref.hud import preserve_static, static_mask  # noqa: E402
from fgref.metrics import psnr  # noqa: E402
from fgref.pipeline import generate_frame  # noqa: E402

VALIDATION_START = 1300


def load(name: str, device: torch.device) -> FlowStudent:
    stored = torch.load(MODELS / f"{name}.pt", map_location=device, weights_only=True)
    model = FlowStudent(stored["channels"], stored["blocks"], stored["downscale"]).to(device)
    model.load_state_dict(stored["state"])
    return model.eval()


def run_student(model: FlowStudent, previous: np.ndarray, current: np.ndarray, device: torch.device) -> np.ndarray:
    def tensor(array: np.ndarray) -> torch.Tensor:
        return torch.from_numpy(array.transpose(2, 0, 1).copy()).unsqueeze(0).float().to(device)

    forward = estimate_flow_dis(previous, current)
    backward = estimate_flow_dis(current, previous)
    with torch.no_grad():
        output = model(tensor(previous), tensor(current), tensor(forward), tensor(backward))
    image = output[0].clamp(0, 1).permute(1, 2, 0).cpu().numpy()
    return preserve_static(image, current, static_mask(previous, current))


def main() -> None:
    name = sys.argv[1]
    device = torch.device("mps" if torch.backends.mps.is_available() else "cpu")
    model = load(name, device)
    print(f"{name}: {model.macs(800, 1280) / 1e9:.2f} GMAC\n")
    print("| clip | n | average | classical | student | student minus classical |")
    print("|---|---|---|---|---|---|")
    totals = {"held-out": [], "validation": []}
    for clip in (*HOLDOUT_CLIPS, *TRAIN_CLIPS):
        kind = "held-out" if clip in HOLDOUT_CLIPS else "validation"
        first = 30 if clip in HOLDOUT_CLIPS else VALIDATION_START
        rows = []
        for previous, middle, current in triplets(DECK / f"{clip}.mp4", width=1280, gap=2, samples=5,
                                                  first_frame=first, scene_cut=0.5):
            rows.append((psnr(0.5 * (previous + current), middle),
                         psnr(generate_frame(previous, current, dense=True), middle),
                         psnr(run_student(model, previous, current, device), middle)))
        if not rows:
            continue
        table = np.array(rows)
        totals[kind].append(table.mean(axis=0))
        print(f"| {clip} ({kind}) | {len(rows)} | {table[:, 0].mean():.2f} | {table[:, 1].mean():.2f} | "
              f"{table[:, 2].mean():.2f} | {table[:, 2].mean() - table[:, 1].mean():+.2f} |")
    for kind, values in totals.items():
        mean = np.mean(values, axis=0)
        print(f"| **{kind} mean** | | {mean[0]:.2f} | {mean[1]:.2f} | {mean[2]:.2f} | {mean[2] - mean[1]:+.2f} |")


if __name__ == "__main__":
    main()
