-- 光る葉を付けた木が、風に揺れる壁紙。枝はカーソルの方へなびく。
-- 枝は座標変換で描く。枝の先へ translate で原点を動かし、rotate で枝分かれの向きに回し、
-- scale で次の枝を細く短くする。push と pop で枝分かれの前の変換に戻る。
-- カーソルの位置は inverseTransformPoint で枝の座標に戻して、なびく向きを決める。

local DEPTH = 10      -- 枝分かれの回数
local SPREAD = 0.36   -- 枝分かれの角度（ラジアン）
local SHRINK = 0.76   -- 次の枝の大きさ
local PULL = 0.10     -- カーソルの方へなびく強さ

local atan2, sqrt = math.atan2, math.sqrt
local t = 0
local seed = 0
local trunk = 0

function load()
  seed = math.random() * 100
end

function update(dt)
  t = t + dt
end

-- 原点から上（-y）へ伸びる枝を描き、先で 2 本に分ける。i は枝の通し番号（揺れ方を変える）。
local function branch(depth, i)
  local len = trunk
  local w = 0.11 * trunk
  color(0.12, 0.10, 0.20)
  line(0, 0, 0, -len, w)
  translate(0, -len)
  if depth == DEPTH then
    blend("add")
    local k = noise(i * 0.37, seed)
    color(1.0, 0.4 + 0.4 * k, 0.6 + 0.3 * (1 - k), 0.34)
    circle(0, 0, trunk * (0.35 + 0.35 * noise(i, t * 0.6)))
    blend("alpha")
    return
  end
  -- 枝の座標で見たカーソルの向き（上が 0）。遠いほど弱くなびく。
  local bend = 0
  if mouse.inside then
    local mx, my = inverseTransformPoint(mouse.x, mouse.y)
    local d = sqrt(mx * mx + my * my) / len
    bend = atan2(mx, -my) * PULL / (1 + d * 0.15)
  end
  local sway = (noise(i * 0.11, t * 0.35, seed) - 0.5) * 0.25 * depth / DEPTH
  for side = -1, 1, 2 do
    push()
    local c = i * 2 + (side + 1) / 2
    rotate(side * SPREAD * (0.6 + 0.9 * noise(c * 0.71, seed)) + sway + bend)
    scale(SHRINK * (0.85 + 0.3 * noise(c * 0.53, seed + 3)))
    branch(depth + 1, c)
    pop()
  end
end

function draw()
  local w, h = screen.w, screen.h
  color(0.04, 0.05, 0.12)
  gradient(0, 0, 0, h, 0.10, 0.16, 0.24)
  rect(0, 0, w, h)
  -- 木の後ろの光
  color(0.55, 0.35, 0.65, 0.35)
  radial(w * 0.5, h * 0.55, h * 0.6, 0.2, 0.2, 0.4, 0)
  circle(w * 0.5, h * 0.55, h * 0.6)
  -- 地面
  color(0.07, 0.07, 0.14)
  ellipse(w * 0.5, h * 1.08, w * 0.7, h * 0.2)

  trunk = h * 0.19
  push()
  translate(w * 0.5, h * 0.94)
  rotate((noise(t * 0.2, seed) - 0.5) * 0.06)
  branch(1, 1)
  pop()
end
