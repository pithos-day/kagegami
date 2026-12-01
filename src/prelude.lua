-- 描画関数の本体。ffi で Rust 側の頂点バッファーに直接書き込む。
--
-- 安全のための約束:
-- * ffi とバッファーのポインターは、このチャンクの引数（= upvalue）としてだけ持つ。
--   壁紙スクリプトからは debug / getfenv が無いので届かない。
-- * このチャンクは空の環境で動かすので、グローバルを参照しない（壁紙側で書き換えられても影響しない）。
-- * 頂点を書く前に必ず残り容量を確かめる。満杯なら Rust 側へ渡してから書く。
-- * 返す関数は何も返さない（cdata を壁紙側に渡さない）。imagesize だけは数を 2 つ返す。
-- * 画像は図形と別のバッファーに書く。書き込み済みの画像は、書き込み済みの図形より必ず前に描くもの
--   （画像を書く前に、書き込み済みの図形を渡す）。なので渡すときは、いつも画像を先に渡す。

local ffi, ptr, image_ptr, CAP, take, take_images, rust_clear, rust_blend, images,
  sqrt, cos, sin, error, type, select = ...

ffi.cdef [[
typedef struct {
  float px, py;
  float lx, ly;
  float sx, sy;
  float e, k, gx, gy;
  uint32_t c, c2;
} kagegami_vertex;
typedef union { uint8_t b[4]; uint32_t u; } kagegami_rgba;
typedef struct {
  float px, py;
  float u, v;
  float lx, ly;
  float hx, hy;
  uint8_t r, g, b, a;
} kagegami_image_vertex;
]]

local buf = ffi.cast("kagegami_vertex *", ptr)
local ibuf = ffi.cast("kagegami_image_vertex *", image_ptr)
ptr, image_ptr = nil, nil

-- 名前 → 番号（0 始まり）と、番号 + 1 → 幅・高さ。
local IMAGE_INDEX, IMAGE_W, IMAGE_H = images.index, images.w, images.h
images = nil

-- render.rs の AA_PAD / FILL_RADIUS / MIN_HALF_SIZE / MAX_MITER / MIN_EDGE と同じ値。
local AA_PAD = 1.0
local FILL_RADIUS = 8192.0
local MIN_HALF_SIZE = 1e-4
local MAX_MITER = 1000.0
local MIN_EDGE = 1e-4
local PI = 3.14159265358979

-- 図形の種類（render.rs の KIND_*）。
local CAPSULE, BOX, ELLIPSE, ARC, POLYGON, RADIAL = 0, 1, 2, 3, 4, 16

-- polygon の頂点の数の上限。
local MAX_VERTICES = 1024

local n = 0 -- 書き込み済みの図形の頂点数
local ni = 0 -- 書き込み済みの画像の頂点数
local cur = -1 -- 書き込み済みの画像の番号
local cr, cg, cb, ca = 255, 255, 255, 255
-- グラデーション: gmode は 0（なし）・1（線形）・2（放射状）。終わりの色は cr2〜ca2。
-- 線形は t = (x - gx0) * gdx + (y - gy0) * gdy、放射状は ((x - gx0) * gdx, (y - gy0) * gdx) の長さが t。
local gmode = 0
local gx0, gy0, gdx, gdy = 0, 0, 0, 0
local cr2, cg2, cb2, ca2 = 255, 255, 255, 255

-- 図形の頂点には、色を 4 バイトまとめて 1 回で書く（render.rs の Vertex の color・color2）。
local rgba = ffi.new("kagegami_rgba")
local function pack(r, g, b, a)
  local p = rgba
  p.b[0], p.b[1], p.b[2], p.b[3] = r, g, b, a
  return p.u
end
local cpk = pack(255, 255, 255, 255) -- color の色
local cpk2 = cpk -- グラデーションの終わりの色
local WHITE = cpk

local function flush_images()
  if ni > 0 then
    take_images(ni, cur)
    ni = 0
  end
end

local function flush()
  flush_images()
  if n > 0 then
    take(n)
    n = 0
  end
end

local function reserve()
  if n + 4 > CAP then
    flush()
  end
end

-- 0〜1 を 0〜255 に。NaN や範囲外も必ず 0〜255 に収める。
local function to_u8(v)
  if not (v > 0) then return 0 end
  if v >= 1 then return 255 end
  return v * 255 + 0.5
