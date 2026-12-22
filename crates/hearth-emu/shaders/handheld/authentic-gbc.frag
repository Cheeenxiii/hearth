// SPDX-FileCopyrightText: 2024-2025 fishku
// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: CC0-1.0

/*
    Authentic GBC by fishku
    Copyright (C) 2024-2025
    Public domain license (CC0)

    Attempts to render GBC subpixels authentically.

    Reference photos:
    - https://gbcc.dev/technology/subpixels.jpg
*/

// Port to GLSL ES 3.00 for hearth-emu of libretro/slang-shaders
// handheld/shaders/authentic_gbc/authentic_gbc_fast.slang (v2.2, commit
// 3f4b8a3570d77de3f954effe053f62e855350885), at its highest brightness and
// without the output's own subpixels. The frame is made linear here instead of
// in a pass of its own, by the square of to_lin_fast.slang. The pixels of the
// frame's edge repeat outside it, where upstream reads black. Added: without
// `grid`, a game pixel is a solid block.

uniform sampler2D Source;
// Whether the subpixels and the gaps between them are drawn.
uniform float grid;

// In parts of a game pixel.
const vec2 SUBPIXEL = vec2(0.75, 0.93);
const vec2 NOTCH = vec2(0.29, 0.17);
const float SMOOTHING = 0.3;

// The linear colour of a game pixel.
vec3 texel(ivec2 at) {
    vec3 color = texelFetch(Source, clamp(at, ivec2(0), ivec2(OriginalSize.xy) - 1), 0).rgb;
    return color * color;
}

// The length of an output pixel, from -radius to radius, that lies between
// `start` and `end`, for each of the three channels.
vec3 overlap(vec3 start, vec3 end, float radius) {
    return max(min(end, radius) - max(start, -radius), 0.0);
}

void main() {
    vec2 scale = OutputSize.xy * OriginalSize.zw;
    float narrow = min(scale.x, scale.y);
    float radius = 0.5 * clamp(1.0 + 0.35 * SMOOTHING * narrow, 1.0, max(narrow, 1.0));

    // The two game pixels nearest to the output pixel in each direction, as
    // the place of their first corners in output pixels.
    vec2 position = vTexCoord * OriginalSize.xy;
    ivec2 near = ivec2(floor(position));
    vec2 inside = position - vec2(near);
    ivec2 step_to_far = ivec2(step(0.5, inside)) * 2 - 1;
    vec2 near_corner = -inside * scale;
    vec2 far_corner = near_corner + vec2(step_to_far) * scale;

    // A subpixel is a rectangle without one corner, the notch: one rectangle
    // above the notch, and a narrower one beside it.
    vec2 size = mix(vec2(1.0), SUBPIXEL, grid) * scale;
    vec2 notch = grid * NOTCH * scale;
    vec2 margin = 0.5 * (scale - size);
    vec3 stripes = grid * vec3(-1.0, 0.0, 1.0) / 3.0 * scale.x + margin.x;
    vec3 near_x = near_corner.x + stripes;
    vec3 far_x = far_corner.x + stripes;
    vec3 near_y = vec3(near_corner.y + margin.y);
    vec3 far_y = vec3(far_corner.y + margin.y);

    vec3 near_above = overlap(near_x, near_x + size.x, radius);
    vec3 near_beside = overlap(near_x + notch.x, near_x + size.x, radius);
    vec3 far_above = overlap(far_x, far_x + size.x, radius);
    vec3 far_beside = overlap(far_x + notch.x, far_x + size.x, radius);
    float above = size.y - notch.y;

    vec3 light = vec3(0.0);
    vec3 row_above = overlap(near_y, near_y + above, radius);
    vec3 row_beside = overlap(near_y + above, near_y + size.y, radius);
    light += (near_above * row_above + near_beside * row_beside) * texel(near);
    light += (far_above * row_above + far_beside * row_beside)
        * texel(near + ivec2(step_to_far.x, 0));
    row_above = overlap(far_y, far_y + above, radius);
    row_beside = overlap(far_y + above, far_y + size.y, radius);
    light += (near_above * row_above + near_beside * row_beside)
        * texel(near + ivec2(0, step_to_far.y));
    light += (far_above * row_above + far_beside * row_beside)
        * texel(near + step_to_far);

    FragColor = vec4(sqrt(light / (4.0 * radius * radius)), 1.0);
}
