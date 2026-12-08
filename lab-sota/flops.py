import sys
import torch
from torch.utils.flop_counter import FlopCounterMode
import compare

name = sys.argv[1]
run = compare.LOADERS[name]()
height, width = 800, 1280
first = torch.rand(1, 3, height + (-height) % 64, width)
second = torch.rand_like(first)
with torch.no_grad(), FlopCounterMode(display=False) as counter:
    run(first, second)
print(name, round(counter.get_total_flops() / 2e9, 1), "GMAC at 1280x800 (padded 832)")
