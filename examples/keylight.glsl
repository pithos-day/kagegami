// A〜Z のキーに 1 本ずつ光の柱が並ぶ壁紙。キーを押すたびに柱が点いたり消えたりし、
// 押している間は柱が強く光る。点いている柱がないときは、すべての柱がうっすら光る。
// キーボードの入力は iChannel0 のテクスチャーで読む（1 行目が押している間、3 行目が押すたびに切り替わる値）。
// キーが届くのは、壁紙にキーボードのフォーカスがあるとき（壁紙をクリックしたときなど）だけ。
// @iChannel0 keyboard

const int KEYS = 26;

float key(int code, int row) {
    return texelFetch(iChannel0, ivec2(code, row), 0).r;
}

vec3 hue(float h) {
    return 0.55 + 0.45 * cos(6.2831 * (h + vec3(0.0, 0.33, 0.67)));
}

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = fragCoord / iResolution.xy;
    float aspect = iResolution.x / iResolution.y;

    // 点いている柱の数
    float any = 0.0;
    for (int i = 0; i < KEYS; i++) any += key(65 + i, 2);

    vec3 col = mix(vec3(0.02, 0.02, 0.05), vec3(0.05, 0.03, 0.1), uv.y);
    // 床の反射の境目
    float floorY = 0.22;
    bool below = uv.y < floorY;
    float y = below ? floorY + (floorY - uv.y) * 1.8 : uv.y;

    for (int i = 0; i < KEYS; i++) {
        float f = (float(i) + 0.5) / float(KEYS);
        float x = 0.06 + 0.88 * f;
        float on = key(65 + i, 2);
        float held = key(65 + i, 0);
        // 何も点いていないときは、時間とともに順に呼吸するように光る。
        float idle = any == 0.0 ? 0.25 + 0.2 * sin(iTime * 1.3 - f * 9.0) : 0.04;
        float power = max(on, idle) + held * 1.5;
        float dx = (uv.x - x) * aspect;
        float beam = exp(-abs(dx) * 220.0) + 0.25 * exp(-abs(dx) * 30.0);
        // 柱は床から上へ、上ほど細く薄くなる。
        float fade = smoothstep(1.0, floorY, y) * smoothstep(floorY - 0.01, floorY + 0.02, y);
        col += hue(f * 0.8 + 0.55) * beam * fade * power;
        // 柱の根元の光だまり
        vec2 d = vec2(dx, (uv.y - floorY) * 3.0);
        col += hue(f * 0.8 + 0.55) * exp(-dot(d, d) * 600.0) * power * 0.6;
    }
    if (below) col *= 0.35;
    // 床の線
    col += vec3(0.3, 0.35, 0.6) * exp(-abs(uv.y - floorY) * 400.0) * 0.4;
    vec2 q = uv - 0.5;
    col *= 1.0 - 0.5 * dot(q, q);
    fragColor = vec4(1.0 - exp(-col * 1.4), 1.0);
}
