#version 330 core
layout(location=0) in vec3 position;
layout(location=1) in vec4 normal;
uniform mat3 rotation;
uniform vec4 projection;
out vec3 viewNormal;
out vec3 viewPosition;

void main() {
    viewNormal = rotation * normal.xyz;
    viewPosition = rotation * position;
    // The loader fits every vertex into the unit sphere. Panning and
    // magnification affect only XY. The nearest surface has the smallest Z.
    gl_Position = vec4(viewPosition.xy * projection.xy + projection.zw,
                       -0.96 * viewPosition.z, 1.0);
}
