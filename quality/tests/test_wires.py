"""Unit tests for the wire metrics in wires.py on synthetic images. Does not need recorded dumps or fg-bench."""

import unittest
from typing import override

import numpy as np
import pytest
from fgquality import wires


def gradient(height=40, width=60):
    column = np.linspace(0.3, 0.7, width, dtype=np.float32)
    return np.tile(column, (height, 1))


def rgb(luma_image):
    return np.repeat(luma_image[..., None], 3, axis=-1)


class ThinnessTest(unittest.TestCase):
    def test_a_step_edge_is_not_thin(self):
        image = np.zeros((30, 30), np.float32)
        image[:, 15:] = 0.8
        assert int((wires.thinness(image) > wires.THIN_THRESHOLD).sum()) == 0

    def test_a_one_pixel_dark_line_is_thin_on_its_whole_length(self):
        image = gradient()
        image[10:30, 30] = 0.0
        mask = wires.thin_mask(rgb(image))
        assert mask[12:28, 30].all()
        assert int(mask[:, :25].sum()) == 0

    def test_a_bright_line_is_thin_too(self):
        image = gradient()
        image[5, 10:40] = 1.0
        assert wires.thin_mask(rgb(image))[5, 12:38].all()

    def test_a_smooth_gradient_has_no_thin_pixels(self):
        assert int(wires.thin_mask(rgb(gradient())).sum()) == 0


class DtypeTest(unittest.TestCase):
    def test_byte_images_are_judged_like_float_images(self):
        image = gradient()
        image[10:30, 30] = 0.0
        as_float = wires.thin_mask(rgb(image))
        as_bytes = wires.thin_mask((rgb(image) * 255 + 0.5).astype(np.uint8))
        assert (as_float == as_bytes).all()


class ShareTest(unittest.TestCase):
    @override
    def setUp(self) -> None:
        self.real = rgb(gradient())
        self.no_hud = np.zeros((40, 60), bool)

    def test_excess_counts_only_what_the_generator_added(self):
        generated = self.real.copy()
        generated[10:30, 30] = 0.0
        share = wires.excess_share(generated, self.real, self.real, self.no_hud)
        assert share == pytest.approx(16 / (40 * 60), abs=6 / (40 * 60))
        assert wires.excess_share(self.real, self.real, self.real, self.no_hud) == 0.0

    def test_a_line_the_real_frame_also_has_is_not_spurious(self):
        truth = self.real.copy()
        truth[10:30, 30] = 0.0
        generated = self.real.copy()
        generated[10:30, 31] = 0.0
        _, share = wires.spurious_share(generated, truth, self.no_hud)
        assert share == 0.0

    def test_a_line_far_from_the_real_one_is_spurious(self):
        truth = self.real.copy()
        truth[10:30, 30] = 0.0
        generated = self.real.copy()
        generated[10:30, 45] = 0.0
        mask, share = wires.spurious_share(generated, truth, self.no_hud)
        assert mask[12:28, 45].all()
        assert share > 0.0

    def test_hud_pixels_are_ignored(self):
        generated = self.real.copy()
        generated[10:30, 30] = 0.0
        ignore = np.zeros((40, 60), bool)
        ignore[:, 25:35] = True
        assert wires.excess_share(generated, self.real, self.real, ignore) == 0.0


class KindTest(unittest.TestCase):
    def test_kind_colours_map_back_to_kinds(self):
        image = np.zeros((2, len(wires.KINDS), 3), np.uint8)
        for index, name in enumerate(wires.KINDS):
            image[:, index] = wires.KIND_COLOURS[name]
        kinds = wires.classify_kinds(image)
        assert kinds[0].tolist() == list(range(len(wires.KINDS)))

    def test_share_by_kind_sums_to_the_total(self):
        kinds = np.zeros((10, 10), np.int8)
        kinds[:5] = 2
        mask = np.zeros((10, 10), bool)
        mask[1, :4] = True
        mask[7, :2] = True
        shares = wires.by_kind(mask, kinds, np.ones((10, 10), bool))
        assert shares["disocclusion"] == pytest.approx(0.04, abs=5e-8)
        assert shares["surface"] == pytest.approx(0.02, abs=5e-8)
        assert sum(shares.values()) == pytest.approx(0.06, abs=5e-8)

    def test_dilate_grows_by_the_radius(self):
        mask = np.zeros((9, 9), bool)
        mask[4, 4] = True
        assert int(wires.dilate(mask, 2).sum()) == 25


if __name__ == "__main__":
    unittest.main()
