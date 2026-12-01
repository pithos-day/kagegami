-- 楕円・円弧・三角形・凸多角形・グラデーションを使う壁紙。
-- 空のグラデーションの上で、回る多角形と、時計の針のように伸び縮みする円弧を描く。

local t = 0
local pi = math.pi
local cos, sin = math.cos, math.sin

function update(dt)
  t = t + dt
end

-- 中心 (x, y)、半径 r の正 n 角形を a だけ回して描く。
local pts = {}
local function regular(x, y, r, n, a)
  for i = 0, n - 1 do
    local b = a + i / n * 2 * pi
    pts[2 * i + 1] = x + r * cos(b)
    pts[2 * i + 2] = y + r * sin(b)
  end
  for i = 2 * n + 1, #pts do pts[i] = nil end
  polygon(unpack(pts))
end

function draw()
  local w, h = screen.w, screen.h
  local cx, cy = w / 2, h / 2
  local s = math.min(w, h)

  -- 背景: 上から下への線形のグラデーション。
  clear(0, 0, 0)
  color(0.05, 0.07, 0.16)
  gradient(0, 0, 0, h, 0.25, 0.12, 0.22)
  rect(0, 0, w, h)

  -- 中心の光: 放射状のグラデーションで、外側を透明にする。
  color(1, 0.8, 0.5, 0.35)
  radial(cx, cy, s * 0.45, 1, 0.6, 0.4, 0)
  circle(cx, cy, s * 0.45)

  -- 回る多角形。辺の数を 3〜8 で変える。
  for k = 0, 5 do
    local a = t * 0.2 + k / 6 * 2 * pi
    local x, y = cx + cos(a) * s * 0.32, cy + sin(a) * s * 0.32
    color(0.6 + 0.4 * cos(a), 0.7, 0.9, 0.8)
    gradient(x, y - s * 0.05, x, y + s * 0.05, 0.2, 0.3, 0.6, 0.8)
    regular(x, y, s * 0.05, 3 + k, -t * (0.5 + k * 0.1))
  end

  -- 伸び縮みする円弧（端は丸い）。
  color(0.9, 0.95, 1, 0.9)
  for k = 1, 3 do
    local sweep = (1.2 + sin(t * 0.7 + k)) * pi
    arc(cx, cy, s * (0.1 + k * 0.05), t * (0.3 * k) - pi / 2, sweep, s * 0.012)
  end

  -- 傾いた楕円と、中心の三角形。
  color(1, 0.85, 0.6, 0.6)
  ellipse(cx, cy, s * 0.09, s * 0.035, t * 0.4)
  color(1, 1, 1, 0.9)
  local r = s * 0.03
  triangle(cx + r * cos(t), cy + r * sin(t),
    cx + r * cos(t + 2.094), cy + r * sin(t + 2.094),
    cx + r * cos(t + 4.189), cy + r * sin(t + 4.189))
end
