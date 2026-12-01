-- 壁紙の noise（#86）。計算は本体（src/lua_noise.rs）で行い、ffi の関数ポインターで呼ぶ。
--
-- 安全のための約束（prelude.lua と同じ）:
-- * ffi と関数ポインターは、このチャンクの引数（= upvalue）としてだけ持つ。
-- * このチャンクは空の環境で動かすので、グローバルを参照しない。
-- * 返す関数は数だけを返す（cdata を壁紙側に渡さない）。

local ffi, p1, p2, p3, p4, error, type, select = ...

local noise1 = ffi.cast("double (*)(double)", p1)
local noise2 = ffi.cast("double (*)(double, double)", p2)
local noise3 = ffi.cast("double (*)(double, double, double)", p3)
local noise4 = ffi.cast("double (*)(double, double, double, double)", p4)
ffi, p1, p2, p3, p4 = nil, nil, nil, nil, nil

local function num(v)
  if type(v) ~= "number" then
    error("noise: number expected, got " .. type(v), 3)
  end
end

-- 4 個より後ろの引数が、すべて nil でなければエラーにする（後ろに付いた nil は数えない）。
local function too_many(...)
  for i = 1, select("#", ...) do
    if select(i, ...) ~= nil then
      error("noise: too many arguments (max 4)", 3)
    end
  end
end

-- love.math.noise と同じ: 引数の数で次元を選ぶ。1・2 次元は simplex、3・4 次元は Perlin。値は 0〜1。
return function(x, y, z, w, ...)
  if w ~= nil then
    if select("#", ...) > 0 then too_many(...) end
    num(x) num(y) num(z) num(w)
    return noise4(x, y, z, w)
  elseif z ~= nil then
    num(x) num(y) num(z)
    return noise3(x, y, z)
  elseif y ~= nil then
    num(x) num(y)
    return noise2(x, y)
  end
  num(x)
  return noise1(x)
end
