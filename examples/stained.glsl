// 画像（iChannel0）を、ゆっくり動くステンドグラス越しに見る壁紙。ガラスの欠片ごとに
// 画像が少しずれて映り、色が付く。ドラッグした位置の近くの欠片は透明になる。
// images/topo.jpg は等高線の画像（numpy で作ったもの）。好きな画像に差し替えてよい。
// @iChannel0 images/topo.jpg wrap=clamp

vec2 hash2(vec2 p) {
    p = vec2(dot(p, vec2(127.1, 311.7)), dot(p, vec2(269.5, 183.3)));
    return fract(sin(p) * 43758.5453);
}

// 格子 g の欠片の中心（ゆっくり動く）。
vec2 site(vec2 g, vec2 h) {
    return g + 0.5 + 0.4 * sin(iTime * 0.15 + 6.2831 * h);
}

// 画像の縦横比を保ったまま、画面いっぱいに広げたときの uv。
vec2 cover(vec2 fragCoord) {
    vec2 img = iChannelResolution[0].xy;
    float s = max(iResolution.x / img.x, iResolution.y / img.y);
    return (fragCoord - 0.5 * iResolution.xy) / (img * s) + 0.5;
}

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    float scale = 5.0;
    vec2 p = fragCoord / iResolution.y * scale;

    // ボロノイ: いちばん近い点（欠片の中心）を探し、次に隣の欠片との境目までの距離を測る。
    vec2 cell = floor(p);
    float best = 8.0;
    vec2 center, id;
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
            vec2 g = cell + vec2(x, y);
            vec2 h = hash2(g);
            vec2 c = site(g, h);
            float d = dot(p - c, p - c);
            if (d < best) {
                best = d;
                center = c;
                id = h;
            }
        }
    }
    float edge = 8.0;
    for (int y = -2; y <= 2; y++) {
        for (int x = -2; x <= 2; x++) {
            vec2 g = cell + vec2(x, y);
            vec2 c = site(g, hash2(g));
            vec2 d = c - center;
            if (dot(d, d) > 1e-5) {
                edge = min(edge, dot(0.5 * (center + c) - p, normalize(d)));
            }
        }
    }

    // ドラッグした位置（iMouse.xy）の近くの欠片ほど透明に（一度も押していなければ iMouse は 0）。
    vec2 cfrag = center / scale * iResolution.y;
    float clear = iMouse.xy == vec2(0.0) ? 0.0 : smoothstep(0.3, 0.0, length(cfrag - iMouse.xy) / iResolution.y);

    // 欠片ごとに、中心からの向きに画像をずらす（レンズのように）。
    vec2 uv = cover(fragCoord);
    vec2 off = (p - center) / scale * (0.25 + 0.2 * id.x) * (1.0 - clear);
    vec3 img = texture(iChannel0, uv - off).rgb;

    // 欠片の色: 紫・桃色・水色・藍色から欠片ごとに選ぶ。
    int k = int(id.y * 4.0);
    vec3 tint = k == 0 ? vec3(0.6, 0.4, 1.0) : k == 1 ? vec3(1.0, 0.45, 0.75)
              : k == 2 ? vec3(0.35, 0.8, 1.0) : vec3(0.35, 0.4, 1.0);
    vec3 glass = mix(img * (0.6 + 1.6 * tint) + tint * 0.05, img * 1.5, clear);
    // 光が斜めに差す
    float light = 0.5 + 0.5 * sin((fragCoord.x + fragCoord.y) / iResolution.y * 2.0 - iTime * 0.3);
    glass *= 0.8 + 0.4 * light * (0.5 + id.x);
    // 縁の鉛の線と、縁の内側のハイライト
    float px = scale / iResolution.y;
    float lead = smoothstep(0.016, 0.016 + 1.5 * px, edge);
    float bevel = smoothstep(0.1, 0.03, edge) * lead;
    vec3 col = glass * lead + bevel * tint * 0.12 * (1.0 - clear);
    col = mix(vec3(0.01, 0.01, 0.02), col, lead);

    vec2 q = fragCoord / iResolution.xy - 0.5;
    col *= 1.0 - 0.5 * dot(q, q);
    fragColor = vec4(col, 1.0);
}
