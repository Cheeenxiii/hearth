// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: GPL-2.0-or-later
//
// No copyright line upstream.

/*
    Response Time
    Based on the response time function from Harlequin's Game Boy and LCD shaders

    This program is free software; you can redistribute it and/or modify it
    under the terms of the GNU General Public License as published by the Free
    Software Foundation; either version 2 of the License, or (at your option)
    any later version.
*/

// Port to GLSL ES 3.00 for hearth-emu of libretro/slang-shaders
// motionblur/shaders/response-time.slang (as read on 2026-12-21): the
// default response time of 0.333, over the three frames before this one,
// which hold nearly all of the effect. The history holds the frames after the
// colours were changed, not the ones the core drew.

uniform sampler2D Source;
uniform sampler2D History1;
uniform sampler2D History2;
uniform sampler2D History3;

const float response_time = 0.333;

void main() {
    // Sample color from the current and previous frames, apply response time modifier
    // Response time effect implmented through an exponential dropoff algorithm
    vec3 input_rgb = texture(Source, vTexCoord).rgb;
    input_rgb += (texture(History1, vTexCoord).rgb - input_rgb) * response_time;
    input_rgb += (texture(History2, vTexCoord).rgb - input_rgb) * pow(response_time, 2.0);
    input_rgb += (texture(History3, vTexCoord).rgb - input_rgb) * pow(response_time, 3.0);

    FragColor = vec4(input_rgb, 1.0);
}
