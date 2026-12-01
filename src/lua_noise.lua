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

-- 数でない最初の引数を見つけてエラーにする（遅い道。速い道は下の関数の中で type を直接比べる）。
local function bad(x, y, z, w, n)
  local args = { x, y, z, w }
  for i = 1, n do
    if type(args[i]) ~= "number" then
      error("noise: number expected, got " .. type(args[i]), 3)
    end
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
-- 引数を確かめる関数を何度も呼ぶと、トレースが長くなって遅くなるので、type を直接比べる。
return function(x, y, z, w, ...)
  local tx = type(x) ~= "number"
  if w ~= nil then
    if select("#", ...) > 0 then too_many(...) end
    if tx or type(y) ~= "number" or type(z) ~= "number" or type(w) ~= "number" then
      bad(x, y, z, w, 4)
    end
    return noise4(x, y, z, w)
  elseif z ~= nil then
    if tx or type(y) ~= "number" or type(z) ~= "number" then bad(x, y, z, w, 3) end
    return noise3(x, y, z)
  elseif y ~= nil then
    if tx or type(y) ~= "number" then bad(x, y, z, w, 2) end
    return noise2(x, y)
  end
  if tx then bad(x, y, z, w, 1) end
  return noise1(x)
end
