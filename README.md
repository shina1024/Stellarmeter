# Stellarmeter

Rust と GPUI で Rainmeter スキンを表示する Windows 向けの試作です。
illustro の Clock、System、Disk（1 Disk・2 Disks）、Recycle Bin、Welcome、Network、Google の全8ファイルで表示を確認しています。

## 起動

Windows の Rust MSVC 環境でリポジトリのルートから実行します。

```powershell
cargo run
cargo run -- examples/Clock.ini
cargo run -- examples/Dial.ini
cargo run -- examples/Pulse.ini
cargo run -- examples/Day.ini
cargo run -- examples/Agenda.ini
cargo run -- examples/Horizon.ini
cargo run -- examples/Counter.ini
cargo run -- examples/Focus.ini
cargo run -- --desktop --click-through "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\System\System.ini"
cargo run -- "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\Clock\Clock.ini"
```

Dial.ini は Shape で文字盤を描き、Roundline の針と外周の帯で現在時刻を表示します。

Pulse.ini は CPU とメモリの使用率を表示します。CPU の履歴をヒストグラムにし、2 系列の折れ線を重ねています。履歴は起動後の実測値で右端から埋まります。

Day.ini は時刻から一日の経過率を計算します。割合の行かバーを左クリックすると残り時間の割合に切り替わります。右クリックでスキンを再読み込みします。

Agenda.ini は文字列の長さに合わせて表示範囲を変える例です。本文または下段の案内を左クリックすると完了表示に、右クリックすると元に戻ります。

Horizon.ini は Shape で夕景を描く時計です。時刻の左クリックで秒も表示し、右クリックで元に戻します。

Counter.ini は定期更新を使わず、+1、-1、Reset、またはバーをクリックして値を変えます。5 に達すると IfCondition で色と見出しを切り替えます。

Focus.ini の下段をクリックして文字を入力し、Enter で確定、Esc で取り消します。入力内容はメモリ内にのみ保持します。

引数を省略すると、ユーザーの Documents、Program Files 内の Rainmeter の順に
illustro の Clock.ini を探します。見つからない場合は examples/Clock.ini を開きます。
Rainmeter 本体の起動は不要です。illustro は同梱していません。
背景画像を使う場合は Clock と同じ階層の @Resources フォルダーも必要です。
通常起動でドラッグすると、スキンごとの座標を %LOCALAPPDATA%\Stellarmeter に保存します。
次回起動時には画面内にある座標を復元します。

- `--allow-launch` はスキンからの URL、ファイル、実行ファイルの起動を許可します。信頼できるスキンだけに指定してください。たとえば Google の検索をブラウザーで開くにはこのオプションが必要です。
- `--allow-web` は WebParser に HTTP・HTTPS での取得を許可します。指定しない場合、Network スキンの IP は N/A になり、通信速度は引き続き表示されます。ローカルの file URL は指定なしで読めます。
- `--desktop` は起動時に最背面に置き、クリックでのアクティブ化を抑えます。壁紙への埋め込みや Win+D 後の表示維持は未対応です。
- `--click-through` はウィンドウ全体のクリックを背後に通します。位置の調整はこのオプションを外して行います。

終了するには起動した端末で Ctrl+C を押します。通常表示では Alt+F4 も使えます。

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
- `#@#`、`#CURRENTPATH#`、`#CURRENTFILE#`、`#CURRENTCONFIG#`、`#ROOTCONFIGPATH#` などのパス変数
- Time の Format、FormatLocale、固定オフセットの TimeZone、数値と日時文字列の TimeStamp、TimeStampFormat。`FormatLocale` 未指定時は英語、`Local` は OS のロケールを参照します。夏時間コードや Windows 固有の書式すべてには対応していません。
- Update、複数の Measure を参照する %1・%2、時刻の `[MeasureName:TimeStamp]`
- Measure の文字列 `[Name]`、数値 `[Name:]`、桁数・倍率・割合（`[Name:/1024,2]`、`[Name:%,1]`）、MinValue、MaxValue、EncodeURL、EscapeRegExp
- Meter の X・Y・W・H・XW・YH 参照。たとえば `DynamicVariables=1` と `X=([Title:XW]+8)` を指定すると、Title の右端から 8 ピクセル空けて配置します。
- String の W・H は省略した軸ごとに文字列を実測します。StringAlign の上下左右・中央揃え、ClipString の折り返し、ClipString=2 の ClipStringW・ClipStringH による上限、相対座標 r / R に対応します。均等割り付けや末尾の省略記号には未対応です。
- 初回に表示範囲を決め、`DynamicWindowSize=1` で更新時にもウィンドウを伸縮します。`SkinWidth` と `SkinHeight` を指定した軸は固定します。
- Line の複数系列・Scale・線幅・接合部・水平目盛り、Histogram の 1 系列・2 系列と重なりの色。両方で AutoScale・GraphStart・GraphOrientation・Flip を指定できます。ヒストグラムの画像塗りには未対応です。
- Roundline の針と扇形・円環、ValueRemainder、StartAngle と RotationAngle、ControlAngle・ControlStart・ControlLength と各 Shift
- Shape の Rectangle、Ellipse、Line、Arc、Curve、Path・Path1。複数の図形、Extend、塗り・線色、2 色の LinearGradient、線幅・端・接合部・破線、Rotate、Scale、Skew、Offset と TransformOrder を扱います。Combine、RadialGradient、パスの区間ごとの線設定には未対応です。
- Image の単色塗り、ImageName、ImagePath、PreserveAspectRatio、ImageAlpha、Greyscale
- メーターの Padding、`BackgroundMode=2` の単色背景、SolidColor と SolidColor2 によるグラデーション、GradientAngle、`BackgroundMode=3` と BackgroundMargins による背景画像の分割伸縮
- CPU（`Processor=0` は全体、1 以降は論理プロセッサー別）、PhysicalMemory、SwapMemory、UpdateDivider、AverageSize、Percentual、水平・垂直 Bar
- FreeDiskSpace の容量・ラベル・種類、RecycleManager の件数とサイズ、Scale と AutoScale
- NetIn、NetOut、NetTotal、Interface、UseBits、Cumulative（起動後の累積）
- WebParser の URL・RegExp・StringIndex・StringIndex2・UpdateRate・ErrorString と親子参照。Rust の regex 構文を使い、先読み・後方参照など PCRE 固有の式は対象外です。取得上限は 4 MiB、タイムアウトは 12 秒です。
- String Measure のテキストと先頭の数値の読み取り、NumberConversionFormat=Locale。表示用の Substitute を適用する前の数値を Calc で参照できます。
- Uptime の稼働秒数と SecondsValue、Format の日・時・分・秒、ゼロ埋めと AddDaysToHours
- Substitute の通常置換と RegExpSubstitute=1。正規表現の置換には `\0`（一致全体）と `\1` 以降（キャプチャ）を使用できます。正規表現の対応範囲は WebParser と同じです。
- Calc の四則演算、累乗 `**`、ビット演算、比較、条件演算、数学関数、Measure 名と Counter の参照
- MinValue、MaxValue、InvertMeasure、NumOfDecimals、位置とサイズの数式、16進数の色指定
- CPU は Measure ごとの初回測定を基準にし、2回目以降に使用率を表示します。`AverageSize` で直近の更新値の移動平均を取り、初回はその値で計算期間を埋めます。SWAP は Windows のコミット上限と残量から計算します。

