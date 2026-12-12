#!/usr/bin/env python3
"""Renders docs/media/pipeline.webp: the data flow that builds one generated frame from two real frames.

    python3 scripts/make_readme_animation.py [--scene run] [--out docs/media/pipeline.webp] [--preview N]

Reads the layers of a landing-page scene (site/src/scenes/<scene>/). Needs Pillow with AVIF and WebP support.
Every picture stays inside its own cell, so nothing overlaps.
"""

import argparse
import colorsys
import json
from dataclasses import dataclass
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
WIDTH, HEIGHT = 880, 500
SUPERSAMPLE = 2
FPS = 24
WEBP_QUALITY = 80
BACKGROUND = (11, 12, 14)
INK = (236, 238, 242)
SOFT = (150, 156, 168)
DIM = (88, 94, 106)
RULE = (34, 37, 44)
CELL = (20, 22, 27)
STEP_SECONDS = 0.95
INTRO_SECONDS = 0.5
OUTRO_SECONDS = 3.0
DRAW_SECONDS = 0.55
SANS = ("/System/Library/Fonts/Helvetica.ttc", "/System/Library/Fonts/Supplemental/Arial.ttf")
MONO = ("/System/Library/Fonts/Menlo.ttc", "/System/Library/Fonts/Supplemental/Courier New.ttf")


@dataclass(frozen=True)
class Layer:
    key: str
    title: str
    hue: int
    time: float
    lines: tuple[str, ...]
    rect: tuple[int, int, int, int]
    sources: tuple[str, ...]


# Picture cells: x, y, width, height. Each cell has a label under it.
LAYERS = (
    Layer(
        "previous",
        "Real frame A",
        215,
        0.0,
        ("B10G11R11 · 1280×800", "colour before the HUD", "rendered by the game"),
        (24, 70, 104, 65),
        (),
    ),
    Layer(
        "current",
        "Real frame B",
        170,
        1.0,
        ("B10G11R11 · 1280×800", "the next real frame", "33.3 ms after A"),
        (24, 154, 104, 65),
        (),
    ),
    Layer(
        "depth",
        "Depth",
        48,
        1.0,
        ("D32_SFLOAT · reverse-Z", "scatter key: 12-bit log depth", "nearest surface wins"),
        (24, 238, 104, 65),
        (),
    ),
    Layer(
        "edges",
        "Depth edges",
        28,
        1.0,
        ("where depth jumps", "outlines of near and far", "stops smear on silhouettes"),
        (24, 322, 104, 65),
        (),
    ),
    Layer(
        "flow",
        "Motion",
        135,
        1 / 3,
        ("R16G16_SFLOAT · game velocity", "prev(x) = cur(x + v)", "scaled to time t"),
        (24, 406, 104, 65),
        (),
    ),
    Layer(
        "from_previous",
        "A moved forward",
        195,
        1 / 3,
        ("scatter: pixels of A", "move along their velocity", "to the moment t"),
        (212, 112, 148, 92),
        ("previous", "depth", "flow"),
    ),
    Layer(
        "from_current",
        "B moved back",
        265,
        1 / 3,
        ("scatter: pixels of B", "move back by what is left", "agreement means trust"),
        (212, 296, 148, 92),
        ("current", "depth", "flow"),
    ),
    Layer(
        "holes",
        "Holes",
        318,
        1 / 3,
        ("pixels no source reached", "crack: neighbour flow", "uncovered: far surface"),
        (404, 112, 148, 92),
        ("from_previous", "from_current", "edges"),
    ),
    Layer(
        "fallback",
        "Falls back",
        2,
        1 / 3,
        ("colour or depth mismatch", "use the nearest real frame", "fade at screen edges"),
        (404, 296, 148, 92),
        ("from_previous", "from_current"),
    ),
    Layer(
        "result",
        "Generated frame",
        18,
        1 / 3,
        ("HUD restored", "~3.7 ms GPU for 2 frames", "shown between A and B"),
        (596, 70, 260, 163),
        ("holes", "fallback"),
    ),
)
BY_KEY = {layer.key: layer for layer in LAYERS}
COLUMNS = (("INPUTS", 24, 104), ("WARP", 212, 148), ("FILL", 404, 148), ("OUTPUT", 596, 260))
CAPTION_LEFT, CAPTION_TOP = 596, 268


def load_font(paths: tuple[str, ...], size: int, *, bold: bool = False) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    for path in paths:
        if Path(path).exists():
            return ImageFont.truetype(path, size, index=1 if bold and path.endswith(".ttc") else 0)
    return ImageFont.load_default(size)


