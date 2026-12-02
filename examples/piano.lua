-- 画面にキーボードが浮かぶ壁紙。押したキーが光り、そこから光の輪が昇っていく。
-- キーは keyboard.down で読む。キーが届くのは、壁紙にキーボードのフォーカスがあるときだけ
-- （壁紙をクリックしたときなど、いつ来るかはコンポジター次第）。押していない間は、光が
-- キーの上をゆっくり流れる。

local ROWS = {
  { "1", "2", "3", "4", "5", "6", "7", "8", "9", "0" },
  { "q", "w", "e", "r", "t", "y", "u", "i", "o", "p" },
  { "a", "s", "d", "f", "g", "h", "j", "k", "l" },
  { "z", "x", "c", "v", "b", "n", "m" },
}

local sin, pi, exp = math.sin, math.pi, math.exp
local keys = {}   -- 名前 → { x, y, w, glow }
local rings = {}
local t = 0

local function layout()
  local unit = screen.h * 0.055
  local gap = unit * 0.18
  local width = 10 * unit + 9 * gap
  local x0 = (screen.w - width) / 2
  local y0 = screen.h * 0.52
  for r, row in ipairs(ROWS) do
    local indent = (r - 1) * unit * 0.35
    for c, name in ipairs(row) do
      local k = keys[name] or { glow = 0 }
      k.x = x0 + indent + (c - 1) * (unit + gap)
      k.y = y0 + (r - 1) * (unit + gap)
      k.w, k.h = unit, unit
      k.hue = (c - 1) / 9
      keys[name] = k
    end
  end
  local s = keys.space or { glow = 0 }
  s.x, s.y = x0 + 2.5 * (unit + gap), y0 + 4 * (unit + gap)
  s.w, s.h, s.hue = 5 * unit + 4 * gap, unit, 0.5
  keys.space = s
end

-- 0〜1 の hue から、紫〜水色〜桃色の間の色を作る。
local function tint(hue)
  return 0.55 + 0.45 * sin(hue * pi * 2 + 0.5), 0.55 + 0.35 * sin(hue * pi * 2 + 2.6),
    0.85 + 0.15 * sin(hue * pi * 2 + 4.2)
end

function load()
  layout()
end

function update(dt)
  t = t + dt
  layout()
  for name, k in pairs(keys) do
    local down = keyboard.down(name)
    -- 押した瞬間と、押している間は 0.4 秒ごとに輪を出す。
    k.wait = (k.wait or 0) - dt
    if down and (k.glow < 0.5 or k.wait <= 0) then
      rings[#rings + 1] = { x = k.x + k.w / 2, y = k.y, age = 0, hue = k.hue }
      k.wait = 0.4
    end
    k.glow = down and 1 or k.glow * exp(-4 * dt)
  end
  for i = #rings, 1, -1 do
    local r = rings[i]
    r.age = r.age + dt
    if r.age > 2.5 then table.remove(rings, i) end
  end
end

function draw()
  local w, h = screen.w, screen.h
  color(0.05, 0.06, 0.12)
  gradient(0, 0, w, h, 0.10, 0.06, 0.16)
  rect(0, 0, w, h)
  -- 点の格子
  local step = h / 24
  for gy = step / 2, h, step do
    for gx = step / 2, w, step do
      color(1, 1, 1, 0.035 + 0.03 * noise(gx * 0.004, gy * 0.004, t * 0.1))
      circle(gx, gy, 1.3)
    end
  end

  -- 押したキーから昇る光の輪
  blend("add")
  for _, r in ipairs(rings) do
    local k = r.age / 2.5
    local cr, cg, cb = tint(r.hue)
    local y, rad = r.y - k * h * 0.4, 10 + k * 70
    color(cr, cg, cb, (1 - k) * 0.15)
    arc(r.x, y, rad, 0, 2 * pi, 14)
    color(cr, cg, cb, (1 - k) * 0.8)
    arc(r.x, y, rad, 0, 2 * pi, 2)
  end

  for name, k in pairs(keys) do
    -- 押していない間に流れる光
    local idle = 0.5 + 0.5 * sin(t * 1.2 - (k.x / w) * 8 + (k.y / h) * 3)
    local g = k.glow
    local cr, cg, cb = tint(k.hue)
    blend("alpha")
    color(1, 1, 1, 0.05 + 0.04 * idle)
    rect(k.x, k.y, k.w, k.h, 0)
    color(cr, cg, cb, 0.25 + 0.15 * idle)
    rect(k.x, k.y + k.h - 2, k.w, 2, 0)
    if g > 0.01 then
      blend("add")
      color(cr, cg, cb, g * 0.4)
      rect(k.x, k.y, k.w, k.h, 0)
      color(cr, cg, cb, g)
      rect(k.x, k.y + k.h - 3, k.w, 3, 0)
      color(cr, cg, cb, g * 0.35)
      radial(k.x + k.w / 2, k.y + k.h / 2, k.w * 1.6, cr, cg, cb, 0)
      circle(k.x + k.w / 2, k.y + k.h / 2, k.w * 1.6)
      color(1, 1, 1)
    end
  end
  blend("alpha")
end