## 条件と更新

- `IfCondition`、`IfTrueAction`、`IfFalseAction` と、文字列を対象にする `IfMatch`、`IfMatchAction`、`IfNotMatchAction` を処理します。2 以降の番号付き条件も使用できます。
- 既定では真偽が切り替わるときに実行します。`IfConditionMode=1`、`IfMatchMode=1` は毎回実行します。`IfEqualValue`、`IfAboveValue`、`IfBelowValue` と対応する Action も使用できます。
- Measure の `OnChangeAction` は初回以降の値の変化で実行します。`OnUpdateAction` は Measure、Meter、スキンに指定できます。`OnRefreshAction` は読み込み直後の更新の最後に実行します。
- WebParser の成功時には `FinishAction` を処理します。1 回の操作または更新で 1,024 命令を超えると循環を防ぐためその処理を中断します。

## 操作

マウスの押下・解放・ダブルクリック、進入・退出、ホイールを処理します。
`$MouseX# Stellarmeter

Rust と GPUI で Rainmeter スキンを表示する Windows 向けの試作です。
illustro の Clock、System、Disk（1 Disk・2 Disks）、Recycle Bin、Welcome、Network、Google の全8ファイルで表示を確認しています。

## 起動

Windows の Rust MSVC 環境でリポジトリのルートから実行します。

```powershell
cargo run
cargo run -- examples/Clock.ini
cargo run -- examples/Dial.ini
cargo run -- examples/Pulse.ini
cargo run -- examples/Day.ini
cargo run -- examples/Agenda.ini
cargo run -- examples/Horizon.ini
cargo run -- examples/Counter.ini
cargo run -- examples/Focus.ini
cargo run -- --desktop --click-through "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\System\System.ini"
cargo run -- "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\Clock\Clock.ini"
```

Dial.ini は Shape で文字盤を描き、Roundline の針と外周の帯で現在時刻を表示します。

Pulse.ini は CPU とメモリの使用率を表示します。CPU の履歴をヒストグラムにし、2 系列の折れ線を重ねています。履歴は起動後の実測値で右端から埋まります。

Day.ini は時刻から一日の経過率を計算します。割合の行かバーを左クリックすると残り時間の割合に切り替わります。右クリックでスキンを再読み込みします。

Agenda.ini は文字列の長さに合わせて表示範囲を変える例です。本文または下段の案内を左クリックすると完了表示に、右クリックすると元に戻ります。

Horizon.ini は Shape で夕景を描く時計です。時刻の左クリックで秒も表示し、右クリックで元に戻します。

Counter.ini は定期更新を使わず、+1、-1、Reset、またはバーをクリックして値を変えます。5 に達すると IfCondition で色と見出しを切り替えます。

Focus.ini の下段をクリックして文字を入力し、Enter で確定、Esc で取り消します。入力内容はメモリ内にのみ保持します。

引数を省略すると、ユーザーの Documents、Program Files 内の Rainmeter の順に
illustro の Clock.ini を探します。見つからない場合は examples/Clock.ini を開きます。
Rainmeter 本体の起動は不要です。illustro は同梱していません。
背景画像を使う場合は Clock と同じ階層の @Resources フォルダーも必要です。
通常起動でドラッグすると、スキンごとの座標を %LOCALAPPDATA%\Stellarmeter に保存します。
次回起動時には画面内にある座標を復元します。

- `--allow-launch` はスキンからの URL、ファイル、実行ファイルの起動を許可します。信頼できるスキンだけに指定してください。たとえば Google の検索をブラウザーで開くにはこのオプションが必要です。
- `--allow-web` は WebParser に HTTP・HTTPS での取得を許可します。指定しない場合、Network スキンの IP は N/A になり、通信速度は引き続き表示されます。ローカルの file URL は指定なしで読めます。
- `--desktop` は起動時に最背面に置き、クリックでのアクティブ化を抑えます。壁紙への埋め込みや Win+D 後の表示維持は未対応です。
- `--click-through` はウィンドウ全体のクリックを背後に通します。位置の調整はこのオプションを外して行います。

終了するには起動した端末で Ctrl+C を押します。通常表示では Alt+F4 も使えます。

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
- `#@#`、`#CURRENTPATH#`、`#CURRENTFILE#`、`#CURRENTCONFIG#`、`#ROOTCONFIGPATH#` などのパス変数
- Time の Format、FormatLocale、固定オフセットの TimeZone、数値と日時文字列の TimeStamp、TimeStampFormat。`FormatLocale` 未指定時は英語、`Local` は OS のロケールを参照します。夏時間コードや Windows 固有の書式すべてには対応していません。
- Update、複数の Measure を参照する %1・%2、時刻の `[MeasureName:TimeStamp]`
- Measure の文字列 `[Name]`、数値 `[Name:]`、桁数・倍率・割合（`[Name:/1024,2]`、`[Name:%,1]`）、MinValue、MaxValue、EncodeURL、EscapeRegExp
- Meter の X・Y・W・H・XW・YH 参照。たとえば `DynamicVariables=1` と `X=([Title:XW]+8)` を指定すると、Title の右端から 8 ピクセル空けて配置します。
- String の W・H は省略した軸ごとに文字列を実測します。StringAlign の上下左右・中央揃え、ClipString の折り返し、ClipString=2 の ClipStringW・ClipStringH による上限、相対座標 r / R に対応します。均等割り付けや末尾の省略記号には未対応です。
- 初回に表示範囲を決め、`DynamicWindowSize=1` で更新時にもウィンドウを伸縮します。`SkinWidth` と `SkinHeight` を指定した軸は固定します。
- Line の複数系列・Scale・線幅・接合部・水平目盛り、Histogram の 1 系列・2 系列と重なりの色。両方で AutoScale・GraphStart・GraphOrientation・Flip を指定できます。ヒストグラムの画像塗りには未対応です。
- Roundline の針と扇形・円環、ValueRemainder、StartAngle と RotationAngle、ControlAngle・ControlStart・ControlLength と各 Shift
- Shape の Rectangle、Ellipse、Line、Arc、Curve、Path・Path1。複数の図形、Extend、塗り・線色、2 色の LinearGradient、線幅・端・接合部・破線、Rotate、Scale、Skew、Offset と TransformOrder を扱います。Combine、RadialGradient、パスの区間ごとの線設定には未対応です。
- Image の単色塗り、ImageName、ImagePath、PreserveAspectRatio、ImageAlpha、Greyscale
- メーターの Padding、`BackgroundMode=2` の単色背景、SolidColor と SolidColor2 によるグラデーション、GradientAngle、`BackgroundMode=3` と BackgroundMargins による背景画像の分割伸縮
- CPU（`Processor=0` は全体、1 以降は論理プロセッサー別）、PhysicalMemory、SwapMemory、UpdateDivider、AverageSize、Percentual、水平・垂直 Bar
- FreeDiskSpace の容量・ラベル・種類、RecycleManager の件数とサイズ、Scale と AutoScale
- NetIn、NetOut、NetTotal、Interface、UseBits、Cumulative（起動後の累積）
- WebParser の URL・RegExp・StringIndex・StringIndex2・UpdateRate・ErrorString と親子参照。Rust の regex 構文を使い、先読み・後方参照など PCRE 固有の式は対象外です。取得上限は 4 MiB、タイムアウトは 12 秒です。
- String Measure のテキストと先頭の数値の読み取り、NumberConversionFormat=Locale。表示用の Substitute を適用する前の数値を Calc で参照できます。
- Uptime の稼働秒数と SecondsValue、Format の日・時・分・秒、ゼロ埋めと AddDaysToHours
- Substitute の通常置換と RegExpSubstitute=1。正規表現の置換には `\0`（一致全体）と `\1` 以降（キャプチャ）を使用できます。正規表現の対応範囲は WebParser と同じです。
- Calc の四則演算、累乗 `**`、ビット演算、比較、条件演算、数学関数、Measure 名と Counter の参照
- MinValue、MaxValue、InvertMeasure、NumOfDecimals、位置とサイズの数式、16進数の色指定
- CPU は Measure ごとの初回測定を基準にし、2回目以降に使用率を表示します。`AverageSize` で直近の更新値の移動平均を取り、初回はその値で計算期間を埋めます。SWAP は Windows のコミット上限と残量から計算します。

