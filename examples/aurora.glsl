// 山の向こうにオーロラが揺れ、湖に映る壁紙。画像もバッファーも使わない、1 つのファイルの例。
// 使う uniform は iResolution・iTime・iMouse だけ。ドラッグすると見る向きが左右に変わる。

float hash(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

float noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1, 0)), u.x),
               mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), u.x), u.y);
}

float fbm(vec2 p) {
    float v = 0.0, a = 0.5;
    for (int i = 0; i < 3; i++) {
        v += a * noise(p);
        p = mat2(1.6, 1.2, -1.2, 1.6) * p;
        a *= 0.5;
    }
    return v;
}

// 上向きの視線 rd で見たオーロラ。高さの違う薄い層を layers 枚重ね、層ごとに帯の形を少しずつずらす。
vec3 aurora(vec3 rd, int layers) {
    vec3 col = vec3(0.0);
    if (rd.y < 0.01) return col;
    float t = iTime * 0.04;
    for (int i = 0; i < layers; i++) {
        float f = float(i) / float(layers);
        float h = 1.0 + f * 0.9;
        vec2 p = rd.xz * (h / rd.y);
        // 横に流れる帯。fbm の値が 0.5 に近い所だけ光る。
        float n = fbm(vec2(p.x * 0.35 + t, p.y * 0.12 - t * 0.5) + f * 0.2);
        float band = exp(-abs(n - 0.5) * 28.0) * smoothstep(0.0, 0.15, f) * (1.0 - f);
        vec3 c = mix(vec3(0.15, 1.0, 0.6), vec3(0.6, 0.25, 1.0), smoothstep(0.2, 0.9, f));
        col += c * band * 4.0 / float(layers);
    }
    return col * smoothstep(0.0, 0.2, rd.y);
}

vec3 sky(vec3 rd, int layers) {
    vec3 col = mix(vec3(0.02, 0.04, 0.09), vec3(0.0, 0.005, 0.02), clamp(rd.y * 1.5, 0.0, 1.0));
    // 星
    vec2 s = rd.xz / (rd.y + 0.3) * 260.0;
    float star = hash(floor(s));
    float tw = 0.6 + 0.4 * sin(iTime * 2.0 + star * 50.0);
    col += vec3(0.9, 0.95, 1.0) * step(0.996, star) * tw * smoothstep(0.05, 0.3, rd.y)
           * smoothstep(0.35, 0.0, length(fract(s) - 0.5));
    return col + aurora(rd, layers);
}

// 方角 x（ラジアン）の山の高さ（視線の y）。
float ridge(float x) {
    return 0.03 + 0.1 * fbm(vec2(x * 1.3, 0.5)) + 0.04 * fbm(vec2(x * 5.0, 3.0));
}

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = (fragCoord - 0.5 * iResolution.xy) / iResolution.y;
    // ドラッグで向きを変える。一度も押していなければ iMouse は 0。
    float yaw = iMouse.z != 0.0 || iMouse.x != 0.0 ? (iMouse.x / iResolution.x - 0.5) * 1.5 : 0.0;
    yaw += sin(iTime * 0.02) * 0.2;
    vec3 rd = normalize(vec3(uv.x, uv.y + 0.18, 1.0));
    float c = cos(yaw), s = sin(yaw);
    rd.xz = mat2(c, -s, s, c) * rd.xz;

    float az = atan(rd.x, rd.z);
    float horizon = 0.0;
    vec3 col;
    if (rd.y > horizon) {
        col = rd.y < ridge(az) ? vec3(0.005, 0.01, 0.02) : sky(rd, 24);
    } else {
        // 湖: 上下に反転した空を、さざ波で揺らして暗く映す。
        vec3 r = vec3(rd.x, -rd.y, rd.z);
        float wave = noise(vec2(rd.x / rd.y * 8.0, 1.0 / rd.y * 6.0 + iTime * 0.5));
        r.x += (wave - 0.5) * 0.02 * -rd.y;
        col = r.y < ridge(atan(r.x, r.z)) ? vec3(0.003, 0.006, 0.012) : sky(r, 12) * 0.45;
        col += vec3(0.01, 0.02, 0.03) * (1.0 + rd.y * 4.0);
    }
    // ビネット
    col *= 1.0 - 0.35 * dot(uv, uv);
    fragColor = vec4(pow(col, vec3(0.85)), 1.0);
}
