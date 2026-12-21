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
// crt/shaders/cathode-retro/cathode-retro-generator-rgb-to-svideo-or-composite.slang (as read on 2026-12-21).
// Kept: the encoding of the picture as a composite signal, one sample per
// texel along a scanline. Fixed to their defaults: no side padding, no
// tracking instability. Removed: the S-Video output and the second phase for
// temporal artifact reduction. The colorburst phase of a scanline is
// computed here, where cathode-retro reads it from a texture.

uniform sampler2D Source;
// Signal samples per colorburst cycle.
uniform float samplesPerCycle;
// Colorburst cycles gained by each scanline.
uniform float phaseIncrement;

const float PI = 3.141592653;

void main() {
    ivec2 texel = ivec2(gl_FragCoord.xy);

    // The 0.25 offset centres the generated signal on the picture.
    vec2 uv = vec2((float(texel.x) * SourceSize.x * OutputSize.z + 0.25) * SourceSize.z,
                   vTexCoord.y);
    vec3 rgb = texture(Source, uv).rgb;

    // RGB to YIQ with the NTSC standard (SMPTE C) conversion.
    vec3 yiq;
    yiq.x = dot(rgb, vec3(0.3000, 0.5900, 0.1100));
    yiq.y = dot(rgb, vec3(0.5990, -0.2773, -0.3217));
    yiq.z = dot(rgb, vec3(0.2130, -0.5251, 0.3121));

    // Gamma adjustments that counter the gamma used when decoding.
    yiq.x = pow(clamp(yiq.x, 0.0, 1.0), 2.2 / 2.0);
    float iqSat = clamp(length(yiq.yz), 0.0, 1.0);
    yiq.yz *= pow(iqSat, 2.2 / 2.0) / max(0.00001, iqSat);

    // Quadrature amplitude modulation of the colour onto the carrier. The
    // phase is that of the sample, in cycles, offset by half a sample so that
    // it lines up with the centre of the decoding filter.
    float phase = phaseIncrement * float(texel.y) + 0.5 / samplesPerCycle
                + float(texel.x) / samplesPerCycle;
    float s = sin(2.0 * PI * phase);
    float c = cos(2.0 * PI * phase);
    float luma = yiq.x;
    float chroma = s * yiq.y - c * yiq.z;
    FragColor = vec4(luma + chroma, 0.0, 0.0, 1.0);
}
