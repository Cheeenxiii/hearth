#version 300 es
// What every pass of the original screen is given, and gives.
precision highp float;
precision highp int;
precision highp sampler2D;

// Width, height and their inverses, in pixels.
uniform vec4 SourceSize;   // the pass's first input
uniform vec4 OriginalSize; // the game's frame
uniform vec4 OutputSize;   // the pass's target

in vec2 vTexCoord;
out vec4 FragColor;