## 条件と更新

- `IfCondition`、`IfTrueAction`、`IfFalseAction` と、文字列を対象にする `IfMatch`、`IfMatchAction`、`IfNotMatchAction` を処理します。2 以降の番号付き条件も使用できます。
- 既定では真偽が切り替わるときに実行します。`IfConditionMode=1`、`IfMatchMode=1` は毎回実行します。`IfEqualValue`、`IfAboveValue`、`IfBelowValue` と対応する Action も使用できます。
- Measure の `OnChangeAction` は初回以降の値の変化で実行します。`OnUpdateAction` は Measure、Meter、スキンに指定できます。`OnRefreshAction` は読み込み直後の更新の最後に実行します。
- WebParser の成功時には `FinishAction` を処理します。1 回の操作または更新で 1,024 命令を超えると循環を防ぐためその処理を中断します。

## 操作

・`$MouseY# Stellarmeter

Rust と GPUI で Rainmeter スキンを表示する Windows 向けの試作です。
illustro の Clock、System、Disk（1 Disk・2 Disks）、Recycle Bin、Welcome、Network、Google の全8ファイルで表示を確認しています。

## 起動

Windows の Rust MSVC 環境でリポジトリのルートから実行します。

```powershell
cargo run
cargo run -- examples/Clock.ini
cargo run -- examples/Dial.ini
cargo run -- examples/Pulse.ini
cargo run -- examples/Day.ini
cargo run -- examples/Agenda.ini
cargo run -- examples/Horizon.ini
cargo run -- examples/Counter.ini
cargo run -- examples/Focus.ini
cargo run -- --desktop --click-through "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\System\System.ini"
cargo run -- "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\Clock\Clock.ini"
```

Dial.ini は Shape で文字盤を描き、Roundline の針と外周の帯で現在時刻を表示します。

Pulse.ini は CPU とメモリの使用率を表示します。CPU の履歴をヒストグラムにし、2 系列の折れ線を重ねています。履歴は起動後の実測値で右端から埋まります。

Day.ini は時刻から一日の経過率を計算します。割合の行かバーを左クリックすると残り時間の割合に切り替わります。右クリックでスキンを再読み込みします。

Agenda.ini は文字列の長さに合わせて表示範囲を変える例です。本文または下段の案内を左クリックすると完了表示に、右クリックすると元に戻ります。

Horizon.ini は Shape で夕景を描く時計です。時刻の左クリックで秒も表示し、右クリックで元に戻します。

Counter.ini は定期更新を使わず、+1、-1、Reset、またはバーをクリックして値を変えます。5 に達すると IfCondition で色と見出しを切り替えます。

Focus.ini の下段をクリックして文字を入力し、Enter で確定、Esc で取り消します。入力内容はメモリ内にのみ保持します。

引数を省略すると、ユーザーの Documents、Program Files 内の Rainmeter の順に
illustro の Clock.ini を探します。見つからない場合は examples/Clock.ini を開きます。
Rainmeter 本体の起動は不要です。illustro は同梱していません。
背景画像を使う場合は Clock と同じ階層の @Resources フォルダーも必要です。
通常起動でドラッグすると、スキンごとの座標を %LOCALAPPDATA%\Stellarmeter に保存します。
次回起動時には画面内にある座標を復元します。

- `--allow-launch` はスキンからの URL、ファイル、実行ファイルの起動を許可します。信頼できるスキンだけに指定してください。たとえば Google の検索をブラウザーで開くにはこのオプションが必要です。
- `--allow-web` は WebParser に HTTP・HTTPS での取得を許可します。指定しない場合、Network スキンの IP は N/A になり、通信速度は引き続き表示されます。ローカルの file URL は指定なしで読めます。
- `--desktop` は起動時に最背面に置き、クリックでのアクティブ化を抑えます。壁紙への埋め込みや Win+D 後の表示維持は未対応です。
- `--click-through` はウィンドウ全体のクリックを背後に通します。位置の調整はこのオプションを外して行います。

終了するには起動した端末で Ctrl+C を押します。通常表示では Alt+F4 も使えます。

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
- `#@#`、`#CURRENTPATH#`、`#CURRENTFILE#`、`#CURRENTCONFIG#`、`#ROOTCONFIGPATH#` などのパス変数
- Time の Format、FormatLocale、固定オフセットの TimeZone、数値と日時文字列の TimeStamp、TimeStampFormat。`FormatLocale` 未指定時は英語、`Local` は OS のロケールを参照します。夏時間コードや Windows 固有の書式すべてには対応していません。
- Update、複数の Measure を参照する %1・%2、時刻の `[MeasureName:TimeStamp]`
- Measure の文字列 `[Name]`、数値 `[Name:]`、桁数・倍率・割合（`[Name:/1024,2]`、`[Name:%,1]`）、MinValue、MaxValue、EncodeURL、EscapeRegExp
- Meter の X・Y・W・H・XW・YH 参照。たとえば `DynamicVariables=1` と `X=([Title:XW]+8)` を指定すると、Title の右端から 8 ピクセル空けて配置します。
- String の W・H は省略した軸ごとに文字列を実測します。StringAlign の上下左右・中央揃え、ClipString の折り返し、ClipString=2 の ClipStringW・ClipStringH による上限、相対座標 r / R に対応します。均等割り付けや末尾の省略記号には未対応です。
- 初回に表示範囲を決め、`DynamicWindowSize=1` で更新時にもウィンドウを伸縮します。`SkinWidth` と `SkinHeight` を指定した軸は固定します。
- Line の複数系列・Scale・線幅・接合部・水平目盛り、Histogram の 1 系列・2 系列と重なりの色。両方で AutoScale・GraphStart・GraphOrientation・Flip を指定できます。ヒストグラムの画像塗りには未対応です。
- Roundline の針と扇形・円環、ValueRemainder、StartAngle と RotationAngle、ControlAngle・ControlStart・ControlLength と各 Shift
- Shape の Rectangle、Ellipse、Line、Arc、Curve、Path・Path1。複数の図形、Extend、塗り・線色、2 色の LinearGradient、線幅・端・接合部・破線、Rotate、Scale、Skew、Offset と TransformOrder を扱います。Combine、RadialGradient、パスの区間ごとの線設定には未対応です。
- Image の単色塗り、ImageName、ImagePath、PreserveAspectRatio、ImageAlpha、Greyscale
- メーターの Padding、`BackgroundMode=2` の単色背景、SolidColor と SolidColor2 によるグラデーション、GradientAngle、`BackgroundMode=3` と BackgroundMargins による背景画像の分割伸縮
- CPU（`Processor=0` は全体、1 以降は論理プロセッサー別）、PhysicalMemory、SwapMemory、UpdateDivider、AverageSize、Percentual、水平・垂直 Bar
- FreeDiskSpace の容量・ラベル・種類、RecycleManager の件数とサイズ、Scale と AutoScale
- NetIn、NetOut、NetTotal、Interface、UseBits、Cumulative（起動後の累積）
- WebParser の URL・RegExp・StringIndex・StringIndex2・UpdateRate・ErrorString と親子参照。Rust の regex 構文を使い、先読み・後方参照など PCRE 固有の式は対象外です。取得上限は 4 MiB、タイムアウトは 12 秒です。
- String Measure のテキストと先頭の数値の読み取り、NumberConversionFormat=Locale。表示用の Substitute を適用する前の数値を Calc で参照できます。
- Uptime の稼働秒数と SecondsValue、Format の日・時・分・秒、ゼロ埋めと AddDaysToHours
- Substitute の通常置換と RegExpSubstitute=1。正規表現の置換には `\0`（一致全体）と `\1` 以降（キャプチャ）を使用できます。正規表現の対応範囲は WebParser と同じです。
- Calc の四則演算、累乗 `**`、ビット演算、比較、条件演算、数学関数、Measure 名と Counter の参照
- MinValue、MaxValue、InvertMeasure、NumOfDecimals、位置とサイズの数式、16進数の色指定
- CPU は Measure ごとの初回測定を基準にし、2回目以降に使用率を表示します。`AverageSize` で直近の更新値の移動平均を取り、初回はその値で計算期間を埋めます。SWAP は Windows のコミット上限と残量から計算します。

