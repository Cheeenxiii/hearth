// Reads the pixel of the core's frame under this pixel of the target, in
// whichever format the core draws, as colour. `texel` is defined before.
void main() {
    FragColor = vec4(texel(ivec2(gl_FragCoord.xy)), 1.0);
}