def accent(hue: int, lightness: float = 0.62, saturation: float = 0.62) -> tuple[int, int, int]:
    red, green, blue = colorsys.hls_to_rgb(hue / 360, lightness, saturation)
    return round(red * 255), round(green * 255), round(blue * 255)


def mix(first: tuple[int, int, int], second: tuple[int, int, int], amount: float) -> tuple[int, int, int]:
    amount = min(1.0, max(0.0, amount))
    return (
        round(first[0] + (second[0] - first[0]) * amount),
        round(first[1] + (second[1] - first[1]) * amount),
        round(first[2] + (second[2] - first[2]) * amount),
    )


def smoothstep(value: float) -> float:
    value = min(1.0, max(0.0, value))
    return value * value * (3 - 2 * value)


class Pictures:
    """Layer pictures of one landing-page scene, loaded lazily, resized and cached by (key, slot, size)."""

    def __init__(self, scene_dir: Path) -> None:
        manifest = json.loads((scene_dir / "scene.json").read_text())
        self.dir = scene_dir
        self.layers = manifest["layers"]
        self.pair = manifest["featured"]
        self.cache: dict[tuple[str, int, tuple[int, int]], Image.Image] = {}

    def get(self, key: str, size: tuple[int, int], slot: int = 1) -> Image.Image:
        cache_key = (key, slot, size)
        if cache_key not in self.cache:
            if key == "previous":
                name = f"real-{self.pair:03d}.avif"
            elif key == "current":
                name = f"real-{self.pair + 1:03d}.avif"
            elif key == "result":
                name = f"gen-{self.pair:03d}-{slot}.avif"
            else:
                name = self.layers[key if key in self.layers else f"{key}_{slot}"]
            self.cache[cache_key] = Image.open(self.dir / name).convert("RGB").resize(size, Image.Resampling.LANCZOS)
        return self.cache[cache_key]


def curve(start: tuple[float, float], end: tuple[float, float], samples: int = 40) -> list[tuple[float, float]]:
    """Samples `samples + 1` points of a cubic curve from `start` to `end` (pixels), leaving horizontally."""
    pull = max(30.0, (end[0] - start[0]) * 0.5)
    first, second = (start[0] + pull, start[1]), (end[0] - pull, end[1])
    points = []
    for step in range(samples + 1):
        t = step / samples
        remaining = 1 - t
        points.append(
            (
                remaining**3 * start[0]
                + 3 * remaining * remaining * t * first[0]
                + 3 * remaining * t * t * second[0]
                + t**3 * end[0],
                remaining**3 * start[1]
                + 3 * remaining * remaining * t * first[1]
                + 3 * remaining * t * t * second[1]
                + t**3 * end[1],
            )
        )
    return points