## 条件と更新

- `IfCondition`、`IfTrueAction`、`IfFalseAction` と、文字列を対象にする `IfMatch`、`IfMatchAction`、`IfNotMatchAction` を処理します。2 以降の番号付き条件も使用できます。
- 既定では真偽が切り替わるときに実行します。`IfConditionMode=1`、`IfMatchMode=1` は毎回実行します。`IfEqualValue`、`IfAboveValue`、`IfBelowValue` と対応する Action も使用できます。
- Measure の `OnChangeAction` は初回以降の値の変化で実行します。`OnUpdateAction` は Measure、Meter、スキンに指定できます。`OnRefreshAction` は読み込み直後の更新の最後に実行します。
- WebParser の成功時には `FinishAction` を処理します。1 回の操作または更新で 1,024 命令を超えると循環を防ぐためその処理を中断します。

## 操作

 は操作を定義したメーター（またはスキン）の左上からの距離、`$MouseX:%# Stellarmeter

Rust と GPUI で Rainmeter スキンを表示する Windows 向けの試作です。
illustro の Clock、System、Disk（1 Disk・2 Disks）、Recycle Bin、Welcome、Network、Google の全8ファイルで表示を確認しています。

## 起動

Windows の Rust MSVC 環境でリポジトリのルートから実行します。

```powershell
cargo run
cargo run -- examples/Clock.ini
cargo run -- examples/Dial.ini
cargo run -- examples/Pulse.ini
cargo run -- examples/Day.ini
cargo run -- examples/Agenda.ini
cargo run -- examples/Horizon.ini
cargo run -- examples/Counter.ini
cargo run -- examples/Focus.ini
cargo run -- --desktop --click-through "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\System\System.ini"
cargo run -- "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\Clock\Clock.ini"
```

Dial.ini は Shape で文字盤を描き、Roundline の針と外周の帯で現在時刻を表示します。

Pulse.ini は CPU とメモリの使用率を表示します。CPU の履歴をヒストグラムにし、2 系列の折れ線を重ねています。履歴は起動後の実測値で右端から埋まります。

Day.ini は時刻から一日の経過率を計算します。割合の行かバーを左クリックすると残り時間の割合に切り替わります。右クリックでスキンを再読み込みします。

Agenda.ini は文字列の長さに合わせて表示範囲を変える例です。本文または下段の案内を左クリックすると完了表示に、右クリックすると元に戻ります。

Horizon.ini は Shape で夕景を描く時計です。時刻の左クリックで秒も表示し、右クリックで元に戻します。

Counter.ini は定期更新を使わず、+1、-1、Reset、またはバーをクリックして値を変えます。5 に達すると IfCondition で色と見出しを切り替えます。

Focus.ini の下段をクリックして文字を入力し、Enter で確定、Esc で取り消します。入力内容はメモリ内にのみ保持します。

引数を省略すると、ユーザーの Documents、Program Files 内の Rainmeter の順に
illustro の Clock.ini を探します。見つからない場合は examples/Clock.ini を開きます。
Rainmeter 本体の起動は不要です。illustro は同梱していません。
背景画像を使う場合は Clock と同じ階層の @Resources フォルダーも必要です。
通常起動でドラッグすると、スキンごとの座標を %LOCALAPPDATA%\Stellarmeter に保存します。
次回起動時には画面内にある座標を復元します。

- `--allow-launch` はスキンからの URL、ファイル、実行ファイルの起動を許可します。信頼できるスキンだけに指定してください。たとえば Google の検索をブラウザーで開くにはこのオプションが必要です。
- `--allow-web` は WebParser に HTTP・HTTPS での取得を許可します。指定しない場合、Network スキンの IP は N/A になり、通信速度は引き続き表示されます。ローカルの file URL は指定なしで読めます。
- `--desktop` は起動時に最背面に置き、クリックでのアクティブ化を抑えます。壁紙への埋め込みや Win+D 後の表示維持は未対応です。
- `--click-through` はウィンドウ全体のクリックを背後に通します。位置の調整はこのオプションを外して行います。

終了するには起動した端末で Ctrl+C を押します。通常表示では Alt+F4 も使えます。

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
- `#@#`、`#CURRENTPATH#`、`#CURRENTFILE#`、`#CURRENTCONFIG#`、`#ROOTCONFIGPATH#` などのパス変数
- Time の Format、FormatLocale、固定オフセットの TimeZone、数値と日時文字列の TimeStamp、TimeStampFormat。`FormatLocale` 未指定時は英語、`Local` は OS のロケールを参照します。夏時間コードや Windows 固有の書式すべてには対応していません。
- Update、複数の Measure を参照する %1・%2、時刻の `[MeasureName:TimeStamp]`
- Measure の文字列 `[Name]`、数値 `[Name:]`、桁数・倍率・割合（`[Name:/1024,2]`、`[Name:%,1]`）、MinValue、MaxValue、EncodeURL、EscapeRegExp
- Meter の X・Y・W・H・XW・YH 参照。たとえば `DynamicVariables=1` と `X=([Title:XW]+8)` を指定すると、Title の右端から 8 ピクセル空けて配置します。
- String の W・H は省略した軸ごとに文字列を実測します。StringAlign の上下左右・中央揃え、ClipString の折り返し、ClipString=2 の ClipStringW・ClipStringH による上限、相対座標 r / R に対応します。均等割り付けや末尾の省略記号には未対応です。
- 初回に表示範囲を決め、`DynamicWindowSize=1` で更新時にもウィンドウを伸縮します。`SkinWidth` と `SkinHeight` を指定した軸は固定します。
- Line の複数系列・Scale・線幅・接合部・水平目盛り、Histogram の 1 系列・2 系列と重なりの色。両方で AutoScale・GraphStart・GraphOrientation・Flip を指定できます。ヒストグラムの画像塗りには未対応です。
- Roundline の針と扇形・円環、ValueRemainder、StartAngle と RotationAngle、ControlAngle・ControlStart・ControlLength と各 Shift
- Shape の Rectangle、Ellipse、Line、Arc、Curve、Path・Path1。複数の図形、Extend、塗り・線色、2 色の LinearGradient、線幅・端・接合部・破線、Rotate、Scale、Skew、Offset と TransformOrder を扱います。Combine、RadialGradient、パスの区間ごとの線設定には未対応です。
- Image の単色塗り、ImageName、ImagePath、PreserveAspectRatio、ImageAlpha、Greyscale
- メーターの Padding、`BackgroundMode=2` の単色背景、SolidColor と SolidColor2 によるグラデーション、GradientAngle、`BackgroundMode=3` と BackgroundMargins による背景画像の分割伸縮
- CPU（`Processor=0` は全体、1 以降は論理プロセッサー別）、PhysicalMemory、SwapMemory、UpdateDivider、AverageSize、Percentual、水平・垂直 Bar
- FreeDiskSpace の容量・ラベル・種類、RecycleManager の件数とサイズ、Scale と AutoScale
- NetIn、NetOut、NetTotal、Interface、UseBits、Cumulative（起動後の累積）
- WebParser の URL・RegExp・StringIndex・StringIndex2・UpdateRate・ErrorString と親子参照。Rust の regex 構文を使い、先読み・後方参照など PCRE 固有の式は対象外です。取得上限は 4 MiB、タイムアウトは 12 秒です。
- String Measure のテキストと先頭の数値の読み取り、NumberConversionFormat=Locale。表示用の Substitute を適用する前の数値を Calc で参照できます。
- Uptime の稼働秒数と SecondsValue、Format の日・時・分・秒、ゼロ埋めと AddDaysToHours
- Substitute の通常置換と RegExpSubstitute=1。正規表現の置換には `\0`（一致全体）と `\1` 以降（キャプチャ）を使用できます。正規表現の対応範囲は WebParser と同じです。
- Calc の四則演算、累乗 `**`、ビット演算、比較、条件演算、数学関数、Measure 名と Counter の参照
- MinValue、MaxValue、InvertMeasure、NumOfDecimals、位置とサイズの数式、16進数の色指定
- CPU は Measure ごとの初回測定を基準にし、2回目以降に使用率を表示します。`AverageSize` で直近の更新値の移動平均を取り、初回はその値で計算期間を埋めます。SWAP は Windows のコミット上限と残量から計算します。

