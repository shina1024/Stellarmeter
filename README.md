# Stellarmeter

Rust と GPUI で Rainmeter スキンを表示する Windows 向けの試作です。
illustro の Clock、System、Disk（1 Disk・2 Disks）、Recycle Bin、Welcome、Network、Google の全8ファイルで表示を確認しています。

## 起動

Windows で Rust の MSVC ツールチェーン、Visual Studio の C++ ビルドツール、Windows SDK を用意し、リポジトリのルートから実行します。GPUI 0.3 の Windows バックエンドは Direct3D 11 を使用します。リリースビルドには SDK 付属の `fxc.exe` が必要です。[GPUI の Windows 向け環境構築手順](https://github.com/zed-industries/gpui/blob/v0.3.0/docs/src/platforms/windows.md)も参照してください。

管理画面をリリース版で起動するには次を実行します。

```powershell
cargo build --release --locked
.\target\release\Stellarmeter.exe --manage
```

開発中は次のコマンドで直接起動できます。

```powershell
cargo run
cargo run -- examples/Clock.ini
cargo run -- examples/Notes.ini
cargo run -- examples/WorldClock.ini
cargo run -- examples/Files.ini
cargo run -- examples/Drive.ini
cargo run -- examples/Day.ini examples/Clock.ini examples/Counter.ini
cargo run -- examples/Dial.ini
cargo run -- examples/Pulse.ini
cargo run -- examples/Day.ini
cargo run -- examples/Agenda.ini
cargo run -- examples/Horizon.ini
cargo run -- examples/Svg.ini
cargo run -- examples/Counter.ini
cargo run -- examples/Focus.ini
cargo run -- examples/Media.ini
cargo run -- examples/AudioLevel.ini
cargo run -- examples/Studio/Controls/Controls.ini
cargo run -- examples/Stopwatch.ini
cargo run -- --allow-script examples/Calendar.ini
cargo run -- --desktop --click-through "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\System\System.ini"
cargo run -- "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\Clock\Clock.ini"
```

Drive.ini はシステムドライブの容量を表示します。Used と Free をクリックすると、使用量と空き容量が切り替わります。Bar メーターを Container にして、グラデーションの目盛りを割合に合わせて表示します。

Files.ini はサンプルのフォルダーを起点に、アイコン付きのファイル一覧を表示します。行をクリックしてフォルダーに入り、Up で戻ります。ホイールで1行ずつ、Previous と Next で5行ずつ移動します。Refresh で一覧を再取得します。

WorldClock.ini は現地時刻と日付、UTC、東京の時刻を表示します。右上の 24h と 12h をクリックして切り替えます。秒と午前・午後の表示にだけ小さい文字と別の色を使います。

Dial.ini は Shape で文字盤を描き、Roundline の針と外周の帯で現在時刻を表示します。

Pulse.ini は CPU とメモリの使用率を表示します。CPU の履歴をヒストグラムにし、2 系列の折れ線を重ねています。履歴は起動後の実測値で右端から埋まります。

Day.ini は時刻から一日の経過率を計算します。割合の行かバーを左クリックすると残り時間の割合に切り替わります。右クリックでスキンを再読み込みします。

Agenda.ini は文字列の長さに合わせて表示範囲を変える例です。本文または下段の案内を左クリックすると完了表示に、右クリックすると元に戻ります。

Horizon.ini は空に多色の LinearGradient、太陽と光に RadialGradient を使った夕景の時計です。時刻の左クリックで秒も表示し、右クリックで元に戻します。

Svg.ini はファイルとインラインの SVG を表示します。紋章またはバッジを左クリックするとアクセント色がオレンジに変わり、中クリックで元のミント色に戻ります。

Counter.ini は定期更新を使わず、+1、-1、Reset、またはバーをクリックして値を変えます。5 に達すると IfCondition で色と見出しを切り替えます。

Focus.ini の下段をクリックして文字を入力し、Enter で確定、Esc で取り消します。入力内容はメモリ内にのみ保持します。

Mouse.ini はポインターの移動・ドラッグ・ホイール・右クリックと、デスクトップ全体のクリック取得を試す例です。Capture next desktop click を押した後のクリック位置を表示し、Esc で取得を取り消します。

Media.ini は Windows の現在のメディアセッションから曲名、アーティスト、アルバム、再生位置、長さ、状態を表示します。Previous、Play / Pause、Next の各ボタンで再生を操作できます。Windows のメディアセッションを使うため、再生中のアプリがない場合は空の表示になります。

AudioLevel.ini は既定の出力デバイスの音声を解析し、左右の RMS、ピーク、8 個の対数周波数バンド、1 kHz 付近の FFT、デバイス名と形式を表示します。音声の再生開始と終了で OnAudioStartAction・OnAudioEndAction が切り替わります。

Studio の Controls.ini は操作パネルと時計を一緒に開きます。Load / unload で時計を開閉し、Next face または時計の時刻をクリックすると、時分のみの表示と秒・日付付きの表示を切り替えられます。Fade は表示・非表示の切り替え、Dim は半透明化、Restore は通常表示への復帰です。色見本を押すと時計の色が変わります。

Stopwatch.ini は Rotator の秒針、Bitmap の数字、Button の操作を組み合わせたストップウォッチです。左のボタンで計測を開始・一時停止・再開し、右のボタンでリセットします。数字は分と秒で、100 分経つと 00 分に戻ります。画像は `examples/@Resources/Stopwatch` にあります。

Calendar.ini は Lua で日付を計算し、今日に枠を付けます。左右の矢印で前後の月に移動し、下の Today で今月に戻ります。Lua が無効なときは起動方法を表示します。

引数を省略すると、ユーザーの Documents、Program Files 内の Rainmeter の順に
illustro の Clock.ini を探します。見つからない場合は examples/Clock.ini を開きます。
Rainmeter 本体の起動は不要です。illustro は同梱していません。
背景画像を使う場合は Clock と同じ階層の @Resources フォルダーも必要です。
複数の INI を空白区切りで渡すと、1 プロセスで個別のウィンドウを開きます。同じパスの重複を除き、初回は画面中央に並べます。個別に閉じても残りのスキンは動作し、最後のウィンドウを閉じると終了します。
通常起動でドラッグすると、スキンごとの座標を %LOCALAPPDATA%\Stellarmeter に保存します。
次回起動時には画面内にある座標を復元します。

- `--allow-launch` はスキンからの URL、ファイル、実行ファイルの起動、`Play`・`PlayLoop`・`PlayStop` による WAV 再生、RecycleManager の Recycle Bin 操作、`Measure=MediaKey`・`!SendKey` によるメディアキー・音量キーの送信、`Measure=WindowMessage` のメッセージ送信、`Measure=RunCommand` の実行を許可します。信頼できるスキンだけに指定してください。たとえば Google の検索をブラウザーで開くにはこのオプションが必要です。
- `--allow-web` は WebParser に HTTP・HTTPS での取得とダウンロード、Ping による ICMP の疎通確認を許可します。WebParser の `DownloadFile` はスキンフォルダー内の `DownloadFile` 配下にのみ保存します。指定しない場合、Network スキンの IP は N/A になり、通信速度は引き続き表示されます。ローカルの file URL は指定なしで読めます。
- `WebNowPlaying` の DLL がない場合は、`--allow-web` を指定すると内蔵アダプターが `127.0.0.1:8974` でブラウザー拡張の接続を受け付けます。WNPLIB revision 3 の再生情報、カバー画像、再生操作に対応します。ポートが使用中の場合は、解放されるまで自動で再試行します。
- `PlayerType=Cover` はカバー画像の一時ファイルのパスを返します。画像がない間は `DefaultPath` を返します。`--allow-write` を併用すると、スキンまたは設定フォルダー内の `CoverPath`（PNG、JPEG、WebP、BMP）へ画像をコピーし、そのパスを返します。相対パスの基準はスキンの INI ファイルがあるフォルダーです。コピーできない場合は一時ファイルのパスを返します。
- `GPMDPPlugin` の DLL がない場合は、`--allow-web` を指定すると Google Play Music Desktop Player の再生情報 API（`127.0.0.1:5672`）に接続します。曲名、アーティスト、アルバム、再生位置・時間、進捗、状態、音量、評価、ThemeType、ThemeColor を取得できます。`PlayerInfo=Queue` は現在曲からの相対位置を QueueLocation で、取得項目を QueueType で指定します。`SetSong +1` は次の曲、`SetSong 0` は先頭の曲を選択します。操作にはプレーヤー側の許可が必要です。認証情報は保存しません。`PlayerInfo=Cover` は HTTP または HTTPS の画像を一時ファイルに取得し、取得中は `DefaultPath` を返します。`--allow-write` を指定すると `CoverPath` に保存できます。
- `--desktop` は起動時に最背面に置き、クリックでのアクティブ化を抑えます。Win+D の Show desktop 中も表示を維持し、解除後は最背面に戻します。壁紙そのものへの埋め込みは行わず、Rainmeter と同じ Z オーダー方式で表示します。
- `--click-through` はウィンドウ全体のクリックを背後に通します。位置の調整はこのオプションを外して行います。
- `--allow-write` は `!WriteKeyValue` による設定ファイルの更新、`!SetWallpaper` と `!LoadLayout` の `Wallpaper.bmp` によるデスクトップ背景の変更、FileView の `IconPath` へのアイコン保存、DragDrop の Move・Copy・Delete・Shortcut、Lua の `SKIN:WriteTextFile` と `io.open` による書き込み、`os.rename` によるスキンのルート内の名前変更を許可します。信頼できるスキンだけに指定してください。プレビューと `--check` では無効です。
- `--allow-script` は表示するスキンの Lua 実行を許可します。信頼できるスキンだけに指定してください。`--manage --allow-script` でもプレビュー中の Lua は実行しません。
- `--allow-clipboard` は `PluginClipboard` を使うスキンにクリップボードのテキストを渡します。機密情報も読み取れるため、信頼できるスキンだけに指定してください。更新時に取得した履歴はメジャーの数だけメモリ上に保持し、スキンを閉じると破棄します。

終了するには起動した端末で Ctrl+C を押します。通常表示では Alt+F4 も使えます。

## スキン管理

```powershell
cargo run -- --manage
cargo run -- --manage examples
cargo run -- --manage "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro"
```

フォルダーを指定すると、その中の INI をサブフォルダーまで検索します。省略すると Documents 内の Rainmeter のスキン（見つからない場合は Program Files 内の既定スキン）と、作業フォルダーにある examples を一覧にします。

左の一覧から選ぶと右に実寸のプレビューが表示されます。大きいスキンはプレビュー内をスクロールできます。プレビューではクリック操作、WebParser の取得、外部起動は行いません。`--desktop`、`--click-through`、`--allow-web`、`--allow-launch` は管理画面から開くスキンに適用されます。

- 「デスクトップに表示」または一覧のダブルクリックでスキンを開きます。「表示中」で絞り込み、個別に閉じられます。
- 「フォルダーを追加」または Ctrl+O で、別のフォルダーを現在の一覧に追加します。追加はこの起動中だけ有効です。
- ↑・↓・Home・End で選択し、Enter で表示と終了を切り替えます。Tab と Shift+Tab で操作を選べます。
- F5 は選択中のスキンの再読み込み、Shift+F5 は一覧の再検索です。読み込みに失敗した場合は原因をプレビューに表示し、すでに表示中のスキンは維持します。
- 管理画面を閉じても、表示中のスキンは動き続けます。

## スキンの一括検査

```powershell
cargo run -- --check examples
cargo run -- --check "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro"
cargo run -- --check examples/Agenda.ini
```

`--check` はウィンドウを開かず、INI の読み込み、初回更新、画像のデコードを検査します。起動時のアクションも解析しますが、外部アプリの起動、サウンド再生と WebParser の取得は実行しません。外部プラグイン DLL の読み込みと初期化は行います。実際の文字の計測や描画、マウス操作、未対応オプションの網羅的な検出は対象外です。

フォルダーを指定すると配下の .ini を順番に検査します。@Resources、@Vault、ジャンクションなどの再解析ポイントは探索から除外します。失敗したファイルは理由を表示し、残りの検査を続けます。すべて成功した場合は終了コード 0、初期化エラーや対象がない場合は 1 です。

## 現在の対応範囲

- UTF-8、BOM 付きおよび BOM なしの UTF-16LE、Windows の既定の ANSI コードページの INI を読み込みます。改行は CRLF、LF、CR に対応します。同じファイル内で同名のセクションやキーが重複すると、最初の定義を使います。
- `@Include` は記述位置で展開します。読み込み先が存在しない場合はログに記録して続行します。変数の入れ子・エスケープ、`@Inherit`、`MeterStyle` に対応します。複数の親は `|` で区切り、後の親を優先します。存在しない親は無視します。
- サイズのない Image は相対配置の基準にできます。負の Padding、幅や高さが 0 の Container、Shape の自身の寸法参照と数式中の `||` に対応します。
- Windows の環境変数を `[%SystemDrive]` 形式で参照できます。既定の `SyntaxVersion=1` は従来の `%SystemDrive%` と Image の `Path` も扱います。
- `SyntaxVersion=2` は常に正確な文字計測を使用し、従来のパス指定には `ImagePath` を使います。通常のオプションにある `%変数名%` はそのまま残ります。先に処理する `[Variables]` 内と `@Include` は例外です。3 以上を指定したスキンは読み込み時にエラーを返します。
- `[Rainmeter]` の `AppVersion` は `5.0` や `5.0.2.5423` のドット区切り、および旧整数形式（`major * 1000000 + minor * 1000 + patch`）を解釈し、Rainmeter 5.0.2.5423 より新しいバージョンを要求するスキンを拒否します。数字とドット以外を含む値は Rainmeter と同じく無視します。
- `#@#`、`#CURRENTPATH#`、`#CURRENTFILE#`、`#CURRENTCONFIG#`、`#ROOTCONFIGPATH#` などのパス変数。`#SETTINGSPATH#` は `%LOCALAPPDATA%\Stellarmeter\`、`#PROGRAMPATH#` は実行ファイルのあるフォルダー、`#PROGRAMDRIVE#` はそのドライブ、`#PLUGINSPATH#` は `#PROGRAMPATH#Plugins\`、`#ADDONSPATH#` は `%LOCALAPPDATA%\Stellarmeter\Addons\` を指します。`#CONFIGEDITOR#` は Settings の `ConfigEditor`、未設定なら `.ini` に関連付けられたエディター（なければ `notepad.exe`）を返し、`DynamicVariables=1` で変更を追従します。
- Time の Format、FormatLocale、TimeZone、DaylightSavingTime、数値と日時文字列の TimeStamp、TimeStampFormat、`DSTStart`・`DSTEnd`・`DSTNextStart`・`DSTNextEnd`。`FormatLocale` 未指定時は英語、`Local` は OS のロケール、指定時は Windows のロケール名を使い、CRT の `wcsftime` 相当で整形します。`Format=locale-date` / `locale-time` は Windows のユーザー ロケールの日付・時刻書式を使います。`TimeZone` 指定時はローカルで夏時間が有効なら `DaylightSavingTime`（既定 1）に従って `DaylightBias` を反映します。`TimeStampFormat` はロケール名、`%c`・`%x`・`%X`・`%r`、`%#`・`%E`・`%O` 修飾子、ISO 週・通日・`%z`・`%Z` を Rainmeter 互換で解析し、`%z`・`%Z` は UTC に変換します。`TimeStampLocale` は既定が `C`、`Local` または Windows のロケール名を指定でき、`TimeStampFormat=locale-date` / `locale-time` はユーザー ロケールを使います。
- Update、複数の Measure を参照する %1・%2、時刻の `[MeasureName:TimeStamp]`
- Measure の文字列 `[Name]`、数値 `[Name:]`、桁数・倍率・割合（`[Name:/1024,2]`、`[Name:%,1]`）、MinValue、MaxValue、EncodeURL、EscapeRegExp
- Meter の X・Y・W・H・XW・YH 参照。たとえば `DynamicVariables=1` と `X=([Title:XW]+8)` を指定すると、Title の右端から 8 ピクセル空けて配置します。
- `[\9733]` と `[\x2605]` のような文字参照で記号を表示できます。`[\[#Glyph]]` や `[\[&Code]]` のように変数や Measure から文字コードを取得することもできます。
- String の W・H は省略した軸ごとに文字列を実測します。StringAlign の上下左右・中央揃え、空白区切りの単語の均等割り付け（Justify）、相対座標 r / R に対応します。ClipString=1 / 2 は文字幅に応じて改行し、収まらない部分に省略記号を付けます。ClipString=2 では ClipStringW・ClipStringH で上限を指定できます。
- 既定の文字組みでは文字間と左右・下部の余白を加味し、`AccurateText=1` でその余白を外します。文字幅の実測値は折り返しと相対配置にも使用します。
- String の `InlineSetting` と `InlinePattern` は番号付き指定と正規表現のキャプチャに対応します。Color、GradientColor、GradientColor1、Shadow、Face、Size、Weight、Case、CharacterSpacing、Italic、Oblique、Underline、Strikethrough、Typography、Stretch、None を組み合わせられます。OpenType 機能の効果はフォントによって異なります。グラデーションは一致した範囲ごと、折り返しや改行では行ごとに描きます。Shadow は色、透明度、位置とぼかしを指定できます。Stretch は DirectWrite と同じ 1〜9 の幅指定でテキストを横方向に伸縮します。
- String の Prefix、Postfix、TrailingSpaces、FontWeight と、StringEffect の Shadow・Border、FontEffectColor を扱います。フォントによって字形や改行位置が Rainmeter と異なる場合があります。
- `@Resources\Fonts` 直下の TTF / OTF と、旧式の `LocalFont`・`LocalFont2` などで指定したフォントは、`FontFace` にファミリー名を指定して使えます。Windows にはインストールせず、プレビューを含む同じプロセスの全スキンで共有します。ファイルはローカルの 64 MiB 以下のものが対象です。読み込み済みのファイルを差し替えた場合はアプリを再起動してください。
- 初回に表示範囲を決め、`DynamicWindowSize=1` で更新時にもウィンドウを伸縮します。`SkinWidth` と `SkinHeight` を指定した軸は固定します。
- Bar は縦・横の向きと Flip に対応します。BarImage を指定すると、加工後の画像サイズを使用し、値に応じた範囲を表示します。BarBorder を指定すると両端の画像を残して中央の長さが変化します。
- Line の複数系列・Scale・線幅・接合部・水平目盛り・TransformStroke（Normal / Fixed）、Histogram の 1 系列・2 系列と重なりの色。両方で AutoScale・GraphStart・GraphOrientation・Flip を指定できます。Histogram では PrimaryImage、SecondaryImage、BothImage で系列ごとの画像を指定できます。PrimaryImage の加工後の寸法が W と H より優先されます。2 系列で画像を使う場合は、同じ寸法の 3 枚を指定してください。各画像に個別の ImagePath、ImageCrop、ImageTint、GreyScale などを指定できます。
- Roundline の針と扇形・円環、ValueRemainder、StartAngle と RotationAngle、ControlAngle・ControlStart・ControlLength と各 Shift
- `TransformationMatrix` の 6 要素でメーターを拡大縮小・反転・傾斜・移動できます。描画はスキン左上を基準とし、レイアウトと通常のクリック判定には変換前の座標を使います。Shape のクリック判定はメーター内の図形座標に行列を適用します。
- String の `Angle` はラジアンで指定します。文字揃えに応じて上辺の左端・中央・右端を中心に文字だけが回転します。
- `Container=メーター名` で親の描画領域と透明度を使い、子の表示を切り抜きます。親自身はマスクに使い、子だけを表示します。子の座標は親の左上から測り、`r` と `R` は同じ親の中で直前の子を参照します。最初の子の `R` は `r` と同じ扱いです。親の入れ子はできません。
- Shape の Rectangle、Ellipse、Line、Arc、Curve、Path・Path1、Combine（Union、Intersect、XOR、Exclude）。複数の図形、Extend、塗り・線色、多色の LinearGradient と RadialGradient（末尾に `1` を付けたガンマ補正にも対応）、線幅・端（Flat / Round / Square / Triangle）・接合部・破線、Rotate、Scale、Skew、Offset と TransformOrder を扱います。Path と Path1 の途中で SetNoStroke と SetRoundJoin を切り替えられます。
- Shape のマウス操作は線と塗りの形状で判定します。透明色の塗りは操作でき、Exclude で開けた穴は背後のメーターに操作が届きます。W と H を超えた部分も描画と判定の対象です。
- Image の単色・グラデーション塗り、ImageName と ImagePath、MeasureName から得たファイル名、複数の Measure を組み合わせる `ImageName=%1-%2.png`
- PNG、JPEG、BMP、GIF（先頭フレーム）、TIFF、WebP、ICO。拡張子を省くと PNG を使います。表示と `--check` は同じ画像処理を使用します。
- SVG は `SVGImage` にファイルパスまたはインラインの SVG コードを指定し、`PreserveAspectRatio` の 0（伸縮）、1（全体を収める）、2（切り抜いて埋める）と、`Attribute`・`Attribute2` 以降の `セレクター | 属性 | 値` による上書きに対応します。セレクターは `svg`、`*`、要素の `id` を指定できます。W と H を省略した軸は SVG の縦横比から決めます。base64 で埋め込んだ PNG・JPEG・GIF・WebP を描画し、外部画像と `<text>`・フィルター・マスクは Rainmeter と同じく描画しません。SVG ファイルは 16 MiB 以下です。
- ImageCrop の5種類の基準点、ImageFlip、ImageRotate、UseExifOrientation、Greyscale、ImageTint、ImageAlpha、ColorMatrix1～5
- PreserveAspectRatio、Tile、ScaleMargins、MaskImageName と MaskImagePath。マスクと元画像のアルファを合成し、マスクの縦横比に合わせて元画像の中央を切り抜きます。回転や拡大の境界に Rainmeter 本体とわずかな色の差があります。
- Rotator の ImageName、OffsetX・OffsetY、StartAngle、RotationAngle と ValueRemainder。Measure の割合または時刻などの余りから画像の回転角度を計算します。
- Bitmap の BitmapImage、BitmapFrames、BitmapZeroFrame、BitmapExtend、BitmapDigits、BitmapAlign、BitmapSeparation。縦並び・横並びの画像を使えます。BitmapTransitionFrames を指定すると、[Rainmeter] の TransitionUpdate（既定 100 ミリ秒）に従って中間のコマを描きます。
- Button の ButtonImage と ButtonCommand。通常・押下・ホバーの順に並べた3コマの画像を使い、透明部分のクリックやボタン外での解放では命令を実行しません。
- メーターの Padding、`AntiAlias`（既定 0、Shape・Line・Histogram・Roundline の描画に反映）、`BackgroundMode=2` の単色背景、SolidColor と SolidColor2 によるグラデーション、GradientAngle、`BackgroundMode=3` と BackgroundMargins による背景画像の分割伸縮、`BackgroundMode=4` のタイル表示
- `#SCREENAREAWIDTH#`、`#WORKAREAHEIGHT#` などの画面・作業領域の変数と `@N` での画面指定、プライマリー・仮想デスクトップ、`#CURRENTCONFIGWIDTH#`・`#CURRENTCONFIGHEIGHT#`・`#CURRENTCONFIGZPOS#`、`[$DisplayW]`・`[$SkinW]`・`[$SkinZPos]` など。`@N` は Windows のデバイス番号、`$DisplayN` はアクティブなディスプレイ番号、`$DisplayDeviceN` はデバイス番号を使います。`$DisplayCount` はアクティブなディスプレイ数、`$DisplayDeviceCount` はミラーリングドライバーを除く表示デバイス数です。`$DisplayName` / `$DisplayNName` はモニターのフレンドリー名、`$DisplayDeviceName` / `$DisplayDeviceNName` は `\\.\DISPLAY1` 形式のデバイス名、`$DisplayNumber` / `$DisplayDeviceNumber` はそれぞれの番号を返します。モニター構成はスキン読み込み時に取得します。
- Power の ACLine、Status、Status2、Percent、Lifetime と Format、MHz、Hz。従来の `Measure=Plugin` と `Plugin=PowerPlugin.dll` も利用できます。
- [SysInfo](https://docs.rainmeter.net/manual/measures/sysinfo/) は画面数・解像度・作業領域、PC 名・ユーザー名・SID、Windows のバージョンと製品名・ビット数、ページサイズ、アイドル時間、タイムゾーン、ログオン・スリープ・復帰時刻を取得します。
- ネットワーク関連の SysInfoType では、ホスト名・ドメイン・ワークグループ・DNS、アダプター情報、MAC・IPv4 アドレス、サブネットマスク、IPv4 / IPv6 ゲートウェイ、LAN・インターネット接続状態を取得します。アダプターは `SysInfoData` に Best（既定）、インデックス、名前、別名を指定して選びます。接続判定には Windows のネットワーク全体の状態を使用します。
- `FileView` は `Path=[親Measure名]` を使って、ファイル名、種類、サイズ、日時、フルパス、フォルダー別の件数・容量を参照できます。`Recursive`、`SortType`、拡張子・ワイルドカードの絞り込み、`Count`・`Index`・`IgnoreCount`、`FinishAction` に対応します。`Path` が空の親はドライブ一覧を返します。
- `Type=Icon` は Windows のシステムアイコンを `SystemImage:番号,サイズ` として Image メーターに渡します。Small、Medium、Large、ExtraLarge に対応します。実行ファイルなど、実際のファイルに対応するアイコンを使用します。`IconPath` に `.ico` ファイルを指定し、`--allow-write` を付けると保存したファイルのフルパスを返します。許可がない場合やプレビューではファイルを作らず、メモリ内のアイコンを使用します。
- `!CommandMeasure` の `Update`、`PageUp`・`PageDown`、`IndexUp`・`IndexDown`、`PreviousFolder`、`FollowPath`、`Open`、`Properties`、`ContextMenu` で FileView を操作できます。`ContextMenu` は選択中の項目、親メジャーでは現在のフォルダーまたは `ContextMenu パス` で指定した項目の Windows シェルコンテキストメニューを表示します。`Properties パス` でも親メジャーから任意の項目を指定できます。相対パスはスキンフォルダー基準です。ファイルを開く操作、プロパティ表示、コンテキストメニューの表示には `--allow-launch` が必要です。
- `FolderInfo` の `FileCount`、`FolderCount`、`FolderSize` と各 `Str` 形式を扱います。`Folder=[親Measure名]` で同じ集計を参照できます。`IncludeSubFolders`、`IncludeHiddenFiles`、`IncludeSystemFiles`、ファイル名を選ぶ `RegExpFilter` に対応します。再集計は最短で10秒間隔です。
- `Quote` は `PathName` に指定されたテキストから `Separator` 区切りの文字列を、フォルダーからはファイルのフルパスを無作為に選びます。`Subfolders`、`FileFilter=*.jpg;*.png`、旧式の `Plugin=QuotePlugin.dll` にも対応します。末尾の改行で空の項目が選ばれることがあります。`Separator` の既定値は LF です（Rainmeter 5.0.2 の実装に合わせています）。
- ファイルとフォルダーは通常表示・プレビューではバックグラウンドで読み、`--check` では完了まで待ちます。ローカルパスが対象で、再解析ポイントをたどりません。1回の走査は25万項目、Quote のテキストファイルは8 MiB が上限です。
- Registry は Windows レジストリを読み取り専用で開きます。`RegHKey` は HKCU（既定）、HKLM、HKCR、HKCC、HKU と各正式名に対応します。`RegKey` と `RegValue` で文字列・複数文字列・DWORD・QWORD・バイナリを取得でき、`RegValue` を省くと既定値を読みます。`OutputType=SubKeyList` / `ValueList`、`OutputDelimiter`、`NumberConversionFormat=Locale` にも対応します。`HKEY_PERFORMANCE_DATA` は `RegValue`（未指定なら `RegKey`）を直接照会し、`HKEY_DYN_DATA` も受け付けます（現行 Windows では既定値を返します）。
- ResMon は `ResCountType` に `GDI`（既定）、`USER`、`HANDLE`、`WINDOW` を指定し、GUI リソース、ハンドル、ウィンドウの数を取得します。`ProcessName` を指定すると対象を実行ファイル名で絞り込めます。従来の `Measure=Plugin` + `Plugin=ResMon.dll` も使えます。
- CPU（`Processor=0` は全体、1 以降は論理プロセッサー別）、PhysicalMemory、SwapMemory、Memory、各メモリ Measure の `Total=1`（総量）、UpdateDivider、AverageSize、Percentual、水平・垂直 Bar
- Mouse は `MouseMoveAction`、各ボタンの Down・Up・DoubleClick・Drag、`MouseScrollUp`・`MouseScrollDown`・`MouseScrollLeft`・`MouseScrollRight` を扱います。`$MouseX$`・`$MouseY$` は `RelativeToSkin=1`（既定）でスキン左上基準、`0` でデスクトップの論理座標になります。`Delay`（既定 16 ミリ秒、0 で毎回）で移動とドラッグを間引き、`RequireDragging=1` と `!CommandMeasure 名前 "Start"`・`"Stop"` でスキン外へ続くドラッグを追跡します。`!Mouse:StartCapture`・`!Mouse:StopCapture` は全モニターを覆う最前面オーバーレイで次のクリックを取得し、クリックを消費して対応する Up アクションを実行します。`CaptureOverlayColor`（既定 `0,0,0,0`）と `CaptureOverlayCursorName`（既定 `ARROW`、HAND・TEXT・HELP・BUSY・CROSS・PEN・NO・サイズ変更系・UPARROW・WAIT、またはスキンフォルダー基準の `.cur`・`.ani` ファイル）で表示を設定でき、Esc、Pause・Disable、スキン終了でキャンセルします。開始時に押されていたボタンは一度離すまで取得せず、新しいキャプチャ開始は既存のキャプチャを置き換えます。
- DragDrop は `Action`（Move・Copy・Delete・Shortcut・None・Path、既定 None）、`Path`、`Bounds`（省略時はスキン全体、メーター名、または X,Y,W,H の値・数式）、`Silent`、`OverrideExisting`、`ProcessAllFiles`、`OnDropAction`（空なら `OnDroppedAction`）、`OnEnterAction`、`OnOverAction`、`OnLeaveAction` に対応します。`$Name$`・`$Type$`・`$Directory$`・`$File$`・`$FileNr$`・`$MouseX$`・`$MouseY$` と旧名 `$FileName$`・`$FileType$`・`$FileDirectory$`・`$FilePath$` を展開し、文字列値として最後に処理できたファイルのパスを返します。Move・Copy・Delete・Shortcut は `--allow-write` が必要で、Delete は Recycle Bin へ移動します。Shortcut は Rainmeter 本体と同じく拡張子を付けないファイル名で保存します。ドロップ効果は Rainmeter と同じく Move・Delete で MOVE、Copy・Shortcut で COPY、Path で LINK、None で NONE を返し、重なった領域では MOVE・COPY・LINK の順に優先します。Action=None の領域だけではドロップを受け付けず、OnEnterAction・OnOverAction・OnDropAction は実行しません。`Measure=Plugin` と `Plugin=Drag&Drop.dll`・`DragDrop.dll` の組み合わせにも対応します。
- AdvancedCPU は `CPUInclude`、`CPUExclude` にプロセス名をセミコロン区切りで指定し、プロセスの CPU 使用時間を集計します。`TopProcess=1` で最も CPU を使うプロセスの値、`TopProcess=2` でそのプロセス名を返します。`Idle` は未使用 CPU のプレースホルダーなので、通常は `CPUExclude=Idle` を指定します。従来の `Measure=Plugin` + `Plugin=AdvancedCPU.dll` も使えます。
- FreeDiskSpace の容量・ラベル・種類、RecycleManager の件数とサイズと Recycle Bin 操作、Scale と AutoScale
- NetIn、NetOut、NetTotal、Interface、UseBits、Cumulative（累積値は `%LOCALAPPDATA%\Stellarmeter\Rainmeter.stats` に保存され、`!ResetStats` でリセット）。帯域上限は `MaxValue`、メジャー個別の `NetInSpeed` / `NetOutSpeed` / `NetTotalSpeed`、`%LOCALAPPDATA%\Stellarmeter\Rainmeter.ini` の `[Rainmeter]` にあるグローバル `NetInSpeed` / `NetOutSpeed` の順に参照し、NetTotal のグローバル値は両者の合計です。
- Ping は `DestAddress` に指定したホストへ ICMP で疎通確認し、応答時間をミリ秒で返します。`UpdateRate`（既定 32）、`Timeout`（既定 30000 ミリ秒）、`TimeoutValue`（既定 30000）、`FinishAction` に対応し、従来の `Measure=Plugin` + `Plugin=PingPlugin.dll` も使えます。通信には `--allow-web` が必要です。
- PerfMon は `PerfMonObject`、`PerfMonCounter`、`PerfMonInstance` で Windows のパフォーマンスカウンターを読み取ります。`PerfMonDifference` は既定で 1 となり、前回値との差分を返します。インスタンスを省略した場合は、単一インスタンスのカウンターを先に試し、失敗すれば最初のインスタンスを使います。従来の `Measure=Plugin` + `Plugin=PerfMon.dll` も使えます。
- UsageMonitor は `Category` と `Counter`、または `Alias`（CPU、RAM、RAMSHARED、IO、IOREAD、IOWRITE、GPU、VRAM、VRAMSHARED）でパフォーマンスカウンターを読み取ります。`Name` で単一インスタンス、`Index` で合計（Sum / 0）、平均（Average / -1）、件数（Count）、使用量順の順位（1 以降）を選べます。`Blacklist`（既定 `_Total|Idle`）、`Whitelist`、`Rollup`（既定 1）、`Percent`、`RawValue`、`PIDToName` に対応し、従来の `Measure=Plugin` + `Plugin=UsageMonitor.dll` も使えます。
- WifiStatus は `WiFiInfoType` に `SSID`、`ENCRYPTION`、`AUTH`、`LIST`、`PHY`、`QUALITY`、`TXRATE`、`RXRATE` を指定し、現在の接続情報や周辺ネットワーク一覧を取得します。`WiFiIntfID`、`WiFiListStyle`（0～7）、`WiFiListLimit`（既定 5）と、従来の `Measure=Plugin` + `Plugin=WifiStatus.dll` に対応します。WLAN AutoConfig サービスが停止している場合やアダプターがない場合は 0 を返します。
- CoreTemp は `CoreTempType` に `Temperature`、`MaxTemperature`、`TjMax`、`Load`、`Vid`、`CpuSpeed`、`BusSpeed`、`BusMultiplier`、`CpuName`、`CoreSpeed`、`CoreBusMultiplier`、`Tdp`、`Power` を指定し、Core Temp の共有メモリから値を読み取ります。`CoreTempIndex` と、従来の `Measure=Plugin` + `Plugin=CoreTemp.dll` に対応します。
- SpeedFan は `SpeedFanType` に `Temperature`、`Fan`、`Voltage`、`SpeedFanScale` に `C`、`F`、`K`、`SpeedFanNumber` を指定し、SpeedFan の共有メモリから値を読み取ります。従来の `Measure=Plugin` + `Plugin=SpeedFanPlugin.dll` に対応します。
- Audio はデフォルト出力デバイスのマスター音量を 0～100 で返し、ミュート時は -1 を返します。文字列はデフォルト出力デバイス名です。`Measure=Plugin` + `Plugin=Win7AudioPlugin.dll`（`Win7Audio.dll` も可）に対応します。`!Audio:SetVolume`、`!Audio:SetOutputIndex`、`!Audio:Mute`、`!Audio:Unmute`、`!Audio:ToggleMute` と、`!CommandMeasure` の `ToggleNext`、`TogglePrevious`、`SetOutputIndex`、`SetVolume`、`ChangeVolume`、`Mute`、`Unmute`、`ToggleMute` を扱います。
- AudioLevel は `Port=Output`（既定）または `Input`、任意のデバイス `ID` を指定し、親メジャーで WASAPI の音声を取得します。子メジャーは `Parent`、`Type`（RMS・Peak・FFT・Band・FFTFreq・BandFreq・Format・DeviceStatus・DeviceName・DeviceID・DeviceList）、`Channel`（L/FL/0、R/FR/1、C/2、LFE/Sub/3、BL/4、BR/5、SL/6、SR/7、Sum/Avg）、`FFTIdx`、`BandIdx` を指定します。RMS・Peak・FFT の Attack・Decay・Gain、`FFTSize`、`FFTOverlap`、`Bands`、`FreqMin`、`FreqMax`、`Sensitivity`、`OnAudioStartAction`、`OnAudioEndAction` に対応します。PCM 16b 整数と PCM 32b 浮動小数を扱い、従来の `Measure=Plugin` + `Plugin=AudioLevel.dll` も使えます。
- NowPlaying は `PlayerName` に Windows／Spotify（SMTC）、Winamp、MediaMonkey、AIMP、CAD、foobar2000、iTunes、WMP、WLM を指定でき、未指定や不明な名前は Rainmeter と同じく WLM として扱います。Winamp・MediaMonkey は Winamp IPC、AIMP は `AIMP2_RemoteInfo` 共有メモリと `WM_AIMP_COMMAND`、CAD・foobar2000 は CD Art Display IPC、iTunes は iTunes COM オートメーション、WMP は Windows Media Player COM、WLM は `MsnMsgrUIManager` の `WM_COPYDATA` を使います。`PlayerType` に Title、Artist、Album、Genre、Number、Year、Cover、File、Duration、Position、Progress、State、Status、Repeat、Shuffle、Rating、Volume、Lyrics を指定でき、子メジャーは `PlayerName=[親メジャー]` で参照します。Duration と Position は `MM:SS`（`DisableLeadingZero=1` で `M:SS`）を返し、`TrackChangeAction` に対応します。`!NowPlaying:Play` などの Bang と `!CommandMeasure` で Play、Pause、PlayPause、Stop、Next、Previous、OpenPlayer、ClosePlayer、TogglePlayer、SetPosition、SetRating、SetVolume、SetShuffle、SetRepeat を操作できます。`PlayerPath` を指定すると `OpenPlayer` でその実行ファイルを起動でき（`--allow-launch` が必要、相対パスはスキンフォルダー基準）、MediaMonkey と AIMP は未指定時にレジストリから実行ファイルを解決します。Cover は埋め込み画像、アルバム名に一致する画像、`cover.*`、`folder.*` の順に探し、iTunes はアートワークを COM から保存します。Lyrics は letras.mus.br から非同期取得し、`--allow-web` が必要です。SMTC は Rainmeter の `PlayerSMTC` と同じく File、Year、Rating、Volume を返さず、SetRating・SetVolume・OpenPlayer・ClosePlayer・TogglePlayer は何もしません。`Measure=Plugin` + `Plugin=NowPlaying.dll` も同じ実装で扱います。
- WebParser の URL・RegExp・StringIndex・StringIndex2・UpdateRate・ErrorString・NumberConversionFormat（Default / Locale）・LogSubstringErrors と親子参照。HTTP 取得では `UserAgent`（既定 `Rainmeter WebParser plugin`）、`ProxyServer`（既定 `/auto`、`/none`、ホスト:ポート）、`Header`・`Header2` 以降のカスタムヘッダー、`ForceReload`、`Flags`、`DecodeCharacterReference`（0～3）、`DecodeCodePoints`、`CodePage` に対応します。`Flags` は `ForceReload`、`Resync`、`NoCookies`、`NoCacheWrite`、`Hyperlink`、`TempFile`、`NoAuth`、`PragmaNoCache`、`Secure`、`IgnoreCertName`、`IgnoreCertDate`、`IgnoreHTTPRedirect`、`IgnoreHTTPSRedirect` に対応します。`Resync` は再検証用の `Cache-Control: max-age=0` を付与し、`TempFile` は取得内容を一時ファイル経由で読み込みます。Cookie ストアと永続 HTTP キャッシュは持たないため、`NoCookies`・`NoCacheWrite`・`Hyperlink` は常に要求どおりの動作になり、`IgnoreHTTPRedirect`・`IgnoreHTTPSRedirect` を含むクロススキームのリダイレクトも追従します。`ProxyServer=/auto` は Windows の Internet Settings の静的プロキシ設定を使います。`UserAgent` と `ProxyServer` は `%LOCALAPPDATA%\Stellarmeter\Rainmeter.data` の `[WebParser]`（旧 `[WebParser.dll]` へフォールバック）にも指定できます。`CodePage` の既定は UTF-8 で、ローカルの file URL は BOM 付き UTF-8・UTF-16LE と、BOM のない UTF-8 から Windows ANSI へのフォールバックも扱います。`Debug=1` は照合した StringIndex を標準エラーへ出力し、`Debug=2` は生の取得データをスキンフォルダーの `WebParserDump.txt` または `Debug2File` へ保存します。`Download=1` はダウンロード対象の URL（親で RegExp・JSONPointer を使う場合は選択した値、子の場合は親から取り出した値）を Windows の TEMP（`%TEMP%\Rainmeter-Cache`）へ保存してファイルパスを返します。`DownloadFile` を指定すると、スキンフォルダー内の `DownloadFile` 配下の相対パスへ保存します。相対 URL は親の URL を基準に解決します。取得上限は 4 MiB、タイムアウトは 12 秒です。
- JSON の取得には `JSONPointer` が使えます。`JSONPointer=1` で取得結果を子に渡し、`URL=[親Measure名]` と `JSONPointer=/items/0/name` で配列の先頭要素の名前を選択できます。子のポインターは親が選択した値を起点とし、キー名の大文字・小文字を区別します。`RegExp` を併記した場合は正規表現が優先されます。
- String Measure のテキストと先頭の数値の読み取り、NumberConversionFormat=Locale。表示用の Substitute を適用する前の数値を Calc で参照できます。
- Uptime の稼働秒数と SecondsValue、Format の日・時・分・秒、AddDaysToHours。Format は `%1!02i!` などの整数書式（符号、桁数、精度、8・10・16進数）と `%%`、`%b`、`%n` などのエスケープに対応します。幅と精度は最大64です。
- WebParser の RegExp、IfMatch、RegExpSubstitute に PCRE2 を使います。先読み・後読み、後方参照、名前付きキャプチャ、`\K` などに対応します。`\w` などに Unicode 文字属性を適用するにはパターン先頭に `(*UCP)` を付けます。1 回の照合にマッチ処理 100 万回、深さ 1,000、ヒープ 8 MiB の上限があります。
- Substitute の通常置換と RegExpSubstitute=1。正規表現の置換には `\0`（一致全体）と `\1` 以降（キャプチャ）を使用できます。
- Calc の四則演算、累乗 `**`、ビット演算、比較、条件演算、数学関数、Measure 名と Counter の参照
- Calc の数式が一時的に無効な場合、エラーを記録して直前の値（初回は 0）を保持し、他の Measure の更新を続けます。`DynamicVariables=1` の数式は入力が変わると再評価します。`--check` は初回更新後の静的な数式の構文エラーを報告します。
- Loop の StartValue・EndValue・Increment・LoopCount。終点を超える場合は終点で止まり、指定回数に達するまで繰り返します。`[!Loop:Reset Count]` または `[!CommandMeasure Count Reset]` で開始値に戻せます。
- Process は `ProcessName=example.exe` のように実行ファイル名を指定します。実行中は 1、停止中は -1 を返します。従来の `Measure=Plugin` と `Plugin=Process.dll` の組み合わせも使えます。
- `Plugin=ConfigActive` は組み込みで動作し、同じ Stellarmeter プロセスで開いているスキンを調べます。`ConfigName` を指定すると、読み込み中なら 1 と INI ファイル名、未読み込みなら -1 と空文字を返します。`Type=Count`、`Type=Config`・`Type=Skin` と手前から数える `Index`（1 始まり）、セクション変数の `IsActive`・`ConfigVariantName`・`LoadedCount`・`IsHidden` に対応します。`--check` では検査中のスキンだけを読み込み済みとして扱います。
- `Plugin=ActiveNet` で DLL が見つからないとき、`Type=ThreadsPerCore` は Windows の全プロセッサーグループの論理プロセッサー数を物理コア数で割った平均値を返します。
- ActiveNet の `CpuProcessors`、`CpuGroups`、`CpuNumaNodes` はソケット、プロセッサーグループ、NUMA ノードの数を返します。`CpuPhysicalCores` と `CpuLogicalCores` はソケット当たりのコア数です。`CpuLogicalCoreMap` は論理プロセッサー順に物理コア番号をカンマ区切りで返し、数値としては論理プロセッサー総数を返します。`CpuThreadsPerCore` はコアごとのスレッド数が異なる場合に -1 を返します。
- 同じく ActiveNet の DLL がない場合、`Name` にアダプターの説明または接続名を指定すると、`NetAdapterType`（種類）、`NetInterfaceName`（接続名）、`NetInterfaceID`（GUID）、`NetStatus`（稼働状態）を Windows から取得します。空の名前や存在しないアダプターの状態は 4（Unknown）です。バッテリー情報など、その他の種類には DLL が必要です。
- SysColor の DLL がない場合、`ColorType` の Windows 標準色・`Accent`・`Aero`・`DWM_COLOR` を取得できます。`DisplayType` は `All`・`RGB`・`Red`・`Green`・`Blue`・`Alpha`、`Hex=1` は16進数の出力に対応します。
- FrostedGlass の DLL がない場合、`Type=Blur`・`Acrylic`・`None`、`BlurEnabled`、`Border`（`Left|Top|Right|Bottom`、`All`、`None`）と `!CommandMeasure` の `EnableBlur`・`DisableBlur`・`ToggleBlur` を処理します。効果の表示は Windows のバージョンと透明効果の設定に依存します。
- Chameleon の DLL がない場合、`Type=File` のローカル画像、または `Type=Desktop` の静止壁紙から色を取得します。`Parent` で親を指定し、`Color` に `Background1/2`、`Foreground1/2`、`Light1～4`、`Dark1～4`、`Average`、`Luminance` を指定できます。`Format` は `Hex` または `Dec` です。切り抜き範囲は元画像の座標を使います。モニター配置やウィンドウ位置に応じた自動補正には対応していません。色の計算には [libChameleon のアルゴリズム](THIRD_PARTY_NOTICES.md)を使います。
- MediaKey は `Measure=MediaKey`（従来の `Measure=Plugin` + `Plugin=MediaKey.dll` も可）で、`!CommandMeasure` の `NextTrack`、`PrevTrack`、`Stop`、`PlayPause`、`VolumeMute`、`VolumeDown`、`VolumeUp` によりメディアキーと音量キーを送信します。送信には `--allow-launch` が必要です。
- RunCommand は `Measure=RunCommand`（従来の `Measure=Plugin` + `Plugin=RunCommand.dll` も可）で、`Program`（既定は `"%COMSPEC%" /U /C`）、`Parameter`、`FinishAction`、`OutputFile`、`OutputType`（UTF16・UTF8・ANSI）、`StartInFolder`、`Timeout`（既定 -1 で無制限）、`State`（HIDE・SHOW・MINIMIZE・MAXIMIZE）に対応します。標準出力と標準エラーをまとめて取得し、`\r` を除いた文字列を返します。`OutputFile` と `StartInFolder` の相対パスはスキンフォルダー基準で、出力ファイルは Rainmeter と同じく UTF16・UTF8 では BOM 付き、改行は CRLF で保存します。出力は 64 MiB まで保持します。`!CommandMeasure 名前 "Run"`・`"Close"`・`"Kill"` と `!RunCommand:Run 名前` などで操作でき、実行には `--allow-launch` が必要です。`--check` と管理画面のプレビューでは実行しません。
- WindowMessage は `WindowName` と `WindowClass` で対象ウィンドウを探し、`WindowMessage` を省略するとタイトルを文字列として返します。`WindowMessage=メッセージ wParam lParam` を指定すると `SendMessage` の戻り値を数値で返します。`!WindowMessage:Send 名前 メッセージ wParam lParam` と `!CommandMeasure 名前 "SendMessage メッセージ wParam lParam"` は `PostMessage` で送信します。従来の `Measure=Plugin` + `Plugin=WindowMessagePlugin.dll` も使えます。メッセージの送信には `--allow-launch` が必要です。
- Calc の `Random` は LowBound から HighBound までの整数を返します。既定では読み込み時に固定し、UpdateRandom=1 で更新ごとに抽選します。UniqueRandom=1 では上下限の差が 65,535 以下なら、一巡するまで同じ値を返しません。
- MinValue、MaxValue、InvertMeasure、NumOfDecimals、位置とサイズの数式、16進数の色指定
- CPU は Measure ごとの初回測定を基準にし、2回目以降に使用率を表示します。`AverageSize` で直近の更新値の移動平均を取り、初回はその値で計算期間を埋めます。SWAP は Windows のコミット上限と残量から計算します。

## 条件と更新

- `Update`、`DefaultUpdateDivider`、`UpdateDivider` には `(1=1) ? 32 : 64` のように括弧で始まる式を使えます。書式付きの TimeStamp がまだ取得できない場合は 0 として扱い、動的な値が更新された時点で再解析します。
- `IfCondition`、`IfTrueAction`、`IfFalseAction` と、文字列を対象にする `IfMatch`、`IfMatchAction`、`IfNotMatchAction` を処理します。2 以降の番号付き条件も使用できます。
- 既定では真偽が切り替わるときに実行します。`IfConditionMode=1`、`IfMatchMode=1` は毎回実行します。`IfEqualValue`、`IfAboveValue`、`IfBelowValue` と対応する Action も使用できます。
- Measure の `OnChangeAction` は初回以降の値の変化で実行します。`OnUpdateAction` は Measure、Meter、スキンに指定できます。`OnRefreshAction` は読み込み直後の更新の最後に実行します。
- [Rainmeter] の `DefaultUpdateDivider` は `UpdateDivider` を省略した Measure と Meter に適用します。負の値では読み込み時の 1 回だけ更新し、個別の `UpdateDivider` が優先されます。
- [Rainmeter] の `OnFocusAction` と `OnUnfocusAction` はスキンウィンドウのフォーカス取得・喪失時に実行します。フォーカスを失った場合、編集中の TextEdit の解除処理が先に実行されます。
- `OnCloseAction` はスキンを閉じる際に一度実行します。再読み込みや管理画面のプレビューでは実行しません。書き込みと外部起動には通常と同じ許可が必要です。スキンを閉じるとタイマーも終了するため、終了処理の保存は `!Delay` の前に行ってください。
- [Rainmeter] の `OnWakeAction` はスリープ・休止からの復帰時に実行します。復帰時は先にモニター構成を読み直します。定期更新を止めているスキンでも実行します。
- [Rainmeter] の `OnDisplayMetricsChangeAction` はモニターの着脱、解像度、DPI などの表示メトリクスが変わったときに実行します。画面・作業領域と `$DisplayW` などの組み込み変数を更新し、`KeepOnScreen=1` ならスキンを画面内へ移動します。定期更新を止めているスキンでも実行します。
- [Rainmeter] の `OnVisibilityChangeAction` はスキンが表示・完全に覆われた状態・非表示の間で変わったときに実行します。最初の状態を確定したときは実行しません。`[$SkinVisible]` は完全に覆われているか非表示のとき 0、それ以外は 1 を返します。
- `Update` に `| Invisible (60000)` を付けると、スキンが完全に覆われているか非表示の間の更新間隔を指定できます。`Invisible 0` は自動更新を止めます。スキップした更新の分だけ `UpdateDivider` を進め、表示に戻ったときは必要なら即座に更新します。
- `!SetUpdate` はリフレッシュせずに表示中の更新間隔を変更し、`-1` で自動更新を止めます。`!ForceEnableVisibleMode` は次回のリフレッシュまで遮蔽判定を無効化し、他のウィンドウに覆われていても更新と描画を続けます。
- WebParser は取得後に `FinishAction` を実行します。`Download=1` の場合はダウンロード成功時に `FinishAction`、失敗時に `OnDownloadErrorAction` を実行し、子メジャーのダウンロードでも同様です。親 URL の接続・解析失敗では `OnDownloadErrorAction` を実行しません。接続に失敗すると前回の値を維持し、`OnConnectErrorAction` を実行します。解析失敗時には `ErrorString` と `OnRegExpErrorAction` を使い、後者が未指定の場合は `FinishAction` を実行します。正規表現自体は一致したが StringIndex が足りない場合は、結果を空にして `OnRegExpErrorAction` を実行せず、`LogSubstringErrors=0` で警告出力を抑えます。
- `[!WebParser:Refetch Feed][!UpdateMeasure Feed]` は次の定期取得を待たずに再取得します。`!WebParser:ClearResults Feed` は Feed と直属の子の結果をクリアします。従来の `!CommandMeasure` の `Update`、`Reset` も使えます。
- 1 回の操作または更新で 1,024 命令を超えると循環を防ぐためその処理を中断します。

## 操作

右クリックでスキンのコンテキストメニューを開きます。Open folder、Custom skin actions、Variants、Edit skin、Refresh skin、Unload skin、Rainmeter の各項目を表示し、[Rainmeter] の `ContextTitle` と `ContextAction` を最大25件まで追加できます。`ContextTitle` が3件を超える場合はサブメニューになり、ハイフンだけのタイトルは区切り線になります。`!SkinCustomMenu` はカスタム項目だけのメニューを開きます。`DragMargins` はドラッグ領域を四辺の内側・外側の値で指定します。`BackgroundMode=2` では `BevelType`、`BevelColor`、`BevelColor2` による2ピクセルのベベルを描画します。

`ToolTipText` を指定したメーターにポインターを置くと Windows 標準のツールチップを表示します。`%1`、`%2` などのメジャー値と `#CRLF#` による改行、ToolTipTitle、ToolTipIcon（Info・Warning・Error・Question・Shield・ico ファイル）、ToolTipWidth、ToolTipType（1 で吹き出し）、ToolTipHidden に対応します。メーター側の ToolTipHidden は [Rainmeter] の既定値を上書きします。Day.ini の進捗表示で試せます。

マウスの押下・解放・ダブルクリック、進入・退出、ホイールを処理します。
`$MouseX$`・`$MouseY$` は操作を定義したメーター（またはスキン）の左上からの距離、`$MouseX:%$`・`$MouseY:%$` は割合を返します。MouseActionCursor と MouseActionCursorName（ARROW、HAND、TEXT、CROSS、NO、SIZEALL、SIZENS、SIZEWE、SIZENWSE、SIZENESW、またはスキンフォルダー基準の `.cur`・`.ani` ファイル）も利用できます。
`!DisableMouseAction`、`!ClearMouseAction`、`!EnableMouseAction`、`!ToggleMouseAction` はメーターまたは `Rainmeter` のマウス操作を無効化・消去・有効化・切り替えします。`*` は全メーター、`Group=名前` と `!...MouseActionGroup` はメーターグループ、`!...MouseActionSkinGroup` はスキングループの `[Rainmeter]` が対象です。操作名は `|` で複数指定でき、無効化中は操作を実行せず既定の矢印カーソルになり、消去は操作自体を無効として扱います。`Toggle` は直前の無効化・消去状態を記憶します。
メーターまたは [Rainmeter] セクションなどから次の命令を利用できます。

- `!SetVariable`、`!SetOption`、`!MoveMeter`、`!ShowMeter`、`!HideMeter`、`!ToggleMeter`
- `!WriteKeyValue` で既存の設定ファイルの値を変更できます。起動時に `--allow-write` を付けた信頼できるスキンだけが対象です。プレビューと `--check` は書き込みません。
- 例として `[!WriteKeyValue Variables Accent 80E6CA "#@#Settings.inc"][!Refresh]` は色を保存してスキンを読み直します。ファイル名を省くと現在のスキンの INI に書き込みます。対象は `#SKINSPATH#` または `#SETTINGSPATH#` 内の 16 MiB 以下のローカルファイルです。元の文字コードに変換できない場合は書き込みを中止します。
- `!EnableMeasure`、`!DisableMeasure`、`!ToggleMeasure`、`!PauseMeasure`、`!UnpauseMeasure`、`!TogglePauseMeasure`
- `!DisableMouseAction`、`!ClearMouseAction`、`!EnableMouseAction`、`!ToggleMouseAction` とグループ・スキングループ版
- `!SendKey` は `MediaNextTrack`、`MediaPrevTrack`、`MediaStop`、`MediaPlayPause`、`VolumeMute`、`VolumeDown`、`VolumeUp` のメディアキー・音量キーを送信します。送信には `--allow-launch` が必要です。
- `!WindowMessage:Send MeasureName Message WParam LParam` は WindowMessage メジャーの対象ウィンドウへメッセージを送信します。送信には `--allow-launch` が必要です。
- `!RunCommand:Run MeasureName`、`!RunCommand:Close MeasureName`、`!RunCommand:Kill MeasureName` は RunCommand を操作します。名前を省くと現在のセクションを対象にします。実行には `--allow-launch` が必要です。
- `!RecycleManager:OpenBin MeasureName`、`!RecycleManager:EmptyBin MeasureName`、`!RecycleManager:EmptyBinSilent MeasureName` と `!CommandMeasure` の `OpenBin`・`EmptyBin`・`EmptyBinSilent` は RecycleManager を操作します。`EmptyBin` は確認後に、`EmptyBinSilent` は確認・進行状況・効果音なしでごみ箱を空にします。名前を省くと現在のセクションを対象にします。実行には `--allow-launch` が必要です。
- `!Audio:SetVolume`、`!Audio:SetOutputIndex`、`!Audio:Mute`、`!Audio:Unmute`、`!Audio:ToggleMute` は Audio メジャーを操作します。対象のメジャー名を省略すると現在のセクションを対象にします。`!Audio:SetVolume +10` のような相対音量と数式に対応し、`!Audio:SetVolume` はミュート状態を維持します。`!Audio:SetOutputIndex` の相対指定は出力デバイスを循環します。
- `!UpdateMeasure`、`!UpdateMeter`、`!Update`、`!Redraw`、`!Refresh`、`!DeactivateConfig`
- `!CommandMeasureGroup Group Arguments [Config]` は指定グループの Measure に `!CommandMeasure` と同じ命令を送り、対応しない Measure は警告を出して飛ばします。旧形式の `!PluginBang "Measure Command"` も `!CommandMeasure` と同じ動作になります。
- `!SetUpdate`、`!ForceEnableVisibleMode`、`!ResetStats`、`!SetClip`、`!Log`（Notice・Warning・Error・Debug）
- `!SetWallpaper File [Position]` はデスクトップ背景を変更します。Position は Center・Tile・Stretch・Fit・Fill・Span に対応し、省略時は現在のスタイルを維持します。相対パスはスキンフォルダー基準です。画像は `%LOCALAPPDATA%\Stellarmeter\Wallpaper.bmp` に変換し、実行には `--allow-write` が必要です。
- `Play "File.wav"`、`PlayLoop "File.wav"`、`PlayStop` は先頭に `!` を付けずに WAV を再生・ループ再生・停止します。相対パスはスキンフォルダー基準です。Rainmeter 全体で同時に1つの音声だけを再生し、別の `Play` は再生中の音声を置き換えます。実行には `--allow-launch` が必要で、`--check` では再生しません。
- `!EditSkin [Config [File]]` は現在のスキン、指定した設定でアクティブなスキン、または指定した設定の INI ファイルを開きます。`ConfigEditor` が設定されていればその実行ファイルを環境変数展開して起動し、実行ファイルのフォルダーを作業ディレクトリにして INI パスを渡します。未設定なら `.ini` の `open` 関連付けを使い、なければ `notepad.exe` を使います。`!Skin:Edit` も同じ動作です。実行には `--allow-launch` が必要です。
- `!ActivateConfig`、`!ToggleConfig`、`!Skin:Load`、`!Skin:Toggle`、`!Skin:Unload`、`!RefreshApp`、`!Restart`（前のプロセスの終了を待ってから同じ引数でプロセスを再起動。`RestartRainmeter.exe` の起動も同じ再起動として扱う）、`!Quit`（このプロセスの全スキンと管理画面を終了）
- `!LoadLayout LayoutName` は `%LOCALAPPDATA%\Stellarmeter\Layouts\<LayoutName>\Rainmeter.ini`（なければ `%APPDATA%\Rainmeter\Layouts\<LayoutName>\Rainmeter.ini`）を読み込み、現在のスキンを閉じて `Active` のスキンを `LoadOrder` 順に開きます。レイアウトの `SkinPath`、`Active`（INI の並び順）、`WindowX`・`WindowY`・`AnchorX`・`AnchorY`、`Zoom`、`AlwaysOnTop`、`AlphaValue`、`FadeDuration`、`OnHover`、`Draggable`、`ClickThrough`、`KeepOnScreen`、`SnapEdges`、`AutoSelectScreen`、`SavePosition`、`StartHidden` を反映します。同梱の `Wallpaper.bmp` は `--allow-write` がある場合だけ適用します。
- `!SkinMenu [Config]` でスキンのコンテキストメニューを、`!SkinCustomMenu [Config]` でカスタム項目だけのメニューを開きます。Config を指定すると、その設定のアクティブなスキンを対象にします。
- `!Manage [TabName [Config [File]]]` は管理画面を開き、すでに開いている場合は同じ画面を前面に出します。`Skins`（既定）、`Layouts`（旧 `Themes` も同じ）、`GameMode`、`Settings` の各タブを表示でき、`Skins` で `Config` と `File` を指定すると一致するスキンを選択します。4 引数以上はエラーになります。
- 管理画面の `Layouts` タブでは、保存済みレイアウトの読み込み・編集・削除と、新しいレイアウトの保存ができます。保存時は空のレイアウト、未使用スキンの除外、現在の壁紙の `Wallpaper.bmp` 同梱を選べます。`@Backup` は保存名に使えず、`%LOCALAPPDATA%\Stellarmeter\Layouts` と `%APPDATA%\Rainmeter\Layouts` の通常フォルダーだけを扱います。
- 管理画面の `GameMode` タブでは、フルスクリーン検出とプロセスリスト監視を設定できます。プロセス名は 1 行に 1 つ指定し、`Rainmeter.exe` は除外されます。開始時と終了時のレイアウトを選び、空にすると開始時は全スキンをアンロード、終了時は元の配置を復元します。状態は `[GameMode_v1]` に Rainmeter と同じハッシュ形式で保存され、有効中は 500ms ごとに判定します。ゲームモード中は `!Quit` を無視します。
- 管理画面の `Settings` タブでは、`DefaultZoom`、`ForceDefaultZoom`、`DisableDragging`、`HardwareAcceleration`、`ConfigEditor`、`DisableAutoUpdate`、`TrayIcon`、`UITheme`、`Language` を編集できます。既定倍率の変更は表示中のスキンへ即時反映され、ドラッグ無効化は選択ドラッグにも適用されます。`TrayIcon` は Windows の通知領域アイコンを即時に表示・非表示にし、左クリックで管理画面、右クリックでアプリケーションメニューを開きます。`UITheme` は `0` で Windows のアプリテーマに追従、`1` でライト、`2` でダークを選ぶ一覧をテーマボタンから開け、管理画面・Debug・About の配色とタイトルバーへ即時反映します。スキンの外観は変更しません。`HardwareAcceleration` は Rainmeter と同じく変更時に再起動を確認し、`OK` でアプリを再起動、キャンセルで元の値に戻します。`0`（既定）では GPUI の Direct3D 11 WARP によるソフトウェア描画、`1` ではハードウェア GPU を使用し、この値は起動時に反映されます。`Language` は Rainmeter 互換の LCID（例: `1041`、`1033`）で、実行ファイル隣の `Languages\<LCID>.rmlang`、`%LOCALAPPDATA%\Stellarmeter\Languages`、`%ProgramFiles%\Rainmeter\Languages` の順に読み込みます。未指定時は `HKLM\Software\Rainmeter\Language`、Windows の UI 言語、`1033` の順にフォールバックし、`1033` と `1041` は組み込み文言でも動作します。管理画面・スキンのコンテキストメニュー・アプリケーションメニュー・Debug・About の文言へ反映し、管理画面の言語ボタンから表示名付きの一覧を開いて選択できます。
- `.rmlang` の RTL フラグが有効な場合は管理画面・Debug・About の配置と文字揃えを左右反転し、Windows のキャプションと同じ配置の RTL タイトルバーを描画します。RTL と LTR を切り替える際は管理画面・Debug・About を開き直してタイトルバーを再作成し、スキンとアプリケーションのネイティブメニューとメッセージボックスにも RTL の表示順を適用します。
- `!About` は Debug 画面を開き、`!About Version` はバージョン情報の About 画面を開きます。`!About Log`・`!About Skins`・`!About Measures` などは対応する Debug タブを選びます。
- `!Debug [TabName]` は Debug 画面を開きます。タブは `Log`、`Skins`（旧 `Skin`・`Measures`）、`Display`、`Network`、`Plugins` です。`!Debug Skin Config` はアクティブな設定だけを選択し、見つからない場合はエラーを出力します。Debug の Log には `!Log` の直近 200 件を表示し、Skins では表示中のスキンの設定・パス・サイズ・倍率・更新間隔を確認できます。
- `!TrayMenu` はカーソル位置にアプリケーションのコンテキストメニューを開きます。Manage、Debug、About、Help、Refresh all、Exit を選べます。
- `!LsBoxHook` は旧スキン向けの互換命令として受理し、何もしません。

`DynamicVariables=1` のセクションは更新時に変数を読み直します。
連続する角括弧付きの命令を左から実行し、対象名 `*`、`Group=名前`、`!UpdateMeterGroup` などのグループ指定も扱います。
`Update=-1` では初回の更新後、定期タイマーを起動しません。

### ウィンドウの操作

- `!Show`、`!Hide`、`!Toggle` でスキンの表示を切り替えます。非表示でも更新やタイマーは続きます。`!ShowFade`、`!HideFade`、`!ToggleFade` は徐々に表示を変えます。`!FadeDuration` で所要時間をミリ秒で指定できます（既定は 250）。
- `!Move X Y` で描画領域の左上を移動します。`!KeepOnScreen`、`!Draggable`、`!ClickThrough`、`!SnapEdges`、`!AutoSelectScreen` は 1 で有効、0 で無効、-1 で切り替え、グループ版にも対応します。`--click-through` で起動した場合は常にクリックを背後に通します。`!SnapEdges` は移動中に画面の作業領域と他のスキンの辺へ 10 ピクセル以内で吸着し、Ctrl または Shift を押している間は無効になります。`!AutoSelectScreen` はウィンドウを含むモニターに合わせて `$DisplayW` や番号なしの `#SCREENAREAWIDTH#` などを更新し、無効時は選択したモニターを維持します。設定は `%LOCALAPPDATA%\\Stellarmeter\\*.pos` に保存されます。スキンの `[Rainmeter]` には `DefaultWindowX`・`DefaultWindowY`・`DefaultAnchorX`・`DefaultAnchorY`、`DefaultDraggable`、`DefaultClickThrough`、`DefaultAlwaysOnTop`、`DefaultKeepOnScreen`、`DefaultSnapEdges`、`DefaultAutoSelectScreen`、`DefaultSavePosition`、`DefaultStartHidden`、`DefaultAlphaValue`、`DefaultFadeDuration`、`DefaultOnHover`、`DefaultZoom` を指定できます。`DefaultWindowX` / `DefaultWindowY` は保存済み座標がない初回起動時に使われ、`%`、`R` / `B`、`@0`（仮想デスクトップ）や `@N`（デバイス番号）と数式に対応します。`DefaultAnchorX` / `DefaultAnchorY` は保存済み座標がある場合も倍率変更や画面変更時のアンカーとして使われます。`DefaultOnHover` は 0（なし）、1（ホバーで非表示）、2（ホバーでフェードイン）、3（ホバーでフェードアウト）で、旧 `DefaultHideOnMouseOver` も同じ値として扱います。Ctrl・Shift・Alt を押している間はホバー処理を止めます。`DefaultStartHidden=1` は起動時に隠し、`!Show` で表示できます。`DefaultSavePosition=0` は移動時の座標保存を止めます。右クリックメニューの `Settings` からも各設定と `Zoom` を切り替えられます。
- `[!SetWindowPosition 50% 50% 50% 50%]` は画面の中央にスキンの中心を合わせます。第 3・第 4 引数を省くと直前のアンカーを維持し、`!SetAnchor` でアンカーだけ変更できます。右端・下端を基準にする `R` と `B`、画面指定の `@1` などと仮想デスクトップ全体の `@0`、括弧付きの数式も使えます。
- `!SetZoomFactor Factor [Config]` はスキン全体の表示倍率を変更します。Factor は `1.5` や括弧付きの数式で指定し、10%〜500%（0.1〜5）に丸めて制限します。`Default` はスキン固有の倍率を消して既定倍率に戻します。倍率はウィンドウサイズ・描画・マウス入力に反映され、現在のアンカー位置を保ったまま拡縮します（既定のアンカーは左上なので、右下へ拡大します）。スキン固有の倍率は `%LOCALAPPDATA%\Stellarmeter\*.pos` に保存され、次回表示時に復元されます。`[$SkinZoomFactor]`、`[$SkinZoomedW]`、`[$SkinZoomedH]` で現在の倍率と拡縮後のサイズを参照できます。省略可能な Config、`!SetZoomFactorGroup`、`!Skin:SetZoomFactor "Group=名前"` にも対応します。
- `%LOCALAPPDATA%\Stellarmeter\Rainmeter.ini` の `[Rainmeter]` に `DefaultZoom`（10〜500 の整数パーセント、既定 100、括弧付きの数式も可）、`ForceDefaultZoom`（1 で全スキンを DefaultZoom に固定し、数値の `!SetZoomFactor` では変更しない）、`SelectedColor`（選択オーバーレイの色、既定は `ADD8E6`）を指定できます。スキンの右クリックメニューには `Settings > Zoom` があり、Default、80%〜150%、現在のカスタム倍率を選べます。
- Ctrl+Alt+左クリックでスキンを選択すると、選択オーバーレイを表示してドラッグ移動と矢印キーによる移動（Ctrl で 10 ピクセル）ができます。選択中のスキンはドラッグ可能・画面内維持なし・クリック透過なしとして扱われ、選択解除で元の設定に戻ります。`[Rainmeter]` の `DragGroup` に `|` 区切りのグループ名を指定すると、同じグループに属するスキンがまとめて選択・移動されます。`SelectedColor` はスキンの `[Rainmeter]` でも上書きでき、`!SetOption Rainmeter SelectedColor ...` で変更できます。選択中の右クリックメニューから全スキン選択、選択中のスキンの更新・アンロードができます。別のスキンやウィンドウをクリックすると選択を解除します。
- `!SetTransparency` は 0（透明）から 255（不透明）まで指定できます。`!ZPos`（旧 `!ChangeZPos`）は -2 と -1 を最背面、0 を通常、1 を最前面、2 を継続的に最前面へ戻す設定として扱います。`--desktop` で起動した場合は最背面を優先し、Win+D の Show desktop 中も表示を維持します。`%LOCALAPPDATA%\Stellarmeter\Rainmeter.ini` の `[Rainmeter]` に `NormalStayDesktop`（既定 1）を指定でき、1 のとき `AlwaysOnTop=0` の通常スキンも Show Desktop 中に表示を維持します。壁紙そのものへの埋め込みは行わず、Rainmeter と同じ Z オーダー方式で表示します。
- `!ShowBlur`、`!HideBlur`、`!ToggleBlur`、`!AddBlur Region`、`!RemoveBlur Region` は Windows 7 向けの旧 Aero Blur 命令として受理します。Windows 10/11 では Rainmeter の旧 Aero Blur も描画されないため、描画やエラーには反映しません。Region は `Type,TopX,TopY,BottomX,BottomY[,Radius]` 形式で、省略可能な Config とグループ指定にも対応します。

たとえば `[!FadeDuration 400 "Studio\Clock"][!HideFade "Studio\Clock"]` は時計を 400 ミリ秒かけて隠します。`[!ShowGroup Clocks]` のようにグループ単位でも操作できます。

### 待機と繰り返し

`[!ShowMeter Notice][!Redraw][!Delay 2000][!HideMeter Notice][!Redraw]` は Notice を 2 秒間だけ表示します。`!Delay` は同じ操作に続く命令だけを待機させ、待ち時間は最短 16 ミリ秒です。待機中も別の操作や通常の更新は続きます。

`Measure=ActionTimer` と `Measure=Plugin` + `Plugin=ActionTimer.dll` では、名前付きの操作を `ActionList1=Start | Wait 250 | Repeat Step, 50, 10 | Finish` のように指定します。`[!CommandMeasure Timer "Execute 1"]` で Timer のリストを実行し、`[!CommandMeasure Timer "Stop 1"]` で中止します。同じリストの重複実行は無視され、`IgnoreWarnings=1` でその警告を抑制できます。再読み込み時には保留中の操作を取り消します。

### スキン間の操作

同じプロセスにある別のスキンを、フォルダー名で指定できます。たとえば `[!SetVariable Accent FFCB78 "Studio\Clock"][!Update "Studio\Clock"]` は時計だけの変数を変更して更新します。末尾の設定名に `*` を渡すと全スキンが対象になります。`!SetVariableGroup`、`!UpdateGroup`、`!RefreshGroup` などは [Rainmeter] の Group を対象にします。

`[!ActivateConfig "Studio\Clock" "Full.ini"]` は同じフォルダーの別の INI に切り替えます。ファイル名を省くと次の INI に進みます。起動先は元のスキンの `#SKINSPATH#` 以下に限定し、親ディレクトリへの移動、リンク、@Resources、@Vault は使用できません。起動先にも元の起動オプションが適用されます。スキン間で命令が循環するのを防ぐため、キューが空になるまでに受け付ける命令は送信 256 回、合計 4096 件までです。上限を超える送信はまとめて破棄されます。

InputText、SysInfo、WebParser、FolderInfo、FileView、RecycleManager は `Measure=名前` と `Measure=Plugin` + `Plugin=名前.dll` の両方を処理します。

InputText のメジャー名が Entry の場合、`[!CommandMeasure Entry SearchTerm]` で入力欄を開き、確定した値を変数 SearchTerm に設定できます。入力欄の既定サイズは 200 × 22、既定フォントは Microsoft Sans Serif 8.25 pt です。

複数の命令を順番に実行する場合は `[!CommandMeasure Entry "ExecuteBatch All"]` を使います。All の代わりに単一番号や番号範囲も指定できます。`$UserInput$` は大文字と小文字を区別しません。これを含む Command ごとに入力欄が開き、同じ Command 内の複数の bang には同じ値が渡ります。入力のない Command はそのまま実行します。Esc で残りのバッチを中止し、OnDismissAction を実行します。

InputText の各 Command の末尾に `Y=40 DefaultValue="次の入力" Password=1` のように指定すると、その入力欄だけ設定を上書きできます。InputNumber、InputLimit、FocusDismiss、StringAlign、StringStyle、TopMost にも対応します。Password は表示をマスクし、コピーと切り取りを抑止します。入力値はメジャーとスキンのアクションから読み取れるため、信頼できるスキンで使用してください。パスワード以外は長い行を折り返し、Ctrl+Enter で改行を入力できます。改行は InputLimit で2文字として数え、確定時は CRLF になります。入力欄はスキンとは独立したウィンドウとして開き、スキンの範囲外にも表示できます。TopMost は入力欄の Z 位置を指定し、1 で常に最前面、0 で通常、省略時はスキンの TopMost 設定に従います。FocusDismiss が 0 のときはスキンを操作できないモーダル動作になり、1（既定）では入力欄の外をクリックすると入力を取り消して OnDismissAction を実行します。AlwaysOnTop=2（継続的な最前面）のスキンとは併用できません。

外部の Rainmeter プラグイン DLL は、環境変数 `STELLARMETER_PLUGIN_DIR` で指定したローカルの絶対パス、`<実行ファイル>\Plugins`、`<実行ファイル>\Defaults\Plugins`、`%LOCALAPPDATA%\Stellarmeter\Plugins`、`%APPDATA%\Rainmeter\Plugins` の順に探して読み込みます。`Plugin=Plugins\Name.dll` のようにパスが付いていても、ファイル名だけを使ってこれらのフォルダーから探します。従来の `Initialize`・`Finalize`・`Update`・`Update2`・`GetString`・`ExecuteBang` と、現在の `Reload` を使う API に対応し、`RmReadString`、`RmReadStringFromSection`、`RmReadFormula`、`RmReadFormulaFromSection`、`RmReplaceVariables`、`RmPathToAbsolute`、`RmExecute`、`RmGet`、`RmLog`、`RmLogF`、`LSLog`、`ReadConfigString` を提供します。`RmLogF` は printf 形式の書式引数を展開してログへ記録します。プラグインがエクスポートする独自関数は `[Measure:Function(arg1, arg2)]` のセクション変数として呼び出せ、`Initialize`・`Reload`・`Update`・`GetString`・`ExecuteBang`・`Finalize`・`HandleSkinSettingChange`・`Update2`・`GetPluginAuthor`・`GetPluginVersion` は予約名として拒否します。`DynamicVariables=1` でオプションが変わると `Reload` を呼び、`!CommandMeasure` は `ExecuteBang` に渡します。プラグインから `RmExecute` で実行した Bang は通常のスキン命令として処理されます。廃止された `PluginBridge` は `GetConfig`・`GetWindow`・`GetVariable`・`SetVariable` に対応し、未知のコマンドは `noop` を返します。

`Measure=Plugin` のプラグイン名はスキンの読み込み時に決まります。`DynamicVariables=1` や `!SetOption` で他のオプションを更新しても、プラグイン自体は切り替わりません。

DLL が見つからない場合や Windows が読み込めない場合、通常表示では該当する Measure のエラーを記録して他の更新を続けます。`--check` では問題のある DLL をスキンごとに重複を除いて報告します。展開したスキンの DLL を試す場合は、信頼できる DLL だけを含むフォルダーを指定してください。プレビューや検査でもネイティブコードが実行されます。

```powershell
$env:STELLARMETER_PLUGIN_DIR = 'C:\RainmeterSuite\Plugins\64bit'
cargo run -- --check 'C:\RainmeterSuite\Skins'
```

### TextEdit メーター

`cargo run -- examples/Notes.ini` でメモを入力できます。Shift+Enter で改行し、Enter または Pin で下の読み取り専用欄に表示します。メモはスキンを閉じると消えます。

`Meter=TextEdit` の編集には `[Rainmeter]` の `AccurateText=1` または `SyntaxVersion=2` が必要です。単一行・複数行、プレースホルダー、選択、コピー・貼り付け、元に戻す・やり直し、文字数制限、入力フィルターと正規表現の部分一致に対応します。`Password=1` は表示をマスクし、コピーと切り取りを抑止します。`CaretColor` の既定値は `FontColor`、`SelectionColor` の既定値は Windows のハイライト色を 50% の不透明度にした色です。スキンのアクションには実際の値を渡すので、信頼できるスキンで使用してください。

`!TextEdit:` に続けて Focus、Submit、Dismiss、Clear、Reset、SetText、Select、SelectAll、ScrollByLine、ResetScroll を指定できます。OnFocusAction、OnSubmitAction、OnDismissAction から `[$Input]` と `[$Input:Match0]` ～ `[$Input:Match10]` を参照できます。

## Lua スクリプト

`Measure=Script` と `ScriptFile=#@#Calendar.lua` のような指定で、組み込みの Lua 5.1 を使えます。`--check` は指定ファイルの存在と構文を検査します。スクリプト本体と `dofile` は実行しません。

- `Initialize()` は読み込み時に一度、`Update()` は Measure の更新時に呼び出されます。数値と文字列を別々に返すスクリプト、`!CommandMeasure` からの関数呼び出しにも対応します。
- `SKIN` から変数、Measure、Meter の取得、オプション変更、数式評価、変数展開、Bang の実行ができます。`SELF` と取得したオブジェクトからは名前・オプション、Measure の値、Meter の位置やサイズなどを取得できます。Lua からの命令も通常のスキンと同じ外部起動・通信の設定に従います。
- `os.time`、`os.date`、`os.clock`、`os.difftime`、日時用の `os.setlocale` が使えます。`loadstring` は 1 MiB 以下のテキストを同じ Lua 環境でコンパイルします。バイトコードは受け付けません。
- `os.getenv(name)` は INI の `[%name]` と同じ Windows 環境変数を参照します。該当する変数がない場合は `nil` を返します。
- `io.open` のモードに `b` を付けると、BOM、改行、NUL を変換せずにバイト列を読み書きできます。テキストと同様に対象は `#ROOTCONFIGPATH#` 配下に限り、書き込みには `--allow-write` が必要です。
- `pcall`、`xpcall` で Lua のエラーを処理できます。実行時間・命令数、読み込むファイル数、アクション数の上限を超えた場合は、保護呼び出しの中でも処理を中断します。
- `io.open` はテキストの読み取り（`r`）、上書き（`w`）、追記（`a`）と、読み書き兼用の `r+`・`w+`・`a+` に対応します。`read` は行・全体・数値・バイト数を組み合わせて読み取れます。`seek` は改行を LF に変換した Lua 文字列のバイト位置を使います。`lines`、`write`、`flush`、`close` も使えます。`w`・`w+` ではファイルを開いた時点で内容が消去され、書き込んだ内容は `flush` または `close` で保存されます。ファイルの範囲と書き込み権限は `SKIN:ReadTextFile`、`SKIN:WriteTextFile` と同じです。
- LuaJIT 固有の機能、`io.popen`、`os.execute`、`package`、`debug` には対応していません。`ScriptFile` は `.lua` ファイルを指定します。`ScriptFile` と `dofile` は `#ROOTCONFIGPATH#` 配下の 1 MiB 以下のファイルに限ります。`SKIN:ReadTextFile(path)` と `SKIN:WriteTextFile(path, text, encoding)` は `#ROOTCONFIGPATH#` 配下のテキストファイルだけを扱い、書き込みには `--allow-write` が必要です。`encoding` は `UTF-8`（既定、BOM 付き）、`ANSI`、`UTF-16` に対応します。各 Lua 環境のメモリ上限は 16 MiB です。長時間の処理は命令数と経過時間を定期的に確認して中断します。
- BOM なしのスクリプトを `SyntaxVersion=1` で使う場合は、旧式の `PROPERTIES` テーブルとスクリプトの `GetStringValue()` も処理します。

未対応のオプションは無視されることがあります。

## 検証

```powershell
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```
