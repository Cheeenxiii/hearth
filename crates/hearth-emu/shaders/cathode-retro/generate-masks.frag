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
// crt/shaders/cathode-retro/cathode-retro-crt-generate-masks.slang (as read on 2026-12-21).
// Kept: the aperture grille. The target is one tile of the mask, two triads
// wide, many texels to a stripe: the stripe's profile, with its soft edges,
// is evaluated at that resolution, and the next pass brings it to the
// output's pixels. Removed: the slot and shadow masks, and the mask scale,
// which the size of the target gives.

vec4 aperture(vec2 inTexCoord) {
    uint texelIndex = uint(inTexCoord.x * OutputSize.x - 0.5);
    float x = float(texelIndex) / OutputSize.x;

    // The colour of this texel, from the stripe it is in.
    x = fract(x * 2.0) * 3.0;
    vec3 color = vec3(1.0, 0.0, 0.0);
    if (x >= 2.0) {
        color = vec3(0.0, 0.0, 1.0);
    } else if (x >= 1.0) {
        color = vec3(0.0, 1.0, 0.0);
    }

    // Position within the stripe, 0..1/3, then a soft-edged bar around its
    // centre.
    x = fract(x);
    x /= 3.0;
    float border = 1.0 / 12.0;
    float smoothing = border / 3.0;
    border -= smoothing;
    x = abs(x - 1.0 / 6.0);
    x -= 1.0 / 6.0 - (smoothing + border);
    x /= smoothing;
    x = max(0.0, x);

    float delta = 1.0 / (OutputSize.x * smoothing);
    float mul = clamp(1.0 - smoothstep(1.0 - delta * 0.5, 1.0 + delta * 0.5, x), 0.0, 1.0);
    return vec4(color * mul, 1.0);
}

void main() {
    FragColor = aperture(vTexCoord);
}
