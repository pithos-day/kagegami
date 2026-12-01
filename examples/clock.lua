-- 針がなめらかに動くアナログ時計の壁紙。date() の例。
-- 秒針は sec + frac で、実際の時刻の秒の変わり目に合わせて動く。

local TAU = math.pi * 2

local function hand(cx, cy, turns, len, width)
  local a = turns * TAU - math.pi / 2 -- 12 時の方向から時計回り
  line(cx, cy, cx + math.cos(a) * len, cy + math.sin(a) * len, width)
end

function draw()
  clear(0.04, 0.05, 0.07)
  local t = date()
  local cx, cy = screen.w / 2, screen.h / 2
  local r = math.min(screen.w, screen.h) * 0.3

  color(1, 1, 1, 0.35)
  for i = 0, 59 do
    local a = i / 60 * TAU
    local inner = (i % 5 == 0) and r * 0.88 or r * 0.95
    line(cx + math.cos(a) * inner, cy + math.sin(a) * inner,
      cx + math.cos(a) * r, cy + math.sin(a) * r, (i % 5 == 0) and 4 or 2)
  end

  local s = t.sec + t.frac
  local m = t.min + s / 60
  local h = t.hour % 12 + m / 60
  color(0.9, 0.9, 0.95)
  hand(cx, cy, h / 12, r * 0.5, 10)
  hand(cx, cy, m / 60, r * 0.75, 6)
  color(1, 0.35, 0.3)
  hand(cx, cy, s / 60, r * 0.85, 2)
  circle(cx, cy, 8)
end
