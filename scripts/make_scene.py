#!/usr/bin/env python3
"""Builds one landing-page scene from a folder of recorded dumps (never published).

    python3 scripts/make_scene.py --dumps data/diag/163060 --first 210030 --count 31 \
        --name run --title "On foot" --caption "..."

Writes site/src/scenes/<name>/: real frames, the two generated frames of every pair (t = 1/3 and
2/3), the debug layers of one pair, timeline thumbnails, and scene.json. `--thumbs-only --name N` adds
thumbnails to a scene that already exists. Needs `cargo build --release -p fg-bench`,
`avifenc`, numpy and Pillow.
"""

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np
from numpy.typing import NDArray
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
WIDTH, HEIGHT = 1280, 800
FRAME_SIZE = (960, 600)
LAYER_SIZE = (960, 600)
THUMB_SIZE = (192, 120)
TIMES = ("0.3333", "0.6667")
LAYER_MODES = {"flow": 1, "holes": 2, "fallback": 3, "from_previous": 4, "from_current": 5}


def read_bgra(path: Path) -> NDArray[np.uint8]:
    data = np.fromfile(path, np.uint8).reshape(HEIGHT, WIDTH, 4)
    return data[..., [2, 1, 0]]


def read_rgba(path: Path) -> NDArray[np.uint8]:
    data = np.fromfile(path, np.uint8).reshape(HEIGHT, WIDTH, 4)
    return data[..., :3]


