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
cargo run -- examples/Counter.ini
cargo run -- examples/Focus.ini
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

Counter.ini は定期更新を使わず、+1、-1、Reset、またはバーをクリックして値を変えます。5 に達すると IfCondition で色と見出しを切り替えます。

Focus.ini の下段をクリックして文字を入力し、Enter で確定、Esc で取り消します。入力内容はメモリ内にのみ保持します。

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

- `--allow-launch` はスキンからの URL、ファイル、実行ファイルの起動を許可します。信頼できるスキンだけに指定してください。たとえば Google の検索をブラウザーで開くにはこのオプションが必要です。
- `--allow-web` は WebParser に HTTP・HTTPS での取得を許可します。指定しない場合、Network スキンの IP は N/A になり、通信速度は引き続き表示されます。ローカルの file URL は指定なしで読めます。
- `--desktop` は起動時に最背面に置き、クリックでのアクティブ化を抑えます。壁紙への埋め込みや Win+D 後の表示維持は未対応です。
- `--click-through` はウィンドウ全体のクリックを背後に通します。位置の調整はこのオプションを外して行います。
- `--allow-write` は `!WriteKeyValue` による設定ファイルの更新と、FileView の `IconPath` へのアイコン保存を許可します。信頼できるスキンだけに指定してください。プレビューと `--check` では無効です。
- `--allow-script` は表示するスキンの Lua 実行を許可します。信頼できるスキンだけに指定してください。`--manage --allow-script` でもプレビュー中の Lua は実行しません。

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

`--check` はウィンドウを開かず、INI の読み込み、初回更新、画像のデコードを検査します。起動時のアクションも解析しますが、外部アプリの起動と WebParser の取得は実行しません。実際の文字の計測や描画、マウス操作、未対応オプションの網羅的な検出は対象外です。

フォルダーを指定すると配下の .ini を順番に検査します。@Resources、@Vault、ジャンクションなどの再解析ポイントは探索から除外します。失敗したファイルは理由を表示し、残りの検査を続けます。すべて成功した場合は終了コード 0、初期化エラーや対象がない場合は 1 です。

## 現在の対応範囲

