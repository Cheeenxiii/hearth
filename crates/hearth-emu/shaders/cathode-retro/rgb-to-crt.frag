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
// crt/shaders/cathode-retro/cathode-retro-crt-rgb-to-crt.slang (as read on
// 2026-12-21).
//
// Kept: the scanlines, with their fade when scanlines are less than two
// output pixels tall, the mask and the diffusion. The screen is flat and
// shows the whole picture: no barrel distortion, overscan or rounded corners.
// The scanline strength and the mask are given by the game host. Removed:
// the phosphor persistence, the mask scale, the mask picker and the
// background colour.
//
// Changed for a picture that has no range above white:
// - The mask keeps its mean brightness by lighting a stripe up to three times
//   as much, which clips on bright colours and washes them out. Its strength
//   falls, channel by channel, as the headroom does, to half of the
//   given strength: that floor, chosen by eye, keeps the mask visible on
//   white at the cost of some clipping.
// - The diffusion is 0.25, not 0.5, chosen by eye. It is a floor under the
//   gamma-encoded signal, so relative to the light of the area around it a
//   black detail gets about the strength raised to 2.2: at 0.5 about a fifth,
//   and reads as grey; at 0.25 about a twentieth.

uniform sampler2D Picture;   // the decoded picture, scanlines as rows
uniform sampler2D Mask;      // one period of the mask, two triads wide
uniform sampler2D Diffusion; // the blurred, reduced picture
// Where the bottom-left corner of the picture is on the screen, in pixels.
uniform vec2 PictureOrigin;
uniform float scanlineStrength;
// Strength of the mask; zero draws none.
uniform float maskStrength;

const float PI = 3.141592653;
const float DIFFUSION_STRENGTH = 0.25;
const float MASK_DEPTH = 0.3;
// The most the mask multiplies a channel by, at full strength.
const float MASK_PEAK = 3.0;
const float MASK_FLOOR = 0.5;
// Any value from [0, 0.5): larger makes the vertical pixels sharper.
const float Y_SHARPENING = 0.1;

void main() {
    float scanlineCount = OriginalSize.y;
    vec2 t = vTexCoord * 2.0 - 1.0;

    vec3 diffusionColor = texture(Diffusion, t * 0.5 + 0.5).rgb;

    t.y += 0.5 / scanlineCount;

    float scanlineSpaceY = t.y * scanlineCount + scanlineCount;
    float pixelLengthInScanlineSpace = length(dFdy(t)) * scanlineCount;

    // Snap to the scanline's centre, with a band around the middle of each
    // that blends into the next.
    float scanlineIndex = (t.y * 0.5 + 0.5) * scanlineCount;
    float scanlineFrac = fract(scanlineIndex);
    scanlineIndex -= scanlineFrac;
    scanlineFrac -= 0.5;
    scanlineFrac = sign(scanlineFrac) * clamp(abs(scanlineFrac) - Y_SHARPENING, 0.0, 1.0)
                 * 0.5 / (0.5 - Y_SHARPENING);
    scanlineIndex += scanlineFrac + 0.5;
    t.y = scanlineIndex / scanlineCount * 2.0 - 1.0;

    t = t * 0.5 + 0.5;
    vec3 sourceColor = texture(Picture, t).rgb;

    // The scanlines fade out when they are less than two pixels tall.
    float strength = mix(scanlineStrength, 0.0,
                         smoothstep(1.0, 1.4, length(dFdy(vTexCoord)) * scanlineCount * 2.0));

    float scale = pow(abs(pixelLengthInScanlineSpace), 2.6) * 7.0;
    float ya = scanlineSpaceY - scale;
    float yb = scanlineSpaceY + scale;
    float scanline = (0.5 * (yb - ya) + 1.0 / (2.0 * PI) * (sin(PI * ya) - sin(PI * yb)))
                   / (2.0 * scale);
    sourceColor *= mix(1.0 - strength, 1.0, scanline);
    sourceColor /= 1.0 - strength * 0.5;

    int period = textureSize(Mask, 0).x;
    int x = int(gl_FragCoord.x + PictureOrigin.x) % period;
    vec3 mask = texelFetch(Mask, ivec2(x, 0), 0).rgb * (MASK_PEAK - MASK_DEPTH) + MASK_DEPTH;
    // Past white, the mask would be lost in the clipping of the picture.
    sourceColor = min(sourceColor, vec3(1.0));
    vec3 headroom = (1.0 - sourceColor) / max(sourceColor * (MASK_PEAK - 1.0), 0.00001);
    vec3 maskAmount = clamp(headroom, vec3(maskStrength * MASK_FLOOR), vec3(maskStrength));
    vec3 result = sourceColor * mix(vec3(1.0), mask, maskAmount);

    result = max(diffusionColor * DIFFUSION_STRENGTH, result);

    FragColor = vec4(result, 1.0);
}