end

local function num(v, name)
  if type(v) ~= "number" then
    error(name .. ": number expected, got " .. type(v), 3)
  end
  return v
end

-- 決まった数より後ろの引数（...）が、すべて nil でなければエラーにする。
-- 後ろに付いた nil は数えないので、変数が nil のまま渡しても省略と同じになる。
local function too_many(name, max, ...)
  for i = 1, select("#", ...) do
    if select(i, ...) ~= nil then
      error(name .. ": too many arguments (max " .. max .. ")", 3)
    end
  end
end

-- 図形の頂点を 1 つ書く。k は図形の種類、e は図形ごとの値（render.rs の Vertex の param[0]）。
local function put(px, py, lx, ly, sx, sy, k, e)
  local v = buf[n]
  v.px, v.py, v.lx, v.ly, v.sx, v.sy, v.e = px, py, lx, ly, sx, sy, e
  v.c = cpk
  if gmode == 0 then
    v.k, v.gx, v.gy, v.c2 = k, 0, 0, cpk
  else
    if gmode == 1 then
      v.k, v.gx, v.gy = k, (px - gx0) * gdx + (py - gy0) * gdy, 0
    else
      v.k, v.gx, v.gy = k + RADIAL, (px - gx0) * gdx, (py - gy0) * gdx
    end
    v.c2 = cpk2
  end
  n = n + 1
end

local function circle_at(x, y, r)
  if not (r > 0) then r = 0 end
  local e = r + AA_PAD
  reserve()
  put(x - e, y - e, -e, -e, 0, r, CAPSULE, 0)
  put(x + e, y - e, e, -e, 0, r, CAPSULE, 0)
  put(x - e, y + e, -e, e, 0, r, CAPSULE, 0)
  put(x + e, y + e, e, e, 0, r, CAPSULE, 0)
end

local api = {}

-- どの描画関数も、決まった数より多い引数はエラーにする（後ろに付いた nil は数えない）。

function api.color(r, g, b, a, ...)
  if select("#", ...) > 0 then too_many("color", 4, ...) end
  cr = to_u8(num(r, "color"))
  cg = to_u8(num(g, "color"))
  cb = to_u8(num(b, "color"))
  ca = a == nil and 255 or to_u8(num(a, "color"))
  cpk = pack(cr, cg, cb, ca)
  gmode = 0
end

-- グラデーションの終わりの色を決める。直接 api.* から呼ぶ（エラーの位置を呼び出し元にするため）。
local function end_color(name, r, g, b, a)
  cr2 = to_u8(num(r, name))
  cg2 = to_u8(num(g, name))
  cb2 = to_u8(num(b, name))
  ca2 = a == nil and 255 or to_u8(num(a, name))
  cpk2 = pack(cr2, cg2, cb2, ca2)
end

-- 始点 (x1, y1) が color の色、終点 (x2, y2) が引数の色の線形のグラデーション。次の color まで効く。
-- 始点と終点が同じ（や NaN）なら、終わりの色で塗る。
function api.gradient(x1, y1, x2, y2, r, g, b, a, ...)
  if select("#", ...) > 0 then too_many("gradient", 8, ...) end
  num(x1, "gradient"); num(y1, "gradient"); num(x2, "gradient"); num(y2, "gradient")
  num(r, "gradient"); num(g, "gradient"); num(b, "gradient")
  if a ~= nil then num(a, "gradient") end
  end_color("gradient", r, g, b, a)
  local dx, dy = x2 - x1, y2 - y1
  local len2 = dx * dx + dy * dy
  if not (len2 > 1e-12 and len2 < 1e300 and x1 == x1 and y1 == y1) then
    gmode = 0
    cr, cg, cb, ca, cpk = cr2, cg2, cb2, ca2, cpk2
    return
  end
  gmode = 1
  gx0, gy0, gdx, gdy = x1, y1, dx / len2, dy / len2
end

-- 中心 (x, y) が color の色、半径 radius の円周が引数の色の放射状のグラデーション。次の color まで効く。
-- 半径が 0 以下（や NaN）なら、終わりの色で塗る。
function api.radial(x, y, radius, r, g, b, a, ...)
  if select("#", ...) > 0 then too_many("radial", 7, ...) end
  num(x, "radial"); num(y, "radial"); num(radius, "radial")
  num(r, "radial"); num(g, "radial"); num(b, "radial")
  if a ~= nil then num(a, "radial") end
  end_color("radial", r, g, b, a)
  if not (radius > 1e-6 and radius < 1e300 and x == x and y == y) then
    gmode = 0
    cr, cg, cb, ca, cpk = cr2, cg2, cb2, ca2, cpk2
    return
  end
  gmode = 2
  gx0, gy0, gdx = x, y, 1 / radius
