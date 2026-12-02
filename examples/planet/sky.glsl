// examples/planet/main.glsl の Cubemap A。星雲と星の空をキューブマップに描く。
// 空は動かないので、最初のフレームだけ描き、後のフレームは前のフレームの自分を写す。
// @iChannel0 cubemapA filter=nearest

float hash(vec3 p) {
    p = fract(p * vec3(443.897, 441.423, 437.195));
    p += dot(p, p.yzx + 19.19);
    return fract((p.x + p.y) * p.z);
}

float noise(vec3 p) {
    vec3 i = floor(p), f = fract(p);
    vec3 u = f * f * (3.0 - 2.0 * f);
    return mix(mix(mix(hash(i), hash(i + vec3(1, 0, 0)), u.x),
                   mix(hash(i + vec3(0, 1, 0)), hash(i + vec3(1, 1, 0)), u.x), u.y),
               mix(mix(hash(i + vec3(0, 0, 1)), hash(i + vec3(1, 0, 1)), u.x),
                   mix(hash(i + vec3(0, 1, 1)), hash(i + vec3(1, 1, 1)), u.x), u.y), u.z);
}

float fbm(vec3 p) {
    float v = 0.0, a = 0.5;
    for (int i = 0; i < 6; i++) {
        v += a * noise(p);
        p = p * 2.03 + 7.1;
        a *= 0.5;
    }
    return v;
}

void mainCubemap(out vec4 fragColor, in vec2 fragCoord, in vec3 rayOri, in vec3 rayDir) {
    if (iFrame > 0) {
        fragColor = texture(iChannel0, rayDir);
        return;
    }
    vec3 d = normalize(rayDir);
    // 星雲: 2 色の雲を重ね、濃い所ほど明るくする。
    float n1 = fbm(d * 2.5);
    float n2 = fbm(d * 4.0 + 3.0);
    vec3 col = vec3(0.01, 0.01, 0.025);
    col += vec3(0.45, 0.15, 0.6) * pow(smoothstep(0.45, 0.8, n1), 2.0) * 0.8;
    col += vec3(0.1, 0.35, 0.7) * pow(smoothstep(0.5, 0.85, n2), 2.0) * 0.7;
    col += vec3(1.0, 0.5, 0.4) * pow(smoothstep(0.62, 0.9, n1 * n2 * 1.6), 3.0) * 0.6;
    // 星: 方向を細かい格子に分け、ところどころに点を置く。
    vec3 g = d * 300.0;
    float s = hash(floor(g));
    float dist = length(fract(g) - 0.5);
    col += vec3(0.85, 0.9, 1.0) * step(0.997, s) * smoothstep(0.5, 0.1, dist) * (0.5 + 2.0 * fract(s * 91.0));
    fragColor = vec4(col, 1.0);
}
