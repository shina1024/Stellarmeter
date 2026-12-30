# Stellarmeter

Windows で Rainmeter のスキン（`.ini`）をデスクトップに表示するアプリです。Rainmeter 本体の起動は不要です。**完全互換ではありません。** [互換性と制約](#互換性と制約)を確認してください。

## ビルドと起動

Rust の MSVC ツールチェーン、Visual Studio の C++ ビルドツール、Windows SDK（`fxc.exe` を含む）を用意し、リポジトリのルートで実行します。

```powershell
cargo build --release --locked
.\target\release\Stellarmeter.exe --manage
```

管理画面でスキンを選び、ダブルクリックで表示します。Ctrl+O でフォルダーを追加、F5 で再読み込み、Enter で表示と終了を切り替えられます。管理画面を閉じてもスキンは動き続けます。

### コマンドラインから使う

```powershell
cargo run -- examples/Clock.ini
cargo run -- --manage "$env:USERPROFILE\Documents\Rainmeter\Skins"
cargo run -- --desktop --click-through examples/Clock.ini examples/Day.ini
cargo run -- --allow-script examples/Calendar.ini
```

- スキンをコピーするときは、画像やスクリプトを含む `@Resources` も元の配置のまま残してください。
- 引数を省略すると、インストール済みの illustro の時計を探し、見つからなければ [examples/Clock.ini](examples/Clock.ini) を開きます。illustro は同梱していません。
- `--desktop` はスキンを最背面に置きます。`--click-through` はクリックを背後に通すため、位置を調整するときは外してください。表示位置は `%LOCALAPPDATA%\Stellarmeter` に保存されます。

## スキンに許可する操作

以下の操作は既定で無効です。信頼できるスキンに必要なものだけを指定してください。

| オプション | 許可する操作 |
| --- | --- |
| `--allow-launch` | URL・ファイル・プログラムの起動、RunCommand、WAV 再生、ごみ箱の操作、キーやウィンドウメッセージの送信 |
| `--allow-web` | WebParser の通信とダウンロード、Ping、歌詞取得、WebNowPlaying・GPMDP との通信 |
| `--allow-script` | Lua スクリプトの実行 |
| `--allow-write` | 設定やファイルの書き込み、壁紙の変更、ドラッグ＆ドロップによる移動・削除など |
| `--allow-clipboard` | PluginClipboard によるクリップボードのテキスト取得。履歴はスキンを閉じると破棄されます |

**外部プラグイン DLL はプレビューや `--check` でも読み込まれ、ネイティブコードが実行されます。** DLL の入手元を確認してください。追加の検索先は環境変数 `STELLARMETER_PLUGIN_DIR` にローカルの絶対パスで指定できます。

## 互換性と制約

`AppVersion` が Rainmeter 5.0.2.5423 より新しいバージョンを要求するスキンは読み込めません。未対応のオプションはエラーにならず無視されることがあります。

### 表示と入力

- **文字と画像** — フォントによって字形や改行位置が変わります。独自フォント、インライン書式、回転、マスクを含む表示では描画経路が変わり、色や拡大時の見え方に差が出ることがあります。
- **ローカルフォント** — 64 MiB 以下の TTF・OTF を同じプロセス内のスキンで共有します。差し替え後はアプリを再起動してください。
- **Container と SVG** — `Container` の入れ子と SVG の外部画像は使えません。SVG の `<text>`、フィルター、マスクは Rainmeter と同様に描画されません。
- **テキスト入力** — `TextEdit` の編集には `AccurateText=1` または `SyntaxVersion=2` が必要です。`InputText` は `AlwaysOnTop=2` と併用できません。パスワード表示でもスキンは入力値を読み取れます。
- **ウィンドウ効果** — Windows 10/11 では旧 Aero Blur 命令に描画効果はありません。FrostedGlass の表示は Windows のバージョンと透明効果の設定に依存します。
- **操作** — `!LsBoxHook` は受理しても何も行いません。`!SendKey` はメディアキーと音量キーに限ります。`!Delay` の待ち時間は最短 16 ミリ秒です。

### スクリプトとプラグイン

- **Lua** — Lua 5.1 を使用します。LuaJIT 固有の機能、`io.popen`、`os.execute`、`package`、`debug` は未対応です。ファイル操作は `#ROOTCONFIGPATH#` 配下に限ります。`ScriptFile` と `dofile` は各 1 MiB 以下、メモリは環境ごとに 16 MiB までです。命令数や実行時間の上限を超えると中断します。
- **外部 DLL** — `Plugin` は読み込み時に確定し、`!SetOption` では切り替えられません。DLL の読み込みに失敗すると通常表示ではエラーを記録して他の更新を続けます。内蔵実装と外部 DLL の動作は一致しない場合があります。
- **ConfigActive・Chameleon** — ConfigActive が認識するのは同じプロセスのスキンです。内蔵の Chameleon は静止壁紙またはローカル画像を使い、モニター配置やウィンドウ位置に応じた切り抜き補正は行いません。
- **メディア連携** — Windows／Spotify（SMTC）ではファイル名、年、評価、音量を取得できず、評価・音量の変更やプレーヤーの起動・終了もできません。iTunes は互換性の検証対象外です。

### ファイル・通信・実行上限

| 対象 | 制約 |
| --- | --- |
| WebParser | 取得は 4 MiB、12 秒まで。Cookie ストアと永続 HTTP キャッシュはありません。`ProxyServer=/auto` は Windows の静的プロキシ設定を使います。`DownloadFile` の保存先はスキン内の同名フォルダー配下です |
| レイアウト | `%LOCALAPPDATA%\Stellarmeter\Layouts` と `%APPDATA%\Rainmeter\Layouts` 内の通常フォルダーが対象です。`@Backup` は保存名に使えません |
| ファイル走査・Quote | ローカルパスを対象に再解析ポイントを除外します。走査は 1 回 25 万項目、Quote のテキストは 8 MiB までです |
| `!WriteKeyValue` | `#SKINSPATH#` または `#SETTINGSPATH#` 内の既存のローカルファイル（16 MiB 以下）が対象です。元の文字コードに変換できない場合は書き込みません |
| `!ActivateConfig` | `#SKINSPATH#` 配下に限定し、親ディレクトリへの移動、リンク、`@Resources`、`@Vault` は使えません |
| 命令の実行 | 操作・更新 1 回につき 1,024 命令まで。スキン間ではキューが空になるまでに 256 回の送信、合計 4,096 件までです |
| 正規表現 | PCRE2 の照合 1 回につきマッチ処理 100 万回、深さ 1,000、ヒープ 8 MiB までです |

## スキンの検査

```powershell
cargo run -- --check examples
cargo run -- --check examples/Clock.ini
```

`--check` は INI の読み込み、初回更新、画像のデコード、Lua の構文を検査します。フォルダーを指定するとサブフォルダーも検索し、失敗したファイルと理由を表示します。全件成功で終了コード 0、失敗または対象なしで 1 を返します。

プレビューと検査では Lua の実行、外部アプリの起動、WebParser の通信、スキンからのファイル書き込みを行いません。**検査に合格しても、実際の描画やマウス操作、すべてのオプションの互換性は確認できません。**

## 開発時の検証

```powershell
cargo fmt --all --check
cargo test --locked
cargo clippy --locked --all-features --all-targets -- -D warnings
```

[サンプルスキン](examples/) · [管理画面の設計](DESIGN.md) · [サードパーティーのライセンス](THIRD_PARTY_NOTICES.md)
