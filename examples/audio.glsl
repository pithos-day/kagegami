// @iChannel0 audio
// PC で鳴っている音の例。下にスペクトルの棒、真ん中に波形の線を描く。
// y = 0.25 の行がスペクトル（0〜12kHz）、y = 0.75 の行が波形（直近の 512 サンプル）。
void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = fragCoord / iResolution.xy;
    // 低い音を広く見せるため、横軸を 2 乗で縮める。
    float f = uv.x * uv.x;
    float level = texture(iChannel0, vec2(f, 0.25)).x;
    float bars = step(uv.y, level * 0.8) * step(0.2, fract(uv.x * 96.0));
    float wave = texture(iChannel0, vec2(uv.x, 0.75)).x;
    float line = smoothstep(3.0 / iResolution.y, 0.0, abs(uv.y - wave));
    vec3 bg = vec3(0.02, 0.03, 0.05);
    vec3 barColor = mix(vec3(0.2, 0.5, 1.0), vec3(1.0, 0.4, 0.6), uv.y / 0.8);
    vec3 col = bg + bars * barColor * (0.4 + 0.6 * level) + line * vec3(0.9, 1.0, 0.8);
    fragColor = vec4(col, 1.0);
}
