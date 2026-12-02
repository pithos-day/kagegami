// examples/reaction/main.glsl の Buffer A。Buffer B の前のフレームから 1 段進める。
// @iChannel0 bufferB filter=nearest
void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    fragColor = react(iChannel0, fragCoord);
}
