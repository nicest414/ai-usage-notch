# AI Usage Notch

Windows の画面端に AI ツールの残量を表示する Rust 常駐アプリです。Win32 のレイヤードウィンドウに tiny-skia と fontdue で描画します。WebView、Tauri、Flutter、外部画像や同梱フォントは使用しません。

## 起動と検証

Windows 10/11 と Rust の MSVC ツールチェーン、Visual Studio C++ Build Tools が必要です。

```powershell
cargo check
cargo test
cargo run -- --open=codex
```

配布用 exe の生成コマンドは `cargo build --release` です。生成先は `target/release/ai-usage-notch.exe` です。リリース版はコンソールを表示しません。Windows 11 実測値：**単一 exe 約 0.77 MB（DLL 同梱不要）、常駐メモリ 約 40〜48 MB**。

## 引数

| 引数 | 動作 |
| --- | --- |
| `--open=gemini\|codex\|claude` | 検出済みサービスのカードを開いてピン留め |
| `--side=left\|right` | 配置する画面端を指定 |
| `--monitor=<n>` | 左から数えた 0 始まりのモニター番号を指定 |
| `--screenshot=<path>` | 実データ取得を試み、透過 PNG を保存して終了 |

```powershell
cargo run -- --side=left --monitor=0 --open=gemini --screenshot=preview.png
```

モニターを指定しない場合は保存した番号、または一番右のモニターを使います。存在しない番号も一番右へフォールバックします。上下に並ぶモニターは同じ左座標の場合、上から順に並びます。

## 操作

リングを 220 ms ホバーするとカードを開きます。リングのクリックでピン留めを切り替えます。カードのヘッダーには、左から更新、左右切替、モニター切替、ピン留め、終了の操作があります。右クリックでもネイティブメニューを開けます。アプリ上にポインターがある状態で `Esc` を押すと終了します。

上側のリングはセッション枠、下側は週間枠です。残量は 100% から減ります。60% 以上は緑、31〜59% は黄、30% 以下はオレンジです。未取得の場合はトラックと `--` を表示します。

論理幅は 360 px です。ノッチ本体の高さは `48 + サービス数 × 80` px です。2 サービスではウィンドウ高 240 px、ノッチ高 208 px になります。1 サービスのウィンドウ高はカードが収まる 208 px に確保します。描画と操作座標はモニターごとの DPI に合わせます。

## データと保存先

| サービス | 自動検出 | 取得元 |
| --- | --- | --- |
| Gemini | `%LOCALAPPDATA%\agy\bin\agy.exe` または PATH の `agy.exe` / `agy` | `agy usage --json` の Gemini グループ |
| Codex | `%USERPROFILE%\.codex\sessions` または PATH の `codex.exe` / `codex.cmd` / `codex` | 更新日時順の最新 15 個の JSONL にある `token_count.rate_limits` |
| Claude | `%USERPROFILE%\.claude` または PATH の `claude.exe` / `claude.cmd` / `claude` | `No quota API` と表示 |

検出できるツールがない場合は Gemini と Codex を未取得状態で表示します。Claude の設定や会話履歴から正確な残量は算出できないため、残量を推測しません。

起動直後と 30 秒ごとにバックグラウンドで取得します。Gemini の子プロセスには `CREATE_NO_WINDOW` と 15 秒のタイムアウトを設定します。Codex のログは末尾から 16 KiB 単位で走査し、1 MiB を超える行、不正な行、クォータのないイベントをスキップします。各ファイル内の最後の有効なイベントを優先します。

`%LOCALAPPDATA%\ai_usage_notch\state_rs.json` に有効な残量と配置を保存します。再取得失敗では前回の有効値を保持します。保存先が書き込み不可でも表示は継続します。リセット期限を過ぎた残量は 100% と表示します。起動時にシステムの `segoeui.ttf` と `segoeuib.ttf` を読み込みます。

Windows への自動起動登録は行いません。必要な場合は生成した exe のショートカットを Windows のスタートアップフォルダーへ配置してください。