end

function api.circle(x, y, r, ...)
  if select("#", ...) > 0 then too_many("circle", 3, ...) end
  circle_at(num(x, "circle"), num(y, "circle"), num(r, "circle"))
end

function api.line(x1, y1, x2, y2, w, ...)
  if select("#", ...) > 0 then too_many("line", 5, ...) end
  num(x1, "line"); num(y1, "line"); num(x2, "line"); num(y2, "line")
  local hw = (w == nil and 1 or num(w, "line")) * 0.5
  if not (hw > 0) then hw = 0 end
  local dx, dy = x2 - x1, y2 - y1
  local len = sqrt(dx * dx + dy * dy)
  if not (len >= 1e-4) then
    return circle_at(x1, y1, hw)
  end
  local ux, uy = dx / len, dy / len
  local nx, ny = -uy, ux
  local e = hw + AA_PAD
  reserve()
  put(x1 - ux * e - nx * e, y1 - uy * e - ny * e, -e, -e, len, hw, CAPSULE, 0)
  put(x2 + ux * e - nx * e, y2 + uy * e - ny * e, len + e, -e, len, hw, CAPSULE, 0)
  put(x1 - ux * e + nx * e, y1 - uy * e + ny * e, -e, e, len, hw, CAPSULE, 0)
  put(x2 + ux * e + nx * e, y2 + uy * e + ny * e, len + e, e, len, hw, CAPSULE, 0)
end

-- 中心 (cx, cy)、半分の大きさ (hx, hy) の箱を angle 回した四角形（AA の分だけ広げる）。
local function rotated_box(cx, cy, hx, hy, angle, k)
  local c, s = cos(angle), sin(angle)
  local ex, ey = hx + AA_PAD, hy + AA_PAD
  reserve()
  -- ローカル座標 (lx, ly) を (cx + lx*c - ly*s, cy + lx*s + ly*c) に置く。
  put(cx - ex * c + ey * s, cy - ex * s - ey * c, -ex, -ey, hx, hy, k, 0)
  put(cx + ex * c + ey * s, cy + ex * s - ey * c, ex, -ey, hx, hy, k, 0)
  put(cx - ex * c - ey * s, cy - ex * s + ey * c, -ex, ey, hx, hy, k, 0)
  put(cx + ex * c - ey * s, cy + ex * s + ey * c, ex, ey, hx, hy, k, 0)
end

-- angle を渡したときは、値が 0 でも回転した矩形として描く（縁にアンチエイリアスが付く）。
-- 0 をまたいで回したときに、0 の瞬間だけ縁の見た目が変わらないようにするため。
local function rotated_rect(x, y, w, h, angle)
  local hx = (w < 0 and -w or w) * 0.5
  local hy = (h < 0 and -h or h) * 0.5
  -- NaN もここで弾く。
  if not (hx >= MIN_HALF_SIZE and hy >= MIN_HALF_SIZE) then return end
  rotated_box(x + w * 0.5, y + h * 0.5, hx, hy, angle, BOX)
end

function api.rect(x, y, w, h, angle, ...)
  if select("#", ...) > 0 then too_many("rect", 5, ...) end
  num(x, "rect"); num(y, "rect"); num(w, "rect"); num(h, "rect")
  if angle ~= nil then
    return rotated_rect(x, y, w, h, num(angle, "rect"))
  end
  reserve()
  put(x, y, 0, 0, 0, FILL_RADIUS, CAPSULE, 0)
  put(x + w, y, 0, 0, 0, FILL_RADIUS, CAPSULE, 0)
  put(x, y + h, 0, 0, 0, FILL_RADIUS, CAPSULE, 0)
  put(x + w, y + h, 0, 0, 0, FILL_RADIUS, CAPSULE, 0)
end

