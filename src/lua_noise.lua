-- Lua で計算する noise（#86 の計測用、案 B）。src/lua_noise.rs と同じ計算。
-- 引数: bit.band, math.floor, math.ceil, error, select。戻り値: noise 関数。
local band, floor, ceil, error, select = ...

local half = {
  151,160,137,91,90,15,131,13,201,95,96,53,194,233,7,225,140,36,103,30,69,142,8,99,37,240,21,10,23,
  190,6,148,247,120,234,75,0,26,197,62,94,252,219,203,117,35,11,32,57,177,33,88,237,149,56,87,174,
  20,125,136,171,168,68,175,74,165,71,134,139,48,27,166,77,146,158,231,83,111,229,122,60,211,133,
  230,220,105,92,41,55,46,245,40,244,102,143,54,65,25,63,161,1,216,80,73,209,76,132,187,208,89,18,
  169,200,196,135,130,116,188,159,86,164,100,109,198,173,186,3,64,52,217,226,250,124,123,5,202,38,
  147,118,126,255,82,85,212,207,206,59,227,47,16,58,17,182,189,28,42,223,183,170,213,119,248,152,2,
  44,154,163,70,221,153,101,155,167,43,172,9,129,22,39,253,19,98,108,110,79,113,224,232,178,185,112,
  104,218,246,97,228,251,34,242,193,238,210,144,12,191,179,162,241,81,51,145,235,249,14,239,107,49,
  192,214,31,181,199,106,157,184,84,204,176,115,121,50,45,127,4,150,254,138,236,205,93,222,114,67,
  29,24,72,243,141,128,195,78,66,215,61,156,180,
}
-- 0 始まりで 512 個（添字を 255 で折り返さずに済むように 2 回並べる）。
local perm = {}
for i = 0, 511 do perm[i] = half[band(i, 255) + 1] end

-- C の FASTFLOOR（(int)x で切り捨てる）。0 と負の整数では 1 小さくなる。
local function fastfloor(x)
  if x > 0 then return floor(x) end
  return ceil(x) - 1
end

local function fade(t) return t * t * t * (t * (t * 6 - 15) + 10) end
local function lerp(t, a, b) return a + t * (b - a) end

-- 勾配と残差の内積。C の分岐を、ハッシュ（下位ビット）ごとの係数の表にした（JIT の分岐を減らすため）。
-- 係数は 0 か ±1（1 次元は ±1〜8）なので、積と和の値は C と同じ。
local G1, G2X, G2Y, G3X, G3Y, G3Z, G4X, G4Y, G4Z, G4W = {}, {}, {}, {}, {}, {}, {}, {}, {}, {}
for h = 0, 15 do
  G1[h] = (band(h, 8) ~= 0 and -1 or 1) * (1 + band(h, 7))
end
for h = 0, 7 do
  local su, sv = band(h, 1) ~= 0 and -1 or 1, band(h, 2) ~= 0 and -2 or 2
  if h < 4 then G2X[h], G2Y[h] = su, sv else G2X[h], G2Y[h] = sv, su end
end
for h = 0, 15 do
  local su, sv = band(h, 1) ~= 0 and -1 or 1, band(h, 2) ~= 0 and -1 or 1
  local c = { 0, 0, 0 }
  c[h < 8 and 1 or 2] = su
  local vi = h < 4 and 2 or ((h == 12 or h == 14) and 1 or 3)
  c[vi] = c[vi] + sv
  G3X[h], G3Y[h], G3Z[h] = c[1], c[2], c[3]
end
for h = 0, 31 do
  local c = { 0, 0, 0, 0 }
  c[h < 24 and 1 or 2] = band(h, 1) ~= 0 and -1 or 1
  c[h < 16 and 2 or 3] = band(h, 2) ~= 0 and -1 or 1
  c[h < 8 and 3 or 4] = band(h, 4) ~= 0 and -1 or 1
  G4X[h], G4Y[h], G4Z[h], G4W[h] = c[1], c[2], c[3], c[4]
end

local function grad1(hash, x)
  return G1[band(hash, 15)] * x
end

local function grad2(hash, x, y)
  local h = band(hash, 7)
  return G2X[h] * x + G2Y[h] * y
end

local function grad3(hash, x, y, z)
  local h = band(hash, 15)
  return G3X[h] * x + G3Y[h] * y + G3Z[h] * z
end

local function simplex1(x)
  local i0 = fastfloor(x)
  local x0 = x - i0
  local x1 = x0 - 1
  local t0 = 1 - x0 * x0
  t0 = t0 * t0
  local t1 = 1 - x1 * x1
  t1 = t1 * t1
  return 0.395 * (t0 * t0 * grad1(perm[band(i0, 255)], x0)
    + t1 * t1 * grad1(perm[band(i0 + 1, 255)], x1))
end

local F2, G2 = 0.366025403, 0.211324865

local function simplex2(x, y)
  local s = (x + y) * F2
  local i = fastfloor(x + s)
  local j = fastfloor(y + s)
  local t = (i + j) * G2
  local x0 = x - (i - t)
  local y0 = y - (j - t)
  local i1, j1
  if x0 > y0 then i1, j1 = 1, 0 else i1, j1 = 0, 1 end
  local x1 = x0 - i1 + G2
  local y1 = y0 - j1 + G2
  local x2 = x0 - 1 + 2 * G2
  local y2 = y0 - 1 + 2 * G2
  local ii, jj = band(i, 255), band(j, 255)
  local n = 0
  local t0 = 0.5 - x0 * x0 - y0 * y0
  if t0 >= 0 then t0 = t0 * t0; n = n + t0 * t0 * grad2(perm[ii + perm[jj]], x0, y0) end
  local t1 = 0.5 - x1 * x1 - y1 * y1
  if t1 >= 0 then t1 = t1 * t1; n = n + t1 * t1 * grad2(perm[ii + i1 + perm[jj + j1]], x1, y1) end
  local t2 = 0.5 - x2 * x2 - y2 * y2
  if t2 >= 0 then t2 = t2 * t2; n = n + t2 * t2 * grad2(perm[ii + 1 + perm[jj + 1]], x2, y2) end
  return 45.23 * n
