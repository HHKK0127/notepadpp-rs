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
PowerEditor/src/EncodingMapper.*     npp-core::encoding                         M3 拡張済み（全コードページ）
Scintilla EOL モード                 npp-core::eol                              M1 実装済み（行単位 EOL 保持）
PowerEditor/src/langs.model.xml      npp-core::language                         M3 実装済み（96 言語・コメント構文）
Scintilla Document/Selection/Undo    npp-editor::editor                         M1 実装済み（基本操作・行操作）
PowerEditor/src/Parameters.*         npp-core::config                           M3 実装済み（JSON + config.xml サブセット）
ScintillaComponent/Buffer.*          npp-editor / npp-core に統合予定          一部
ScintillaComponent/FindReplaceDlg.*  npp-core::find + npp-ui::app              M2 実装済み（検索・置換・カウント）
ScintillaComponent/ScintillaEditView  npp-ui::editor_view                        M1 一部（検索ハイライトは M2、表示名テーブルは M3、構文ハイライトは M4 で参照）
WinControls/TabBar/TabBar.*          npp-ui::app（タブバー）                    M0 一部
PowerEditor/src/stylers.model.xml    npp-core::style                            M4 実装済み（stylers.model.xml 解析）
PowerEditor/src/localization.*       npp-ui ロケール（未作成）                 予定
PowerEditor/src/WinControls/*        各ダイアログ（未作成）                     予定
lexilla/*                            npp-core::lexer（簡易トークナイザ）        M4 一部対応（Lexilla 完全移植は将来）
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

### M3: 設定・文字コード・言語（完了、一部持ち越し）
- 設定（`npp-core::config`）: `Config`（serde / JSON）と `config.xml` サブセットの読み書き、`apply_new_document`、最近使ったファイル管理
- 文字コード（`npp-core::encoding`）: `encoding_rs` による全コードページ対応、`Encoding`（`Utf8` / `Utf8Bom` / `Utf16Le` / `Utf16Be` / `Ansi` / `CodePage`）、`CODE_PAGES` 一覧、表現不能文字の `?` 置換と UTF-8 フォールバック保存
- 言語定義（`npp-core::language`）: `langs.model.xml`（96 言語）の同梱・遅延解析、拡張子・コメント構文・キーワード取得、`LANG_NAMES`（`_langNameInfoArray` 由来）、`detect_language`
- ステータスバーの EOL / 文字コード / 言語ドロップダウン、起動時の設定適用
- 未対応（持ち越し）: OEM/DOS コードページ（437, 720, 737, 775, 850, 852, 855, 857, 858, 860, 861, 862, 863, 865, 869。WHATWG 非収録のため未対応、windows-949 は EUC-KR として扱う）、設定ダイアログ UI（`preferenceDlg.cpp`、M5）、ローカライズ（`localization.cpp`、M5）、レクサー本体（M4）

### M4: シンタックスハイライト（完了、一部持ち越し）
- スタイル（`npp-core::style`）: 上流 `stylers.model.xml` の同梱・初回のみ遅延解析（`quick-xml` / `StyleTable::embedded()`）、`LexerType`（93 レクサー）・`WordsStyle`（1783 件）・`WidgetStyle` の取得、`StyleDef` / `LexerStyle` / `StyleTable`、色（`0xRRGGBB`）と `fontStyle` ビット（`1` = bold / `2` = italic / `4` = underline）
- レクサー（`npp-core::lexer`）: 行単位トークナイザ、行頭の `LexState`（ブロックコメント内 / 複数行文字列内 / 三重引用符）の持ち越し、`TokenKind`、`langs.model.xml` の `instre1` / `instre2`（→ `Keyword`）・`type1`〜`type4`（→ `Type`）・コメント構文の利用、`LexerKind`（C 系 / Python / Hash 系 / Markup / Markdown）
- 描画（`npp-ui`）: `editor_view` で可視行のみトークン化、`stylers.model.xml` の前景色・bold・italic による `TextRun` 構築、行頭 lexer 状態の `LexCache` と `EditorState::version()` / `change_line()` による変更行以降のみの再レキシング
- 未対応（持ち越し）: Lexilla の完全移植ではなく簡易トークナイザ（正規表現リテラル、複雑な字句、埋め込み言語、ヒアドキュメント等は不完全）、User Defined Language（`UserDefineDialog.cpp`）、`stylers.model.xml` の `fontName` / `fontSize`（エディタは monospace 固定。グローバルフォント適用は将来）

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
- **ANSI とコードページ**: `Ansi` は Windows-1252（既定 ANSI コードページ）として扱う。全コードページ対応は
  `encoding_rs`（WHATWG エンコーディング集合）に委ねる。WHATWG に無い Notepad++ の OEM/DOS コードページ
  （437, 720, 737, 775, 850, 852, 855, 857, 858, 860, 861, 862, 863, 865, 869）は未対応。windows-949 は EUC-KR として扱う。
  表現できない文字は保存時に `?` へ置換するが、コードページで表現できない文字を含む文書は
  データ消失を避けて UTF-8 で保存する（`Document::to_bytes`）。
- **言語表示名**: `langs.model.xml` には表示名が無いため、short / long 名と lexer id は
  上流 `_langNameInfoArray`（`ScintillaEditView.cpp`）から生成した埋め込みテーブル `LANG_NAMES` を使用する。
- **構文ハイライト**: 色・フォントスタイルは上流 `stylers.model.xml` を同梱し、`npp-core::style` で
  初回のみ遅延解析して引く（色は `0xRRGGBB`、`fontStyle` は Notepad++ と同じビット）。
  字句解析は `npp-core::lexer` の行単位トークナイザで、行頭の `LexState`（ブロックコメント内 /
  複数行文字列内 / 三重引用符）を次行へ持ち越す。`npp-ui` は可視行のみをトークン化し、
  行頭状態を `LexCache` に保持して、編集時は `EditorState::version()` と `change_line()` により
  変更行以降のみ再レキシングする（ファイル全体の再解析を避ける）。
  これは Lexilla の完全移植ではなく簡易トークナイザであり、正規表現リテラル・複雑な字句・
  埋め込み言語・ヒアドキュメント等は不完全。`stylers.model.xml` の `fontName` / `fontSize` は
  未適用で、エディタは monospace 固定（グローバルフォント適用は将来）。
- **設定の保存形式**: ネイティブ形式は JSON（`~/.config/notepadpp-rs/config.json`、`$XDG_CONFIG_HOME` 優先）。
  `#[serde(default)]` により未知・欠落フィールドは既定値で読める。Notepad++ `config.xml` はサブセットのみ読み書きする。
- **正規表現エンジン**: Notepad++ は Boost.Regex を使うが、本プロジェクトは `regex` クレートを使う。
  後読み（lookbehind）・後方参照（backreference）・`\K` などは未対応で、必要になった時点で
  `fancy-regex` 等への差し替えを検討する。差異は `npp-core::find` のドキュメントに明記する。
- **ライセンス**: 上流コードの翻訳・移植部分は GPL-3.0-or-later を継承。各ファイル冒頭に上流の参照元をコメントで明記する。
