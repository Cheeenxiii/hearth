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
// crt/shaders/cathode-retro/cathode-retro-decoder-svideo-to-rgb.slang (as read on 2026-12-21).
// Kept: the low-pass filter of I and Q over two colorburst cycles, the gamma
// adjustments and the YIQ to RGB conversion. Fixed to their defaults:
// saturation, brightness, black and white level, no side padding. Removed:
// the second phase for temporal artifact reduction. Needs box-filter.glsl.
//
// The saturation is divided by the signal's saturation scale of 0.5, as
// Cathode-Retro does (SignalGenerator.h and SignalDecoder.h): demodulation
// yields I and Q at half their amplitude. The slang port leaves this out.

uniform sampler2D Source;          // luma and chroma
uniform sampler2D ModulatedChroma; // I and Q, before the filter
uniform float samplesPerCycle;

const float SATURATION_SCALE = 0.5;

void main() {
    float luma = texture(Source, vTexCoord).x;

    vec4 unused;
    vec2 iq = BoxFilter(ModulatedChroma, vec2(SourceSize.z, 0.0), 2u * uint(samplesPerCycle),
                        vTexCoord, unused).xy / SATURATION_SCALE;

    luma = pow(clamp(luma, 0.0, 1.0), 2.0 / 2.2);
    float iqSat = clamp(length(iq), 0.0, 1.0);
    iq *= pow(iqSat, 2.0 / 2.2) / max(0.00001, iqSat);

    vec3 yiq = vec3(luma, iq);
    vec3 rgb = vec3(dot(yiq, vec3(1.0, 0.946882, 0.623557)),
                    dot(yiq, vec3(1.0, -0.274788, -0.635691)),
                    dot(yiq, vec3(1.0, -1.108545, 1.7090047)));
    // Upstream writes this to an 8-bit target, which clamps it.
    FragColor = vec4(clamp(rgb, 0.0, 1.0), 1.0);
}
