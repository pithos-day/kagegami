-- PC で鳴っている音の例。audio.spectrum・audio.wave で、スペクトルの棒と波形の線を描く。
-- audio.spectrum を初めて呼んだあとで、音を取り込み始める。

local BARS = 64

function draw()
  clear(0.02, 0.03, 0.05)
  -- スペクトルは 512 本（0〜12kHz）。低い音を広く見せるため、2 乗の間隔で拾う。
  local w = screen.w / BARS
  for i = 1, BARS do
    local k = math.floor((i / BARS) ^ 2 * 511) + 1
    local level = audio.spectrum(k)
    local h = level * screen.h * 0.8
    color(0.2 + 0.8 * level, 0.5, 1 - 0.4 * level, 0.9)
    rect((i - 1) * w + 1, screen.h - h, w - 2, h)
  end
  -- 波形は 512 サンプル。0.5 が振幅 0。
  color(0.9, 1, 0.8, 0.9)
  local step = 4
  local px, py
  for i = 1, 512, step do
    local x = (i - 1) / 511 * screen.w
    local y = (1 - audio.wave(i)) * screen.h
    if px then
      line(px, py, x, y, 2)
    end
    px, py = x, y
  end
end
