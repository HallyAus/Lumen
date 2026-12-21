#version 330 core
in vec3 viewNormal;
in vec3 viewPosition;
layout(location=0) out vec4 colour;

void main() {
    // Two sided material keeps open shells and reversed triangles visible.
    vec3 n = normalize(viewNormal);
    if (n.z < 0.0) n = -n;
    vec3 r = reflect(vec3(0.0, 0.0, -1.0), n);
    vec3 key = normalize(vec3(-0.56, 0.78, 0.54));
    vec3 fill = normalize(vec3(0.75, 0.18, 0.43));
    float direct = max(0.0, dot(n, key));
    float bounce = max(0.0, dot(n, fill));
    float sky = 0.5 + 0.5*n.y;
    float light = 0.05 + 0.25*sky + 0.53*direct + 0.19*bounce;
    // Soft boxes reflected in a satin blue grey finish. The scene target
    // uses the same display space as the egui framebuffer.
    vec3 metal = mix(vec3(0.155,0.194,0.237), vec3(0.72,0.79,0.85), light);
    float strip = exp(-11.0*pow(abs(r.x+0.43),2.0)-2.5*pow(abs(r.y-0.65),2.0));
    float shoulder = exp(-28.0*pow(abs(r.x-0.82),2.0)-3.5*pow(abs(r.y-0.22),2.0));
    float rim = pow(max(0.0, 1.0-n.z), 3.0);
    metal += vec3(0.13,0.127,0.122)*strip + vec3(0.11,0.118,0.134)*shoulder;
    metal += 0.065*rim + 0.026*viewPosition.y + 0.033*viewPosition.z;
    colour = vec4(clamp(metal, vec3(0.12), vec3(0.925)), 1.0);
}
