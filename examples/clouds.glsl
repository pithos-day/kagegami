// 夕焼けの雲海の上を、ゆっくり進んでいく壁紙。雲は 3D ノイズ（iChannel0）を重ねた密度を
// 光線に沿ってたどって描く。ドラッグすると見る向きが変わる。
// @iChannel0 noise3d-grey filter=linear

const int STEPS = 40;
const vec3 SUN = vec3(0.0, 0.12, 1.0);

// 3D ノイズを 4 段重ねた値（0〜1）。
float fbm(vec3 p) {
    float v = 0.0, a = 0.5;
    for (int i = 0; i < 4; i++) {
        v += a * texture(iChannel0, p / 32.0).r;
        p = p * 2.02 + vec3(0.3, 0.7, 0.1);
        a *= 0.5;
    }
    return v;
}

// 高さ y の雲の濃さ。雲は y が 0〜1.2 の層にあり、上ほど薄く切れる。
float density(vec3 p) {
    float layer = smoothstep(0.0, 0.3, p.y) * smoothstep(1.2, 0.5, p.y);
    float n = fbm(p * vec3(0.9, 1.4, 0.9) + vec3(iTime * 0.05, 0.0, 0.0));
    return clamp((n - 0.62 + 0.3 * layer) * 9.0 * layer, 0.0, 1.0);
}

vec3 sky(vec3 rd, vec3 sun) {
    float h = max(rd.y, 0.0);
    vec3 col = mix(vec3(1.0, 0.55, 0.35), vec3(0.25, 0.3, 0.6), pow(h, 0.5));
    col = mix(col, vec3(0.08, 0.1, 0.25), smoothstep(0.3, 0.9, h));
    float s = max(dot(rd, sun), 0.0);
    col += vec3(1.0, 0.6, 0.3) * pow(s, 8.0) * 0.4 + vec3(1.0, 0.75, 0.5) * pow(s, 120.0) * 0.6
           + vec3(1.0, 0.95, 0.8) * smoothstep(0.9993, 0.9996, s) * 2.0;
    return col;
}

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = (fragCoord - 0.5 * iResolution.xy) / iResolution.y;
    // ドラッグで向きを変える。一度も押していなければ iMouse は 0。
    vec2 m = iMouse.xy == vec2(0.0) ? vec2(0.0) : (iMouse.xy / iResolution.xy - 0.5) * vec2(2.0, 0.6);
    float yaw = m.x, pitch = 0.02 + m.y;
    vec3 dir = vec3(sin(yaw) * cos(pitch), sin(pitch), cos(yaw) * cos(pitch));
    vec3 right = normalize(cross(vec3(0.0, 1.0, 0.0), dir));
    vec3 up = cross(dir, right);
    vec3 rd = normalize(dir * 1.2 + uv.x * right + uv.y * up);
    vec3 ro = vec3(0.0, 1.6, iTime * 0.4);
    vec3 sun = normalize(SUN);

    vec3 col = sky(rd, sun);
    // 雲の層（y が 0〜1.2）に入ってから出るまでをたどる。
    if (rd.y < 0.0) {
        float t0 = (1.2 - ro.y) / rd.y;
        float t1 = min((0.0 - ro.y) / rd.y, 40.0);
        float dt = (t1 - t0) / float(STEPS);
        // 縞が出ないように、始まりを画素ごとにずらす。
        float t = t0 + dt * fract(sin(dot(fragCoord, vec2(12.9898, 78.233))) * 43758.5453);
        vec3 acc = vec3(0.0);
        float trans = 1.0;
        for (int i = 0; i < STEPS; i++) {
            vec3 p = ro + rd * t;
            float d = density(p);
            if (d > 0.01) {
                // 太陽の方へ少し進んだ所の濃さで、陰を付ける。
                float shade = exp(-density(p + sun * 0.2) * 3.0);
                vec3 lit = mix(vec3(0.25, 0.22, 0.4), vec3(1.0, 0.7, 0.5), shade);
                lit = mix(lit, vec3(0.5, 0.45, 0.65), clamp(1.0 - p.y, 0.0, 1.0) * 0.5);
                float a = min(d * dt * 3.0, 1.0);
                acc += lit * a * trans;
                trans *= 1.0 - a;
                if (trans < 0.02) break;
            }
            t += dt;
        }
        // 遠くの雲は空の色に溶かす。
        float fog = 1.0 - exp(-t0 * 0.04);
        vec3 haze = sky(vec3(rd.x, 0.02, rd.z), sun);
        col = mix(acc + trans * vec3(0.3, 0.28, 0.45), haze, fog);
    }
    vec2 q = fragCoord / iResolution.xy - 0.5;
    col *= 1.0 - 0.35 * dot(q, q);
    fragColor = vec4(pow(col, vec3(0.95)), 1.0);
}
