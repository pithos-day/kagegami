// 星雲を背に、輪のある惑星がゆっくり回る壁紙。ドラッグで見る向きを変えられる。
// 星雲の空は Cubemap A（sky.glsl）に描き、ここでは背景と、惑星を照らす周りの光に使う。
// @cubemapA sky.glsl
// @iChannel0 cubemapA filter=linear

const float PI = 3.14159265;
const vec3 SUN = vec3(0.8, 0.35, -0.5);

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

// 惑星の表面の色（p は惑星の座標の単位ベクトル）。緯度に沿った縞を、雲の渦で乱す。
vec3 surface(vec3 p) {
    float warp = noise(p * 4.0) + 0.5 * noise(p * 9.0);
    float band = sin(p.y * 14.0 + warp * 2.5);
    vec3 a = vec3(0.95, 0.75, 0.6), b = vec3(0.75, 0.45, 0.5), c = vec3(0.35, 0.3, 0.55);
    return mix(mix(c, b, smoothstep(-1.0, 0.2, band)), a, smoothstep(0.4, 1.0, band));
}

mat3 rotY(float a) {
    float c = cos(a), s = sin(a);
    return mat3(c, 0, -s, 0, 1, 0, s, 0, c);
}

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = (fragCoord - 0.5 * iResolution.xy) / iResolution.y;
    // ドラッグで向きを変える。一度も押していなければ iMouse は 0。
    vec2 m = iMouse.xy == vec2(0.0) ? vec2(0.0) : (iMouse.xy / iResolution.xy - 0.5) * vec2(PI, 1.0);
    float yaw = m.x + iTime * 0.01;
    float pitch = -0.32 + m.y;
    vec3 dir = vec3(sin(yaw) * cos(pitch), sin(pitch), cos(yaw) * cos(pitch));
    vec3 ro = -dir * 5.0;
    vec3 right = normalize(cross(vec3(0.0, 1.0, 0.0), dir));
    vec3 up = cross(dir, right);
    // 惑星を画面の右寄りに置く。
    vec3 rd = normalize(dir * 1.4 + (uv.x - 0.25) * right + uv.y * up);
    vec3 sun = normalize(SUN);

    vec3 col = texture(iChannel0, rd).rgb;

    // 輪（傾いた平面の上の円環）
    vec3 rn = normalize(vec3(0.3, 1.0, -0.45));
    float tr = -dot(ro, rn) / dot(rd, rn);
    vec3 rp = ro + rd * tr;
    float rr = length(rp);
    float ring = tr > 0.0 ? smoothstep(1.45, 1.5, rr) * smoothstep(2.4, 2.3, rr) : 0.0;
    ring *= max(0.35 + 0.3 * sin(rr * 70.0) + 0.25 * sin(rr * 23.0 + 1.0) + 0.1 * sin(rr * 160.0), 0.0);

    // 惑星（半径 1 の球）
    float b = dot(ro, rd);
    float h = b * b - dot(ro, ro) + 1.0;
    float tp = h > 0.0 ? -b - sqrt(h) : 1e9;
    // 輪の惑星の影
    float shadow = 1.0;
    if (ring > 0.0) {
        float sb = dot(rp, sun);
        if (sb < 0.0 && dot(rp, rp) - sb * sb < 1.0) shadow = 0.15;
    }
    vec3 ringCol = vec3(0.9, 0.8, 0.75) * ring * (0.15 + 0.85 * shadow);
    if (tr < tp) col = mix(col, ringCol, ring * 0.75);
    if (h > 0.0) {
        vec3 p = ro + rd * tp;
        vec3 n = normalize(p);
        float diff = max(dot(n, sun), 0.0);
        // 輪の影
        float ts = -dot(p, rn) / dot(sun, rn);
        float rs = length(p + sun * ts);
        float rshade = ts > 0.0 ? 1.0 - 0.6 * smoothstep(1.45, 1.5, rs) * smoothstep(2.4, 2.3, rs) : 1.0;
        vec3 base = surface(rotY(iTime * 0.03) * n);
        vec3 amb = texture(iChannel0, n).rgb * 0.3;
        vec3 lit = base * (diff * rshade + amb);
        // 大気の縁の光
        float rim = pow(1.0 - max(dot(-rd, n), 0.0), 3.0);
        lit += vec3(0.5, 0.6, 1.0) * rim * (0.2 + 0.8 * smoothstep(-0.3, 0.6, dot(n, sun)));
        col = lit;
        if (tr < tp) col = mix(col, ringCol, ring * 0.75);
    }
    vec2 q = fragCoord / iResolution.xy - 0.5;
    col *= 1.0 - 0.4 * dot(q, q);
    fragColor = vec4(pow(col, vec3(0.9)), 1.0);
}
