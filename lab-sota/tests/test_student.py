import torch

from student.model import FlowStudent, warp

BUDGET_MACS = 1_000_000_000


def make_inputs(height: int = 64, width: int = 96):
    generator = torch.Generator().manual_seed(0)
    frame = torch.rand(1, 3, height, width, generator=generator)
    zero_flow = torch.zeros(1, 2, height, width)
    return frame, frame.clone(), zero_flow, zero_flow.clone()


def test_output_shape_matches_input():
    assert FlowStudent()(*make_inputs()).shape == (1, 3, 64, 96)


def test_zero_flow_and_identical_frames_are_reproduced():
    previous, current, forward, backward = make_inputs()
    assert torch.allclose(FlowStudent()(previous, current, forward, backward), previous, atol=1e-5)


def test_warp_by_integer_shift_moves_pixels():
    image = torch.arange(25, dtype=torch.float32).view(1, 1, 5, 5)
    flow = torch.zeros(1, 2, 5, 5)
    flow[:, 0] = 1.0
    shifted = warp(image, flow)
    assert torch.equal(shifted[0, 0, :, :4], image[0, 0, :, 1:])


def test_gradient_reaches_the_motion_correction():
    model = FlowStudent()
    previous, current, forward, backward = make_inputs()
    forward = forward + 2.0
    loss = (model(previous, current, forward, backward) - current).abs().mean()
    loss.backward()
    assert model.head.bias.grad.abs().sum() > 0


def test_default_network_fits_the_budget_at_deck_resolution():
    assert FlowStudent().macs(800, 1280) <= BUDGET_MACS
