// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: Unlicense
//
// No copyright line upstream: Timothy Lottes' shader is dedicated to the
// public domain (LICENSE = UNLICENSE), adapted for RetroArch by hunterk.

//_____________________________/\_______________________________
//==============================================================
//
//
//      [CRTS] PUBLIC DOMAIN CRT-STYLED SCALAR - 20180120b
//
//                      by Timothy Lottes
//             https://www.shadertoy.com/view/MtSfRK
//               adapted for RetroArch by hunterk
//
//
//==============================================================
////////////////////////////////////////////////////////////////
////////////////////////////////////////////////////////////////
////////////////////////////////////////////////////////////////
//_____________________________/\_______________________________
//==============================================================
//
//                         WHAT'S NEW
//
//--------------------------------------------------------------
// Evolution of prior shadertoy example
//--------------------------------------------------------------
// This one is semi-optimized
//  - Less texture fetches
//  - Didn't get to instruction level optimization
//  - Could likely use texture fetch to generate phosphor mask
//--------------------------------------------------------------
// Added options to disable unused features
//--------------------------------------------------------------
// Added in exposure matching
//  - Given scan-line effect and mask always darkens image
//  - Uses generalized tonemapper to boost mid-level
//  - Note this can compress highlights
//  - And won't get back peak brightness
//  - But best option if one doesn't want as much darkening
//--------------------------------------------------------------
// Includes option saturation and contrast controls
//--------------------------------------------------------------
// Added in subtractive aperture grille
//  - This is a bit brighter than prior
//--------------------------------------------------------------
// Make sure input to this filter is already low-resolution
//  - This is not designed to work on titles doing the following
//     - Rendering to hi-res with nearest sampling
//--------------------------------------------------------------
// Added a fast and more pixely option for 2 tap/pixel
//--------------------------------------------------------------
// Improved the vignette when WARP is enabled
//--------------------------------------------------------------
// Didn't test HLSL or CPU options
//  - Will incorportate patches if they are broken
//  - But out of time to try them myself
//==============================================================
////////////////////////////////////////////////////////////////
////////////////////////////////////////////////////////////////
////////////////////////////////////////////////////////////////
//_____________________________/\_______________________________
//==============================================================
//
//          LICENSE = UNLICENSE (aka PUBLIC DOMAIN)
//
//--------------------------------------------------------------
// This is free and unencumbered software released into the 
// public domain.
//--------------------------------------------------------------
// Anyone is free to copy, modify, publish, use, compile, sell, 
// or distribute this software, either in source code form or as
// a compiled binary, for any purpose, commercial or 
// non-commercial, and by any means.
//--------------------------------------------------------------
// In jurisdictions that recognize copyright laws, the author or
// authors of this software dedicate any and all copyright 
// interest in the software to the public domain. We make this
// dedication for the benefit of the public at large and to the
// detriment of our heirs and successors. We intend this 
// dedication to be an overt act of relinquishment in perpetuity
// of all present and future rights to this software under 
// copyright law.
//--------------------------------------------------------------
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
// KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE 
// WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR 
// PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS BE
// LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN
// AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT 
// OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER 
// DEALINGS IN THE SOFTWARE.
//--------------------------------------------------------------
// For more information, please refer to 
// <http://unlicense.org/>
//==============================================================
////////////////////////////////////////////////////////////////

// Port to GLSL ES 3.00 for hearth-emu of
// libretro/slang-shaders crt/shaders/crt-lottes-fast.slang (as read on
// 2026-12-21). Kept: the scanline, horizontal blur, shadow mask and tonal
// curve of the 8-tap filter; the parameters are fixed to the values below
// or given by the game host. Removed: the screen warp and vignette, the
// 2-tap filter, the debug split, the contrast and saturation controls and
// the alternative masks.

uniform sampler2D Source;
// Where the bottom-left corner of the picture is on the screen, in pixels.
uniform vec2 PictureOrigin;
// The width of one phosphor stripe in output pixels; zero for no mask.
uniform float mask_stripe;
// Whether the stripes run blue, green, red.
uniform float mask_bgr;
// From 0, scanlines that fuse, to 1, thin ones: 0.5 on a television, 0.25 on
// a built-in panel.
uniform float scanline_thinness;

const float MASK_INTENSITY = 0.5;
const float SCAN_BLUR = 2.5;
const float CRT_GAMMA = 2.4;

#define INPUT_THIN (0.5 + (0.5 * scanline_thinness))
#define INPUT_BLUR (-1.0 * SCAN_BLUR)
#define INPUT_MASK (1.0 - MASK_INTENSITY)

float FromSrgb1(float c) {
    return (c <= 0.04045) ? c * (1.0 / 12.92)
                          : pow(abs(c) * (1.0 / 1.055) + (0.055 / 1.055), CRT_GAMMA);
}

vec3 FromSrgb(vec3 c) {
    return vec3(FromSrgb1(c.r), FromSrgb1(c.g), FromSrgb1(c.b));
}