class Renderer:
    """Draws the frames of the pipeline animation: layer cards, connecting lines and captions."""

    def __init__(self, pictures: Pictures) -> None:
        self.pictures = pictures
        self.sans = {size: load_font(SANS, size) for size in (11, 12)}
        self.bold = {size: load_font(SANS, size, bold=True) for size in (11, 12, 24)}
        self.mono = {size: load_font(MONO, size) for size in (10, 11, 12)}
        self.edges = self.collect_edges()
        self.base = self.draw_base()

    def collect_edges(self) -> list[tuple[str, str, list[tuple[float, float]]]]:
        edges = []
        for layer in LAYERS:
            x, y, _, h = layer.rect
            for source_key in layer.sources:
                source_x, source_y, source_width, source_height = BY_KEY[source_key].rect
                edges.append(
                    (
                        source_key,
                        layer.key,
                        curve((source_x + source_width, source_y + source_height / 2), (x, y + h / 2)),
                    )
                )
        return edges

    def draw_base(self) -> Image.Image:
        canvas = Image.new("RGB", (WIDTH, HEIGHT), BACKGROUND)
        draw = ImageDraw.Draw(canvas)
        draw.text((24, 20), "DECKITO  ·  ONE GENERATED FRAME FROM TWO REAL FRAMES", font=self.bold[12], fill=DIM)
        for name, x, width in COLUMNS:
            draw.text((x, 44), name, font=self.bold[11], fill=DIM)
            draw.line((x, 60, x + width, 60), fill=RULE, width=1)
        for layer in LAYERS:
            x, y, w, h = layer.rect
            draw.rounded_rectangle((x, y, x + w, y + h), 8, fill=CELL, outline=RULE, width=1)
        return canvas

    def lines_layer(self, shown: dict[str, float], active: str | None, progress: float) -> Image.Image:
        """Transparent supersampled layer with the lines between layers.

        `shown` is per-layer visibility 0 to 1 and `progress` the draw-on of the `active` line.
        """
        layer = Image.new("RGBA", (WIDTH * SUPERSAMPLE, HEIGHT * SUPERSAMPLE), (0, 0, 0, 0))
        draw = ImageDraw.Draw(layer)
        scale = SUPERSAMPLE
        for source, target, points in self.edges:
            if shown.get(source, 0) <= 0:
                continue
            is_active = target == active
            colour = accent(BY_KEY[target].hue)
            scaled = [(x * scale, y * scale) for x, y in points]
            draw.line(scaled, fill=(*RULE, 255), width=2 * scale)
            reach = progress if is_active else (1.0 if shown.get(target, 0) > 0 else 0.0)
            if reach <= 0:
                continue
            count = max(2, int(len(scaled) * min(1.0, reach)))
            draw.line(scaled[:count], fill=(*colour, 255 if is_active else 150), width=(3 if is_active else 2) * scale)
            if is_active and reach < 1:
                center_x, center_y = scaled[count - 1]
                radius = 5 * scale
                draw.ellipse(
                    (center_x - radius, center_y - radius, center_x + radius, center_y + radius), fill=(*colour, 255)
                )
        return layer.resize((WIDTH, HEIGHT), Image.Resampling.LANCZOS)

    def cards(self, canvas: Image.Image, shown: dict[str, float], active: str | None, result: tuple[str, int]) -> None:
        """Draws the layer cards on `canvas`.

        The `active` layer is emphasised and `result` picks the generated picture (key, slot).
        """
        draw = ImageDraw.Draw(canvas)
        for layer in LAYERS:
            x, y, w, h = layer.rect
            amount = smoothstep(shown.get(layer.key, 0.0))
            is_active = layer.key == active
            label = mix(BACKGROUND, INK if is_active else SOFT, amount)
            draw.text((x, y + h + 3), layer.title, font=self.bold[11] if is_active else self.sans[11], fill=label)
            if amount <= 0:
                continue
            key, slot = result if layer.key == "result" else (layer.key, 1)
            grow = 0.94 + 0.06 * amount
            inner_w, inner_h = round(w * grow), round(h * grow)
            picture = self.pictures.get(key, (w, h), slot).resize((inner_w, inner_h), Image.Resampling.BILINEAR)
            left, top = x + (w - inner_w) // 2, y + (h - inner_h) // 2
            mask = Image.new("L", (inner_w, inner_h), 0)
            ImageDraw.Draw(mask).rounded_rectangle((0, 0, inner_w - 1, inner_h - 1), 7, fill=round(255 * amount))
            canvas.paste(picture, (left, top), mask)
            outline = mix(RULE, accent(layer.hue), amount * (1.0 if is_active else 0.5))
            draw.rounded_rectangle(
                (left, top, left + inner_w - 1, top + inner_h - 1), 7, outline=outline, width=3 if is_active else 1
            )

    def caption(self, canvas: Image.Image, layer: Layer, since: float) -> None:
        """Draws the numbered caption of `layer` on `canvas`, fading in over the first 0.25 s of `since` (seconds)."""
        draw = ImageDraw.Draw(canvas)
        fade = smoothstep(since / 0.25)
        colour = accent(layer.hue)
        number = LAYERS.index(layer) + 1
        left, top = CAPTION_LEFT, CAPTION_TOP
        draw.text(
            (left, top), f"{number:02d} / {len(LAYERS):02d}", font=self.mono[12], fill=mix(BACKGROUND, colour, fade)
        )
        draw.text((left, top + 18 + 5 * (1 - fade)), layer.title, font=self.bold[24], fill=mix(BACKGROUND, INK, fade))
        for index, row in enumerate(layer.lines):
            draw.text(
                (left, top + 56 + index * 18 + 5 * (1 - fade)),
                row,
                font=self.mono[12],
                fill=mix(BACKGROUND, INK if index == 0 else SOFT, fade),
            )
        self.time_bar(draw, layer, colour)

    def time_bar(self, draw: ImageDraw.ImageDraw, layer: Layer, colour: tuple[int, int, int]) -> None:
        left, right, y = 596, 856, 456
        draw.line((left, y, right, y), fill=(48, 52, 60), width=2)
        for tick in (0, 1 / 3, 2 / 3, 1):
            x = left + (right - left) * tick
            draw.line((x, y - 4, x, y + 4), fill=(70, 75, 86), width=2)
        marker = left + (right - left) * layer.time
        draw.ellipse((marker - 6, y - 6, marker + 6, y + 6), fill=colour, outline=BACKGROUND, width=2)
        draw.text((left, y + 10), "A  0 ms", font=self.mono[10], fill=DIM)
        draw.text((right, y + 10), "B  33.3 ms", font=self.mono[10], fill=DIM, anchor="ra")
        label = f"t = {layer.time:.2f} · {layer.time * 1000 / 30:.1f} ms"
        draw.text((min(max(marker - 56, left), right - 120), y - 24), label, font=self.mono[11], fill=INK)

    def step_frame(self, step: int, since: float) -> Image.Image:
        shown = {layer.key: 1.0 for layer in LAYERS[:step]}
        current = LAYERS[step]
        shown[current.key] = since / 0.35
        canvas = self.base.copy().convert("RGBA")
        canvas.alpha_composite(self.lines_layer(shown, current.key, (since - 0.1) / DRAW_SECONDS))
        picture = canvas.convert("RGB")
        self.cards(picture, shown, current.key, ("result", 1))
        self.caption(picture, current, since)
        return picture

    def outro_frame(self, since: float) -> Image.Image:
        """Final frame sequence entry: the previous real frame, two generated frames and the current real frame.

        Laid out on a timeline; `since` is seconds into the outro.
        """
        shown = {layer.key: 1.0 for layer in LAYERS}
        sequence = (
            ("previous", 1, "A", "0 ms"),
            ("result", 1, "1/3", "11.1 ms"),
            ("result", 2, "2/3", "22.2 ms"),
            ("current", 1, "B", "33.3 ms"),
        )
        index = int(since / 0.5) % 4
        key, slot, label, stamp = sequence[index]
        canvas = self.base.copy().convert("RGBA")
        canvas.alpha_composite(self.lines_layer(shown, None, 1.0))
        picture = canvas.convert("RGB")
        self.cards(picture, shown, "result", (key, slot))
        draw = ImageDraw.Draw(picture)
        left, top = CAPTION_LEFT, CAPTION_TOP
        draw.text((left, top), "RESULT", font=self.mono[12], fill=accent(18))
        draw.text((left, top + 18), "30 to 90 fps", font=self.bold[24], fill=INK)
        rows = (
            ("shown", f"{label} · {stamp}"),
            ("generation", "~3.7 ms GPU / 2 frames"),
            ("interval", "p50 11.1 ms · p95 12-14 ms"),
        )
        for number, (name, value) in enumerate(rows):
            draw.text((left, top + 56 + number * 30), name.upper(), font=self.mono[10], fill=DIM)
            draw.text((left, top + 56 + number * 30 + 12), value, font=self.mono[12], fill=INK)
        x = left
        for number, step_label in enumerate(("A", "1/3", "2/3", "B")):
            is_active = number == index
            draw.rounded_rectangle((x, 448, x + 44, 472), 12, fill=accent(18) if is_active else (26, 28, 34))
            draw.text(
                (x + 22, 460), step_label, font=self.mono[12], fill=(12, 12, 14) if is_active else DIM, anchor="mm"
            )
            x += 50
        return picture


