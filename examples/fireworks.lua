-- 夜の街に花火が上がる壁紙。押した場所へ花火を打ち上げる。押したままドラッグして離すと、
-- ドラッグした長さに応じて大きな花火になる（押した位置は mouse.press_x・press_y で読む）。
-- 下の @keep で前のフレームの絵を残し、毎フレーム半透明の矩形で少しずつ消して光の尾を作る。
-- 光は blend("add") で重ねる。
-- @keep

local PALETTE = {
  { 1.0, 0.45, 0.65 }, { 0.35, 0.8, 1.0 }, { 1.0, 0.8, 0.35 },
  { 0.65, 0.5, 1.0 }, { 0.45, 1.0, 0.75 },
}
local GRAVITY = 140   -- 火花が落ちる加速度（ピクセル/秒²）
local SPARKS = 90     -- 1 つの花火の火花の数

local sin, cos, pi, random = math.sin, math.cos, math.pi, math.random
local rockets, sparks, buildings = {}, {}, {}
local next_launch = 0.3
local t = 0

local function launch(tx, ty, size)
  local c = PALETTE[random(#PALETTE)]
  local x = screen.w * (0.2 + 0.6 * random())
  rockets[#rockets + 1] = { x = x, y = screen.h, tx = tx, ty = ty, c = c, life = 0, size = size or 1 }
end

local function explode(r)
  local speed = (180 + random() * 160) * r.size
  for i = 1, SPARKS do
    local a = i / SPARKS * 2 * pi + random() * 0.1
    local v = speed * (0.6 + 0.4 * random())
    sparks[#sparks + 1] = {
      x = r.tx, y = r.ty, vx = cos(a) * v, vy = sin(a) * v,
      life = 1.2 + random() * 0.8, age = 0, c = r.c,
    }
  end
end

function load()
  -- 手前のビルの並び（横の位置・幅・高さ）
  local x = 0
  while x < 1 do
    local w = 0.02 + random() * 0.05
    buildings[#buildings + 1] = { x = x, w = w, h = 0.06 + random() * 0.16, lit = random() * 100 }
    x = x + w + random() * 0.006
  end
end

-- 押した位置へ打ち上げる。押してから離すまでに動かした距離で大きくする。
function mousereleased(x, y, button)
  if button == "left" then
    local d = math.sqrt((x - mouse.press_x) ^ 2 + (y - mouse.press_y) ^ 2)
    launch(mouse.press_x, mouse.press_y, 1 + math.min(d / 300, 1.5))
  end
end

function update(dt)
  t = t + dt
  next_launch = next_launch - dt
  if next_launch <= 0 then
    launch(screen.w * (0.15 + 0.7 * random()), screen.h * (0.15 + 0.3 * random()))
    next_launch = 0.6 + random() * 1.4
  end
  -- 打ち上げた花火は、目標の高さへ減速しながら上がる。
  for i = #rockets, 1, -1 do
    local r = rockets[i]
    r.life = r.life + dt
    local k = math.min(r.life / 1.1, 1)
    local e = 1 - (1 - k) ^ 2
    r.px, r.py = r.cx or r.x, r.cy or r.y
    r.cx = r.x + (r.tx - r.x) * e
    r.cy = r.y + (r.ty - r.y) * e
    if k >= 1 then
      explode(r)
      table.remove(rockets, i)
    end
  end
  for i = #sparks, 1, -1 do
    local s = sparks[i]
    s.age = s.age + dt
    s.px, s.py = s.x, s.y
    s.vx, s.vy = s.vx * (1 - 1.6 * dt), s.vy * (1 - 1.6 * dt) + GRAVITY * dt
    s.x, s.y = s.x + s.vx * dt, s.y + s.vy * dt
    if s.age > s.life then table.remove(sparks, i) end
  end
end

local function skyline(w, h)
  for _, b in ipairs(buildings) do
    local x, bw, bh = b.x * w, b.w * w, b.h * h
    color(0.03, 0.03, 0.07)
    rect(x, h - bh, bw, bh)
    -- 窓の明かり
    for row = 1, math.floor(bh / 18) - 1 do
      for col = 0, math.floor(bw / 14) - 1 do
        if noise(b.lit + row * 0.7, col * 1.3, t * 0.05) > 0.62 then
          color(1.0, 0.82, 0.55, 0.55)
          rect(x + 5 + col * 14, h - bh + row * 18, 5, 7)
        end
      end
    end
  end
end

function draw()
  local w, h = screen.w, screen.h
  -- 前の絵を少しずつ夜空の色に近づける。
  color(0.02, 0.02, 0.07, 0.07)
  gradient(0, 0, 0, h, 0.10, 0.05, 0.16, 0.07)
  rect(0, 0, w, h)

  blend("add")
  for _, r in ipairs(rockets) do
    color(1, 0.85, 0.6, 0.8)
    line(r.px, r.py, r.cx, r.cy, 2)
  end
  for _, s in ipairs(sparks) do
    local a = 1 - s.age / s.life
    local c = s.c
    color(c[1], c[2], c[3], a)
    line(s.px, s.py, s.x, s.y, 2.5)
    color(c[1], c[2], c[3], a * 0.12)
    circle(s.x, s.y, 7)
    color(1, 1, 1, a * a * 0.35)
    circle(s.x, s.y, 1.2)
  end
  -- ドラッグしている間、押した位置に花火の大きさの輪を出し、カーソルから火花を散らす。
  if mouse.dragging then
    local px, py = mouse.press_x, mouse.press_y
    local d = math.sqrt((mouse.x - px) ^ 2 + (mouse.y - py) ^ 2)
    color(1, 0.85, 0.5, 0.25)
    line(px, py, mouse.x, mouse.y, 1)
    arc(px, py, 60 * (1 + math.min(d / 300, 1.5)), 0, 2 * pi, 1.5)
    for i = 1, 6 do
      local a, r = random() * 2 * pi, random() * 14
      color(1, 0.85, 0.5, 0.5)
      circle(mouse.x + cos(a) * r, mouse.y + sin(a) * r, 1.5)
    end
  end
  blend("alpha")

  skyline(w, h)
end
