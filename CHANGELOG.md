# 変更履歴

版ごとの変更を記録する。版の付け方は [Semantic Versioning](https://semver.org/lang/ja/) に従う。1.0.0 より前は、マイナーバージョンを上げるときに互換性のない変更を含むことがある。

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

[0.1.0]: https://github.com/pithos-day/kagegami/releases/tag/v0.1.0
