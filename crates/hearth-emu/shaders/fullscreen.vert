#version 300 es
// A triangle that covers the viewport. The texture coordinate is 0..1 over
// the viewport, row 0 first: the rows of every texture the passes draw
// into keep the order of the core's frame, top row first.
out vec2 vTexCoord;

void main() {
    vec2 corner = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    vTexCoord = corner;
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}
