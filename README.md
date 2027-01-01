# notepadpp-rs

**English** · [日本語](#notepadpp-rs-1)

An unofficial, incremental port of [Notepad++](https://notepad-plus-plus.org/) from C++ to
Rust, using [GPUI](https://gpui.rs/) (from Zed) for the GUI. Targets Linux/WSL first.

> **Note**: This project is not affiliated with Notepad++ or Don Ho. Because it
> references and ports code from Notepad++ (GPL-3.0), this project is also
> licensed **GPL-3.0-or-later**.

## Status (M0–M39 complete; some carryovers)

- Workspace crates: `npp-core` / `npp-editor` / `npp-plugin` / `npp-ui` / `npp-app` / `npp-mcp`
- Notepad++-style GPUI window: menu bar, tab bar, virtualized editor, status bar
- Simplified syntax highlighting for **85 of 97 languages** via generic tokenizers and dedicated lexers, plus a UDL manager (edit, import and export, multi-part keywords and `forcePureLC`)
- Find/Replace (literal + regex), Find in Files, bookmarks, marks, incremental search
- Multi-cursor, column selection, indentation-based folding (shared across languages; Lexilla per-lexer fold passes are an intentional difference), autocompletion (with function parameter hints), brace matching, smart indent
- Themes (light/dark/system), spell check (with Hunspell `.aff` affix expansion),
  configurable settings dialog, installed-font picker
- Workspaces (`.npp-work`), session restore, crash recovery, single-instance IPC (Hot Exit / unsaved-tab restore is enabled by default, matching Notepad++ session snapshot defaults)
- Markdown preview, document map, function list/outline, column editor, macro record/play
- Compare, print to PDF (with print settings), FTP/FTPS/SFTP remote file browser (FTPS: explicit and implicit TLS with certificate/hostname verification, optional custom CA or explicit insecure override, and optional client certificate authentication with PEM or OpenSSH keys; SFTP: password, OpenSSH/PEM/PKCS#8 key file with optional passphrase, OpenSSH user certificate (`-cert.pub`), or ssh-agent/Pageant (Windows) including certificate identities; known_hosts verification with `@revoked` rejection, `@cert-authority` host certificates and explicit TOFU confirmation; optional master-password encryption of saved connection credentials with PBKDF2-HMAC-SHA256 + AES-256-GCM; env-gated `#[ignore]` live-server integration test skeleton in `crates/npp-core/tests/remote_live.rs`, see the Japanese build section)
- Built-in plugins (7) and a Rust/C-ABI plugin API; `npp-mcp` MCP server for AI agents
- Clipboard: plain-text copy/cut/paste and history (30 entries) are preserved. Editor copies also attach escaped HTML/RTF snippets as GPUI clipboard metadata (`npp-ui::rich_clipboard`); GPUI 0.3.0 does not publish native HTML/RTF clipboard flavors, so external apps receive plain text only (see `docs/upstream-deviations.md`)

See [docs/porting-plan.md](docs/porting-plan.md) for the roadmap and the Japanese
sections below for details.

---

# notepadpp-rs

[English](#notepadpp-rs) · **日本語**

Notepad++ の C++ コードを Rust へ段階移植する非公式プロジェクトです。
GUI には [GPUI](https://gpui.rs/)（Zed 製）を使用し、まず Linux/WSL で動作することを目指します。

> **注意**: 本プロジェクトは Notepad++ および Don Ho 氏とは提携していません。
> Notepad++ 本体（GPL-3.0）のコードを参考・移植するため、本プロジェクトも **GPL-3.0-or-later** を継承します。

## 現在の状態（M0〜M39 完了・一部持ち越しあり）

- ワークスペース構成: `npp-core` / `npp-editor` / `npp-plugin` / `npp-ui` / `npp-app` / `npp-mcp`
- GPUI ウィンドウ（Linux/Wayland）で Notepad++ 風のレイアウトを表示
  - メニューバー（File / Edit / Search / View / Encoding / Language / Settings / Tools / Macro / Run / Plugins / Window / Help。クリックでドロップダウンを開き、既存アクションを実行。Run（F5 / Run メニュー））
  - タブバー（複数タブ、切り替え、閉じる、新規タブ。同名ファイルを複数開いたときは末尾のパス要素を足してタブ名を区別）
  - エディタ（行番号、複数行編集、キャレット、選択、マウス操作、IME 入力フック）
  - 可視行のみを整形・描画する仮想化、縦横スクロール、スクロールバー、キャレット自動スクロール
  - 横スクロール最大量とキャレット横追従: GPUI のシェーピングで描画と共有する描画ラン（前景色・下線・太字/斜体の変化でシェーピングを分割し、背景色は描画属性として保持して GPUI 同様にシェーピング境界にしない）ごとに描画と同じフォントで計測した書記素ごとの実測送り幅（カーニング/リガチャを含む）と現在の文書の有効なタブ幅（言語別インデント設定を優先し、なければグローバル `tab_width`）に従う次のタブストップから算出（非等幅フォント・CJK・絵文字・結合文字・仮想空白・マルチキャレット対応、タブ送りはタブ文字を含む描画ラン（太字/斜体）の実測スペース幅と有効タブ幅から算出、タブストップは f64 と整数近傍の許容誤差で f32 累積誤差による極小タブ送りを防止、文書版/フォント/サイズ/タブ幅/構文スタイル改版（テーマ切替・IME 下線範囲変更を含む）単位の行幅キャッシュ）。行幅キャッシュの単一編集差分更新は編集行に加え LaTeX/YAML の lookahead 依存行と字句終端状態が変化した後続行を再計測する。タブ描画も同じ有効タブ幅とタブのスタイル別スペース幅で行をタブ境界に分割して描画し、キャレット位置・クリック位置（描画と同じ描画ラン）・選択・IME/補完位置と一致させる。行番号ガター幅は動的幅では 1..=最大行番号の有効なラベル、固定幅では 5 桁または最大桁数の代表ラベル（最大幅ラベル・同桁反復・桁間カーニングを考慮した候補）を描画と同じフォント・サイズでラベル全体 1 ランとして GPUI で実測シェイピングした幅（桁間カーニング/リガチャを含む）の最大＋余白から算出し（ラベル幅はフォント/ズーム/行数/桁数/動的固定設定ごとにキャッシュして再計測、GPUI 未接続のフォールバックは桁ごとの実測送り幅による桁 DP で過小評価しない）、エッジ線はカラム数 × 実測スペース幅（Scintilla の edge column 慣習）でフォント/ズーム変更に追従
  - 折り返し（word wrap）: 設定で有効化すると長い行を利用可能なエディタ幅（ビューポート幅 - ガター - 縦スクロールバー）と描画ラン別（前景色・下線・太字/斜体の変化でシェーピング分割、背景色は描画属性）の実測送り幅（カーニング/リガチャ考慮）・現在の文書の有効なタブ幅（言語別設定優先）・タブ文字を含む描画ランのスタイル別スペース幅に従う次のタブストップで折り返し表示（空白境界優先・語/クラスタ単位の強制分割・行頭空白保持・CJK/絵文字/結合文字対応）。折り返し候補の各行範囲は描画と同じ範囲ごとに個別シェーピングして幅を確認・拡張するため、行境界で分断されたリガチャ/カーニングも次行の先頭字形幅が描画と一致する。折り返し行キャッシュは文書版・幅・フォント/ズーム・タブ幅・折り返し設定・折りたたみ改版・構文スタイル改版（テーマ切替・IME 下線範囲変更を含む）をキーとし、行数が同じ単一編集（文書版が直前版から +1）で他のキー（構文スタイル改版を含む）が一致するときは編集行に加え LaTeX/YAML の lookahead 依存行と字句終端状態が変化した後続行を再分割して前後の行の折り返し結果を再利用し後続行の行マッピングを更新、それ以外のキー変更（タブ幅・構文スタイル変更を含む）・行数変更・版飛び（マクロ再生やバッチ Undo/Redo 等）は全可視行を再分割（仮想化・キャレットの可視行上下移動・マウス位置・選択・検索/現在行ハイライト・IME/補完位置に対応）
  - 矩形選択（カラムモード）: Alt+ドラッグで列単位に選択し、その範囲の削除・置換・コピーが可能
  - 括弧対応: カーソル位置の括弧と対応する括弧をハイライト。Ctrl+B で対応する括弧へ移動。開き括弧の入力で閉じ括弧を自動挿入、閉じ括弧の入力でスキップ
  - 自動補完: 単語を 2 文字以上入力すると、言語キーワードと文書内の単語から候補ポップアップを表示。候補は fuzzy スコア（語頭・区切り・camelCase 境界・連続一致を加点）で並べ替え（`npp-core::fuzzy`）。Tab / Enter で確定、上下キーで選択、Esc で閉じる
  - パラメータヒント: 関数呼び出しの `(` / `,` 入力時と表示中に、現在の引数を強調したシグネチャ・オーバーロード件数・説明をポップアップ表示（設定「Function parameter hints」、既定 ON）。上流形式の API XML を `<config_dir>/autoCompletion/<lang>.xml` に置けば利用でき、無い場合は現在の文書の関数定義（最大 16 行 / 2048 バイトの複数行引数リスト、ネストした括弧・コメント対応。UDL は汎用 `name(args)` 形式）から簡易抽出する。Ctrl+Shift+Space で手動表示、Alt+Up / Alt+Down またはヒント内の ▲ / ▼ クリックで前後のオーバーロードへ切替（ヒント非表示時・単一オーバーロード時は変更履歴移動）、Esc で閉じる
  - 折りたたみ（フォールディング）: 全言語共通のインデントベース（先頭の空白/タブ文字数を桁としタブ幅は展開せず、空行は無視。領域は次の非空白行がより深いインデントの行から、それより深いインデントが続く最終非空白行まで）。行番号ガター表示中の左マーカー（フォルダスタイル: box/simple/arrow/circle/none、既定 box）をクリック、または Ctrl+Alt+F でキャレットを含む最も内側のブロックを折りたたみ。Alt+0 ですべて折りたたみ、Alt+Shift+0 ですべて展開。編集・再読込で折りたたみ状態はクリアされセッションには保存しない。Lexilla の言語別 fold パス・fold プロパティは移植せず意図的な独自差分（詳細は `docs/upstream-deviations.md`「折りたたみ（fold）方針」）
  - 複数キャレット: Ctrl+Alt+↓ / Ctrl+Alt+↑ で上下にキャレットを追加、Ctrl+クリックで任意の位置に追加。入力・Backspace・Delete・貼り付けは全キャレットに適用（カーソル移動や Esc で解除）
  - 現在行ハイライト、行操作（複製・削除・上下移動）、インデント/アンインデント、自動インデント、タブ⇔スペース
  - 検索結果ハイライト（全一致＋現在の一致を強調）
  - ステータスバー（Ln / Col / Sel / 文字数 / EOL（混在表示対応）/ 文字コード / 言語 / 行数）
- 検索・置換（`npp-core::find` + 検索パネル）
  - リテラル / 正規表現（`fancy-regex`: 先読み・後読み（可変長含む）・後方参照・`\K` 対応。Boost.Regex の `\Q...\E`・`\g`/相対後方参照（数値 `\g{n}` は `\k<n>` へ変換）・絶対/相対再帰・クラスエスケープ（`\p{word}`/`\p{alnum}`/`\p{graph}`/`\p{print}`/`\p{blank}` 等の Boost クラス名を含む）・`(?x)` コメントのスコープ追跡・`\N{name}`（Boost 既定照合名）・`\X`（Boost 結合文字範囲）・未知の英字エスケープのリテラル化・`\p{In...}`/`\P{In...}` ブロック/スクリプト名（Unicode 16.0 のブロック範囲展開と `regex-syntax` スクリプト名への委譲、大小文字・空白・ハイフン・アンダースコア無視）は正規化して対応。branch reset `(?|...)` は交互分岐のキャプチャを物理グループへ展開し、論理グループ番号の後方参照・条件・置換 `$1`/`${name}` を対応付けて、反復されない範囲で対応。反復される branch reset・再帰との併用・条件付き再帰 `(?(R...))`・未知のプロパティは明示エラー）
  - 大文字小文字の区別、単語単位、ループ（折り返し）、選択範囲内、後方検索
  - Find Next / Find Prev / Count / Replace / Replace All
  - インクリメンタル検索: 検索欄に入力すると、その場で次の一致へ移動してハイライト（入力のたびに更新）
  - ブックマーク: 行のブックマーク（ガター左の青い印をクリック、または Ctrl+F2）。F2 / Shift+F2 で前後のブックマークへ移動、検索メニューから全解除
  - 検索マーク: 「Mark All」で全一致を黄色くマーク（持続表示）、「Clear Marks」または検索メニューから解除。編集すると自動で消える。「Bookmark line」で一致行（複数行一致は全行）をブックマークし、「Purge for each search」で Mark All 前に既存マーク（Bookmark line 併用時はブックマークも）を消去（In selection 時は選択範囲のみ）。オプションは `config.json` / `config.xml` の `FindHistory`（`bookmarkLine` / `purge`）と相互変換
  - 検索履歴: Find / Replace の▼ボタンで直近の検索語・置換語（各 20 件）を表示し、クリックで入力欄へ反映（`config.find_history` / `replace_history`）
  - Find in Files（Ctrl+Shift+F / Search メニュー）: フォルダを走査して一致行を一覧表示し、クリックで該当ファイルの該当行へ（`npp-core::find_in_files_filtered_with_options`。フィルタ欄つき: `*.rs *.toml !*.bak`、`!\tests` で第1階層フォルダ除外、`!+\logs` で全階層の一致フォルダを除外。サブフォルダ検索・隠しフォルダ検索トグル対応。検索ごとに結果を消去する Purge for every search トグルは既定無効で、無効時は検索結果を累積する。`config.xml` の `FinderConfig purgeBeforeEverySearch` と相互変換）。Project 1/2/3 トグルで選択したプロジェクトパネルのファイルを横断検索・置換可能（ワークスペース基準の相対パスでフィルタと走査オプションも適用）。Replace with 欄と Replace in Files ボタンで確認ダイアログ後に一括置換（既定は開いているタブをメモリ上で置換して保存、残りはバックグラウンドで原子置換。ディスク優先設定時はクリーンなタブを再読込。文字コード・改行コードを保持し、表現不能・ロスありデコード・読み取り専用は未更新として報告）。バイナリ・5MB 超は除外。VCS ディレクトリ `.git`/`.svn`/`.hg`/`.bzr` はスキップ。検索は行単位のため、複数行にまたがる正規表現はヒットしない。検索はバックグラウンドで実行し、実行中はスピナーを表示（UI は固まらない）。一致件数はバッジ表示（`npp-ui::components`）。結果一覧は仮想化リスト（`uniform_list`）で表示中の行のみ描画。ステータスバーの各項目にはホバーでツールチップ（ショートカット付き）を表示
- Go To Line ダイアログ
- 文字コード検出・変換（UTF-8 / UTF-8-BOM / UTF-16 LE/BE / ANSI / 全コードページ）
  - BOM 検出に加え、**BOM なし UTF-16** を自動判定（notepad4 の `DetectUTF16LatinExt` ヒューリスティックを移植）。多バイトコードページ（Shift_JIS / GBK / Big5 / EUC-KR）は誤検出しやすいため自動判定せず、ステータスバーの文字コードメニューから明示的に選択する
- 改行コード検出・変換（LF / CRLF / CR）と、行ごとの EOL 保持（混在 EOL をそのまま保存）
- ファイル内マーカー（`npp-core::filevars`、Notepad3 から移植）
  - Emacs ファイル変数（`/* -*- mode: cpp; tab-width: 2 -*- */` や末尾の `Local Variables:` ブロック）と Vim モデルライン（`vim: set ft=python ts=4 et :`）で、タブ幅・インデント幅・スペース/タブ・折り返し・長行マーカー・言語を上書き
  - シェバン行（`#!/usr/bin/env python3`）で言語を推定（拡張子で決まらないとき）
  - 文字コードタグ（`# coding: utf-8` / `encoding:` / `charset:`）で読み込みエンコーディングを指定（BOM があるときは無効）
  - `.LOG` で始まるファイルの検出（`npp-core::filevars::is_log_file`）
- Undo / Redo、コピー・カット・ペースト、単語移動、PageUp/Down、ドキュメント先頭/末尾移動
  - コピー/カットはプレーンテキストと履歴（最大 30 件）を従来どおり維持しつつ、GPUI の `ClipboardItem` メタデータに HTML/RTF スニペット（版付き JSON、エスケープ生成、256 KiB 上限）を併載（`npp-ui::rich_clipboard`）。上流 Notepad++ のコピーも WM_COPY/SCI_COPY のプレーンテキストで、HTML/RTF は Paste Special の貼り付け専用。GPUI 0.3.0 は HTML Format / Rich Text Format / text/html / text/rtf を公開しないため、外部アプリへはプレーンテキストのみ渡る（詳細と残差は `docs/upstream-deviations.md`「クリップボード」）
- 未保存タブを閉じるときの確認ダイアログ（Save / Don't Save / Cancel）
- ファイル読み込み（CLI 引数 / Open ダイアログ / ドラッグ＆ドロップ）、保存（Save / Save As）
- 設定（`npp-core::config`）
  - `Config` 構造体（serde）を JSON で読み書き（`$XDG_CONFIG_HOME/notepadpp-rs/config.json`、無ければ `~/.config/notepadpp-rs/config.json`。Windows では `%APPDATA%\notepadpp-rs\config.json`）
  - `#[serde(default)]` により未知・欠落フィールドは既定値で読める（前方互換）。`schema_version`（現行 `CONFIG_SCHEMA_VERSION = 6`）を保存し、旧ファイルでは欠落時に既定値で補う。`schema_version` が無いファイルは v1 として移行する。v1→v2: 右端マージン既定値 80 を 0 へ。v2→v3: 旧既定値を上流に合わせてリセット（`backspace_unindent=false` / `scroll_beyond_last_line=true` / `auto_close_brackets=false` / `show_wrap_marker=false` / `auto_save_interval_secs=7`）。v3→v4: 非空の旧 `default_dir` を `open_save_dir=UserDefined` へ移行。v4→v5: `show_markdown_preview=false` へリセット。v5→v6: `hot_exit=true` へリセット（上流 Notepad++ の session snapshot 既定 ON に合わせる。v5 以前の設定に保存された明示 `false` も旧既定値として上書きし、v6 で保存した明示 `false` は保持する）
  - Notepad++ `config.xml` のサブセット相互変換 API（`Config::from_xml` / `Config::to_xml`。`TabSetting` / `NewDocDefaultSettings` / `ScintillaPrimaryView` / `DetectEncoding` / `MRU` / `DarkMode` / `Edge` 等）。アプリの保存先は `config.json` で、`config.xml` の自動読み込みは行わない
  - 新規文書へ既定 EOL・エンコーディング・言語を適用、最近使ったファイルを重複排除・件数上限付きで管理
  - ログ（`npp-core::logging`）
    - 起動・終了、ファイルの開閉/保存失敗、IPC 失敗、パニック等を `<config_dir>/logs/notepadpp-rs.log`（Windows: `%APPDATA%\notepadpp-rs\logs\notepadpp-rs.log`）へ ISO-8601 UTC 時刻付きで追記
    - 2 MiB を超えるとローテーション（`.1`〜`.5` の最大 5 世代、合計約 12 MiB 上限）。ログ内のホーム/設定パスは `~` / `%APPDATA%` に置換
    - 設定「ログレベル」で `Off` / `Error` / `Info` / `Debug` を選択可能（既定 `Info`、`Debug` で詳細ログ）。Windows の GUI ビルドでもパニックをファイルへ記録
    - ネイティブファイルダイアログ（Open / Save As 等）は別スレッドで表示し、Windows のモーダルループ中の GPUI 再入によるクラッシュを防止
- 文字コード（`npp-core::encoding`）
  - `encoding_rs`（WHATWG エンコーディング集合）で全コードページに対応
  - UTF-8 / UTF-8-BOM / UTF-16 LE/BE / ANSI（Windows-1252）/ 任意コードページ
  - 対応: Windows-1250〜1258、ISO-8859 系、Shift_JIS、GB2312/GBK、Big5、EUC-KR、TIS-620、KOI8-R/U、Macintosh など
  - OEM/DOS コードページ（437 / 720 / 737 / 775 / 850 / 852 / 855 / 857 / 858 / 860 / 861 / 862 / 863 / 864 / 865 / 869）は `npp-core::oem` の表で decode/encode（`encoding_rs` は WHATWG 集合のみのため）
  - 表現できない文字は保存時に `?` へ置換。ただしコードページで表現できない文字を含む文書は、データ消失を避けて UTF-8 で保存
- 言語定義（`npp-core::language`）
  - 上流 `langs.model.xml`（96 言語）を同梱し、`quick-xml` で遅延解析
  - 拡張子・コメント構文（commentLine / commentStart / commentEnd）・キーワード（instre1 / type1 等）を取得
  - 言語別インデント: 上流 `langs.xml` の `<Language tabSettings>`（`0x80` = スペース、下位 7bit = タブ幅）と `config.json` の `language_indents` を相互変換。起動時に `~/.config/notepadpp-rs/langs.xml` があれば取り込み、設定 Apply 時に既存 XML（無ければ `langs.model.xml`）の `tabSettings` だけを更新して保存
  - 表示名（short / long）と lexer id は `_langNameInfoArray`（`ScintillaEditView.cpp`）から生成した `LANG_NAMES` を使用
  - 拡張子から言語を判定し、未知は `normal`（プレーンテキスト）
- ステータスバーのドロップダウン
  - 右側の EOL / 文字コード / 言語チップをクリックすると一覧を表示し、選択でアクティブタブへ適用
  - EOL は Unix (LF) / Windows (CR LF) / Macintosh (CR)、混在は `(Mixed)` 表示
  - 文字コードは基本 5 種 + 全コードページ、言語は `langs.model.xml` の全言語（short name 表示）
  - 起動時に設定を読み込み、新規タブ・開いたファイルへタブ幅・スペース設定・自動インデントを適用。開いたファイルは最近使ったファイルへ記録して保存
  - Esc でドロップダウンを閉じる
- シンタックスハイライト（M4）
  - スタイル（`npp-core::style`）
    - 上流 `stylers.model.xml` を同梱し、`quick-xml` で初回のみ遅延解析（`StyleTable::embedded()`）
    - `<LexerStyles>` の `LexerType`（93 レクサー）と `WordsStyle`（1783 件）、`<GlobalStyles>` の `WidgetStyle` を取得
    - `StyleDef`（name / style_id / fg_color / bg_color / font_name / font_style / font_size / keyword_class）、`LexerStyle`、`StyleTable`
    - 色は `0xRRGGBB`。`fontStyle` は Notepad++ の `FontStyle` と同じビット（`1` = bold / `2` = italic / `4` = underline）
    - 参照用 API: `LexerStyle::style_by_name` / `style_by_id` / `first_of` / `default_style`
  - レクサー（`npp-core::lexer`）
    - 行単位トークナイザ。行頭の `LexState`（ブロックコメント内 / 複数行文字列内 / 三重引用符 / f-string / Python の継続・括弧状態 / CSS ブロック / CDATA・DOCTYPE 等）を持ち越し、行ごとにトークンと次行の状態を返す
    - `TokenKind`: `Default` / `Keyword` / `Type` / `Preprocessor` / `Number` / `String` / `Char` / `Operator` / `Comment` / `CommentLine` / `CommentLineBang` / `CommentDoc` / `Function` に加え、CSS/マークアップ用の `Tag` / `TagEnd` / `Attribute` / `Value` / `Class` / `Id` / `Pseudo` / `PseudoElement` / `UnknownPseudo` / `LegacyPseudoElement` / `Important` / `Directive` / `Media` / `QuestionMark` / `Variable` / `Identifier` / `UnknownIdentifier` / `Entity` / `CData`、Python/JS 用の `ClassName` / `DefName` / `Decorator` / `TripleSingle` / `TripleDouble` / `FStringSingle` / `FStringDouble` / `FTripleSingle` / `FTripleDouble` / `TemplateString`、`substyle1`〜`substyle8` 用の `Substyle(u8)`、R 用の `RawStringDouble` / `RawStringSingle` / `Infix` / `InfixEol` / `Backtick`、Ruby 用の `ModuleName` / `Global` / `InstanceVar` / `ClassVar` / `Symbol`、bash 用の `Param` / `Scalar` / `HereDelim` / `HereQ`、Rust 用の `Lifetime` / `Macro`、Perl 用の `PerlScalar` / `PerlArray` / `PerlHash` / `PerlSymbolTable` / `PerlDataSection` と補間用の `PerlVarInString` / `PerlVarInBackticks` / `PerlVarInHeredocDoubleQuote` / `PerlVarInHeredocBacktick` / `PerlVarInStringQq` / `PerlVarInStringQx` / `PerlVarInStringQr` / `PerlVarInRegex` / `PerlVarInRegexSubstitution`、YAML/JSON 用の `Document` / `Reference` / `Text` / `PropertyName` / `EscapeSequence` / `StringEol` / `Uri` / `CompactIri` / `Error`、TOML 用の `Table` / `Key` / `Datetime` / `EscapeChar`、Makefile 用の `Target` / `Ideol`、Properties/INI 用の `Section` / `Assignment` / `DefVal`、Batch 用の `Label` / `HideSymbol` / `Command` / `AfterLabel`、CMake 用の `Parameter` / `UserDefined` / `WhileDef` / `ForeachDef` / `IfDef` / `MacroDef` / `StringD` / `StringL` / `StringR`、PowerShell 用の `CommentStream` / `CommentDocKeyword` / `HereString` / `HereCharacter`、VB 用の `Date`、Diff 用の `Header` / `Position` / `Deleted` / `Added`、LaTeX 用の `TagOpening` / `TagClosing` / `MathInline` / `MathBlock` / `CommentBlock` / `VerbatimSegment` / `ShortCommand` / `SpecialChar` / `CommandOptionalArgument`、MATLAB 用の `DoubleQuoteString`、Fortran 用の `String2` / `Operator2` / `Continuation`、Lua 用の `LiteralString`、Erlang 用の `CommentFunction` / `CommentModule` / `Atom` / `AtomQuoted` / `Record` / `RecordQuoted` / `NodeName` / `NodeNameQuoted` / `FunctionName` / `MacroQuoted`、Tcl 用の `CommentBox` / `Substitution` / `SubBrace` / `Modifier` / `InQuote`、SQL 用の `QOperator` / `SqlPlus` / `SqlPlusPrompt` / `SqlPlusComment` / `QuotedIdentifier` / `CommentDocKeywordError`、Markdown 用の `MarkdownCodeBlock` / `MarkdownFenceInfo` / `MarkdownQuote` / `MarkdownUlistMarker` / `MarkdownOlistMarker` / `MarkdownHrule` / `MarkdownLink` / `MarkdownStrikeout` / `MarkdownEscape`
    - キーワードは `langs.model.xml` の `instre1` → `Keyword`、`instre2` → `Keyword2`、`type1`〜`type8` → `Type`〜`Type8`、`substyle1`〜`substyle8` → `Substyle(1..8)`。`LexerStyle::style_for_kind` が `WordsStyle` の `keywordClass`（`instre1` / `instre2` / `type1`〜`type8` / `substyle1`〜`substyle8`）で該当スタイルを優先解決し、無い場合は `TokenKind::style_names()` の候補名（`KEYWORD2` / `MATH INSTRUCTION` / `BUILTINS` / `PREDEFINED` / `FUNCS AND METHODS 1` / `FUNCS AND METHODS 2` / `BUILTIN OBJECTS` / `BASE PKG FUNCTION` / `REC PKG FUNCTION` / `DIRECTIVE` 等）へフォールバックして色を引く。これにより `stylers.model.xml` 上で `keywordClass` が設定された言語別クラス（Rust の `KEYWORDS 1`〜`7`、Lua の `FUNC1`〜`3` / `USER KEYWORDS`、Go の `PREDECLARED IDENTIFIERS`、SQL の `USER1` / `KEYWORD2`、Ruby の `INSTRUCTION`、MSSQL の `STATEMENT` / `DATA TYPE` 等、JSON の `LD KEYWORD` など）を正しいスタイルへ解決する。実際に色分けされる語は `langs.model.xml` のキーワード定義に従う（例: Rust は `instre1` / `instre2` / `type1` に語が入っている）。Go は上流の `_lexerID` が `cpp` でも専用の `go` スタイル表を使う。PHP はキーワード・substyle の照合を大文字小文字を無視して行う。R は `.` を含む識別子（`.ArgsEnv` / `month.abb` 等）を1トークンとして扱い、raw 文字列（`r"(...)"` / `R'--[...]--'`、複数行保持）、`...` / `..1` キーワード、`%in%` などのインフィックス演算子（未閉は `INFIXEOL`）、バッククォート識別子（複数行継続）、`.5` のような先頭ドット数値、`instre2` / `type1` を `BASE PKG FUNCTION` / `REC PKG FUNCTION` として色分けする。Ruby は `class Name` / `module Name` / `def name` を `CLASS NAME` / `MODULE NAME` / `DEF NAME`、`$global` を `GLOBAL`、`@ivar` を `INSTANCE VAR`、`@@cvar` を `CLASS VAR`、`:symbol` / `:@ivar` / `:$global` を `SYMBOL`、バッククォート文字列を `BACKTICKS`、単一引用符文字列を `CHARACTER` として色分けする。コメント構文は同 `commentLine` / `commentStart` / `commentEnd`
    - 明示的な背景色（`WordsStyle` の `bgColor` が同じレクサー表の `DEFAULT` 背景と異なるトークン。HTML/XML の `ENTITY` / `VALUE` / `SGML COMMAND`、CSS の `UNKNOWN PSEUDOCLASS`、Ruby の `DEF NAME`、bash の `PARAM` / `HERE Q` 等）をエディター、印刷 PDF（`printOption` 0=画面色のみ）、Markdown プレビューのコードフェンスで描画する。ダークテーマでは背景を暗くし、その上の前景色をより明るく補正してコントラスト比 4.5 以上を確保する（印刷の `printOption` 3=白背景では背景を描かず通常の前景色補正のみ）
    - レクサー種別（`LexerKind`）は言語のコメント構文から自動判定（`<!-- -->` → Markup、`//`・`/* */` → C 系、その他の行コメント → Hash 系、加えて Python・Markdown・コメント無しのデータ形式）。CSS・Diff・VB・LaTeX・MATLAB・Fortran・Lua・Erlang・VHDL・Tcl・Verilog・SQL などは `langs/mod.rs` の `explicit_kind` で専用 `LexerKind` を明示指定する。`--` コメントの `ada` / `haskell` は CLike へ統合し、`nfo` 等のコメント無し言語も CLike として字句解析。`langs.model.xml` の **97 言語中 85 言語**で有効
    - JavaScript / TypeScript は正規表現リテラル `/…/flags` を `Regex` として字句解析（直前が値なら除算）。数値は 16/2/8 進・指数・接尾辞（`f32` / `u64` / `L` 等）に対応。Python は文字列プレフィックス（`f"…"` / `r'…'` / `b"…"` / `rb"…"`）を、C 系は `#include <…>` / `#include "…"` のヘッダ名をそれぞれ 1 トークンとして扱う。Perl / Ruby はヒアドキュメント（`<<EOF` / `<<-EOF` / `<<'EOF'`）を終端行まで文字列として扱う（bash は開始デリミタと終端行を `HereDelim`（`HERE DELIM`）、本文を `HereQ`（`HERE Q`）として色分けし、`$var` / `$1` / `$?` 等は `Scalar`（`SCALAR`）、`${var}` は `Param`（`PARAM`）、バッククォートと `$(...)` は `Backtick`（`BACKTICKS`）として描画する。複数行にまたがる `$(...)` / `${...}` も状態を持ち越し、代入 `x=$(...)` / `x=${...}` / `x=$var`、`$'...'`、ネストしたバッククォート、展開内の `#` コメント（`$(...)` および展開内バッククォート内で `CommentLine` に分割し、`${#var}` / `${var#pattern}` の `#` は除く）、展開外（トップレベル・ダブルクォート文字列内・補間 heredoc 内）のバッククォート内コメント分割（コメントが閉じバッククォートを隠しても継続状態を保持）、ダブルクォート文字列 `"..."` と補間 heredoc 本文内の `$var` / `${...}` / `$(...)` / バッククォート、同一行の複数 heredoc（`<<A <<B` を指定順に処理）を扱う（クォート/エスケープ済みデリミタは非補間）。bash の `<<<` here-string と `$((...))` / `((...))` 内の `<<` シフトは heredoc として扱わず、開始行の後続コードも通常トークン化する）。JS/TS のテンプレート文字列（`` `…` ``、行をまたいで保持）や Go/D の raw 文字列・Perl のバッククォートも文字列として扱う（Ruby のバッククォート文字列、bash のバッククォートと `$(...)`、R のバッククォート識別子は `Backtick`）。Java / Kotlin / Scala / Groovy のテキストブロック（`"""…"""`）と C++ の raw 文字列（`R"(…)"`）にも対応。C# は verbatim / 補間文字列（`@"…"` / `$"…"`、`""` エスケープ）を、PHP はヒアドキュメント（`<<<EOT`）を終端行まで文字列として扱う。C# の生文字列（`"""…"""`）と Lua の長文字列（`[[…]]` / `[==[…]==]`、行をまたいで保持）にも対応。 Ruby / Perl は正規表現リテラル（`/…/i`）を `Regex` として扱う。SQL は専用レクサーでドル引用文字列（`$$…$$` / `$tag$…$tag$`、複数行保持）や `q'[...]'` クォート演算子等に対応（詳細は下記専用レクサー）。 Rust のライフタイム（`'a` / `'static` / `'_` を `Lifetime`（`LIFETIME`）として文字リテラル `'x'` と区別）と識別子直後の `!` によるマクロ名（`println!` / `macro_rules!` 等を `Macro`（`MACRO`）とし、`!=` は演算子を優先）、raw identifier（`r#foo` を1識別子として扱い、後続の `!` はマクロにしない）と、Ruby のパーセントリテラル（`%w[…]` / `%q(…)` / `%r{…}` / `%i[…]`）・Perl の引用リテラル（`q{…}` / `qq{…}` / `qw{…}` / `qr{…}` / `m{…}`）に対応。Perl は `$scalar` / `@array` / `%hash` / `*glob` を `SCALAR` / `ARRAY` / `HASH` / `SYMBOL TABLE` として色分けする（`$#array`、`$Foo::Bar`、旧式パッケージ区切り `$Foo'Bar`（裸識別子 `Foo'Bar` を含む）、`@$ref`、`@{$ref}` 等を含む）。ダブルクォート文字列・バッククォート・補間ヒアドキュメント・`qq` / `qx` / `qr`・正規表現内の変数補間は `VAR IN STRING` / `VAR IN BACKTICKS` / `VAR IN HEREDOC DOUBLEQUOTE` / `VAR IN HEREDOC BACKTICK` / `VAR IN STRING QQ` / `VAR IN STRING QX` / `VAR IN STRING QR` / `VAR IN REGEX` / `VAR IN REGEX SUBSTITUTION` として色分けする（単一引用符・`q{}` / `qw()`・単一引用符ヒアドキュメントは補間しない）。C# の verbatim 文字列は行をまたいで保持し、Perl の `s///` / `tr///` / `y///`（2部構成）にも対応。Perl の `q` / `qq` / `qw` / `qr` / `qx` / `m` / `s` / `tr` / `y` は複数行 quote-like として `LexState` にデリミタ・補間状態を保持し、補間内の旧式パッケージ区切りと現在のデリミタと同じ `'` の区別も扱う。括弧デリミタの2部構成リテラルは1部目と2部目の間の空白・改行・`#` コメントを扱い、同一行の複数ヒアドキュメント（`print <<A, <<B;`）を開始順のキューで処理する。C# の補間付き生文字列（`$"""…"""`）も行をまたいで保持。Rust の raw 文字列（`r"…"` / `r#"…"#`、行をまたいで保持）と Go のバッククォート文字列にも対応。Swift の複数行文字列（`"""…"""`）と raw 文字列（`#"…"#` / `#"""…"""#`）にも対応。 GDScript / Nim の `"""…"""`、D のバッククォート文字列、Raku の `q{…}` 等の引用リテラルにも対応。 Haskell のネストしたブロックコメント（`{- … -}`）と D の `/+ … +/`（入れ子・複数行）にも対応。 Ruby の `=begin … =end` と Perl の POD（`=pod … =cut`）ブロックコメントにも対応。Perl の行頭の `__DATA__` / `__END__` や通常コード中の `^D` (0x04) / `^Z` (0x1A) 以降はデータセクションとして `DATA SECTION` に色分けし（`^D` / `^Z` は上流 `LexPerl` 同様に位置を問わず開始し制御文字自体もデータ、行頭の `__DATA__` / `__END__` はマーカー行の残りもデータ）、コメント・文字列・heredoc・POD・複数行 quote-like 内では開始しない。 D のトークン文字列（`q"(…)"` / `q"[…］"`）にも対応。 C++14 の `'` 桁区切り（`1'000'000`）とユーザー定義リテラル（`42_km` / `"hello"_s`）にも対応。 Shebang 行（`#!/usr/bin/env python`）をコメントとして扱う。 文書コメント（`///` `##` `/** */`）を CommentDoc として通常のコメントと色分けを分離。
    - HTML / XML はタグ・閉じタグ・属性名・属性値・文字参照（`&amp;` 等）・DOCTYPE・CDATA をトークン化し、`<script>` は JavaScript 専用レクサー（`javascript` スタイル）、`<style>` は CSS 専用レクサー（`css` スタイル）、`<?php … ?>` は PHP 専用レクサー（`php` スタイル。キーワード・`//`/`#` コメント・`/* */`・`$var`/`$$var`・バッククォート文字列・ヒアドキュメント（PHP 7.3 のインデント終端と終端後のコードにも対応）、ダブルクォート文字列・補間ヒアドキュメント（`<<<EOT` / `<<<"EOT"`）内の変数補間（単純補間 `$name` を `StringVariable` → `STRING VARIABLE`、複雑補間 `{$expr}` / `${name}`（複数行継続および式内引用符文字列の複数行継続を含む）を `ComplexVariable` → `COMPLEX VARIABLE`。単純補間は `$arr[...]` / `$obj->prop` の短縮形も1トークンに含む。エスケープ `\$` は単純補間を抑止し、`\{` は `{$...}` 複合補間の開始を抑止する（`\{$obj->name}` の `$obj->name` は単純補間として扱う）。nowdoc `<<<'EOT'` は補間しない）、`#[` 属性開始）で色分けし、文字列・ヒアドキュメント・ブロックコメント内の `?>` では終了しない（ヒアドキュメント終端行の `EOT; ?>` は終端と終了タグを両方認識する）。`.php` ファイルもマークアップ遷移を使い、`<?php`〜`?>` の外側は HTML（基本スタイルは `html`）、内側は PHP として色分けする。区切りの `<?php` / `?>` は `QuestionMark` + `Embedded::Php` として PHP の `QUESTION MARK` スタイルで描画し、PHP の定義済み定数・組み込み関数（`substyle6`〜`substyle8`）は `PREDEFINED` / `FUNCS AND METHODS 1` / `FUNCS AND METHODS 2` で色分けする。埋め込みトークンは `Token.embedded` にスコープを持ち、`SyntaxStyles` が文書スタイルとは別に埋め込み言語のスタイル表（CSS/JS/PHP、ユーザー上書き含む）を引き、PHP の未定義種別は文書スタイルへフォールバックするため、CSS のセレクタ/プロパティ/値を CSS 専用色で描画する（エディター・印刷・Markdown プレビュー共通）。ブロックコメントや複数行文字列は行をまたいで持ち越し、終了タグでリセットする。CSS は専用トークナイザ（`LexerKind::Css`）でセレクタ（要素・`.class`・`#id`・`:pseudo`・`::pseudo-element`・属性セレクタ。既知の疑似クラスは `PSEUDOCLASS`、疑似要素は `PSEUDOELEMENT`、`type5` のレガシー単一コロン疑似要素（`:after` 等）は `LEGACY PSEUDOELEMENT`、未知は `UNKNOWN PSEUDOCLASS`）、宣言ブロックのプロパティ（既知/未知の `IDENTIFIER`）と値・`!important`・`@media`/その他 `@` ルール・カスタムプロパティ（`--name`）・コメント/文字列を色分けし、ブロックの入れ子と複数行コメント、バックスラッシュ改行で続く複数行文字列を保持する。Python は `@decorator`（`DECORATOR`。PEP 614 の任意式 `@foo[0]`・`@(a + b)`・`@factory()` 等にも対応し、識別子で始まらない式では `@` を装飾子として扱う）・`class`/`def` の名前（`CLASS NAME`/`DEF NAME`）・文字列種別（`STRING`/`CHARACTER`/`TRIPLE`/`TRIPLE DOUBLE`/`F STRING` 等）を専用スタイルで色分けし、JavaScript はテンプレートリテラルを `TEMPLATE LIT. (CLIENT)`、演算子を `SYMBOLS` として扱い（TypeScript のテンプレートは同スタイル未定義のため `STRING` へフォールバック）、Go/D の raw バッククォートと Perl のバッククォートは `STRING`、Ruby のバッククォート、bash のバッククォートと `$(...)`、R のバッククォート識別子は `Backtick`（`BACKTICKS`）。Markdown の `js`/`jsx`/`mjs`/`cjs` フェンスも JavaScript 専用 lexer を使い、`php` フェンスは `<?php` なしの PHP コードを PHP コードレクサー（`php` スタイル）で色分けする。JS/TS ファイルは `stylers.model.xml` の専用レクサー（`javascript` / `typescript`）を使う
    - YAML は専用レクサー（`LexerKind::Yaml`）でキー（`IDENTIFIER`）、コメント、クォート文字列、数値・`true/false/yes/no/null/on/off/~`（`INSTRUCTION WORD`）、`&anchor` / `*alias` とタグ（`!!str` / `!custom` 等 → `REFERENCE`）、`---` / `...`（`DOCUMENT`）、`|` / `>` ブロックリテラルのインジケータ（数字インデント・chomping の厳密検証）と複数行本文（`TEXT`、インデント深度を状態保持）、フローマッピング内キー（`{a: 1}`）、フロー複合キー（`{[a]: b}` 等、複数行は先読みでキー/値を判定し、未解決時は閉じ行の `:` 有無で値シーケンスを降格）、`?` 明示キー（単一行・複数行のブロックノードと値側プレーン継続のインデント追跡、入れ子ブロックノード値側クォートの複数行継続）、空値キー直下のフロー値解析、先読みによるブロック行頭複数行フローシーケンスのキー/値判定を色分けする
    - JSON / JSON5 は専用レクサー（`LexerKind::Json`）でプロパティ名（`PROPERTY NAME`）、文字列内エスケープ（`ESCAPE SEQUENCE`）、未閉文字列（`STRING EOL`）、数値・`true/false/null`、JSON-LD の `instre2`（`LD KEYWORD`）、URI / Compact IRI、演算子、エラー（`ERROR`）を色分けする。JSON 本体はコメント無効（`//` 等はエラー）、JSON5 は `//` / `/* */` コメントと単一引用符・非引用キーを許可する
    - TOML は専用レクサー（`LexerKind::Toml`）でテーブルヘッダ `[table]` / `[[array]]`（`TABLE`）、キー（`KEY`、ドット/クォートキー）、基本/リテラル/複数行文字列（`STRING DQ` / `STRING SQ` / `TRIPLE STRING DQ` / `TRIPLE STRING SQ`）、エスケープ（`ESCAPE CHAR`）、数値、日時（`DATETIME`）、`true` / `false` / `inf` / `nan`（`KEYWORD`）、`#` コメント、演算子、複数行配列/インラインテーブルの状態保持、不正入力の `ERROR` を色分けする
    - Makefile は専用レクサー（`LexerKind::Make`）でターゲット（`TARGET`）、レシピ行（`IDEOL`、変数参照のみ色分け）、変数代入・参照（`$(VAR)` / `${VAR}`）、ディレクティブ（`include` / `ifeq` / `define` / `override define` 等 → `PREPROCESSOR`）、`define`〜`endef` の複数行状態（入れ子対応）、`.RECIPEPREFIX` によるレシピ接頭辞変更（単純変数代入の展開・`define` 本文・`undefine` を反映）、レシピ継続行、`define` 本文の行末 `\` 論理行継続、`#` コメント（直前バックスラッシュ数の偶奇でエスケープ判定）、演算子を色分けする（変数展開は追跡した単純変数の `$(VAR)` / `${VAR}` のみで、深さ・回数・出力サイズの上限と循環検出で打ち切り、ロジックや関数呼び出し等は評価しない）
    - Properties/INI は専用レクサー（`LexerKind::Props`）で行頭コメント（`#` / `!` / `;` → `COMMENT`）、`[section]`（`SECTION`）、行頭 `@`（`DEFVAL`）、最初の `=` / `:` のキー（`KEY`）と代入演算子（`ASSIGNMENT`）を色分けする
    - Batch は専用レクサー（`LexerKind::Batch`）で `REM` / `::` コメント、`:label`（`LABEL`）とラベル後（`AFTER LABEL`）、`@`（`HIDE SYMBOL`）、内部/外部コマンド（`KEYWORDS` / `COMMAND`）、`%VAR%` / `%1` / `%%i` / `!var!`（`VARIABLE`）、演算子、`set` 直後の代入 `=` と行末 `^` 継続状態（`set` の代入状態を継続行へ持ち越し）を色分けする
    - CMake は専用レクサー（`LexerKind::Cmake`）でコマンド（`COMMAND`）、パラメータ（`PARAMETER`）、ユーザー定義語（`USER DEFINED`）、制御キーワード（`IFDEF` / `WHILEDEF` / `FOREACHDEF` / `MACRODEF`）、変数（`VARIABLE`）、引用符文字列と補間（`STRING D` / `STRING L` / `STRING R` / `STRING VARIABLE`）、数値、`#` コメントと `#[[...]]` / `#[=[...]=]` ブラケットコメント（任意個の `=` を使うレベル一致の閉じデリミタまで複数行継続し、異なるレベルの閉じや内側の開始デリミタは内容として扱う非ネスト仕様）、複数行文字列継続を色分けする（同梱 `langs.model.xml` では `instre2` が空のため `PARAMETER` は語彙追加時のみ発火）
    - PowerShell は専用レクサー（`LexerKind::PowerShell`）で `#` コメント、`<# ... #>` コメントストリーム、コメントヘルプキーワード（`.SYNOPSIS` 等 → `COMMENT DOC KEYWORD`）、単一/二重引用符文字列と here-string（`HERE STRING` / `HERE CHARACTER`、複数行状態保持）、`$var`（`VARIABLE`）、数値、演算子、キーワードクラス（`INSTRUCTION WORD` / `CMDLET` / `ALIAS` / `FUNCTION` / `USER KEYWORDS`）を色分けする（同梱モデルでは `type3` が空のため `USER KEYWORDS` は語彙追加時のみ発火）。`#region` / `#endregion` は上流 `ColourisePowerShellDoc` では通常の `#` 行コメント（`COMMENT`）で、region は上流 `FoldPowerShellDoc` の `fold.comment` 折りたたみのみが扱うため、レクサーでは通常の `COMMENT` とする
    - Diff は専用レクサー（`LexerKind::Diff`）で上流 `LexDiff` の行単位判定に従い、`diff ` / `Index: `（`COMMAND`）、`---` / `+++` / `***` / `====` / `? ` などのヘッダ（`HEADER`）、`@@ ... @@`・コンテキスト差分の位置行・先頭数字行（`POSITION`）、`-` / `<` 行（`DELETED`）、`+` / `>` 行（`ADDED`）、`!` 行（上流 `CHANGED` 相当、`COMMAND`）、先頭が空白以外の自由文（`Only in ...` / `Binary files ... differ` 等、`COMMENT`）を色分けし、先頭空白のコンテキスト行は既定色のままにする。`stylers.model.xml` に無い `CHANGED` / `PATCH_ADD` / `PATCH_DELETE` / `REMOVED_PATCH_ADD` / `REMOVED_PATCH_DELETE` は近い既存スタイル（`COMMAND` / `ADDED` / `DELETED`）へ割り当てる
    - VB / VBScript は専用レクサー（`LexerKind::Vb`）で上流 `LexVB` に従い、`'` と `Rem` の行コメント（`COMMENT`）、`""` エスケープと末尾 `c` サフィックスを含む文字列（`STRING`）、未閉文字列・未閉日付（`STRING EOL`）、`#...#` 日付リテラル（`DATE`、`#1`〜`#511` のファイル番号と `,` 区切りは `NUMBER`）、`&H` / `&O` / `&B` 進数・小数・指数・`_` 区切り数値（`NUMBER`）、大文字小文字無視のキーワードクラス（`instre1` → `Keyword`、`instre2` → `Keyword2`、`type1` → `Type`、`type2` → `Type2`。上流 `LexVB` の `keywords`〜`keywords4` 順に照合し、同梱 vb モデルは `instre1` のみ定義）、行頭 `#` のプリプロセッサ（`PREPROCESSOR`）、演算子（`OPERATOR`、`\` を含む）、識別子（`.` と型宣言サフィックス `%` / `&` / `@` / `!` / `#` / `$` を含み、`stylers.model.xml` の vb 表では `DEFAULT` に解決）を色分けする。複数行文字列オプション（`lexer.vb.strings.multiline`、設定・`config.json` の `vb_multiline_strings`、既定 OFF）を ON にすると未閉文字列が `STRING` のまま次行以降へ継続し、閉じ引用符（`""` エスケープ・末尾 `c` サフィックス対応）まで `STRING` を維持して `STRING EOL` へは移行しない。状態は `LexState::vb_multiline_string` に保持し埋め込み切替時にリセットする。既定 OFF では行末で状態を終える従来挙動のまま。同梱 vb 表に無い `STRING EOL` は既定色へフォールバックする。同梱 vb 表には `keywords2`〜`keywords4` 用の WordsStyle が無いため、`style_names()` の `KEYWORDS2` / `KEYWORDS3` / `KEYWORDS4` 候補（`keywordClass="instre2"` / `type1` / `type2` の WordsStyle があれば優先）で解決し、無い場合は `WORD` スタイルへフォールバックする
    - LaTeX は専用レクサー（`LexerKind::Latex`）で上流 `LexLaTeX` に従い、`%` 行コメント（`COMMENT`）、`\begin{comment}...\end{comment}` ブロックコメント（`COMMENT BLOCK`）、`\command`（`COMMAND`）、`\begin{env}` / `\end{env}` のタグ（`TAG OPENING` / `TAG CLOSING`）、`[...]` 任意引数（`COMMAND OPTIONAL ARGUMENT`）、インライン数式（`$...$` / `\(...\)` → `MATH INLINE`）とブロック数式（`$$...$$` / `\[...\]` / `math`・`align` 等の数式環境 → `MATH BLOCK`）、`\verb|...|` と `verbatim` / `lstlisting` 環境（`VERBATIM SEGMENT`）、短コマンド（`\(` / `\)` / `\\` / `$$` 等 → `SHORT COMMAND`）、特殊文字（`\#` / `\$` / `\%` / `\ ` 等 → `SPECIAL CHAR`）、不正タグ（不正位置まで `SYNTAX ERROR`、残りは継続解析）・閉じ区切りのない `\verb`・行末の単一 `\` の構文エラー（`SYNTAX ERROR`）を色分けする。任意引数は `tokenize_line_with_lookahead`（エディタの `LexCache`・Markdown プレビュー・印刷が利用）で上流 `latexIsCmdOpt` と同様に次行以降を先読みし、コマンド行末の直後から次行以降で `[` が始まる場合も空白・`*`・空行を挟んで継続し、`]` が複数行後にある場合も色分けする。先読み中に `]` より前の `# $ % & _ { }` や `%` コメント、文書末までの未閉 `[` が見つかれば開始行の時点で任意引数とせず通常解析する（開始行トークンのロールバック不要）。行単位の `tokenize_line` は従来どおり同一行で `[` が開く場合のみ `LexState::latex_cmdopt` で次行へ継続し、継続行で不成立ならその行から通常解析へ戻す。複数行状態は `LexState`（`latex_math_mode` / `latex_block_comment` / `latex_verbatim_env` / `latex_cmdopt` / `latex_lookahead_span`）に保持し、埋め込み切替時にリセットする
    - MATLAB は専用レクサー（`LexerKind::Matlab`）で上流 `LexMatlab` に従い、`%` 行コメント（`COMMENT`）、行頭の `%{` / `%}` によるネスト可能なブロックコメント（`COMMENT`、`LexState::matlab_comment_depth` で複数行保持）、`'...'` 単一引用符文字列（`''` エスケープ、`STRING`）、`"..."` 二重引用符文字列（`DOUBLE QUOTE STRING`）、識別子直後・数値直後・`)` / `]` / `}` 直後の `'` と `.'` の転置演算子（`OPERATOR`、文字列と区別）、`.*` / `./` / `.\` / `.^` の要素演算子（`OPERATOR`）、`!`（`!=` は除く）以降行末までのコマンド（`COMMAND`）、`...` 行継続（上流同様に先頭 `.` を `OPERATOR`、残りを `COMMENT`）、数値（`NUMBER`、上流の広い継続文字集合）、演算子（`OPERATOR`）、`instre1` キーワード（`INSTRUCTION WORD`）、識別子（`IDENTIFIER`）を色分けする。`(` / `[` / `{` の対応数を `LexState::matlab_allow_end_op` で保持し、括弧内の `end` は上流同様 `NUMBER` にし、キーワード折り返しレベルとスコープ（`arguments` ブロック、`classdef` の `properties` / `methods` / `events`）を `LexState` に保持する。未終端の文字列は上流に専用エラー / `STRING EOL` スタイルが無いため行末まで `STRING` / `DOUBLE QUOTE STRING` のまま行末で終了する。複数行状態は `LexState`（`matlab_comment_depth` / `matlab_allow_end_op` / `matlab_fold_level` / `matlab_expecting_arguments_block` / `matlab_in_arguments_scope` / `matlab_in_class_scope` / `matlab_octave_string_continued`）に保持し、埋め込み切替時にリセットする。Octave モードは設定の `matlab_octave_mode`（既定 off、`config.json` / `config.xml` の `matlabOctaveMode`、設定 UI の `settings.matlab_octave_mode`）で切り替え、上流 `ColouriseOctaveDoc`（`ismatlab=false`）に合わせて `#` も行/ブロックコメント文字（`#{` / `#}`、`%` と `#` の開閉混在可）、`!`（`!=` を除く）は `COMMAND` ではなく `OPERATOR`、二重引用符文字列は `\` エスケープと行末 `\` による次行継続、`function` 後の `arguments` ブロック待ちを無効化する
    - Fortran は専用レクサー（`LexerKind::Fortran`）で上流 `LexFortran` に従い、自由形式 `fortran` と固定形式 `fortran77` に対応する。`!` コメント（`COMMENT`）、`!dec$` / `!dir$` / `!gcc$` / `!ms$` / `!$omp` 等のコンパイラ指令（`PREPROCESSOR`）、行頭 `#` のプリプロセッサ（`PREPROCESSOR`）、単一引用符文字列（`STRING`）・二重引用符文字列（`STRING2`）と二重引用符エスケープ、未閉文字列（`STRING EOL`）、数値（`NUMBER`、`b'1010'` / `o'77'` / `z'ff'` を含む）、大文字小文字を無視した `instre1` / `instre2` / `type1`（`INSTRUCTION WORD` / `FUNCTION1` / `FUNCTION2`）、演算子（`OPERATOR`）、ドット演算子 `.and.` / `.eq.` 等（`OPERATOR2`）、識別子（`IDENTIFIER`）、自由形式の文ラベルと `&` 継続（`LABEL` / `CONTINUATION`）、固定形式の列 1 `C`/`c`/`*` コメント・列 1〜5 ラベル・列 6 継続マーカー・列 73 以降コメントを色分けする。文字列は `&` 継続または固定形式の列 6 継続で次行へ持ち越す（`LexState` の `fortran_continued_line` / `fortran_string`、埋め込み切替時にリセット）。固定形式は上流同様に `fortran77` のスタイル表名へ解決する。折りたたみは全言語共通のインデント方式（`docs/upstream-deviations.md`「折りたたみ（fold）方針」）
    - Lua は専用レクサー（`LexerKind::Lua`）で上流 `LexLua` に従い、`--` 行コメント（`COMMENT LINE`）・`---` で始まり空白行を挟んで続くドキュメントコメント（`COMMENT DOC`）・`--[[...]]` / `--[=[...]=]` のレベル対応長括弧ブロックコメント（`COMMENT`）、`[[...]]` / `[=[...]=]` の長括弧文字列（`LITERAL STRING`、レベル保持で複数行継続）、`'...'` / `"..."` の引用符文字列（`CHARACTER` / `STRING`、エスケープ・行末バックスラッシュ継続・`\z` 空白スキップ）、未閉文字列（`STRING EOL`）、16 進・小数・指数・16 進浮動小数の数値（`NUMBER`）、`instre1` / `instre2` / `type1`〜`type6` と `substyle1`〜`substyle4` のキーワードクラス（`INSTRUCTION WORD` / `FUNC1`〜`3` / `USER KEYWORDS 1`〜`8`）、`goto` や `::label::` のラベル（`LABEL`）、演算子（`OPERATOR`）、`$` 行頭プリプロセッサ（`PREPROCESSOR`）を色分けする。複数行状態は `LexState` の `in_long_bracket` / `in_block_comment` / `in_string` / `lua_string_ws` / `lua_doc_comment` に保持し、埋め込み切替時にリセットする。折りたたみは共通のインデント方式。同梱 lua 表に無い `STRING EOL` の既定色フォールバックは残差
    - Tcl は専用レクサー（`LexerKind::Tcl`）で上流 `LexTCL` に従い、`#` コメント（`COMMENT` / `COMMENT LINE` / `COMMENT BOX`、`##`・`#-` のボックス継続と末尾奇数バックスラッシュによる行継続、`#~` の `BLOCK COMMENT`、コメント行・ボックス・行中コメント内の `\#<数値文字>` による `prevSlash` の `NUMBER` 切替）、コマンド位置のキーワードクラス（`instre1` → `TCL KEYWORD`、`instre2` → `TK KEYWORD`、`type1` → `iTCL KEYWORD`、`type2` → `TK COMMAND`、`{expand}` / `{::expand}` の `type3` → `EXPAND`、`type4`〜`type7` → `USER1`〜`USER4`。先頭 `:` を無視した `::set` を含む）、`"..."` 引用符文字列（`IN QUOTE`、バックスラッシュエスケープ、複数行継続、引用符内の `[` / `]` / `$` は `OPERATOR`）、`{...}` / `[...]` / `(...)` の演算子、`$var` / `$arr(idx)` 変数（`SUBSTITUTION`。上流同様に `(` は直後の 1 文字をスキップし、`(` が行末のときは行末処理ごとスキップして `SUBSTITUTION` と `subParen` を次行へ引き継ぐ。`\#` 直後の数値文字による `NUMBER` 切替も再現）、`${...}` 波括弧置換（`SUB BRACE`、複数行継続。直後が `}` の `${}` は上流同様に閉じない）、数値（`NUMBER`、`-` 始まりと `#FF` 形式を含む）、先頭 `-` の修飾子（`MODIFIER`）、バックスラッシュ、演算子（`OPERATOR`）を色分けする。複数行状態は `LexState` の `tcl_line_state`（`TclLineState`）/ `tcl_sub_brace` / `tcl_command_expected` / `tcl_in_substitution` / `tcl_sub_paren` に保持し、埋め込み切替時にリセットする。折りたたみは共通のインデント方式。上流で到達しない `WORD IN QUOTE`（分類条件が状態を `IDENTIFIER` / `MODIFIER` に限定するため `IN_QUOTE` と一致しない）は残差
    - Erlang は専用レクサー（`LexerKind::Erlang`）で上流 `LexErlang` に従い、`%` 行コメント（`DEFAULT COMMENT`）、`%%` 関数コメント（`FUNCTION COMMENT`）・`%%%` モジュールコメント（`MODULE COMMENT`）と `type3` / `type4` ドキュメント語（`DOCUMENTATION HELPER IN COMMENT` / `DOCUMENTATION MACRO IN COMMENT`）、`"..."` 文字列（`STRING`、バックスラッシュエスケープ）、`$c` / `$\n` 等の文字（`CHARACTER`）、`'...'` 引用アトム（`ATOM QUOTED`）・`'...'` 内に `@` を含む引用ノード名（`NODE NAME QUOTED`）、`abc` アトム（`ATOM`）、`node@host` ノード名（`NODE NAME`）、`Var` / `_` 変数（`VARIABLE`）、`?MACRO` マクロ（`MACRO`）・`?'...'` 引用マクロ（`MACRO QUOTED`）、`#rec` レコード（`RECORD`）・`#'...'` 引用レコード（`RECORD QUOTED`）、数値（`NUMBER`、`16#FF` 等の基数付き・小数・指数。上流同様に符号直後の 1 桁指数は `UNKNOWN: ERROR`）、`instre1` / `instre2` キーワード（`RESERVED WORDS` / `BUILT-IN FUNCTIONS`）、`-define` 等のプリプロセッサ（`PREPROCESSOR`）と `-module` 等のモジュール属性（`MODULE ATTRIBUTES`）、`foo(` / `foo/1` の関数名（`FUNCTION NAME`）、`mod:` のモジュール名（`MODULE NAME`）、演算子（`OPERATORS`、単独の `+` / `-` は上流同様に既定色）を色分けする。複数行の文字列・引用アトム・引用マクロ・引用レコードは `LexState::erlang_quote` で次行へ持ち越し、未閉の単一引用符リテラルは上流同様に閉じるまで `UNKNOWN: ERROR` で出力して後続行で閉じた行を字句スタイルにする（二重引用符文字列は未閉でも `STRING` のまま継続する）。`UNKNOWN: ERROR` は不正な基数・`?`・`#` などに使う。`%%` / `%%%` コメントの `@...` 検出は上流の `Forward` によるスキップと終端文字非走査を再現する。`@` を複数含む引用アトム/ノード名は2個目の `@` で手前を `UNKNOWN: ERROR` として切り離して `@` の後ろから再解析し、`foo: bar` のコロン+空白は行末まで `UNKNOWN: ERROR` にし、`LexState::erlang_unknown_carry` で後続行の非空行も `Error` にする（`reset_embedded_code_state` でクリア）。モジュール名直後の文字を読み飛ばす上流挙動（`foo:bar@baz` / `foo:@bar` 等）とモジュール状態の残存も再現する。折りたたみは共通のインデント方式（後続行で閉じた単一引用符リテラルの前行トークンは遡って字句スタイルへ書き換えない）
    - VHDL は専用レクサー（`LexerKind::Vhdl`）で上流 `LexVHDL` に従い、`--` 行コメント（`COMMENT`）、`--!` 行コメント（`COMMENT LINE BANG`）、`/* ... */` ブロックコメント（`COMMENT BLOCK`、`LexState::vhdl_block_comment` で複数行保持）、`"..."` 文字列（`STRING`、`""` エスケープ、未終端は `STRING EOL`）、`'x'` 文字・属性 `'`（文字リテラルは `STRING`、属性名は `type1` の `ATTRIBUTE`）、数値（`NUMBER`、`16#FF#` 等の基数付き・小数・指数。上流同様に指数の符号で数値を分割し `1.0e-3` は `1.0e` / `-` / `3`）、大文字小文字無視のキーワードクラス（`instre1` `INSTRUCTION` / `instre2` `STD OPERATOR` / `type1` `ATTRIBUTE` / `type2` `STD FUNCTION` / `type3` `STD PACKAGE` / `type4` `STD TYPE` / `type5` `USER DEFINE`）、識別子（`IDENTIFIER`、`\...\` 拡張識別子を含む）、演算子（`OPERATOR`、1 文字ずつ。`<<...>>` 外部名と `?` は上流同様に演算子文字）を色分けする。折りたたみは共通のインデント方式
    - Verilog は専用レクサー（`LexerKind::Verilog`）で上流 `LexVerilog` に従い、`//` 行コメント（`COMMENT LINE`）・`//!` バングコメント（`COMMENT LINE BANG`）・`/* ... */` 複数行ブロックコメント（`COMMENT`）、`"..."` 文字列と `\"` / `\'` / `\\` エスケープ（`STRING`）、未終端文字列（`STRING EOL`、次行へ継続しない）、基数付き（`8'hFF` / `4'b1010` / `'d10` / `32'sh_FF`）・指数付き数値（`NUMBER`。上流同様に `.` と符号付き指数の符号で `NUMBER` を終了し、`3.14` は `3` と `.14`、`1e-3` は `1e` / `-` / `3`）、上流ワードリスト対応のキーワードクラス（`instre1` → `INSTRUCTION WORD`、`instre2` のシステムタスク `$display` 等 → `KEYWORD`、`type1` = keywords3 → `KEYWORD` フォールバック、`type2` = keywords4 → `USER`、コメント内の `type3` = keywords5 → `COMMENT WORD` 欠落のため `COMMENT` へフォールバック、`type4` = wordlist 5 `ppDefinitions` は初期マクロ定義として読込）、識別子（`IDENTIFIER`、`.` で分割しドット直後の語はキーワード判定を抑止、`\escaped` は空白まで）、演算子（`OPERATOR`、1 文字ずつ）、バックチックのコンパイラ指令（`` `define `` / `` `ifdef `` 等を `PREPROCESSOR`、`` `define `` の空白込み）、`` `protected ``〜`` `endprotected `` 区間、複数行 `(* ... *)` 属性（`Attribute`、同梱表に `ATTRIBUTE` が無いため既定色）を色分けする。上流 `LexVerilog` の `trackPreprocessor` / `updatePreprocessor` 相当として、`ifdef` / `ifndef` / `elsif` / `else` / `endif` のネストと `define`（引数付きマクロ・`\` 継続本体）・`undef`・`undefineall` を追跡し、非アクティブ区間のトークンは `INACTIVE`（`TokenKind::Inactive`、同梱表に WordsStyle が無いため既定色）へ置き換える。レクサープロパティは `verilog_track_preprocessor` / `verilog_update_preprocessor`（既定 true = 従来の常時追跡を維持。上流既定は false）/ `verilog_port_styling`（既定 false。`input` / `output` / `inout` と `.` 後のポート接続を `INPUT` / `OUTPUT` / `INOUT` / `PORT CONNECT` 相当のトークンにし、`;` または `.` まで状態を持続）/ `verilog_allupper_keywords`（既定 false。全大文字識別子を `type2` の `USER` へ分類）として `config.json` / `config.xml` / 設定 UI に配線する。複数行状態は `LexState`（`in_block_comment` / `verilog_attribute` / `verilog_protected` / `verilog_after_dot` / `verilog_pp_state` / `verilog_pp_continuation` / `verilog_port_style`）に保持し、埋め込み切替時にリセットする。折りたたみは共通のインデント方式（折りたたみ用レクサープロパティ `lexer.verilog.fold.preprocessor.else` 等は読み込まない）。プリプロセッサ追跡・更新の既定値は上流と異なり true、`define` は `\` 継続行の本体を連結する（上流は 1 行のみ）、`STRING EOL` / `ATTRIBUTE` / `INACTIVE` / `INPUT` / `OUTPUT` / `INOUT` / `PORT CONNECT` / `COMMENT WORD` の専用 WordsStyle が同梱表に無いため既存スタイルまたは既定色へフォールバックする
    - SQL は専用レクサー（`LexerKind::Sql`）で上流 `LexSQL` に従い、`--` 行コメント（`COMMENT LINE`）、`#` 行コメント（常時有効の独自拡張。上流 `lexer.sql.numbersign.comment` は既定 false だが本移植は `#` から行末までを `CommentLine` として色分けする）、`/* ... */` ブロックコメント（`COMMENT`、非ネスト）、`/**` / `/*!` ドキュメントコメント（`COMMENT DOC`）と内部の Doxygen/PLDoc キーワード（`CommentDocKeyword` → `COMMENT DOC KEYWORD` 欠落時は `COMMENT DOC` へフォールバック、未知・不正は `CommentDocKeywordError` → `COMMENT DOC`）、SQL*Plus コマンド（`SqlPlus` / `SqlPlusPrompt` / `SqlPlusComment` → 同梱表に専用スタイルが無いため `KEYWORD` / `STRING` / `COMMENT LINE` へフォールバック。`type2` と組み込み既定語彙（`a~ppend` / `pro~mpt` / `rem~ark` 等）を `~` 省略記法対応で照合し、`prompt` は行末まで `SQLPLUS PROMPT`、`remark` は行末まで `SQLPLUS COMMENT`）、単一引用符文字列（`STRING2`、`''` エスケープ・`sql_backslash_escape` のバックスラッシュエスケープ・複数行）、二重引用符文字列（`STRING`、`""` エスケープ・複数行）、バッククォート/角括弧の引用識別子（`QuotedIdentifier`、` `` ` / `]]` エスケープ・複数行。同梱表に `QUOTED IDENTIFIER` が無いため `STRING` へフォールバック）、Oracle `q'[...]'` クォート演算子（`QOperator` / `Q OPERATOR`、対応閉じ記号・複数行）、ドル引用文字列（`STRING`、複数行）、数値（`NUMBER`、整数・小数・指数・符号・`0x`/`0b`）、大文字小文字無視の `instre1` / `instre2` / `type1`（ドキュメントコメント内のみ）/ `type2` / `type3` キーワード（`Keyword` → `KEYWORD`、`Keyword2` → `USER1`、`Type3` → `KEYWORD2`）、ドット付き識別子（常時有効の独自拡張 `lexer.sql.allow.dotted.word`。`.` を含む語を1トークンにしてキーワード照合する）、1 文字ずつの演算子（`OPERATOR`）を色分けする。複数行状態は `LexState::sql_line_state`（`SqlLineState`）に保持し、埋め込み切替時にリセットする。`@var` / `:var` は上流 LexSQL に専用ルールが無いため変数トークンにせず（`:` は演算子、`@` は既定色）、`q'...'` 以外の変数色分けは未対応（折りたたみは共通のインデント方式）
    - Markdown は専用レクサー（`LexerKind::Markdown`）で上流 `LexMarkdown` を参考に拡張し、ATX 見出し（`#`〜`######`）と直前が内容行の Setext 見出し下線（`===` / `---`）（`Keyword`）、強調 `*` / `_`（`Operator`）、取り消し線 `~~...~~`（`MarkdownStrikeout`）、インラインコード（`String`、複数バッククォート対応）、フェンスコードブロック（`` ``` `` / `~~~` の開始・終了・本文 → `MarkdownCodeBlock`、言語情報 → `MarkdownFenceInfo`、`LexState::markdown_fence` で複数行保持。入れ子のブロック引用内フェンスは引用深さぶんの `>` を `MarkdownQuote` として分離し残りをコード化し、引用空行 `>` では維持、マーカー不足・引用外で終了、閉じフェンスは文字一致・長さ・コンテナ/リスト内容列基準の最大 3 カラムインデントを判定（引用内リスト配下のフェンスとリストマーカー直後のフェンスも対応））、ブロック引用 `>`（`MarkdownQuote`。`>` の後に 0〜1 スペース/タブ、連続する `>` の間は最大 3 カラムの空白/タブ（4 カラムタブ停止）を許容する共通パーサで入れ子の深さを解析（カラムを増分計算して1パス）し、引用内容のカラム計算・引用内リスト/フェンス/インデントコード/見出し/空行処理へ反映。段落の遅延継続は先行空白のカラム幅が 3 以下かつブロック開始でない場合のみ維持し、先頭タブを含む 4 カラム以上の空白では引用を終了させない）、箇条書き/番号付きリスト（`MarkdownUlistMarker` / `MarkdownOlistMarker`、`#.` も番号付きとして扱う）、水平線（`MarkdownHrule`）、リンク `[text](url)` / 画像 `![alt](src)` / 参照リンク `[text][ref]`・`[id]: url` / 自動リンク `<https://...>`・`<user@host>`（`MarkdownLink`）、HTML コメント（複数行を `LexState::markdown_html_comment` で保持し、コメントのみの行は段落内容に数えない）と HTML タグ（`Tag` / `TagEnd` / `Attribute` / `String` / `Char` / `Operator`、`<!DOCTYPE>` 等は `Directive`。開きタグの属性走査中・引用符内の値は `LexState::markdown_html_tag` で複数行保持し、引用符内の `>` では閉じない）、4 スペース/タブ（4 カラム展開）のインデントコードブロック（`MarkdownCodeBlock`、`LexState::markdown_indented_code` で継続行・内部空行を保持し、`LexState::markdown_block_state` で追跡するブロック境界と段落非継続の CommonMark 規則、ネスト対応のリスト内容インデント `LexState::markdown_list_indent` / `LexState::markdown_list_indent_stack`、引用内の相対インデント `LexState::markdown_quote_depth` / `LexState::markdown_quote_list_indent` / `LexState::markdown_quote_list_indent_stack` を考慮。`> - item` / `> 1. item` の引用内リストとその継続行、引用内インデントコードに対応）、バックスラッシュエスケープ（`MarkdownEscape`）を色分けする。同梱 `stylers.model.xml` に `markdown` 表が無いため、`TokenKind::style_names()` は `CODE BLOCK` / `BLOCK QUOTE` / `ULIST ITEM` / `OLIST ITEM` / `HRULE` / `LINK` / `STRIKEOUT` 等の上流スタイル名候補と既存名フォールバックを持ち、エディター・印刷 PDF・Markdown プレビューのコードフェンスで共通の内蔵フォールバック色（`npp-ui::markdown_preview::fallback_token_color`）で描画する。複数行状態は `LexState`（`markdown_fence` / `markdown_indented_code` / `markdown_html_tag` / `markdown_html_comment` / `markdown_prev_content` / `markdown_prev_paragraph` / `markdown_block_state` / `markdown_quote_depth` / `markdown_quote_list_indent` / `markdown_quote_list_indent_stack` / `markdown_list_indent` / `markdown_list_indent_stack`）に保持し、埋め込み切替時にリセットする。上流 LexMarkdown に fold パスは無く、折りたたみは共通のインデント方式
    - HTML/XML の `=` は LexHTML の `SCE_H_OTHER`（styleID 8）相当だが、`stylers.model.xml` の html/xml に styleID 8 の WordsStyle が無いため Notepad++ 同様に既定色（トークンは `Operator`）になる
  - 描画（`npp-ui`）
    - `editor_view` で可視行のみをトークン化し、`stylers.model.xml` の前景色（および bold / italic）で `TextRun` を構築して描画
    - 行頭 lexer 状態を `LexCache` にキャッシュ。`EditorState::version()` と `change_line()` を使い、編集時は変更行以降のみ再レキシング（ファイル全体の再レキシングを回避）。行数が変わる編集では前回文書行数を保存して照合し、行番号のずれた旧状態を再利用せず残り全行を再トークン化する
    - 現在行ハイライト・検索結果ハイライトと共存（背景クアッドを先に、テキストを後に描画）
  - `stylers.model.xml` の `fontName` / `fontSize` を適用（空の場合は設定のグローバルフォント。行の高さもフォントサイズに追従）
  - User Defined Language（UDL）: `~/.config/notepadpp-rs/userDefineLang.xml` と `~/.config/notepadpp-rs/udl/*.xml` を読み込み、拡張子が一致する文書に UDL のキーワード（Keywords1〜8）・コメント・スタイル・大文字小文字無視を適用（`npp-core::udl`、`Lexer::for_udl`、`LexerStyle::from_udl`）。Operators1/Operators2（`<Keywords name="Operators">` 含む最長一致）、Numbers（上流 LexUser の `IsNumber` 相当: prefix1/2・negativePrefix・extras1/2・suffix1/2・range・小数・指数・境界）と `<Global decimalSeparator>`、Delimiters（`00`〜`23` の 8 グループ、エスケープ・`((EOL))` や `((EOL \`))` の複合グループ・複数行継続・空行を挟む EOL escape スキップと行末 open/close の重なり、`<WordsStyle>` の `nesting` マスクに従うデリミタ/コメントの入れ子と、デリミタ/コメント内のキーワード・演算子・数値の再帰判定）、`<Prefix KeywordsN="yes">` のキーワード前方一致、複数部キーワード（`"else if"`/`'else if'` 引用句・`\v`/`\b` エスケープ・実 VT/BS を Keywords1〜8 の各スタイルへ最長一致、`\v` は行をまたいで `LexState` に途中状態を保持して継続し入れ子フレーム/デリミタ/コメント状態を維持、`reset_embedded_code_state` でクリア、上流 `fwEndVectors` 相当の後続境界（空白または Operators1/コメントマーカー/デリミタ終了トークン）、大文字小文字無視、Prefix の次語境界と `\v` 次行語）、`<Global forcePureLC>` の行コメント開始条件（0=任意/1=行頭/2=空白・タブのみの後）をレクサーとスタイル解決へ反映する。`forcePureLC` の値と属性の有無、複数部キーワードの XML 表現は書き戻しでも保持する。UDL XML のインポート/エクスポートと既存 UDL の編集・リネームにも対応し、未モデル要素・属性（旧形式および上流形式として解釈されない 01/04 等の Raw コメントマーカー・未知属性・`darkModeTheme`・フォルダー/折りたたみ用リスト等）は編集・保存・書き戻しでも保持。旧配置 `<Settings><Keywords name="Comments">` は読み込んで `<KeywordLists>` の正規位置へ一本化し、複数コメントマーカーは原文を保持しつつモデル化し、上流形式の 01/02 は全件リストとして保持・編集可能、未解決の `&foo;` 参照は専用の内部表現と実在 PUA/数値参照由来 PUA のエスケープで衝突せず二重エスケープせず保持し（公開アクセサ・getter/setter・編集フォームでは未解決参照を `&foo;`、実在 PUA をそのまま対称に扱い、保存しても相互に変質させない）、XML 1.0 で禁止された制御文字の数値参照・不正な文字/エンティティ参照・DOCTYPE・コメント/PI/宣言・開始/終了タグや属性名内の禁止制御文字は strict パースで拒否し、モデル化フィールドの保存時は禁止制御文字を出力しない（lenient 読み込みで保持した未モデル raw XML は原文どおり保持する）、空にしたキーワードクラスは未モデル属性も整合して除去する（元から空のクラスは要素スロットと属性を保持）。コメントの canonical/legacy 判定は `<UserLang>` 定義ごとに独立し、上流形式の `01`/`02` は `comment_line_continue` / `comment_line_close`（追加分は `_extras`）として全件モデル化し、旧形式の `02`/`03` はブロックコメント開始/終了として解釈し、それ以外の 01/04 等は Raw マーカーとして保持する。モデルのコメント値が `None` の種類は同種マーカーを全件省略（旧形式および上流形式以外の Raw マーカーは保持）して再パースで復活させず、既存 `<KeywordLists>` レイアウトへ解析後に追加したモデル化リスト（Operators1/2・Numbers 各リスト・Delimiters）は値が非空なら書き出す。UDL マネージャの編集フォームは名前・拡張子・Keywords1〜8・コメント・大文字小文字に加え、Operators1/2・Numbers（prefix1/2・extras1/2・suffix1/2・range・decimalSeparator）・Delimiters（グループ形式 `N: open | escape | close`、`,` でエントリ区切り・`+` で同一エントリ内の代替候補を表現し、エントリ別 `EOL` と未変更グループの元 XML エントリを保持、`((` 始まりや `))` を含むトークンも引用・XML グループ内引用で保存・ラウンドトリップ可能（空白入りトークンは不可））・Prefix（Keywords1..8）も読み込み・編集・保存でき、Keywords2〜8 は空白区切りの単語として編集し（引用句 `"else if"` / `'else if'` を 1 トークンとして複数部キーワードに対応、実 VT/BS は `\v`/`\b` へ正規化して表示・受理、空欄でクリア、重複単語・制御文字など不正値は保存せず検証エラー表示）、未変更クラスの原文・属性は保持する
  - 残差（持ち越し）
    - Lexilla の完全移植ではなく行単位トークナイザ（M14 で正規表現リテラル・複雑な字句・埋め込み言語・ヒアドキュメント等、M39 で CSS/HTML/XML・YAML/JSON/TOML/Makefile/Props/INI/Batch/CMake/PowerShell/Diff 専用レクサー・bash 文字列/heredoc 内補間・Perl 複数行 quote-like 等を拡充済み。YAML は行単位 `tokenize_line` ではブロック行頭の複数行フローシーケンスを先読みできず、開始行・途中行の要素が閉じ行で `:` 無しと分かるまで `IDENTIFIER` になり得る（エディタ・Markdown プレビュー・印刷は `tokenize_line_with_lookahead` で最大 256 行先読みしてキー/値を判定）、YAML スタイル表に OPERATOR / STRING が無いためコレクション記号とプレーンスカラーは実表では既定色になる、Diff の styles 7〜11 の専用色分けは未対応のため既存スタイルへフォールバックする。VB は `STRING EOL` および `keywords2`〜`keywords4` の専用 WordsStyle（同梱表では語彙が空で専用 WordsStyle が無いため `WORD` へフォールバック）が未対応。LaTeX は先読み非対応の行単位 `tokenize_line` を直接使う呼び出しではコマンド行末越しの任意引数先読みと継続行不成立時の開始行ロールバックが行われない（エディタ・Markdown プレビュー・印刷は `tokenize_line_with_lookahead` を使用）。MATLAB は Octave モードが `matlab` 言語のグローバル切替として上流 `ColouriseOctaveDoc` 相当の差分を実装済みだが、独立言語ではなく Octave 専用キーワード表・スタイル表は持たない。上流 line state の 8 ビット折り返しレベルは再現せず i32 で保持、未終端文字列は上流同様にエラー専用スタイルを持たない。Fortran は `STRING EOL` の専用 WordsStyle が未対応で既存スタイルへフォールバックする。Lua は `STRING EOL` の専用 WordsStyle が未対応で既存スタイルへフォールバックする。上流で到達しない `WORD IN QUOTE` は出力せず（`subParen` は `(` が行末のとき次行へ引き継ぎ、コメント内の `prevSlash` による `\#<数値文字>` の `NUMBER` 切替は再現済み）。Verilog は折りたたみ用レクサープロパティ（`lexer.verilog.fold.preprocessor.else` 等）を読み込まず（プリプロセッサ追跡・更新・ポートスタイリング・全大文字キーワードの切替と初期定義 wordlist 5 は対応済みだが、追跡・更新の既定値は従来動作維持のため上流既定 false と異なり true、`STRING EOL` / `ATTRIBUTE` / `INACTIVE` / `INPUT` / `OUTPUT` / `INOUT` / `PORT CONNECT` / `COMMENT WORD` の専用 WordsStyle が同梱表に無いため既存スタイルまたは既定色へフォールバックする）。SQL は SQL*Plus キーワード、Doxygen コメント内キーワード、`#` コメント、ドット付き識別子に対応済み（`#` コメントとドット付き識別子は上流オプションを常時有効にした独自拡張、`type1`/`type2` と SQLPLUS/COMMENT DOC KEYWORD 等の専用 WordsStyle が同梱モデルに無いため組み込み語彙と既存スタイルへのフォールバックで色分けする）。Erlang は `@` 複数ノード名・`foo: bar` の `UNKNOWN` 化を再現済みで、残差は `foo: bar` の `UNKNOWN` が上流のように後続行へ続かない点と未閉引用リテラルを字句スタイルで出力して `erlang_quote` を持ち越す点。PowerShell は `#region` / `#endregion` を通常の `#` コメント（`COMMENT`）として扱う（上流の region は折りたたみパスのみ）。Markdown は `stylers.model.xml` に専用表が無いため内蔵フォールバック色で色分けする（上流 LexMarkdown に fold パスは無い）。言語別の演算子・型の細かな色分け等は上流に劣る。折りたたみは言語別 fold パスを移植しない意図的な差分で全言語共通のインデント方式（`docs/upstream-deviations.md`「折りたたみ（fold）方針」参照））

- エディタ UI 拡張（M5〜M7）
  - 設定ダイアログ（`preferenceDlg.cpp` 相当、Ctrl+, / メニュー「Settings」）
    - タブ幅・スペース・自動インデント・Backspace アンインデント・行番号表示・現在行ハイライト・自動補完・折り返し・フォント・既定 EOL / 文字コード / 言語・エンコーディング検出・自動保存（間隔）・セッション記憶・最近使ったファイル数・既定ディレクトリを編集し `npp-core::config` へ保存
    - Apply で開いている全タブへ反映（`EditorView` の行番号表示切替を含む）
    - テーマ切替（Display → Theme）: ライト・ダーク・システム追従。UI 全体とエディタの構文色をダーク用パレットへ切り替え、`config.json` の `theme` に保存（`Config::to_xml` は `config.xml` の `<GUIConfig name="DarkMode">` へ相互変換）
    - スペルチェック（Settings → Spell check）: 誤った単語に赤い下線を表示し、右クリックのコンテキストメニューに修正候補を表示。内蔵の英語基本辞書に加え、`~/.config/notepadpp-rs/spell/*.dic` / `spell.txt` と `/usr/share/dict/words`・Hunspell `en_US.dic` を読み込む。`.dic` と同じ場所に `.aff` があれば、その `SFX`/`PFX` 規則で活用形（`play`→`played`、`try`→`tried` 等）を展開する
    - 右端マージン線（Display → Edge column）: 指定した桁に縦線を表示（桁数 × 実測スペース幅で算出しフォント/ズーム変更に追従。既定 0 で無効、任意の桁数を指定可能）
    - 最終行以降スクロール（Display → Scroll beyond last line）: 編集領域の最終行より下方向へ余裕をもってスクロール
    - 複数行タブ（Display → Multi-line tab bar）: タブ数が多いときにタブバーを複数行に折り返す。オフ時は 1 行に収めスクロール
    - 空白・行末の表示（View → Show Whitespace / Show End of Line）: スペース・タブを可視記号（·/→）で、行末を ¶ で表示
    - スムーズフォント（Settings → Editing）: 有効時は GPUI のサブピクセル描画（`TextRenderingMode::Subpixel`）を要求（Linux では GPU の dual-source blending 対応や Opaque ウィンドウが必要で、未対応時はグレースケール描画のまま）
    - 仮想空白（Settings → Editing）: 行末を越えるキャレット・選択・Alt+ドラッグの矩形選択を仮想列で保持し、マルチキャレットでは各副キャレットが独立した仮想列を持つ。入力・IME 置換・貼り付け・Delete 時は必要な空白を文書へ実体化し（文末 Delete は空白のみ実体化）、Backspace は仮想列を1ずつ減らしてから前の文字を削除する。左右/上下移動・クリック・コピー/カット・横スクロール追従にも対応
    - 折り返しマーカー（Display → Show wrap marker）: 折り返し行の先頭にマーカーを表示（予約）
    - ハイライト対応言語: 97 言語中 85 言語（`langs.model.xml` から自動判定）にハイライトを提供。C 系（CLike）・Python・Hash（`#`）・Markup（HTML/XML）・CSS・Markdown の汎用トークナイザと、YAML/TOML/各プログラミング言語の専用レクサーでカバー。`crates/npp-core/src/lexer/langs/mod.rs` で言語ごとの上書きルールを管理し、Lexilla 互換のための拡張ポイントを整備。専用トークナイザは `crates/npp-core/src/lexer/langs/` 配下の言語別モジュール（`yaml.rs`・`json.rs`・`toml.rs`・`makefile.rs`・`sql.rs` 等）、テストは `langs/tests/` に分割
    - プラグイン: 7 種類の内蔵プラグイン（Whitespace / Sort / Case / Line Tools / Statistics / Encode-Decode / Join-Split）を Plugins メニューから実行可能。`PluginContext` に選択範囲（selection）を渡すため、選択テキストのみを変換するプラグインも動作。動的プラグインは `plugins/` ディレクトリの `.so`/`.dylib`/`.dll` から読み込み（C ABI 経由）
    - 設定項目は `Config` 構造体に記録し、`config.json` で永続化、`Config::to_xml` は上流 `config.xml` の `<GUIConfig name="Edge" column="80">` へ相互変換
    - フォント選択: フォント欄の ▾ ボタンでインストール済みフォントを一覧表示し、各フォント名をその書体でプレビュー。選択でエディタへ反映
    - 括弧の自動補完（Settings → Auto-close brackets）: 有効時は開き括弧の入力で閉じ括弧を自動挿入、閉じ括弧の入力でスキップ。既定オン
    - ユーザー定義言語（UDL）マネージャ（Language メニュー「Define your language…」）: 読み込み済み UDL の一覧・削除、新規 UDL（名前・拡張子・Keywords1〜8・行/ブロックコメント・大文字小文字無視・Operators1/2・Numbers・Delimiters・Prefix）の作成、既存 UDL の選択編集（名前変更・拡張子・Keywords1〜8 の更新に加え Operators1/2・Numbers 各リスト・decimalSeparator・Delimiters グループ・Prefix フラグを編集し、Keywords2〜8 は引用句 `"else if"` / `'else if'` を 1 トークンとして複数部キーワードに対応し実 VT/BS を `\v`/`\b` へ正規化、重複単語や制御文字などの不正値は保存せずエラー表示。空欄はクリアとして扱い、未変更クラスの原文・属性は保持）。`userDefineLang.xml` の定義は同ファイル内で更新し、`udl/<name>.xml` の定義はリネーム時に `udl/<新名>.xml` へ移動。重複名は拒否し、モードを変更した既存の名前/拡張子なしは保存時にエラー）、UDL XML のインポート（`parse_strict` が不正 XML・ルート前後の非空白テキスト・重複/未引用属性・名前衝突・拡張子なしを拒否し全件検証後に一括反映）とエクスポート（保存先はユーザー選択のパスへそのまま書き、既定ファイル名はサニタイズした単一コンポーネント）。未モデルの XML 要素・属性・コメントマーカー・未知の子要素は読み込み時に保持し、既知フィールド編集後も書き戻しに残す（`UserLang` 内は編集・リネーム・エクスポート/インポートで保持、XML 宣言・ルート属性・`<LexerType>` 等のルート直下の外部要素は `userDefineLang.xml` / `udl/*.xml` のその場更新・削除・リネームで保持）。旧配置 `<Settings><Keywords name="Comments">` も読み込んで保存時は `<KeywordLists>` へ一本化し、複数コメントマーカーはモデルで全件保持し、01/02 は全件リストとして編集可能、未解決の `&foo;` 参照は二重エスケープせず保持、空にしたキーワードクラスは要素スロットと未モデル属性も整合して除去する。Operators/Numbers/Delimiters と `<Prefix>` は XML から解釈してレクサー・スタイルへ反映し、モデル化済みフィールドの編集は UI フォームから行い書き戻しへ反映する（`UdlVocabularyForm::from_def` / `apply_to`、入力形式は空白区切りトークン・`N: open | escape | close` の `;` 区切りグループ（`,` エントリ区切り・`+` 候補区切り・エントリ別 `EOL`）・`Keywords1..8` で、空欄はクリア）。`~/.config/notepadpp-rs/udl/<name>.xml` に保存し、全タブへ即時反映
    - 文書統計（Tools メニュー「Document Statistics…」）: 行数・単語数・文字数・段落数・選択範囲を表示
    - 変更履歴ナビゲーション（Search メニュー / Alt+↓・Alt+↑）: 保存以降に変更した行へ前後移動、履歴をクリア
  - 分割ビュー（`ScintillaCtrls.cpp` 相当、Ctrl+\）
    - 2 ペイン表示。クリックしたペインが操作対象になり、ペインごとに独立したアクティブタブ・スクロール・キャレットを保持
  - 関数リスト / アウトライン（`functionList` 相当、Ctrl+Shift+O）
    - `npp-core::outline` が言語別ルールで関数・クラス・見出しを抽出（C 系 / JS・TS / Python / Rust / Go / Ruby / Perl / Lua / SQL / Pascal / Tcl / VB / Batch / INI / TeX / Shell / Markdown）
    - `version` / `language` でキャッシュし、クリックで該当行へ移動。`uniform_list` による仮想化リストで、行数の多いファイルでも表示中の項目だけを描画
  - ドキュメントマップ（Ctrl+Shift+M / View メニュー）: 代表行のテキストを縮小描画（160 バケット、4px）し、クリックでその行へジャンプ。表示中の範囲をインジケータで表示
  - Markdown プレビュー（View メニュー / Alt+P）: `pulldown-cmark` で CommonMark / GFM を解析し、左右分割ペインに描画（見出し・段落・太字 / 斜体 / 取り消し線・インラインコード・コードブロック（言語ラベル付き・言語別シンタックスハイライト）・引用・箇条書き（番号付き / タスクリスト / ネスト）・テーブル・水平線・リンク・画像実表示（ローカル画像はクリックでモーダル拡大表示。拡大表示中はドラッグでパン（4px 超でパン確定）、ホイールでカーソル基準ズーム、Ctrl+= / Ctrl+- で中央基準ズーム（25%〜800% クランプ）、Ctrl+0 で等倍フィットへリセット。再クリック/背景クリック/Esc で解除、パン直後のクリックでは閉じない。拡大表示中の編集入力は背面エディタへ届かず、文書切替・再読込・編集による再レンダリングでズーム/パン状態をリセット。リンク付き画像は文書内アンカーまたは安全な URL ならリンク優先）・インライン/ディスプレイ数式）。文書内アンカーリンク（`[text](#heading)`）は外部ブラウザへ渡さず、GitHub 互換に近いスラッグ（小文字化・記号除去・空白→`-`・重複は `-1`, `-2`・URL エンコード対応・引用/リスト内の見出しも対象）で該当見出しへプレビュー内をスクロールし、見出し末尾の明示 ID 属性 `{#custom-id}`（前後の空白許容）は表示テキストから属性部分を除いて描画し、正規化（パーセントデコード・小文字化・空白→`-`、Unicode/記号保持）した明示 ID を自動スラッグより優先してアンカー ID に使用する（明示 ID の無い見出しは従来の自動スラッグ。明示 ID は自動スラッグより先に予約し、同一明示 ID の重複は最初の見出しを採用して後続は自動スラッグへフォールバック、空 ID・不正記法 `{#}` は無視。見出し内の数式・リンク・画像とも共存）、見出し先頭を可視領域上部へ寄せる（文書切替・再読込・プレビュー OFF で位置リセット、同一文書内の編集では位置を保持）。`#` の無い相対リンクや `javascript:` / `file:` 等の未対応 URL は開かず、http/https/mailto/ftp のみ OS で開く。画像は文書ディレクトリ配下のローカルファイル（相対・絶対パス、`%XX` デコード対応）と `data:` URI 画像（base64 / パーセントエンコード、PNG/JPEG/GIF/WebP/SVG/BMP/TIFF/ICO/PNM、デコード後 8 MiB 上限、一時ファイルなしでメモリ上から描画・デコード結果は上限付きメモリキャッシュで再利用、フォールバック表示は URI 全文を出さない短縮ラベル、SVG はスクリプトを実行しない）を表示し、未知 MIME・不正/空/過大な data URI・ディレクトリ外・リモート URL・未対応スキーム・失敗時は代替テキスト（リモート画像は取得しない）。数式は `$...$` / `$$...$$` を `latex-rust`（STIX Two Math 同梱 OFL-1.1、dvipsnames LPPL-1.3c、通知は `THIRD-PARTY.md`）の SVG で描画し、見出し内のインライン数式は見出しの文字サイズに追従した SVG（サイズ別キャッシュ）へ拡大する。数式内の単純なマクロ定義（`\newcommand`/`\renewcommand`/`\providecommand`（`*` 付きを含む）の引数なし・`[n]` の必須引数・`[n][default]` の省略可能引数付き、`\def`/`\gdef` の引数なし・`#1`〜`#9` 引数・区切り文字付き引数・先頭区切り・制御記号（`\,` 等）を含む区切り付き引数、`\let` によるマクロ別名（`\let\alias=\target` / `\let\alias\target`、定義済みマクロは定義をコピーし未定義ターゲットは制御語のまま残す。制御記号ターゲット `\let\alias=\%` 等と `=` 付き1文字ターゲット `\let\plus=+` はリテラル別名）、`\newenvironment`/`\renewenvironment{name}[n][default]{begin}{end}` の簡易環境展開（共通解析で既存環境を上書きし未定義への `\renewenvironment` は定義、`\begin{name}`/`\end{name}` を本体へ展開、`[n]` 必須引数と `[n][default]` 省略可能引数は `\newcommand` と共通規則、begin 本体で引数参照、同名ネスト対応、end 本体は引数なし））は文書内の数式を順に解析して同一文書のインライン/ディスプレイ数式間で共有し、定義自体を除いて本文へ展開してから既存の前処理へ渡す（`[n][default]` は呼び出し側の `[opt]` 省略時に default を使い、`[]` のネストとエスケープを扱う。`\def`/`\gdef`/`\edef`/`\xdef` の区切り引数は波括弧のネストとエスケープを考慮して分割する（`\edef`/`\xdef` は定義時に既知のマクロを既存の展開器・上限で本文へ展開してから保存し、未定義マクロは保持、再帰・上限超過・不正形はコード表示へフォールバック）。`%` コメントは TeX 同様に除去し `\%` は保持。未定義マクロはそのまま、再帰・相互参照・展開深さ/回数/出力長/引数長の上限超過、`\edef`/`\xdef` の定義時展開失敗・制御語や空白制御記号を含む区切り・カテゴリコード依存のパラメータテキスト・未対応の `\let` ターゲット・不正/未終端の引数・未終端/対応しない環境は無限ループせずコード表示へフォールバック）。`latex-rust` が解析できないよく使う構文は描画前に安全な前処理で正規化し（`\bm`→`\boldsymbol`、`\textnormal`/`\textup`/`\textmd`→`\text`、`align*`/`gather*`/`gathered`/`equation*`/`multline*`/`cases*`/`dcases`/`eqnarray*` 等の環境名、`alignat`/`alignat*`/`alignedat`/`alignedat*`→`align`/`aligned`（列数引数を消費）、`rcases`/`rcases*`/`drcases`→`cases`、`smallmatrix`/`psmallmatrix`/`bsmallmatrix`/`Bsmallmatrix`/`vsmallmatrix`/`Vsmallmatrix`→対応する行列環境、`array`/`aligned`/`alignedat`/`gathered` の位置指定 `[t]`/`[b]`/`[c]` 除去（不正・未対応の位置指定はフォールバック）、`array` プリアンブルの `@{}`/`!{}`/`>{}`/`<{}` 除去・`p{}`/`m{}`/`b{}`→`l`/`c`・`*{n}{spec}` 展開（上限付き）、`\\[4pt]`/`\\*` の行間・改ページ指定、`\lbrace`/`\rbrace`/`\lbrack`/`\rbrack`/`\lparen`/`\rparen`、`\middle`、`\mathrel` 等のクラス指定の外側ラップ、`\thinspace`〜`\enspace`、`\argmax`/`\argmin`/`\bmod`、`\pmod`/`\pod`（`{...}` 引数または単一トークン引数。引数なし・空・不正・未終端はフォールバック）、`\degree`、`\operatorname*`、`~`、`\overparen`/`\wideparen`→`\overset{\frown}{...}`・`\underparen`→`\underset{\smile}{...}`・`\overbracket`/`\underbracket`→`\overbrace`/`\underbrace`、`\xRightarrow`/`\xLeftarrow`/`\xleftrightarrow`/`\xLeftrightarrow`/`\xmapsto` 等の拡張矢印→`\overset`/`\underset` と矢印記号、`\href{url}{text}`→`{text}`（URL は破棄）、`\url{...}`→`\text{...}`（`_`/`^`/`&`/`$`/`%`/`#`/`~` はバックスラッシュエスケープし `\` は `\\`）、`\eqref{key}`→`(\text{key})`、`\textcolor{...}`/`\color{...}` の CSS 色名→`[HTML]{rrggbb}`（基本 8 色・dvipsnames は大文字小文字を区別して優先し、その後 CSS 色名を ASCII 大文字小文字を無視して照合。`[named]` 明示時も同じ）、`\text{...}` 内のトップレベル `$...$`→隣接する `\text{...}` と数式グループへ分割等）、既に対応する `\text`/`\textrm`/`\mathbf`/`\operatorname`/`\displaystyle`/`\dfrac`/`\tfrac`/`\binom`/`aligned`/`cases`/`\,` `\;` `\!` は変換しない。空・不正・前処理後も未対応の構文や SVG 生成失敗はコード表示へフォールバック。残差は `\edef`/`\xdef` の高度な TeX 展開順序や保護トークン（`\noexpand` 等）・カテゴリコード依存の展開、制御語・空白制御記号を含む `\def`/`\gdef` 区切り、カテゴリコード依存のパラメータテキスト、`\let` の非制御語エイリアスや未対応ターゲット（意味コピーではなくリテラル別名のみ）、`\newenvironment`/`\renewenvironment` の高度な構文（`*` 付き・end 本体の引数参照・同名以外の環境境界の解釈を要する入れ子・名前に使える文字の制限）等（安全にコード表示へフォールバック）、一覧外の環境・プリアンブル記法・位置指定、一覧外の拡張矢印、`\overparen`/`\underbracket` の近似表示（伸縮する括弧ではなく `\overset{\frown}`/`\underbrace` 相当）、`\href` のリンク機能（URL は破棄してテキストのみ表示）、`\eqref` の参照番号解決（ラベル文字列を `(key)` として表示）、STIX Two Math にグリフの無い `\text{...}`（CJK 等）と `\text{...}` 内の `$...$` のうちトップレベル以外（入れ子の波括弧内や `\text` の入れ子内）・`$$...$$`・空の `$ $`・閉じ `$` の無いもの（安全にフォールバック）、`\text{...}` のグループ内容は前処理せずそのままコピーするため `\text{...}` 内の `\textcolor`/`\color`（CSS 色名）・`\pmod`/`\pod` 等の正規化対象コマンドは未対応（`$...$` 分割時のテキスト部分も同様に生のまま保持）、`\colorbox`/`\fcolorbox` の CSS 色名や `transparent`、`\pmod`/`\pod` の空引数・`{...}` と単一トークン以外の引数・不正・未終端。段落・見出し・リスト・テーブル・引用でテキスト・インラインコード・インライン数式・画像が同じ行に混在する場合は、数式 SVG のレイアウト寸法（ベースラインと深さ）、テキスト行高、GPUI テキストシステムで実測シェイピングしたテキストの ascent/descent から各要素の下マージンを計算し、`items_end` で共通ベースラインへ揃える（ハード改行 `\n` を含むテキストは GPUI のテキストシステムで明示行ごとにシェイピングし、行ボックス高を集計した高さと最終行の実測 ascent/descent から最終行ベースラインを算出。折り返しで増える行数は描画幅が未確定のため高さへ計上しない。テキストシステム未接続時は代表的な font 比率で単一行近似。画像は下端をテキストベースラインに合わせて上下 4px の余白を保持、本文 14px の行高は 20px）。コードブロックはエディタのレクサーとスタイル（ユーザー上書き含む。スタイル定義の無い言語は内蔵フォールバック色、明示的な背景色も反映）を再利用
  - ズーム（View メニュー / Ctrl+=・Ctrl+-・Ctrl+0 / Ctrl+ホイール）: エディタのフォントと行高を 40%〜400% で拡大縮小。Markdown 拡大画像ビューア表示中の Ctrl+= / Ctrl+- / Ctrl+0 は画像ビューアのズーム/リセットとして動作する
  - 印刷（File メニュー / Ctrl+P）: 文書を PDF（用紙 A4/Letter/Legal・フォントサイズ・余白・行番号・ヘッダー/フッター・フォームフィード改ページ・構文トークン色対応、自動折り返し・複数ページ）へ書き出してシステムのビューアで開く（`npp-core::pdf`）。本文はエディタフォント、ヘッダー/フッターは設定フォントをシステムの TrueType/CFF フォントとして埋め込み、TrueType は `/CIDFontType2` + `/FontFile2` + `/W` + `/ToUnicode`（グリフ ID 描画、使用グリフのみのサブセット、サブセット失敗・非縮小時または OS/2 `fsType` No subsetting（`0x0100`）時はフォント全体）、CFF1 は `/CIDFontType0` + `/FontFile3` で埋め込み（CID-keyed は `/Subtype /CIDFontType0C` + CFF charset の CID、name-keyed は OTTO 正規化した `/Subtype /OpenType`（PDF 1.6）+ CID = グリフ ID）、グリフ ID/CID スロットを維持して未使用 charstring を `endchar` に置換する限定サブセットを試みる（charset・FDSelect・Strings・Private/Subrs は保持。CID-keyed は検証・縮小時、name-keyed は使用 charstring と到達する subr を静的検証して `seac` を含まず、subr 呼び出しが解決可能・再帰なし、hintmask のヒント数とマスク長が整合、escaped operator が既知の flex/演算で、flex 系は hflex=7・hflex1=9・flex1=11・flex=13 のオペランド数一致時のみで、非縮小や条件外はフォント全体、`fsType` No subsetting 時はサブセットしない）。CFF パーサは charset format 0/1/2・FDSelect format 0/3 を検証し、ROS の supplement は非負整数（`u32`）のみ受理して負値など範囲外は CFF 埋め込みを拒否してフォールバックする。TTC（TrueType Collection）は設定フォントに対応するフェイス（`fontdb` のフェイス番号または PostScript 名一致、先頭の埋め込み可能フェイス）を抽出して同じ方式で埋め込み、TrueType 可変フォントは通常は変動テーブルを除いた既定インスタンスとして埋め込み、OS/2 `fsType` No subsetting（`0x0100`）時は変動テーブルを含む元フォント全体をサブセットタグなしで埋め込む。CFF2・可変 CFF・壊れた CFF・埋め込み制限（OS/2 `fsType` の Restricted / bitmap-only）・壊れた TTC・未検出や未収録グリフは標準 PDF フォント/CJK Type0 へフォールバックする。未収録グリフとフォールバック本文は、ASCII/Latin-1 を Times-Roman AFM の比例幅（アクセント付きラテン文字は基底文字、その他の Latin-1 記号は 0.5em）、Latin Extended-A/B を 0.6em、CJK/Hangul/かな全角を 1em、半角カナを 0.5em、結合文字・書式制御・異体字セレクタを 0 とする決定的な幅モデルで折り返し、行送りは読み取り可能な設定フォントの SFNT メトリクス（負値 0・lineGap 1em 上限）、読めなければ Type0 標準メトリクス（ascent 0.88em / descent 0.12em / line gap 0.2em）を使う。ヘッダー/フッターは `$(FULL_CURRENT_PATH)` / `$(FILE_NAME)` / `$(NAME_PART)` / `$(EXT_PART)` / `$(CURRENT_DIRECTORY)` / `$(CURRENT_PRINTING_PAGE)` / `$(SHORT_DATE)` / `$(LONG_DATE)` / `$(TIME)` を展開
  - 印刷プレビュー（File メニュー）: 現在の印刷設定を反映した 1 ページ目（プレーンテキスト表示）とページ数をモーダルで表示
  - カラムエディタ（Alt+C）: `npp-editor::insert_column` で選択行の同一カラムに文字列を挿入。`\i` で連番（開始値・増分を指定）
  - マクロ記録・再生（Ctrl+Shift+R / Ctrl+Shift+P）
    - `npp-editor::MacroStep`（入力・Backspace・Delete・Enter・Tab・アンインデント・カーソル移動・Undo/Redo・行複製/削除/移動）を記録して再生
    - 名前付きマクロの保存・複数管理: 「マクロを保存…」で記録を名前付き保存し、Macro メニューから選択して再生。`~/.config/notepadpp-rs/macros.json` に永続化、「マクロの管理…」で再生・削除
  - コンテキストメニュー: エディタ上で右クリック（Undo/Redo/Cut/Copy/Paste/Select All/行複製・削除・上下移動/ブックマーク切替。左クリックまたは Esc で閉じる）
  - スマートハイライト: 単語を選択するとその語の出現を強調（`version` と語でキャッシュ、2MB 超は無効）
  - 変更履歴マーク: 未保存の変更行をガター右端にオレンジのバーで表示（保存でクリア）
  - 外部変更の検知: 開いているファイルが別プログラムから変更されると、タブバー下に警告の Callout（「File changed externally」・パス・Dismiss）を表示（保存すると自動で消える）
  - スクロールバーのドラッグ: 縦スクロールバーのつまみをドラッグ、トラックのクリックでその位置へジャンプ
  - 全画面（F11 / View メニュー）と集中モード（メニュー・タブ・ステータス・パネルを隠す）
  - ウィンドウ操作: タイトルバー右の最小化（—）/ 最大化・復元（▢ / ▣）/ 閉じる（✕）ボタン、および Window メニューの最小化・最大化・閉じる
  - フォルダツリー（View メニュー「フォルダを開く…」）: 左パネルにフォルダ内容をツリー表示し、ディレクトリは開閉、ファイルはクリックで開く
  - プロジェクトパネル（View メニュー Project Panel 1/2/3）: プロジェクトワークスペース XML（`<Project>/<Folder>/<File>`、相対/絶対パス）を 3 スロットで開き、上部ツールバーの Workspace / Edit ドロップダウンメニューから New / Open / Save / Save As / Save a Copy As / Reload、プロジェクト・フォルダ・ファイル（複数選択）・ディレクトリ（隠し項目とシンボリックリンクを除き再帰）の追加、削除、ファイルをクリックで開く。未保存の New / Open 時は Yes（保存）/ No（破棄）/ Cancel（中止）で確認。Project / Folder / File の rename（F2）、Move Up / Move Down（Ctrl+Up / Ctrl+Down）、ドラッグ&ドロップ移動、Modify File Path、右クリックコンテキストメニュー、存在しないファイルの `⚠` 表示、終了時の未保存ワークスペース確認、未知の XML 要素・属性の保持と既知要素との相対順序保持（`child_order`）に対応。`config.xml` の `<ProjectPanels>` と相互変換
  - スタイル設定（Settings メニュー「Style Configurator…」）: アクティブ言語のスタイルの色（RRGGBB）・bold/italic を編集し `~/.config/notepadpp-rs/stylers.json` に保存。`.php` 文書では基本スタイル `html` と埋め込み PHP の `php` を切り替えて編集可能
  - メニューバーのドロップダウン（File / Edit / Search / View / Encoding / Language / Settings / Tools / Macro / Run / Plugins / Window / Help）
    - 全トップメニューに項目を整備し、区切り線でグループ化。ショートカットはキーキャップ表示。状態を持つ項目（折り返し・行番号・アウトライン・ドキュメントマップ・分割・タブのピン・EOL / 文字コード / 言語・マクロ記録）は `✓` を表示
    - File に最近使ったファイル（`config.recent_files`）を一覧表示し、クリックで開く。末尾に「最近使ったファイルを消去」
    - Window に次のタブ / 前のタブ / タブを閉じると、開いているタブの一覧（クリックでアクティブ化、ピン `◆` と未保存 `●` を表示）
    - Help に「About notepadpp-rs」（バージョン・ライセンス・上流の表記）と移植計画への項目。Esc で閉じる
  - タブのドラッグ&ドロップ: タブの並べ替え、分割ビューのペイン間移動（`on_drag` / `on_drop`）
  - タブ操作（View メニュー）: ピン留め（`◆` 表示・閉じられない）/ タブ色のサイクル（上部にアクセント）/ タブは幅に応じて複数行に折り返し
  - タブ右クリックメニュー（Notepad++ 準拠のサブメニュー構成）: Close / Close Multiple Tabs（Close All BUT This / BUT Pinned / to the Left・Right / Unchanged）/ Pin・Unpin Tab / Save / Save As… / Open into（Open Containing Folder / cmd / PowerShell / Folder as Workspace / Open in Default Viewer）/ Rename（ダイアログ）/ Move to Recycle Bin（`gio trash`、Windows は PowerShell 経由）/ Reload（未保存時は確認）/ Print / Read-Only in Notepad++（タイトルに `[Read-Only]`、編集・Undo を抑止）/ Read-Only Attribute in Windows / Copy to Clipboard / Move Document（Start・End / Other View / Clone to Other View / New Instance）/ Apply Color to Tab。cmd・PowerShell と Windows 属性は Windows ビルドのみ有効。Notepad++ の `tabContextMenu.xml` 形式（`~/.config/notepadpp-rs/tabContextMenu.xml`、例: `docs/tabContextMenu.example.xml`）で項目とサブメニューをカスタマイズ可能。既定メニューは上流同様に Doc ID 項目を含まないが、カスタム XML で `MenuItemName="Copy Document ID"` を指定すると移植版拡張として文書 ID コピー項目を追加可能（文書 ID 自体はステータスバーに表示）
  - 選択テキストのドラッグ移動: 選択範囲を掴んで別の位置へ移動（`npp-editor::move_selection_to`）
  - 文字列比較（Compare プラグイン相当、Alt+D / Tools メニュー）
    - `npp-core::compare` の LCS 行差分。分割ビュー時は他ペインと比較し、色付きダイアログで `+ins` / `-del` / `=eq` を表示
  - ローカライズ（`localization.cpp` 相当）
    - `npp-core::localization` の文字列テーブル（既定は英語、748 キー）。`~/.config/notepadpp-rs/lang.json`（例: `docs/lang.example.json`）で上書き
    - メニュー・ダイアログ・検索パネル・設定項目・ステータスバーに加え、ステータス/エラー通知・ツールチップ・入力プレースホルダ・OS ファイルダイアログのフィルタ名・比較/印刷プレビュー・Markdown 画像プレースホルダ・日時名までロケール参照へ統一（ログ出力・内部 ID・エンコーディング名・OS エラー原文などは対象外）
    - English 全キーに対応する日本語訳と `{}` プレースホルダ個数の一致をテストで検証
    - UI 言語の切替（Settings メニュー「UI Language…」）: 日本語 (`ja`) は同梱の組み込み翻訳を利用でき、外部ファイルなしで選択可能。`~/.config/notepadpp-rs/lang/*.json` を置くと一覧に追加・上書きされる。選択は `config.lang` に保存し、起動時に適用
- プラグインと仕上げ（M6〜M13）
  - プラグイン API（`npp-plugin`）
    - Rust ネイティブの `Plugin` トレイト / `PluginRegistry` / `PluginContext`（本文テキスト・ファイル名・言語・選択範囲）を公開
    - コマンドは Plugins メニューから実行し、本文を変換する。同梱プラグイン: Whitespace（末尾/先頭トリム、タブ⇔スペース）、Sort（昇順/降順/数値-aware 自然順/重複除去）、Case（UPPER/lower/Title）、Line Tools（行番号付与/行逆順/空行削除）
    - 動的プラグイン: `~/.config/notepadpp-rs/plugins/*.so`（`.dylib` / `.dll` も可）を起動時に読み込み、C ABI（`npp_plugin_vtable`）経由で実行。同梱の例は `plugins/reverse`（reverse / upper）
    - 動的プラグインのビルド: `cargo build -p npp-plugin-reverse --release` → `target/release/libnpp_plugin_reverse.so` を `plugins/` へコピー
  - セッション保存・復元（`npp-core::session`）
    - タブ・カーソル位置・分割ビュー状態を `~/.config/notepadpp-rs/session.json` に保存し、引数なしの起動時に復元。未保存タブの本文も切り詰めず全文を保持し、ファイルパスは非UTF-8を含めてバイト単位で復元。設定「Remember last session」に連動
    - Hot Exit（`hot_exit`）は上流 Notepad++ の session snapshot 既定に合わせて**既定 ON**。未保存タブがあっても終了時にバックアップを保存してプロンプトなしで終了でき、次回起動時に復元される。無効にすると終了時に保存確認を表示する
    - 各タブには一意な文書 ID（`doc-<時刻>-<乱数>`、`npp-core::doc_id`）を付与。ステータスバーに `ID: doc-...` と表示し、保存・名前変更・セッション復元・ワークスペース（`.npp-work`）をまたいで維持
  - 自動保存・クラッシュ復旧（`npp-core::backup`）
    - 未保存文書を一定間隔で `~/.config/notepadpp-rs/backup/` に JSON 退避し、クラッシュ後の起動時に復旧。復旧内容はセッションへ保存し、保存済み/クリーンなタブのバックアップは削除。設定で有効/無効・間隔を指定（上流既定と同じく有効・7 秒。`hot_exit` と併用して次回起動時に復元）
  - ワークスペース（File メニュー「Open / Save Workspace」）
    - 開いているタブ・アクティブタブ・カーソル位置・分割状態を `.npp-work`（JSON）に保存し、後で復元。`npp-core::workspace`
  - マルチインスタンス IPC（`npp-core::ipc`）
    - 起動時に既存インスタンスを OS の排他ロック（Unix `flock` / Windows `LockFileEx`）で検出し、CLI で渡されたファイルを既存ウィンドウのタブとして開く。同時起動でも1プロセスだけがサーバーになり、他は起動完了を待って転送し、転送できない場合は新規ウィンドウへフォールバック。`--new-instance` は常に別ウィンドウを開く。`multi_instance` は自動転送の有無を制御（`--reuse-window` はファイル/オプション指定時に既存窓へ転送し、引数なしは新規ウィンドウ）。別インスタンスが稼働中または `--new-instance` の場合、そのウィンドウは共有セッション/バックアップを読み書きしない
    - Unix はユーザー専用ランタイムディレクトリの短いハッシュ名ソケット（`0o600`）を使用し、長い設定パスでも `sun_path` 上限に当たらない
  - リモートファイルブラウザ（FTP / FTPS / SFTP、View メニュー「Remote Files」）
    - クイック接続フォーム（プロトコル FTP/FTPS（明示的 TLS）/FTPS（暗黙的 TLS）/SFTP 切替・名前・ホスト・ユーザー・パスワード・鍵ファイルパス・鍵パスフレーズ（マスク表示）・ssh-agent トグル・FTPS 用 CA 証明書パス・FTPS 用クライアント証明書 PEM パス・FTPS 用クライアント秘密鍵（PEM/OpenSSH）パス・クライアント鍵パスフレーズ（マスク表示）・FTPS 証明書検証を無効化するトグル（有効時は警告表示）・FTPS データ保護（PROT P（既定・暗号化データ）/PROT C（平文データ、選択時は警告表示））トグル・FTP/FTPS データ転送モード（パッシブ＝PASV/EPSV（既定）/アクティブ＝PORT/EPRT）トグル・ポート・接続先ディレクトリ）で接続プロファイルを保存・接続。プロトコル切替時は既定ポート（FTP 21 / FTPS 明示 21 / FTPS 暗黙 990 / SFTP 22）に連動し（カスタムポートは保持）、ポートと接続先ディレクトリ（remote_dir）を任意指定できる。プロファイル一覧には `プロトコル://ホスト:ポート` を表示。ディレクトリ一覧・移動（enter / up）、ファイルのストリーミングダウンロード（タブで開く）・アップロード・削除。`npp-core::remote`。接続プロファイルは `remote-connections.json` に Unix 0600 の原子的書き込みで保存し、マスターパスワード未設定時は従来の平文 JSON 配列と完全互換。リモートパネルのマスターパスワード欄（マスク入力・設定/ロック解除・暗号化を解除）で設定すると、パスワード・鍵パスフレーズ・クライアント鍵パスフレーズを含む接続一覧を PBKDF2-HMAC-SHA256（600,000 反復・ランダムソルト）と AES-256-GCM によるバージョン付き JSON エンベロープへ暗号化保存する。既存の平文プロファイルは読み込み可能で設定時または次回保存で暗号化へ移行し、誤ったマスターパスワード・改ざん・破損は秘密情報を出さない明確なエラーにして平文へ黙ってフォールバックしない（平文保存は既存ファイルが空または確実に平文 JSON 配列と確認できた場合のみ許可し、暗号化済み・破損・非 UTF-8・形式不明・読込不能なら拒否。読込前に 64 MiB 上限を確認し、保存時の判定と書き込みはストアロックで直列化、UI の保存直前にも再読込して最新プロファイルへマージ。読込失敗時は再読込成功まで保存を拒否し、認証失敗時は保持中のマスターパスワードを破棄。パネルを閉じるとマスターパスワードと入力欄をクリアしてロック。マスターパスワードはメモリのみ・ゼロ化・Debug マスク）
    - FTPS は明示的 TLS（平文バナー → AUTH TLS → 制御接続 TLS ハンドシェイク → PBSZ 0 → 選択した PROT P/PROT C → TLS 上のログイン）と暗黙的 TLS（既定ポート 990: 接続直後から TLS ハンドシェイクし、TLS 上のバナー・ログイン後に PBSZ 0 → 選択した PROT P/PROT C を送信して応答を検証する。AUTH TLS は送信しない）に対応する。データ保護は既定の PROT P（LIST/RETR/STOR のデータ接続を TLS で保護）と PROT C（制御接続は TLS のまま、データ接続は平文 TCP。UI に警告を表示）をプロファイルの `data_protection`（`private`（既定・欠落時も private）/`clear`）とクイック接続 UI から選択でき、保存済みプロファイルを一覧から接続するときもフォームへ反映して PROT C 警告を表示し、FTP/SFTP での PROT C は保存・接続前に拒否する。プロトコル値は明示的 TLS が `ftps`/`ftpes`、暗黙的 TLS が `ftpsi`（`ftps_implicit`/`ftps-implicit` も読込可）。クライアント証明書認証に対応し、プロファイルの `client_cert_path`（クライアント証明書チェーン PEM、`~/` 展開可・複数証明書可）・`client_key_path`（秘密鍵 PEM/OpenSSH、`~/` 展開可）・`client_key_passphrase`（暗号化鍵用、UI はマスク表示、マスターパスワード未設定時は平文保存・設定時は暗号化保存）を指定すると制御 TLS 接続と PROT P のデータ TLS 接続でクライアント証明書を提示する。秘密鍵は PEM の PKCS#8（`PRIVATE KEY` / `ENCRYPTED PRIVATE KEY`）・PKCS#1 RSA（`RSA PRIVATE KEY`）・SEC1 EC（`EC PRIVATE KEY`）と OpenSSH 秘密鍵形式（`OPENSSH PRIVATE KEY`、暗号化版とパスフレーズを含む）に対応し、OpenSSH の RSA/Ed25519/ECDSA (P-256/P-384) 鍵は PKCS#8/SEC1 DER へ変換して提示する（DSA・ECDSA P-521 など rustls が扱えない鍵種別は明確なエラーで拒否）。暗号化鍵は SFTP 鍵と同じ従来 PEM（`Proc-Type: 4,ENCRYPTED` / `DEK-Info`）・PKCS#8（PBES2/PBES1/PKCS#12）・OpenSSH（ssh-key の decrypt）の復号を使う。証明書と鍵は両方必須で、FTP/SFTP・片方のみ・パスフレーズのみは保存・接続前に拒否し、不在/不正 PEM/不正 OpenSSH/非対応鍵種別・パスフレーズ未指定・誤り・証明書と鍵の不一致・クライアント証明書未設定またはサーバーに拒否された場合は区別したエラーを表示する。証明書検証は既定で有効のままで（カスタム CA と併用可）、OS のネイティブルートと同梱の Mozilla ルートを併用し、`ca_cert_path` に PEM ファイル（`~/` 展開可・複数証明書可）を指定すると追加の信頼済み CA として読み込む。ホスト名検証と SNI はプロファイルの host を使い（IP アドレスでは SNI を送らず IP SAN を検証）、自己署名/未知 CA・ホスト名不一致・期限切れ/未到来を区別したエラーを表示する。`accept_invalid_certs=true` は明示設定時のみチェーンとホスト名検証を無効化し（UI に警告を表示）、FTP/SFTP で TLS オプション（`ca_cert_path`/`accept_invalid_certs`/`client_cert_path`/`client_key_path`/`client_key_passphrase`）を指定した場合は保存・接続前に拒否する。パスワード・鍵パスフレーズ・クライアント鍵パスフレーズや秘密鍵の内容はエラーや Debug 出力に含めない。平文 FTP は従来どおり選択可能で、一覧/転送/削除/mkdir/rmdir・パス検証・タイムアウト・各種上限（応答行 8 KiB・継続行 100 行・一覧 10 万行）とチャンク単位のストリーミングダウンロード（既定上限 4 GiB、`DownloadOptions` で変更・無制限可、書き込み先は一時ファイル経由の原子的置換）を FTPS と共有する。STOR は書き込み失敗時もデータ接続を閉じて最終応答を即時に読み切り、元の書き込みエラーと shutdown エラーを保持する
    - FTP/FTPS のデータ接続モードは既定のパッシブ（IPv4 は PASV、IPv6 制御接続は EPSV）を維持しつつ、プロファイルの `passive=false` またはクイック接続の「Active」トグルでアクティブモード（IPv4 は `PORT`、IPv6 は `EPRT |2|addr|port|`）を選択できる。旧プロファイルは `passive` 欠落時をパッシブ、`data_protection` 欠落時を `private`（PROT P）として読む。アクティブモードは制御接続のローカルアドレスにデータ待ち受けソケットをバインドして `PORT`/`EPRT` を送信し、サーバーからの接続を 15 秒タイムアウト・制御接続のピア IP 一致で受け入れる。データ接続確立エラー（バインド失敗・`PORT`/`EPRT` 拒否・待ち受けタイムアウト・想定外ピア）は区別したエラーにする。FTPS（明示的・暗黙的）のアクティブモードでも選択したデータ保護（PROT P は TLS、PROT C は平文 TCP）を適用し、PROT P では TCP 接続の向きによらず TLS ハンドシェイクはクライアント側から開始する（RFC 4217）。SFTP でアクティブモードを指定した場合は保存・接続前に拒否する。アクティブモードはクライアント側がインターネットから到達可能である必要があり、NAT/ファイアウォール越えは不可
    - SFTP は Rust 実装の `russh` + `russh-sftp`（暗号バックエンドは `ring`、必要最小限のフィーチャー。`ring` のビルドには C コンパイラが必要）と `ssh-key`（`encryption`）・`pkcs8`（`encryption`）等の鍵復号クレートを使用し、パスワード認証、秘密鍵ファイルによる公開鍵認証（Ed25519 / RSA / ECDSA (P-256/P-384/P-521)。OpenSSH 秘密鍵に加え、従来 PEM（`Proc-Type: 4,ENCRYPTED` / `DEK-Info` の AES-128/192/256-CBC・DES-EDE3-CBC・DES-CBC・RC2-CBC（effective key bits は RC2-CBC=128、RC2-40-CBC=40、RC2-64-CBC=64））と PKCS#8（`ENCRYPTED PRIVATE KEY` の PBES2: PBKDF2 HMAC-SHA1/SHA-2 または scrypt、AES-128/192/256-CBC・3DES-CBC、PBES1: PBKDF1 MD2/MD5/SHA-1 + DES-CBC・RC2-CBC（64bit effective）、PKCS#12 PBE SHA-1: 3-key/2-key 3DES-CBC・128/40-bit RC2-CBC・128/40-bit RC4）の暗号化秘密鍵の復号に対応）、OpenSSH ユーザー証明書（秘密鍵と同名の `-cert.pub` を自動使用、`-cert.pub` パス指定時は対応する秘密鍵と組にする。ユーザー証明書種別と公開鍵一致を検証）、ローカル ssh-agent による公開鍵認証（Windows では OpenSSH agent を優先し PuTTY Pageant にフォールバック。agent が返す plain identity と OpenSSH 証明書 identity を順に試行）に対応。認証方法は鍵ファイルパス > ssh-agent トグル > パスワードの優先順（鍵ファイル欄が空でなければ agent 指定より鍵ファイルを優先）。鍵ファイル欄が空で ssh-agent トグルが有効なら agent 認証、どちらも未指定なら従来どおりパスワード認証。これらは SFTP のみで、FTP では鍵ファイル指定・鍵パスフレーズ・agent 有効も保存・接続時に拒否し、鍵/agent 認証ではパスワードを送信しない。クイック接続の鍵パスフレーズ欄は SFTP 専用でマスク表示し、入力値をそのまま（trim せず）保存する。空欄ならパスフレーズなしで、既存プロファイルのパスフレーズは引き継がない。ssh-agent は Unix では `SSH_AUTH_SOCK`、Windows では OpenSSH agent の名前付きパイプ（`\\.\pipe\openssh-ssh-agent`）を先に試し、接続失敗・identity なし・取得失敗時は PuTTY Pageant にフォールバックする。Windows では OpenSSH パイプの接続と identity 取得をそれぞれ 5 秒、Pageant の接続と identity 取得もそれぞれ 5 秒でタイムアウトし（busy な名前付きパイプの再試行ループやハング時も含む）、OpenSSH 側のタイムアウトも失敗詳細として Pageant フォールバックへ進む（両方失敗時は両方の理由を併記）。Unix は agent 接続全体を従来どおり 15 秒でタイムアウトする。Pageant は russh の Windows 専用 transport で PuTTY 0.75+ のユーザー別難読化名前付きパイプ `\\.\pipe\pageant.<username>.<obfuscated-suffix>` を先に試し、旧 WM_COPYDATA にフォールバックする（固定名 `\\.\pipe\pageant` は試さない）。agent が返す Ed25519 / RSA / ECDSA の identity を順に試す（Pageant の DSA/Ed448 など本ビルドの ssh-key/russh が扱えない identity はエラー）。RSA は rsa-sha2 を強制してレガシー ssh-rsa（SHA-1）へフォールバックせず、サーバーがレガシーのみを示す場合は RSA identity をスキップする。`SSH_AUTH_SOCK` 未設定/空・ソケット不在・identity なし・署名失敗・認証拒否は分かりやすいエラーで拒否し、パスワードと鍵パスフレーズはエラーやログに含めない。鍵ファイルの不在・ディレクトリ指定・不正パス・読み込み失敗・パスフレーズ未指定・誤ったパスフレーズ、証明書ファイルの不在・パース失敗・非ユーザー証明書・秘密鍵との公開鍵不一致も分かりやすいエラーで拒否する。鍵ファイルパスの `~/` 展開に対応。ホスト鍵は `~/.ssh/known_hosts` を OpenSSH 互換のパーサ（タブ・連続空白・ワイルドカード・否定・ブラケット付きポート・ハッシュ化ホスト名）で照合し（ホスト名・パターンは ASCII 小文字化し、ハッシュ化ホスト名も OpenSSH と同様に小文字化したホスト名で照合）、通常鍵も `@revoked`/`@cert-authority` と同じパターン照合と鍵データ比較を使う。一致するエントリがあれば他の同アルゴリズム鍵（旧鍵のワイルドカード等）より一致を優先し、一致がなく同アルゴリズムの別鍵がある場合のみ変更として拒否する（`@revoked` は一致より優先）。変更された鍵・読み取り不能/破損した known_hosts・不明なマーカーや壊れた行は常に接続を拒否する（エラーに鍵種別・SHA256 フィンガープリント・known_hosts パスを表示）。`@revoked` エントリ（ハッシュ化ホスト名・ワイルドカード・否定・ブラケット付きポート指定に対応）に一致するホスト鍵は、既知ホスト一致や `@cert-authority` 検証より優先して拒否し、TOFU チャレンジを返さず known_hosts も変更しない（ホスト証明書では証明書の公開鍵と署名 CA 鍵の双方を照合する）。サーバーがホスト証明書を提示した場合は、ホストに一致する `@cert-authority` エントリの CA 鍵による署名、有効期間、host 証明書種別、ホスト principal（空なら全ホスト有効、ASCII 大文字小文字を無視した `*`/`?` ワイルドカード対応）、未知の critical options なしを検証し、満たさなければ TOFU せず拒否する。未知のホスト鍵は自動学習せず、UI の確認ダイアログで鍵種別と SHA256 フィンガープリントを提示し、ユーザーが明示的に「信頼して接続」した場合のみ known_hosts に追記して接続する（TOFU。拒否・キャンセル時は接続せず known_hosts を変更しない）。追記は既存エントリを壊さず、末尾改行の補完・重複防止・ファイルロック・新規ディレクトリ/ファイルの所有者専用権限（Unix 0700/0600）付きで行い、書き込み失敗時は接続を続行しない。追記は平文ホスト名形式で行い、ハッシュ化済みエントリは引き続き照合・保持する。既存の自動接続 API（`RemoteSession::connect` / `SftpSession::connect`）は厳格検証のままで未知鍵を拒否する（初回登録は ssh-keyscan 等でも可能）。SFTP セッションは専用の Tokio（`rt`/`time`/`net`）ランタイムを持ち、接続全体 60 秒・操作 30 秒のタイムアウト付きで同期的に待つ。一覧は 10 万件上限を逐次適用し、アップロードは一時ファイル + 原子的リネーム、パスは `..` や制御文字を拒否する。ダウンロードは 32 KiB のチャンクでストリーミングし、一時ファイル（0600）へ書いて原子的に置換する（既定上限 4 GiB、`DownloadOptions` で変更・無制限可。ディスク残量不足など書き込み失敗時は一時ファイルを削除し既存ファイルを変更しない）。`remote-cache/` へは単一ファイル名検証・0700 ディレクトリ・0600 ファイル・シンボリックリンク上書き拒否で保存し、小さいファイル向けの `retrieve()`（メモリ返却）は従来どおり 64 MiB 上限を維持する。クイック接続のポート/リモートディレクトリ欄が空のときは同名既存プロファイル（同一プロトコル）の値を維持し、なければ既定値（ポート FTP/FTPS 明示 21・FTPS 暗黙 990・SFTP 22、`/`）を使う。鍵ファイル欄・鍵パスフレーズ欄・ssh-agent トグルは認証情報として扱い、空欄・オフなら常にパスワード認証（既存プロファイルの鍵パス・パスフレーズ・agent 指定は引き継がない）
    - クラウド連携は設定の Cloud settings path（設定ディレクトリ選択）のみ実装済みで、クラウドストレージとの同期・Cloud Link は未実装。操作結果は重要度別（情報・成功・警告・エラー）のバナーで表示
  - 印刷設定（File → Print）: 用紙サイズ（A4 / Letter / Legal）・フォントサイズ・余白・行番号・フォームフィード改ページ・ページ範囲・ヘッダー/フッター（テキスト・フォント名・Bold/Italic・サイズ）・印刷オプション（画面色 / InvertLight / 黒白 / 前景色白背景）をダイアログで指定し PDF へ反映（`npp-core::pdf::PrintSettings`）。本文はエディタフォント、ヘッダー/フッターは設定フォントをシステムの TrueType/CFF フォントから検索して埋め込み、TrueType は使用グリフのみのサブセット（OS/2 `fsType` No subsetting（`0x0100`）時はサブセットせず元フォント全体）、CFF1 は限定サブセット（未使用 charstring を `endchar` に置換、グリフ ID/CID・charset・FDSelect・Private/Subrs は保持。CID-keyed は `/CIDFontType0C`、name-keyed は PDF 1.6 の `/OpenType`、ROS supplement は非負整数のみ受理し範囲外は埋め込み拒否。name-keyed は subr/hintmask/escaped operator を静的検証できれば保持し（flex 系はオペランド数一致時）、`seac` や未解決参照・再帰・未知命令や非縮小はフォント全体）として埋め込み、TTC は選択フェイスを抽出して埋め込み、TrueType 可変フォントは既定インスタンス（変動テーブル除去）として埋め込み（No subsetting 時は変動テーブルを含む元フォント全体）、CFF2・可変 CFF・壊れた CFF・埋め込み制限・壊れた TTC・未検出や未収録グリフは標準 PDF フォント（Helvetica/Times/Courier 系 + Bold/Italic）または CJK Type0 へフォールバックし、未収録グリフ・フォールバック本文の幅は ASCII/Latin-1 の比例幅（Times AFM、その他の Latin-1 記号は 0.5em）と Latin Extended-A/B 0.6em・CJK 全角 1em・半角 0.5em・ゼロ幅 0 の決定的な幅モデル、行送りは読み取り可能な設定フォントの SFNT メトリクス（負値 0・lineGap 1em 上限）または Type0 標準メトリクスで算出。画面色 / 前景色白背景では構文トークン単位の前景色を反映。埋め込み TrueType フォントは使用グリフのみのサブセット（グリフ ID 維持・複合グリフ構成要素を含む）を使い、サブセット失敗・非縮小時はフォント全体へフォールバックする（OS/2 `fsType` No subsetting（`0x0100`）時はサブセットせず元フォント全体を埋め込む）
  - テーマ切替（Display → Theme）: ライト・ダーク・システム追従。`npp-core::config::ThemeMode`、`npp-ui::theme::Palette`。ダーク時は構文色を Oklab 明度で持ち上げ（色相・彩度を保つ、`npp-ui::oklab`）
  - プラグイン拡充: 内蔵 7 種（Whitespace / Sort / Case / Line Tools / Statistics / Encode-Decode / Join-Split）。選択範囲を `PluginContext` で受け渡し
  - バックエンド（X11 / Windows 対応）
    - 既定は Wayland のみ。`--features x11` で X11 も有効化（`gpui/x11` + `gpui_platform/x11`、`libxkbcommon-x11-dev` が必要）。既定ビルドは起動確認済み。X11 実環境（WSLg Xwayland `DISPLAY=:0`、`--features x11`）でウィンドウ表示・キー入力・Ctrl+S 保存を確認済み（CI に `x11-build` ジョブあり）
    - `--features windows` で Windows ビルド（`gpui/windows-manifest` + `gpui/font-kit`、`gpui_platform` は `target_os` で自動選択）。CI の `windows-build`（`windows-latest`）でコンパイル検証・`.exe` 成果物アップロード、`windows-test`（`windows-latest`）で `npp-plugin-reverse` をビルドしてから `cargo test --locked --workspace --features windows` を実行する。`#[cfg(unix)]` の Unix 専用テスト（0600/0700 パーミッション・シンボリックリンク・Unix ソケット・非 UTF-8 パス等）は Windows では除外され、パス区切りや `%APPDATA%` / `%LOCALAPPDATA%` を考慮した移植可能なテストを検証する。Windows 実機で GUI 起動・ファイル表示・設定保存（`%APPDATA%\notepadpp-rs\config.json`）を確認済み
    - Windows IPC は TCP 127.0.0.1 ループバックで Unix ドメインソケット相当の通信を実現。ポート/トークンは `%LOCALAPPDATA%\notepadpp-rs\run` に保存し、ファイル ACL を現在ユーザーと SYSTEM に限定する。接続時に HMAC-SHA256 チャレンジ・レスポンスで相互認証してからパスやペイロードを送信し、トークンは OS の CSPRNG で生成。終了時にポートファイルを削除
    - 旧バージョンのインスタンスが起動中のままアップデートした場合は IPC の保存先/プロトコルが変わるため、旧インスタンスを終了してから新しいバージョンを起動する
    - Windows 用インストーラは Inno Setup（`packaging/windows/notepadpp-rs.iss`）で生成する。管理者権限不要のユーザー単位インストール（`%LOCALAPPDATA%\Programs\notepadpp-rs`、スタートメニュー/デスクトップのショートカット、関連付け、アンインストーラ）。EXE にはアイコン（`packaging/windows/notepadpp-rs.ico`）とバージョン情報を埋め込み、リリースビルドは GUI サブシステムで起動する。全ユーザー向けのシステム関連付けは `packaging/windows/notepadpp-rs-assoc.reg`（管理者権限、`C:\Program Files\notepadpp-rs` 想定）
  - パッケージング
    - `[profile.release]`（opt-level 3 / LTO fat / codegen-units 1 / strip）で `cargo build --release` が約 25MB。`.github/workflows/ci.yml` で fmt / build / test を実行。`--version` / `--help` 対応（詳細は「パッケージング」節）
  - 残差・未対応（持ち越し）
    - Windows 実機検証の一部（ACL / ショートカット / 印刷 / シェル統合 / 関連付け）とコード署名（インストーラ / EXE は未署名）。Windows CI の `windows-test` は headless のため GUI 描画・IME・実ファイル関連付け/シェル統合/インストーラ・実際の ssh-agent / Pageant 名前付きパイプ（Windows の OpenSSH agent・Pageant 実機）は自動検証されず、`GetACP()` のシステムコードページ（1252 以外では ANSI 前提の `npp-core` テストの一部が影響を受けうる）や `fontdb` が検出するシステムフォントに依存するテストはランナー環境の影響を受けうる
    - 常に手前（always on top）: GPUI 0.3.0 に API が無いため未実装
    - クラウド連携（Cloud Link）: 設定パスの保存のみ実装済みで、上流の Cloud Link 相当のクラウド同期は未実装（FTP/FTPS/SFTP は基本機能を実装済み。FTPS は明示的 TLS・暗黙的 TLS・クライアント証明書認証（PEM/OpenSSH 秘密鍵）に、FTP/FTPS はパッシブ（PASV/EPSV）とアクティブ（PORT/EPRT）の両データモードに対応済みで、FTPS のデータ保護は PROT P（既定）と PROT C（平文データ、UI 警告付き）を選択可能）
    - 上流プラグインの DLL 互換: 非現実的なため Rust/C ABI のみ対応
    - Lexilla の完全移植: 汎用 6 トークナイザで 85/97 言語をカバー（CSS と HTML/XML の基本色分けは拡充済みだが、言語固有の精度は上流に劣る）
    - 自動アップデート（上流の WinGUp / `gup.exe` 相当）: 不要と判断し未実装（`--version` と About のみ）
    - 印刷の本文折り返し・行送り（TrueType の実埋め込み・使用グリフのみのサブセット・`/FontFile2`・`/W`・`/ToUnicode`・構文トークン色は実装済み。OS/2 `fsType` No subsetting（`0x0100`）時はサブセットせず元フォント全体をサブセットタグなしで埋め込み、可変 TrueType の変動テーブルも保持する。CFF1 も `/CIDFontType0` + `/FontFile3` で実埋め込みする（CID-keyed は `/CIDFontType0C` + charset CID、name-keyed は `/OpenType`（PDF 1.6）+ CID = グリフ ID）。CFF1 はグリフ ID/CID スロットを維持して未使用 charstring を `endchar` に置換する限定サブセットを試み、CID-keyed は検証・縮小時に適用、name-keyed は使用 charstring と到達する subr を静的検証して `seac` を含まず、subr 呼び出しが解決可能・再帰なし、hintmask のヒント数とマスク長が整合、escaped operator が既知の flex/演算で、flex 系は hflex=7・hflex1=9・flex1=11・flex=13 のオペランド数一致時のみで、非縮小や条件外は全体埋め込みへフォールバックする（charset・FDSelect・Strings・Private/Subrs は保持）。埋め込み本文フォントはグリフ実測幅と ascent/descent + lineGap（hhea、OS/2 v4+ の USE_TYPO_METRICS 時は sTypoLineGap、負値 0・1em 上限）で折り返し・行送り・背景矩形を算出し、本文は空白境界優先（語が 1 行幅を超える場合は文字単位の強制分割）で折り返す。未収録グリフと CJK Type0 等のフォールバック本文は、ASCII/Latin-1 の比例幅（Times-Roman AFM、アクセント付きラテン文字は基底文字、その他の Latin-1 記号は 0.5em）と Latin Extended-A/B 0.6em・CJK 全角 1em・半角カナ 0.5em・異体字セレクタ含むゼロ幅 0 の決定的な幅モデル、Type0 標準メトリクス（ascent 0.88em / descent 0.12em / line gap 0.2em）または読み取り可能な設定フォントの SFNT メトリクス（負値 0・lineGap 1em 上限）で折り返し・行送り・背景矩形を算出する。残る制約は実際の Type0 フォント個別グリフ幅ではなく近似幅であること、SFNT メトリクスを読めないフォントでは行送りが Type0 標準メトリクスになること、CFF1 は限定サブセット（未使用 charstring のみ `endchar` に置換し、グリフスロット・charset・FDSelect・Strings・Private/Subrs は保持）のため索引・サブルーチン分は残り、name-keyed の `seac`・未解決参照・再帰・未知命令や `fsType` No subsetting のフォントは全体埋め込みでファイルが大きくなること、TTC は選択フェイスを standalone SFNT へ抽出して埋め込む（TTC コンテナ自体は埋め込まない）こと、name-keyed CFF は OTTO へ正規化すること、CFF2・可変 CFF・壊れた CFF・埋め込み制限（Restricted / bitmap-only）/壊れた TTC/未検出はフォールバックすること。TTC の TrueType/CFF フェイスは抽出して埋め込み、TrueType 可変フォントは通常は既定インスタンス（変動テーブル除去）、No subsetting 時は変動テーブルを含む元フォント全体を埋め込む）
    - 検索の Boost.Regex 固有構文の完全互換（`\Q...\E`・`\g`/相対後方参照（数値は `\k<n>`）・絶対/相対再帰・Boost クラス名 `\p{word}`/`\p{alnum}`/`\p{graph}`/`\p{print}`/`\p{blank}` 等・`(?x)` コメントのスコープ追跡・Boost 既定照合名の `\N{name}`・Boost 結合文字範囲の `\X`・未知の英字エスケープのリテラル化・`\p{In...}`/`\P{In...}` ブロック/スクリプト名は正規化済み。branch reset `(?|...)` は非反復かつ再帰・複数スロット条件なしの範囲で物理グループ展開と論理番号マッピングにより対応。条件付き再帰 `(?(R...))`・反復される branch reset・再帰と併用した branch reset・Unicode 文字名の `\N{...}`・未知の `\p{...}`・未知の `\p{In...}`・サロゲート専用ブロックは明示エラー。詳細は `docs/upstream-deviations.md`）
    - パラメータヒントの API XML は同梱せず、ユーザー配置の XML か文書内定義抽出を利用

## MCP サーバ（`npp-mcp`）

AI エージェントからファイルを編集するための JSON-RPC/stdio の MCP サーバです。
引数を JSON で受け取るため、バッククォート・引用符・バックスラッシュを**シェルで
エスケープする必要がありません**。ファイルを直接編集するので GUI の起動は不要です。

```bash
cargo build -p npp-mcp
./target/debug/npp-mcp   # stdin に 1 行ずつ JSON-RPC を渡す
```

```text
ツール            用途
---------------  --------------------------------------------------------
read_file        読み出し（line_numbers=true で行番号付与）
write_file       上書き（destructive）
edit             OpenCode 互換の完全一致編集（一意一致必須・replaceAll・正規化フォールバック・EOL保持）
replace_string   完全一致置換（正規表現なし・件数を返す）
replace_lines    1 始まり行範囲 start_line..=end_line を置換
replace_range    0 始まり文字範囲 [start, end) を置換
insert_at        1 始まり行 / 0 始まり列に挿入
search           リテラル / 正規表現検索（line:col: text）
list_dir         ディレクトリ一覧
open_file        起動中の GUI エディタで開く（IPC）
```

- mcpproxy に登録する場合は `~/.mcpproxy/mcp_config.json` の `mcpServers` に
  `protocol: "stdio"` のエントリを追加します（ホットリロードされます）。
- ツールの `annotations`（`readOnlyHint` / `destructiveHint`）に応じて、
  mcpproxy が `call_tool_read` / `call_tool_write` / `call_tool_destructive` に振り分けます。

未実装の主な機能は [docs/porting-plan.md](docs/porting-plan.md) を参照してください。

## ビルドと実行（Ubuntu 24.04 / WSL2）

### 必要なパッケージ

```bash
sudo apt install build-essential pkg-config libfontconfig-dev \
  libwayland-dev libxkbcommon-dev libvulkan1 \
  libgtk-3-dev
```

- GPUI の Linux バックエンドは既定で Wayland のみ有効化しています（`gpui_platform` の `wayland` feature）。
  X11 も使う場合は `sudo apt install libxkbcommon-x11-dev libxcb1-dev libxcb-xkb-dev` のうえ `cargo build --features x11` でビルドします。
- Open / Save As ダイアログに `rfd`（GTK3 バックエンド）を使用します。
- Vulkan ドライバ（実 GPU または Mesa の lavapipe）が必要です。
- 日本語などの CJK 表示にはシステムの CJK フォント（例: `fonts-noto-cjk`）が必要です。WSL2 では fontconfig が Windows フォントを認識しないため、起動時に `/mnt/c/Windows/Fonts` の Meiryo / Malgun Gothic / Microsoft YaHei を自動登録し、UI・エディタ・Markdown プレビュー共通のフォールバックとして使います。

### ビルド

```bash
cargo build
cargo test
cargo run -- path/to/file.txt
```

### リモート実サーバー統合テスト（任意・環境変数ゲート）

`crates/npp-core/tests/remote_live.rs` は実 FTP / FTPS（明示的 TLS・暗黙的 TLS）/ SFTP
サーバー向けの接続・一覧・アップロード・ダウンロード（`retrieve` と一時ファイルへの
`download_to_file`）・削除・パス検証の基本フローを確認する ignored 統合テストの雛形です。
`#[ignore]` 付きのため通常の `cargo test` では外部接続せず、`--ignored` を指定して実行しても
必須の環境変数が未設定ならスキップします。未設定・部分設定の解析、プロトコル別の既定値、
active モード設定、秘密情報の Debug マスクとエラー伏字は通常の単体テストでも検証されます。

環境変数（`<KIND>` は `FTP` / `FTPS` / `FTPSI` / `SFTP`。空文字は未設定扱い）:

```text
変数                                                 既定値     説明
---------------------------------------------------  ---------  -----------------------------------------------
NPP_REMOTE_TEST_<KIND>_HOST                          (必須)     接続先ホスト
NPP_REMOTE_TEST_<KIND>_USER                          (必須)     ユーザー名（anonymous でも明示指定）
NPP_REMOTE_TEST_<KIND>_PORT                          種別既定   1..=65535（FTP/FTPS 21・FTPSI 990・SFTP 22）
NPP_REMOTE_TEST_<KIND>_PASSWORD                      空         パスワード（前後空白も保持）
NPP_REMOTE_TEST_<KIND>_DIR                           /          テスト用一時ファイルを作るリモートディレクトリ
NPP_REMOTE_TEST_<KIND>_PASSIVE                       true       FTP/FTPS/FTPSI のみ。false で active（PORT/EPRT）
NPP_REMOTE_TEST_<FTPS|FTPSI>_CA_CERT_PATH            空         FTPS 追加信頼 CA の PEM パス
NPP_REMOTE_TEST_<FTPS|FTPSI>_ACCEPT_INVALID_CERTS    false      証明書/ホスト名検証を明示的に無効化
NPP_REMOTE_TEST_<FTPS|FTPSI>_CLIENT_CERT_PATH        空         クライアント証明書 PEM パス
NPP_REMOTE_TEST_<FTPS|FTPSI>_CLIENT_KEY_PATH         空         クライアント秘密鍵パス
NPP_REMOTE_TEST_<FTPS|FTPSI>_CLIENT_KEY_PASSPHRASE   空         クライアント鍵パスフレーズ
NPP_REMOTE_TEST_<FTPS|FTPSI>_DATA_PROTECTION         private    private(PROT P) / clear(PROT C)
NPP_REMOTE_TEST_SFTP_KEY_PATH                        空         SFTP 秘密鍵パス（OpenSSH/PEM/PKCS#8）
NPP_REMOTE_TEST_SFTP_KEY_PASSPHRASE                  空         SFTP 鍵パスフレーズ
NPP_REMOTE_TEST_SFTP_USE_SSH_AGENT                   false      鍵パスが空のとき ssh-agent/Pageant 認証
```

`<FTPS|FTPSI>` は `NPP_REMOTE_TEST_FTPS_CA_CERT_PATH` や
`NPP_REMOTE_TEST_FTPSI_CA_CERT_PATH` のように読み替えます。SFTP で `PASSIVE=false` は設定
エラーになります。

実行例:

```bash
export NPP_REMOTE_TEST_FTP_HOST=127.0.0.1
export NPP_REMOTE_TEST_FTP_USER=tester
export NPP_REMOTE_TEST_FTP_PASSWORD=secret
export NPP_REMOTE_TEST_FTP_PORT=2121
export NPP_REMOTE_TEST_FTP_DIR=/upload
cargo test -p npp-core --test remote_live -- --ignored --nocapture

# 特定のプロトコルだけ実行
cargo test -p npp-core --test remote_live remote::ftp_live_roundtrip -- --ignored --nocapture
```

前提と制約:

- FTP: 書き込み・削除可能なディレクトリを `DIR` に指定します。active モードは
  `PASSIVE=false` で有効になり、サーバーからクライアントの待ち受けポートへ到達できる
  必要があります（NAT/ファイアウォール環境では利用できない場合があります）。
- FTPS 明示的 TLS: `FTPS_` 変数を使い、サーバーが `AUTH TLS` に対応している必要があります。
  既定の `DATA_PROTECTION=private` は `PROT P`（TLS データ接続）、`clear` は `PROT C`
  （制御接続のみ TLS）です。自己署名証明書は `CA_CERT_PATH` を指定するか、テスト用途に
  限り `ACCEPT_INVALID_CERTS=true` を明示します。
- FTPS 暗黙的 TLS: `FTPSI_` 変数を使い、接続直後から TLS ハンドシェイクするサーバー
  （既定ポート 990）へ接続します。
- SFTP: 自動接続 API は未知のホスト鍵を拒否するため、事前にサーバーのホスト鍵を
  `~/.ssh/known_hosts`（`HOME` / `USERPROFILE` 基準）へ登録しておく必要があります。
  パスワード認証、`KEY_PATH` による鍵認証、`USE_SSH_AGENT=true`（Unix は `SSH_AUTH_SOCK`、Windows は OpenSSH agent の名前付きパイプと Pageant フォールバック）に対応します。
- テストは `npp-remote-live-<pid>-<nanos>-<seq>.tmp` という一意な一時ファイルを
  `DIR` 配下に作成して削除します。失敗時も削除を試みますが、接続断などで残る場合があります。
  ローカルのダウンロード先一時ファイルは OS の一時ディレクトリに作成し、成功・失敗時に削除します。
- パスワード・鍵パスフレーズ・クライアント鍵パスフレーズは環境変数からのみ読み取り、
  ログ・panic・`Debug` へ出しません。エラー文字列は設定済み秘密値と完全一致する部分を
  `***` に置換してから表示します。`HOST` を設定して `USER` を欠く部分設定や不正な値は
  黙ってスキップせず設定エラーとして失敗します。
- この雛形は実サーバーでの検証をまだ実施しておらず、実サーバー固有の挙動（独自 LIST 形式・
  権限制限・プロキシ等）の残差は残ります。

### Windows でのビルドとテスト

CI の `windows-build` / `windows-test` ジョブと同じ手順です（Visual Studio Build Tools の C コンパイラを含む Rust の MSVC ツールチェーンを使用）。

```powershell
cargo build --locked -p npp-plugin-reverse
cargo build --locked --features windows -p npp-app
cargo test --locked --workspace --features windows
```

### WSLg で日本語 IME を使う

WSLg は Windows の IME を Linux アプリへ橋渡しせず、Wayland コンポジタも GPUI が要求する
`zwp_text_input_manager_v3` を提供しません。そのため Wayland 実行では IME が使えません。
X11 バックエンド（XWayland + XIM）と Linux 側 IME（fcitx5 + Mozc）を組み合わせます。

```bash
sudo apt install -y \
  libxkbcommon-x11-dev libxcb1-dev libxcb-xkb-dev libxcb-xkb1 libxkbcommon-x11-0 \
  fcitx5 fcitx5-mozc fcitx5-config-qt fcitx5-frontend-gtk3 fcitx5-frontend-gtk4

# 任意: fcitx5 の候補表示用に Windows の日本語フォントを fontconfig へ登録
mkdir -p ~/.local/share/fonts
ln -sf /mnt/c/Windows/Fonts/meiryo.ttc ~/.local/share/fonts/
ln -sf /mnt/c/Windows/Fonts/YuGothM.ttc ~/.local/share/fonts/
fc-cache -f

cargo build -p npp-app --features x11
scripts/run-wslg-ime.sh path/to/file.txt
```

- `scripts/run-wslg-ime.sh` は fcitx5 を `--disable=wayland,waylandim` で起動し、`WAYLAND_DISPLAY` を外して
  X11 バックエンドでアプリを起動します。`Ctrl+Space` で日本語 on/off、Mozc では Space で変換・Enter で確定。
- 応急策として、Windows 側でコピーした日本語テキストを `Ctrl+V` で貼り付けることもできます。
- X11 バックエンドでは WSLg のサーバー側装飾（白いタイトルバー／枠）が付きます。WSLg の XWayland は
  クライアント側装飾（`_GTK_FRAME_EXTENTS`）に対応していないためで、Wayland 実行では出ませんが IME は使えません。
- `~/.local/bin/notepadpp-rs` を `scripts/run-wslg-ime.sh` へのシンボリックリンクにしておくと、
  `.desktop` や「Open with」から起動した場合も X11 + fcitx5 になります。

バイナリ名は `notepadpp-rs` です（`target/debug/notepadpp-rs`）。

## キーバインド

```text
Ctrl+N          新規タブ
Ctrl+O          ファイルを開く
Ctrl+S          保存
Ctrl+Shift+S    名前を付けて保存
Ctrl+W          タブを閉じる
Ctrl+Tab        次のタブ
Ctrl+Shift+Tab  前のタブ
Ctrl+Q          終了

Ctrl+F          検索パネル
Ctrl+H          置換パネル
Ctrl+G          Go To Line
Ctrl+,          設定ダイアログ
Ctrl+\          分割ビュー切替
Ctrl+Shift+O    関数リスト（アウトライン）パネル
Ctrl+Shift+M    ドキュメントマップ（ミニマップ）
Alt+C           カラムエディタ
Ctrl+Shift+R    マクロ記録の開始 / 停止
Ctrl+Shift+P    マクロ再生
Alt+D           文字列比較（2 文書の行差分）
F3 / Shift+F3   次の一致 / 前の一致
Esc             パネルを閉じる / ダイアログをキャンセル
Ctrl+Alt+F      現在のブロックを折りたたみ / 展開
Alt+0           すべて折りたたみ
Alt+Shift+0     すべて展開
Ctrl+Alt+↓ / ↑  下 / 上にキャレットを追加（マルチカーソル）
Ctrl+P          印刷（A4 PDF を生成して開く）
Ctrl+= / Ctrl+- / Ctrl+0   ズームイン / アウト / リセット（Ctrl+ホイールでも可）
Ctrl+F2         ブックマークの切替（ガター左の印クリックでも可）
F2 / Shift+F2   次のブックマーク / 前のブックマーク
Ctrl+クリック    任意の位置にキャレットを追加
Alt+↓ / Alt+↑   次の変更 / 前の変更（保存以降の変更行）
Alt+← / Alt+→   ナビゲーション履歴（前後のカーソル位置）
Alt+P           Markdown プレビュー

Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z   Undo / Redo
Ctrl+A                          全選択
Ctrl+C / Ctrl+X / Ctrl+V        コピー / カット / ペースト
矢印 / Shift+矢印               キャレット移動 / 選択拡張
Ctrl+← / Ctrl+→                 単語単位移動
Home / End / Ctrl+Home / Ctrl+End
PageUp / PageDown
Backspace / Delete / Enter / Tab
Shift+Tab                       選択行のアンインデント
Ctrl+B                          対応する括弧へ移動
Ctrl+D                          現在行を複製
Ctrl+L                          現在行を削除
Ctrl+Shift+↑ / Ctrl+Shift+↓     選択行（現在行）を上下に移動
ホイール / Shift+ホイール        縦スクロール / 横スクロール
```

メニュー・パネル系のショートカットは Settings メニュー「Key Bindings…」で変更できます（`config.keybindings` に保存、次回起動時に反映。書式は `ctrl-shift-x` など）。

ステータスバー右側の EOL / 文字コード / 言語チップはクリックで一覧を開き、選択でアクティブタブに適用します。

検索パネルのオプション（Match case / Whole word / Regex / Wrap around / In selection /
Backward）はパネル上のチップで切り替えます。

構文ハイライトは `stylers.model.xml` の色定義を使った簡易トークナイザで、C 系（`c` / `cpp` / `cs` /
`java` / `javascript` / `json` / `json5` / `rust` / `go` / `typescript` / `swift` など）、
Python、Hash 系（`bash` など）、専用レクサー（`yaml` / `toml` / `ini` / `props` / `batch` / `makefile` /
`cmake` / `powershell` / `diff` / `vb` / `latex` / `matlab` / `fortran` / `fortran77` / `lua` / `erlang` / `vhdl` / `tcl` / `verilog` / `sql` / `css` / `markdown`）、Markup（`html` /
`xml` のタグ・属性・エンティティ）を含む **97 言語中 85 言語**に対応します（`ada` / `haskell` などは
CLike として字句解析）。

## パッケージング

```bash
# リリースビルド（LTO・strip 済み）→ target/release/notepadpp-rs
cargo build --release

# 配布用 tarball（バイナリ + .desktop + アイコン + LICENSE / NOTICE / THIRD-PARTY.md + README）
scripts/package-tarball.sh
# → target/package/notepadpp-rs-<version>-x86_64-linux.tar.gz

# Debian パッケージ（cargo-deb が必要。npp-app に [package.metadata.deb] を定義済み）
cargo install cargo-deb
cargo deb

# AppImage は linuxdeploy 等で target/release/notepadpp-rs をラップして作成
```

- `packaging/notepadpp-rs.desktop` と `packaging/notepadpp-rs.svg` / `packaging/notepadpp-rs.png`（アイコン）を同梱します。WSL/Linux のデスクトップ統合は `scripts/install-desktop-entry.sh` で行えます（`.desktop` と SVG/PNG を `~/.local/share` へ配置し、ローカルビルドを `~/.local/bin/notepadpp-rs` にリンク。ウィンドウは `app_id = "notepadpp-rs"` を設定済み）。
- `.github/workflows/release.yml` は `v*` タグで tarball をビルドし、GitHub Release に添付します（`workflow_dispatch` でも実行可）。
- `[profile.release]` は opt-level 3 / LTO fat / codegen-units 1 / strip。`cargo build --release` のバイナリは約 25MB です。
- `--version` / `--help` に対応しています。
- CI は `.github/workflows/ci.yml` で `cargo fmt` / `cargo build` / `cargo test` / `cargo clippy` と `cargo deny check`（`deny.toml`。ライセンス・RustSec advisories・ban・source 検査）を実行します。X11（`--features x11`）と Windows（`--features windows`）のビルド検証ジョブ（`x11-build` / `windows-build`）に加え、Windows で移植可能なワークスペーステストを実行する `windows-test` ジョブも含みます。
- ローカル検証: `cargo deny check`（cargo-deny が必要）、`cargo check --manifest-path fuzz/Cargo.toml`（fuzz ターゲット: `find_search` / `lexer_outline` / `udl_parse`。実行は `cargo fuzz run <target>`）。MSRV は Rust 1.89（`Cargo.toml` の `rust-version`）。
- Windows: `cargo build --release --features windows -p npp-app` でビルドし、`packaging\windows\notepadpp-rs.iss` を Inno Setup 6 (`ISCC.exe`) でコンパイルして `target\installer\notepadpp-rs-setup-<version>.exe` を生成します（管理者権限不要のユーザー単位インストール、アイコン付きショートカット、関連付け、アンインストーラ）。`release.yml` の `windows-package` ジョブで CI 上のリリースビルド・インストーラ・`.exe` アップロードも自動化しています。
- Windows 実機（Windows 11 / WSL2 ホスト）で GUI 起動・ファイル表示・設定保存（`%APPDATA%\notepadpp-rs\config.json`）を確認済みです。コード署名は未対応です。

## 移植方針
Notepad++ 本体のソースは `~/src/notepad-plus-plus-upstream` に参照用クローンとして取得しています。
対応関係とロードマップは [docs/porting-plan.md](docs/porting-plan.md) にまとめています。

## ライセンス

**GNU General Public License v3.0 or later**（GPL-3.0-or-later）。

本プロジェクトの独自部分は GPL-3.0-or-later です。
Notepad++ から移植したコードには、Notepad++ の GPLv3 に対する
clarifications and exceptions が引き続き適用されます。
詳細は [LICENSE](LICENSE)、[NOTICE](NOTICE)、[THIRD-PARTY.md](THIRD-PARTY.md) を参照してください。

### 第三者コード

- `crates/npp-core/src/kana.rs`（日本語検索の折り畳みとローマ字→かな変換）は
  [Rmemo](https://github.com/hirosugu415/Rmemo)（MIT License）から移植しました。
- `crates/npp-core/src/encoding.rs` の BOM なし UTF-16 検出は
  [notepad4](https://github.com/zufuliu/notepad4)（BSD 3-Clause License）の
  `DetectUTF16LatinExt` から移植しました。
- `crates/npp-core/src/filevars.rs`（Emacs ファイル変数・Vim モデルライン・
  文字コードタグ・シェバン判定）は
  [Notepad3](https://github.com/rizonesoft/Notepad3)（BSD 3-Clause License）から
  移植しました。
- `crates/npp-core/src/fuzzy.rs`（fuzzy マッチング）と
  `crates/npp-ui/src/oklab.rs`（Oklab 色空間）は
  [microsoft/edit](https://github.com/microsoft/edit)（MIT License,
  Copyright (c) Microsoft Corporation）から移植しました。
- `crates/npp-core/src/disambiguate.rs`（タブ名の曖昧さ解消）と、
  `crates/npp-plugin/src/lib.rs` の自然順ソート比較子は
  [zed](https://github.com/zed-industries/zed)（Apache-2.0 License,
  Copyright 2022-2025 Zed Industries, Inc.）から移植しました。
- `crates/npp-ui/src/components.rs`（`CountBadge` / `ProgressBar` / `Spinner` / `Tooltip` / `Disclosure` / `Divider` / `Banner` / `Indicator` / `Callout` / `Chip` / `Button` / `Switch` / `KeybindingHint` / `IconButton` / `Label` / `ListItem`）は
  [zed](https://github.com/zed-industries/zed) の `ui` クレート
  （GPL-3.0-or-later License, Copyright 2022-2025 Zed Industries, Inc.）から、
  gpui 0.3.0 と当プロジェクトのテーマ向けに移植しました。

いずれも各ファイル冒頭に帰属を明記しています。
