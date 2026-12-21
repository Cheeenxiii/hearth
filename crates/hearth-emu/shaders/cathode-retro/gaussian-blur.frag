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
// crt/shaders/cathode-retro/cathode-retro-util-gaussian-blur-horz.slang (as read on 2026-12-21).
// The horizontal and the vertical pass are one shader here, told which way
// to blur. The coefficients are those of a 13-tap Gaussian, as seven samples
// of the linearly filtered texture:
//   1.107819053e-2 2.478669128e-2 4.790462288e-2 7.997337680e-2
//   1.153247662e-1 1.436510723e-1 1.545625599e-1 1.436510723e-1
//   1.153247662e-1 7.997337680e-2 4.790462288e-2 2.478669128e-2
//   1.107819053e-2

uniform sampler2D Source;
uniform vec2 direction;

const int SAMPLE_COUNT = 7;
const float COEFFS[SAMPLE_COUNT] = float[SAMPLE_COUNT](
    3.586488181e-2, 1.278779997e-1, 2.589758386e-1, 1.545625599e-1,
    2.589758386e-1, 1.278779997e-1, 3.586488181e-2);
const float OFFSETS[SAMPLE_COUNT] = float[SAMPLE_COUNT](
    -5.308886854, -3.374611919, -1.445310910, 0.000000000,
    1.445310910, 3.374611919, 5.308886854);

void main() {
    vec4 v = vec4(0.0);
    for (int i = 0; i < SAMPLE_COUNT; i++) {
        vec2 c = vTexCoord + direction * SourceSize.zw * OFFSETS[i];
        v += texture(Source, c) * COEFFS[i];
    }
    FragColor = v;
}
