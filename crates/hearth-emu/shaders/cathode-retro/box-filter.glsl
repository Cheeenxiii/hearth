// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: BSL-1.0 AND MIT
//
// No copyright line upstream. Cathode-Retro (DeadlyRedCube) is under the
// Boost Software License 1.0; hunterk's port of it to slang, which this
// file is made from, states MIT.

// A port of DeadlyRedCube's Cathode-Retro shader to slang format, based on a
// snapshot from https://github.com/DeadlyRedCube/Cathode-Retro circa Nov. 2023,
// ported by hunterk. License: MIT.
//
// Port to GLSL ES 3.00 for hearth-emu of libretro/slang-shaders
// crt/shaders/cathode-retro/cathode-retro-util-box-filter.slang (as read on 2026-12-21).
// A box filter of `filterWidth` samples along a scanline, taking two samples
// of the texture's linear filtering for each pair of texels (a width of
// 4 or 8 samples is a whole number of colorburst cycles of 4 or 8 samples,
// which removes the carrier).

vec4 BoxFilter(sampler2D decal, vec2 invTextureSize, uint filterWidth, vec2 texCoord,
               out vec4 centerSample) {
    centerSample = texture(decal, texCoord);

    vec4 avg = centerSample;

    uint iterEnd = (filterWidth - 1u) / 2u;
    for (uint i = 2u; i < iterEnd; i += 2u) {
        avg += 2.0 * texture(decal, texCoord + vec2(float(i) - 0.5, 0.0) * invTextureSize);
        avg += 2.0 * texture(decal, texCoord - vec2(float(i) - 0.5, 0.0) * invTextureSize);
    }

    uint remainder = (filterWidth - 1u) % 4u;
    if (remainder == 3u) {
        avg += 1.5 * texture(decal, texCoord + vec2(float(iterEnd) + 1.0 / 3.0, 0.0) * invTextureSize);
        avg += 1.5 * texture(decal, texCoord - vec2(float(iterEnd) + 1.0 / 3.0, 0.0) * invTextureSize);
    } else if (remainder > 0u) {
        float scale = (remainder == 2u) ? 1.0 : 0.0;
        avg += scale * texture(decal, texCoord + vec2(float(iterEnd) + 1.0, 0.0) * invTextureSize);
        avg += scale * texture(decal, texCoord - vec2(float(iterEnd) + 1.0, 0.0) * invTextureSize);
    }

    return avg / float(filterWidth);
}
