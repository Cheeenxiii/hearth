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
// crt/shaders/cathode-retro/cathode-retro-decoder-svideo-to-modulated-chroma.slang (as read on 2026-12-21).
// Kept: the multiplication of chroma by the carrier, which brings I and Q
// back to baseband as half their amplitude, plus terms at twice the carrier
// that the filter of the next pass removes. Fixed to their defaults: no tint.
// Removed: the second phase for temporal artifact reduction. The colorburst
// phase of a scanline is computed here, where cathode-retro reads it from a
// texture.

uniform sampler2D Source;
uniform float samplesPerCycle;
uniform float phaseIncrement;

const float PI = 3.141592653;

void main() {
    ivec2 texel = ivec2(gl_FragCoord.xy);
    float chroma = texture(Source, vTexCoord).y;
    float phase = phaseIncrement * float(texel.y) + 0.5 / samplesPerCycle
                + float(texel.x) / samplesPerCycle;
    float s = sin(2.0 * PI * phase);
    float c = cos(2.0 * PI * phase);
    FragColor = vec4(chroma * s, -chroma * c, 0.0, 1.0);
}