end

local function perlin3(x, y, z)
  local ix0, iy0, iz0 = fastfloor(x), fastfloor(y), fastfloor(z)
  local fx0, fy0, fz0 = x - ix0, y - iy0, z - iz0
  local fx1, fy1, fz1 = fx0 - 1, fy0 - 1, fz0 - 1
  local ix1, iy1, iz1 = band(ix0 + 1, 255), band(iy0 + 1, 255), band(iz0 + 1, 255)
  ix0, iy0, iz0 = band(ix0, 255), band(iy0, 255), band(iz0, 255)
  local r, t, s = fade(fz0), fade(fy0), fade(fx0)
  local nx0 = lerp(r, grad3(perm[ix0 + perm[iy0 + perm[iz0]]], fx0, fy0, fz0),
    grad3(perm[ix0 + perm[iy0 + perm[iz1]]], fx0, fy0, fz1))
  local nx1 = lerp(r, grad3(perm[ix0 + perm[iy1 + perm[iz0]]], fx0, fy1, fz0),
    grad3(perm[ix0 + perm[iy1 + perm[iz1]]], fx0, fy1, fz1))
  local n0 = lerp(t, nx0, nx1)
  nx0 = lerp(r, grad3(perm[ix1 + perm[iy0 + perm[iz0]]], fx1, fy0, fz0),
    grad3(perm[ix1 + perm[iy0 + perm[iz1]]], fx1, fy0, fz1))
  nx1 = lerp(r, grad3(perm[ix1 + perm[iy1 + perm[iz0]]], fx1, fy1, fz0),
    grad3(perm[ix1 + perm[iy1 + perm[iz1]]], fx1, fy1, fz1))
  local n1 = lerp(t, nx0, nx1)
  return 0.936 * lerp(s, n0, n1)
end

-- x・y を決めた 4 つの頂点を、z と w で補間する。
-- grad4 は 1 回のトレースで 16 回呼ぶと LuaJIT の展開の上限（loop unroll limit）に当たるので、ここに展開する。
local function zw4(ix, iy, fx, fy, iz0, iz1, iw0, iw1, fz0, fz1, fw0, fw1, q, r)
  local h00 = band(perm[ix + perm[iy + perm[iz0 + perm[iw0]]]], 31)
  local h01 = band(perm[ix + perm[iy + perm[iz0 + perm[iw1]]]], 31)
  local h10 = band(perm[ix + perm[iy + perm[iz1 + perm[iw0]]]], 31)
  local h11 = band(perm[ix + perm[iy + perm[iz1 + perm[iw1]]]], 31)
  local n00 = G4X[h00] * fx + G4Y[h00] * fy + G4Z[h00] * fz0 + G4W[h00] * fw0
  local n01 = G4X[h01] * fx + G4Y[h01] * fy + G4Z[h01] * fz0 + G4W[h01] * fw1
  local n10 = G4X[h10] * fx + G4Y[h10] * fy + G4Z[h10] * fz1 + G4W[h10] * fw0
  local n11 = G4X[h11] * fx + G4Y[h11] * fy + G4Z[h11] * fz1 + G4W[h11] * fw1
  local a = n00 + q * (n01 - n00)
  local b = n10 + q * (n11 - n10)
  return a + r * (b - a)
end

local function perlin4(x, y, z, w)
  local ix0, iy0, iz0, iw0 = fastfloor(x), fastfloor(y), fastfloor(z), fastfloor(w)
  local fx0, fy0, fz0, fw0 = x - ix0, y - iy0, z - iz0, w - iw0
  local fx1, fy1, fz1, fw1 = fx0 - 1, fy0 - 1, fz0 - 1, fw0 - 1
  local ix1, iy1 = band(ix0 + 1, 255), band(iy0 + 1, 255)
  local iz1, iw1 = band(iz0 + 1, 255), band(iw0 + 1, 255)
  ix0, iy0, iz0, iw0 = band(ix0, 255), band(iy0, 255), band(iz0, 255), band(iw0, 255)
  local q, r, t, s = fade(fw0), fade(fz0), fade(fy0), fade(fx0)
  local n0 = lerp(t, zw4(ix0, iy0, fx0, fy0, iz0, iz1, iw0, iw1, fz0, fz1, fw0, fw1, q, r),
    zw4(ix0, iy1, fx0, fy1, iz0, iz1, iw0, iw1, fz0, fz1, fw0, fw1, q, r))
  local n1 = lerp(t, zw4(ix1, iy0, fx1, fy0, iz0, iz1, iw0, iw1, fz0, fz1, fw0, fw1, q, r),
    zw4(ix1, iy1, fx1, fy1, iz0, iz1, iw0, iw1, fz0, fz1, fw0, fw1, q, r))
  return 0.87 * lerp(s, n0, n1)
end

return function(x, y, z, w, ...)
  if w ~= nil then
    if select("#", ...) > 0 then error("noise: too many arguments (max 4)", 2) end
    return perlin4(x, y, z, w) * 0.5 + 0.5
  elseif z ~= nil then
    return perlin3(x, y, z) * 0.5 + 0.5
  elseif y ~= nil then
    return simplex2(x, y) * 0.5 + 0.5
  end
  return simplex1(x) * 0.5 + 0.5
end
