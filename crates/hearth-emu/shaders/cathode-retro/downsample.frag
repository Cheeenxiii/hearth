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
// crt/shaders/cathode-retro/cathode-retro-util-downsample-2x-horz.slang (as read on 2026-12-21).
// Also from cathode-retro-util-tonemap-and-downsample-horz.slang: the two
// shaders are one here. A smaller copy of the source along one way, with a
// Lanczos filter of four taps that the linear filtering of the texture makes
// of two samples each, and the luminance raised to a power, which keeps dim
// parts of the picture from glowing. A power of 1 changes nothing.

uniform sampler2D Source;
uniform vec2 direction;
uniform float colorPower;

const int SAMPLE_COUNT = 4;
const float COEFFS[SAMPLE_COUNT] = float[SAMPLE_COUNT](-0.051, 0.551, 0.551, -0.051);
const float OFFSETS[SAMPLE_COUNT] =
    float[SAMPLE_COUNT](-2.67647052, -0.712341249, 0.712341189, 2.67647052);

void main() {
    vec4 v = vec4(0.0);
    for (int i = 0; i < SAMPLE_COUNT; i++) {
        vec2 c = vTexCoord + direction * SourceSize.zw * OFFSETS[i];
        v += texture(Source, c) * COEFFS[i];
    }
    float luma = dot(v.rgb, vec3(0.30, 0.59, 0.11));
    v.rgb *= pow(clamp(luma, 0.0, 1.0), colorPower) / max(luma, 0.00001);
    FragColor = v;
}
