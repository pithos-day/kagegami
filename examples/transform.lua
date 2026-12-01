-- 座標変換（translate・rotate・scale・push・pop）を使う壁紙。
-- 画面の中心のまわりを回る「惑星」と、そのまわりを回る「月」を、変換を入れ子にして描く。
-- 軌道と太陽は、縦につぶした座標系で描くので楕円になる。マウスを惑星に重ねると明るくなる。

local t = 0
local pi = math.pi

function update(dt)
  t = t + dt
end

function draw()
  local w, h = screen.w, screen.h
  local s = math.min(w, h)

  clear(0.03, 0.03, 0.06)

  push()
  translate(w / 2, h / 2)
  scale(1, 0.45) -- 軌道の面を斜めから見る（円が楕円になる）

  -- 軌道と太陽。線の太さも縦につぶれる。
  color(1, 1, 1, 0.15)
  arc(0, 0, s * 0.38, 0, 2 * pi, 2)
  color(1, 0.8, 0.4)
  radial(0, 0, s * 0.08, 1, 0.4, 0.1, 0)
  circle(0, 0, s * 0.08)

  for k = 0, 2 do
    -- 惑星の位置は、つぶした座標系の円周上の点を transformPoint で画面の座標に直して求め、
    -- origin で変換を戻してから、そこへ動かして描く（惑星そのものは真円で描く）。
    local a = t * (0.25 + k * 0.1) + k * 2.1
    local px, py = transformPoint(s * 0.38 * math.cos(a), s * 0.38 * math.sin(a))
    push()
    origin()
    translate(px, py)

    -- マウスの位置を惑星の座標系に戻して、当たり判定をする。
    local mx, my = inverseTransformPoint(mouse.x, mouse.y)
    local hit = mx * mx + my * my < (s * 0.03) ^ 2

    color(0.3 + 0.2 * k, 0.6, 1 - 0.2 * k, hit and 1 or 0.8)
    circle(0, 0, s * 0.03)

    -- 月: 惑星のまわりを回り、自分も回る四角形（rotate の下なので縁にアンチエイリアスが付く）。
    rotate(t * 1.5)
    translate(s * 0.06, 0)
    rotate(t * 3)
    color(0.9, 0.9, 0.85, 0.9)
    rect(-s * 0.008, -s * 0.008, s * 0.016, s * 0.016)
    pop()
  end
  pop()
end
