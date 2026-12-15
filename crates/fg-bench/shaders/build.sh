#!/bin/sh
# Recompiles the committed SPIR-V from the GLSL sources. Needs glslangValidator.
set -e
cd "$(dirname "$0")"
glslangValidator -V --target-env vulkan1.1 conv3x3.comp -o conv3x3.spv
glslangValidator -V --target-env vulkan1.1 -DHALF conv3x3.comp -o conv3x3_half.spv
