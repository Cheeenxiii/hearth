// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: LicenseRef-Public-Domain
//
// No copyright line upstream; the file names its author below and
// declares itself public domain.

/*
   Author: Gigaherz
   License: Public domain
*/

// Port to GLSL ES 3.00 for hearth-emu of libretro/slang-shaders
// handheld/shaders/lcd3x.slang (as read on 2026-12-21), with the default
// brightness of the scanlines and a lighter grid. Added: the picture is scaled
// by the "Sharp" filter of the game host, which keeps each game pixel a solid
// block, and the grid is drawn only when `grid` is set.

uniform sampler2D Source;
// Whether the gaps between pixels are drawn.
uniform float grid;

const float brighten_scanlines = 16.0;
// Upstream's 4.0 paints strong coloured stripes over the picture: a game pixel
// is drawn larger than on the console, where they are finer. 12.0 leaves a
// faint, almost neutral grid; chosen by eye, unverified on real displays.
const float brighten_lcd = 12.0;

const vec3 offsets = vec3(3.141592654) * vec3(1.0 / 2.0, 1.0 / 2.0 - 2.0 / 3.0, 1.0 / 2.0 - 4.0 / 3.0);

// The coordinate that, read with linear filtering, blends only the seam of
// one output pixel between blocks of whole game pixels.
vec2 sharpen(vec2 uv) {
    vec2 prescale = max(floor(OutputSize.xy * OriginalSize.zw), 1.0);
    vec2 position = uv * OriginalSize.xy;
    vec2 centre = fract(position) - 0.5;
    vec2 edge = 0.5 - 0.5 / prescale;
    return (floor(position) + (centre - clamp(centre, -edge, edge)) * prescale + 0.5) * OriginalSize.zw;
}

void main() {
    vec2 omega = vec2(3.141592654) * vec2(2.0) * OriginalSize.xy;
    vec3 res = texture(Source, sharpen(vTexCoord)).xyz;

    vec2 angle = vTexCoord * omega;

    float yfactor = (brighten_scanlines + sin(angle.y)) / (brighten_scanlines + 1.0);
    vec3 xfactors = (brighten_lcd + sin(angle.x + offsets)) / (brighten_lcd + 1.0);

    vec3 color = mix(vec3(1.0), yfactor * xfactors, grid) * res;

    FragColor = vec4(color, 1.0);
}