def frames_for(renderer: Renderer) -> list[Image.Image]:
    frames = [renderer.base.copy() for _ in range(round(INTRO_SECONDS * FPS))]
    per_step = round(STEP_SECONDS * FPS)
    for step in range(len(LAYERS)):
        frames.extend(renderer.step_frame(step, frame / FPS) for frame in range(per_step))
    frames.extend(renderer.outro_frame(frame / FPS) for frame in range(round(OUTRO_SECONDS * FPS)))
    return frames


def render(scene: str, out: Path, preview: int | None) -> None:
    """Renders the animation for `scene` to `out`; with `preview` set, writes only that frame as a PNG next to it."""
    frames = frames_for(Renderer(Pictures(ROOT / "site" / "src" / "scenes" / scene)))
    out.parent.mkdir(parents=True, exist_ok=True)
    if preview is not None:
        frames[min(preview, len(frames) - 1)].save(out.with_suffix(".preview.png"))
        return
    frames[0].save(
        out,
        save_all=True,
        append_images=frames[1:],
        duration=round(1000 / FPS),
        loop=0,
        quality=WEBP_QUALITY,
        method=4,
    )
    print(f"{out} {out.stat().st_size / 1024:.0f} KB, {len(frames)} frames, {len(frames) / FPS:.1f} s")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scene", default="run")
    parser.add_argument("--out", type=Path, default=ROOT / "docs" / "media" / "pipeline.webp")
    parser.add_argument("--preview", type=int, help="write one frame as a PNG next to --out and stop")
    arguments = parser.parse_args()
    render(arguments.scene, arguments.out, arguments.preview)


if __name__ == "__main__":
    main()