## 条件と更新

- `IfCondition`、`IfTrueAction`、`IfFalseAction` と、文字列を対象にする `IfMatch`、`IfMatchAction`、`IfNotMatchAction` を処理します。2 以降の番号付き条件も使用できます。
- 既定では真偽が切り替わるときに実行します。`IfConditionMode=1`、`IfMatchMode=1` は毎回実行します。`IfEqualValue`、`IfAboveValue`、`IfBelowValue` と対応する Action も使用できます。
- Measure の `OnChangeAction` は初回以降の値の変化で実行します。`OnUpdateAction` は Measure、Meter、スキンに指定できます。`OnRefreshAction` は読み込み直後の更新の最後に実行します。
- WebParser の成功時には `FinishAction` を処理します。1 回の操作または更新で 1,024 命令を超えると循環を防ぐためその処理を中断します。

## 操作

・`$MouseY:%# Stellarmeter

Rust と GPUI で Rainmeter スキンを表示する Windows 向けの試作です。
illustro の Clock、System、Disk（1 Disk・2 Disks）、Recycle Bin、Welcome、Network、Google の全8ファイルで表示を確認しています。

## 起動

Windows の Rust MSVC 環境でリポジトリのルートから実行します。

```powershell
cargo run
cargo run -- examples/Clock.ini
cargo run -- examples/Dial.ini
cargo run -- examples/Pulse.ini
cargo run -- examples/Day.ini
cargo run -- examples/Agenda.ini
cargo run -- examples/Horizon.ini
cargo run -- examples/Counter.ini
cargo run -- examples/Focus.ini
cargo run -- --desktop --click-through "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\System\System.ini"
cargo run -- "$env:USERPROFILE\Documents\Rainmeter\Skins\illustro\Clock\Clock.ini"
```

Dial.ini は Shape で文字盤を描き、Roundline の針と外周の帯で現在時刻を表示します。

Pulse.ini は CPU とメモリの使用率を表示します。CPU の履歴をヒストグラムにし、2 系列の折れ線を重ねています。履歴は起動後の実測値で右端から埋まります。

Day.ini は時刻から一日の経過率を計算します。割合の行かバーを左クリックすると残り時間の割合に切り替わります。右クリックでスキンを再読み込みします。

Agenda.ini は文字列の長さに合わせて表示範囲を変える例です。本文または下段の案内を左クリックすると完了表示に、右クリックすると元に戻ります。

Horizon.ini は Shape で夕景を描く時計です。時刻の左クリックで秒も表示し、右クリックで元に戻します。

Counter.ini は定期更新を使わず、+1、-1、Reset、またはバーをクリックして値を変えます。5 に達すると IfCondition で色と見出しを切り替えます。

Focus.ini の下段をクリックして文字を入力し、Enter で確定、Esc で取り消します。入力内容はメモリ内にのみ保持します。

引数を省略すると、ユーザーの Documents、Program Files 内の Rainmeter の順に
illustro の Clock.ini を探します。見つからない場合は examples/Clock.ini を開きます。
Rainmeter 本体の起動は不要です。illustro は同梱していません。
背景画像を使う場合は Clock と同じ階層の @Resources フォルダーも必要です。
通常起動でドラッグすると、スキンごとの座標を %LOCALAPPDATA%\Stellarmeter に保存します。
次回起動時には画面内にある座標を復元します。

- `--allow-launch` はスキンからの URL、ファイル、実行ファイルの起動を許可します。信頼できるスキンだけに指定してください。たとえば Google の検索をブラウザーで開くにはこのオプションが必要です。
- `--allow-web` は WebParser に HTTP・HTTPS での取得を許可します。指定しない場合、Network スキンの IP は N/A になり、通信速度は引き続き表示されます。ローカルの file URL は指定なしで読めます。
- `--desktop` は起動時に最背面に置き、クリックでのアクティブ化を抑えます。壁紙への埋め込みや Win+D 後の表示維持は未対応です。
- `--click-through` はウィンドウ全体のクリックを背後に通します。位置の調整はこのオプションを外して行います。

終了するには起動した端末で Ctrl+C を押します。通常表示では Alt+F4 も使えます。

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
- `#@#`、`#CURRENTPATH#`、`#CURRENTFILE#`、`#CURRENTCONFIG#`、`#ROOTCONFIGPATH#` などのパス変数
- Time の Format、FormatLocale、固定オフセットの TimeZone、数値と日時文字列の TimeStamp、TimeStampFormat。`FormatLocale` 未指定時は英語、`Local` は OS のロケールを参照します。夏時間コードや Windows 固有の書式すべてには対応していません。
- Update、複数の Measure を参照する %1・%2、時刻の `[MeasureName:TimeStamp]`
- Measure の文字列 `[Name]`、数値 `[Name:]`、桁数・倍率・割合（`[Name:/1024,2]`、`[Name:%,1]`）、MinValue、MaxValue、EncodeURL、EscapeRegExp
- Meter の X・Y・W・H・XW・YH 参照。たとえば `DynamicVariables=1` と `X=([Title:XW]+8)` を指定すると、Title の右端から 8 ピクセル空けて配置します。
- String の W・H は省略した軸ごとに文字列を実測します。StringAlign の上下左右・中央揃え、ClipString の折り返し、ClipString=2 の ClipStringW・ClipStringH による上限、相対座標 r / R に対応します。均等割り付けや末尾の省略記号には未対応です。
- 初回に表示範囲を決め、`DynamicWindowSize=1` で更新時にもウィンドウを伸縮します。`SkinWidth` と `SkinHeight` を指定した軸は固定します。
- Line の複数系列・Scale・線幅・接合部・水平目盛り、Histogram の 1 系列・2 系列と重なりの色。両方で AutoScale・GraphStart・GraphOrientation・Flip を指定できます。ヒストグラムの画像塗りには未対応です。
- Roundline の針と扇形・円環、ValueRemainder、StartAngle と RotationAngle、ControlAngle・ControlStart・ControlLength と各 Shift
- Shape の Rectangle、Ellipse、Line、Arc、Curve、Path・Path1。複数の図形、Extend、塗り・線色、2 色の LinearGradient、線幅・端・接合部・破線、Rotate、Scale、Skew、Offset と TransformOrder を扱います。Combine、RadialGradient、パスの区間ごとの線設定には未対応です。
- Image の単色塗り、ImageName、ImagePath、PreserveAspectRatio、ImageAlpha、Greyscale
- メーターの Padding、`BackgroundMode=2` の単色背景、SolidColor と SolidColor2 によるグラデーション、GradientAngle、`BackgroundMode=3` と BackgroundMargins による背景画像の分割伸縮
- CPU（`Processor=0` は全体、1 以降は論理プロセッサー別）、PhysicalMemory、SwapMemory、UpdateDivider、AverageSize、Percentual、水平・垂直 Bar
- FreeDiskSpace の容量・ラベル・種類、RecycleManager の件数とサイズ、Scale と AutoScale
- NetIn、NetOut、NetTotal、Interface、UseBits、Cumulative（起動後の累積）
- WebParser の URL・RegExp・StringIndex・StringIndex2・UpdateRate・ErrorString と親子参照。Rust の regex 構文を使い、先読み・後方参照など PCRE 固有の式は対象外です。取得上限は 4 MiB、タイムアウトは 12 秒です。
- String Measure のテキストと先頭の数値の読み取り、NumberConversionFormat=Locale。表示用の Substitute を適用する前の数値を Calc で参照できます。
- Uptime の稼働秒数と SecondsValue、Format の日・時・分・秒、ゼロ埋めと AddDaysToHours
- Substitute の通常置換と RegExpSubstitute=1。正規表現の置換には `\0`（一致全体）と `\1` 以降（キャプチャ）を使用できます。正規表現の対応範囲は WebParser と同じです。
- Calc の四則演算、累乗 `**`、ビット演算、比較、条件演算、数学関数、Measure 名と Counter の参照
- MinValue、MaxValue、InvertMeasure、NumOfDecimals、位置とサイズの数式、16進数の色指定
- CPU は Measure ごとの初回測定を基準にし、2回目以降に使用率を表示します。`AverageSize` で直近の更新値の移動平均を取り、初回はその値で計算期間を埋めます。SWAP は Windows のコミット上限と残量から計算します。

