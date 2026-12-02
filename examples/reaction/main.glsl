// 珊瑚や斑点のような模様が、ひとりでに育っていく壁紙（Gray-Scott の反応拡散）。
// ドラッグした所に種をまける。画面の場所によって、育つ模様の形が変わる。
// Buffer A（a.glsl）と Buffer B（b.glsl）が交互に模様を進め、ここでは色と陰影を付けて表示する。
// 進め方は common.glsl にまとめてある。
// @bufferA a.glsl
// @bufferB b.glsl
// @common common.glsl
// @iChannel0 bufferB filter=linear
void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = fragCoord / iResolution.xy;
    vec2 px = 1.0 / iResolution.xy;
    float v = texture(iChannel0, uv).g;
    // V の濃さの傾きから、盛り上がった面のような陰影を付ける。
    float dx = texture(iChannel0, uv + vec2(px.x, 0.0)).g - texture(iChannel0, uv - vec2(px.x, 0.0)).g;
    float dy = texture(iChannel0, uv + vec2(0.0, px.y)).g - texture(iChannel0, uv - vec2(0.0, px.y)).g;
    vec3 n = normalize(vec3(-dx, -dy, 0.04));
    float light = clamp(dot(n, normalize(vec3(-0.5, 0.6, 0.6))), 0.0, 1.0);

    float k = smoothstep(0.1, 0.35, v);
    vec3 base = mix(vec3(0.03, 0.03, 0.08), vec3(0.1, 0.06, 0.2), uv.y);
    vec3 coral = mix(vec3(0.95, 0.35, 0.55), vec3(0.35, 0.65, 1.0), uv.x);
    vec3 col = mix(base, coral * (0.45 + 0.75 * light), k);
    col += pow(light, 24.0) * k * 0.35;
    vec2 q = uv - 0.5;
    col *= 1.0 - 0.6 * dot(q, q);
    fragColor = vec4(col, 1.0);
}
