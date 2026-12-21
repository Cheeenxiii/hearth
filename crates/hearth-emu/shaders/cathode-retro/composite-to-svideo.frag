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
// crt/shaders/cathode-retro/cathode-retro-decoder-composite-to-svideo.slang (as read on 2026-12-21).
// Kept: the separation of luma, by averaging over one colorburst cycle, from
// chroma, the rest. Removed: the second phase for temporal artifact
// reduction. Needs box-filter.glsl.

uniform sampler2D Source;
uniform float samplesPerCycle;

void main() {
    vec4 centerSample;
    float luma = BoxFilter(Source, vec2(SourceSize.z, 0.0), uint(samplesPerCycle), vTexCoord,
                           centerSample).x;
    FragColor = vec4(luma, centerSample.x - luma, 0.0, 1.0);
}
