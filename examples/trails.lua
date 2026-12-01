-- @keep
-- 前のフレームの絵を残し（@keep）、毎フレーム半透明の黒を重ねて少しずつ薄くする。
-- 動く点が軌跡を残す。

local dots = {}

function load()
  for i = 1, 24 do
    dots[i] = {
      phase = math.random() * math.pi * 2,
      speed = 0.3 + math.random() * 0.7,
      r = 0.2 + math.random() * 0.3,
      hue = i / 24,
    }
  end
end

local t = 0

function update(dt)
  t = t + dt
end

function draw()
  -- clear を呼ばないので、前のフレームの絵の上に描く。
  color(0, 0, 0, 0.04)
  rect(0, 0, screen.w, screen.h)

  local cx, cy = screen.w / 2, screen.h / 2
  local s = math.min(screen.w, screen.h)
  blend("add")
  for _, d in ipairs(dots) do
    local a = t * d.speed + d.phase
    local x = cx + math.cos(a) * s * d.r + math.cos(a * 3.1) * s * 0.05
    local y = cy + math.sin(a * 1.3) * s * d.r
    color(0.5 + 0.5 * math.cos(d.hue * 6.28), 0.5 + 0.5 * math.cos(d.hue * 6.28 - 2.1),
      0.5 + 0.5 * math.cos(d.hue * 6.28 + 2.1), 0.6)
    -- 前のフレームの位置から線でつなぐと、フレームの間が空いても軌跡が切れない。
    line(d.x or x, d.y or y, x, y, 6)
    d.x, d.y = x, y
  end
  blend("alpha")
end
