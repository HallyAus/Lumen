#version 330 core
in vec2 uv;
uniform sampler2D scene;
uniform sampler2D depthMap;
uniform vec2 viewportSize;
uniform float zoom;
layout(location=0) out vec4 colour;

// Opposite taps cancel a flat, sloping surface. A cavity has a positive
// depth difference on both sides. Fade distant occluders so a contour
// floating above another part does not leave a dark outline.
float cavity(vec2 direction, float radius, float z, float depthScale) {
    vec2 stepUV = direction*radius / viewportSize;
    vec2 samples = vec2(texture(depthMap,uv + stepUV).r,
                        texture(depthMap,uv - stepUV).r);
    vec2 delta = (vec2(z)-samples)*depthScale / radius;
    delta = mix(delta, vec2(0.0), step(vec2(0.9999), samples));
    float amount = max(delta.x + delta.y - 0.12, 0.0);
    return smoothstep(0.0, 1.9, amount) * (1.0-smoothstep(4.0,17.0,amount));
}

vec4 filterLargeTarget(vec4 centre) {
    vec2 d = 1.0 / viewportSize;
    vec4 west = texture(scene, uv-vec2(d.x,0.0));
    vec4 east = texture(scene, uv+vec2(d.x,0.0));
    vec4 south = texture(scene, uv-vec2(0.0,d.y));
    vec4 north = texture(scene, uv+vec2(0.0,d.y));
    vec2 gradient = vec2(length(east-west),length(north-south));
    if (max(gradient.x,gradient.y)<0.15) return centre;
    vec2 axis = normalize(vec2(-gradient.y,gradient.x))*d;
    vec4 softened = 0.5*(texture(scene,uv+0.5*axis)+texture(scene,uv-0.5*axis));
    return mix(centre,softened,0.37);
}

void main() {
    // A bilinear fetch at each 2 by 2 sample centre integrates the four
    // premultiplied samples, including subpixel edges and tiny holes.
    vec4 c = texture(scene,uv);
    if (textureSize(scene,0).x == int(viewportSize.x)) c = filterLargeTarget(c);
    if (c.a > 0.99) {
        float z = texture(depthMap,uv).r;
        float scale = min(viewportSize.x,viewportSize.y)*zoom;
        float r = clamp(scale*0.008,3.0,15.0);
        float nearAO = cavity(vec2(1,0),1.5,z,scale)+cavity(vec2(0,1),1.5,z,scale);
        float midAO = cavity(vec2(0.707,0.707),r,z,scale)+cavity(vec2(-0.707,0.707),r,z,scale);
        float farAO = cavity(vec2(0.924,0.383),r*2.6,z,scale)+cavity(vec2(-0.383,0.924),r*2.6,z,scale);
        c.rgb *= 1.0 - 0.066*nearAO - 0.063*midAO - 0.042*farAO;
    }
    colour = c;
}
