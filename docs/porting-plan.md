# Notepad++ → Rust 移植計画

参照元: `~/src/notepad-plus-plus-upstream`（https://github.com/notepad-plus-plus/notepad-plus-plus 、GPL-3.0）

## 全体規模（参照時点）

```text
コンポーネント            規模（行数）   備考
------------------------  -------------  ----------------------------------------
PowerEditor/src           約 160,000     Win32 アプリ本体（UI・設定・検索など）
scintilla                 約 77,000      編集エンジン（Win32 非依存部分が多い）
lexilla                   約 80,000      シンタックスハイライト用レクサー群
```

Notepad++ 本体は Win32 API に強く依存するため、Linux 向けには以下のように責務を分けて移植します。

```text
上流（C++）                          Rust 側（本プロジェクト）                 状態
-----------------------------------  ----------------------------------------  --------
PowerEditor/src/Utf8_16.{cpp,h}      npp-core::encoding                         M0 実装済み（ANSI は暫定）
PowerEditor/src/EncodingMapper.*     npp-core::encoding                         M0 実装済み（一部）
Scintilla EOL モード                 npp-core::eol                              M1 実装済み（行単位 EOL 保持）
PowerEditor/src/langs.model.xml      npp-core::language                         M0 一部（拡張子表）
Scintilla Document/Selection/Undo    npp-editor::editor                         M1 実装済み（基本操作・行操作）
PowerEditor/src/Parameters.*         npp-core::config（未作成）                 予定
ScintillaComponent/Buffer.*          npp-editor / npp-core に統合予定          一部
ScintillaComponent/FindReplaceDlg.*  npp-core::find + npp-ui::app              M2 実装済み（検索・置換・カウント）
ScintillaComponent/ScintillaEditView  npp-ui::editor_view                        M1 一部（検索ハイライトは M2）
WinControls/TabBar/TabBar.*          npp-ui::app（タブバー）                    M0 一部
PowerEditor/src/stylers.model.xml    npp-core::style（未作成）                 予定
PowerEditor/src/localization.*       npp-ui ロケール（未作成）                 予定
PowerEditor/src/WinControls/*        各ダイアログ（未作成）                     予定
lexilla/*                            レクサー移植 or tree-sitter 併用           予定
```

## マイルストーン

### M0: 土台（完了）
- Cargo ワークスペース、GPL-3.0 ライセンス、README、移植計画
- `npp-core`: 文書モデル、文字コード検出・変換、EOL、言語判定
- `npp-editor`: Rope ベースのバッファ、キャレット・選択、Undo/Redo、基本モーション
- `npp-ui`: GPUI ウィンドウ、メニューバー（表示）、ツールバー、タブバー、エディタ、ステータスバー
- ファイル開く・保存・名前を付けて保存（`rfd` GTK3 ダイアログ）
- ユニットテスト（コア・編集モデル）

### M1: 編集機能の充実（完了、word wrap のみ M1.1 へ持ち越し）
- エディタの仮想化（可視行のみ整形・描画）
- キャレットの自動スクロール、縦横スクロール、カスタムスクロールバー
- 行単位の EOL 保持（Scintilla の line-end モデル。混在 EOL をそのまま保存、Undo でも復元）
- タブ幅・タブ⇔スペース変換、インデント/アンインデント、自動インデント、行操作（複製・削除・上下移動）
- 現在行ハイライト（検索結果ハイライトは M2）
- ダーティタブを閉じるときの確認ダイアログ（Save / Don't Save / Cancel）
- ドラッグ＆ドロップでファイルを開く
- 未対応（M1.1 候補）: 折り返し（word wrap）、スクロールバーのドラッグ操作、クリップボードのリッチ化

### M2: 検索・置換・移動（完了、ブックマーク等は M2.1 へ持ち越し）
- `npp-core::find`: リテラル / 正規表現（`regex` クレート）、大文字小文字、単語単位、ループ、選択範囲内、後方検索
- 検索パネル（Find / Replace、オプションチップ、Find Next / Find Prev / Count / Replace / Replace All）
- 検索結果ハイライト（全一致を黄色、現在の一致を橙色で強調）とキャレット自動スクロール
- Go To Line（`GoToLineDlg.cpp`）
- 未対応（M2.1 候補）: インクリメンタル検索、検索マーク、ブックマーク、検索履歴、Boost.Regex 固有機能（`\K` 等）

### M3: 設定・文字コード・言語
- `Parameters.cpp` 相当の設定（INI/XML 保存）、`config.xml` 互換の読み書き
- 文字コード一覧（EncodingMapper の全コードページ、Shift_JIS 等）
- 言語定義を `langs.model.xml` から読み込み、拡張子・レクサー・コメント構文を定義
- ステータスバーから EOL・文字コード・言語を切り替えるメニュー

### M4: シンタックスハイライト
- `stylers.model.xml` 相当のスタイル設定
- Lexilla レクサーの Rust 移植（優先度順）または tree-sitter 併用
- User Defined Language（`UserDefineDialog.cpp`）

### M5: エディタ UI の拡張
- 分割ビュー（`ScintillaCtrls.cpp`）、ドキュメントマップ、関数リスト
- マクロ記録・再生、カラムエディタ、文字列比較
- 設定ダイアログ群（`preferenceDlg.cpp` 等）
- ローカライズ（`localization.cpp`）

### M6: プラグインと仕上げ
- プラグイン API の設計（Notepad++ の C++ プラグイン ABI は Win32 依存のため、Rust 向け ABI を新設）
- セッション保存・復元、最近使ったファイル、自動保存
- Windows バックエンド（X11 対応、Win32 ビルド）、パッケージング

## 設計上の判断メモ

- **テキスト内部表現**: LF 正規化した UTF-8 を `ropey::Rope` に保持し、行ごとの EOL を `line_endings` に別持ちする。
  編集で改行を挿入した行は文書の代表 EOL（最初に検出した EOL）を使い、削除した行の EOL は Undo 用に Edit へ保存する。
  EOL モード変更時は全行をその EOL に変換する。
- **文字インデックス**: 編集モデルは char 単位（`Rope` の char index）。GPUI 境界（IME・選択通知）は UTF-16。
  書記素クラスタ単位の移動は M1 で `unicode-segmentation` を使い導入する。
- **ANSI**: 現状は Latin-1 相当の 1:1 変換。全コードページ対応は M3。
- **正規表現エンジン**: Notepad++ は Boost.Regex を使うが、本プロジェクトは `regex` クレートを使う。
  後読み（lookbehind）・後方参照（backreference）・`\K` などは未対応で、必要になった時点で
  `fancy-regex` 等への差し替えを検討する。差異は `npp-core::find` のドキュメントに明記する。
- **ライセンス**: 上流コードの翻訳・移植部分は GPL-3.0-or-later を継承。各ファイル冒頭に上流の参照元をコメントで明記する。
