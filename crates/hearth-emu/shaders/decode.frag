// Reads the pixels of the core's frame under this pixel of the target, in
// whichever format the core draws, as colour. The target has a row for each
// line of the screen, which is the mean of the frame's rows for it: two when
// the console interlaces. `texel` is defined before.
void main() {
    ivec2 pixel = ivec2(gl_FragCoord.xy);
    int rows = int(SourceSize.y) / int(OutputSize.y);
    vec3 sum = vec3(0.0);
    for (int row = 0; row < rows; row++) {
        sum += texel(ivec2(pixel.x, pixel.y * rows + row));
    }
    FragColor = vec4(sum / float(rows), 1.0);
}
