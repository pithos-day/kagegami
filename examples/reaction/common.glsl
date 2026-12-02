// examples/reaction/main.glsl の Common。Buffer A（a.glsl）・Buffer B（b.glsl）・Image の先頭に入る。
// Gray-Scott の反応拡散。r に物質 U、g に物質 V の濃さを入れる。

// 画面の左右で、模様の出方（feed と kill）を少しずつ変える。
vec2 params(vec2 uv) {
    float feed = mix(0.030, 0.046, uv.y);
    float kill = mix(0.059, 0.0635, uv.x);
    return vec2(feed, kill);
}

float rand(vec2 p) {
    return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

// 前の状態 ch から 1 段進める。最初の数フレームは種をまく。ドラッグした所には V を足す。
vec4 react(sampler2D ch, vec2 fragCoord) {
    ivec2 size = ivec2(iResolution.xy);
    ivec2 p = ivec2(fragCoord);
    if (iFrame < 2) {
        // 画面に散らばる種
        vec2 cell = floor(fragCoord / 40.0);
        float r = rand(cell);
        vec2 c = (cell + 0.5) * 40.0;
        float seed = r > 0.82 && length(fragCoord - c) < 6.0 ? 1.0 : 0.0;
        return vec4(1.0, seed, 0.0, 1.0);
    }
    // 3×3 のラプラシアン（端はつながっている）
    vec2 lap = vec2(0.0);
    vec2 here = texelFetch(ch, p, 0).rg;
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
            float w = x == 0 && y == 0 ? -1.0 : (x == 0 || y == 0 ? 0.2 : 0.05);
            ivec2 q = (p + ivec2(x, y) + size) % size;
            lap += w * texelFetch(ch, q, 0).rg;
        }
    }
    vec2 fk = params(fragCoord / iResolution.xy);
    float u = here.r, v = here.g;
    float uvv = u * v * v;
    u += 1.0 * lap.r - uvv + fk.x * (1.0 - u);
    v += 0.5 * lap.g + uvv - (fk.x + fk.y) * v;
    if (iMouse.z > 0.0 && length(fragCoord - iMouse.xy) < 12.0) v = 0.9;
    return vec4(clamp(u, 0.0, 1.0), clamp(v, 0.0, 1.0), 0.0, 1.0);
}
