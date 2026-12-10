"""Side-by-side crops: python3 crops.py FRAME x0 y0 w h out.png name1,name2,... [--gen-dir work/gen]"""

import sys

import fgmetric as fm
import numpy as np
from PIL import Image, ImageDraw


def montage(p, box, names, gen_dir, out, cols=4, scale=1):
    x0, y0, w, h = box
    t = fm.triple(p)
    tiles = [
        ("REAL P (truth)", (t["truth"] * 255).astype(np.uint8)),
        ("real P-1", (np.clip(t["prev"], 0, 1) * 255).astype(np.uint8)),
        ("real P+1", (np.clip(t["cur"], 0, 1) * 255).astype(np.uint8)),
    ]
    for n in names:
        tiles.append((n, np.array(Image.open(f"{gen_dir}/{n}/gen_{p:06d}.png"))))
    ims = []
    for label, arr in tiles:
        im = Image.fromarray(arr[y0 : y0 + h, x0 : x0 + w]).resize((w * scale, h * scale), Image.NEAREST)
        ImageDraw.Draw(im).rectangle([0, 0, 8 * len(label) + 6, 14], fill=(0, 0, 0))
        ImageDraw.Draw(im).text((3, 2), label, fill=(255, 255, 0))
        ims.append(im)
    rows = (len(ims) + cols - 1) // cols
    sheet = Image.new("RGB", (cols * w * scale, rows * h * scale))
    for i, im in enumerate(ims):
        sheet.paste(im, ((i % cols) * w * scale, (i // cols) * h * scale))
    sheet.save(out)


if __name__ == "__main__":
    p, x0, y0, w, h = map(int, sys.argv[1:6])
    gen_dir = sys.argv[sys.argv.index("--gen-dir") + 1] if "--gen-dir" in sys.argv else "work/gen"
    montage(p, (x0, y0, w, h), sys.argv[7].split(","), gen_dir, sys.argv[6], cols=4)