-- 中心 (x, y)、半径 (rx, ry) の楕円。angle を渡すと中心のまわりに回す（rect と同じ向き）。
-- 半径が MIN_HALF_SIZE より小さい（や NaN）なら描かない。
function api.ellipse(x, y, rx, ry, angle, ...)
  if select("#", ...) > 0 then too_many("ellipse", 5, ...) end
  num(x, "ellipse"); num(y, "ellipse"); num(rx, "ellipse"); num(ry, "ellipse")
  if angle == nil then
    angle = 0
  else
    num(angle, "ellipse")
  end
  if not (rx >= MIN_HALF_SIZE and ry >= MIN_HALF_SIZE) then return end
  rotated_box(x, y, rx, ry, angle, ELLIPSE)
end

-- 中心 (x, y)、半径 r の円の、角度 start から sweep だけの弧を、太さ width（省略すると 1）で描く。
-- 端は丸い。sweep が負なら反対向き、絶対値が 2π 以上なら輪になる。
function api.arc(x, y, r, start, sweep, width, ...)
  if select("#", ...) > 0 then too_many("arc", 6, ...) end
  num(x, "arc"); num(y, "arc"); num(r, "arc"); num(start, "arc"); num(sweep, "arc")
  local hw = (width == nil and 1 or num(width, "arc")) * 0.5
  if not (hw > 0) then hw = 0 end
  if not (r >= 0) then r = 0 end
  local half = (sweep < 0 and -sweep or sweep) * 0.5
  local mid = start + sweep * 0.5
  -- NaN をここで弾く（mid が NaN なら sweep か start が NaN）。
  if not (mid == mid) then return end
  if half > PI then half = PI end
  local sm, cm = sin(mid), cos(mid)
  local sx = half >= PI * 0.5 and 1 or sin(half)
  local x1 = r * sx + hw + AA_PAD
  local y0 = r * cos(half) - hw - AA_PAD
  local y1 = r + hw + AA_PAD
  reserve()
  -- ローカルの +y が弧の真ん中の向き (cos mid, sin mid)、+x が (-sin mid, cos mid)。
  put(x + x1 * sm + y0 * cm, y - x1 * cm + y0 * sm, -x1, y0, r, hw, ARC, half)
  put(x - x1 * sm + y0 * cm, y + x1 * cm + y0 * sm, x1, y0, r, hw, ARC, half)
  put(x + x1 * sm + y1 * cm, y - x1 * cm + y1 * sm, -x1, y1, r, hw, ARC, half)
  put(x - x1 * sm + y1 * cm, y + x1 * cm + y1 * sm, x1, y1, r, hw, ARC, half)
end

-- 多角形の作業用（呼ぶたびに作らないように使い回す）。0 始まり。
local function scratch() return ffi.new("double[?]", MAX_VERTICES) end
local vx, vy = scratch(), scratch() -- 頂点
-- 辺 k（頂点 k → k + 1）の外向きの単位法線と、距離 enx * x + eny * y - ec
local enx, eny, ec = scratch(), scratch(), scratch()
local qx, qy = scratch(), scratch() -- 外側へ広げた頂点

