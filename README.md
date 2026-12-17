# Stellarmeter

Rust と GPUI で Rainmeter スキンを表示する Windows 向けの試作です。
最初の動作対象は illustro の Clock です。

## 起動

Windows の Rust MSVC 環境でリポジトリのルートから実行します。

```powershell
cargo run
cargo run -- examples/Clock.ini
cargo run -- "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\Clock\Clock.ini"
```

引数を省略すると、ユーザーの Documents、Program Files 内の Rainmeter の順に
illustro の Clock.ini を探します。見つからない場合は examples/Clock.ini を開きます。
Rainmeter 本体の起動は不要です。illustro は同梱していません。
背景画像を使う場合は Clock と同じ階層の @Resources フォルダーも必要です。
終了するには時計を選択して Alt+F4 を押します。

## 現在の対応範囲

- UTF-8 と BOM 付き UTF-16LE の INI、Variables の単純置換、MeterStyle
- Update、ローカル時刻の Time と chrono で解釈できる Format、単一 Measure の %1
- W と H を指定した String、SolidColor の Image、相対座標 r / R
- 原寸の背景画像と #@# の解決。背景の分割伸縮には未対応

透明な通常のポップアップとして表示します。デスクトップへの固定、クリック透過、
位置保存、Bang、Lua、DLL、その他の Measure は未実装です。
未対応のオプションは無視されることがあります。

## 検証

```powershell
cargo fmt --check
cargo test
cargo clippy --all-targets -- -D warnings
```
