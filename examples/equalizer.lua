-- PC で鳴っている音に合わせて、円く並んだ棒が伸び縮みする壁紙。内側の輪は波形、中心の光は低音。
-- スペクトルは audio.spectrum、波形は audio.wave で読む。音が鳴っていない間は、棒がゆっくり呼吸する。

local BARS = 96
local sin, cos, pi, max, exp = math.sin, math.cos, math.pi, math.max, math.exp
local levels = {}
local bass = 0
local t = 0

function load()
  for i = 1, BARS do levels[i] = 0 end
end

-- i 本目の棒が読むスペクトルの範囲。低い音ほど細かく分ける（1〜320 本目、0〜7.5kHz）。
local function band(i)
  local a = math.floor(1 + 319 * ((i - 1) / BARS) ^ 2)
  local b = math.floor(1 + 319 * (i / BARS) ^ 2)
  return a, max(a, b)
end

function update(dt)
  t = t + dt
  local k = 1 - exp(-12 * dt)
  for i = 1, BARS do
    local a, b = band(i)
    local v = 0
    for j = a, b do v = max(v, audio.spectrum(j)) end
    levels[i] = levels[i] + (v - levels[i]) * k
  end
  local low = 0
  for j = 1, 8 do low = low + audio.spectrum(j) end
  bass = bass + (low / 8 - bass) * k
end

function draw()
  local w, h = screen.w, screen.h
  local cx, cy = w / 2, h / 2
  local r0 = h * 0.2
  color(0.03, 0.03, 0.07)
  radial(cx, cy, h * 0.9, 0.08, 0.04, 0.12)
  rect(0, 0, w, h)

  -- 中心の光（低音で強くなる）
  blend("add")
  color(0.5, 0.3, 1.0, 0.15 + 0.5 * bass)
  radial(cx, cy, r0 * (1.2 + 0.4 * bass), 0.2, 0.6, 1.0, 0)
  circle(cx, cy, r0 * (1.2 + 0.4 * bass))

  -- 棒（左右対称に並べる）
  local bw = 2 * pi * r0 / BARS * 0.9
  for side = -1, 1, 2 do
    for i = 1, BARS do
      local idle = 0.03 + 0.02 * sin(t * 1.5 + i * 0.3)
      local len = h * 0.04 + h * 0.28 * max(levels[i], idle)
      local a = -pi / 2 + side * (i - 0.5) / BARS * pi
      local u = (i - 1) / (BARS - 1)
      color(0.4 + 0.6 * u, 0.6 - 0.2 * u, 1.0 - 0.3 * u, 0.85)
      local mx, my = cx + cos(a) * (r0 + len / 2), cy + sin(a) * (r0 + len / 2)
      rect(mx - len / 2, my - bw / 4, len, bw / 2, a)
    end
  end

  blend("alpha")

  -- 波形の輪
  color(0.85, 0.9, 1.0, 0.7)
  local n = 128
  local px, py
  for i = 0, n do
    local s = audio.wave(i % n * 4 + 1) - 128 / 255
    local a = i / n * 2 * pi
    local r = r0 * 0.75 + s * h * 0.12
    local x, y = cx + cos(a) * r, cy + sin(a) * r
    if px then line(px, py, x, y, 2) end
    px, py = x, y
  end
end
