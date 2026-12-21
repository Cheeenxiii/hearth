// SPDX-FileCopyrightText: 2020 - 2025 guest(r)
// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Upstream copyright line: Copyright (C) 2020 - 2025 guest(r).

/*
   Gaussian blur - vertical pass, dynamic range, resizable

   Copyright (C) 2020 - 2025 guest(r)

   This program is free software; you can redistribute it and/or
   modify it under the terms of the GNU General Public License
   as published by the Free Software Foundation; either version 2
   of the License, or (at your option) any later version.

   This program is distributed in the hope that it will be useful,
   but WITHOUT ANY WARRANTY; without even the implied warranty of
   MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
   GNU General Public License for more details.
*/

// Port to GLSL ES 3.00 for hearth-emu of libretro/slang-shaders
// crt/shaders/guest/fast/bloom_vertical.slang (as read on 2026-12-21).
// Kept: the blur that gives the glow, at its default radius of 3 and sigma
// of 0.60. Removed: the alpha channel, which only bloom and halation read,
// and they are off.

uniform sampler2D Source;

const float SIZEVB = 3.0;
const float SIGMA_VB = 0.60;
const float invsqrsigma = 1.0 / (2.0 * SIGMA_VB * SIGMA_VB);

float gaussian(float x) {
    return exp(-x * x * invsqrsigma);
}

void main() {
    float f = 0.5 - fract(SourceSize.y * vTexCoord.y);
    vec2 tex = floor(vec2(SourceSize.x, SourceSize.y) * vTexCoord) * SourceSize.zw
             + 0.5 * SourceSize.zw;

    vec3 color = vec3(0.0);
    vec2 dy = vec2(0.0, SourceSize.w);
    float wsum = 0.0;
    for (float n = -SIZEVB; n <= SIZEVB; n += 1.0) {
        float w = gaussian(n + f);
        color += w * texture(Source, tex + n * dy).rgb;
        wsum += w;
    }
    FragColor = vec4(color / wsum, 1.0);
}