def save_avif(rgb: NDArray[np.uint8], path: Path, size: tuple[int, int], quality: tuple[int, int]) -> None:
    """Resizes `rgb` to `size` and encodes it as AVIF at `path` with avifenc.

    `quality` is the min and max quantizer. Raises CalledProcessError if avifenc fails.
    """
    image = Image.fromarray(np.ascontiguousarray(rgb)).resize(size, Image.Resampling.LANCZOS)
    with tempfile.NamedTemporaryFile(suffix=".png") as source:
        image.save(source.name)
        subprocess.run(
            [
                "avifenc",
                "--min",
                str(quality[0]),
                "--max",
                str(quality[1]),
                "-s",
                "4",
                "-j",
                "all",
                source.name,
                str(path),
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )


def avif_to_image(path: Path, work: Path) -> Image.Image:
    decoded = work / "decoded.png"
    subprocess.run(
        ["avifdec", str(path), str(decoded)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
    )
    return Image.open(decoded).convert("RGB")


def add_thumbnails(folder: Path) -> None:
    """Writes a small picture for every frame of the scene, for the timeline."""
    manifest_path = folder / "scene.json"
    manifest = json.loads(manifest_path.read_text())
    with tempfile.TemporaryDirectory() as work_name:
        work = Path(work_name)

        def thumbnail(name: str) -> str:
            target = "thumb-" + name
            save_avif(np.asarray(avif_to_image(folder / name, work)), folder / target, THUMB_SIZE, (34, 44))
            return target

        manifest["thumbs"] = {
            "real": [thumbnail(name) for name in manifest["real"]],
            "generated": [[thumbnail(name) for name in names] for names in manifest["generated"]],
        }
    manifest_path.write_text(json.dumps(manifest, indent=1) + "\n")


def dump(dumps: Path, number: int, kind: str) -> Path:
    return dumps / f"dump-{number:06d}-{kind}.raw"


def run_bench(dumps: Path, previous: int, current: int, output: Path, extra: list[str]) -> None:
    """Runs fg-bench on a recorded pair of real frames, writing the generated frames to `output`.

    `extra` is appended to its arguments. Raises CalledProcessError on failure.
    """
    command = [
        str(ROOT / "target/release/fg-bench"),
        "--previous",
        str(dump(dumps, previous, "copy_hudless")),
        "--current",
        str(dump(dumps, current, "copy_hudless")),
        "--velocity",
        str(dump(dumps, current, "copy_velocity")),
        "--presented",
        str(dump(dumps, current, "swapchain")),
        "--depth-previous",
        str(dump(dumps, previous, "copy_depth")),
        "--depth-current",
        str(dump(dumps, current, "copy_depth")),
        "--output",
        str(output),
        "--iterations",
        "1",
        *extra,
    ]
    subprocess.run(command, check=True, stdout=subprocess.DEVNULL)


def to_grey(values: NDArray[np.float64]) -> NDArray[np.uint8]:
    return np.repeat((values * 255).astype(np.uint8)[..., None], 3, axis=2)


def depth_layers(dumps: Path, number: int) -> dict[str, NDArray[np.uint8]]:
    depth = np.fromfile(dump(dumps, number, "copy_depth"), np.float32).reshape(HEIGHT, WIDTH)
    nearness = np.log1p(depth * 1000.0)
    low, high = np.percentile(nearness, [2, 98])
    relief = np.clip((nearness - low) / max(high - low, 1e-6), 0.0, 1.0)
    gradient_y, gradient_x = np.gradient(relief)
    edges = np.clip(np.hypot(gradient_x, gradient_y) * 24.0, 0.0, 1.0)
    return {"depth": to_grey(relief), "edges": to_grey(edges)}


def main() -> None:
    """CLI: builds a landing-page scene (AVIF frames, layers and scene.json) from recorded dumps into --out.

    Alternatively writes only its timeline thumbnails.
    """
    parser = argparse.ArgumentParser()
    parser.add_argument("--dumps", type=Path)
    parser.add_argument("--first", type=int)
    parser.add_argument("--thumbs-only", action="store_true", help="only add timeline thumbnails to an existing scene")
    parser.add_argument("--count", type=int, default=31)
    parser.add_argument("--name", required=True)
    parser.add_argument("--title")
    parser.add_argument("--short", help="short title for narrow screens, defaults to --title")
    parser.add_argument("--caption", default="")
    parser.add_argument("--order", type=int, default=100, help="position in the scene list")
    parser.add_argument("--featured", type=int, help="pair index whose layers are written (default: the middle one)")
    parser.add_argument("--out", type=Path, default=ROOT / "site/src/scenes")
    arguments = parser.parse_args()

    if arguments.thumbs_only:
        add_thumbnails(arguments.out / arguments.name)
        return
    if arguments.dumps is None or arguments.first is None or arguments.title is None:
        parser.error("--dumps, --first and --title are required")

    numbers = list(range(arguments.first, arguments.first + arguments.count))
    pairs = len(numbers) - 1
    featured = arguments.featured if arguments.featured is not None else pairs // 2
    folder = arguments.out / arguments.name
    folder.mkdir(parents=True, exist_ok=True)

    manifest = {
        "id": arguments.name,
        "title": arguments.title,
        "short": arguments.short or arguments.title,
        "order": arguments.order,
        "caption": arguments.caption,
        "fps": 30,
        "times": [1 / 3, 2 / 3],
        "real": [],
        "generated": [],
        "layers": {},
        "featured": featured,
    }
    with tempfile.TemporaryDirectory() as work_name:
        work = Path(work_name)
        for index, number in enumerate(numbers):
            name = f"real-{index:03d}.avif"
            save_avif(read_bgra(dump(arguments.dumps, number, "swapchain")), folder / name, FRAME_SIZE, (30, 40))
            manifest["real"].append(name)
        for index in range(pairs):
            previous, current = numbers[index], numbers[index + 1]
            run_bench(arguments.dumps, previous, current, work / "pair.raw", ["--ts", ",".join(TIMES)])
            names = []
            for slot, _ in enumerate(TIMES):
                raw = work / "pair.raw" if slot == 0 else work / f"pair.raw.{slot}"
                name = f"gen-{index:03d}-{slot + 1}.avif"
                save_avif(read_rgba(raw), folder / name, FRAME_SIZE, (30, 40))
                names.append(name)
            manifest["generated"].append(names)
            print(f"pair {index + 1}/{pairs}", file=sys.stderr)

        previous, current = numbers[featured], numbers[featured + 1]
        layers = {}
        for key, rgb in depth_layers(arguments.dumps, current).items():
            name = f"layer-{key}.avif"
            save_avif(rgb, folder / name, LAYER_SIZE, (28, 38))
            layers[key] = name
        for key, mode in LAYER_MODES.items():
            run_bench(
                arguments.dumps, previous, current, work / "layer.raw", ["--ts", ",".join(TIMES), "--layer", str(mode)]
            )
            for slot, _ in enumerate(TIMES):
                raw = work / "layer.raw" if slot == 0 else work / f"layer.raw.{slot}"
                name = f"layer-{key}-{slot + 1}.avif"
                save_avif(read_rgba(raw), folder / name, LAYER_SIZE, (28, 38))
                layers[f"{key}_{slot + 1}"] = name
        manifest["layers"] = layers

    (folder / "scene.json").write_text(json.dumps(manifest, indent=1) + "\n")
    add_thumbnails(folder)
    total = sum(path.stat().st_size for path in folder.iterdir())
    print(f"{arguments.name}: {total / 1e6:.1f} MB in {len(list(folder.iterdir()))} files")


if __name__ == "__main__":
    main()
