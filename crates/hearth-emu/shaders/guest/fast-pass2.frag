// SPDX-FileCopyrightText: 2018-2025 guest(r)
// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Upstream copyright line: Copyright (C) 2018-2025 guest(r).

/*
   CRT Advanced, fast: scanlines

   Copyright (C) 2018-2025 guest(r)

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
// crt/shaders/guest/fast/crt-guest-advanced-pass2.slang (as read on 2026-12-21).
// Kept: the scanlines, with the beam shape of scanline type 0 that widens
// with brightness. Fixed to their defaults: no interlacing, no curvature,
// overscan, integer scaling or vertical shift, saturation 0.5, falloff 1.0,
// no clipping of saturated beams, no gamma correction. The beam shape (the
// exponents of the beam's centre and edges) is given by the game host: the
// defaults, 6 and 8, are crisp scanlines.

uniform sampler2D Source;      // the horizontally filtered picture
uniform vec2 scanlineShape;    // beam shape, centre and edges

const float beam_min = 1.30;
const float beam_max = 1.00;
const float beam_size = 0.60;
const float scans = 1.5 * 0.50;
const float scan_falloff = 1.0;
const float eps = 1e-10;

float st(float x) {
    return exp2(-10.0 * x * x);
}

vec3 sw0(float x, float color, float scanline, vec3 c) {
    float tmp = mix(beam_min, beam_max, color);
    vec3 sat = mix(vec3(1.0 + scans), vec3(1.0), c);
    float ex = x * tmp;
    ex = ex * ex;
    return exp2(-scanline * ex * sat);
}

void main() {
    vec2 pos = vTexCoord;
    float OGL2Pos = pos.y * OriginalSize.y - 0.5;
    float f = fract(OGL2Pos);

    // Reading the texels of the two scanlines the position is between.
    vec2 pC4;
    pC4.y = (floor(OGL2Pos) + 0.5) * OriginalSize.w;
    pC4.x = pos.x;
    vec4 pass1 = texture(Source, pC4);
    vec3 color1 = pass1.rgb;
    vec3 scolor1 = pass1.aaa;
    pC4.y += OriginalSize.w;
    vec4 pass2 = texture(Source, pC4);
    vec3 color2 = pass2.rgb;
    vec3 scolor2 = pass2.aaa;

    float shape1 = mix(scanlineShape.x, scanlineShape.y, f);
    float shape2 = mix(scanlineShape.x, scanlineShape.y, 1.0 - f);

    float wt1 = st(f);
    float wt2 = st(1.0 - f);

    vec3 color00 = color1 * wt1 + color2 * wt2;
    vec3 scolor0 = scolor1 * wt1 + scolor2 * wt2;

    vec3 ctmp = color00 / (wt1 + wt2);
    vec3 sctmp = max(scolor0 / (wt1 + wt2), ctmp);

    vec3 cref1 = mix(sctmp, scolor1, beam_size);
    float creff1 = pow(max(max(cref1.r, cref1.g), cref1.b), scan_falloff);
    vec3 cref2 = mix(sctmp, scolor2, beam_size);
    float creff2 = pow(max(max(cref2.r, cref2.g), cref2.b), scan_falloff);

    float mc1 = max(max(color1.r, color1.g), color1.b) + eps;
    float mc2 = max(max(color2.r, color2.g), color2.b) + eps;

    cref1 = color1 / mc1;
    cref2 = color2 / mc2;

    vec3 w1 = sw0(f, creff1, shape1, cref1);
    vec3 w2 = sw0(1.0 - f, creff2, shape2, cref2);

    vec3 w3 = w1 + w2;
    float wf1 = max(max(w3.r, w3.g), w3.b);
    if (wf1 > 1.0) {
        wf1 = 1.0 / wf1;
        w1 *= wf1;
        w2 *= wf1;
    }

    vec3 color = min(color1 * w1 + color2 * w2, 1.0);
    float colmx = max(max(ctmp.r, ctmp.g), ctmp.b);

    FragColor = vec4(color, colmx);
}
