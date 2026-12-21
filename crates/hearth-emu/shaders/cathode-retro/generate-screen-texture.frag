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
// crt/shaders/cathode-retro/cathode-retro-crt-generate-screen-texture.slang (as read on 2026-12-21).
// Kept: the filtering of the mask over the footprint of an output pixel, by
// 64 samples in a fixed pattern. The screen is flat and the mask is aligned
// to the pixels, so the target is one period of the mask, two triads wide, in
// output pixels, and the footprint is the width of one pixel along the
// stripes. Removed: the barrel distortion, the rounded corners, the
// anti-moire rotation and noise, and the animation.

uniform sampler2D Mask;
// Whether the stripes run blue, green, red.
uniform float bgr;

const int SAMPLE_POINT_COUNT = 64;
const float SAMPLING_PATTERN[SAMPLE_POINT_COUNT] = float[SAMPLE_POINT_COUNT](
    -0.613392, 0.170019, -0.299417, 0.645680, -0.651784, 0.421003, -0.817194, -0.705374,
    0.977050, 0.063326, 0.203528, -0.667531, -0.098422, -0.885922, 0.566637, 0.039766,
    0.751946, 0.078707, -0.075838, 0.724479, 0.222999, -0.467574, -0.248268, 0.354411,
    0.175817, 0.487472, -0.084078, 0.488876, 0.470016, -0.696890, -0.149693, 0.034211,
    0.503098, -0.016205, 0.385784, -0.146886, 0.643361, 0.634388, -0.688894, 0.464034,
    -0.440840, 0.364483, 0.034028, 0.099094, 0.693960, 0.678884, 0.001801, 0.145177,
    0.062655, 0.315226, -0.780145, -0.371868, 0.200476, -0.494552, 0.612476, -0.578845,
    -0.772454, 0.504440, 0.155736, 0.391522, -0.620106, 0.789239, -0.545396, -0.178564);

void main() {
    vec3 color = vec3(0.0);
    for (int i = 0; i < SAMPLE_POINT_COUNT; i++) {
        vec2 t = vec2(vTexCoord.x + 0.5 * SAMPLING_PATTERN[i] * OutputSize.z, 0.5);
        color += texture(Mask, t).rgb;
    }
    color /= float(SAMPLE_POINT_COUNT);
    FragColor = vec4(bgr > 0.5 ? color.bgr : color, 1.0);
}
