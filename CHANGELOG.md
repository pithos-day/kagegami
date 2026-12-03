# 変更履歴

版ごとの変更を記録する。版の付け方は [Semantic Versioning](https://semver.org/lang/ja/) に従う。1.0.0 より前は、マイナーバージョンを上げるときに互換性のない変更を含むことがある。

## [0.3.0] - 2026-12-04

### 変更

- プロジェクト名を kagegami から moonshade に変えた。リポジトリは [pithos-day/moonshade](https://github.com/pithos-day/moonshade)。旧 URL は新 URL へリダイレクトされる（#158、#159）
  - バイナリ名・`--version` と usage の表示・ログの接頭辞が `moonshade` になる
  - layer-shell の namespace と、音声の取り込みのアプリ名が `moonshade` になる。コンポジターのルールやミキサーで名前を照合しているときは、書き換えが要る
  - 環境変数を `MOONSHADE_BENCH_FRAMES`・`MOONSHADE_BENCH_GLSL`・`MOONSHADE_DUMP_DIR`・`MOONSHADE_SHRINK_MIN_SHAPES`・`MOONSHADE_SHRINK_RATIO` にした。旧名（`KAGEGAMI_`）は読まない
  - 3D ノイズ（`noise3d-grey`・`noise3d-rgba`）の中身は変わらない

## [0.2.0] - 2026-12-02

### 追加

- `-m`（`--memory`）で、Lua のヒープとデコードした画像の画素の上限を MiB で変えられる。既定は 1024（1GiB）、`0` で上限なし。詳しくは [docs/usage.md](docs/usage.md#メモリーの上限)（#139）

### 変更

- Lua のヒープに、出力ごとに 1GiB の上限を付けた。超えると `not enough memory` のエラーになる（#127）
- 壁紙 1 つでデコードする画像の画素（横 × 縦 × 4 バイト）の合計に、1GiB の上限を付けた。zip から展開する量は、同じファイルも読むたびに数える（#131）
- zip でない壁紙では、壁紙のファイルと、そこから指定したファイルを、普通のファイルだけ、1 つ 256MiB まで読む。デバイスファイル・FIFO・ディレクトリはエラーになる（#133）
- ブロックコメントを閉じたすぐ後ろの行コメントに書いた指定（`/* 説明 */ // @iChannel0 a.png` など）を、エラーにする。今までは読まれず、エラーにもならなかった（#150）
- kagegami が Lua の壁紙の `mouse`・`screen` を更新するとき、スクリプトが付けたメタテーブルの `__newindex` を呼ばない（#125）
- 図形の多いフレームの後、使わない頂点などの領域が 5 秒続いたら縮める（#140、#143）

### 修正

- `pcall` で捕まえたエラーの後に、解放済みの頂点の列に書き込めたり、未初期化の頂点が列に入ったりすることがあったのを直した（#130）

## [0.1.0] - 2026-12-01

最初のリリース。

### 追加

- wlr-layer-shell のレイヤー（既定は背景）に、EGL / GLES3 で壁紙を描く
- Lua（LuaJIT）の壁紙: 図形（線・円・矩形・楕円・円弧・三角形・凸多角形）とグラデーション・画像・座標変換・前のフレームの絵を残す `-- @keep`・キーボード・音・時刻・ノイズ。詳しくは [docs/lua.md](docs/lua.md)
- Shadertoy 形式の GLSL の壁紙: 画像・バッファー（Buffer A〜D）と Common・キューブマップ・Cubemap A・3D ノイズ・キーボード・音・`iMouse`。詳しくは [docs/shader.md](docs/shader.md)
- 壁紙をディレクトリか zip ファイルで渡せる
- 壁紙のファイルと、壁紙が使うファイルを保存すると読み直す
- オプション: `-o`（出力）・`-f`（フレームレートの上限）・`-s`（描画する解像度の倍率）・`-l`（レイヤー）・`-p`（負荷の表示）・`-h`・`-v`。詳しくは [README](README.md#使い方) と [docs/usage.md](docs/usage.md)
- 出力の小数の倍率（`wp_fractional_scale_v1`）に合わせて描く
- Lua の壁紙のサンドボックスと、暴走したスクリプトへの制限（読み込み 2 秒・毎フレーム 0.25 秒・1 フレーム 100 万図形、5 秒戻らなければ終了コード 3 で終了）。GLSL の壁紙は 1 フレームの GPU 時間が 0.25 秒を超えたら止める

[0.3.0]: https://github.com/pithos-day/moonshade/releases/tag/v0.3.0
[0.2.0]: https://github.com/pithos-day/moonshade/releases/tag/v0.2.0
[0.1.0]: https://github.com/pithos-day/moonshade/releases/tag/v0.1.0
