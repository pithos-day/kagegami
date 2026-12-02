-- 夕暮れの丘で、草と花が風に揺れる壁紙。
-- 空と丘は gradient、太陽の光は radial、丘は細い四角形（polygon）を並べて描く。
-- 草は triangle、花びらは回した ellipse、舞う花びらは angle を渡した rect、月は arc。
-- 風の強さと向きは noise で決める。

local HILLS = {
  -- 高さ（画面の高さに対する割合）、起伏、上の色、下の色
  { 0.62, 0.05, { 0.42, 0.30, 0.52 }, { 0.30, 0.22, 0.42 } },
  { 0.70, 0.06, { 0.30, 0.22, 0.42 }, { 0.18, 0.15, 0.30 } },
  { 0.80, 0.05, { 0.17, 0.14, 0.28 }, { 0.08, 0.07, 0.16 } },
}
local BLADES = 260
local FLOWERS = 26
local PETALS = 40
local STRIP = 12 -- 丘を描く四角形の幅（ピクセル）

local sin, cos, pi = math.sin, math.cos, math.pi
local t = 0
local seed = 0
local blades, flowers, petals = {}, {}, {}

-- i 番目の丘の、横 x（ピクセル）の高さ（y 座標）。
local function hill(i, x)
  local h = HILLS[i]
  local n = noise(x / screen.w * (1.5 + i), i * 10 + seed)
  return screen.h * (h[1] - h[2] * (n * 2 - 1) - 0.04 * sin(x / screen.w * pi * (i + 0.5)))
end

-- 横 x・高さ（0〜1）の位置の風。草の先がどれだけ傾くか（ラジアン）。
local function wind(x, k)
  return (noise(x / 700 - t * 0.25, seed + k) - 0.42) * 0.9 + 0.06 * sin(t * 1.7 + x * 0.01)
end

function load()
  seed = math.random() * 100
  for i = 1, BLADES do
    blades[i] = { x = math.random(), h = 0.6 + math.random() * 0.8, w = 2 + math.random() * 3 }
  end
  for i = 1, FLOWERS do
    flowers[i] = {
      x = math.random(), h = 40 + math.random() * 60, r = 5 + math.random() * 5,
      hue = math.random(), spin = math.random() * pi,
    }
  end
  for i = 1, PETALS do
    petals[i] = { x = math.random(), y = math.random(), s = 0.5 + math.random(), a = math.random() * pi }
  end
end

function update(dt)
  t = t + dt
  for _, p in ipairs(petals) do
    p.x = p.x + dt * (0.02 + 0.03 * noise(p.y * 3, t * 0.2, seed)) * p.s
    p.y = p.y + dt * 0.012 * p.s * (1 + sin(t + p.a))
    p.a = p.a + dt * 2 * p.s
    if p.x > 1.05 then p.x = -0.05 end
    if p.y > 1.05 then p.y = -0.05 end
  end
end

local function sky(w, h)
  color(0.10, 0.09, 0.24)
  gradient(0, 0, 0, h * 0.75, 0.98, 0.62, 0.52)
  rect(0, 0, w, h)
  -- 太陽のまわりの光
  local sx, sy = w * 0.68, h * 0.58
  blend("add")
  color(1.0, 0.55, 0.35, 0.55)
  radial(sx, sy, h * 0.55, 1.0, 0.4, 0.3, 0)
  circle(sx, sy, h * 0.55)
  color(1.0, 0.85, 0.65, 0.95)
  radial(sx, sy, h * 0.07, 1.0, 0.7, 0.5, 0.0)
  circle(sx, sy, h * 0.07)
  blend("alpha")
  color(1.0, 0.93, 0.82)
  circle(sx, sy, h * 0.045)
  -- 瞬く星
  for i = 1, 40 do
    local x, y = noise(i * 1.7, seed) * w, noise(i * 2.3, seed + 5) * h * 0.45
    color(1, 0.95, 0.9, 0.25 + 0.5 * noise(i, t * 0.8))
    circle(x, y, 1.2)
  end
  -- 細い月
  color(1.0, 0.95, 0.88, 0.85)
  arc(w * 0.18, h * 0.2, h * 0.035, pi * 0.55, pi * 0.9, 4)
end

local function hills(w, h)
  for i = 1, #HILLS do
    local top, bottom = HILLS[i][3], HILLS[i][4]
    local y0 = h * (HILLS[i][1] - HILLS[i][2])
    color(top[1], top[2], top[3])
    gradient(0, y0, 0, h, bottom[1], bottom[2], bottom[3])
    local px, py = 0, hill(i, 0)
    for x = STRIP, w + STRIP, STRIP do
      local y = hill(i, x)
      polygon(px, py, x, y, x, h, px, h)
      px, py = x, y
    end
  end
end

local function grass(w, h)
  color(0.20, 0.16, 0.32)
  gradient(0, h * 0.7, 0, h * 0.9, 0.10, 0.08, 0.19)
  for _, b in ipairs(blades) do
    local x = b.x * w
    local y = hill(3, x) + 6
    local len = b.h * h * 0.06
    local a = wind(x, 0) * b.h
    triangle(x - b.w, y, x + b.w, y, x + sin(a) * len, y - cos(a) * len)
  end
end

local function flower(f, w, h)
  local x = f.x * w
  local y = hill(3, x) + 4
  local a = wind(x, 0) * 0.8
  local tx, ty = x + sin(a) * f.h, y - cos(a) * f.h
  color(0.16, 0.13, 0.27)
  line(x, y, tx, ty, 2)
  local r, g, b = 1.0, 0.55 + 0.35 * f.hue, 0.6 + 0.3 * (1 - f.hue)
  for k = 0, 4 do
    local pa = f.spin + a + k * pi * 0.4
    color(r, g, b, 0.95)
    ellipse(tx + cos(pa) * f.r, ty + sin(pa) * f.r, f.r * 1.1, f.r * 0.55, pa)
  end
  color(1.0, 0.88, 0.5)
  circle(tx, ty, f.r * 0.5)
end

function draw()
  local w, h = screen.w, screen.h
  sky(w, h)
  hills(w, h)
  grass(w, h)
  color(1, 1, 1)
  for _, f in ipairs(flowers) do flower(f, w, h) end
  -- 舞う花びら
  for _, p in ipairs(petals) do
    color(1.0, 0.78, 0.82, 0.7)
    rect(p.x * w, p.y * h, 9 * p.s, 5 * p.s, p.a)
  end
end
