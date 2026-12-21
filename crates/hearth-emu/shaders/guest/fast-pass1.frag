// SPDX-FileCopyrightText: 2018-2025 guest(r)
// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Upstream copyright line: Copyright (C) 2018-2025 guest(r).

/*
   CRT Advanced, fast: horizontal filter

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
// crt/shaders/guest/fast/crt-guest-advanced-pass1.slang (as read on 2026-12-21).
// Kept: the horizontal filter that scales the picture to the width of the
// output, with its subtractive sharpness and scanline spike removal. Fixed to
// their defaults: sharpness 5.2, subtractive sharpness 0.5, no ringing, spike
// removal 1.0, no interlacing, no pre-scaling.

uniform sampler2D Source;

const float h_sharp = 5.20;
const float s_sharp = 0.50;
const float ring = 0.0;
const float spike = 1.0;

void main() {
    vec2 pos = vTexCoord;
    vec2 ps = SourceSize.zw;
    vec2 OGL2Pos = pos * SourceSize.xy - vec2(0.5);
    float fpx = fract(OGL2Pos.x);
    vec2 offx = vec2(ps.x, 0.0);

    // Reading the texels
    vec2 x2 = 2.0 * offx;
    vec2 pC4 = floor(OGL2Pos) * ps + 0.5 * ps;

    float zero = exp2(-h_sharp);
    float sharp1 = s_sharp * zero;

    float wl3 = 2.0 + fpx;
    float wl2 = 1.0 + fpx;
    float wl1 = fpx;
    float wr1 = 1.0 - fpx;
    float wr2 = 2.0 - fpx;
    float wr3 = 3.0 - fpx;

    wl3 *= wl3; wl3 = exp2(-h_sharp * wl3);
    wl2 *= wl2; wl2 = exp2(-h_sharp * wl2);
    wl1 *= wl1; wl1 = exp2(-h_sharp * wl1);
    wr1 *= wr1; wr1 = exp2(-h_sharp * wr1);
    wr2 *= wr2; wr2 = exp2(-h_sharp * wr2);
    wr3 *= wr3; wr3 = exp2(-h_sharp * wr3);

    float fp1 = 1.0 - fpx;

    float twl3 = max(wl3 - sharp1, 0.0);
    float twl2 = max(wl2 - sharp1, mix(-0.12, 0.0, 1.0 - fp1 * fp1));
    float twl1 = max(wl1 - sharp1, -0.12);
    float twr1 = max(wr1 - sharp1, -0.12);
    float twr2 = max(wr2 - sharp1, mix(-0.12, 0.0, 1.0 - fpx * fpx));
    float twr3 = max(wr3 - sharp1, 0.0);

    vec3 l3 = texture(Source, pC4 - x2).rgb;
    vec3 l2 = texture(Source, pC4 - offx).rgb;
    vec3 l1 = texture(Source, pC4).rgb;
    vec3 r1 = texture(Source, pC4 + offx).rgb;
    vec3 r2 = texture(Source, pC4 + x2).rgb;
    vec3 r3 = texture(Source, pC4 + offx + x2).rgb;

    vec3 colmin = min(min(l1, r1), min(l2, r2));
    vec3 colmax = max(max(l1, r1), max(l2, r2));

    vec3 color1 = (l3 * twl3 + l2 * twl2 + l1 * twl1 + r1 * twr1 + r2 * twr2 + r3 * twr3)
                / (twl3 + twl2 + twl1 + twr1 + twr2 + twr3);
    color1 = clamp(mix(clamp(color1, colmin, colmax), color1, ring), 0.0, 1.0);

    float ts = 0.025;
    vec3 luma = vec3(0.2126, 0.7152, 0.0722);

    float lm2 = max(max(l2.r, l2.g), l2.b);
    float lm1 = max(max(l1.r, l1.g), l1.b);
    float rm1 = max(max(r1.r, r1.g), r1.b);
    float rm2 = max(max(r2.r, r2.g), r2.b);

    float swl2 = max(twl2, 0.0) * (dot(l2, luma) + ts);
    float swl1 = max(twl1, 0.0) * (dot(l1, luma) + ts);
    float swr1 = max(twr1, 0.0) * (dot(r1, luma) + ts);
    float swr2 = max(twr2, 0.0) * (dot(r2, luma) + ts);

    float fscolor1 = (lm2 * swl2 + lm1 * swl1 + rm1 * swr1 + rm2 * swr2)
                   / (swl2 + swl1 + swr1 + swr2);
    float sresult = clamp(mix(max(max(color1.r, color1.g), color1.b), fscolor1, spike), 0.0, 1.0);

    FragColor = vec4(color1, sresult);
}
