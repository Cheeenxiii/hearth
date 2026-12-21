// SPDX-FileCopyrightText: 2020 - 2025 guest(r)
// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Upstream copyright line: Copyright (C) 2020 - 2025 guest(r).

/*
   CRT Advanced, fast: gamma input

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
// crt/shaders/guest/fast/linearize.slang (as read on 2026-12-21).
// Kept: the conversion of the picture to linear light. Fixed to their
// defaults: input gamma of 2.4, no interlacing, no downsampling. The
// colour pass that precedes it in the preset (gamut, white point,
// brightness, vignette) is the identity at its defaults and is left out. The
// colours are clamped to 0..1 first: a composite signal rings past them.

uniform sampler2D Source;

const float GAMMA_INPUT = 2.4;

void main() {
    FragColor = vec4(pow(clamp(texture(Source, vTexCoord).rgb, 0.0, 1.0), vec3(GAMMA_INPUT)), 1.0);
}