-- vx, vy の m 個の頂点の凸多角形を描く。外周を AA_PAD だけ広げ、頂点 0 から扇形に分割した三角形を、
-- 1 つずつ四角形（4 つ目の頂点を 3 つ目と重ねる）として描く。render.rs の Batch::polygon と同じ計算。
local function fill_polygon(m)
  -- 隣と近すぎる頂点を除く（最後と最初も）。
  local cnt = 1
  for i = 1, m - 1 do
    local dx, dy = vx[i] - vx[cnt - 1], vy[i] - vy[cnt - 1]
    if dx * dx + dy * dy >= MIN_EDGE * MIN_EDGE then
      vx[cnt], vy[cnt] = vx[i], vy[i]
      cnt = cnt + 1
    end
  end
  while cnt > 1 do
    local dx, dy = vx[0] - vx[cnt - 1], vy[0] - vy[cnt - 1]
    if dx * dx + dy * dy >= MIN_EDGE * MIN_EDGE then break end
    cnt = cnt - 1
  end
  if cnt < 3 then return end
  local area2 = 0
  for i = 0, cnt - 1 do
    local j = i + 1
    if j == cnt then j = 0 end
    area2 = area2 + vx[i] * vy[j] - vx[j] * vy[i]
  end
  -- NaN もここで弾く。
  local sign
  if area2 > 1e-6 then
    sign = 1
  elseif area2 < -1e-6 then
    sign = -1
  else
    return
  end
  for i = 0, cnt - 1 do
    local j = i + 1
    if j == cnt then j = 0 end
    local dx, dy = vx[j] - vx[i], vy[j] - vy[i]
    local len = sqrt(dx * dx + dy * dy)
    local nx, ny = dy / len * sign, -dx / len * sign
    enx[i], eny[i], ec[i] = nx, ny, nx * vx[i] + ny * vy[i]
  end
  local minm = 2 / (MAX_MITER * MAX_MITER)
  for k = 0, cnt - 1 do
    local p = k == 0 and cnt - 1 or k - 1
    local ax, ay, bx, by = enx[p], eny[p], enx[k], eny[k]
    local d = 1 + ax * bx + ay * by
    if d < minm then d = minm end
    local s = AA_PAD / d
    qx[k], qy[k] = vx[k] + (ax + bx) * s, vy[k] + (ay + by) * s
  end
  local l = cnt - 1
  local la, lb, lc, fa, fb, fc = enx[l], eny[l], ec[l], enx[0], eny[0], ec[0]
  for i = 1, cnt - 2 do
    local p, j = i - 1, i + 1
    local pa, pb, pc = enx[p], eny[p], ec[p]
    local ia, ib, ic = enx[i], eny[i], ec[i]
    local ja, jb, jc = enx[j], eny[j], ec[j]
    reserve()
    for v = 0, 3 do
      local k = v == 0 and 0 or (v == 1 and i or j)
      local x, y = qx[k], qy[k]
      put(x, y,
        la * x + lb * y - lc, fa * x + fb * y - fc,
        pa * x + pb * y - pc, ia * x + ib * y - ic,
        POLYGON, ja * x + jb * y - jc)
    end
  end
end

-- 三角形だけを描く。fill_polygon(3) と同じ計算を、ループを使わずに書いたもの（速さのため）。
local function miter(x, y, ax, ay, bx, by)
  local d = 1 + ax * bx + ay * by
  local minm = 2 / (MAX_MITER * MAX_MITER)
  if d < minm then d = minm end
  local s = AA_PAD / d
  return x + (ax + bx) * s, y + (ay + by) * s
end

local function fill_triangle(x1, y1, x2, y2, x3, y3)
  local dx0, dy0 = x2 - x1, y2 - y1
  local dx1, dy1 = x3 - x2, y3 - y2
  local dx2, dy2 = x1 - x3, y1 - y3
  local l0 = sqrt(dx0 * dx0 + dy0 * dy0)
  local l1 = sqrt(dx1 * dx1 + dy1 * dy1)
  local l2 = sqrt(dx2 * dx2 + dy2 * dy2)
  -- 近すぎる頂点があれば描かない（fill_polygon では 1 つにまとめて、頂点が 3 つ未満になる）。
  if not (l0 >= MIN_EDGE and l1 >= MIN_EDGE and l2 >= MIN_EDGE) then return end
  local area2 = (x1 * y2 - x2 * y1) + (x2 * y3 - x3 * y2) + (x3 * y1 - x1 * y3)
  local sign
  if area2 > 1e-6 then
    sign = 1
  elseif area2 < -1e-6 then
    sign = -1
  else
    return
  end
  local ax, ay = dy0 / l0 * sign, -dx0 / l0 * sign
  local bx, by = dy1 / l1 * sign, -dx1 / l1 * sign
  local cx, cy = dy2 / l2 * sign, -dx2 / l2 * sign
  local ac, bc, cc = ax * x1 + ay * y1, bx * x2 + by * y2, cx * x3 + cy * y3
  local q0x, q0y = miter(x1, y1, cx, cy, ax, ay)
  local q1x, q1y = miter(x2, y2, ax, ay, bx, by)
  local q2x, q2y = miter(x3, y3, bx, by, cx, cy)
  reserve()
  -- 距離は (辺 2, 辺 0, 辺 0, 辺 1, 辺 2)。fill_polygon の i = 1 のときと同じ並び。
  local d0, d1, d2 = ax * q0x + ay * q0y - ac, bx * q0x + by * q0y - bc, cx * q0x + cy * q0y - cc
  put(q0x, q0y, d2, d0, d0, d1, POLYGON, d2)
  d0, d1, d2 = ax * q1x + ay * q1y - ac, bx * q1x + by * q1y - bc, cx * q1x + cy * q1y - cc
  put(q1x, q1y, d2, d0, d0, d1, POLYGON, d2)
  d0, d1, d2 = ax * q2x + ay * q2y - ac, bx * q2x + by * q2y - bc, cx * q2x + cy * q2y - cc
  put(q2x, q2y, d2, d0, d0, d1, POLYGON, d2)
  put(q2x, q2y, d2, d0, d0, d1, POLYGON, d2)
