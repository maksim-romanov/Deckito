#!/bin/sh
# Recompiles the committed SPIR-V from the GLSL sources. Needs glslangValidator.
set -e
cd "$(dirname "$0")"
for source in *.comp; do
  glslangValidator -V --target-env vulkan1.1 "$source" -o "${source%.comp}.spv"
done
glslangValidator -V --target-env vulkan1.1 -DLEARNED interpolate.comp -o interpolate_learned.spv
