"""Side-by-side crops: uv run python -m fgquality.crops FRAME x0 y0 w h out.png name1,name2,... [--gen-dir work/gen]."""

import os
import sys
from dataclasses import dataclass
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

from fgquality.dumps import DEFAULT_DATA, DumpDirectory
from fgquality.metrics import triplet_at


@dataclass(frozen=True, slots=True, kw_only=True)
class CropRequest:
    """Which frame, which pixel box (x, y, w, h) and which generators' saved PNGs to put on the sheet."""

    frame_index: int
    box: tuple[int, int, int, int]
    names: list[str]
    gen_dir: str
    output_path: str


def montage(dumps: DumpDirectory, request: CropRequest, columns: int = 4, scale: int = 1) -> None:
    """Saves a contact sheet of the truth, the two real frames and each generator's frame for the requested frame.

    Panels are cropped to the request's box and magnified by `scale`.
    """
    x0, y0, w, h = request.box
    triplet = triplet_at(dumps, request.frame_index)
    tiles = [
        ("REAL P (truth)", (triplet.truth * 255).astype(np.uint8)),
        ("real P-1", (np.clip(triplet.previous, 0, 1) * 255).astype(np.uint8)),
        ("real P+1", (np.clip(triplet.current, 0, 1) * 255).astype(np.uint8)),
    ]
    tiles.extend(
        (name, np.array(Image.open(f"{request.gen_dir}/{name}/gen_{request.frame_index:06d}.png")))
        for name in request.names
    )
    images = []
    for label, pixels in tiles:
        tile = Image.fromarray(pixels[y0 : y0 + h, x0 : x0 + w]).resize(
            (w * scale, h * scale), Image.Resampling.NEAREST
        )
        ImageDraw.Draw(tile).rectangle([0, 0, 8 * len(label) + 6, 14], fill=(0, 0, 0))
        ImageDraw.Draw(tile).text((3, 2), label, fill=(255, 255, 0))
        images.append(tile)
    rows = (len(images) + columns - 1) // columns
    sheet = Image.new("RGB", (columns * w * scale, rows * h * scale))
    for i, tile in enumerate(images):
        sheet.paste(tile, ((i % columns) * w * scale, (i // columns) * h * scale))
    sheet.save(request.output_path)


def main() -> None:
    """CLI: writes a contact sheet; the dumps come from FG_DATA."""
    frame_index, x0, y0, w, h = map(int, sys.argv[1:6])
    gen_dir = sys.argv[sys.argv.index("--gen-dir") + 1] if "--gen-dir" in sys.argv else "work/gen"
    dumps = DumpDirectory(Path(os.environ.get("FG_DATA") or DEFAULT_DATA))
    request = CropRequest(
        frame_index=frame_index,
        box=(x0, y0, w, h),
        names=sys.argv[7].split(","),
        gen_dir=gen_dir,
        output_path=sys.argv[6],
    )
    montage(dumps, request, columns=4)


if __name__ == "__main__":
    main()
