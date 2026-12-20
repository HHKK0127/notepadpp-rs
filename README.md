# notepadpp-rs

Notepad++ の C++ コードを Rust へ段階移植する非公式プロジェクトです。
GUI には [GPUI](https://gpui.rs/)（Zed 製）を使用し、まず Linux/WSL で動作することを目指します。

> **注意**: 本プロジェクトは Notepad++ および Don Ho 氏とは提携していません。
> Notepad++ 本体（GPL-3.0）のコードを参考・移植するため、本プロジェクトも **GPL-3.0-or-later** を継承します。

## 現在の状態（M3 設定・文字コード・言語）

- ワークスペース構成: `npp-core` / `npp-editor` / `npp-ui` / `npp-app`
- GPUI ウィンドウ（Linux/Wayland）で Notepad++ 風のレイアウトを表示
  - メニューバー（ラベルは配置のみ、ドロップダウンは未実装）
  - ツールバー（New / Open / Save / Save As）
  - タブバー（複数タブ、切り替え、閉じる、新規タブ）
  - エディタ（行番号、複数行編集、キャレット、選択、マウス操作、IME 入力フック）
  - 可視行のみを整形・描画する仮想化、縦横スクロール、スクロールバー、キャレット自動スクロール
  - 現在行ハイライト、行操作（複製・削除・上下移動）、インデント/アンインデント、自動インデント、タブ⇔スペース
  - 検索結果ハイライト（全一致＋現在の一致を強調）
  - ステータスバー（Ln / Col / Sel / 文字数 / EOL（混在表示対応）/ 文字コード / 言語 / 行数）
- 検索・置換（`npp-core::find` + 検索パネル）
  - リテラル / 正規表現（`regex` クレート）
  - 大文字小文字の区別、単語単位、ループ（折り返し）、選択範囲内、後方検索
  - Find Next / Find Prev / Count / Replace / Replace All
- Go To Line ダイアログ
- 文字コード検出・変換（UTF-8 / UTF-8-BOM / UTF-16 LE/BE / ANSI / 全コードページ）
- 改行コード検出・変換（LF / CRLF / CR）と、行ごとの EOL 保持（混在 EOL をそのまま保存）
- Undo / Redo、コピー・カット・ペースト、単語移動、PageUp/Down、ドキュメント先頭/末尾移動
- 未保存タブを閉じるときの確認ダイアログ（Save / Don't Save / Cancel）
- ファイル読み込み（CLI 引数 / Open ダイアログ / ドラッグ＆ドロップ）、保存（Save / Save As）
- 設定（`npp-core::config`）
  - `Config` 構造体（serde）を JSON で読み書き（`$XDG_CONFIG_HOME/notepadpp-rs/config.json`、無ければ `~/.config/notepadpp-rs/config.json`）
  - `#[serde(default)]` により未知・欠落フィールドは既定値で読める（前方互換）
  - Notepad++ `config.xml` のサブセット読み書き（`TabSetting` / `NewDocDefaultSettings` / `ScintillaPrimaryView` / `DetectEncoding` / `MRU`）
  - 新規文書へ既定 EOL・エンコーディング・言語を適用、最近使ったファイルを重複排除・件数上限付きで管理
- 文字コード（`npp-core::encoding`）
  - `encoding_rs`（WHATWG エンコーディング集合）で全コードページに対応
  - UTF-8 / UTF-8-BOM / UTF-16 LE/BE / ANSI（Windows-1252）/ 任意コードページ
  - 対応: Windows-1250〜1258、ISO-8859 系、Shift_JIS、GB2312/GBK、Big5、EUC-KR、TIS-620、KOI8-R/U、Macintosh など
  - 表現できない文字は保存時に `?` へ置換。ただしコードページで表現できない文字を含む文書は、データ消失を避けて UTF-8 で保存
- 言語定義（`npp-core::language`）
  - 上流 `langs.model.xml`（96 言語）を同梱し、`quick-xml` で遅延解析
  - 拡張子・コメント構文（commentLine / commentStart / commentEnd）・キーワード（instre1 / type1 等）を取得
  - 表示名（short / long）と lexer id は `_langNameInfoArray`（`ScintillaEditView.cpp`）から生成した `LANG_NAMES` を使用
  - 拡張子から言語を判定し、未知は `normal`（プレーンテキスト）
- ステータスバーのドロップダウン
  - 右側の EOL / 文字コード / 言語チップをクリックすると一覧を表示し、選択でアクティブタブへ適用
  - EOL は Unix (LF) / Windows (CR LF) / Macintosh (CR)、混在は `(Mixed)` 表示
  - 文字コードは基本 5 種 + 全コードページ、言語は `langs.model.xml` の全言語（short name 表示）
  - 起動時に設定を読み込み、新規タブ・開いたファイルへタブ幅・スペース設定・自動インデントを適用。開いたファイルは最近使ったファイルへ記録して保存
  - Esc でドロップダウンを閉じる

未実装の主な機能は [docs/porting-plan.md](docs/porting-plan.md) を参照してください。

## ビルドと実行（Ubuntu 24.04 / WSL2）

### 必要なパッケージ

```bash
sudo apt install build-essential pkg-config libfontconfig-dev \
  libwayland-dev libxkbcommon-dev libvulkan1 \
  libgtk-3-dev
```

- GPUI の Linux バックエンドは現在 Wayland のみ有効化しています（`gpui_platform` の `wayland` feature）。
- Open / Save As ダイアログに `rfd`（GTK3 バックエンド）を使用します。
- Vulkan ドライバ（実 GPU または Mesa の lavapipe）が必要です。

### ビルド

```bash
cargo build
cargo test
cargo run -- path/to/file.txt
```

バイナリ名は `notepadpp-rs` です（`target/debug/notepadpp-rs`）。

## キーバインド（M3）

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
F3 / Shift+F3   次の一致 / 前の一致
Esc             パネルを閉じる / ダイアログをキャンセル

Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z   Undo / Redo
Ctrl+A                          全選択
Ctrl+C / Ctrl+X / Ctrl+V        コピー / カット / ペースト
矢印 / Shift+矢印               キャレット移動 / 選択拡張
Ctrl+← / Ctrl+→                 単語単位移動
Home / End / Ctrl+Home / Ctrl+End
PageUp / PageDown
Backspace / Delete / Enter / Tab
Shift+Tab                       選択行のアンインデント
Ctrl+D                          現在行を複製
Ctrl+L                          現在行を削除
Ctrl+Shift+↑ / Ctrl+Shift+↓     選択行（現在行）を上下に移動
ホイール / Shift+ホイール        縦スクロール / 横スクロール
```

ステータスバー右側の EOL / 文字コード / 言語チップはクリックで一覧を開き、選択でアクティブタブに適用します。

検索パネルのオプション（Match case / Whole word / Regex / Wrap around / In selection /
Backward）はパネル上のチップで切り替えます。

## 移植方針

Notepad++ 本体のソースは `~/src/notepad-plus-plus-upstream` に参照用クローンとして取得しています。
対応関係とロードマップは [docs/porting-plan.md](docs/porting-plan.md) にまとめています。

## ライセンス

GPL-3.0-or-later。詳細は [LICENSE](LICENSE) を参照してください。
Notepad++ のライセンス条項（COPYING）をそのまま含んでいます。