float ToSrgb1(float c) {
    return (c < 0.0031308 ? c * 12.92 : 1.055 * pow(c, 0.41666) - 0.055);
}

vec3 ToSrgb(vec3 c) {
    return vec3(ToSrgb1(c.r), ToSrgb1(c.g), ToSrgb1(c.b));
}

vec3 CrtsFetch(vec2 uv) {
    return FromSrgb(texture(Source, uv).rgb);
}

float CrtsMax3F1(float a, float b, float c) {
    return max(a, max(b, c));
}

// Tonal curve constants that bring the mid-level back up by the darkening
// of the scanlines and the mask.
vec4 CrtsTone(float contrast, float saturation, float thin, float mask) {
    vec4 ret;
    float midOut = 0.18 / ((1.5 - thin) * (0.5 * mask + 0.5));
    float pMidIn = pow(0.18, contrast);
    ret.x = contrast;
    ret.y = ((-pMidIn) + midOut) / ((1.0 - pMidIn) * midOut);
    ret.z = ((-pMidIn) * midOut + pMidIn) / (midOut * (-pMidIn) + midOut);
    ret.w = contrast + saturation;
    return ret;
}

// Aperture grille: one channel lit per stripe.
vec3 CrtsMask(vec2 pos, float dark) {
    if (mask_stripe < 0.5) {
        return vec3(1.0);
    }
    vec3 m = vec3(dark, dark, dark);
    float x = fract(pos.x / (3.0 * mask_stripe));
    if (x < (1.0 / 3.0)) {
        m.r = 1.0;
    } else if (x < (2.0 / 3.0)) {
        m.g = 1.0;
    } else {
        m.b = 1.0;
    }
    return mask_bgr > 0.5 ? m.bgr : m;
}

vec3 CrtsFilter(vec2 ipos, vec2 inputSizeDivOutputSize, vec2 rcpInputSize, float thin,
                float blur, float mask, vec4 tone) {
    vec2 pos = ipos * inputSizeDivOutputSize;

    // Snap to the centre of the first scanline and of the first of four
    // pixels.
    float y0 = floor(pos.y - 0.5) + 0.5;
    float x0 = floor(pos.x - 1.5) + 0.5;
    vec2 p = vec2(x0 * rcpInputSize.x, y0 * rcpInputSize.y);
    vec3 colA0 = CrtsFetch(p);
    p.x += rcpInputSize.x;
    vec3 colA1 = CrtsFetch(p);
    p.x += rcpInputSize.x;
    vec3 colA2 = CrtsFetch(p);
    p.x += rcpInputSize.x;
    vec3 colA3 = CrtsFetch(p);
    p.y += rcpInputSize.y;
    vec3 colB3 = CrtsFetch(p);
    p.x -= rcpInputSize.x;
    vec3 colB2 = CrtsFetch(p);
    p.x -= rcpInputSize.x;
    vec3 colB1 = CrtsFetch(p);
    p.x -= rcpInputSize.x;
    vec3 colB0 = CrtsFetch(p);

    // Vertical filter: the scanline intensity is a windowed cosine.
    float off = pos.y - y0;
    float pi2 = 6.28318530717958;
    float hlf = 0.5;
    float scanA = cos(min(0.5, off * thin) * pi2) * hlf + hlf;
    float scanB = cos(min(0.5, (-off) * thin + thin) * pi2) * hlf + hlf;

    // Horizontal filter: a gaussian.
    float off0 = pos.x - x0;
    float off1 = off0 - 1.0;
    float off2 = off0 - 2.0;
    float off3 = off0 - 3.0;
    float pix0 = exp2(blur * off0 * off0);
    float pix1 = exp2(blur * off1 * off1);
    float pix2 = exp2(blur * off2 * off2);
    float pix3 = exp2(blur * off3 * off3);
    float pixT = 1.0 / (pix0 + pix1 + pix2 + pix3);
    scanA *= pixT;
    scanB *= pixT;
    vec3 color = (colA0 * pix0 + colA1 * pix1 + colA2 * pix2 + colA3 * pix3) * scanA
               + (colB0 * pix0 + colB1 * pix1 + colB2 * pix2 + colB3 * pix3) * scanB;

    color *= CrtsMask(ipos + PictureOrigin, mask);

    // Tonal control, protected from a division by zero.
    float peak = max(1.0 / (256.0 * 65536.0), CrtsMax3F1(color.r, color.g, color.b));
    vec3 ratio = color * (1.0 / peak);
    peak = peak * (1.0 / (peak * tone.y + tone.z));
    return ratio * peak;
}

void main() {
    float mask = mask_stripe < 0.5 ? 1.0 : INPUT_MASK;
    vec3 color = CrtsFilter(vTexCoord * OutputSize.xy, SourceSize.xy * OutputSize.zw,
                            SourceSize.zw, INPUT_THIN, INPUT_BLUR, mask,
                            CrtsTone(1.0, 0.0, INPUT_THIN, mask));
    FragColor = vec4(ToSrgb(color), 1.0);
}