- UTF-8 と BOM 付き UTF-16LE の INI（BOM のないファイルが UTF-8 でない場合は Windows の既定の ANSI コードページを使用）、`@Include`、変数の入れ子・エスケープ、MeterStyle
- Windows の環境変数を `[%SystemDrive]` 形式で参照できます。既定の `SyntaxVersion=1` は従来の `%SystemDrive%` と Image の `Path` も扱います。
- `SyntaxVersion=2` は常に正確な文字計測を使用し、従来のパス指定には `ImagePath` を使います。通常のオプションにある `%変数名%` はそのまま残ります。先に処理する `[Variables]` 内と `@Include` は例外です。3 以上を指定したスキンは読み込み時にエラーを返します。
- `#@#`、`#CURRENTPATH#`、`#CURRENTFILE#`、`#CURRENTCONFIG#`、`#ROOTCONFIGPATH#` などのパス変数。`#SETTINGSPATH#` は `%LOCALAPPDATA%\Stellarmeter\` を指します。
- Time の Format、FormatLocale、固定オフセットの TimeZone、数値と日時文字列の TimeStamp、TimeStampFormat。`FormatLocale` 未指定時は英語、`Local` は OS のロケールを参照します。夏時間コードや Windows 固有の書式すべてには対応していません。
- Update、複数の Measure を参照する %1・%2、時刻の `[MeasureName:TimeStamp]`
- Measure の文字列 `[Name]`、数値 `[Name:]`、桁数・倍率・割合（`[Name:/1024,2]`、`[Name:%,1]`）、MinValue、MaxValue、EncodeURL、EscapeRegExp
- Meter の X・Y・W・H・XW・YH 参照。たとえば `DynamicVariables=1` と `X=([Title:XW]+8)` を指定すると、Title の右端から 8 ピクセル空けて配置します。
- `[\9733]` と `[\x2605]` のような文字参照で記号を表示できます。`[\[#Glyph]]` や `[\[&Code]]` のように変数や Measure から文字コードを取得することもできます。
- String の W・H は省略した軸ごとに文字列を実測します。StringAlign の上下左右・中央揃え、空白区切りの単語の均等割り付け（Justify）、相対座標 r / R に対応します。ClipString=1 / 2 は文字幅に応じて改行し、収まらない部分に省略記号を付けます。ClipString=2 では ClipStringW・ClipStringH で上限を指定できます。
- 既定の文字組みでは文字間と左右・下部の余白を加味し、`AccurateText=1` でその余白を外します。文字幅の実測値は折り返しと相対配置にも使用します。
- String の `InlineSetting` と `InlinePattern` は番号付き指定と正規表現のキャプチャに対応します。Color、GradientColor、GradientColor1、Shadow、Face、Size、Weight、Case、CharacterSpacing、Italic、Oblique、Underline、Strikethrough、Typography、None を組み合わせられます。OpenType 機能の効果はフォントによって異なります。グラデーションは一致した範囲ごと、折り返しや改行では行ごとに描きます。Shadow は色、透明度、位置とぼかしを指定できます。Stretch は未対応です。
- String の Prefix、Postfix、TrailingSpaces、FontWeight と、StringEffect の Shadow・Border、FontEffectColor を扱います。フォントによって字形や改行位置が Rainmeter と異なる場合があります。
- `@Resources\Fonts` 直下の TTF / OTF と、旧式の `LocalFont`・`LocalFont2` などで指定したフォントは、`FontFace` にファミリー名を指定して使えます。Windows にはインストールせず、プレビューを含む同じプロセスの全スキンで共有します。ファイルはローカルの 64 MiB 以下のものが対象です。読み込み済みのファイルを差し替えた場合はアプリを再起動してください。
- 初回に表示範囲を決め、`DynamicWindowSize=1` で更新時にもウィンドウを伸縮します。`SkinWidth` と `SkinHeight` を指定した軸は固定します。
- Bar は縦・横の向きと Flip に対応します。BarImage を指定すると、加工後の画像サイズを使用し、値に応じた範囲を表示します。BarBorder を指定すると両端の画像を残して中央の長さが変化します。
- Line の複数系列・Scale・線幅・接合部・水平目盛り、Histogram の 1 系列・2 系列と重なりの色。両方で AutoScale・GraphStart・GraphOrientation・Flip を指定できます。Histogram では PrimaryImage、SecondaryImage、BothImage で系列ごとの画像を指定できます。PrimaryImage の加工後の寸法が W と H より優先されます。2 系列で画像を使う場合は、同じ寸法の 3 枚を指定してください。各画像に個別の ImagePath、ImageCrop、ImageTint、GreyScale などを指定できます。
- Roundline の針と扇形・円環、ValueRemainder、StartAngle と RotationAngle、ControlAngle・ControlStart・ControlLength と各 Shift
- `TransformationMatrix` の 6 要素でメーターを拡大縮小・反転・傾斜・移動できます。描画はスキン左上を基準とし、レイアウトと通常のクリック判定には変換前の座標を使います。Shape のクリック判定はメーター内の図形座標に行列を適用します。
- String の `Angle` はラジアンで指定します。文字揃えに応じて上辺の左端・中央・右端を中心に文字だけが回転します。
- `Container=メーター名` で親の描画領域と透明度を使い、子の表示を切り抜きます。親自身はマスクに使い、子だけを表示します。子の座標は親の左上から測り、`r` と `R` は同じ親の中で直前の子を参照します。最初の子の `R` は `r` と同じ扱いです。親の入れ子はできません。
- Shape の Rectangle、Ellipse、Line、Arc、Curve、Path・Path1、Combine（Union、Intersect、XOR、Exclude）。複数の図形、Extend、塗り・線色、多色の LinearGradient と RadialGradient（末尾に `1` を付けたガンマ補正にも対応）、線幅・端・接合部・破線、Rotate、Scale、Skew、Offset と TransformOrder を扱います。Path と Path1 の途中で SetNoStroke と SetRoundJoin を切り替えられます。
- Shape のマウス操作は線と塗りの形状で判定します。透明色の塗りは操作でき、Exclude で開けた穴は背後のメーターに操作が届きます。W と H を超えた部分も描画と判定の対象です。
- Image の単色・グラデーション塗り、ImageName と ImagePath、MeasureName から得たファイル名、複数の Measure を組み合わせる `ImageName=%1-%2.png`
- PNG、JPEG、BMP、GIF（先頭フレーム）、TIFF、WebP、ICO。拡張子を省くと PNG を使います。表示と `--check` は同じ画像処理を使用します。
- ImageCrop の5種類の基準点、ImageFlip、ImageRotate、UseExifOrientation、Greyscale、ImageTint、ImageAlpha、ColorMatrix1～5
- PreserveAspectRatio、Tile、ScaleMargins、MaskImageName と MaskImagePath。マスクと元画像のアルファを合成し、マスクの縦横比に合わせて元画像の中央を切り抜きます。回転や拡大の境界に Rainmeter 本体とわずかな色の差があります。
- Rotator の ImageName、OffsetX・OffsetY、StartAngle、RotationAngle と ValueRemainder。Measure の割合または時刻などの余りから画像の回転角度を計算します。
- Bitmap の BitmapImage、BitmapFrames、BitmapZeroFrame、BitmapExtend、BitmapDigits、BitmapAlign、BitmapSeparation。縦並び・横並びの画像を使えます。BitmapTransitionFrames を指定すると、[Rainmeter] の TransitionUpdate（既定 100 ミリ秒）に従って中間のコマを描きます。
- Button の ButtonImage と ButtonCommand。通常・押下・ホバーの順に並べた3コマの画像を使い、透明部分のクリックやボタン外での解放では命令を実行しません。
- メーターの Padding、`BackgroundMode=2` の単色背景、SolidColor と SolidColor2 によるグラデーション、GradientAngle、`BackgroundMode=3` と BackgroundMargins による背景画像の分割伸縮
- `#SCREENAREAWIDTH#`、`#WORKAREAHEIGHT#` などの画面・作業領域の変数と `@N` での画面指定、プライマリー・仮想デスクトップ、`#CURRENTCONFIGWIDTH#`・`#CURRENTCONFIGHEIGHT#`、`[$DisplayW]`・`[$SkinW]` など。モニター構成はスキン読み込み時に取得します。
- Power の ACLine、Status、Status2、Percent、Lifetime と Format、MHz、Hz。従来の `Measure=Plugin` と `Plugin=PowerPlugin.dll` も利用できます。
- SysInfo の画面数・解像度・作業領域、PC 名・ユーザー名、Windows のバージョンと製品名・ビット数、ページサイズ、アイドル時間、タイムゾーン。ネットワーク情報など一部の SysInfoType は未対応です。
- `FileView` は `Path=[親Measure名]` を使って、ファイル名、種類、サイズ、日時、フルパス、フォルダー別の件数・容量を参照できます。`Recursive`、`SortType`、拡張子・ワイルドカードの絞り込み、`Count`・`Index`・`IgnoreCount`、`FinishAction` に対応します。`Path` が空の親はドライブ一覧を返します。
- `Type=Icon` は Windows のシステムアイコンを `SystemImage:番号,サイズ` として Image メーターに渡します。Small、Medium、Large、ExtraLarge に対応します。拡張子とフォルダーの種類に対応するアイコンを使用します。実行ファイルごとの独自アイコンには未対応です。`IconPath` に `.ico` ファイルを指定し、`--allow-write` を付けると保存したファイルのフルパスを返します。許可がない場合やプレビューではファイルを作らず、メモリ内のアイコンを使用します。
- `!CommandMeasure` の `Update`、`PageUp`・`PageDown`、`IndexUp`・`IndexDown`、`PreviousFolder`、`FollowPath`、`Open` で FileView を操作できます。ファイルを開くには `--allow-launch` が必要です。シェルのコンテキストメニューとプロパティ表示は未対応です。
- `FolderInfo` の `FileCount`、`FolderCount`、`FolderSize` と各 `Str` 形式を扱います。`Folder=[親Measure名]` で同じ集計を参照できます。`IncludeSubFolders`、`IncludeHiddenFiles`、`IncludeSystemFiles`、ファイル名を選ぶ `RegExpFilter` に対応します。再集計は最短で10秒間隔です。
- `Quote` は `PathName` に指定されたテキストから `Separator` 区切りの文字列を、フォルダーからはファイルのフルパスを無作為に選びます。`Subfolders`、`FileFilter=*.jpg;*.png`、旧式の `Plugin=QuotePlugin.dll` にも対応します。末尾の改行で空の項目が選ばれることがあります。
- ファイルとフォルダーは通常表示・プレビューではバックグラウンドで読み、`--check` では完了まで待ちます。ローカルパスが対象で、再解析ポイントをたどりません。1回の走査は25万項目、Quote のテキストファイルは8 MiB が上限です。
- Registry は Windows レジストリを読み取り専用で開きます。`RegHKey` は HKCU（既定）、HKLM、HKCR、HKCC、HKU と各正式名に対応します。`RegKey` と `RegValue` で文字列・複数文字列・DWORD・QWORD・バイナリを取得でき、`RegValue` を省くと既定値を読みます。`OutputType=SubKeyList` / `ValueList`、`OutputDelimiter`、`NumberConversionFormat=Locale` にも対応します。HKEY_PERFORMANCE_DATA と HKEY_DYN_DATA は未対応です。
- CPU（`Processor=0` は全体、1 以降は論理プロセッサー別）、PhysicalMemory、SwapMemory、UpdateDivider、AverageSize、Percentual、水平・垂直 Bar
- FreeDiskSpace の容量・ラベル・種類、RecycleManager の件数とサイズ、Scale と AutoScale
- NetIn、NetOut、NetTotal、Interface、UseBits、Cumulative（起動後の累積）
- WebParser の URL・RegExp・StringIndex・StringIndex2・UpdateRate・ErrorString と親子参照。取得上限は 4 MiB、タイムアウトは 12 秒です。
- JSON の取得には `JSONPointer` が使えます。`JSONPointer=1` で取得結果を子に渡し、`URL=[親Measure名]` と `JSONPointer=/items/0/name` で配列の先頭要素の名前を選択できます。子のポインターは親が選択した値を起点とし、キー名の大文字・小文字を区別します。`RegExp` を併記した場合は正規表現が優先されます。
- String Measure のテキストと先頭の数値の読み取り、NumberConversionFormat=Locale。表示用の Substitute を適用する前の数値を Calc で参照できます。
- Uptime の稼働秒数と SecondsValue、Format の日・時・分・秒、ゼロ埋めと AddDaysToHours
- WebParser の RegExp、IfMatch、RegExpSubstitute に PCRE2 を使います。先読み・後読み、後方参照、名前付きキャプチャ、`\K` などに対応します。`\w` などに Unicode 文字属性を適用するにはパターン先頭に `(*UCP)` を付けます。1 回の照合にマッチ処理 100 万回、深さ 1,000、ヒープ 8 MiB の上限があります。
- Substitute の通常置換と RegExpSubstitute=1。正規表現の置換には `\0`（一致全体）と `\1` 以降（キャプチャ）を使用できます。
- Calc の四則演算、累乗 `**`、ビット演算、比較、条件演算、数学関数、Measure 名と Counter の参照
- Loop の StartValue・EndValue・Increment・LoopCount。終点を超える場合は終点で止まり、指定回数に達するまで繰り返します。`[!Loop:Reset Count]` または `[!CommandMeasure Count Reset]` で開始値に戻せます。
- Process は `ProcessName=example.exe` のように実行ファイル名を指定します。実行中は 1、停止中は -1 を返します。従来の `Measure=Plugin` と `Plugin=Process.dll` の組み合わせも使えます。
- Calc の `Random` は LowBound から HighBound までの整数を返します。既定では読み込み時に固定し、UpdateRandom=1 で更新ごとに抽選します。UniqueRandom=1 では上下限の差が 65,535 以下なら、一巡するまで同じ値を返しません。
- MinValue、MaxValue、InvertMeasure、NumOfDecimals、位置とサイズの数式、16進数の色指定
- CPU は Measure ごとの初回測定を基準にし、2回目以降に使用率を表示します。`AverageSize` で直近の更新値の移動平均を取り、初回はその値で計算期間を埋めます。SWAP は Windows のコミット上限と残量から計算します。

## 条件と更新

- `IfCondition`、`IfTrueAction`、`IfFalseAction` と、文字列を対象にする `IfMatch`、`IfMatchAction`、`IfNotMatchAction` を処理します。2 以降の番号付き条件も使用できます。
- 既定では真偽が切り替わるときに実行します。`IfConditionMode=1`、`IfMatchMode=1` は毎回実行します。`IfEqualValue`、`IfAboveValue`、`IfBelowValue` と対応する Action も使用できます。
- Measure の `OnChangeAction` は初回以降の値の変化で実行します。`OnUpdateAction` は Measure、Meter、スキンに指定できます。`OnRefreshAction` は読み込み直後の更新の最後に実行します。
- WebParser は取得後に `FinishAction` を実行します。接続に失敗すると前回の値を維持し、`OnConnectErrorAction` を実行します。解析失敗時には `ErrorString` と `OnRegExpErrorAction` を使い、後者が未指定の場合は `FinishAction` を実行します。
- `[!WebParser:Refetch Feed][!UpdateMeasure Feed]` は次の定期取得を待たずに再取得します。`!WebParser:ClearResults Feed` は Feed と直属の子の結果をクリアします。従来の `!CommandMeasure` の `Update`、`Reset` も使えます。
- 1 回の操作または更新で 1,024 命令を超えると循環を防ぐためその処理を中断します。

## 操作

マウスの押下・解放・ダブルクリック、進入・退出、ホイールを処理します。
`$MouseX$`・`$MouseY$` は操作を定義したメーター（またはスキン）の左上からの距離、`$MouseX:%$`・`$MouseY:%$` は割合を返します。MouseActionCursor と MouseActionCursorName（HAND、TEXT、CROSS、NO、サイズ変更系）も利用できます。独自のカーソルファイルは未対応です。
メーターまたは [Rainmeter] セクションなどから次の命令を利用できます。

- `!SetVariable`、`!SetOption`、`!MoveMeter`、`!ShowMeter`、`!HideMeter`、`!ToggleMeter`
- `!WriteKeyValue` で既存の設定ファイルの値を変更できます。起動時に `--allow-write` を付けた信頼できるスキンだけが対象です。プレビューと `--check` は書き込みません。
- 例として `[!WriteKeyValue Variables Accent 80E6CA "#@#Settings.inc"][!Refresh]` は色を保存してスキンを読み直します。ファイル名を省くと現在のスキンの INI に書き込みます。対象は `#SKINSPATH#` または `#SETTINGSPATH#` 内の 16 MiB 以下のローカルファイルです。元の文字コードに変換できない場合は書き込みを中止します。
- `!EnableMeasure`、`!DisableMeasure`、`!ToggleMeasure`、`!PauseMeasure`、`!UnpauseMeasure`、`!TogglePauseMeasure`
- `!UpdateMeasure`、`!UpdateMeter`、`!Update`、`!Redraw`、`!Refresh`、`!DeactivateConfig`
- `!ActivateConfig`、`!ToggleConfig`、`!Skin:Load`、`!Skin:Toggle`、`!Skin:Unload`、`!RefreshApp`

`DynamicVariables=1` のセクションは更新時に変数を読み直します。
連続する角括弧付きの命令を左から実行し、対象名 `*` や `!UpdateMeterGroup` などのグループ指定も扱います。
`Update=-1` では初回の更新後、定期タイマーを起動しません。

### ウィンドウの操作

- `!Show`、`!Hide`、`!Toggle` でスキンの表示を切り替えます。非表示でも更新やタイマーは続きます。`!ShowFade`、`!HideFade`、`!ToggleFade` は徐々に表示を変えます。`!FadeDuration` で所要時間をミリ秒で指定できます（既定は 250）。
- `!Move X Y` で描画領域の左上を移動します。`!KeepOnScreen`、`!Draggable`、`!ClickThrough` は 1 で有効、0 で無効、-1 で切り替えます。`--click-through` で起動した場合は常にクリックを背後に通します。
- `[!SetWindowPosition 50% 50% 50% 50%]` は画面の中央にスキンの中心を合わせます。第 3・第 4 引数を省くと直前のアンカーを維持し、`!SetAnchor` でアンカーだけ変更できます。右端・下端を基準にする `R` と `B`、画面指定の `@1` などと仮想デスクトップ全体の `@0`、括弧付きの数式も使えます。
- `!SetTransparency` は 0（透明）から 255（不透明）まで指定できます。`!ZPos` は -2 と -1 を最背面、0 を通常、1 を最前面、2 を継続的に最前面へ戻す設定として扱います。`--desktop` で起動した場合は最背面を優先します。壁紙層への埋め込みは未対応です。

たとえば `[!FadeDuration 400 "Studio\Clock"][!HideFade "Studio\Clock"]` は時計を 400 ミリ秒かけて隠します。`[!ShowGroup Clocks]` のようにグループ単位でも操作できます。

### 待機と繰り返し

`[!ShowMeter Notice][!Redraw][!Delay 2000][!HideMeter Notice][!Redraw]` は Notice を 2 秒間だけ表示します。`!Delay` は同じ操作に続く命令だけを待機させ、待ち時間は最短 16 ミリ秒です。待機中も別の操作や通常の更新は続きます。

`Measure=ActionTimer` と `Measure=Plugin` + `Plugin=ActionTimer.dll` では、名前付きの操作を `ActionList1=Start | Wait 250 | Repeat Step, 50, 10 | Finish` のように指定します。`[!CommandMeasure Timer "Execute 1"]` で Timer のリストを実行し、`[!CommandMeasure Timer "Stop 1"]` で中止します。同じリストの重複実行は無視され、`IgnoreWarnings=1` でその警告を抑制できます。再読み込み時には保留中の操作を取り消します。

### スキン間の操作

同じプロセスにある別のスキンを、フォルダー名で指定できます。たとえば `[!SetVariable Accent FFCB78 "Studio\Clock"][!Update "Studio\Clock"]` は時計だけの変数を変更して更新します。末尾の設定名に `*` を渡すと全スキンが対象になります。`!SetVariableGroup`、`!UpdateGroup`、`!RefreshGroup` などは [Rainmeter] の Group を対象にします。

`[!ActivateConfig "Studio\Clock" "Full.ini"]` は同じフォルダーの別の INI に切り替えます。ファイル名を省くと次の INI に進みます。起動先は元のスキンの `#SKINSPATH#` 以下に限定し、親ディレクトリへの移動、リンク、@Resources、@Vault は使用できません。起動先にも元の起動オプションが適用されます。一連のスキン間命令は循環を防ぐため 256 件を上限としています。

InputText、SysInfo、WebParser、FolderInfo、FileView、RecycleManager は `Measure=名前` と `Measure=Plugin` + `Plugin=名前.dll` の両方を処理します。InputText は `!CommandMeasure` の `ExecuteBatch All`、単一番号、番号範囲に対応します。`$UserInput# Stellarmeter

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
cargo run -- examples/Counter.ini
cargo run -- examples/Focus.ini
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

Counter.ini は定期更新を使わず、+1、-1、Reset、またはバーをクリックして値を変えます。5 に達すると IfCondition で色と見出しを切り替えます。

Focus.ini の下段をクリックして文字を入力し、Enter で確定、Esc で取り消します。入力内容はメモリ内にのみ保持します。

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

- `--allow-launch` はスキンからの URL、ファイル、実行ファイルの起動を許可します。信頼できるスキンだけに指定してください。たとえば Google の検索をブラウザーで開くにはこのオプションが必要です。
- `--allow-web` は WebParser に HTTP・HTTPS での取得を許可します。指定しない場合、Network スキンの IP は N/A になり、通信速度は引き続き表示されます。ローカルの file URL は指定なしで読めます。
- `--desktop` は起動時に最背面に置き、クリックでのアクティブ化を抑えます。壁紙への埋め込みや Win+D 後の表示維持は未対応です。
- `--click-through` はウィンドウ全体のクリックを背後に通します。位置の調整はこのオプションを外して行います。
- `--allow-write` は `!WriteKeyValue` による設定ファイルの更新と、FileView の `IconPath` へのアイコン保存を許可します。信頼できるスキンだけに指定してください。プレビューと `--check` では無効です。
- `--allow-script` は表示するスキンの Lua 実行を許可します。信頼できるスキンだけに指定してください。`--manage --allow-script` でもプレビュー中の Lua は実行しません。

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

`--check` はウィンドウを開かず、INI の読み込み、初回更新、画像のデコードを検査します。起動時のアクションも解析しますが、外部アプリの起動と WebParser の取得は実行しません。実際の文字の計測や描画、マウス操作、未対応オプションの網羅的な検出は対象外です。

フォルダーを指定すると配下の .ini を順番に検査します。@Resources、@Vault、ジャンクションなどの再解析ポイントは探索から除外します。失敗したファイルは理由を表示し、残りの検査を続けます。すべて成功した場合は終了コード 0、初期化エラーや対象がない場合は 1 です。

## 現在の対応範囲

- UTF-8 と BOM 付き UTF-16LE の INI（BOM のないファイルが UTF-8 でない場合は Windows の既定の ANSI コードページを使用）、`@Include`、変数の入れ子・エスケープ、MeterStyle
- Windows の環境変数を `[%SystemDrive]` 形式で参照できます。既定の `SyntaxVersion=1` は従来の `%SystemDrive%` と Image の `Path` も扱います。
- `SyntaxVersion=2` は常に正確な文字計測を使用し、従来のパス指定には `ImagePath` を使います。通常のオプションにある `%変数名%` はそのまま残ります。先に処理する `[Variables]` 内と `@Include` は例外です。3 以上を指定したスキンは読み込み時にエラーを返します。
- `#@#`、`#CURRENTPATH#`、`#CURRENTFILE#`、`#CURRENTCONFIG#`、`#ROOTCONFIGPATH#` などのパス変数。`#SETTINGSPATH#` は `%LOCALAPPDATA%\Stellarmeter\` を指します。
- Time の Format、FormatLocale、固定オフセットの TimeZone、数値と日時文字列の TimeStamp、TimeStampFormat。`FormatLocale` 未指定時は英語、`Local` は OS のロケールを参照します。夏時間コードや Windows 固有の書式すべてには対応していません。
- Update、複数の Measure を参照する %1・%2、時刻の `[MeasureName:TimeStamp]`
- Measure の文字列 `[Name]`、数値 `[Name:]`、桁数・倍率・割合（`[Name:/1024,2]`、`[Name:%,1]`）、MinValue、MaxValue、EncodeURL、EscapeRegExp
- Meter の X・Y・W・H・XW・YH 参照。たとえば `DynamicVariables=1` と `X=([Title:XW]+8)` を指定すると、Title の右端から 8 ピクセル空けて配置します。
- `[\9733]` と `[\x2605]` のような文字参照で記号を表示できます。`[\[#Glyph]]` や `[\[&Code]]` のように変数や Measure から文字コードを取得することもできます。
- String の W・H は省略した軸ごとに文字列を実測します。StringAlign の上下左右・中央揃え、空白区切りの単語の均等割り付け（Justify）、相対座標 r / R に対応します。ClipString=1 / 2 は文字幅に応じて改行し、収まらない部分に省略記号を付けます。ClipString=2 では ClipStringW・ClipStringH で上限を指定できます。
- 既定の文字組みでは文字間と左右・下部の余白を加味し、`AccurateText=1` でその余白を外します。文字幅の実測値は折り返しと相対配置にも使用します。
- String の `InlineSetting` と `InlinePattern` は番号付き指定と正規表現のキャプチャに対応します。Color、GradientColor、GradientColor1、Shadow、Face、Size、Weight、Case、CharacterSpacing、Italic、Oblique、Underline、Strikethrough、Typography、None を組み合わせられます。OpenType 機能の効果はフォントによって異なります。グラデーションは一致した範囲ごと、折り返しや改行では行ごとに描きます。Shadow は色、透明度、位置とぼかしを指定できます。Stretch は未対応です。
- String の Prefix、Postfix、TrailingSpaces、FontWeight と、StringEffect の Shadow・Border、FontEffectColor を扱います。フォントによって字形や改行位置が Rainmeter と異なる場合があります。
- `@Resources\Fonts` 直下の TTF / OTF と、旧式の `LocalFont`・`LocalFont2` などで指定したフォントは、`FontFace` にファミリー名を指定して使えます。Windows にはインストールせず、プレビューを含む同じプロセスの全スキンで共有します。ファイルはローカルの 64 MiB 以下のものが対象です。読み込み済みのファイルを差し替えた場合はアプリを再起動してください。
- 初回に表示範囲を決め、`DynamicWindowSize=1` で更新時にもウィンドウを伸縮します。`SkinWidth` と `SkinHeight` を指定した軸は固定します。
- Bar は縦・横の向きと Flip に対応します。BarImage を指定すると、加工後の画像サイズを使用し、値に応じた範囲を表示します。BarBorder を指定すると両端の画像を残して中央の長さが変化します。
- Line の複数系列・Scale・線幅・接合部・水平目盛り、Histogram の 1 系列・2 系列と重なりの色。両方で AutoScale・GraphStart・GraphOrientation・Flip を指定できます。Histogram では PrimaryImage、SecondaryImage、BothImage で系列ごとの画像を指定できます。PrimaryImage の加工後の寸法が W と H より優先されます。2 系列で画像を使う場合は、同じ寸法の 3 枚を指定してください。各画像に個別の ImagePath、ImageCrop、ImageTint、GreyScale などを指定できます。
- Roundline の針と扇形・円環、ValueRemainder、StartAngle と RotationAngle、ControlAngle・ControlStart・ControlLength と各 Shift
- `TransformationMatrix` の 6 要素でメーターを拡大縮小・反転・傾斜・移動できます。描画はスキン左上を基準とし、レイアウトと通常のクリック判定には変換前の座標を使います。Shape のクリック判定はメーター内の図形座標に行列を適用します。
- String の `Angle` はラジアンで指定します。文字揃えに応じて上辺の左端・中央・右端を中心に文字だけが回転します。
- `Container=メーター名` で親の描画領域と透明度を使い、子の表示を切り抜きます。親自身はマスクに使い、子だけを表示します。子の座標は親の左上から測り、`r` と `R` は同じ親の中で直前の子を参照します。最初の子の `R` は `r` と同じ扱いです。親の入れ子はできません。
- Shape の Rectangle、Ellipse、Line、Arc、Curve、Path・Path1、Combine（Union、Intersect、XOR、Exclude）。複数の図形、Extend、塗り・線色、多色の LinearGradient と RadialGradient（末尾に `1` を付けたガンマ補正にも対応）、線幅・端・接合部・破線、Rotate、Scale、Skew、Offset と TransformOrder を扱います。Path と Path1 の途中で SetNoStroke と SetRoundJoin を切り替えられます。
- Shape のマウス操作は線と塗りの形状で判定します。透明色の塗りは操作でき、Exclude で開けた穴は背後のメーターに操作が届きます。W と H を超えた部分も描画と判定の対象です。
- Image の単色・グラデーション塗り、ImageName と ImagePath、MeasureName から得たファイル名、複数の Measure を組み合わせる `ImageName=%1-%2.png`
- PNG、JPEG、BMP、GIF（先頭フレーム）、TIFF、WebP、ICO。拡張子を省くと PNG を使います。表示と `--check` は同じ画像処理を使用します。
- ImageCrop の5種類の基準点、ImageFlip、ImageRotate、UseExifOrientation、Greyscale、ImageTint、ImageAlpha、ColorMatrix1～5
- PreserveAspectRatio、Tile、ScaleMargins、MaskImageName と MaskImagePath。マスクと元画像のアルファを合成し、マスクの縦横比に合わせて元画像の中央を切り抜きます。回転や拡大の境界に Rainmeter 本体とわずかな色の差があります。
- Rotator の ImageName、OffsetX・OffsetY、StartAngle、RotationAngle と ValueRemainder。Measure の割合または時刻などの余りから画像の回転角度を計算します。
- Bitmap の BitmapImage、BitmapFrames、BitmapZeroFrame、BitmapExtend、BitmapDigits、BitmapAlign、BitmapSeparation。縦並び・横並びの画像を使えます。BitmapTransitionFrames を指定すると、[Rainmeter] の TransitionUpdate（既定 100 ミリ秒）に従って中間のコマを描きます。
- Button の ButtonImage と ButtonCommand。通常・押下・ホバーの順に並べた3コマの画像を使い、透明部分のクリックやボタン外での解放では命令を実行しません。
- メーターの Padding、`BackgroundMode=2` の単色背景、SolidColor と SolidColor2 によるグラデーション、GradientAngle、`BackgroundMode=3` と BackgroundMargins による背景画像の分割伸縮
- `#SCREENAREAWIDTH#`、`#WORKAREAHEIGHT#` などの画面・作業領域の変数と `@N` での画面指定、プライマリー・仮想デスクトップ、`#CURRENTCONFIGWIDTH#`・`#CURRENTCONFIGHEIGHT#`、`[$DisplayW]`・`[$SkinW]` など。モニター構成はスキン読み込み時に取得します。
- Power の ACLine、Status、Status2、Percent、Lifetime と Format、MHz、Hz。従来の `Measure=Plugin` と `Plugin=PowerPlugin.dll` も利用できます。
- SysInfo の画面数・解像度・作業領域、PC 名・ユーザー名、Windows のバージョンと製品名・ビット数、ページサイズ、アイドル時間、タイムゾーン。ネットワーク情報など一部の SysInfoType は未対応です。
- `FileView` は `Path=[親Measure名]` を使って、ファイル名、種類、サイズ、日時、フルパス、フォルダー別の件数・容量を参照できます。`Recursive`、`SortType`、拡張子・ワイルドカードの絞り込み、`Count`・`Index`・`IgnoreCount`、`FinishAction` に対応します。`Path` が空の親はドライブ一覧を返します。
- `Type=Icon` は Windows のシステムアイコンを `SystemImage:番号,サイズ` として Image メーターに渡します。Small、Medium、Large、ExtraLarge に対応します。拡張子とフォルダーの種類に対応するアイコンを使用します。実行ファイルごとの独自アイコンには未対応です。`IconPath` に `.ico` ファイルを指定し、`--allow-write` を付けると保存したファイルのフルパスを返します。許可がない場合やプレビューではファイルを作らず、メモリ内のアイコンを使用します。
- `!CommandMeasure` の `Update`、`PageUp`・`PageDown`、`IndexUp`・`IndexDown`、`PreviousFolder`、`FollowPath`、`Open` で FileView を操作できます。ファイルを開くには `--allow-launch` が必要です。シェルのコンテキストメニューとプロパティ表示は未対応です。
- `FolderInfo` の `FileCount`、`FolderCount`、`FolderSize` と各 `Str` 形式を扱います。`Folder=[親Measure名]` で同じ集計を参照できます。`IncludeSubFolders`、`IncludeHiddenFiles`、`IncludeSystemFiles`、ファイル名を選ぶ `RegExpFilter` に対応します。再集計は最短で10秒間隔です。
- `Quote` は `PathName` に指定されたテキストから `Separator` 区切りの文字列を、フォルダーからはファイルのフルパスを無作為に選びます。`Subfolders`、`FileFilter=*.jpg;*.png`、旧式の `Plugin=QuotePlugin.dll` にも対応します。末尾の改行で空の項目が選ばれることがあります。
- ファイルとフォルダーは通常表示・プレビューではバックグラウンドで読み、`--check` では完了まで待ちます。ローカルパスが対象で、再解析ポイントをたどりません。1回の走査は25万項目、Quote のテキストファイルは8 MiB が上限です。
- Registry は Windows レジストリを読み取り専用で開きます。`RegHKey` は HKCU（既定）、HKLM、HKCR、HKCC、HKU と各正式名に対応します。`RegKey` と `RegValue` で文字列・複数文字列・DWORD・QWORD・バイナリを取得でき、`RegValue` を省くと既定値を読みます。`OutputType=SubKeyList` / `ValueList`、`OutputDelimiter`、`NumberConversionFormat=Locale` にも対応します。HKEY_PERFORMANCE_DATA と HKEY_DYN_DATA は未対応です。
- CPU（`Processor=0` は全体、1 以降は論理プロセッサー別）、PhysicalMemory、SwapMemory、UpdateDivider、AverageSize、Percentual、水平・垂直 Bar
- FreeDiskSpace の容量・ラベル・種類、RecycleManager の件数とサイズ、Scale と AutoScale
- NetIn、NetOut、NetTotal、Interface、UseBits、Cumulative（起動後の累積）
- WebParser の URL・RegExp・StringIndex・StringIndex2・UpdateRate・ErrorString と親子参照。取得上限は 4 MiB、タイムアウトは 12 秒です。
- JSON の取得には `JSONPointer` が使えます。`JSONPointer=1` で取得結果を子に渡し、`URL=[親Measure名]` と `JSONPointer=/items/0/name` で配列の先頭要素の名前を選択できます。子のポインターは親が選択した値を起点とし、キー名の大文字・小文字を区別します。`RegExp` を併記した場合は正規表現が優先されます。
- String Measure のテキストと先頭の数値の読み取り、NumberConversionFormat=Locale。表示用の Substitute を適用する前の数値を Calc で参照できます。
- Uptime の稼働秒数と SecondsValue、Format の日・時・分・秒、ゼロ埋めと AddDaysToHours
- WebParser の RegExp、IfMatch、RegExpSubstitute に PCRE2 を使います。先読み・後読み、後方参照、名前付きキャプチャ、`\K` などに対応します。`\w` などに Unicode 文字属性を適用するにはパターン先頭に `(*UCP)` を付けます。1 回の照合にマッチ処理 100 万回、深さ 1,000、ヒープ 8 MiB の上限があります。
- Substitute の通常置換と RegExpSubstitute=1。正規表現の置換には `\0`（一致全体）と `\1` 以降（キャプチャ）を使用できます。
- Calc の四則演算、累乗 `**`、ビット演算、比較、条件演算、数学関数、Measure 名と Counter の参照
- Loop の StartValue・EndValue・Increment・LoopCount。終点を超える場合は終点で止まり、指定回数に達するまで繰り返します。`[!Loop:Reset Count]` または `[!CommandMeasure Count Reset]` で開始値に戻せます。
- Process は `ProcessName=example.exe` のように実行ファイル名を指定します。実行中は 1、停止中は -1 を返します。従来の `Measure=Plugin` と `Plugin=Process.dll` の組み合わせも使えます。
- Calc の `Random` は LowBound から HighBound までの整数を返します。既定では読み込み時に固定し、UpdateRandom=1 で更新ごとに抽選します。UniqueRandom=1 では上下限の差が 65,535 以下なら、一巡するまで同じ値を返しません。
- MinValue、MaxValue、InvertMeasure、NumOfDecimals、位置とサイズの数式、16進数の色指定
- CPU は Measure ごとの初回測定を基準にし、2回目以降に使用率を表示します。`AverageSize` で直近の更新値の移動平均を取り、初回はその値で計算期間を埋めます。SWAP は Windows のコミット上限と残量から計算します。

## 条件と更新

- `IfCondition`、`IfTrueAction`、`IfFalseAction` と、文字列を対象にする `IfMatch`、`IfMatchAction`、`IfNotMatchAction` を処理します。2 以降の番号付き条件も使用できます。
- 既定では真偽が切り替わるときに実行します。`IfConditionMode=1`、`IfMatchMode=1` は毎回実行します。`IfEqualValue`、`IfAboveValue`、`IfBelowValue` と対応する Action も使用できます。
- Measure の `OnChangeAction` は初回以降の値の変化で実行します。`OnUpdateAction` は Measure、Meter、スキンに指定できます。`OnRefreshAction` は読み込み直後の更新の最後に実行します。
- WebParser は取得後に `FinishAction` を実行します。接続に失敗すると前回の値を維持し、`OnConnectErrorAction` を実行します。解析失敗時には `ErrorString` と `OnRegExpErrorAction` を使い、後者が未指定の場合は `FinishAction` を実行します。
- `[!WebParser:Refetch Feed][!UpdateMeasure Feed]` は次の定期取得を待たずに再取得します。`!WebParser:ClearResults Feed` は Feed と直属の子の結果をクリアします。従来の `!CommandMeasure` の `Update`、`Reset` も使えます。
- 1 回の操作または更新で 1,024 命令を超えると循環を防ぐためその処理を中断します。

## 操作

マウスの押下・解放・ダブルクリック、進入・退出、ホイールを処理します。
`$MouseX$`・`$MouseY$` は操作を定義したメーター（またはスキン）の左上からの距離、`$MouseX:%$`・`$MouseY:%$` は割合を返します。MouseActionCursor と MouseActionCursorName（HAND、TEXT、CROSS、NO、サイズ変更系）も利用できます。独自のカーソルファイルは未対応です。
メーターまたは [Rainmeter] セクションなどから次の命令を利用できます。

- `!SetVariable`、`!SetOption`、`!MoveMeter`、`!ShowMeter`、`!HideMeter`、`!ToggleMeter`
- `!WriteKeyValue` で既存の設定ファイルの値を変更できます。起動時に `--allow-write` を付けた信頼できるスキンだけが対象です。プレビューと `--check` は書き込みません。
- 例として `[!WriteKeyValue Variables Accent 80E6CA "#@#Settings.inc"][!Refresh]` は色を保存してスキンを読み直します。ファイル名を省くと現在のスキンの INI に書き込みます。対象は `#SKINSPATH#` または `#SETTINGSPATH#` 内の 16 MiB 以下のローカルファイルです。元の文字コードに変換できない場合は書き込みを中止します。
- `!EnableMeasure`、`!DisableMeasure`、`!ToggleMeasure`、`!PauseMeasure`、`!UnpauseMeasure`、`!TogglePauseMeasure`
- `!UpdateMeasure`、`!UpdateMeter`、`!Update`、`!Redraw`、`!Refresh`、`!DeactivateConfig`
- `!ActivateConfig`、`!ToggleConfig`、`!Skin:Load`、`!Skin:Toggle`、`!Skin:Unload`、`!RefreshApp`

`DynamicVariables=1` のセクションは更新時に変数を読み直します。
連続する角括弧付きの命令を左から実行し、対象名 `*` や `!UpdateMeterGroup` などのグループ指定も扱います。
`Update=-1` では初回の更新後、定期タイマーを起動しません。

### ウィンドウの操作

- `!Show`、`!Hide`、`!Toggle` でスキンの表示を切り替えます。非表示でも更新やタイマーは続きます。`!ShowFade`、`!HideFade`、`!ToggleFade` は徐々に表示を変えます。`!FadeDuration` で所要時間をミリ秒で指定できます（既定は 250）。
- `!Move X Y` で描画領域の左上を移動します。`!KeepOnScreen`、`!Draggable`、`!ClickThrough` は 1 で有効、0 で無効、-1 で切り替えます。`--click-through` で起動した場合は常にクリックを背後に通します。
- `[!SetWindowPosition 50% 50% 50% 50%]` は画面の中央にスキンの中心を合わせます。第 3・第 4 引数を省くと直前のアンカーを維持し、`!SetAnchor` でアンカーだけ変更できます。右端・下端を基準にする `R` と `B`、画面指定の `@1` などと仮想デスクトップ全体の `@0`、括弧付きの数式も使えます。
- `!SetTransparency` は 0（透明）から 255（不透明）まで指定できます。`!ZPos` は -2 と -1 を最背面、0 を通常、1 を最前面、2 を継続的に最前面へ戻す設定として扱います。`--desktop` で起動した場合は最背面を優先します。壁紙層への埋め込みは未対応です。

たとえば `[!FadeDuration 400 "Studio\Clock"][!HideFade "Studio\Clock"]` は時計を 400 ミリ秒かけて隠します。`[!ShowGroup Clocks]` のようにグループ単位でも操作できます。

### 待機と繰り返し

`[!ShowMeter Notice][!Redraw][!Delay 2000][!HideMeter Notice][!Redraw]` は Notice を 2 秒間だけ表示します。`!Delay` は同じ操作に続く命令だけを待機させ、待ち時間は最短 16 ミリ秒です。待機中も別の操作や通常の更新は続きます。

`Measure=ActionTimer` と `Measure=Plugin` + `Plugin=ActionTimer.dll` では、名前付きの操作を `ActionList1=Start | Wait 250 | Repeat Step, 50, 10 | Finish` のように指定します。`[!CommandMeasure Timer "Execute 1"]` で Timer のリストを実行し、`[!CommandMeasure Timer "Stop 1"]` で中止します。同じリストの重複実行は無視され、`IgnoreWarnings=1` でその警告を抑制できます。再読み込み時には保留中の操作を取り消します。

### スキン間の操作

同じプロセスにある別のスキンを、フォルダー名で指定できます。たとえば `[!SetVariable Accent FFCB78 "Studio\Clock"][!Update "Studio\Clock"]` は時計だけの変数を変更して更新します。末尾の設定名に `*` を渡すと全スキンが対象になります。`!SetVariableGroup`、`!UpdateGroup`、`!RefreshGroup` などは [Rainmeter] の Group を対象にします。

`[!ActivateConfig "Studio\Clock" "Full.ini"]` は同じフォルダーの別の INI に切り替えます。ファイル名を省くと次の INI に進みます。起動先は元のスキンの `#SKINSPATH#` 以下に限定し、親ディレクトリへの移動、リンク、@Resources、@Vault は使用できません。起動先にも元の起動オプションが適用されます。一連のスキン間命令は循環を防ぐため 256 件を上限としています。

InputText、SysInfo、WebParser、FolderInfo、FileView、RecycleManager は `Measure=名前` と `Measure=Plugin` + `Plugin=名前.dll` の両方を処理します。 を含む Command ごとに入力欄が開き、同じ Command 内の複数の bang には同じ値が渡ります。入力のない Command はそのまま実行します。Esc で残りのバッチを中止し、OnDismissAction を実行します。

InputText の各 Command の末尾に `Y=40 DefaultValue="次の入力" Password=1` のように指定すると、その入力欄だけ設定を上書きできます。InputNumber、InputLimit、FocusDismiss、StringAlign、StringStyle にも対応します。Password は表示をマスクし、コピーと切り取りを抑止します。入力値はメジャーとスキンのアクションから読み取れるため、信頼できるスキンで使用してください。入力欄はスキン内の単一行です。独立ウィンドウの TopMost と Ctrl+Enter での改行には未対応です。

任意の DLL プラグインのロード、ごみ箱の削除操作などは未実装です。

### TextEdit メーター

`cargo run -- examples/Notes.ini` でメモを入力できます。Shift+Enter で改行し、Enter または Pin で下の読み取り専用欄に表示します。メモはスキンを閉じると消えます。

`Meter=TextEdit` の編集には `[Rainmeter]` の `AccurateText=1` または `SyntaxVersion=2` が必要です。単一行・複数行、プレースホルダー、選択、コピー・貼り付け、元に戻す・やり直し、文字数制限、入力フィルターと正規表現の部分一致に対応します。`Password=1` は表示をマスクし、コピーと切り取りを抑止します。スキンのアクションには実際の値を渡すので、信頼できるスキンで使用してください。

`!TextEdit:` に続けて Focus、Submit、Dismiss、Clear、Reset、SetText、Select、SelectAll、ScrollByLine、ResetScroll を指定できます。OnFocusAction、OnSubmitAction、OnDismissAction から `[$Input]` と `[$Input:Match0]` ～ `[$Input:Match10]` を参照できます。

## Lua スクリプト

`Measure=Script` と `ScriptFile=#@#Calendar.lua` のような指定で、組み込みの Lua 5.1 を使えます。`--check` は指定ファイルの存在と構文を検査します。スクリプト本体と `dofile` は実行しません。

- `Initialize()` は読み込み時に一度、`Update()` は Measure の更新時に呼び出されます。数値と文字列を別々に返すスクリプト、`!CommandMeasure` からの関数呼び出しにも対応します。
- `SKIN` から変数、Measure、Meter の取得、オプション変更、数式評価、変数展開、Bang の実行ができます。`SELF` と取得したオブジェクトからは名前・オプション、Measure の値、Meter の位置やサイズなどを取得できます。Lua からの命令も通常のスキンと同じ外部起動・通信の設定に従います。
- LuaJIT 固有の機能、`io`、`os`、`package`、`debug`、ファイル書き込みには対応していません。`ScriptFile` と `dofile` は `#ROOTCONFIGPATH#` 配下の 1 MiB 以下の `.lua` ファイルに限ります。各 Lua 環境のメモリ上限は 16 MiB です。長時間の処理は命令数と経過時間を定期的に確認して中断します。
- BOM なしのスクリプトを `SyntaxVersion=1` で使う場合は、旧式の `PROPERTIES` テーブルとスクリプトの `GetStringValue()` も処理します。

未対応のオプションは無視されることがあります。

## 検証

```powershell
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```