end

function api.triangle(x1, y1, x2, y2, x3, y3, ...)
  if select("#", ...) > 0 then too_many("triangle", 6, ...) end
  num(x1, "triangle"); num(y1, "triangle"); num(x2, "triangle")
  num(y2, "triangle"); num(x3, "triangle"); num(y3, "triangle")
  fill_triangle(x1, y1, x2, y2, x3, y3)
end

-- polygon の引数を写す表（1 始まり、使い回す）。{...} や変数の番号の select は JIT コンパイルされず、
-- 呼び出し元のループごとインタープリターで動いて遅い。引数が少ないときは、8 個ずつ固定の引数で
-- 受け取って写す（残りを渡し直すので、引数の数の 2 乗に比例する。多いときは {...} で写す）。
local args = {}
local GRAB_MAX = 64
local function grab(k, x1, x2, x3, x4, x5, x6, x7, x8, ...)
  local a = args
  a[k], a[k + 1], a[k + 2], a[k + 3] = x1, x2, x3, x4
  a[k + 4], a[k + 5], a[k + 6], a[k + 7] = x5, x6, x7, x8
  if select("#", ...) > 0 then return grab(k + 8, ...) end
end
local function grab_many(c, ...)
  local t, a = { ... }, args
  for i = 1, c do a[i] = t[i] end
end

-- polygon(x1, y1, x2, y2, ...): 凸多角形。頂点は 3〜MAX_VERTICES 個。凸かは確かめない。
function api.polygon(...)
  local c = select("#", ...)
  if c > 2 * MAX_VERTICES + 64 then
    error("polygon: too many vertices (max " .. MAX_VERTICES .. ")", 2)
  end
  if c <= GRAB_MAX then
    grab(1, ...)
  else
    grab_many(c, ...)
  end
  local a = args
  -- 後ろに付いた nil は数えない。
  while c > 0 and a[c] == nil do c = c - 1 end
  if c % 2 ~= 0 then
    error("polygon: odd number of coordinates", 2)
  end
  local m = c / 2
  if m < 3 then
    error("polygon: at least 3 vertices expected, got " .. m, 2)
  end
  if m > MAX_VERTICES then
    error("polygon: too many vertices (max " .. MAX_VERTICES .. ")", 2)
  end
  for i = 0, m - 1 do
    vx[i], vy[i] = num(a[2 * i + 1], "polygon"), num(a[2 * i + 2], "polygon")
  end
  fill_polygon(m)
end

-- 画像の名前を番号にする。直接 api.* から呼ぶ（エラーの位置を呼び出し元にするため）。
local function image_index(name, fname)
  local i = IMAGE_INDEX[name]
  if i ~= nil then return i end
  if type(name) ~= "string" then
    error(fname .. ": image name expected, got " .. type(name), 3)
  end
  error(fname .. ": unknown image \"" .. name .. "\" (declare it with -- @image)", 3)
end

local function put_image(px, py, u, v, lx, ly, hx, hy)
  local p = ibuf[ni]
  p.px, p.py, p.u, p.v, p.lx, p.ly, p.hx, p.hy = px, py, u, v, lx, ly, hx, hy
  p.r, p.g, p.b, p.a = cr, cg, cb, ca
  ni = ni + 1
end

-- 画像の頂点を書く前に、順番を保つために渡すものを渡し、空きを作る。
local function reserve_image(i)
  if n > 0 then
    flush()
  elseif i ~= cur then
    flush_images()
  end
  if ni + 4 > CAP then flush_images() end
  cur = i
end

