import torch
from fgquality.blend_data import FEATURE_CHANNELS
from fgtrain.losses import LossWeights, blend_loss, laplacian_pyramid, subject_loss, worst_pixels_loss

SIZE = 64


def make_subjects() -> torch.Tensor:
    subjects = torch.zeros(1, 1, SIZE, SIZE)
    subjects[..., 8:16, 8:16] = 1.0
    return subjects


def make_features(*, with_holes: bool) -> torch.Tensor:
    features = torch.zeros(1, FEATURE_CHANNELS, SIZE // 8, SIZE // 8)
    if with_holes:
        features[:, 13, 2:4, 2:4] = 1.0
    return features


def test_loss_is_zero_for_a_perfect_frame() -> None:
    truth = torch.rand(1, 3, SIZE, SIZE)
    assert blend_loss(truth, truth, make_features(with_holes=True), make_subjects()).item() == 0.0


def test_loss_grows_with_the_error() -> None:
    truth = torch.rand(1, 3, SIZE, SIZE)
    features = make_features(with_holes=True)
    small = blend_loss(truth + 0.01, truth, features, make_subjects())
    large = blend_loss(truth + 0.1, truth, features, make_subjects())
    assert large > small > 0


def test_worst_pixels_loss_looks_at_the_largest_errors_only() -> None:
    error = torch.zeros(1, 3, 10, 10)
    error[0, 0, 0, 0] = 1.0
    assert worst_pixels_loss(error).item() > error.mean().item() * 5


def test_hole_term_ignores_a_frame_without_holes() -> None:
    truth = torch.zeros(1, 3, SIZE, SIZE)
    only_holes = LossWeights(frame=0.0, worst=0.0, holes=1.0, pyramid=0.0, subjects=0.0)
    assert blend_loss(truth + 1.0, truth, make_features(with_holes=False), make_subjects(), only_holes).item() == 0.0


def test_pyramid_has_one_level_more_than_the_depth() -> None:
    levels = laplacian_pyramid(torch.rand(1, 3, SIZE, SIZE))
    assert [level.shape[-1] for level in levels] == [64, 32, 16, 8]


def test_subject_loss_counts_only_marked_pixels() -> None:
    error = torch.zeros(1, 3, SIZE, SIZE)
    error[..., 8:16, 8:16] = 0.5
    error[..., 40:48, 40:48] = 1.0
    assert abs(subject_loss(error, make_subjects()).item() - 0.5) < 1e-6