## 条件と更新

- `IfCondition`、`IfTrueAction`、`IfFalseAction` と、文字列を対象にする `IfMatch`、`IfMatchAction`、`IfNotMatchAction` を処理します。2 以降の番号付き条件も使用できます。
- 既定では真偽が切り替わるときに実行します。`IfConditionMode=1`、`IfMatchMode=1` は毎回実行します。`IfEqualValue`、`IfAboveValue`、`IfBelowValue` と対応する Action も使用できます。
- Measure の `OnChangeAction` は初回以降の値の変化で実行します。`OnUpdateAction` は Measure、Meter、スキンに指定できます。`OnRefreshAction` は読み込み直後の更新の最後に実行します。
- WebParser の成功時には `FinishAction` を処理します。1 回の操作または更新で 1,024 命令を超えると循環を防ぐためその処理を中断します。

## 操作

 は割合を返します。MouseActionCursor と MouseActionCursorName（HAND、TEXT、CROSS、NO、サイズ変更系）も利用できます。独自のカーソルファイルは未対応です。
メーターまたは [Rainmeter] セクションに書かれた、現在のスキンに対する次の命令を利用できます。

- `!SetVariable`、`!SetOption`、`!MoveMeter`、`!ShowMeter`、`!HideMeter`、`!ToggleMeter`
- `!EnableMeasure`、`!DisableMeasure`、`!ToggleMeasure`、`!PauseMeasure`、`!UnpauseMeasure`、`!TogglePauseMeasure`
- `!UpdateMeasure`、`!UpdateMeter`、`!Update`、`!Redraw`、`!Refresh`、`!DeactivateConfig`

`DynamicVariables=1` のセクションは更新時に変数を読み直します。
連続する角括弧付きの命令を左から実行し、対象名 `*` や `!UpdateMeterGroup` などのグループ指定も扱います。
`Update=-1` では初回の更新後、定期タイマーを起動しません。

InputText は `Measure=InputText` と `Measure=Plugin` + `Plugin=InputText` の両方を処理します。`!CommandMeasure` の ExecuteBatch、単一行の入力、InputLimit、InputNumber、FocusDismiss、OnDismissAction に対応します。Password と複数の入力欄を順に表示するバッチには未対応です。

Lua、任意の DLL プラグインのロード、ごみ箱の削除操作などは未実装です。
未対応のオプションは無視されることがあります。

## 検証

```powershell
cargo fmt --check
cargo test
cargo clippy --all-targets -- -D warnings
```
