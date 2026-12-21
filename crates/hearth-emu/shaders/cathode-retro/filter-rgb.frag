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
// crt/shaders/cathode-retro/cathode-retro-decoder-filter-rgb.slang (as read on 2026-12-21).
// Kept: the horizontal blur of the decoded picture, at its default
// sharpness of -0.15 and a step of one texel.

uniform sampler2D Source;

const float BLUR_STRENGTH = 0.15;

void main() {
    float blurSide = BLUR_STRENGTH / 3.0;
    float blurCenter = 1.0 - 2.0 * blurSide;
    vec2 step = vec2(SourceSize.z, 0.0);
    FragColor = texture(Source, vTexCoord - step) * blurSide
              + texture(Source, vTexCoord) * blurCenter
              + texture(Source, vTexCoord + step) * blurSide;
}
