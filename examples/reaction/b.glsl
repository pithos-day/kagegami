// examples/reaction/main.glsl の Buffer B。このフレームの Buffer A から、もう 1 段進める。
// 2 つのバッファーで交互に進めて、1 フレームに 2 段進む。
// @iChannel0 bufferA filter=nearest
void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    fragColor = react(iChannel0, fragCoord);
}