-- 画像 i の (u0, v0)〜(u1, v1) の部分を、(x, y, w, h) の矩形に描く。w・h が負なら裏返す。
-- angle を渡したときは、矩形の中心のまわりに回し、縁にアンチエイリアスを付ける（rect と同じ）。
local function draw_image(i, x, y, w, h, u0, v0, u1, v1, angle)
  if angle == nil then
    reserve_image(i)
    put_image(x, y, u0, v0, 0, 0, 0, 0)
    put_image(x + w, y, u1, v0, 0, 0, 0, 0)
    put_image(x, y + h, u0, v1, 0, 0, 0, 0)
    put_image(x + w, y + h, u1, v1, 0, 0, 0, 0)
    return
  end
  local hx = (w < 0 and -w or w) * 0.5
  local hy = (h < 0 and -h or h) * 0.5
  if not (hx >= MIN_HALF_SIZE and hy >= MIN_HALF_SIZE) then return end
  local cx, cy = x + w * 0.5, y + h * 0.5
  local c, s = cos(angle), sin(angle)
  local ex, ey = hx + AA_PAD, hy + AA_PAD
  -- ローカル座標 lx でのテクスチャー座標は uc + lx * du（w が負なら du も負で、裏返る）。
  local uc, vc = (u0 + u1) * 0.5, (v0 + v1) * 0.5
  local du, dv = (u1 - u0) / w, (v1 - v0) / h
  reserve_image(i)
  put_image(cx - ex * c + ey * s, cy - ex * s - ey * c, uc - ex * du, vc - ey * dv, -ex, -ey, hx, hy)
  put_image(cx + ex * c + ey * s, cy + ex * s - ey * c, uc + ex * du, vc - ey * dv, ex, -ey, hx, hy)
  put_image(cx - ex * c - ey * s, cy - ex * s + ey * c, uc - ex * du, vc + ey * dv, -ex, ey, hx, hy)
  put_image(cx + ex * c - ey * s, cy + ex * s + ey * c, uc + ex * du, vc + ey * dv, ex, ey, hx, hy)
end

-- image(name, x, y) / (name, x, y, angle) / (name, x, y, w, h) / (name, x, y, w, h, angle)
function api.image(name, x, y, a, b, c, ...)
  if select("#", ...) > 0 then too_many("image", 6, ...) end
  local i = image_index(name, "image")
  num(x, "image"); num(y, "image")
  local w, h, angle
  if b == nil and c == nil then
    w, h = IMAGE_W[i + 1], IMAGE_H[i + 1]
    if a ~= nil then angle = num(a, "image") end
  else
    w, h = num(a, "image"), num(b, "image")
    if c ~= nil then angle = num(c, "image") end
  end
  draw_image(i, x, y, w, h, 0, 0, 1, 1, angle)
end

-- subimage(name, sx, sy, sw, sh, x, y, w, h[, angle])。(sx, sy, sw, sh) は画像のピクセルで、
-- 画像の外は wrap の指定に従う。
function api.subimage(name, sx, sy, sw, sh, x, y, w, h, angle, ...)
  if select("#", ...) > 0 then too_many("subimage", 10, ...) end
  local i = image_index(name, "subimage")
  num(sx, "subimage"); num(sy, "subimage"); num(sw, "subimage"); num(sh, "subimage")
  num(x, "subimage"); num(y, "subimage"); num(w, "subimage"); num(h, "subimage")
  if angle ~= nil then num(angle, "subimage") end
  local iw, ih = IMAGE_W[i + 1], IMAGE_H[i + 1]
  draw_image(i, x, y, w, h, sx / iw, sy / ih, (sx + sw) / iw, (sy + sh) / ih, angle)
end

function api.imagesize(name, ...)
  if select("#", ...) > 0 then too_many("imagesize", 1, ...) end
  local i = image_index(name, "imagesize")
  return IMAGE_W[i + 1], IMAGE_H[i + 1]
end

function api.clear(r, g, b, ...)
  if select("#", ...) > 0 then too_many("clear", 3, ...) end
  -- clear より前の図形と画像は見えなくなるので捨てる。
  n, ni = 0, 0
  rust_clear(num(r, "clear"), num(g, "clear"), num(b, "clear"))
end

function api.blend(mode, ...)
  if select("#", ...) > 0 then too_many("blend", 1, ...) end
  -- 切り替える前に、それまでの図形と画像を前のモードの区間として渡す。
  flush()
  rust_blend(mode)
end

-- 以下は Rust 側だけが呼ぶ。
local host = {}

function host.begin()
  n, ni = 0, 0
  cr, cg, cb, ca, cpk = 255, 255, 255, 255, WHITE
  gmode = 0
end

host.finish = flush

return api, host
