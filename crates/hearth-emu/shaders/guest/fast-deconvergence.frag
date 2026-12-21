// SPDX-FileCopyrightText: 2018-2025 guest(r)
// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Upstream copyright line: Copyright (C) 2018-2025 guest(r).

/*
   CRT Advanced, fast: mask and glow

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
// crt/shaders/guest/fast/deconvergence-f.slang (as read on 2026-12-21).
// Kept: the phosphor mask of type 6 (RGB stripes, weaker on bright pixels),
// the brightness boost that compensates for it and for the scanlines, the
// glow and the conversion to the output gamma. Fixed to their defaults:
// mask strength 0.3, glow 0.08, brightness boost 1.40 for dark pixels and
// 1.10 for bright ones, gamma 2.4, preserved scanline properties 0.10.
//
// The low strength of the mask is its strength, 0.3, instead of 1.1: the
// default mask of crt-guest-advanced (type 0) dims every pixel by the same
// 0.3, and the brightness boost is chosen for it. At 1.1, type 6 blacks out
// two stripes in three on dim pixels, which leaves the picture far too dark.
// Removed: the other masks, the slot mask, the zoom and
// stagger of the mask, bloom and halation, deconvergence, noise, hum bar,
// curvature, corners, border, overscan and the comparison with the original
// image. The stripes of a mask that runs blue, green, red are the stripes of
// the other in the other order, where crt-guest-advanced swaps two channels.
// The mask is applied in linear light: its gamma is that of the input.
// The mask's stripe width and order are given by the game host.

uniform sampler2D Source;    // the scanlines
uniform sampler2D BloomPass; // the blurred picture
// Where the bottom-left corner of the picture is on the screen, in pixels.
uniform vec2 PictureOrigin;
// The width of one phosphor stripe in output pixels; zero for no mask.
uniform float masksize;
// Whether the stripes run blue, green, red.
uniform float mask_layout;

const float gamma_in = 2.4;
const float gamma_out = 2.4;
const float maskstr = 0.3;
const float mcut = 0.30;
const float brightboost = 1.40;
const float brightboost1 = 1.10;
const float glow = 0.08;
const float pr_scan = 0.10;
// The fractional part of the width of the mask, the mask's compensation for
// the dark between its stripes.
const float mask_compensate = 0.4;

// Trinitron mask 6.
vec3 Mask(float x, float mx) {
    vec3 mask = vec3(0.0);
    x = floor(mod(x, 3.0));
    if (mask_layout > 0.5) x = 2.0 - x;
    if (x < 0.5) mask.r = 1.0;
    else if (x < 1.5) mask.g = 1.0;
    else mask.b = 1.0;
    vec3 one = vec3(1.0);
    mask = clamp(mix(mix(one, mask, mcut), mix(one, mask, maskstr), mx), 0.0, 1.0);
    return mask;
}

void main() {
    vec2 pos1 = vTexCoord;

    vec3 color = texture(Source, pos1).rgb;

    float cm = max(max(color.r, color.g), color.b);
    float mx1 = texture(Source, pos1).a;
    float colmx = max(mx1, cm);
    float w3 = min((max((cm - 0.0005) * 1.0005, 0.0) + 0.0001) / (colmx + 0.0005), 1.0);

    vec2 dx = vec2(0.001, 0.0);
    float mx0 = texture(Source, pos1 - dx).a;
    float mx2 = texture(Source, pos1 + dx).a;
    float mxg = max(max(mx0, mx1), max(mx2, cm));
    float mx = pow(mxg, 1.40 / gamma_in);

    float dark_compensate = 1.0;
    if (masksize > 0.5) {
        vec2 maskcoord = gl_FragCoord.xy + PictureOrigin * vec2(1.0, 0.0);
        vec3 cmask = Mask(floor(maskcoord.x / masksize), mx);
        color = min(color * cmask, 1.0);
        dark_compensate = mix(max(clamp(mix(mcut, maskstr, mx), 0.0, 1.0) - 1.0 + mask_compensate, 0.0) + 1.0,
                              1.0, mx);
    }

    float bb = mix(brightboost, brightboost1, mx) * dark_compensate;
    color *= bb;

    vec3 Glow = texture(BloomPass, pos1).rgb;
    color = min(color, 1.0);

    Glow = mix(Glow, 0.25 * color, colmx);
    color += 0.5 * Glow * glow;
    color = min(color, 1.0);

    // Preserve the scanlines.
    color *= mix(1.0, mix(0.5 * (1.0 + w3), w3, mx), pr_scan);

    FragColor = vec4(pow(color, vec3(1.0 / gamma_out)), 1.0);
}
