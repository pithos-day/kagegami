// パノラマの景色（iChannel0 のキューブマップ）の中に、鏡とガラスの玉が浮かぶ壁紙。
// 玉は周りの景色と、ほかの玉を映す。ドラッグで見る向きを変えられる。
// images/aero-meadow.jpg は Blender（Cycles）で描いた 2:1 の正距円筒図法の画像。
// 好きなパノラマに差し替えてよい。
// @iChannel0 images/aero-meadow.jpg type=cubemap

const int BALLS = 6;
const float PI = 3.14159265;

// i 番目の玉の中心（xyz）と半径（w）。ゆっくり回りながら上下に揺れる。
vec4 ball(int i) {
    float f = float(i);
    float a = iTime * 0.12 + f * 2.0 * PI / float(BALLS);
    float r = 2.2 + 0.6 * sin(f * 1.7);
    vec3 c = vec3(cos(a) * r, 0.4 * sin(iTime * 0.5 + f * 1.3) + 0.3 * sin(f * 2.3), sin(a) * r);
    return vec4(c, 0.55 + 0.3 * fract(f * 0.618));
}

// 光線 (ro, rd) が当たる最も近い玉。当たらなければ -1。t に距離を入れる。
int hit(vec3 ro, vec3 rd, out float t) {
    int found = -1;
    t = 1e9;
    for (int i = 0; i < BALLS; i++) {
        vec4 b = ball(i);
        vec3 oc = ro - b.xyz;
        float bb = dot(oc, rd);
        float c = dot(oc, oc) - b.w * b.w;
        float h = bb * bb - c;
        if (h < 0.0) continue;
        float d = -bb - sqrt(h);
        if (d > 1e-3 && d < t) {
            t = d;
            found = i;
        }
    }
    return found;
}

vec3 env(vec3 d) {
    return texture(iChannel0, d).rgb;
}

// 玉ごとの色。偶数は鏡、奇数は色の付いたガラス。
vec3 tint(int i) {
    float f = float(i);
    return 0.88 + 0.12 * cos(2.0 * PI * (f * 0.29 + vec3(0.0, 0.33, 0.67)));
}

vec3 shade(vec3 ro, vec3 rd) {
    float t;
    int i = hit(ro, rd, t);
    if (i < 0) return env(rd);
    vec4 b = ball(i);
    vec3 p = ro + rd * t;
    vec3 n = normalize(p - b.xyz);
    float fres = pow(1.0 - max(dot(-rd, n), 0.0), 4.0);
    vec3 r = reflect(rd, n);
    // 反射した光線がほかの玉に当たれば、その玉の表面の景色を映す（1 回だけ）。
    float t2;
    int j = hit(p, r, t2);
    vec3 refl;
    if (j >= 0) {
        vec3 p2 = p + r * t2;
        vec3 n2 = normalize(p2 - ball(j).xyz);
        refl = env(reflect(r, n2)) * tint(j) * 0.9;
    } else {
        refl = env(r);
    }
    if (i % 2 == 0) {
        return refl * tint(i) * (0.85 + 0.15 * fres);
    }
    // ガラス: 曲がって透けた景色に色を付け、縁ほど反射を強くする。
    vec3 inside = env(refract(rd, n, 0.75)) * tint(i) * vec3(0.9, 0.97, 1.05);
    return mix(inside, refl, 0.12 + 0.88 * fres) + pow(max(dot(r, normalize(vec3(-0.6, 0.6, -0.5))), 0.0), 60.0);
}

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = (fragCoord - 0.5 * iResolution.xy) / iResolution.y;
    // ドラッグで向きを変える。一度も押していなければ iMouse は 0。
    vec2 m = iMouse.xy == vec2(0.0) ? vec2(0.0) : (iMouse.xy / iResolution.xy - 0.5) * vec2(2.0 * PI, 1.2);
    float yaw = m.x + sin(iTime * 0.05) * 0.3;
    float pitch = clamp(0.08 + m.y, -0.6, 0.9);
    vec3 dir = vec3(sin(yaw) * cos(pitch), sin(pitch), -cos(yaw) * cos(pitch));
    vec3 ro = -dir * 7.5;
    vec3 right = normalize(cross(dir, vec3(0.0, 1.0, 0.0)));
    vec3 up = cross(right, dir);
    vec3 rd = normalize(dir * 0.9 + uv.x * right + uv.y * up);

    vec3 col = shade(ro, rd);
    vec2 q = fragCoord / iResolution.xy - 0.5;
    col *= 1.0 - 0.4 * dot(q, q);
    fragColor = vec4(col, 1.0);
}
