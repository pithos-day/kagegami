-- 時・分・秒を重なった輪で表す時計の壁紙。中央に時刻を 7 セグメントの数字で出す。
-- 時刻は date() で読む。秒の輪は frac（1 秒未満の値）でなめらかに進む。
-- いちばん外の細い輪は 1 年のうちの今日の位置、下の 7 つの点は曜日（左が日曜）。

local sin, cos, pi, floor = math.sin, math.cos, math.pi, math.floor
local TOP = -pi / 2

-- 7 セグメントの数字。a〜g の順に、点灯する棒を 1 にする。
local DIGITS = {
  [0] = "1111110", "0110000", "1101101", "1111001", "0110011",
  "1011011", "1011111", "1110000", "1111111", "1111011",
}
-- 棒の両端（数字の幅を 1、高さを 2 とした座標）
local SEGMENTS = {
  { 0, 0, 1, 0 }, { 1, 0, 1, 1 }, { 1, 1, 1, 2 }, { 0, 2, 1, 2 },
  { 0, 1, 0, 2 }, { 0, 0, 0, 1 }, { 0, 1, 1, 1 },
}

local function digit(n, x, y, s, width)
  local on = DIGITS[n]
  for i, seg in ipairs(SEGMENTS) do
    local lit = on:sub(i, i) == "1"
    color(1, 1, 1, lit and 0.92 or 0.06)
    line(x + seg[1] * s, y + seg[2] * s, x + seg[3] * s, y + seg[4] * s, width)
  end
end

-- 半径 r の輪。下地の輪を描いてから、進んだ分（0〜1）を色付きの弧で描く。
local function ring(cx, cy, r, width, k, cr, cg, cb)
  color(1, 1, 1, 0.06)
  arc(cx, cy, r, 0, 2 * pi, width)
  color(cr, cg, cb)
  gradient(cx - r, cy - r, cx + r, cy + r, cr * 0.5, cg * 0.6, cb)
  arc(cx, cy, r, TOP, 2 * pi * k, width)
  -- 弧の先の光
  local a = TOP + 2 * pi * k
  blend("add")
  color(cr, cg, cb, 0.5)
  radial(cx + cos(a) * r, cy + sin(a) * r, width * 2.5, cr, cg, cb, 0)
  circle(cx + cos(a) * r, cy + sin(a) * r, width * 2.5)
  blend("alpha")
  color(1, 1, 1)
end

function draw()
  local w, h = screen.w, screen.h
  local cx, cy = w / 2, h / 2
  local d = date()
  local sec = d.sec + d.frac
  local min = d.min + sec / 60
  local hour = d.hour % 12 + min / 60

  color(0.06, 0.07, 0.11)
  radial(cx, cy, h * 0.8, 0.02, 0.02, 0.04)
  rect(0, 0, w, h)

  local r = h * 0.36
  local days = (d.year % 4 == 0 and (d.year % 100 ~= 0 or d.year % 400 == 0)) and 366 or 365
  ring(cx, cy, r * 1.12, 2, (d.yday - 1 + (d.hour + min / 60) / 24) / days, 0.6, 0.6, 0.7)
  ring(cx, cy, r, 14, hour / 12, 1.0, 0.45, 0.55)
  ring(cx, cy, r * 0.86, 14, min / 60, 0.55, 0.5, 1.0)
  ring(cx, cy, r * 0.72, 14, sec / 60, 0.35, 0.85, 0.95)

  -- 目盛り
  for i = 0, 59 do
    local a = TOP + i / 60 * 2 * pi
    local long = i % 5 == 0
    local r1, r2 = r * 1.2, r * (long and 1.26 or 1.23)
    color(1, 1, 1, long and 0.5 or 0.18)
    line(cx + cos(a) * r1, cy + sin(a) * r1, cx + cos(a) * r2, cy + sin(a) * r2, long and 2 or 1)
  end

  -- HH:MM
  local s = h * 0.045
  local width = s * 0.16
  local gap = s * 0.7
  local total = 4 * s + 3 * gap + gap
  local x = cx - total / 2
  local y = cy - s
  digit(floor(d.hour / 10), x, y, s, width)
  digit(d.hour % 10, x + s + gap, y, s, width)
  color(1, 1, 1, d.frac < 0.5 and 0.9 or 0.3)
  circle(cx, y + s * 0.6, width * 0.7)
  circle(cx, y + s * 1.4, width * 0.7)
  digit(floor(d.min / 10), x + 2 * (s + gap) + gap, y, s, width)
  digit(d.min % 10, x + 3 * (s + gap) + gap, y, s, width)

  -- 曜日
  for i = 1, 7 do
    local px = cx + (i - 4) * s * 0.6
    color(1, 1, 1, i == d.wday and 0.9 or 0.15)
    circle(px, cy + s * 2, i == d.wday and 4 or 3)
  end
end
