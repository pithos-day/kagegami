// PC で鳴っている音のスペクトルを、上下に広がる光の帯で、波形を細い線で描く壁紙。
// 音は iChannel0 のテクスチャーで読む（y = 0 の行がスペクトル、y = 1 の行が波形）。
// 音が鳴っていない間は、帯がゆっくり揺れる。
// @iChannel0 audio

float spectrum(float x) {
    // 低い音ほど広く取る（左端が 0Hz、右端が約 9kHz）。
    float f = pow(x, 1.6) * 0.75;
    return texture(iChannel0, vec2(f, 0.25)).r;
}

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = fragCoord / iResolution.xy;
    float y = (uv.y - 0.5) * 2.0;

    float bass = texture(iChannel0, vec2(0.01, 0.25)).r;
    vec3 col = mix(vec3(0.02, 0.02, 0.06), vec3(0.08, 0.03, 0.12), bass * (1.0 - abs(y)));

    // 横に少しぼかしたスペクトル
    float s = 0.0;
    for (int i = -3; i <= 3; i++) {
        s += spectrum(clamp(uv.x + float(i) * 0.002, 0.0, 1.0));
    }
    s /= 7.0;
    float idle = 0.06 + 0.04 * sin(uv.x * 12.0 + iTime * 1.2) * sin(uv.x * 5.0 - iTime * 0.7);
    float h = max(s * 0.8, idle) * (0.4 + 0.6 * sin(uv.x * 3.1416));

    vec3 tint = mix(vec3(0.2, 0.7, 1.0), vec3(1.0, 0.35, 0.7), uv.x);
    tint = mix(tint, vec3(0.65, 0.45, 1.0), smoothstep(0.3, 0.0, abs(uv.x - 0.5)) * 0.5);
    float d = abs(y) - h;
    // 帯の中は柔らかく、縁は明るく光らせる。
    col += tint * smoothstep(0.0, -h, d) * 0.35;
    col += tint * exp(-abs(d) * 120.0) * 0.9;
    col += tint * exp(-max(d, 0.0) * 12.0) * 0.12;

    // 波形の線（0.5 が振幅 0）
    float w = texture(iChannel0, vec2(uv.x, 0.75)).r - 128.0 / 255.0;
    col += vec3(0.9, 0.95, 1.0) * exp(-abs(y - w * 1.2) * 300.0) * 0.5;

    vec2 q = uv - 0.5;
    col *= 1.0 - 0.6 * dot(q, q);
    fragColor = vec4(col, 1.0);
}
