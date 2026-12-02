-- 画像の上をルーペが漂う壁紙。ルーペはカーソルを追い、カーソルが無いときはゆっくり動く。
-- 背景は image で画面いっぱいに広げ、ルーペの中は subimage で画像の一部を拡大して描く。
-- images/topo.jpg は等高線の画像（numpy で作ったもの）。好きな画像に差し替えてよい。
-- @image photo images/topo.jpg filter=linear

local ZOOM = 2.5       -- ルーペの倍率
local SIZE = 0.3       -- ルーペの大きさ（画面の高さに対する割合）
local FOLLOW = 6       -- カーソルを追う速さ

local sin, cos, max, exp = math.sin, math.cos, math.max, math.exp
local iw, ih
local t = 0
local lx, ly

function load()
  iw, ih = imagesize("photo")
end

-- 画面の座標を、画面いっぱいに広げた画像のピクセルに直す（はみ出した分は切る）。
local function cover()
  local s = max(screen.w / iw, screen.h / ih)
  return s, (screen.w - iw * s) / 2, (screen.h - ih * s) / 2
end

function update(dt)
  t = t + dt
  local tx, ty
  if mouse.inside then
    tx, ty = mouse.x, mouse.y
  else
    tx = screen.w * (0.5 + 0.3 * sin(t * 0.13))
    ty = screen.h * (0.5 + 0.25 * sin(t * 0.21 + 1))
  end
  lx, ly = lx or tx, ly or ty
  local k = 1 - exp(-FOLLOW * dt)
  lx, ly = lx + (tx - lx) * k, ly + (ty - ly) * k
end

function draw()
  local w, h = screen.w, screen.h
  local s, ox, oy = cover()
  -- 背景の画像を少し暗くして、ルーペを目立たせる。
  color(0.7, 0.7, 0.75)
  image("photo", ox, oy, iw * s, ih * s)

  local size = h * SIZE
  local x, y = lx - size / 2, ly - size / 2
  -- 影
  for i = 1, 6 do
    color(0, 0, 0, 0.06)
    rect(x - i * 3, y - i * 3 + 10, size + i * 6, size + i * 6, 0)
  end
  -- ルーペの中: ルーペの範囲に映る画像のピクセルの範囲を 1 / ZOOM に縮めて写す。
  local sw, sh = size / s / ZOOM, size / s / ZOOM
  local sx, sy = (lx - ox) / s - sw / 2, (ly - oy) / s - sh / 2
  color(1, 1, 1)
  subimage("photo", sx, sy, sw, sh, x, y, size, size)
  -- 枠と十字
  color(1, 1, 1, 0.85)
  line(x, y, x + size, y, 1.5)
  line(x + size, y, x + size, y + size, 1.5)
  line(x + size, y + size, x, y + size, 1.5)
  line(x, y + size, x, y, 1.5)
  color(1, 1, 1, 0.4)
  line(lx - 10, ly, lx + 10, ly, 1)
  line(lx, ly - 10, lx, ly + 10, 1)
  -- 倍率の目盛り
  for i = 0, 8 do
    local a = 0.3 + 0.7 * (0.5 + 0.5 * cos(t * 2 - i * 0.6))
    color(1, 1, 1, a * 0.6)
    rect(x + i * 10, y + size + 10, 6, 2, 0)
  end
end
