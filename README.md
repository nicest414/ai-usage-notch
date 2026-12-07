# AI Usage Notch

Windows / macOS / Linux (X11) の画面端に AI ツールの残量を表示する Rust 常駐アプリです。Win32 / AppKit / x11rb のネイティブウィンドウに tiny-skia と fontdue で描画します。WebView、Tauri、Flutter、外部画像や同梱フォントは使用しません。

## 起動と検証

Rust stable が必要です。Windows 10/11 は MSVC と Visual Studio C++ Build Tools、macOS は Xcode Command Line Tools (`xcode-select --install`)、Linux は C リンカーとシステムフォントが必要です。

| OS | ウィンドウ / 実行条件 | バイナリ |
| --- | --- | --- |
| Windows | 既存の Win32 レイヤードウィンドウ | `target/release/ai-usage-notch.exe` |
| macOS | AppKit、Retina / 複数モニター対応 | `target/release/ai-usage-notch` |
| Linux (X11) | XShape 1.1、透過表示には ARGB Visual とコンポジターが必要 | `target/release/ai-usage-notch` |

Linux では例として Ubuntu の `sudo apt install build-essential fonts-dejavu-core` を実行してください。X11 接続には `DISPLAY` と認証情報が必要です。ネイティブ Wayland は対象外です（XWayland ではコンポジターによって配置・透過に制限があります）。X11 の追加 C 開発ライブラリは不要です。

```powershell
cargo check
cargo test
cargo run -- --open=codex
```

配布用バイナリの生成コマンドは `cargo build --release` です。Windows の生成先は `target/release/ai-usage-notch.exe` です。Windows リリース版はコンソールを表示しません。Windows 11 実測値：**単一 exe 約 0.77 MB（DLL 同梱不要）、常駐メモリ 約 40〜48 MB**。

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

リングを 220 ms ホバーするとカードを開きます。リングのクリックでピン留めを切り替えます。カードのヘッダーには、左から更新、左右切替、モニター切替、ピン留め、終了の操作があります。Windows / macOS では右クリックでネイティブメニュー、Linux では右クリックで左右を切り替えます。Windows はアプリ上にポインターがある状態、macOS / Linux はアプリをクリックしてフォーカスした状態で `Esc` を押すと終了します。

上側のリングはセッション枠、下側は週間枠です。残量は 100% から減ります。60% 以上は緑、31〜59% は黄、30% 以下はオレンジです。未取得の場合はトラックと `--` を表示します。

論理幅は 360 px です。ノッチ本体の高さは `48 + サービス数 × 80` px です。2 サービスではウィンドウ高 240 px、ノッチ高 208 px になります。1 サービスのウィンドウ高はカードが収まる 208 px に確保します。描画と操作座標はモニターごとの DPI に合わせます。

## データと保存先

| サービス | 自動検出 | 取得元 |
| --- | --- | --- |
| Gemini | `%LOCALAPPDATA%\agy\bin\agy.exe` または PATH の `agy.exe` / `agy` | `agy usage --json` の Gemini グループ |
| Codex | `%USERPROFILE%\.codex\sessions` または PATH の `codex.exe` / `codex.cmd` / `codex` | 更新日時順の最新 15 個の JSONL にある `token_count.rate_limits` |
| Claude | `%USERPROFILE%\.claude` または PATH の `claude.exe` / `claude.cmd` / `claude` | `No quota API` と表示 |

検出できるツールがない場合は Gemini と Codex を未取得状態で表示します。Claude の設定や会話履歴から正確な残量は算出できないため、残量を推測しません。

起動直後と 30 秒ごとにバックグラウンドで取得します。Gemini の子プロセスには 15 秒のタイムアウトを設定し、Windows では `CREATE_NO_WINDOW` も指定します。Codex のログは末尾から 16 KiB 単位で走査し、1 MiB を超える行、不正な行、クォータのないイベントをスキップします。各ファイル内の最後の有効なイベントを優先します。

`%LOCALAPPDATA%\ai_usage_notch\state_rs.json` に有効な残量と配置を保存します。再取得失敗では前回の有効値を保持します。保存先が書き込み不可でも表示は継続します。リセット期限を過ぎた残量は 100% と表示します。起動時に OS のシステムフォント（Windows: Segoe UI、macOS: SFNS / Helvetica / Arial、Linux: DejaVu Sans / Liberation Sans / Noto Sans）を探索します。見つからない場合は明示エラーで終了します。

Windows への自動起動登録は行いません。必要な場合は生成した exe のショートカットを Windows のスタートアップフォルダーへ配置してください。

## macOS / Linux の起動と保存先

共通の `cargo check` / `cargo test` / `cargo build --release` が利用できます。Unix の起動は次のとおりです。

```sh
./target/release/ai-usage-notch --side=right --monitor=0
```

GitHub Releases からダウンロードした Unix バイナリは `chmod +x ai-usage-notch-*` で実行権限を付けて起動してください。

| OS | キャッシュ |
| --- | --- |
| Windows | `%LOCALAPPDATA%\ai_usage_notch\state_rs.json` |
| macOS | `~/Library/Application Support/ai_usage_notch/state_rs.json` |
| Linux | `${XDG_STATE_HOME:-~/.local/state}/ai_usage_notch/state_rs.json` |

Unix のホームは `HOME` を使用します。`agy` は `~/.local/bin/agy`、`/usr/local/bin/agy`、`/opt/homebrew/bin/agy`、PATH の順に探索します。`codex` / `claude` も PATH 上の実行可能ファイルとホームの設定・ログを検出します。

GitHub Actions は main への push / pull request と `v*` タグで 3 OS の `cargo test --locked` と `cargo build --release --locked` を実行します。タグの場合は全 OS の成功後に、OS ごとに名前を付けた単一バイナリを GitHub Releases にアップロードします。CI はヘッドレスのテストとビルドを検証し、実際のウィンドウ操作は各 OS のデスクトップで確認してください。
