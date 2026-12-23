// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: LicenseRef-public-domain
//
// No copyright line upstream; the file names its authors below and
// declares itself public domain.

/*
   Shader Modified: Pokefan531
   Color Mangler
   Author: hunterk
   Optimized by: crashGG
   License: Public domain
*/
// Shader that replicates the LCD Colorspace from Gameboy Advance --

// Port to GLSL ES 3.00 for hearth-emu of libretro/slang-shaders
// handheld/shaders/color/gba-color.slang (as read on 2026-12-21), with the
// sRGB colour profile and no extra darkening.

uniform sampler2D Source;

const float GAMMA = 2.2;
const float INV_GAMMA = 1.0 / GAMMA;

/*  define color weights in pattern:
      r2R   r2G   r2B  -
      g2R   g2G   g2B  -
      b2R   b2G   b2B  -
       -     -     -  lum   //global lum
*/

const mat4 GBA_sRGB = mat4(
	0.905, 0.10,  0.1575, 0.0,
	0.195, 0.65,  0.1425, 0.0,
	-0.10, 0.25,  0.70,   0.0,
	0.0,   0.0,   0.0,    0.91
);

const float sRGB_lum = GBA_sRGB[3].w;

void main() {
    vec3 texel = texture(Source, vTexCoord).rgb;

    vec3 screen = pow(texel, vec3(GAMMA));

    screen = mat3(GBA_sRGB) * screen * sRGB_lum;

    screen = clamp(screen, 0.0, 1.0);

    screen = pow(screen, vec3(INV_GAMMA));

    FragColor = vec4(screen, 1.0);
}
