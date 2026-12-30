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
PowerEditor/src/Notepad_plus.cpp     npp-core::session / npp-core::backup       M6 実装済み（session.json / backup/）
ScintillaComponent/Buffer.*          npp-editor / npp-core に統合予定          一部
ScintillaComponent/FindReplaceDlg.*  npp-core::find + npp-ui::app              M2 実装済み（検索・置換・カウント）
ScintillaComponent/ScintillaEditView  npp-ui::editor_view                        M1 一部（検索ハイライトは M2、表示名テーブルは M3、構文ハイライトは M4 で参照）
ScintillaComponent/ScintillaCtrls.cpp  npp-ui::app（分割ビュー）                 M5 実装済み（2 ペイン・独立タブ）
functionList/*                       npp-core::outline + npp-ui                M5 実装済み（関数リスト。M7 で言語別ルール拡充、M12 でドキュメントマップ）
WinControls/TabBar/TabBar.*          npp-ui::app（タブバー）                    M0 一部
PowerEditor/src/stylers.model.xml    npp-core::style                            M4 実装済み（stylers.model.xml 解析）
PowerEditor/src/preferenceDlg.cpp    npp-ui（設定ダイアログ）                  M5 実装済み（npp-core::config 連携）
PowerEditor/src/localization.*       npp-core::localization                    M5 実装済み（英語既定・lang.json 上書き）
Plugins/ComparePlugin                npp-core::compare + npp-ui                M5 実装済み（LCS 行差分）
MISC/PluginsManager/PluginInterface.h  npp-plugin（Rust ネイティブ ABI + C ABI）  M6 新設、M13 で動的 .so 読み込みに対応
PowerEditor/src/WinControls/*        各ダイアログ（npp-ui）                    M5 一部（設定ダイアログのみ）
lexilla/*                            npp-core::lexer（行単位トークナイザ）      M4 一部対応（M14 で段階的に拡充中。完全移植は将来）
-                                    npp-app / gpui_platform（Wayland / X11）  M6 実装済み（既定 Wayland、--features x11）
PowerEditor/installer/*              profile.release / CI / パッケージング       M6 追加、M13 で tarball / release CI / cargo-deb メタデータ
```

`-` は上流に対応する C++ 実装が無い項目（例: GPUI バックエンド）を示します。

## マイルストーン

### M0: 土台（完了）
- Cargo ワークスペース、GPL-3.0 ライセンス、README、移植計画
- `npp-core`: 文書モデル、文字コード検出・変換、EOL、言語判定
- `npp-editor`: Rope ベースのバッファ、キャレット・選択、Undo/Redo、基本モーション
- `npp-ui`: GPUI ウィンドウ、メニューバー（表示）、タブバー、エディタ、ステータスバー
- ファイル開く・保存・名前を付けて保存（`rfd` GTK3 ダイアログ）
- ユニットテスト（コア・編集モデル）

### M1: 編集機能の充実（完了。word wrap は M7、矩形選択・複数キャレット・括弧対応・折りたたみは M8 で実装）
- エディタの仮想化（可視行のみ整形・描画）
- キャレットの自動スクロール、縦横スクロール、カスタムスクロールバー
- 行単位の EOL 保持（Scintilla の line-end モデル。混在 EOL をそのまま保存、Undo でも復元）
- タブ幅・タブ⇔スペース変換、インデント/アンインデント、自動インデント、行操作（複製・削除・上下移動）
- 現在行ハイライト（検索結果ハイライトは M2）
- ダーティタブを閉じるときの確認ダイアログ（Save / Don't Save / Cancel）
- ドラッグ＆ドロップでファイルを開く
- 対応済み: スクロールバーのドラッグ / トラッククリック（M16）、word wrap 本体（M7）
- 残差: クリップボードのリッチ化（現状はプレーンテキストのみ）

### M2: 検索・置換・移動（完了。インクリメンタル検索・検索マーク・ブックマークは M9 で実装）
- `npp-core::find`: リテラル / 正規表現（`fancy-regex`: 先読み・後読み・後方参照・`\K` 対応）、大文字小文字、単語単位、ループ、選択範囲内、後方検索
- 検索パネル（Find / Replace、オプションチップ、Find Next / Find Prev / Count / Replace / Replace All）
- 検索結果ハイライト（全一致を黄色、現在の一致を橙色で強調）とキャレット自動スクロール
- Go To Line（`GoToLineDlg.cpp`）
- 対応済み: インクリメンタル検索・検索マーク・ブックマーク（M9）、検索/置換履歴・Find in Files（M16・M27・M28）、Bookmark line / Purge for each search 相当（M36）、Boost.Regex の先読み・後読み・後方参照・`\K`（M31）
- 残差: Boost.Regex 固有構文の完全互換（`fancy-regex` 未対応構文は不正な正規表現としてエラー表示）

### M3: 設定・文字コード・言語（完了、一部持ち越し）
- 設定（`npp-core::config`）: `Config`（serde / JSON）と `config.xml` サブセットの読み書き、`apply_new_document`、最近使ったファイル管理
- 文字コード（`npp-core::encoding`）: `encoding_rs` による全コードページ対応、`Encoding`（`Utf8` / `Utf8Bom` / `Utf16Le` / `Utf16Be` / `Ansi` / `CodePage`）、`CODE_PAGES` 一覧、表現不能文字の `?` 置換と UTF-8 フォールバック保存
- 言語定義（`npp-core::language`）: `langs.model.xml`（96 言語）の同梱・遅延解析、拡張子・コメント構文・キーワード取得、`LANG_NAMES`（`_langNameInfoArray` 由来）、`detect_language`
- ステータスバーの EOL / 文字コード / 言語ドロップダウン、起動時の設定適用
- 対応（M11 で追加）: OEM/DOS コードページ（437, 720, 737, 775, 850, 852, 855, 857, 858, 860, 861, 862, 863, 864, 865, 869）を `npp-core::oem` の表で decode/encode。windows-949 は EUC-KR として扱う
- 後続で実装済み: 設定ダイアログ UI（M5）、ローカライズ（M5・M7・M37）、レクサー本体（M4・M14）

### M4: シンタックスハイライト（完了、一部持ち越し）
- スタイル（`npp-core::style`）: 上流 `stylers.model.xml` の同梱・初回のみ遅延解析（`quick-xml` / `StyleTable::embedded()`）、`LexerType`（93 レクサー）・`WordsStyle`（1783 件）・`WidgetStyle` の取得、`StyleDef` / `LexerStyle` / `StyleTable`、色（`0xRRGGBB`）と `fontStyle` ビット（`1` = bold / `2` = italic / `4` = underline）
- レクサー（`npp-core::lexer`）: 行単位トークナイザ、行頭の `LexState`（ブロックコメント内 / 複数行文字列内 / 三重引用符）の持ち越し、`TokenKind`、`langs.model.xml` の `instre1` / `instre2`（→ `Keyword`）・`type1`〜`type4`（→ `Type`）・コメント構文の利用、`LexerKind`（C 系 / Python / Hash 系 / Markup / CSS / Markdown）
- 描画（`npp-ui`）: `editor_view` で可視行のみトークン化、`stylers.model.xml` の前景色・bold・italic による `TextRun` 構築、行頭 lexer 状態の `LexCache` と `EditorState::version()` / `change_line()` による変更行以降のみの再レキシング
- 対応（M7 / M10 / M11 で追加）: 対応言語を 41 に拡充（コメント構文から `LexerKind` を自動判定）、`stylers.model.xml` の `fontName` / `fontSize` を適用（M10）、User Defined Language（M10）、フォントは設定のグローバルフォントに追従
- 残差: Lexilla の完全移植ではなく行単位トークナイザ（M14 で正規表現リテラル・複雑な字句・埋め込み言語・ヒアドキュメント等、M39 で CSS 専用トークナイザ・HTML/XML のタグ/属性/エンティティ色分け・キーワードクラス解決・Rust LIFETIME/MACRO・bash PARAM/SCALAR/HERE DELIM/HERE Q・Perl 変数/文字列補間・Perl 旧式パッケージ区切り・Perl 2部構成リテラルのデリミタ間コメント・Perl 同一行複数ヒアドキュメント・bash 複数行展開/複数 heredoc/文字列・heredoc 内補間・展開内外バッククォートコメント・YAML/JSON/TOML/Makefile/Batch/CMake/Properties・INI/PowerShell/Diff/VB 専用レクサー・印刷/Markdown の背景色描画を拡充済み。残るのはその他言語固有の細部、その他の専用レクサー状態、Diff の styles 7〜11 色分け・fold、VB の複数行文字列・fold、印刷 PDF の未収録グリフ/CJK フォールバック時の近似幅など）

### M5: エディタ UI の拡張（完了）
- 設定ダイアログ（`preferenceDlg.cpp`）: タブ幅・スペース・自動インデント・行番号表示・フォント・既定 EOL / 文字コード / 言語・エンコーディング検出・セッション記憶・最近使ったファイル数を `npp-core::config` へ保存。Apply で全タブへ反映し、`EditorView` の行番号表示を切り替える
- 分割ビュー（`ScintillaCtrls.cpp`）: Ctrl+\ で 2 ペイン。クリックでフォーカスを切り替え、ペインごとに独立したアクティブタブ・スクロール・キャレットを保持
- 関数リスト / アウトライン（`functionList`）: Ctrl+Shift+O。`npp-core::outline` が言語別ルールで関数・クラス・見出しを抽出し、`version` / `language` でキャッシュ。クリックで該当行へ移動（M10 で 17 種の言語ルールへ拡充）
- カラムエディタ: Alt+C。`npp-editor::insert_column` で選択行の同一カラムに文字列を挿入し、`\i` で連番（開始値・増分を指定）
- マクロ記録・再生: Ctrl+Shift+R / Ctrl+Shift+P。`npp-editor::MacroStep`（入力・Backspace・Delete・Enter・Tab・アンインデント・カーソル移動・Undo/Redo・行複製/削除/移動）を記録して再生
- メニューバーのドロップダウン: 全 13 メニュー（File / Edit / Search / View / Encoding / Language / Settings / Tools / Macro / Run / Plugins / Window / Help）を開閉し既存アクションを実行。Run（F5）は外部プログラム起動ダイアログ
- タブのドラッグ&ドロップ: タブの並べ替え、分割ビューのペイン間移動（`on_drag` / `on_drop`）
- 選択テキストのドラッグ移動: 選択範囲を掴んで別の位置へ移動（`npp-editor::move_selection_to`）
- 文字列比較（Compare プラグイン）: Alt+D / Tools メニュー。`npp-core::compare` の LCS 行差分。分割ビュー時は他ペインと比較し、色付きダイアログで `+ins` / `-del` / `=eq` を表示
- ローカライズ（`localization.cpp`）: `npp-core::localization` の文字列テーブル（既定は英語）。`~/.config/notepadpp-rs/lang.json`（例: `docs/lang.example.json`）で上書き。M7 で UI 文字列を網羅、M11 で UI 言語切替（`lang/*.json`）を追加
- 対応（M7 / M12 で追加）: ドキュメントマップ（M7 で追加、M12 で縮小テキスト描画へ改良）、word wrap 本体（M7）、ローカライズの全文字列網羅（M7）

### M6: プラグインと仕上げ（完了、一部持ち越し）
- プラグイン API（`npp-plugin` 新設）: Rust ネイティブの `Plugin` トレイト / `PluginRegistry` / `PluginContext`（本文テキスト・ファイル名・言語・選択範囲）。コマンドは Plugins メニューから実行し本文を変換。同梱プラグインは Whitespace（末尾/先頭トリム、タブ⇔スペース）、Sort（昇順/降順/重複除去）、Case（UPPER/lower/Title）、Line Tools（行番号付与/行逆順/空行削除）。動的 `.so` 読み込みは M13 で実装
- セッション保存・復元（`npp-core::session`）: タブ・カーソル位置・分割ビュー状態を `~/.config/notepadpp-rs/session.json` に保存し、引数なし起動時に復元。未保存タブ本文も切り詰めず全文を保持し、パスは非UTF-8も含めて復元できる。設定「Remember last session」に連動
- 自動保存・クラッシュ復旧（`npp-core::backup`）: 未保存文書を一定間隔で `~/.config/notepadpp-rs/backup/` に JSON 退避し、クラッシュ後の起動時に復旧。復旧内容はセッションへ保存し、保存済み/クリーンなタブのバックアップは削除。設定で有効/無効・間隔を指定（既定 7 秒）。別インスタンスが稼働中または `--new-instance` のウィンドウは共有セッション/バックアップを読み書きしない
- X11 バックエンド: 既定は Wayland のみ。`--features x11` で X11 も有効化（`gpui/x11` + `gpui_platform/x11`、`libxkbcommon-x11-dev` が必要）。既定ビルドは起動確認済み。X11 実環境（WSLg Xwayland `DISPLAY=:0`）で `--features x11` ビルドを起動し、ウィンドウ表示（`notepadpp-rs` ウィンドウ）・キー入力・Ctrl+S によるファイル保存を確認済み（CI にビルド検証ジョブあり）
- パッケージング: `[profile.release]`（opt-level 3 / LTO fat / codegen-units 1 / strip）で `cargo build --release` が約 25MB。GitHub Actions CI（`.github/workflows/ci.yml`）で fmt / build / test。README に release / `cargo-deb` / AppImage の手順。`--version` / `--help` 対応
- 対応（M13 で追加）: 動的プラグイン読み込み（C ABI `npp_plugin_vtable`、`plugins/reverse` 同梱）、Win32 / X11 の CI ビルド検証（`ci.yml` の `windows-build` / `x11-build` が success）
- 追加検証: Windows 実機で `.exe` の GUI 起動・ファイル表示・設定保存（`%APPDATA%\notepadpp-rs`）を確認。ユーザー単位インストーラは Inno Setup（`packaging/windows/notepadpp-rs.iss`、アイコン・バージョン情報埋め込み）で生成。関連付けテンプレート `.reg` も同梱

### M7: 持ち越し機能（完了）
- word wrap 本体: 可視行（visual row）モデルに統一し、折り返し時もスクロール・キャレット・マウス位置・選択・検索ハイライト・行番号が正しく動作（M33 で行分割を実測幅ベースへ改良）
- ドキュメントマップ（Ctrl+Shift+M）: 行の縮小表示とクリック移動、表示範囲インジケータ（M12 で縮小テキスト描画へ改良）
- レクサー拡充: 言語のコメント構文から `LexerKind` を自動判定し、対応言語を 41 に拡大（ブロックコメントを先に判定して `--[[` などに対応）
- ローカライズの全文字列網羅: メニュー・ダイアログ・検索パネル・設定項目・ステータスバーを `loc` 参照に統一

### M8: 編集の高度化（完了）
- 矩形選択（カラムモード）: Alt+ドラッグで列単位に選択し、削除・置換・コピーが可能（`npp-editor::rect_bounds`）
- 複数キャレット: Ctrl+Alt+↑↓ / Ctrl+クリックで追加し、入力・Backspace・Delete・貼り付けを全キャレットへ適用
- 自動補完: 2 文字以上の入力で言語キーワードと文書内の単語から候補を表示（Tab / Enter 確定、↑↓ 選択、Esc 閉じる）
- 括弧対応: 対応括弧のハイライト、Ctrl+B で移動、開き括弧の自動挿入、閉じ括弧のスキップ
- 折りたたみ: インデントから fold region を算出して可視行モデルで非表示化。ガターのマーカーと Ctrl+Alt+F / Alt+0 / Alt+Shift+0

### M9: 検索・ブックマーク・マクロの完成（完了）
- インクリメンタル検索: 検索欄の入力を監視し、アンカー位置から次の一致へ移動して全一致をハイライト
- ブックマーク: 行のマーク（`BTreeSet`）、前後移動（F2 / Shift+F2）、全解除、ガターのマーク
- 検索マーク: 「Mark All」で全一致を持続マーク、「Clear Marks」で解除（編集で自動解除）
- 名前付きマクロ: 記録の名前付き保存・複数管理・再生・削除（`~/.config/notepadpp-rs/macros.json`、`MacroStep` に serde）

### M10: レクサー・スタイルの本格移植（一部、M14 へ切り出し）
- `stylers.model.xml` の `fontName` / `fontSize` を適用（lexer DEFAULT → GlobalStyles → 設定のグローバルフォントの順。行の高さもフォントサイズに追従）
- 関数リストの全ルール: `npp-core::outline` を 17 種の言語別ルールへ拡充（C 系 / JS・TS / Python / Rust / Go / Ruby / Perl / Lua / SQL / Pascal / Tcl / VB / Batch / INI / TeX / Shell / Markdown）
- User Defined Language（UDL）: `userDefineLang.xml` と `udl/*.xml` を解析し、拡張子が一致する文書にキーワード・コメント・スタイルを適用（`npp-core::udl`、`Lexer::for_udl`、`LexerStyle::from_udl`）
- Lexilla の本格移植は規模が大きいため M14 として独立（簡易トークナイザで代替）

### M11: 設定・文字コードの完成（完了）
- 設定ダイアログの拡充: Backspace アンインデント、現在行ハイライト、自動補完、既定ディレクトリを追加
- OEM/DOS コードページ: `npp-core::oem` の表で 16 ページを decode/encode（`encoding_rs` は WHATWG 集合のみのため）
- 最近使ったファイル: File メニューに一覧表示・クリックで開く・消去
- ショートカット設定 UI: `config.keybindings` で上書きし起動時に適用（不正なキーは既定へフォールバック）
- UI 言語の切替: `lang/*.json` を列挙して選択し `config.lang` に保存

### M12: 出力・UI の完成（完了）
- 印刷: PDF 1.4 ライタ（`npp-core::pdf`）で A4・Courier 10pt・自動折り返し・複数ページを生成し、システムのビューアで開く。印刷プレビューも追加
- ズーム: エディタのフォントと行高を 40%〜400% で拡大縮小（Ctrl+= / Ctrl+- / Ctrl+0 / Ctrl+ホイール）
- タブ操作: ピン留め・タブ色のサイクル・幅に応じた複数行折り返し
- ドキュメントマップの改良: 行長の横棒から代表行テキストの縮小描画へ

### M13: プラグイン・配布の完成（完了）
- 動的プラグイン: `~/.config/notepadpp-rs/plugins/*.so` を `libloading` で読み込み、C ABI（`npp_plugin_vtable`）で実行。例プラグイン `plugins/reverse` を同梱
- 配布: `scripts/package-tarball.sh` で tarball を生成、`packaging/` に `.desktop` と SVG アイコン、`.github/workflows/release.yml` で `v*` タグ時に Release へ添付、`npp-app` に `[package.metadata.deb]`
- Win32 / X11: `--features windows` / `--features x11` を追加し、CI の `windows-build` / `x11-build` でコンパイルを検証。Windows は実機で GUI 起動を確認、X11 は WSLg Xwayland 上で起動・入力・保存を確認

### M14: Lexilla 相当のレクサー本格移植（完了）
- 全21段の subtask を実装。Lexilla 相当の字句解析をカバー。
- 簡易トークナイザを本格的なレクサーへ置き換える（優先度の高い言語から段階的、または tree-sitter 併用）
- 正規表現リテラル、複雑な字句、埋め込み言語、ヒアドキュメントなどの不完全さを解消
- 実装済み（行単位トークナイザ `npp-core::lexer` の拡充。すべて行頭状態を次行へ持ち越す）:
  1. JS/TS の正規表現リテラル `/…/flags` と数値リテラル（16/2/8 進・指数・接尾辞）
  2. Python の文字列プレフィックス（`f"…"` / `rb"…"` 等）、C 系の `#include <…>` ヘッダ名
  3. ヒアドキュメント（Shell / Perl / Ruby の `<<EOF` / `<<-EOF` / `<<'EOF'`）
  4. 埋め込み言語（HTML の `<script>` / `<style>`、PHP）
  5. テンプレート文字列（JS/TS の `` `…` ``、Shell のバッククォート）
  6. テキストブロック（Java / Kotlin / Scala / Groovy / Python / C# の `"""…"""`）、C++ raw 文字列 `R"(…)"`
  7. C# の verbatim / 補間文字列（`@"…"` / `$"…"`、`""` エスケープ）、PHP ヒアドキュメント `<<<EOT`
  8. C# の生文字列（`"""…"""`）、Lua の長文字列（`[[…]]` / `[==[…]==]`）
  9. Ruby / Perl の正規表現リテラル、SQL のドル引用文字列（`$$…$$` / `$tag$…$tag$`、SQL 専用レクサーで複数行対応）
  10. Rust のライフタイム（`'a` / `'static`）、Ruby の `%`-リテラル、Perl の引用リテラル（`q{…}` 等）
  11. Perl の 2 部構成リテラル（`s///` / `tr///` / `y///`）、複数行にまたがる C# verbatim 文字列
  12. C# の補間付き生文字列（`$"""…"""`、行をまたいで保持）
  13. Rust の raw 文字列（`r"…"` / `r#"…"#`、行をまたいで保持）、Go のバッククォート文字列
  14. Swift の複数行文字列（`"""…"""`）と raw 文字列（`#"…"#` / `#"""…"""#`）
  15. GDScript / Nim の `"""…"""`、D のバッククォート文字列、Raku の引用リテラル
  16. Haskell のネストしたブロックコメント（`{- … -}`）と D の `/+ … +/`
  17. Ruby の `=begin … =end`、Perl の POD（`=pod … =cut`）ブロックコメント
  18. D のトークン文字列（`q"(…)"` / `q"[…］"`）
  19. C++14 の `'` 桁区切り（`1'000'000`）、C++ ユーザー定義リテラル（`42_km` / `"hello"_s`）
  20. Shebang 行（`#!/usr/bin/env python`）をコメントとして扱う
  21. 文書コメント（`///` `##` `/** */`）を CommentDoc として通常のコメントと色分けを分離
  22. CSS 専用トークナイザ（`LexerKind::Css`）でセレクタ・プロパティ・値・`!important`・`@media`/`@`ルール・カスタムプロパティ・コメント/文字列を色分け（M39）
  23. HTML/XML のタグ・閉じタグ・属性名・属性値・文字参照・DOCTYPE・CDATA を個別トークン化（M39）
  24. キーワードクラス（`instre1` / `instre2` / `type1`〜`type8` / `substyle1`〜`substyle8`）を `WordsStyle.keywordClass` で解決し、`style_names()` へフォールバックする `LexerStyle::style_for_kind` を追加。`type5`〜`type8` を独立した `Type5`〜`Type8` として保持し、Rust・Lua・Go・SQL・Ruby・MSSQL・JSON 等の言語別キーワードクラスを正しいスタイルへ対応（M39）。Go は専用 `go` スタイル表を引くよう `Language::lexer()` の対応を追加
  25. Rust のライフタイムを `Lifetime`（`LIFETIME`）、識別子直後の `!` を `Macro`（`MACRO`、`!=` は演算子優先）に分離し、raw identifier `r#foo` を1識別子として扱う（M39）
  26. bash の `${...}` を `Param`（`PARAM`）、`$var` / `$1` / `$?` 等を `Scalar`（`SCALAR`）、バッククォートと `$(...)` を `Backtick`（`BACKTICKS`）、heredoc のデリミタ/終端を `HereDelim`（`HERE DELIM`）・本文を `HereQ`（`HERE Q`）として色分けする。`<<<` here-string、算術内の `<<`、開始行の後続コード、`$()` 内コメントと `${...:-$(...)}` の境界を修正（M39）
  27. `WordsStyle.bgColor` が同じレクサー表の `DEFAULT` と異なるトークンの背景色をエディターで描画し、ダークテーマで背景を暗く前景を明るく補正してコントラスト比 4.5 以上を確保（M39）
  28. Perl の `$scalar` / `@array` / `%hash` / `*glob` を `SCALAR` / `ARRAY` / `HASH` / `SYMBOL TABLE` として色分け（`$#array`、`$Foo::Bar` / 旧式 `$Foo'Bar` のパッケージ付き、`@$ref` / `@{$ref}` 等。文字列内補間は item 32 で対応）（M39）
  29. bash の複数行 `$(...)` / `${...}` を `LexState::bash_expansion` で持ち越し、`Backtick` / `Param` のまま複数行を色分けする。代入 `x=$(...)` / `x=${...}`、`$'...'`、ネストしたバッククォート、展開内外 `#` コメントの `CommentLine` 分割（展開内バッククォート内と、展開外のトップレベル・ダブルクォート文字列内・補間 heredoc 内のバッククォート内で、行頭・空白/メタ文字後・バッククォート直後の `#` を含み、`${#var}` / `${var#pattern}` の `#` は除外）、展開内 `((` の算術深度漏れを修正（M39）
  30. 明示的背景色を印刷 PDF（`printOption` 0=画面色のときだけ背景矩形を描画、1/2/3 は描画せず、3 は背景付きトークンにも通常の前景補正を使う）と Markdown プレビューのコードフェンスへ反映（M39）
  31. bash の同一行に複数 heredoc（`<<A <<B`）がある場合にキューへ積み、本文・終端を指定順に処理する（M39）
  32. Perl の文字列（ダブルクォート）・バッククォート・補間ヒアドキュメント・`qq`/`qx`/`qr`・正規表現内の変数補間を `VAR IN STRING` 等の専用スタイルへ分割する（単一引用符・`q{}`/`qw()`・単一引用符ヒアドキュメントは非補間）（M39）
  33. YAML 専用レクサー（`LexerKind::Yaml`）を追加し、キー（`IDENTIFIER`）・コメント・クォート・数値・キーワード・`&anchor`/`*alias` と `!!str`/`!custom` タグ（`REFERENCE`）・文書マーカー（`DOCUMENT`）・ブロックリテラル（`|`/`>` と複数行 `TEXT` のインデント状態、数字インデント指定子の検証）・フローマッピング内キー（`{a: 1}`、`LexState::yaml_flow_stack` で複数行継続）・フロー複合キー（`{[a]: b}` 等とブロックレベルの複数行フローキー、閉じ行の `:` 有無による値降格ヒューリスティック）・単一行/複数行の `?` 明示キー（複数行ブロックノードと値側プレーン継続行のインデント追跡を含む）を色分けする（M39）
  34. JSON/JSON5 専用レクサー（`LexerKind::Json`）を追加し、プロパティ名（`PROPERTY NAME`）・エスケープシーケンス（`ESCAPE SEQUENCE`）・未閉文字列（`STRING EOL`）・URI/Compact IRI・`LD KEYWORD`・`ERROR` を色分けし、JSON はコメント無効・JSON5 はコメントと単一引用符/非引用キーを許可する（M39）
  35. TOML 専用レクサー（`LexerKind::Toml`）を追加し、テーブル（`TABLE`）・キー（`KEY`）・基本/リテラル/複数行文字列・エスケープ（`ESCAPE CHAR`）・数値・日時（`DATETIME`）・キーワード・`#` コメント・演算子・複数行配列/インラインテーブル状態・`ERROR` を色分けする（M39）
  36. Makefile 専用レクサー（`LexerKind::Make`）を追加し、ターゲット（`TARGET`）・レシピ行（`IDEOL`）・変数代入/参照（`$(VAR)` / `${VAR}`）・ディレクティブ・`define`〜`endef` 複数行状態・`#` コメント・演算子を色分けする（M39）
  37. Properties/INI 専用レクサー（`LexerKind::Props`）を追加し、行頭の `#` / `!` / `;` コメント（`COMMENT`）・`[section]`（`SECTION`）・`@` 行頭の既定値マーカー（`DEFVAL`）・最初の `=` / `:` によるキー（`KEY`）と代入演算子（`ASSIGNMENT`）を色分けする（M39）
  38. Batch 専用レクサー（`LexerKind::Batch`）を追加し、`REM` / `::` コメント（`COMMENT`）・ラベル（`LABEL`）・ラベル後（`AFTER LABEL`）・`@`（`HIDE SYMBOL`）・内部コマンド（`KEYWORDS`）・外部コマンド（`COMMAND`）・変数（`VARIABLE`）・演算子（`OPERATOR`）・`^` 継続状態・`set` 代入状態の継続行持ち越しを色分けする（M39）
  39. CMake 専用レクサー（`LexerKind::Cmake`）を追加し、コマンド（`COMMAND`）・パラメータ（`PARAMETER`）・ユーザー定義語（`USER DEFINED`）・制御キーワード（`IFDEF` / `WHILEDEF` / `FOREACHDEF` / `MACRODEF`）・変数（`VARIABLE`）・文字列と補間（`STRING D` / `STRING L` / `STRING R` / `STRING VARIABLE`）・数値（`NUMBER`）・`#` コメントと `#[[...]]` / `#[=[...]=]` ブラケットコメント（レベル一致・非ネストの複数行状態）・複数行文字列継続を色分けする（M39）
  40. PowerShell 専用レクサー（`LexerKind::PowerShell`）を追加し、`#` コメント・`<# ... #>` コメントストリーム・コメントヘルプキーワード（`.SYNOPSIS` 等）・単一/二重引用符文字列と here-string の複数行状態・`$var`・数値・演算子・キーワードクラス（`INSTRUCTION WORD` / `CMDLET` / `ALIAS` / `FUNCTION` / `USER KEYWORDS`）を色分けする（M39）
  41. Diff 専用レクサー（`LexerKind::Diff`）を追加し、`diff ` / `Index: `（`COMMAND`）・ファイルヘッダ（`HEADER`）・ハンク位置（`POSITION`）・追加/削除行（`ADDED` / `DELETED`）・変更行（`!` 行、`COMMAND`）・自由文コメント（`COMMENT`）を色分けする（M39）
  42. VB 専用レクサー（`LexerKind::Vb`）を追加し、`'` / `Rem` コメント（`COMMENT`）・文字列（`STRING`）・未閉文字列/日付（`STRING EOL`）・日付リテラル（`DATE`）・数値（`NUMBER`）・`instre1` キーワード（`WORD`）・プリプロセッサ（`PREPROCESSOR`）・演算子（`OPERATOR`）・識別子（`DEFAULT`）を色分けする（M39）
  43. LaTeX 専用レクサー（`LexerKind::Latex`）を追加し、`%` 行コメント（`COMMENT`）・`\begin{comment}` ブロックコメント（`COMMENT BLOCK`）・コマンド（`COMMAND`）・`\begin`/`\end` タグ（`TAG OPENING`/`TAG CLOSING`）・任意引数（`COMMAND OPTIONAL ARGUMENT`）・インライン/ブロック数式（`MATH INLINE`/`MATH BLOCK`）・verbatim（`VERBATIM SEGMENT`）・短コマンド（`SHORT COMMAND`）・特殊文字（`SPECIAL CHAR`）・構文エラー（`SYNTAX ERROR`）を色分けする（M39）
  44. MATLAB 専用レクサー（`LexerKind::Matlab`）を追加し、`%` 行コメント・`%{`/`%}` ネスト可能ブロックコメント・単一/二重引用符文字列・転置演算子・コマンド・`...` 行継続・数値・演算子・キーワード・識別子・`arguments` / class スコープ・括弧内 `end` を色分けする。Octave モード（`matlab_octave_mode`）では `#` コメント・`#{`/`#}` ブロック・`!` 演算子・二重引用符文字列の `\` エスケープと行継続・`arguments` 待ち無効化を反映する（M39）
  45. Fortran 専用レクサー（`LexerKind::Fortran`）を追加し、自由形式 `fortran` と固定形式 `fortran77` で `!` / 固定形式 `C`・`c`・`*` コメント（`COMMENT`）・コンパイラ指令と行頭 `#`（`PREPROCESSOR`）・単一/二重引用符文字列（`STRING` / `STRING2`）・未閉文字列（`STRING EOL`）・数値（`NUMBER`）・`instre1`/`instre2`/`type1` キーワード（`INSTRUCTION WORD` / `FUNCTION1` / `FUNCTION2`）・演算子（`OPERATOR`）・ドット演算子（`OPERATOR2`）・識別子（`IDENTIFIER`）・文ラベル（`LABEL`）・継続マーカー（`CONTINUATION`）を色分けする（M39）
  46. Lua 専用レクサー（`LexerKind::Lua`）を追加し、`--` 行コメント・`---` ドキュメントコメント（`COMMENT DOC`）・`--[[...]]` / `--[=[...]=]` 長括弧ブロックコメント（`COMMENT`）・長括弧文字列（`LITERAL STRING`）・単一/二重引用符文字列（`CHARACTER` / `STRING`、エスケープ・複数行継続・`\z`）・未閉文字列（`STRING EOL`）・数値（`NUMBER`）・キーワードクラス（`instre1` / `instre2` / `type1`〜`type6` / `substyle1`〜`substyle4`）・演算子（`OPERATOR`）・ラベル（`LABEL`）・`goto` ラベル・`$` プリプロセッサ（`PREPROCESSOR`）を色分けする（M39）
  47. Erlang 専用レクサー（`LexerKind::Erlang`）を追加し、`%` / `%%` / `%%%` コメント（`DEFAULT COMMENT` / `FUNCTION COMMENT` / `MODULE COMMENT`）・`type3`/`type4` ドキュメント語・`"..."` 文字列・`$c`/`$\n` 文字・`'...'` 引用アトム/ノード名・アトム・ノード名・変数・マクロ（`?MACRO` / `?'...'`）・レコード（`#rec` / `#'...'`）・基数付き数値/小数/指数・`instre1`/`instre2` キーワード・`-define`/`-module` 等のディレクティブ/属性・関数名/モジュール名・演算子を色分けする（M39）
  48. VHDL 専用レクサー（`LexerKind::Vhdl`）を追加し、`--` / `--!` / `/* ... */` コメント（`COMMENT` / `COMMENT LINE BANG` / `COMMENT BLOCK`）・`"..."` 文字列と `""` エスケープ・`STRING EOL`・`'x'` 文字リテラルと属性 `'`・基数付き/小数/指数数値・`instre1`/`instre2`/`type1`〜`type5` キーワード（大文字小文字無視）・拡張識別子 `\...\`・演算子（`<<...>>` と `?` を含む）を色分けする（M39）
  49. Verilog 専用レクサー（`LexerKind::Verilog`）を追加し、`//` / `//!` / `/* ... */` コメント（`COMMENT LINE` / `COMMENT LINE BANG` / `COMMENT`）・`"..."` 文字列とエスケープ・未終端文字列（`STRING EOL`）・基数付き/小数/指数の数値・`instre1`/`instre2` 等のキーワード/システムタスク（`INSTRUCTION WORD` / `KEYWORD`）・識別子・演算子・バックチックのコンパイラ指令（`` `define `` / `` `ifdef `` 等、`PREPROCESSOR`）・`` `protected `` 区間・複数行 `(* ... *)` 属性・条件コンパイル追跡（`ifdef`/`ifndef`/`elsif`/`else`/`endif`、`define`/`undef`/`undefineall`、非アクティブ区間 `Inactive`）を色分けする（M39）
  50. SQL 専用レクサー（`LexerKind::Sql`）を追加し、`--` / `#` / `/* ... */` / `/**`・`/*!` コメント（`COMMENT LINE` / `COMMENT` / `COMMENT DOC` と Doxygen キーワード）・単一/二重引用符文字列（`STRING2` / `STRING`、`''`・`""` エスケープ、複数行）・バッククォート/角括弧引用識別子（`QuotedIdentifier`）・Oracle `q'...'` クォート演算子（`QOperator` / `Q OPERATOR`）・ドル引用文字列（複数行）・数値（整数・小数・指数・符号・16進/2進）・大文字小文字無視の `instre1`/`instre2`/`type3` キーワード・SQL*Plus コマンド・ドット付き識別子・演算子を色分けする（M39）
- 未対応: 言語ごとの細部（言語別の演算子・型・専用語の色分け、レクサー固有の細かな字句等）

### M15: メニューの作り込み（完了）
- 全 13 トップメニューの項目整備、`✓` チェック表示、区切り線、Window のタブ一覧、Help の About ダイアログ
- ツールバーは設けず、メニューバーのドロップダウンから既存アクションを実行する

### M16: 未実装 UI 機能の実装（完了）
- 右クリックのコンテキストメニュー（エディタ）、縦スクロールバーのドラッグ / トラッククリック
- 検索・置換の履歴（`config.find_history` / `replace_history`）、Find in Files（`npp-core::find_in_files`）
- スマートハイライト（選択語の出現を強調）、変更履歴マーク（未保存の変更行をガターに表示）
- 全画面（F11）と集中モード（chrome を隠す）、フォルダツリー（View の「フォルダを開く…」）
- スタイル設定 UI（`stylers.json` の色・フォント上書き）
- 未対応: 常に手前（always on top）は GPUI 0.3.0 に API が無いため未実装

### M17: Run メニュー（完了）
- Run ダイアログ（F5 / Run メニュー）でコマンドを入力し、`sh -c` で外部プログラムを起動

### M18: Markdown プレビュー（完了）
- `langs.model.xml` に `markdown`（拡張子 `md` / `mdown` / `markdown`）を独自登録（上流モデルに無い）
- `pulldown-cmark` 0.12 で CommonMark / GFM を解析し、イベント列を `MdBlock` へ変換して GPUI 要素で描画
- 見出し・段落・太字 / 斜体 / 取り消し線・インラインコード・コードブロック（言語ラベル付き）・引用・箇条書き（番号付き / タスクリスト / ネスト）・テーブル・水平線・リンク・画像（M32 で実表示）に対応
- View メニュー / Alt+P で分割ペインのプレビューをトグル（フォントはエディタ設定と CJK フォールバックを共有）
- 画像の実表示（ローカル画像のクリック拡大表示を含む）・数式レンダリング・コードブロック内のシンタックスハイライトは M32 で追加
- 文書内アンカーリンク（`[text](#heading)`）のクリックで該当見出しへプレビュー内スクロール（GitHub 互換に近いスラッグ生成・重複サフィックス・URL エンコード対応。見出し末尾の明示 ID 属性 `{#id}` は表示テキストから属性部分を除いて描画し、正規化した明示 ID を自動スラッグより優先使用。明示 ID は自動スラッグより先に予約し、重複明示 ID は最初の見出しを採用して後続は自動スラッグへフォールバック、空 ID・不正記法 `{#}` は無視。外部 URL は従来どおり安全なスキームのみ OS で開く）

## 設計上の判断メモ

- **テキスト内部表現**: LF 正規化した UTF-8 を `ropey::Rope` に保持し、行ごとの EOL を `line_endings` に別持ちする。
  編集で改行を挿入した行は文書の代表 EOL（最初に検出した EOL）を使い、削除した行の EOL は Undo 用に Edit へ保存する。
  EOL モード変更時は全行をその EOL に変換する。
- **文字インデックス**: 編集モデルは char 単位（`Rope` の char index）。GPUI 境界（IME・選択通知）は UTF-16。
  書記素クラスタ単位の移動は M1 で `unicode-segmentation` を使い導入する。
- **ANSI とコードページ**: `Ansi` は Windows-1252（既定 ANSI コードページ）として扱う。WHATWG のコードページは
  `encoding_rs`（WHATWG エンコーディング集合）に委ねる。WHATWG に無い Notepad++ の OEM/DOS コードページ
  （437, 720, 737, 775, 850, 852, 855, 857, 858, 860, 861, 862, 863, 864, 865, 869）は `npp-core::oem` の
  対応表（Python のコーデックから生成）で decode/encode する。windows-949 は EUC-KR として扱う。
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
  これは Lexilla の完全移植ではなく行単位トークナイザであり、M14/M39 で正規表現リテラル・
  複雑な字句・埋め込み言語・ヒアドキュメント・CSS/HTML/XML・言語別キーワードクラス・
  Rust/bash 専用トークン・明示的背景色描画まで拡充済み。残差は
  `docs/upstream-deviations.md` の構文ハイライト節を参照。`stylers.model.xml` の
  `fontName` / `fontSize` は適用済みで、空の場合は設定のグローバルフォントを使い、行の高さも
  フォントサイズに追従する。User Defined Language（`npp-core::udl`）にも対応する。
- **設定の保存形式**: ネイティブ形式は JSON（`~/.config/notepadpp-rs/config.json`、`$XDG_CONFIG_HOME` 優先）。
  `#[serde(default)]` により未知・欠落フィールドは既定値で読める。Notepad++ `config.xml` はサブセットのみ読み書きする。
- **正規表現エンジン**: Notepad++ は Boost.Regex を使うが、本プロジェクトは `fancy-regex` を使う。
  通常パターンは内部で `regex-automata` / `regex-syntax` の高速経路、先読み・後読み（可変長を含む）・
  後方参照（番号・名前）・`\K` はバックトラック経路で処理する。置換の `$1` / `${name}` は
  一致時のキャプチャ文脈のまま ASCII のキャプチャ名規則で展開する（`$1円` はグループ 1 + `円`）。
  範囲検索は範囲先頭〜終端のスライスに `RegexInput::range` を適用するため、後読みは範囲開始より前を
  参照でき、先読みは Scintilla/Boost と同じく範囲終端までに制限される（optimizer の有無に依存しない）。
  Boost.Regex の全構文と同一ではなく、未対応構文は不正な正規表現、バックトラック上限超過は
  `FindError::RegexRuntime` として Find/Replace in Files を含む全経路でエラー表示する。
- **分割ビューのフォーカス管理**: 2 ペインはそれぞれ独立したアクティブタブ・スクロール・キャレットを持つ。
  クリックしたペインが操作対象（フォーカス中）になり、キーボード入力・メニューアクションはそのペインへ適用する。
  分割ビュー時の文字列比較は、他ペインの文書を比較対象にする。
- **行差分の方式**: `npp-core::compare` は LCS（最長共通部分列）による行差分で `+ins` / `-del` / `=eq` を返す。
  行数が多い文書では計算コスト（O(N×M)）が増えるため、比較対象行数に上限を設けて打ち切るフォールバックを用意する。
- **ローカライズのキー方式**: UI 文字列は `npp-core::localization` の文字列テーブルをキーで参照し、既定は英語。
  `~/.config/notepadpp-rs/lang.json` があれば上書きする。メニュー・ダイアログ・通知・ツールチップ・
  入力プレースホルダ・パネル見出し・日時名まで 735 キーを英語テーブルと同梱日本語訳（`docs/lang.example.json`）
  で管理し、全キーの日本語存在とプレースホルダ個数一致をテストする。ログ出力・内部 ID・設定キー・
  エンコーディング名/フォント名/言語自己名称・OS エラー原文は翻訳対象外。
- **プラグイン ABI の設計方針**: Notepad++ のプラグイン ABI（`MISC/PluginsManager/PluginInterface.h`）は Win32 / C++
  依存のため、本プロジェクトは Rust ネイティブの `Plugin` トレイトを新設する（`npp-plugin`）。プラグインは
  `PluginRegistry` に登録し、`PluginContext`（本文テキスト・ファイル名・言語・選択範囲）を介して本文を読み書きする
  コマンドを Plugins メニューから実行する。同梱プラグインはアプリへリンクする形で提供し、加えて
  `~/.config/notepadpp-rs/plugins/*.so` を C ABI（`npp_plugin_vtable`）で動的読み込みする（`libloading`）。
- **セッションとバックアップの保存先・復旧順序**: セッションは `~/.config/notepadpp-rs/session.json` に
  タブ（パス / 未保存本文全文）・カーソル位置・分割ビュー状態を保存し、引数なし起動時に復元する
  （設定「Remember last session」に連動）。自動保存は未保存文書を `~/.config/notepadpp-rs/backup/` へ JSON 退避し、
  起動時にセッション復元の**後**でバックアップを読み込んで復旧する。復旧した内容はセッションへ保存し直し、
  保存済み / クリーンなタブのバックアップは削除する。
- **リリースプロファイルと CI**: `[profile.release]` は opt-level 3 / LTO fat / codegen-units 1 / strip とし、
  `cargo build --release` のバイナリは約 25MB。`.github/workflows/ci.yml` が fmt / build / test を実行する。
  配布は `scripts/package-tarball.sh`（tarball）・`cargo-deb`・AppImage（linuxdeploy 等）を想定し、
  `release.yml` が `v*` タグで Release へ添付する。`--features x11` / `--features windows`
  （`gpui/windows-manifest`）で各バックエンドを有効化し、CI の `x11-build` / `windows-build` が
  コンパイルを検証する。X11 は WSLg Xwayland で起動・入力・保存を確認済み、Windows は実機で
  GUI 起動を確認済み（Windows の ACL/ショートカット/印刷/シェル統合/関連付けは個別検証が残る）。
- **Markdown プレビュー**: 上流 Notepad++ に Markdown プレビューは無いため、`marktext` の分割ペインレビューを参考にした独自機能。本文は `pulldown-cmark` のイベント列を `npp-ui::markdown_preview` の `MdBlock` / `Run`（インライン書式は `TextRun` のフォントウェイト・斜体・下線・背景色）へ変換し、GPUI 要素として描画する。WYSIWYG ではなく、ソースを編集する左ペインと読み取り専用の右ペインの分割表示。ローカル画像はクリックでモーダル拡大表示し、拡大ビューアではドラッグでパン、ホイールでカーソル基準のズーム（Ctrl+= / Ctrl+- は中央基準、Ctrl+0 で等倍フィットへリセット）ができる。クリック・再クリック・背景クリック・Esc で閉じる（文書切替・再読込・内容編集でリセット）。文書内アンカーリンク（`[text](#heading)`）は `MarkdownScrollState` の `ScrollHandle` で該当見出しブロックへプレビュー内をスクロールし、見出し先頭を可視領域上部へ寄せる（スクロール位置は文書切替・再読込・プレビュー OFF でリセット（同一文書内の編集による再レンダリングでは保持））。スラッグは小文字化・Unicode 文字/数字/`_`/`-` 保持・その他記号除去・空白→`-`、重複は GitHub と同様に `-1`, `-2` を付与し、リンク先の `%XX` エンコードと大文字小文字を正規化して解決する。見出し末尾の明示 ID 属性 `{#id}` は表示テキストから属性部分を除き、正規化（`%XX` デコード・小文字化・空白→`-`、Unicode/記号は保持）した明示 ID を自動スラッグより優先してアンカー ID に使用する。明示 ID は自動スラッグより先に予約するため、自動スラッグと衝突した場合は明示 ID の見出しが勝ち、自動スラッグ側は `-1` 等へ退避する。同一の正規化済み明示 ID が重複した場合は最初の見出しが採用し、後続は自身の自動スラッグへフォールバックする。空 ID・制御文字・不正記法（`{#}` 等）は無視して自動スラッグを使う。`#heading` 形式の文書内アンカーのみを内部スクロール対象とし、`#` の無い相対リンクや `javascript:` / `file:` 等は開かず、http/https/mailto/ftp のみ OS の URL オープナへ渡す。リンク付き画像は文書内アンカーまたは安全な URL ならリンクを優先し、それ以外は拡大表示する。
- **ライセンス**: 上流コードの翻訳・移植部分は GPL-3.0-or-later を継承。各ファイル冒頭に上流の参照元をコメントで明記する。

### M19: 上流機能の追補（完了）
- **テーマ切替**: `npp-ui::theme` を `Palette`（ライト / ダーク）と実行時アクセサへ再構成し、設定「テーマ」でライト・ダーク・システム追従を選択（`npp-core::config::ThemeMode`、`config.json` の `theme`、`config.xml` の `DarkMode` と相互変換）。ダーク時は UI クローム・ダイアログ・エディタ背景を切り替え、明るすぎる/暗すぎる構文色は可読性のため自動調整する。
- **スペルチェック**: `npp-core::spell` に内蔵英語辞書（基本語彙 + ソースコードキーワード）と外部辞書ローダ（`spell/*.dic` / `spell.txt` / `/usr/share/dict` / Hunspell `.dic`）を追加。編集画面は可視行の誤りを赤下線で示し、右クリックメニューに編集距離 2 以内の修正候補を表示してクリックで置換する。設定「Spell check」で有効化（既定オフ、`config.json` の `spell_check`）。
- **設定ダイアログ拡充**: 表示（Display）セクションに右端マージン（edge_column）、最終行以降スクロール（scroll_beyond_last_line）、複数行タブ（multi_line_tab）、折り返しマーカー（show_wrap_marker）の 4 項目を追加。各項目は `config.json` で永続化し、`config.xml` の `<GUIConfig name="Edge">` と相互変換。設定ドラフトはダイアログの Apply で反映される。
- **レクサー改善（Lexilla 本格移植へ向けて）**: `npp-core::lexer` を単一ファイルからサブモジュール化（`lexer/mod.rs` + `lexer/langs.rs`）。`LexerKind` を `pub` にし、`langs.rs` に言語ごとの上書きテーブル（explicit_kind, is_cl_like_override, is_no_comment_but_highlight）を追加。`lexer_kind` 関数を再構成して上書きを優先適用。ハイライト対応言語数を 6 → 85 に拡大（当時 `ada`/`haskell`/`lua`/`sql` を CLike へ統合、後により `lua` と `sql` は専用レクサーへ移行。`diff`/`nfo` 等に基本 HL 追加）。JS/TS のテンプレートリテラル（バッククォート文字列）を認識。当初予約していた `css_properties` は後に `LexerKind::Css` として実装（M39）。
- **プラグイン API 拡充**: 内蔵プラグインを 4 → 7 に増加（Statistics: 文字数/単語数/行統計、Encode/Decode: Base64・URL 変換、Join/Split: 行結合・CSV 整形）。Plugins メニューをプラグイン名ごとにグループ化して表示。`PluginContext` に選択範囲（selection）を引き渡すようにし、プラグインが選択テキストのみを処理できる。動的プラグインの C ABI vtable は維持。
- **補助パネル / ワークスペース / IPC / リモート / 印刷 / マクロ**: クリップボード履歴と文字パネル（`npp-ui`）、ワークスペース（`npp-core::workspace`、`.npp-work`）、マルチインスタンス IPC（`npp-core::ipc`、Unix ドメインソケット）、FTP/SFTP リモートファイルブラウザ（`npp-core::remote`）、印刷設定（`npp-core::pdf::PrintSettings`）、マクロの Cut/Copy/Paste 記録（`npp-editor::MacroStep`）を追加。

### M20: UX・パフォーマンス・編集機能（完了）
- **複数カーソル / カラム編集**: Ctrl+Alt+クリックで追加、Enter / Tab / 文字入力 / Backspace / Delete を全カーソルへ適用。
- **検索パネル UX**: Count 実行時にマッチ件数を表示し、検索時に自動クリア。
- **ファイル変更検知**: `npp-core::filewatch` のポーリングで外部変更を検出（描画フレームでの `metadata` 呼び出しは 500ms にスロットル）。
- **フォルダツリー操作性**: 右クリックのコンテキストメニュー（新規ファイル / 新規フォルダ / ファイルマネージャで開く）。
- **ナビゲーション履歴**: Alt+←/→ で前後のカーソル位置へ移動。
- **パフォーマンス**: `lex_lines` の二重トークン化解消、折り畳み計算の O(n²)→O(n) 化と全行 `String` 確保の廃止、`examples/bench.rs` を追加。

### M21: 未移植領域の追補（完了）
- **UDL マネージャ UI**: `UdlDef::to_xml` / `UdlTable::save_udl` / `delete_udl` を追加し、Language メニュー「Define your language…」から一覧・削除・新規作成。`udl/<name>.xml` に保存。
- **スペルチェックの affix 展開**: `AffixRules::parse` で Hunspell `.aff` の `SFX`/`PFX` を解析し、`.dic` と同じ場所の `.aff` で活用形を展開。
- **レクサーのキーワードクラス拡張**: `TokenKind` に `Keyword2` / `Type2`〜`Type4` を追加し、`instre2` / `type2`〜`type4` / `type5`〜`type8` を対応するスタイル名へマップ。
- **変更履歴ナビ / 文書統計**: Alt+↓/↑ で変更行へ移動・履歴クリア。Tools メニューの統計ダイアログで行/単語/文字/段落/選択を表示。

### M22: さらに上流へ寄せる（完了）
- **FTP ブラウザの実用化**: セッション保持・ディレクトリ一覧/移動・ダウンロードしてタブで開く・アップロード・削除・接続プロファイルの保存。
- **SFTP 対応**: `npp-core::remote::SftpSession` と共通の `RemoteSession`（FTP/SFTP）を追加。依存は Rust 実装の `russh`（暗号バックエンドは `ring`、AES CTR/GCM・SHA-1・DH・ECDSA/RSA 鍵に絞った最小フィーチャー。`ring` のビルドに C コンパイラが必要）と `russh-sftp`、Tokio（`rt`/`time`/`net`）、`ssh-key` の `encryption` フィーチャーと `pkcs8` の `encryption`/`sha1-insecure`/`3des` フィーチャー等（パスフレーズ付き OpenSSH/PEM/PKCS#8 秘密鍵の復号用。`russh` の `key-encryption` は PPK 対応の `argon2 ^0.6` が安定版で解決できないため有効にせず、`ssh-key/encryption` と `pkcs8/encryption` 系のみ追加して Cargo.lock に `bcrypt-pbkdf`・`blowfish`・`pkcs5`・`scrypt`・`salsa20` を追加。レガシー暗号復号のため `aes`・`cbc`・`des`・`rc2`・`md-5`・`md2`・`sha1`・`rc4` 等を直接依存に追加）。SSH パスワード認証と、`RemoteConnection::key_path` による秘密鍵ファイル（OpenSSH/PEM/PKCS#8）の公開鍵認証（Ed25519/RSA/ECDSA P-256/P-384/P-521。非暗号鍵は `russh::keys::load_secret_key` を使用し、パスフレーズ付き暗号化 OpenSSH 鍵は `RemoteConnection::key_passphrase`（`#[serde(default)]` で空文字既定）による `ssh-key` の `decrypt`、暗号化 PEM は従来の `Proc-Type: 4,ENCRYPTED`/`DEK-Info`（EVP_BytesToKey MD5 + AES-128/192/256-CBC・DES-EDE3-CBC・DES-CBC・RC2-CBC/RC2-40-CBC/RC2-64-CBC。RC2 の effective key bits は OpenSSL 互換で RC2-CBC=128、RC2-40-CBC=40、RC2-64-CBC=64）、暗号化 PKCS#8 は `pkcs8`/`pkcs5` の PBES2（PBKDF2 HMAC-SHA1/SHA-2・scrypt、AES-CBC・3DES-CBC）に加え PBES1（PBKDF1 MD2/MD5/SHA-1 + DES-CBC・RC2-CBC 64bit effective）と PKCS#12 PBE（SHA-1 KDF + 3-key/2-key 3DES-CBC・128/40-bit RC2-CBC・128/40-bit RC4）で復号。その他の未知暗号は明確なエラーで拒否）、`RemoteConnection::use_ssh_agent`（`#[serde(default)]` で既存プロファイルは false）による ssh-agent 公開鍵認証に対応。認証方法の優先順位は鍵ファイルパス > ssh-agent > パスワードで、鍵ファイルパスが空なら ssh-agent 指定時に agent 認証、両方未指定なら従来どおりパスワード認証。鍵/agent 認証ではパスワードを送信しない。鍵ファイルの不在・ディレクトリ指定・不正パス・読み込み失敗・パスフレーズ未指定・誤ったパスフレーズは分かりやすいエラーで拒否し、パスワードと鍵パスフレーズはログ/エラーに出さない（`RemoteConnection` の Debug でもマスク）。鍵ファイルパス・鍵パスフレーズ・ssh-agent 指定は SFTP のみ許可し、FTP では保存前（クイック接続解決）・接続 API の両方で拒否する。鍵ファイルの存在・通常ファイル確認は接続時に検証する。`~/` 展開対応。ssh-agent は Unix で `SSH_AUTH_SOCK`、Windows で OpenSSH agent の名前付きパイプ（`\\.\pipe\openssh-ssh-agent`）に接続し、agent から取得した Ed25519/RSA/ECDSA などの plain identity を順に試行する（証明書 identity は未対応でスキップ）。`SSH_AUTH_SOCK` 未設定/空・ソケット不在・identity なし・証明書 identity のみ・署名失敗・認証拒否は分かりやすいエラーにし、パスワードをエラー/ログに含めない。Windows の Pageant は未対応。ホスト鍵は `~/.ssh/known_hosts`（ハッシュ化ホスト名対応）と照合し、変更された鍵・読み取り不能/破損した known_hosts は常に接続を拒否する（エラーに鍵種別・SHA256 フィンガープリント・known_hosts パスを表示）。未知のホスト鍵は既定の `RemoteSession::connect` / `SftpSession::connect` では拒否する（自動学習なし）。UI が使う `connect_interactive` は未知鍵を `HostKeyChallenge` として返し、確認ダイアログで鍵種別・SHA256 フィンガープリント・known_hosts パスを提示して、ユーザーが明示的に承認した場合のみ `HostKeyChallenge::trust` で known_hosts に追記してから厳格接続をやり直す（TOFU）。拒否・キャンセル・背景クリック・Esc では接続せず known_hosts を変更しない。追記は既存エントリを保持し末尾改行を補完、重複エントリを書かず、ファイルロックで同時追記を直列化し、新規ディレクトリを Unix 0700・ファイルを 0600 で作成し、危険なホスト名や変更鍵、書き込み失敗時はエラーにして接続しない。追記は平文ホスト名形式で、既存のハッシュ化エントリも保持・照合する。レガシー `ssh-rsa`（SHA-1 署名）は host key の preferred key から除外し、RSA ユーザー鍵認証でも `server-sig-algs` がレガシー `ssh-rsa` のみを示すサーバーは拒否する（非 RSA 鍵では呼び出さない。パスフレーズ付き RSA 鍵でも同じ rsa-sha2 方針）。ssh-agent の RSA identity でも rsa-sha2 を強制し、レガシー SHA-1 にはフォールバックせず、レガシーのみのサーバーでは RSA identity をスキップする（非 RSA identity があれば試行）。SFTP セッションは専用のシングルスレッド Tokio ランタイムを保持し、接続全体 60 秒（TCP+SSH 15 秒・認証 30 秒・チャネル/初期化 30 秒）・各操作 30 秒のタイムアウト付きで `block_on` する。ディレクトリ一覧は `READDIR` を逐次処理して 10 万件上限を超えた時点で打ち切り、パスは結合後も長さ・NUL/制御文字/`\`/`..` を検証し、`pwd` は絶対パスのみ採用する。ダウンロードは 64 MiB 上限、アップロードは一時ファイルへ書いて `posix-rename`（未対応時は `rename`）で置換し、失敗時は一時ファイルを削除する。削除、mkdir/rmdir は `russh-sftp` の原始セッション操作で提供。UI のクイック接続はプロトコル（FTP/SFTP）トグル（切替時は既定ポート 21/22 に連動し、カスタムポートは保持）、ポート、接続先ディレクトリ（`remote_dir`）、鍵ファイルパスの入力欄、鍵パスフレーズ欄（`TextInput` のマスク表示、入力値を trim せず保持）、ssh-agent トグルを備え、プロファイルのラベルに `プロトコル://ホスト:ポート` を表示する。ポート/`remote_dir` 欄が空のときは同名既存プロファイル（同一プロトコル）の値を維持し、空欄か該当プロファイルなしなら既定値（ポート 21/22、`/`）を使う。鍵ファイル欄・パスフレーズ欄と ssh-agent トグルは認証情報として扱い、空欄・オフなら常にパスワード認証（既存プロファイルの鍵パス・パスフレーズ・agent 指定は引き継がない）。プロファイルは `remote-connections.json` にパスワードと鍵パスフレーズを平文で保存する（マスターパスワードによる暗号化はしない）。既存の FTP プロファイル（protocol/port 欠落・key_path/key_passphrase/use_ssh_agent なしを含む）は FTP/21・空の鍵パス・空のパスフレーズ・use_ssh_agent=false として読み込む。ダウンロードキャッシュは `<config_dir>/remote-cache/` を 0700、ファイルを 0600 で保存し、リモートファイル名は単一コンポーネントを検証してパストラバーサルを拒否する。ネットワークなしの単体テストでプロトコル選択・既定ポート・プロファイル互換/保存（key_passphrase/use_ssh_agent の後方互換・Debug マスクを含む）・クイック接続のポート/`remote_dir`/鍵パス/パスフレーズ/agent 解決・プロトコル切替時のポート連動・鍵パス検証・鍵ファイル読み込み（Ed25519/RSA/ECDSA、不在・ディレクトリ・不正内容、暗号化 OpenSSH 鍵・従来 PEM・PKCS#8 鍵（PBES2/PBES1/PKCS#12、DES-CBC・RC2-CBC/RC2-40/RC2-64・DES/RC2 PBES1（MD2/MD5/SHA-1）・3DES/2DES/RC2/RC4 PKCS#12 を含む）の復号成功・パスフレーズ未指定・誤パスフレーズ・不正/非対応 PEM/非対応 PKCS#8 アルゴリズム）・認証方法の優先順位・ssh-agent の `SSH_AUTH_SOCK` 未設定/空・ソケット不在・ローカルモック agent の identity なし・RSA ポリシー（レガシー SHA-1 を選ばない）・FTP での鍵パス/パスフレーズ/agent 拒否・パスワード/パスフレーズ非漏洩・パス処理・FTP 一覧パース・SFTP 属性変換・時刻整形・known_hosts 照合（一致/未知/変更）と確認付き TOFU（鍵種別/SHA256 フィンガープリント表示文字列、承認後の追記と再検証、拒否時不変、重複防止、変更鍵拒否、末尾改行補完、書き込み失敗時拒否、ハッシュ化エントリ保持、危険ホスト名拒否、Unix パーミッション）を検証し、`cargo test -p npp-core remote::` で実行できる。SSH 証明書認証、Pageant、FTPS/TLS、その他の未知暗号、実 SFTP サーバー接続テストは未対応。
- **空白・行末記号の表示**: View → Show Whitespace / Show End of Line。スペース/タブ/行末を記号でオーバーレイ描画（レイアウト不変）。
- **ブレース対応スマートインデント**: 開きブレース後でインデント増、`{|}` 間の Enter で行分割、閉じブレースでデデント。
- **括弧自動補完の設定トグル**: `auto_close_brackets`（既定オン）。
- **MCP サーバ（`npp-mcp`）**: ファイルを直接編集する JSON-RPC/stdio サーバ。`read_file` / `write_file` / `edit` / `replace_string` / `replace_lines` / `replace_range` / `insert_at` / `search` / `list_dir` / `open_file` を提供し、ツールの `annotations` で mcpproxy の read/write/destructive に振り分けられる。`edit` は OpenCode の edit ツールの一致・正規化・EOL保持アルゴリズムを移植したもの。AI エージェントがシェルエスケープを避けて編集するために使う。

### M23: 上流差分の追補（設定・描画・検索）
- **Large File Restriction の実適用**: `Config::large_file_policy_for` を追加し、閾値超過ファイルでは構文着色・折り返し・自動補完・括弧一致・スマートハイライト・クリック可能リンクを上流 `Buffer.cpp` と同じ条件で制限（`EditorView::set_large_file_policy`、開く/保存/名前を付けて保存/再読込/設定適用で再評価）。
- **エディタ描画**: 動的行番号幅（`line_number_dynamic_width`）、ブックマーク余白 OFF 時のガター幅詰め、フォルダマーカー種別（box/simple/arrow/circle/none）、XML/HTML のタグ・属性一致ハイライト（`npp-core::tag_match`、`tag_match_highlight` / `tag_attr_highlight`）。
- **タブバー上級設定**: `Draw top bar`（アクティブタブ上部のバー）と `Reduce`（タブバー高さ）を設定 UI・`config.xml` に追加。
- **設定 / config.xml 相互変換**: `langsExcluded` の `gr0..gr12` ビットマスク、`Print` 要素の余白、`TagsMatchHighLight`（`HighLightNonHtmlZone` 含む）、`folderMarkStyle`、`TabBar drawTopBar/reduce` を読み書き。
- **Recent Files サブメニュー**: `recent_files_in_submenu` 有効時、File メニュー内にホバー/クリックで開く `Recent Files ▸` サブメニューを表示。
- **Find in Files フィルタ**: `npp-core::find::FileFilter` を追加（`*.rs !*.bak`、`!\dir`、`!+\dir` 相当）。Find in Files パネルにフィルタ欄を追加し、ディスク走査と未保存バッファの両方に適用。

### M24: 印刷の上流追補
- **PDF 印刷**: `PrintSettings` を上流 `Parameters.h` の `PrintSettings` 相当へ拡張（行番号、フォームフィード改ページ、printOption、ヘッダー/フッター左右中央、ヘッダー/フッターフォント名・スタイル・サイズ）。`npp-core::pdf` がヘッダー/フッターのトークン展開（`$(FULL_CURRENT_PATH)` / `$(FILE_NAME)` / `$(NAME_PART)` / `$(EXT_PART)` / `$(CURRENT_DIRECTORY)` / `$(CURRENT_PRINTING_PAGE)` / `$(SHORT_DATE)` / `$(LONG_DATE)` / `$(TIME)`）、行番号ガター、フォームフィード（`\x0C`）改ページ、表題付き PDF を生成。
- **印刷ダイアログ / Preferences**: Print ダイアログに用紙・フォントサイズ・余白・行番号・フォームフィード・印刷オプション・ヘッダー/フッター 6 欄・ヘッダー/フッターフォントサイズを追加。Preferences の Print セクションに行番号・フォームフィードを追加。
- **印刷プレビュー**: 実際の設定・ヘッダー/フッター・行番号を反映した 1 ページ目（構文色なしのプレーンテキスト）と総ページ数を表示。
- **config.xml**: `<GUIConfig name="Print">` の全属性（lineNumber / formFeedPageBreak / printOption / header* / footer* / headerFont* / footerFont* / marge*）を相互変換。
- ページ範囲印刷（From/To、空欄で先頭/末尾、1ベース、逆順は正規化）を Print ダイアログと PDF に追加。
- 本文はエディタフォント（`PrintContext::font_family`）、ヘッダー/フッターは設定フォント名・スタイルをシステムフォントから `fontdb` と内蔵 SFNT パーサーで解決して TrueType 埋め込み（`/CIDFontType2` + `/FontFile2` + `/CIDToGIDMap /Identity` + `/W` + `/ToUnicode`、グリフ ID 描画）。`/FontFile2` は使用グリフ（`.notdef`・複合グリフの構成要素を含む）だけを残した TrueType サブセット（グリフ ID 維持、`post` 形式3、可能なら短縮 `loca`、6 文字サブセットタグ付き）を生成し、失敗時・非縮小時はフォント全体へフォールバックする。TTC/CFF/可変フォント/埋め込み制限/未検出や未収録グリフはフォールバックし、本文は CJK Type0（`/HeiseiMin-W3`、`/Encoding /UniJIS-UTF16-H`、`/CIDFontType0`）、ヘッダー/フッターは標準 PDF Type1 フォント（Helvetica/Times/Courier 系 + Bold/Italic、ASCII/Latin-1 は WinAnsiEncoding）または CJK Type0 で描画する。Print ダイアログにフォント名入力と Bold/Italic トグルを追加。
- printOption 0..3 を反映（0=画面色、1=InvertLight、2=黒/白、3=前景色/白背景）。ページ背景・本文・行番号色へ反映し、ヘッダー/フッターは常に黒。画面色はテーマの editor_fg/editor_bg/gutter_fg を渡す。
- 構文トークン色: `PrintContext::syntax_lines`（`PrintSpan`）を追加し、`EditorView::print_syntax_lines` が画面と同じレクサー・スタイル・UDL・ユーザー上書きから行ごとの前景色ランを生成。printOption 0/3 では PDF 本文をトークン色で描画し（タブ展開・折り返し・フォームフィード改ページでも色を保持）、1/2 は単色にする。テストでモード 0/3 の色反映・モード 2 の無視・タブ展開を検証。
- 本文レイアウト: 埋め込み本文 TrueType フォントがある場合、折り返し幅はグリフの hmtx 送り幅（`/W` と同じ 1/1000em 値）、行送りは ascent/descent に hhea の lineGap（OS/2 v4+ で USE_TYPO_METRICS 指定時は sTypoLineGap）を加え、負値は 0・1em 超は 1em に丸めて算出する。背景矩形の高さは ascent/descent から算出し、行番号ガター幅・構文背景矩形の x/幅も同じ実測送り幅で揃える。本文の折り返しは空白境界を優先し（連続空白はまとめて語境界、Scintilla の word wrap と同じく空白の直後で改行）、語が 1 行幅を超える場合は文字単位で強制分割する。未収録グリフとフォールバック本文（TTC/CFF/可変フォント/埋め込み制限/未検出 → CJK Type0）の幅は、埋め込み実測幅 → 標準 Type1（Latin-1、AFM）→ CJK Type0 の決定的な幅クラス（ASCII/Latin-1 は Times-Roman AFM の比例幅、CJK/Hangul/かな全角 1em、半角カナ 0.5em、結合文字・書式制御・異体字セレクタ 0、その他非 ASCII 1em、0..=1000 クランプ、NaN/負値は 0）へフォールバックする。フォールバック本文の行送りは、非埋め込み設定フォントから読める SFNT の ascent/descent/lineGap（負値 0・1em 上限）を優先し、読めない場合は Type0 標準メトリクス（ascent 0.88em / descent 0.12em / line gap 0.2em）を使う。
- 残差: 未収録グリフとフォールバック本文（CJK Type0 等）の幅は実際の Type0 フォントの個別グリフ幅ではなく決定的な近似幅で、TTC/未検出などメトリクスを読めないフォントは行送りが Type0 標準メトリクスになる。TTC/CFF/可変フォント/埋め込み制限は本文が CJK Type0、ヘッダー/フッターが標準 PDF フォントまたは CJK Type0 へ代替。

### M37: UI 文字列のローカライズ網羅
- `crates/npp-ui/src/**` のユーザー可視文字列を棚卸しし、`Localization` キー参照へ移行。`Localization::english()` と `docs/lang.example.json` に 145 キー追加（合計 590 → 735 キー、英日完全一致）。
- 対象: ステータス/エラー通知、ダイアログ見出し・ボタン・ツールチップ、OS ファイルダイアログのフィルタ名、テキスト入力プレースホルダ（`TextInput::set_placeholder`、UI 言語切替時も更新）、パネル見出し、比較タイトル、印刷プレビューのページ表記、Markdown 画像プレースホルダ、日時挿入の月名/曜日/AM-PM、プロジェクト既定名、`Severity::from_message` の日本語メッセージ判定。`macro_dialogs` の再生ボタンが誤って「次を検索」を表示していた不具合も修正。
- `loc_format` を `pub(crate)` 化し、`english_keys_all_have_bundled_japanese_translations` テストで全英語キーの日本語訳存在と `{}` 個数一致を検証。
- 対象外（意図的）: ログ出力、内部 ID、設定キー/ファイル名/コマンド名、エンコーディング名・フォント名・言語の自己名称、記号類、Windows `shell_open.rs` の OS エラー原文。

### M39: レクサー色分け拡充（CSS・HTML/XML）
- CSS 専用の `LexerKind::Css` と `LexState` の CSS ブロック状態（宣言ブロック/`@media` 等のルールリストブロック、値トークン中か、グループ at-rule ヘッダ中か）を追加。セレクタ（要素・`*`・`.class`・`#id`・`:pseudo`・`::pseudo-element`・属性セレクタ `[name=value]`。疑似クラスは `instre2` の既知 `PSEUDOCLASS` / 未知 `UNKNOWN PSEUDOCLASS`、疑似要素は `type3` の既知 `PSEUDOELEMENT` / 未知 `UNKNOWN PSEUDOCLASS`、単一コロンのレガシー疑似要素は `type5` から `LEGACY PSEUDOELEMENT` に分類）、宣言ブロックのプロパティ（`langs.model.xml` の `instre1` に一致する既知 `IDENTIFIER` / 未知 `UNKNOWN IDENTIFIER`）、値（数値・単位・色・識別子・文字列）、`!important`、`@media`（`MEDIA`）・その他 `@` ルール（`DIRECTIVE`）、`--custom-property`（`VARIABLE`）、複数行コメント、バックスラッシュ改行で続く複数行文字列を色分けする。ブロックの入れ子（`@media { selector { ... } }`）を複数行で保持する。
- HTML/XML の Markup トークナイザを分割し、タグ名（`Tag` → `TAG`）・閉じタグ（`TagEnd` → `TAG END`）・属性名（`Attribute` → `ATTRIBUTE`）・引用符付き/なし属性値（`String`/`Char`/`Value`、WordsStyle は `DOUBLE STRING`/`SINGLE STRING`/`VALUE`）・`=`（`Operator`）・文字参照 `&amp;` / `&#123;`（`Entity` → `ENTITY`）・DOCTYPE/PI/CDATA（`Directive`/`CData`）をトークン化し、複数行 CDATA・DOCTYPE 内部サブセットを状態保持する。`<script>` / `<style>` / `<?php ?>` の埋め込み遷移（大文字小文字を無視した終了タグ探索と終了時の状態リセットを含む）と複数行コメントは維持する。
- **キーワードクラス解決**: `TokenKind::keyword_class()` と `LexerStyle::style_for_kind` を追加し、`stylers.model.xml` の `WordsStyle keywordClass` 属性（`instre1` / `instre2` / `type1`〜`type8` / `substyle1`〜`substyle8`）でスタイルを優先解決して、見つからない場合だけ `style_names()` の候補名へフォールバックする。`type5`〜`type8` は `Type5`〜`Type8` として独立保持し（CSS の type5 レガシー疑似要素も専用判定へ変更）、Rust（`KEYWORDS 1`〜`7`）・Lua（`FUNC1`〜`3` / `USER KEYWORDS`）・Go（`PREDECLARED IDENTIFIERS`）・SQL（`USER1` / `KEYWORD2`）・Ruby（`INSTRUCTION`）・MSSQL・JSON などの言語別クラスを正しいスタイルへ対応させる（実際に色が付く語は `langs.model.xml` のキーワード定義による。HTML/CSS は `keywordClass` を非キーワード用に使うが専用 TokenKind を発行するため影響しない）。Go は上流 `_lexerID`（`cpp`）ではなく専用 `go` スタイル表を引くよう `Language::lexer()` を修正。編集・印刷・Markdown プレビュー共通。
- **Rust 専用スタイル**: Rust のライフタイム（`'a` / `'static` / `'_`）を `Lifetime`（`LIFETIME`）、識別子直後の `!`（`println!` / `vec!` / `macro_rules!`、`!=` は除く）を `Macro`（`MACRO`）として文字リテラル・演算子と区別する。raw identifier `r#foo` は1識別子として消費し、`#` をプリプロセッサと誤認せず、後続の `!` はマクロにせず演算子のままとする。
- **bash 専用スタイル**: bash の `${var}` / `${var:-...}` を `Param`（`PARAM`）、`$var` / `$1` / `$?` / `$@` / `$*` / `$#` / `$$` / `$!` / `$-` / `$_` を `Scalar`（`SCALAR`）として色分けする（`\$` は展開しない）。バッククォートと `$(...)`（ネスト括弧・引用符・`#` コメントを考慮）を `Backtick`（`BACKTICKS`）にする。heredoc の開始デリミタ/終端行を `HereDelim`（`HERE DELIM`）、本文行を `HereQ`（`HERE Q`）にし、`<<<` here-string、`$((...))` / `((...))` 内の `<<` シフト、開始行の後続コード（`cat <<EOF > out`）を heredoc と誤認しないよう修正する。複数行にまたがる `$()` / `${...}` は `LexState::bash_expansion` で状態を保持する（ネスト・クォート・`#` コメント・`$'...'` / `$"..."`・ネストしたバッククォート・演算子隣接の `$var` / `$(` / `${`・展開内 `((` の算術深度分離・展開が閉じた後に同一行で始まる算術の深さ保存を含む）。展開内（`$(...)` と `${...}` 内のネストした `$(...)`）で行頭または空白/メタ文字後の `#` は `CommentLine`（`COMMENT LINE`）として独立トークンに分割し、`${#var}` / `${var#pattern}` などの `#` 演算子は `Param` のまま残す。展開内のバッククォート内でも行頭・空白/メタ文字後・バッククォート直後の `#` を `CommentLine` に分割し、コメントが閉じバッククォートや `)` を隠してもバッククォートの継続状態と外側の展開フレームを維持する（バッククォート内の引用符内の `#` やエスケープはコメントにしない）。展開外（トップレベル・ダブルクォート文字列内・補間 heredoc 本文内）のバッククォートでも同様に `#` を `CommentLine` に分割し、コメントが閉じバッククォートや文字列/heredoc の終端を隠しても `in_string` / `bash_backtick_outer` で各継続状態を維持して次行で再開・閉じる。同一行の複数 heredoc（`<<A <<B`）は `BashHeredocQueue` で指定順に処理する。ダブルクォート文字列 `"..."` 内と補間 heredoc 本文（`<<EOF` / `<<-EOF`）内の `$var` / `$1` / `$?` 等を `Scalar`、`${...}` を `Param`、`$(...)` とバッククォートを `Backtick` に分割し、残りの文字列/本文を `String` / `HereQ` として保持する（`\"` / `\$` / `\\` とバッククォートを壊さず、単一引用符・`$'...'`・クォート/エスケープ済みデリミタ `<<'EOF'` / `<<"EOF"` / `<<\EOF` は補間しない。複数行の文字列・補間 heredoc・バッククォート継続も状態を保持する）。
- **Perl 変数**: `PerlScalar` / `PerlArray` / `PerlHash` / `PerlSymbolTable` を追加し、`$scalar` / `@array` / `%hash` / `*glob` を `SCALAR` / `ARRAY` / `HASH` / `SYMBOL TABLE` に対応させる。`$_` / `@_` / `%ENV` / `$1` / `$?` / `$@` / `$!` / `$$` / `$&`、`$#array`、`$Foo::Bar`、旧式パッケージ区切り `$Foo'Bar` / `@Foo'Bar` / `%Foo'Bar` / `*Foo'Bar`（複数セグメント `$Foo'Bar'Baz`・`$Foo::Bar'Baz`、`$#Foo'Bar`、`@$Foo'Bar` 等を含む。`'` は後ろに識別子セグメントが続く場合のみ区切りとし、単独の `'` は文字列開始として残す。裸のパッケージ名・識別子 `Foo'Bar` も1識別子として消費し、未閉じ文字列状態を残さない）、`@$ref` / `@{$ref}` 等のデリファレンスに対応し、`}` 直後の `%` / `*` を演算子として扱う。文字列・引用リテラル・正規表現・heredoc・POD・コメント内では基本変数色分けを発火しない。ダブルクォート文字列・バッククォート・補間ヒアドキュメント・`qq` / `qx` / `qr`・正規表現 / `s///` 内の補間は `PerlVarInString` 等の専用 TokenKind と `VAR IN STRING` 等のスタイルへ分割する（単一引用符・`q{}` / `qw()`・単一引用符ヒアドキュメントは非補間、`%hash` / `*glob` は文字列内で補間しない）。補間内でも `$Foo::Bar` と旧式 `$Foo'Bar'Baz` を1変数トークンとして扱い、現在の文字列デリミタと同じ `'` は区切りにしない（上流 `InterpolateSegment` は変数部で `'` を消費しないため、補間内の旧式区切りは本移植の拡張）。複数行 quote-like（`q` / `qq` / `qw` / `qr` / `qx` / `m` / `s` / `tr` / `y`）は `LexState::perl_quote` にリテラル種別・デリミタと対応閉じ・現在のパート・補間種別/パターン有無・ネスト深度・フェーズを保持して次行以降も同じ `String`/`Regex`（補間は専用 `PerlVarIn*`）トークンとして継続し、括弧デリミタのネスト、バックスラッシュエスケープ、2部構成の1部目が行末で閉じた後の2部目継続・両部複数行・閉じ後の同一行コードを扱う（`reset_embedded_code_state` でリセット）。括弧デリミタの1部目と2部目の間は空白・改行・
  # コメントを挟め、コメントは CommentLine として色分けしつつ AwaitingSecondDelimiter
  状態を次行へ引き継ぐ（空白を伴わない # は2部目デリミタ、非括弧デリミタでは置換部の
  一部）。同一行の複数ヒアドキュメント（print <<A, <<B;）は LexState::perl_heredoc_queue
  に開始順で積み、終端行で次のヒアドキュメントへ切り替える（補間/非補間・バッククォート
  種別を各要素で保持し、reset_embedded_code_state でクリア）。
- **Perl データセクション**: `PerlDataSection` を追加し、行頭（先頭の非空白）かつ語境界（直後が識別子文字でない）の `__DATA__` / `__END__` を検出したら、マーカー行の残り以降も `DATA SECTION` として色分けする。行頭の前後空白を許し、マーカー行の後ろにコードやコメントがあってもデータとして扱う。通常コード中（文字列・heredoc・POD・複数行 quote-like・コメント内を除く）で `^D` (0x04) / `^Z` (0x1A) を検出した場合も、上流 `LexPerl`（`sc.ch == 4 || sc.ch == 26` で `SCE_PL_DATASECTION` へ遷移、`^D` / `^Z` は位置・語境界を問わない）に合わせてその制御文字自体を含む行の残りと次行以降をデータセクションとし、制御文字より前の同行コードは通常どおりトークン化する。状態は `LexState::perl_data_section` に保持し、`reset_embedded_code_state` でクリアする。文字列・heredoc・POD・複数行 quote-like・コメント内や、行頭以外の `__DATA__` / `__END__` では（`^D` / `^Z` による開始も含め）開始しない。上流 `LexPerl` は `SCE_PL_WORD` の `__DATA__` / `__END__` 終了時に `SCE_PL_DATASECTION` へ切り替えるが、スタイル説明の「at beginning of line」に合わせて本移植では行頭条件を明示している（上流コードは語境界のみで行頭を検査しない）。
- **Shell データセクション残差の確認**: 上流 `LexBash` にはデータセクション状態（`SCE_SH_*`）や `^D` / `^Z` の特別扱いが存在しないため、Shell 側にデータセクション残差は無い（本移植でも `^D` / `^Z` は通常の既定文字として扱う）。ドキュメントの Shell データセクション残差表記を実態に合わせて整理。
- **bash 複数行展開**: `LexState::bash_expansion`（フレームスタック）を追加し、複数行にまたがる `$(...)` / `${...}` を `Backtick` / `Param` のまま持ち越す。ネスト、クォート、`#` コメント（`$(...)` 内の行頭/空白・メタ文字後と、展開内バッククォート内の行頭/空白・メタ文字後/バッククォート直後で `CommentLine` に分割し、`${...}` 内の `#` はコメントにしない。バッククォート内の引用符内の `#` はコメントにしない）、`$'...'` / `$"..."`、バックスラッシュ、ネストしたバッククォート、演算子 `=` と `$(` / `${` の境界、展開内の `((` が算術深度へ漏れないことを扱う。`reset_embedded_code_state` でリセット。ダブルクォート文字列内・補間 heredoc 本文内の展開は文字列/heredoc の継続状態と組み合わせて `bash_expansion` / `bash_backtick_outer` で保持する。展開外（トップレベル・文字列内・補間 heredoc 内）のバッククォート内コメント分割も、バッククォートの継続状態（`in_string` / `bash_backtick_outer`）と組み合わせて扱う。
- **明示的背景色の描画**: `SyntaxStyles::style_and_background` が `WordsStyle.bgColor` を同じレクサー表の `DEFAULT` と比較し、異なる場合だけエディターの `TextRun.background_color` に反映する（HTML/XML の `ENTITY` / `VALUE` / `SGML COMMAND`、CSS `UNKNOWN PSEUDOCLASS`、Ruby `DEF NAME`、bash `PARAM` / `HERE Q` 等）。描画順はアクティブ行の上・検索/選択ハイライトの下。ダークテーマでは背景を Oklab で L<=0.32 に暗くし、背景付きトークンの前景を L>=0.85 へ明るく補正してコントラスト比 4.5 以上を保つ。IME 分割・折り返しでも背景を保持する。印刷 PDF では `printOption` 0 のときだけ背景矩形を描画し（タブ展開・折り返し・フォームフィード・行番号ガターと整合し、埋め込み本文フォントがある場合は実測グリフ幅と ascent/descent に基づく）、1/2/3 は描画しない（3 は背景付きトークンにも通常の前景補正を使用）。Markdown プレビューのコードフェンスも `TextRun.background_color` に反映し、`hypertext` フェンスを `html` 表へマップする。
- **YAML 専用レクサー**: `LexerKind::Yaml` と `tokenize_yaml` を追加し、キー（`IDENTIFIER`）、`#` コメント（クォート外の行頭/空白後）、クォート文字列、数値、`true/false/yes/no/null/on/off/~`（`INSTRUCTION WORD`）、`&anchor`/`*alias` とタグ（`!!str` / `!!int` / `!custom` / `!<tag:...>`、`REFERENCE`）、`---`/`...`（`DOCUMENT`、直後が行末/空白/`#` のときのみ）、`|`/`>` ブロックリテラルインジケータと本文（`TEXT`、`LexState::yaml_block_indent` で親インデントより深い行を継続し空白/同深度以下で終了。`- key: |` はキー桁、`- |` はシーケンス桁を親インデントにし、`&anchor |` / タグ `!!str |` の後もインジケータとして扱う。ブロックのプレーンスカラー内の `[` / `{` / `,` はフロー状態を開かない。ヘッダは1〜9の数字インデント指定子を1つまで・chomping `+`/`-` を1つまで任意順で許可し、`0`・複数桁・重複指定子は `ERROR`、後続テキストも `ERROR`）を色分けする。フローマッピング内キーは `{a: 1, b: [x, y]}` のように `:` 直前のプレーンスカラー/クォートキーを `IDENTIFIER` とし、フローシーケンス値・入れ子コレクション・同一行の複数エントリを扱い、`LexState::yaml_flow_stack`（`YamlFlowContext` のスタックで Mapping の key/value 位置と Sequence / KeySequence を保持）で複数行にまたがる `{...}`/`[...]` を継続する（`reset_embedded_code_state` でクリア）。フローコレクション自体をキーにする複合キー（`{[a]: b}`、`{? [a, b]: c}`、`{ {a: 1}: b }`、単一行のブロックキー `[a]: b` / `{a: 1}: b`）はフローとして内部を解析し、キー位置のフローシーケンス直下の要素を `IDENTIFIER`、内側のフローマッピングは key/value 位置に従って分類する。ブロックレベルの複数行フローコレクションキー（`[a,\n b]: c`、`{\n a: 1\n}: c`、`- [a,\n b]: c`）も `yaml_flow_stack` を次行へ持ち越し、キー位置のフローシーケンス/マッピングの要素を `IDENTIFIER` として扱い、入れ子・引用符付き要素もキーモードを保ち、閉じた後の `:` と値側は通常分類へ戻す（値側のフローコレクションも通常のフローとして解析する）。`? key` 明示キーは `?` を `OPERATOR`、後続キーを `IDENTIFIER` として扱い、`? key: value` やフロー内 `{? key: value}` にも対応する。複数行の明示キーは `LexState::yaml_explicit_key`（`YamlExplicitKey`: `?` の桁とキー本体の有無、値側プレーン継続行のキー桁 `value_continuation_indent`、空値キーのネスト値ノード桁 `pending_value_indent`）を保持し、`?` と同じ桁の `:` 行を値区切り（`:` 単独の場合は次行を通常のブロック値）として扱い、それより深い行をキー本体として解析する。キー本体が複数行のブロックノードになる場合は、インデントされたブロックマッピング行（`key: value` のキー/値区切り）、ブロックシーケンス行（`-` と要素、`- key: value` のマッピング）、ブロックスカラー（`|`/`>` ヘッダと次行以降の `TEXT` 本文）を扱い、キー本体のトップレベルなプレーン継続行（`? multi` の次行など）とシーケンス直下の要素は従来どおり `IDENTIFIER` にする。ブロックマッピング行の値がインラインのプレーンスカラーならキー桁を記録し、その桁より深い後続行を値側プレーン継続行として値スカラーに分類する（コメント分割、兄弟キー/浅い行で解除）。`key:` のように値が空のブロックマッピング行では深い行をネスト値ノードとして扱い、フローシーケンスは `Sequence`、ネストしたマッピングはキー/値を分類し、プレーンスカラー行は値として分類する（`- key: value` のシーケンス内マッピングもキー桁を追跡）。ブロック行頭で単一行に閉じないフローシーケンスはキー候補として `yaml_tentative_flow_key` 付き `KeySequence` で解析し、後続行の閉じ `]` の直後に `:` がある場合だけキーモードを維持する。`:` が無い閉じ行では開いているフローシーケンスを `Sequence` に降格する。空値の `key:` や空の `-` の直下で深くインデントされたフローコレクションは値ノードとして解析し、キー候補にしない。残差: 明示キー本体の入れ子ブロックノードは行単位のインデント追跡で、値側のクォート複数行継続などは未追跡。ブロック行頭の複数行フローシーケンス値は開始行でキー候補になるため、開始行直下の要素は閉じ行で `:` が無いと分かるまで `IDENTIFIER` になることがある（閉じ行以降と空値キー直下のフロー値は値分類）。YAML スタイル表に OPERATOR / STRING が無いため、コレクション記号とプレーンスカラーは実表では既定色になる。
- **JSON/JSON5 専用レクサー**: `LexerKind::Json` と `tokenize_json` を追加し、直後に `:` が続く文字列を `PROPERTY NAME`、文字列内エスケープを `ESCAPE SEQUENCE`、未閉文字列を `STRING EOL`、数値、`true/false/null`（`KEYWORD`）、JSON-LD `instre2`（`LD KEYWORD`）、URI / Compact IRI、演算子、不正トークン/エスケープを `ERROR` として色分けする。JSON 本体はコメント無効、JSON5 は `//` / `/* */` と単一引用符・非引用キーを許可し、`json` のキーワード集合（`instre1` / `instre2`）を継承する。JSON5 の識別子は先頭以外の数字と Unicode 英数字を含められる。16進リテラルは上流 LexJSON 同様に `ERROR` 扱い。`TokenKind::Error` は YAML と共通化し、Markdown フォールバック色は `0xCC0000`。
- **TOML 専用レクサー**: `LexerKind::Toml` と `tokenize_toml` を追加し、`[table]` / `[[array]]` ヘッダ（`TABLE`）、行頭・ドット区切り・クォートキー（`KEY`）、基本/リテラル/複数行文字列（`STRING DQ` / `STRING SQ` / `TRIPLE STRING DQ` / `TRIPLE STRING SQ`）、エスケープ（`ESCAPE CHAR`、許可外の通常エスケープや桁不足の `\x` / `\u` / `\U` は `ERROR`）、10/16/8/2 進数・小数・指数、日時（`DATETIME`）、`true/false/inf/nan`（`KEYWORD`）、`#` コメント、演算子、複数行配列/インラインテーブルの `toml_brace_depth` 状態、複数行基本文字列の行末 `\` 後の先頭空白トリム（`toml_trim_indent`）、不正入力の `ERROR` を色分けする。折りたたみや lineState の tableLevel は対象外。
- **Makefile 専用レクサー**: `LexerKind::Make` と `tokenize_make` を追加し、ターゲット（`TARGET`）、レシピ行（`IDEOL`、変数参照のみ色分け）、変数代入/参照（`=` / `:=` / `+=` / `?=`、`$(VAR)` / `${VAR}`。内部の生の `(` / `{` もネストとして数え、`$(if ...)` や `$(shell (cmd))` を1参照として扱う）、GNU make 主要ディレクティブ（`include` / `ifeq` / `define` / `override define` 等 → `PREPROCESSOR`）、`define`〜`endef` の `in_make_define` 複数行状態、`#` コメント、演算子を色分けする。ターゲット LHS は空白区切りの要素ごとに走査し、`$(TARGET): ...` のような変数参照要素は `TARGET` ではなく `IDENTIFIER` として分割する（`$(TARGET) extra:` のような混在も個別に `IDENTIFIER` / `TARGET` とする）。レシピ行（タブまたは `.RECIPEPREFIX` の接頭辞）が行末に奇数個のバックスラッシュを持つ場合は `LexState::make_recipe_continue` を次行へ持ち越し、継続行もレシピ扱い（`#` でコメントを開始せず変数参照のみ色分け）にする。`.RECIPEPREFIX` の代入（`override` / `export` 等の前置きを含む）は値の先頭リテラル文字を `LexState::make_recipe_prefix` に保持し、空値でタブへ戻す。`define`〜`endef` は `LexState::make_define_depth` で入れ子を数え（本文中の内側 `define` / `override define` / `export define` と `endef` を認識）、終了で減算する。`#` コメントは直前の連続バックスラッシュ数が奇数ならエスケープ（コメントにしない）、偶数ならコメント開始と判定する。これら 3 状態は `reset_embedded_code_state` でクリアする。残差: 上流 `LexMake` は行独立でこれら複数行状態を持たないため GNU make 準拠の本移植拡張。`.RECIPEPREFIX` は代入値の先頭リテラル文字のみ評価し、変数展開値や `undefine` / `define` 経由の設定は追わない。レシピ継続は物理行ごとに状態を持ち越すのみで、未閉じ変数参照の論理行結合や `define` 本文の `\` 継続は行わない。`define` 入れ子は行頭の `define` / `endef`（`override` / `export` 接頭辞付き）のみ認識し、行中・関数内の `define` は対象外。
- **Properties/INI 専用レクサー**: `LexerKind::Props` と `tokenize_props` を追加し、`props` と `ini` を同じトークナイザへ振り分ける（`TokenKind::Section` / `Assignment` / `DefVal` を追加）。先頭空白を除いた行頭の `#` / `!` / `;` を `COMMENT`、`[` で始まる行を `SECTION`、行頭の `@` を `DEFVAL`、最初の `=` / `:` の左を `KEY`（末尾空白は除く）、区切り文字を `ASSIGNMENT` とする。残りの値部分は DEFAULT のまま。上流 `LexProps` 同様に行をまたぐ状態を持たず、`\` 行継続や行中コメントは扱わない。`lexer.props.allow.initial.spaces`（既定 true）は常に有効で設定不能。
- **Batch 専用レクサー**: `LexerKind::Batch` と `tokenize_batch` を追加し、上流 `LexBatch` に合わせて大文字小文字無視の `REM` / `::` コメント（`COMMENT`）、`:label` とラベル後のテキスト（`LABEL` / `AFTER LABEL`）、行頭 `@`（`HIDE SYMBOL`）、内部コマンド（`KEYWORDS`）、外部コマンド・プログラム（`COMMAND`）、`%VAR%` / `%1` / `%*` / `%~dp0` / `%%~nxF` / `%%a` / `!var!`（`VARIABLE`）、演算子（`OPERATOR`、`^` エスケープとクォート内は抑止）、ドライブ変更を色分けする。`echo` / `goto` / `prompt` / `set` / `choice` は行の残りを既定テキストとして扱い、行末 `^` の継続時のみ `LexState::batch_continued_line` で次行へ引き継ぐ。`set` 直後の最初の `=` を演算子として扱い、その代入状態（`LexState::batch_set_assignment`）を行末 `^` の複数行継続へ持ち越す（`set` 状態の `==` は上流同様 DEFAULT）。上流 `LexBatch` は `isNotAssigned` を関数スコープで保持して `^` 継続を特別扱いせず、`continueProcessing` のみ `IsContinuation` で継続行へ引き継ぐため、継続なしの行をまたいでも代入状態が残る。本移植は継続行に限定して持ち越し、`=` の消費・`==`・`&` / `|` / `>` / `)` / `(` の別コマンド/演算子・継続なしの行末・空行・`reset_embedded_code_state` で解除する。スタイル表に `STRING` / `NUMBER` が無いため文字列・数値は上流同様 `DEFAULT`。
- **CMake 専用レクサー**: `LexerKind::Cmake` と `tokenize_cmake` を追加し、`instre1` のコマンド（大文字小文字無視、`COMMAND`）、`instre2` のパラメータ（大文字小文字区別、`PARAMETER`）、`type1` のユーザー定義語（大文字小文字区別、`USER DEFINED`）、`if`/`elseif`/`else`/`endif`（`IFDEF`）、`while`/`endwhile`（`WHILEDEF`）、`foreach`/`endforeach`（`FOREACHDEF`）、`macro`/`endmacro`（`MACRODEF`）、`${VAR}` / `$ENV{VAR}` / `$<...>`（`VARIABLE`）、`"..."` / `'...'` / `` `...` `` 文字列（`STRING D` / `STRING R` / `STRING L`）、文字列内の同じ変数（`STRING VARIABLE`）、バックスラッシュエスケープと行末 `\` による複数行文字列、整数（`NUMBER`）、`#` 行コメント（行末 `\` で次行へ継続し、継続行末の `\` 自体は上流同様 DEFAULT）、`#[[...]]` / `#[=[...]=]` ブラケットコメント（複数行状態 `cmake_bracket_comment`）を色分けする。未閉じの `${...}` / `$<...>` と空の `${}` / `$ENV{}` は未分類とし、内部の語を単独で分類しない。同梱 `langs.model.xml` では `instre2` が空のため `PARAMETER` は語彙追加時のみ発火する。上流は `#` コメントの行末 `\` 継続のみでブラケットコメント・`$ENV{...}`・`$<...>` は未対応、`\"` を行末継続と誤認し得るため、本移植は文字列内の通常エスケープと複数行継続を扱う。
- **PowerShell 専用レクサー**: `LexerKind::PowerShell` と `tokenize_powershell` を追加し、`#` 行コメント（`COMMENT`）、`<# ... #>` コメントストリーム（`COMMENT STREAM`、`<#>` は上流同様に開始側の `#` で閉じる）、コメントストリーム継続行の先頭 `.SYNOPSIS` 等（`type4` の語 → `COMMENT DOC KEYWORD`）、単一引用符文字列（`CHARACTER`）、二重引用符文字列（`STRING`、バッククォートエスケープ、複数行継続）、here-string `@"..."@` / `@'...'@`（`HERE STRING` / `HERE CHARACTER`、`LexState::powershell_here_quote` で複数行を持ち越し、行頭列 0 の閉じ記号のみ認識）、`$var`（`VARIABLE`、スコープ付き `$env:PATH` も1トークン）、数値（`NUMBER`）、演算子（`OPERATOR`）、大小文字無視のキーワードクラス（`instre1` → `INSTRUCTION WORD`、`instre2` → `CMDLET`、`type1` → `ALIAS`、`type2` → `FUNCTION`、`type3` → `USER KEYWORDS`）を色分けする。`TokenKind` に `CommentStream` / `CommentDocKeyword` / `HereString` / `HereCharacter` を追加し、`style_names()` を PowerShell の実スタイル名へ解決させる。上流の折りたたみや region コメント（`#region` / `#endregion`）は対象外。同梱モデルでは `type3` が空のため `USER KEYWORDS` は語彙追加時のみ発火する。
- **Diff 専用レクサー**: `LexerKind::Diff` と `tokenize_diff` を追加し、`diff ` / `Index: `（`COMMAND`）、`---` / `+++` / `***` / `====` / `? ` 等のファイルヘッダ（`HEADER`）、`@@ ... @@`・コンテキスト差分の位置行・`@` 始まり・先頭数字行（`POSITION`）、`-` / `<` 行（`DELETED`）、`+` / `>` 行（`ADDED`）、`!` 行（`COMMAND`）、先頭空白以外の自由文（`Only in ...` / `Binary files ... differ` 等、`COMMENT`）を色分けする。`TokenKind` に `Header` / `Position` / `Deleted` / `Added` を追加し、`style_names()` を diff の実スタイル名へ解決させる。上流 `LexDiff` の `StyleForLine` と同じく行単位・無状態の判定で、`---` / `+++` / `***` は数値かつ `/` を含まない位置行を `POSITION` として区別する。同梱 `stylers.model.xml` の diff 表に無い styles 7〜11（`CHANGED` / `PATCH_ADD` / `PATCH_DELETE` / `REMOVED_PATCH_ADD` / `REMOVED_PATCH_DELETE`）は、`CHANGED` を `COMMAND`、`PATCH_ADD` / `PATCH_DELETE` を `ADDED`、`REMOVED_PATCH_ADD` / `REMOVED_PATCH_DELETE` を `DELETED` へフォールバックする。行末の CR/LF はトークン範囲から除き、空行はトークンを出さない。上流の折りたたみ（`fold`）は対象外。
- **VB 専用レクサー**: `LexerKind::Vb` と `tokenize_vb` を追加し、`vb` を `langs.rs` の `KIND_OVERRIDES` で `LexerKind::Vb` に割り当てる。キーワード照合はトークナイザ内で大文字小文字を無視して行う。上流 `LexVB` に合わせて `'` と `Rem` の行コメント（`COMMENT`）、`""` エスケープと閉じ引用符後の `c` サフィックスを含む文字列（`STRING`）、未閉文字列（`STRING EOL`）、`#...#` 日付リテラル（`DATE`、`#1`〜`#511` のファイル番号は行末/`,` まで `NUMBER`、4 桁目以降やその他の文字で `DATE` へ移行）、`&H` / `&O` / `&B` 進数と小数・指数・`_` 区切りの数値（`NUMBER`）、`instre1` のキーワード（`WORD`。`keywordClass="instre1"` 経由で解決）、行頭 `#` のプリプロセッサ（`PREPROCESSOR`）、`\` を含む演算子（`OPERATOR`）、`.` と型宣言サフィックス（`%` / `&` / `@` / `!` / `#` / `$`）と角括弧 `[...]` を含む識別子（`IDENTIFIER`。同梱 vb 表では `DEFAULT` に解決）を色分けする。`TokenKind` に `Date` を追加し、`style_names()` を `DATE` へ、`Identifier` の候補末尾に `DEFAULT` を追加して vb の実スタイル名へ解決させる。上流既定の `allowMultilineStr=false` に合わせて文字列・日付・コメント・プリプロセッサはすべて行末で終わるため複数行状態は持たない。`lexer.vb.strings.multiline` と折りたたみ（`fold`）、`keywords2`〜`keywords4`（同梱モデルでは空）は未対応で、同梱 vb 表に無い `STRING EOL` は既定色へフォールバックする。
- **LaTeX 専用レクサー**: `LexerKind::Latex` と `tokenize_latex` を追加し、`langs.rs` の `KIND_OVERRIDES` で `latex` を専用レクサーへ割り当てる。上流 `LexLaTeX` に従い、`%` 行コメント（`COMMENT`、数式内では終了後も数式状態へ復帰）、`\begin{comment}`〜`\end{comment}` ブロックコメント（`COMMENT BLOCK`）、`\letter...` コマンド（`COMMAND`）、`\begin{env}` / `\end{env}` のタグ（`TAG OPENING` / `TAG CLOSING`、タグ検証は上流 `latexIsTagValid` と同様にブランクと英字/`*` のみ許可）、コマンド直後の `[...]` 任意引数（`COMMAND OPTIONAL ARGUMENT`、`latexIsCmdOpt` と同様に `[` 前の空白/`*`・改行/空行を許し、`# $ % & _ { }` や `%` が `]` より前にあれば任意引数としない。`tokenize_line_with_lookahead` は次行以降を先読みしてコマンド行末越しの `[` や複数行後の `]` を扱い、不成立なら開始行の時点で任意引数としないため開始行トークンのロールバックは不要。先読みで参照した行数は `LexState::latex_lookahead_span` に記録し、エディタの `LexCache` は変更行に先読みが届いた行まで巻き戻す。行単位の `tokenize_line` は先読みなしで、`[` が行末まで閉じない場合は `LexState::latex_cmdopt` で次行へ継続し、継続行でも `]` より前に特殊文字が見つかればその行から通常解析へ戻す）、インライン数式 `$...$` / `\(...\)`（`MATH INLINE`、`LexState::latex_math_mode = 1`）、ブロック数式 `$$...$$` / `\[...\]` / `math`・`align`・`align*` 等の数式環境（`MATH BLOCK`、`latex_math_mode = 2`）、`\verb|...|` と `verbatim` / `lstlisting` 環境（`VERBATIM SEGMENT`、環境は `LexState::latex_verbatim_env` で複数行継続し、`lstlisting` 開始行の残り `[language=make]` も verbatim）、短コマンド `\(` / `\)` / `\\` / `$$` 等（`SHORT COMMAND`）、`\#` / `\$` / `\%` / `\&` / `\_` / `\{` / `\}` / `\ ` 等（`SPECIAL CHAR`）、複数行数式・ブロックコメント・verbatim の状態を `LexState`（`latex_math_mode` / `latex_block_comment` / `latex_verbatim_env`）に保持し、`reset_embedded_code_state` でクリアする。不正なタグ（不正位置までの範囲）・閉じ区切りのない `\verb`・行末の単一 `\` は `Error`（`SYNTAX ERROR`）として色分けし、不正タグ後の残りは継続解析する。区切り文字を欠く行末の `\verb` と `\verb*` / `\verb ` は上流同様に Command のみとする。`TokenKind` に `TagOpening` / `TagClosing` / `MathInline` / `MathBlock` / `CommentBlock` / `VerbatimSegment` / `ShortCommand` / `SpecialChar` / `CommandOptionalArgument` を追加し、`Error` の `style_names()` に `SYNTAX ERROR` を追加して latex の実スタイル名へ解決させる。`npp-ui::markdown_preview` のフォールバック色にも追加。残差: 上流の折りたたみ（`fold`）は未対応。先読みを渡さない行単位 `tokenize_line` を直接使う呼び出しでは、コマンド行末越しの任意引数先読みと継続行不成立時の開始行ロールバックは行われない（エディタの `LexCache`・Markdown プレビュー・印刷は `tokenize_line_with_lookahead` を使用）。`\verb*` は上流同様に verbatim として扱わない。
- **MATLAB 専用レクサー**: `LexerKind::Matlab` と `tokenize_matlab` を追加し、`langs.rs` の `KIND_OVERRIDES` で `matlab` を専用レクサーへ割り当てる。上流 `LexMatlab` に従い、`%` 行コメント（`COMMENT`）、行頭（先頭非空白）で末尾が空白のみの `%{` / `%}` によるネスト可能なブロックコメント（`COMMENT`、`LexState::matlab_comment_depth` で複数行保持）、`'...'` 単一引用符文字列（`''` エスケープ、`STRING`）、`"..."` 二重引用符文字列（`DOUBLE QUOTE STRING`、`TokenKind::DoubleQuoteString` を追加）、識別子・数値・閉じ括弧直後の `'` と `.'` の転置演算子（`OPERATOR`、文字列と区別）、`.*` / `./` / `.\` / `.^` と行列・要素演算子、`!`（`!=` は除く）から行末までのコマンド（`COMMAND`）、`...` 行継続（上流同様に先頭の `.` を `OPERATOR`、残りを `COMMENT`）、数値（`NUMBER`、上流の広い継続文字集合）、`@` / `\` を含む演算子、`instre1` キーワード（`INSTRUCTION WORD`、大文字小文字区別）、識別子（`IDENTIFIER`）を色分けする。上流の MATLAB 固有ルールとして、`(` / `[` / `{` の対応数を `LexState::matlab_allow_end_op` で保持して括弧内の `end` を `NUMBER` として色分けし、キーワード折り返しレベル（`matlab_fold_level`）と `function` 後の `arguments` ブロック待ち（`matlab_expecting_arguments_block`）・`arguments ... end`（`matlab_in_arguments_scope`）・`classdef ... end`（`matlab_in_class_scope`）を保持して `arguments` や class 直下の `properties` / `methods` / `events` をキーワードとして扱う。複数行状態は `LexState`（上記 6 フィールド）に保持し、`reset_embedded_code_state` でクリアする。未終端の文字列は上流にエラー / `STRING EOL` スタイルが無いため行末まで文字列スタイルのまま行末で終了する。`npp-ui::markdown_preview` のフォールバック色にも `DoubleQuoteString` を追加。Octave モード: 上流 `LexMatlab.cxx` は `lexer.matlab.octave` プロパティを持たず、別レクサー `lmOctave`（`SCLEX_OCTAVE` / `ColouriseOctaveDoc`）が `ColouriseMatlabOctaveDoc` を `ismatlab=false` で呼ぶ。本移植は `Config::matlab_octave_mode`（既定 false = 従来の MATLAB、`config.json` / `config.xml` の `GUIConfig name="MISC" matlabOctaveMode` / 設定 UI の `settings.matlab_octave_mode`）で `Lexer::matlab_octave` を切り替え、`#` コメント（`#{` / `#}` のネスト可能ブロックを含み `%` と `#` の開閉混在可）、`!`（`!=` を除く）を `COMMAND` ではなく `OPERATOR`、二重引用符文字列の `\` エスケープと行末 `\` による次行継続（`matlab_octave_string_continued`）、`function` 後の `arguments` ブロック待ち無効化（`arguments` スコープも無効）を上流どおりに扱う。単一引用符文字列・転置・数値・演算子・`...` 行継続・`classdef` スコープ・括弧内 `end` は MATLAB と共通。残差: 上流の折りたたみ（`fold`）、上流 line state の 8 ビット折り返しレベルは再現せず i32 で保持、Octave は独立言語ではなく `matlab` 言語のグローバル切替で文書単位/レクサー別プロパティではなく Octave 専用キーワード表・スタイル表も持たない。
- **HTML/XML の `=`**: 上流 LexHTML の `SCE_H_OTHER`（styleID 8）相当だが、同梱 `stylers.model.xml` の html/xml に styleID 8 の WordsStyle が無く Notepad++ 同様に既定色になる（トークンは `Operator`）。上流準拠のため変更しない。
- 埋め込み `<style>` / `<script>` / `<?php ?>` は専用の CSS / JavaScript / PHP レクサー（`Lexer` 内に保持）でトークン化し、`Token.embedded` に `Style` / `Script` / `Php` を付与する。`<style>` では CSS のセレクタ/宣言/値/コメント/複数行ブロックとバックスラッシュ改行の複数行文字列を、`<script>` では JS のキーワード/テンプレート文字列/正規表現/コメントを、PHP ではキーワード・`//`/`#` コメント（`#[` は属性開始として演算子）・`/* */`・`$var`/`$$var`・文字列・数値・ヒアドキュメントを扱い、ダブルクォート文字列と補間ヒアドキュメント（`<<<EOT` / `<<<"EOT"`）では変数補間を `TokenKind::StringVariable`（`STRING VARIABLE`）と `TokenKind::ComplexVariable`（`COMPLEX VARIABLE`）に分割する（単純補間は `$arr[...]` / `$obj->prop` の短縮形を含み、複合補間は複数行にまたがり、式内の引用符文字列も複数行継続できる。`\$` は単純補間を抑止、`\{` は `{$...}` 複合補間の開始を抑止し後続の `$obj->name` 等は単純補間として扱う。nowdoc `<<<'EOT'` は補間しない）。終了タグでサブレクサー状態をリセットする。PHP 7.3 の柔軟なヒアドキュメント（空白/タブのインデント終端、終端後の `;` やコード継続）にも対応する。R は `.` 始まり・`.` を含む識別子（`.ArgsEnv` / `..deparseOpts` / `month.abb`）を1トークンとして扱い、raw 文字列（`r"(...)"` / `R'--[...]--'`、複数行継続）、`...` / `..1` キーワード、`%in%` などのインフィックス演算子（未閉は `INFIXEOL`）、バッククォート識別子（複数行継続）、`.5` の先頭ドット数値、`instre2` / `type1` の `BASE PKG FUNCTION` / `REC PKG FUNCTION` スタイルにも対応する。Ruby は `class` / `module` / `def` 直後の名前を `CLASS NAME` / `MODULE NAME` / `DEF NAME`（`def self.foo` の `self` はキーワードのまま）、`.` 直後のメソッド呼び出し（`obj.class` 等）はキーワード扱いせず pending 名も立てない。`$global` / `$1` / `$!` / `$-w` などの特殊グローバル、`@ivar` / `@@cvar` を `GLOBAL` / `INSTANCE VAR` / `CLASS VAR`、`:symbol`（`:@ivar` / `:$global` を含む）を `SYMBOL`、バッククォート文字列を `BACKTICKS`、単一引用符文字列（複数行継続を含む）を `CHARACTER` として色分けする。PHP の終了タグ `?>` は PHP の字句状態を考慮して検出し、文字列（バッククォート実行文字列を含む）・ヒアドキュメント本文・ブロックコメント内の `?>` では終了しない（行コメント内は終了可、ヒアドキュメント終端行の `EOT; ?>` は終端行と終了タグを両方認識する）。`php` 言語は `langs.rs` で `LexerKind::Markup` に明示指定し、`.php` ファイルでも `<?php` / `?>` の外側は HTML として扱う（基本スタイルは `html`）。PHP の区切りタグ `<?php` / `?>` は `TokenKind::QuestionMark` + `Embedded::Php` として `php` 表の `QUESTION MARK` スタイルで描画する。`substyle1`〜`substyle8` を `TokenKind::Substyle(u8)` として読み込み、PHP の `PREDEFINED`（substyle6）/`FUNCS AND METHODS 1`（substyle7）/`FUNCS AND METHODS 2`（substyle8）と R の `BUILTIN OBJECTS`（substyle1）を専用スタイルで色分けする（PHP は大文字小文字を無視）。`npp-ui::syntax::SyntaxStyles` が文書スタイルと埋め込み言語のスタイル表（CSS は `css`、JS は `javascript`、PHP は `php`、ユーザー上書き含む。PHP 表に無い種別は文書スタイルへフォールバック）を解決し、エディター・印刷・Markdown コードフェンスで共通に使う。`.php` 文書のスタイル設定ダイアログは `html`（基本）と `php`（埋め込み PHP）のスタイル表を切り替えて編集でき、`php` 表への上書きは埋め込み PHP トークンに反映される。Markdown の `php` フェンスは `<?php` を書かないコード断片を想定し、`Lexer::for_php_code()`（HTML 遷移なしの PHP コードレクサー）と `php` スタイル表を使う。
- `TokenKind` に CSS/マークアップ用の種類を追加し、`style_names()` を `stylers.model.xml` の実際の WordsStyle 名（`DOUBLE STRING` / `SINGLE STRING` / `TAG` / `TAG END` / `ATTRIBUTE` / `VALUE` / `CLASS` / `ID` / `PSEUDOCLASS` / `PSEUDOELEMENT` / `IMPORTANT` / `DIRECTIVE` / `MEDIA` / `VARIABLE` / `IDENTIFIER` / `ENTITY` 等）へ対応させた。`npp-ui::markdown_preview` のフォールバック色も追加。
- Python/JS の専用スタイルにも対応: `@decorator` を `DECORATOR`（ドット区切り識別子を検証し、PEP 614 の任意式 `@foo[0]`・`@(a + b)`・`@factory()`・`@lambda ...` 等では先頭の識別子チェーンまたは `@` を Decorator にし、括弧内・バックスラッシュ継続行の `@` は演算子のまま。不正な末尾ドット `@foo.` / `@foo..bar` は Decorator にしない）、`class Name` / `def name` の名前を `CLASS NAME` / `DEF NAME`（builtin/soft keyword 名や `def \` の行継続にも対応）、Python の通常/三重引用符/f-string/raw 文字列を `STRING` / `CHARACTER` / `TRIPLE` / `TRIPLE DOUBLE` / `F STRING` / `F CHARACTER` / `F TRIPLE` / `F TRIPLEDOUBLE` へ振り分け（複数行継続で f-string/三重引用符の状態を保持し、継続行の列 0 閉じ記号も認識）、JS/TS のバッククォートテンプレートリテラルを `TemplateString` として扱う（JavaScript は `TEMPLATE LIT. (CLIENT)`、TypeScript は同スタイル未定義のため `STRING` フォールバック。Markdown の `js`/`jsx`/`mjs`/`cjs` フェンスは `javascript.js` へ解決して専用 lexer を使う）。JavaScript の演算子は `SYMBOLS` スタイルへ解決する。Go/D の raw バッククォート・Shell・Perl のバッククォートは `String`、Ruby のバッククォート文字列と R のバッククォート識別子は `Backtick`（`BACKTICKS`）。
- テスト: CSS のセレクタ/宣言/`!important`/未知プロパティ/複数行コメント/`@media` 入れ子/カスタムプロパティ/関数セレクタ/at-rule プレリュード/既知・レガシー・未知の疑似クラスと疑似要素（大文字・`instre2`/`type5` 重複を含む）、HTML/XML のタグ・属性・値・エンティティ・閉じタグ・PI/CDATA/DOCTYPE、埋め込み `<style>`/`<script>`/`<?php ?>` の専用トークン化と状態持ち越し/リセット、文字列・バッククォート文字列・ブロックコメント・ヒアドキュメント内の `?>`、ヒアドキュメント終端行と `?>` の同一行（`EOT; ?></p>`）、PHP 属性内の `?>`、PHP の `//`/`#` コメント・`#[` 属性・`$var`/`$$var`、PHP の文字列・ヒアドキュメント内の変数補間（`StringVariable`/`ComplexVariable`、複数行複合補間、`$arr[...]`/`$obj->prop` 短縮補間）と nowdoc、単体 `.php` の HTML 混在、スタイル設定ダイアログの `html`/`php` 表切替と上書き保存、Markdown `php` フェンスの `Variable`/`Keyword`/`CommentLine` とスタイル解決、PHP の `QuestionMark` 区切り・`Substyle(6/7/8)`・大文字小文字無視・柔軟ヒアドキュメント（インデント終端、終端後のコード、終端行の `?>`）、R の `Substyle(1)`・ドット始まり/含む識別子・raw 文字列（複数行）・`%...%` インフィックス/未閉・`...`/`..1`・バッククォート・`.5`・`BASE PKG FUNCTION`/`REC PKG FUNCTION`、Ruby の class/module/def 名・`def self.`・`.` 後メソッド呼び出し・特殊グローバルを含む変数/シンボル・バッククォート・複数行単一引用符文字列・`::` 演算子、Python の class/def/decorator/PEP 614 任意式/文字列種別/複数行 f-string、JS テンプレート文字列、Perl の2部構成リテラル デリミタ間コメント（単一行/複数行、空白なし # デリミタ、非括弧デリミタの置換部）と同一行複数ヒアドキュメント（キュー順・補間/非補間/バッククォート・単一 heredoc 回帰・リセット）、`style_names` の実スタイル解決、`SyntaxStyles` の埋め込みスタイル/ユーザー上書き/フォールバック解決を検証。
- **Fortran 専用レクサー**: `LexerKind::Fortran` と `tokenize_fortran` を追加し、`fortran` と `fortran77` を `langs.rs` の `KIND_OVERRIDES` で割り当てる。上流 `LexFortran` に従い、自由形式では `!` 行コメント（`COMMENT`）、`!dec$` / `!dir$` / `!gcc$` / `!ms$` / `!$omp` 等のコンパイラ指令（`PREPROCESSOR`、`next == '$'` を含む）、最初の非空白が `#` の行全体（`PREPROCESSOR`）、単一引用符文字列（`STRING`）・二重引用符文字列（`STRING2`）と `''` / `""` の二重クォートエスケープ、未閉文字列（`STRING EOL`）、数値（`NUMBER`、先頭 `.` の小数・`b'1010'` / `o'77'` / `z'ff'` を含む）、大文字小文字を無視したキーワードクラス `instre1` / `instre2` / `type1`（`INSTRUCTION WORD` / `FUNCTION1` / `FUNCTION2`）、`isoperator` に合わせた演算子（`OPERATOR`）、`.` + 英字で始まるドット演算子（`OPERATOR2`、閉じ `.` が無ければ行末まで）、識別子（`IDENTIFIER`、`%` で終了）、行頭の 5 桁までの文ラベル（`LABEL`）、行末 `&` と継続行行頭 `&` の継続マーカー（`CONTINUATION`、`&` の後ろが空白のみまたは空白後に `!` コメントなら行継続、それ以外は演算子。継続中の空行・コメント行は継続状態を保持し、文字列内の `!` は文字列内容として扱い、文字列の継続は行末 `&` の後ろが空白のみのときに限る）を色分けする。固定形式（`fortran77`）では上流 `isFixFormat` に合わせて列 1（0 始まり 0）の `C` / `c` / `*` と列 1〜6 の `!` をコメント/指令、列 1〜5 の数字を `LABEL`、列 6 の非空白文字を `CONTINUATION`（文字列継続の再開は非 `0` のときのみ）、列 7〜72 をコード、列 73 以降を `COMMENT`（列 73 が `!` 指令なら `PREPROCESSOR`）として扱う。文字列は無閉なら `STRING EOL` とし、自由形式では行末 `&`、固定形式では列 6 継続マーカーで次行へ文字列状態を持ち越す（`LexState` の `fortran_continued_line` / `fortran_string`、`reset_embedded_code_state` でクリア）。`TokenKind` に `String2` / `Operator2` / `Continuation` を追加し、`style_names()` を `STRING2` / `OPERATOR2` / `CONTINUATION` へ解決させる。`npp-ui::markdown_preview` のフォールバック色にも追加。上流 `_lexerID` が `f77` の固定形式を同梱スタイル表名 `fortran77` へ解決するよう `Language::lexer()` を補正した。残差: 上流の折りたたみ（`fold`、コメント折りたたみを含む）は未対応。数値は上流の `SCE_F_NUMBER` 同様に符号付き指数 `1.0e-3` を `1.0e` / `-` / `3` に分割する。同梱 fortran 表に `STRING EOL`（styleID 5）が無いため未閉文字列は既定色へフォールバックする。固定形式の列 6 が空白のときの上流の空白 `CONTINUATION` スタイルは見えないためトークンを出さない。`prevState` の行をまたぐ古い文字列状態の挙動は引き継がず、直前行が未閉かつ現行が列 6 継続マーカーのときだけ文字列を継続する。
- **Lua 専用レクサー**: `LexerKind::Lua` と `tokenize_lua` を追加し、`lua` を `langs.rs` の `KIND_OVERRIDES`（`CL_LIKE_OVERRIDES` からは除外）で割り当てる。上流 `LexLua` に従い、`--` 行コメント（`COMMENT LINE`）、`--[[...]]` / `--[=[...]=]` のレベル対応長括弧ブロックコメント（`COMMENT`、`LongDelimCheck` 相当の `=` 最大 254）、`---` で始まり空白行を挟んで続くドキュメントコメント（`COMMENT DOC`、`LexState::lua_doc_comment`）、`[[...]]` / `[=[...]=]` の長括弧文字列（`LITERAL STRING`、`TokenKind::LiteralString` を追加し `style_names()` を `LITERAL STRING` へ解決。`LexState::in_long_bracket` にレベル、`in_block_comment` でコメント/文字列を区別して複数行継続）、`'...'` / `"..."` の引用符文字列（`CHARACTER` / `STRING`、`\"` / `\'` / `\\` スキップ、行末バックスラッシュの複数行継続、`\z` の空白・改行スキップ、`LexState::in_string` / `lua_string_ws`）、未閉文字列（`STRING EOL`）、16 進・小数・指数・16 進浮動小数の数値（`NUMBER`、上流の広い継続文字集合）、`instre1` / `instre2` / `type1`〜`type6` と `substyle1`〜`substyle4` のキーワードクラス（`INSTRUCTION WORD` / `FUNC1`〜`3` / `USER KEYWORDS 1`〜`8`）、上流同様のドット/コロン区切り識別子チェーンの最長一致（`string.byte` は `FUNC2`、`math.ab` は `FUNC1` + 識別子 `.ab`、後続セグメントが `instre1` キーワードなら区切りの前で分割）、演算子（`OPERATOR`）、`goto` の直後のラベルと `::label::`（`LABEL`。ラベルが `instre1` キーワードなら `KEYWORD`、空白を含む `:: label ::` は空白を既定色にして各 `LABEL` を分離）、行頭 `$` のプリプロセッサ（`PREPROCESSOR`）、行頭 `#!` の行コメントを色分けする。`npp-ui::markdown_preview` のフォールバック色にも `LiteralString` を追加。テスト: 行/ブロックコメントの長括弧レベルと不一致、ドキュメントコメント継続、長括弧文字列の複数行・レベル、引用符文字列のエスケープ・複数行継続・`\z`・未閉、数値、キーワードクラス（実モデルの `instre1`/`instre2`/`type1`/`type2` と語彙追加時の `type3`/`type4`/`substyle1`〜`4`）、識別子チェーン、演算子、ラベル・`goto`、`LexState` リセット、`style_for_kind` 解決を検証。残差: 上流の折りたたみ（`fold`）は未対応。同梱 lua 表に `STRING EOL` の WordsStyle が無いため未閉文字列は既定色へフォールバックする。`#!` は行ベースのため文書先頭以外の行頭でも行コメントとして扱う（上流は文書先頭のみ）。
- **Erlang 専用レクサー**: `LexerKind::Erlang` と `tokenize_erlang` を追加し、`langs.rs` の `KIND_OVERRIDES` で `erlang` を専用レクサーへ割り当てる。上流 `LexErlang` に従い、`%` コメント（`DEFAULT COMMENT`）、`%%` 関数コメント（`FUNCTION COMMENT`）・`%%%` モジュールコメント（`MODULE COMMENT`）、`type3` / `type4` のドキュメントヘルパー/マクロ語（`DOCUMENTATION HELPER IN COMMENT` / `DOCUMENTATION MACRO IN COMMENT`）、`"..."` 文字列（`STRING`、連続バックスラッシュの偶数/奇数による終端判定）、`$c` / `$\n` / `$\\` 等の文字（`CHARACTER`）、`'...'` 引用アトム（`ATOM QUOTED`）と `@` を含む引用ノード名（`NODE NAME QUOTED`）、`abc` アトム（`ATOM`）、`node@host` ノード名（`NODE NAME`）、`Var` / `_` 変数（`VARIABLE`）、`?MACRO` マクロ（`MACRO`）と `?'...'` 引用マクロ（`MACRO QUOTED`）、`#rec` レコード（`RECORD`）と `#'...'` 引用レコード（`RECORD QUOTED`）、数値（`NUMBER`、`16#FF` / `2#1010` / `36#Z` の基数付き、小数、指数、符号付き数値）、`instre1` の予約語（`RESERVED WORDS`）と `instre2` の BIF（`BUILT-IN FUNCTIONS`）、`type1` のプリプロセッサ（`PREPROCESSOR`）と `type2` のモジュール属性（`MODULE ATTRIBUTES`）、`foo(` / `foo/1` の関数名（`FUNCTION NAME`）、`mod:` のモジュール名（`MODULE NAME`）、演算子（`OPERATORS`、`.*` 等のドット結合を含む）を色分けする。不正な基数・桁のない基数表記（`2#` 等）・不完全な指数・`?`/`#` の後にマクロ/レコードが続かない場合は `Error`（`UNKNOWN: ERROR`）にする。複数行の文字列・引用アトム・引用マクロ・引用レコードは `LexState::erlang_quote`（`ErlangQuoteState`）で次行へ持ち越し、`reset_embedded_code_state` でクリアする。`TokenKind` に `CommentFunction` / `CommentModule` / `Atom` / `AtomQuoted` / `Record` / `RecordQuoted` / `NodeName` / `NodeNameQuoted` / `FunctionName` / `MacroQuoted` を追加して `style_names()` を erlang の実スタイル名へ解決させ、`Comment` に `DEFAULT COMMENT`、`Error` に `UNKNOWN: ERROR` を追加する。`npp-ui::markdown_preview` のフォールバック色にも追加。残差: 上流の折りたたみ（`fold`）は未対応。単独の `+` / `-` は上流が演算子スタイルにしない箇所も本移植では `Operator` とし、`1.0e-3` のような符号付き 1 桁指数も数値として扱う（上流の指数符号スキップの癖は再現しない）。`%%`/`%%%` コメントの `@...` 検出は上流の文字走査の癖を単純化し、`{@macro}` 内の `}` 直前までを `type4` とする。未閉の引用リテラルは上流では `UNKNOWN` のまま閉じるまで保留されるが、行単位では字句スタイルで出力し `erlang_quote` を持ち越す。
- **VHDL 専用レクサー**: `LexerKind::Vhdl` と `tokenize_vhdl` を追加し、`langs.rs` の `KIND_OVERRIDES` で `vhdl` を専用レクサーへ割り当てる。上流 `LexVHDL` に従い、`--` 行コメント（`COMMENT`）、`--!` 行コメント（`COMMENT LINE BANG`、`TokenKind::CommentLineBang` を追加し `style_names()` を実スタイル名へ解決）、`/* ... */` ブロックコメント（`COMMENT BLOCK`、`LexState::vhdl_block_comment` で複数行保持）、`"..."` 文字列（`STRING`、`""` エスケープ、未終端は `STRING EOL` で次行へ持ち越さない）、`'x'` 文字リテラル（上流同様 `STRING`）と属性 `'`（`sig'event` の tick は既定色、`event` は `type1` の `ATTRIBUTE`、`'('x')` の曖昧な tick 判定を含む）、数値（`NUMBER`、`16#FF#` / `2#1010#` 等の基数付き、小数、指数）、大文字小文字無視の `instre1`（`INSTRUCTION`）/ `instre2`（`STD OPERATOR`）/ `type1`（`ATTRIBUTE`）/ `type2`（`STD FUNCTION`）/ `type3`（`STD PACKAGE`）/ `type4`（`STD TYPE`）/ `type5`（`USER DEFINE`）、識別子（`IDENTIFIER`、`.` で終了）、`\...\` 拡張識別子（閉じ `\` または行末まで `IDENTIFIER`）、演算子（`OPERATOR`、1 文字ずつ。上流同様に `<<...>>` 外部名と `?` を演算子文字として扱う）を色分けする。`npp-ui::markdown_preview` のフォールバック色にも `CommentLineBang` を追加。残差: 上流の折りたたみ（`fold`）は未対応。上流は指数の符号で数値を分割するが、本移植は `1.0e-3` のような符号付き 1 桁指数を数値に含める（基数付き `16#FE+1` は従来通り分割）。ブロックコメント開始直後の `/*/` は上流同様に `*/` の重なりを認める。
- **Tcl 専用レクサー**: `LexerKind::Tcl` と `tokenize_tcl` を追加し、`langs.rs` の `KIND_OVERRIDES` で `tcl` を専用レクサーへ割り当てる。上流 `LexTCL` に従い、`#` コメント（`COMMENT` / `COMMENT LINE`、行頭 `##`・`#-` の `COMMENT BOX` 継続、`#~` の `BLOCK COMMENT`、コメント末尾の奇数バックスラッシュによる `COMMENT LINE` 継続）、コマンド位置のキーワードクラス（`instre1` → `TCL KEYWORD`、`instre2` → `TK KEYWORD`、`type1` → `iTCL KEYWORD`、`type2` → `TK COMMAND`、`{expand}` の `type3` → `EXPAND`、`type4`〜`type7` → `USER1`〜`USER4`、先頭 `:` を除去した `::set` 相当）、`"..."` 引用符文字列（`IN QUOTE`、バックスラッシュによる次文字スキップ、複数行継続、引用符内の `[` / `]` / `$` は `OPERATOR` に分割）、`{` / `}` / `[` / `]` / `(` / `)` と `;`（`;` 自体は既定色）、`$var` / `$arr(idx)` 変数（`SUBSTITUTION`、括弧内の `(`${ , ")` , ","` は `OPERATOR` でカンマ後の `"..."` などは通常解析へ復帰）、`${...}` 波括弧置換（`$` と `{` は `OPERATOR`、中身は `SUB BRACE`、複数行継続）、数値（`NUMBER`、16進文字を含む上流の広い継続文字集合、`-数字` と空白/演算子後の `#FF` 形式）、先頭 `-` の修飾子（`MODIFIER`）、バックスラッシュによる次文字スキップ、演算子（`OPERATOR`）を色分けする。`TokenKind` に `CommentBox` / `Substitution` / `SubBrace` / `Modifier` / `InQuote` を追加し、`style_names()` を `COMMENT BOX` / `SUBSTITUTION` / `SUB BRACE` / `MODIFIER` / `IN QUOTE` へ解決させ、`CommentBlock` の末尾に `BLOCK COMMENT` を追加する。`npp-ui::markdown_preview` のフォールバック色にも追加。複数行状態は `LexState` の `tcl_line_state`（`TclLineState`: Default / OpenComment / OpenDoubleQuote / CommentBox）、`tcl_sub_brace`、`tcl_command_expected` に保持し、`reset_embedded_code_state` でクリアする。テスト: コメント種別とボックス/バックスラッシュ継続・大文字小文字の境界、文字列/エスケープ/波括弧/バックスラッシュ、変数と配列添字、コマンド位置のキーワードクラス（`instre1`/`instre2`/`type1`/`type2`/`type3` の `{expand}` と語彙追加時の `type4`〜`type7`）、数値・修飾子・演算子・`proc`、引用符と `${...}` の複数行状態、`LexState` リセット、`style_for_kind` 解決を検証。残差: 上流の折りたたみ（`fold`）は未対応。上流の `WORD IN QUOTE` は分類条件の状態検査が `IN_QUOTE` と一致せず到達しないため出力しない。`subParen` は行内ローカルで行をまたいで保持しない。波括弧 `{...}` のネストは折りたたみ専用で、行をまたぐ状態としては保持しない（上流どおり）。
- **Verilog 専用レクサー**: `LexerKind::Verilog` と `tokenize_verilog` を追加し、`langs.rs` の `KIND_OVERRIDES` で `verilog` を専用レクサーへ割り当てる。上流 `LexVerilog` に従い、`//` 行コメント（`COMMENT LINE`）・`//!` バングコメント（VHDL と共通の `COMMENT LINE BANG`）・`/* ... */` ブロックコメント（`COMMENT`、複数行継続）、`"..."` 文字列（`STRING`、`\"` / `\'` / `\\` エスケープ）と未終端文字列（`STRING EOL`、上流同様に次行へ継続しない）、基数付き（`8'hFF` / `4'b1010` / `'d10` / `32'sh_FF` / `?` 桁）・小数・指数の数値（`NUMBER`）、`instre1` キーワード（`INSTRUCTION WORD`）・`instre2` のシステムタスク `$display` 等（`KEYWORD`）と `type1`〜`type8` クラス、識別子（`IDENTIFIER`、`.` で分割しドット直後の語はキーワード判定を抑止、`\escaped` は空白まで）、演算子（`OPERATOR`、1 文字ずつ）、バックチックのコンパイラ指令（`` `define `` / `` `ifdef `` 等を `PREPROCESSOR`、バックチック直後の空白も取り込む）、`` `protected ``〜`` `endprotected `` 区間（既定色）、複数行 `(* ... *)` 属性（`TokenKind::Attribute`、同梱表に `ATTRIBUTE` が無く既定色）を色分けする。`TokenKind::CommentLineBang` は VHDL と共有し `style_names()` を `COMMENT LINE BANG` へ解決させる（`npp-ui::markdown_preview` のフォールバック色も共有）。上流 `LexVerilog` の `trackPreprocessor` / `updatePreprocessor` 相当として、`LexState::verilog_pp_state` に条件コンパイルのネスト（`ifdef` / `ifndef` / `elsif` / `else` / `endif`、各レベルの選択済みフラグ）と `define` マクロ表（オブジェクト/関数ライクなマクロ、引数、本体）、`undef` / `undefineall` を常時保持し、非アクティブ区間のトークンは `TokenKind::Inactive`（`INACTIVE`、同梱表に WordsStyle が無いため既定色）へ置き換える。アクティブな `` `define `` は行末 `\` の継続行を `LexState::verilog_pp_continuation` でつなぎ、継続行の本体を値へ連結し、継続行中のバックチック語は新たな条件指令として扱わない。`ifdef` / `ifndef` / `elsif` / `undef` のオペランドはコメント（`//` / `/*`）より前の最初の空白区切り語を採る。複数行状態は `LexState` の `in_block_comment` / `verilog_attribute` / `verilog_protected` / `verilog_after_dot` / `verilog_pp_state` / `verilog_pp_continuation` で保持し、`reset_embedded_code_state` でクリアする。テスト: 行/ブロックコメント、複数行ブロックコメント、文字列エスケープ・未終端、基数付き/小数/指数、キーワード/システムタスク/識別子のドット分割、ディレクティブ/属性/演算子/エスケープ識別子、複数行属性・`protected` 区間、条件コンパイル（未定義・`ifndef`・`elsif`/`else`/`endif`、ネスト、非アクティブ区間の `define` 無視）、`define`/`undef`/`undefineall`、`define` 継続・継続行の指令抑止、`style_for_kind` 解決、状態リセットを検証。残差: 上流の折りたたみ（`fold`）、`keywords3`〜`keywords5`（`WORD3` / `USER` / `COMMENT WORD`）、レクサープロパティ（`lexer.verilog.track.preprocessor` / `update.preprocessor` / `portstyling` / `allupperkeywords`）による切替、初期定義 wordlist 5（`ppDefinitions`）の読み込みは未対応（追跡は常時有効）。同梱 verilog 表に `STRING EOL` / `ATTRIBUTE` / `INACTIVE` の WordsStyle が無いため既定色へフォールバックする。上流の非アクティブは基本スタイルに `activeFlag`（0x40）を付ける方式だが、本移植は基本種別を失う単一の `Inactive` にまとめる。属性は上流 `LexVerilog` では特別扱いされないが、本移植では `(* ... *)` を複数行対応の `Attribute` としてトークン化する。
- **SQL 専用レクサー**: `LexerKind::Sql` と `tokenize_sql` を追加し、`langs.rs` の `KIND_OVERRIDES` で `sql` を専用レクサーへ割り当て、`CL_LIKE_OVERRIDES` から `sql` を除外する。上流 `LexSQL` に従い、`--` 行コメント（`COMMENT LINE`）、`#` 行コメント（常時有効の独自拡張 `lexer.sql.numbersign.comment`。上流は既定 false だが本移植は `#` から行末までを `CommentLine` として色分けする。上流の `COMMENT LINE DOC` は同梱表に無いため `COMMENT LINE` へフォールバック）、`/* ... */` ブロックコメント（`COMMENT`、上流同様に非ネスト）、`/**` / `/*!` ドキュメントコメント（`COMMENT DOC`）と内部の Doxygen/PLDoc キーワード（`CommentDocKeyword`、`type1` と組み込み既定語彙を照合し、未知語・非空白区切りは `CommentDocKeywordError`。同梱 sql 表に `COMMENT DOC KEYWORD` / `COMMENT DOC KEYWORD ERROR` が無いため `COMMENT DOC` へフォールバック）、SQL*Plus コマンド（`SqlPlus` / `SqlPlusPrompt` / `SqlPlusComment`。`type2` と組み込み既定語彙を Lexilla の `~` 省略記法（`InListAbbreviated`）で照合し、`rem*` は行末まで `SQLPLUS COMMENT`、`pro*` は行末まで `SQLPLUS PROMPT`。専用スタイルが無いため `KEYWORD` / `STRING` / `COMMENT LINE` へフォールバック）、単一引用符文字列（`STRING2`、`''` エスケープ、`sql_backslash_escape` 設定に従うバックスラッシュエスケープ、複数行）、二重引用符文字列（`STRING`、上流 `SCE_SQL_STRING` と同じ `""` エスケープ・複数行）、バッククォート/角括弧引用識別子（`QuotedIdentifier`、二重デリミタエスケープ・複数行。上流既定の `lexer.sql.backticks.identifier` は無効だが本移植では常に有効、角括弧は上流に無い拡張。同梱表に `QUOTED IDENTIFIER` が無いため `STRING` へフォールバック）、Oracle `q'...'` クォート演算子（`QOperator` / `Q OPERATOR`、対応閉じ記号 `[`→`]` / `(`→`)` / `{`→`}` / `<`→`>` と任意文字、複数行）、ドル引用文字列（`STRING`、`$$...$$` / `$tag$...$tag$`、複数行）、数値（`NUMBER`、整数・小数・指数・符号・先頭ドット、`0x` / `0b` は上流拡張）、大文字小文字を無視した `instre1` / `instre2` / `type1`（ドキュメントコメント内のみ）/ `type2`（SQL*Plus）/ `type3` キーワード（`Keyword` → `KEYWORD`、`Keyword2` → `USER1`、`Type3` → `KEYWORD2`）、ドット付き識別子（常時有効の独自拡張 `lexer.sql.allow.dotted.word`。`.` を含む語を1トークンにしてキーワードクラスと照合する）、1 文字ずつの演算子（`OPERATOR`）を色分けする。複数行状態は `LexState::sql_line_state`（`SqlLineState`: Default / BlockComment / BlockCommentDoc / SingleQuote / DoubleQuote / Backtick / Bracket / QOperator(char) / DollarQuote(String)）に保持し、`reset_embedded_code_state` でクリアする。`TokenKind` に `QOperator` / `SqlPlus` / `SqlPlusPrompt` / `SqlPlusComment` / `QuotedIdentifier` / `CommentDocKeywordError` を追加し、`style_names()` を対応スタイルへ解決させる（`npp-ui::markdown_preview` のフォールバック色にも追加）。上流 `LexSQL` には `@var` / `:var` の変数ルールが無いため `:` は演算子、`@` は既定色のまま（`$` はドル引用文字列のみ）とする。テスト: 行/ブロック/ドキュメントコメント、非ネスト、単一/二重引用符エスケープ、引用識別子、`q'...'`、数値、大小文字無視キーワードと `instre2` 注入、SQL*Plus（`a~ppend` の省略記法・`prompt` / `remark` の行末状態・`type2` 注入）、Doxygen キーワードとエラー（複数行継続・`*/` 衝突・`type1` 注入）、`#` コメント、ドット付き識別子、演算子、`@` / `:` / `$`、複数行・未終端状態、`style_for_kind` 解決とフォールバック、状態リセットを検証。残差: 上流の折りたたみ（`fold`）のみ未対応。
- 残差: Lexilla の完全移植ではなく行単位トークナイザ。Perl は複数行 quote-like・2部構成リテラルのデリミタ間コメント・同一行複数ヒアドキュメント・`__DATA__` / `__END__`・`^D` / `^Z` によるデータセクション開始対応済み（`__DATA__` / `__END__` は上流コードが語境界のみ判定するのに対し本移植は行頭条件を明示、`^D` / `^Z` は上流同様に通常コード中の位置を問わず開始し制御文字自体もデータ扱い）。Shell には上流 LexBash にもデータセクションが無い。その他言語固有の細部、その他の専用レクサー状態（YAML/JSON/TOML/Makefile/Batch/CMake/Properties・INI/PowerShell/Diff/VB/LaTeX/MATLAB/Fortran/Lua/Erlang/Tcl/VHDL/Verilog/SQL は対応済み）は未対応。CMake は折りたたみ（`fold`）を未対応（`#[[...]]` / `#[=[...]=]` は非ネスト・レベル一致の閉じ判定と複数行状態に対応済み）。Diff は上流 styles 7〜11 用の専用 WordsStyle が同梱表に無いため既存スタイルへフォールバックし、折りたたみ（`fold`）も未対応。VB は複数行文字列オプション（`lexer.vb.strings.multiline`）・折りたたみ（`fold`）・`STRING EOL` の専用 WordsStyle を未対応とする。LaTeX は折りたたみ（`fold`）のみ未対応（任意引数の先読みと開始行ロールバックは `tokenize_line_with_lookahead` で対応済み、先読みなしの `tokenize_line` では未適用）。
  MATLAB は折りたたみ（`fold`）を未対応とし、Octave モードは `matlab` 言語のグローバル切替（`Config::matlab_octave_mode`）として上流 `ColouriseOctaveDoc` 相当の差分を実装済みだが、独立言語ではなく Octave 専用キーワード表・スタイル表は持たない。上流 line state の 8 ビット折り返しレベルは再現せず i32 で保持、未終端文字列は上流同様にエラー専用スタイルを持たない。
  Fortran は折りたたみ（`fold`）と `STRING EOL` の専用 WordsStyle を未対応とする。
  Lua は折りたたみ（`fold`）と `STRING EOL` の専用 WordsStyle を未対応とする。
  Erlang は折りたたみ（`fold`）を未対応とし、単独の `+` / `-` と符号付き指数、`@...` 検出の一部の上流の癖は単純化している。
  VHDL は折りたたみ（`fold`）を未対応とし、符号付き指数は数値に含める。
  Tcl は折りたたみ（`fold`）を未対応とし、上流で到達しない `WORD IN QUOTE` を出力せず、`subParen` を行またいで保持しない。波括弧 `{...}` 自体は行をまたぐ状態として保持しない。
  SQL は折りたたみ（`fold`）のみ未対応（SQL*Plus キーワード、Doxygen コメント内キーワード、`#` コメント、ドット付き識別子は対応済み。`#` コメントとドット付き識別子は上流オプションを常時有効にした独自拡張、専用 WordsStyle が同梱モデルに無い SQLPLUS / COMMENT DOC KEYWORD / QUOTED IDENTIFIER 等は組み込み語彙と既存スタイルへのフォールバックで色分けする）。
  Verilog は折りたたみ（`fold`）、レクサープロパティによるプリプロセッサ追跡の切替、wordlist 5 の初期定義、`STRING EOL` / `ATTRIBUTE` / `INACTIVE` の専用 WordsStyle を未対応とし、`define` は `\` 継続行の本体を連結する（上流は1行のみ）。`ifdef`/`ifndef`/`elsif` のオペランドは最初の空白区切り語を採る。小数・符号付き指数は上流（`.` や符号で `NUMBER` 終了）と異なり1つの `NUMBER` に統合する。
  印刷 PDF の背景矩形と折り返しは埋め込み TrueType 本文フォントでは実測グリフ幅・フォントメトリクス基準だが、未収録グリフの幅計測と CJK Type0 等のフォールバック本文は近似幅・既定行送りのまま。

### M38: ドキュメントの未対応・持ち越し表記の棚卸し
- `docs/upstream-deviations.md` を正典として README / `docs/porting-plan.md` の古い未対応表記を同期。検索履歴・Find in Files・スクロールバー操作など実装済みの項目を「対応済み」へ更新し、Lexilla の残差表現、X11/Windows 実機検証、コード署名、印刷フォント埋め込み、Boost.Regex 残差、パラメータヒント API XML の扱いを最新化。
- README の状態表記を M0〜M38、残差一覧を現状に合わせて更新（ローカライズ 735 キー、構文トークン印刷、Project Panel 編集操作、検索マーカー系オプションを含む）。

### M36: 検索 / Find in Files のマーカー系オプション
- 上流 `FindReplaceDlg` の Mark タブ (`IDC_MARKLINE_CHECK` / `IDC_PURGE_CHECK`、`_doMarkLine` / `_doPurge`) と `FindHistory` の `bookmarkLine` / `purge`、`FinderConfig purgeBeforeEverySearch` 相当を実装。エディタの Mark All と Find in Files パネルにトグルを追加し、`config.json` と `config.xml` の `<FindHistory bookmarkLine purge>` / `<GUIConfig name="FinderConfig" purgeBeforeEverySearch>` を相互変換（既定は上流同様すべて無効）。
- 「Bookmark line」有効時は Mark All の各一致が触れる行（複数行一致は全行、空一致は開始行）を既存ブックマークを維持して追加（`EditorState::bookmark_match_lines` / `add_bookmark`）。
- 「Purge for each search」有効時は Mark All 前に既存の検索マークを消去し、Bookmark line 併用時はブックマークも消去（`EditorState::clear_bookmarks_in_range`、In selection 時は選択範囲のみ）。無効時の Mark All は既存マークへ追記し、Clear Marks も Bookmark line 有効時はブックマークを消去する。
- Find in Files の「Purge for every search」無効時は検索結果を累積し、有効時は検索開始前に結果一覧を消去する。In selection 有効で選択が空のときは Mark All / Clear Marks / Purge の対象範囲を空として扱い、文書全体を消去しない。ローカライズキーを `localization.rs` と `docs/lang.example.json` に追加。
- テストでブックマークの一致行付与（複数行・空一致）、範囲消去、マーク範囲クリップ、FIF 結果の累積/消去、config.json / config.xml 往復と旧設定の既定値を検証。

### M35: パラメータヒント（関数シグネチャ情報）
- `npp-core::signatures` を追加し、上流 `autoCompletion/<lang>.xml` 形式（`Environment` / `KeyWord func="yes"` / `Overload` / `Param`）のパーサと `<config_dir>/{autoCompletion,APIs}/<lang>.xml` ローダを実装。`<Environment>` の `ignoreCase` / `startFunc` / `stopFunc` / `paramSeparator` / `terminal` / `additionalWordChar` を解釈し、前後括弧・文字列・ネスト・終端を上流 `FunctionCallTip.cpp` と同じ規則で解析する `call_context_at`、引数数からオーバーロードを選ぶ `choose_overload_index`、現在の引数を強調したシグネチャを組み立てる `format_call_tip` を追加。
- API XML が無い言語・UDL や API に無い関数向けのフォールバックとして、現在文書の関数定義（最大 16 行 / 2048 バイトの複数行引数リスト対応）からシグネチャを抽出する `extract_signatures` を追加。Python / Rust / Go / JavaScript / TypeScript / PHP / Ruby / Lua / Pascal（`;` 区切り）/ VB / Swift / C・C++・C#・Java・D 系 / 汎用の定義を解析し、ネストした括弧・文字列内カンマ・行コメントを扱う。文書 200 万文字超または Large File Restriction の `allowAutoCompletion` 無効時は抽出をスキップする。
- `EditorView` に `auto_completion_func_params`（config.xml `funcParams`）の反映、入力時の自動更新（`(` / `,` / 表示中、IME・複数文字入力・自動クローズ経路を含む）、単語補完の抑止、Large File Restriction の `allowAutoCompletion` 連動（手動ヒントは API XML のみ Large File でも可）、Esc / 通常編集 / 言語変更でのクローズ、現在引数の強調・オーバーロード件数・説明付きポップアップ（フォントサイズ追従）、Edit メニューの Function Parameters Hint（Ctrl+Shift+Space）と Previous/Next Hint（Alt+Up/Down、ヒント非表示時または単一オーバーロード時は変更履歴移動へフォールバック）を追加。オーバーロードが複数あるときは上流 Scintilla のコールチップ矢印と同様に前後矢印を表示し、矢印クリックで前後のオーバーロードへ切り替える（`SCN_CALLTIPCLICK` の位置 1/2 に相当、それ以外のクリックは何もしない）。`docs/lang.example.json` にローカライズを追加。
- API XML ローダは `<config_dir>/{autoCompletion,APIs}` からモデル名・UDL 名・接頭辞・別名で探索し、共有 lexer 名による誤ロードを避ける。ルート構造（`NotepadPlus` / `AutoComplete`）を検証し、関数定義を含まない XML は次の候補へスキップする。
- テストで API XML 解析（`Environment`・オーバーロード・不正ノード許容・非 API 文書の拒否）、設定ディレクトリ読み込み（候補フォールバック・lexer 誤ロード防止・別名）、文字列/ネスト/終端を含む呼び出し解析、オーバーロード選択、引数分割、文書抽出（C++ 修飾メソッド/コンストラクタ、Python/Rust/PHP のネスト、Ruby 括弧付き/なし、Lua、Pascal、VB、TS ジェネリクス、複数行、コメント巻き込み防止）、ヒント整形と強調範囲、矢印クリックによるオーバーロードの前後移動（循環・引数数への適合）を検証。
- 残差: API XML は同梱せず、ユーザーが `<config_dir>/autoCompletion/` へ配置したものを読む。

### M34: カスタム tabContextMenu.xml の Doc ID 拡張
- 既定のタブ右クリックメニューは上流と同じく Doc ID 項目を含めないまま、カスタム `tabContextMenu.xml` の `MenuItemName="Copy Document ID"` を移植版拡張として解決できるよう、カスタムメニュー構築時の lookup に `copy_doc_id` 行（`TabMenuAction::CopyDocId`）を注入する。`ItemNameAs` によるラベル上書き、`FolderName` による既存/新規サブメニュー配置、`id="0"` 区切りに対応し、未指定なら既定メニューに現れない。
- テストで XML の `Copy Document ID` キー解決、未知項目の無視、拡張行のアクション/ラベルを検証。`docs/tabContextMenu.example.xml` に移植版拡張の例を追記。

### M33: スムーズフォントと仮想空白の実描画
- **スムーズフォント**: `editing_smooth_font`（config.xml `smoothFont`）を起動時と設定 Apply 時に GPUI の `App::set_text_rendering_mode` へ反映（有効時 `Subpixel`、無効時 `PlatformDefault`）。GPUI の設定はアプリ全体かつプラットフォーム依存で、Linux では Wayland/X11 とも GPU の dual-source blending 非対応時、および非 Opaque ウィンドウではグレースケールのままになる。上流の編集ビュー限定 `SCI_SETFONTQUALITY` とは適用範囲が異なる。
- **仮想空白**: `editing_virtual_space`（config.xml `virtualSpace`）を `EditorView::set_virtual_space` へ反映し、`EditorState` に `anchor_virtual` / `head_virtual` を追加。Scintilla `SCVS_USERACCESSIBLE | SCVS_RECTANGULARSELECTION` 相当として、行末を越える右移動・クリック・上下移動の列保持・Shift 選択・純仮想選択のコピー/カット/削除、Alt+ドラッグ矩形選択の仮想列（設定 OFF でも矩形選択は仮想列可）、仮想位置からの入力・IME 置換・改行・貼り付け・自動補完時の空白実体化（単一キャレットでは必要空白を同じ編集に含め 1 回の Undo にまとまる）に対応。マルチキャレットの各副キャレットも `extra_caret_virtuals` で主キャレットと独立した仮想列を持ち、上下のキャレット追加（仮想列の引き継ぎ）、Ctrl+クリック（仮想位置）、編集時の位置追従・仮想空白の消費、Undo/Redo、描画オフセット、スクロール幅、無効化時のクリアで保持・更新する。仮想位置上の Delete は Scintilla `Editor::Clear` と同様に仮想空白を実体化して後続文字を削除し（文末では空白のみ実体化、単一キャレットの 1 回の Undo にまとまる）、マルチキャレットでは各キャレットの仮想列を個別に実体化し行末文字は削除しない。Backspace は各キャレットの仮想列を 1 列ずつ減らしてから前の文字を削除する。矩形選択のコピー/入力は行末より右の列を空白でパディングし、キャレット・選択・矩形選択・ステータスバー列・横スクロール追従を仮想列で描画する。
- **横スクロール計測**: 横スクロール最大量・キャレットの横自動追従・補完ポップアップ/IME 範囲の座標を、GPUI のテキストシステムで書記素クラスタごとに実測した送り幅と描画と同じ 4 スペース基準のタブストップから算出する（非等幅フォント・CJK・絵文字・結合文字に対応）。行幅は文書版・フォント・サイズごとにキャッシュし、行数が同じ単一編集（キャッシュが直前版）では変更行範囲（`EditorState::change_line`..`change_end_line`）だけを再計測する。行数変化・複数編集の版飛び（マクロ再生等）・折り返し切替後は全行を再計測する。可視行の描画・ヒットテストは従来どおり実シェーピングを使う。計測ロジックは `editor_view::text_metrics` に切り出し、非等幅グリフ幅・タブストップ・CJK/絵文字/結合文字・幅キャッシュ・最大幅/スクロール量・仮想空白・キャレット追従の単体テストを追加。
- **折り返し計測**: 折り返しの行分割を文字数（`chars_per_row`）から、利用可能なエディタ幅（ビューポート幅 - ガター - 縦スクロールバー）、GPUI で計測した書記素クラスタごとの送り幅、描画と同じ 4 スペース基準のタブストップによる実測幅へ変更。空白（スペース/タブ/Unicode 空白）の直後で改行する Scintilla 相当の境界を優先し、行頭空白は語と一緒に残して空白のみの行を作らない。語やクラスタが 1 行幅を超える場合は書記素境界で強制分割し、CJK・絵文字・結合文字を安全に分割する（1 行に最低 1 書記素）。折り返し行キャッシュのキーは文書版・利用可能幅・フォントファミリ/実効サイズ（ズーム込み）・タブ設定・折り返し ON/OFF・折りたたみ改版で、変更時は無効化して再分割する（行数変化・折りたたみで可視行位置がずれるため全可視行を再分割し、書記素幅キャッシュは再利用、同一キーのフレームは再計算しない）。折り返し ON では `scroll_x=0`、キャレットの上下/Page移動は可視行を跨いで相対 x を保持し、クリック位置・選択・仮想空白・行番号・現在行/検索ハイライト・マルチキャレット・補完/IME 座標も折り返し行基準へ更新。計測/分割ロジックは `editor_view::text_metrics` に切り出し、非等幅グリフ・タブ・CJK/絵文字/結合文字・境界ちょうど・幅不足・空白境界/強制分割・行頭空白・キャッシュキー無効化の単体テストを追加。
- **行番号ガターとエッジ線**: 行番号ガター幅は表示する最大行番号（動的幅）または固定 5 桁の数字列の実測グリフ幅を GPUI のシェーピングで計測し、ブックマーク余白（表示時 12px）・折りたたみ/変更履歴ストリップ（14px）・数字余白（12px、最小 24px）を加えて算出する（`editor_view::text_metrics::line_number_gutter_width`）。固定幅は 5 桁を基準にしつつ文書が 6 桁以上になれば広がる。行番号の右揃え、クリック/IME 座標、テキスト開始 x、横スクロール可視幅、折り返し計算は同じ `EditorView::gutter_width()` を使う。エッジ線は Scintilla の edge column と同じく `edge_column × 実測スペース幅`（`text_metrics::edge_line_x`、Scintilla `ViewStyle::spaceWidth` / `EditView.cxx` `DrawEdgeLine` の `column * spaceWidth` に相当）で、比例フォントでもスペース文字の実測送り幅を 1 カラムの基準とする。タブ幅はタブ送りにのみ作用し縦ガイドの x は変えない。フォント/ズーム変更時は `TextMetrics` を再構成して数字・スペースの実測幅を再取得する。単体テストで数字グリフ幅・桁数変化・固定/動的ガター・ブックマーク/余白・エッジ線位置・フォント/ズーム変更・ゼロ幅/NaN/負値防御を検証する。GPUI 実ウィジェットでの結合テストは未実施。
- **テスト**: 仮想移動/縦移動の列保持/Backspace/Delete（仮想位置の実体化と後続削除・文末・読み取り専用・Undo）/改行・複数行貼り付け・空入力の Undo/選択/矩形選択のパディング/IME 仮想置換/自動補完/選択文字数/クリック列丸め、主キャレットと副キャレットの独立仮想列（追加・上下追加・複数キャレット入力/Backspace/Delete・編集追従・Undo/Redo・クリア）と、`text_rendering_mode(true/false)` のマッピングを検証。
- **残差**: 行幅・折り返し幅の計測は書記素単位の送り幅の加算で、カーニング/リガチャや構文の太字・斜体ランによる幅差は考慮しない。タブ描画と折り返し計測のタブストップは GPUI の 4 スペース固定タブストップで言語別タブ幅設定を反映しない（タブ設定の変更ではキャッシュを無効化するが、タブ幅に応じた停止位置の変更は未反映）。折り返しキャッシュは行数が同じ単一編集（版が直前のキャッシュから +1）で幅・フォント/ズーム・タブ・折り返し・折りたたみのキーが一致する場合に変更行範囲だけを差分再分割し、前後の行の折り返し結果を再利用して後続行の `line_start` マッピングだけを更新する（キー変更・行数変更・版飛び・不正な変更範囲は全可視行を再分割）。スムーズフォントは GPUI のアプリ全体設定のためプラットフォームがサブピクセル描画非対応なら効果が出ない。

### M32: Markdown プレビューの画像実表示・数式・コードブロックハイライト
- **画像**: `![alt](src)` を `Run::image` として解析し、段落・見出し・リスト・テーブル・引用内でも GPUI の `img()` で表示。ローカル画像は現在の文書ディレクトリを基準に相対パス・絶対パス・`%XX` パーセントデコードを解決して、正規化後のパスが文書ディレクトリ配下にあることを検証する（`../` によるディレクトリ外参照・`file:` / `javascript:` 等のスキーム・存在しないファイル・未対応拡張子は代替表示）。`data:` URI 画像は base64（大文字小文字を問わない `;base64`、パディング省略・空白混在・パーセントエスケープされた base64 を含む）とパーセントエンコード形式に対応し、MIME パラメータ（`;charset=...` 等）を許容する。対応 MIME は GPUI がデコードできる `image/png` / `image/jpeg`（`image/jpg`）/ `image/gif` / `image/webp` / `image/svg+xml` / `image/bmp` / `image/tiff`（`image/tif`）/ `image/x-icon` / `image/x-portable-anymap` で、SVG は既存のローカル SVG と同様に画像としてのみ描画しスクリプトを実行しない。一時ファイルは作らず、デコード済みバイト列をメモリ上の `gpui::Image::from_bytes` へ渡し、デコード結果は保持データ量 16 MiB 上限（キー/URI/デコード済みバイトを計上）のメモリキャッシュで再利用する。フォールバック表示のラベルは URI 全文ではなく先頭 64 文字と文字数の短縮表記にする。未知の MIME、不正な base64 やパーセントエスケープ、空データ、デコード後 8 MiB 超（`MAX_DATA_URI_IMAGE_BYTES`）は `[image: alt] src` の代替表示へフォールバックする。http/https リモート画像はネットワーク取得・追跡を避けるため意図的に未対応とし、これも代替表示へフォールバックする（プレビューはネットワーク取得を行わない）。ローカル画像と data URI 画像は共通の拡大ビューア状態でクリック時にモーダルオーバーレイの拡大表示へ切り替わり、再クリック・背景クリック・Esc で閉じる。拡大表示では、ドラッグでパン（4px を超える移動はクリック閉じと区別）、ホイールでカーソル位置基準のズーム（フィット基準 25%〜800%、Ctrl+= / Ctrl+- は中央基準）、Ctrl+0 で等倍フィットへリセットできる。パンは画像が画面より大きい範囲で端にクランプされ、画面に収まる間は中央に固定される。画像の自然寸法はラスタはファイルヘッダまたはメモリ上の画像ヘッダ、SVG は幅・高さまたは viewBox から取得し、取得できない場合は従来の等倍フィット表示へフォールバックする。拡大状態は文書パスとバッファ版に紐づき、文書切替・再読込・内容編集による再レンダリングでリセットされる。リンク内の画像は文書内アンカーならプレビュー内スクロール、安全な URL ならクリックで開く（拡大よりリンクを優先）。表示は最大幅 100%・最大高 520px、拡大表示は画面の 92% を上限とする。
- **数式**: インライン `$...$` とディスプレイ `$$...$$` を `latex-rust` 2.1.1（MIT OR Apache-2.0、STIX Two Math は OFL-1.1、dvipsnames は LPPL-1.3c、通知は `THIRD-PARTY.md` / `NOTICE` に収録）の SVG レンダラで画像化し、呼び出し元の文字色（引用の muted 等）を反映する。インライン数式は通常 10pt、見出し（h1〜h6）内では本文 14px に対する見出しフォントサイズ（24/20/17/15/14/14px）の比率で SVG の `font_size_pt` を拡大し（ディスプレイ数式は 15pt のまま）、見出し内の複数数式・混在テキスト・アンカー ID を維持する。レンダリング結果は `(latex, display, color, font_size)` でメモリキャッシュし、失敗結果もキャッシュする。SVG デコード失敗時は `with_fallback`（見出し内は見出しサイズ、通常は 13px）、パース不能・未対応の LaTeX は `$...$` / `$$...$$` のコード表示へフォールバックする。リンク内の数式は文書内アンカーならプレビュー内スクロール、安全な URL ならクリックで開く。
- **混在行のベースライン**: 段落・見出し・リスト・テーブル・引用でテキスト・インラインコード・インライン数式画像・画像が同一行に混在する場合、`items_end` と各要素の下マージンで共通ベースラインへ揃える。数式は `latex-rust` のレイアウト結果（em 単位の高さ・深さ）を `96/72` 倍して SVG のピクセル寸法とベースラインを算出し、画像は下端をテキストベースラインに合わせて上下 4px のパディングを保持する。テキストは明示的な行高（本文 14px で 20px、見出し・表はサイズ比例）と代表的な ascent/descent 比からベースラインを近似する。`render_inline` は各要素の `InlineVerticalMetrics` を集め、`layout_inline_baseline` / `inline_baseline_bottom_margins` の純粋関数で下マージンを計算して適用する。画像のみの行、異なるサイズの画像、数式とテキスト混在、見出し内数式、空テキスト・不正値は単体テストで検証する。
- **コードブロック**: フェンス言語から `langs.model.xml` の言語を解決（`js`/`ts`/`py`/`sh`/`c++`/`c#`/`rs`/`yml`/`md` 等のエイリアス）し、`npp-core::lexer` の複数行 `LexState` を引き継いでトークン化。`StyleTable` とユーザースタイル上書きの前景色・太字・斜体を適用する。`stylers.model.xml` に定義の無い言語（`markdown` / `md` フェンス等）は内蔵のフォールバック色・太字で色分けし、未知言語・`text` 等は従来の等幅単色。
- **残差**: リモート画像（http/https はネットワーク取得・追跡を避けるため意図的に未対応）、`latex-rust` が未対応の TeX 構文（KaTeX/MathJax 相当の完全互換ではない）。混在行のベースライン揃えは実装済みだが、テキストのベースラインは GPUI のプラットフォームフォント実測ではなく代表的な ascent/descent 比（0.9 / 0.25）による近似のため、実際のフォントにより 1〜2px 程度ずれ得る。複数行に折り返したテキストチャンクは最終行ベースラインを後続の数式/画像と揃え、flex の全要素で最大の descent を共用するため、深い数式を含む段落では他の行にも同じ descent 分の余白が入る。GPUI の実ウィジェット結合テストやピクセル比較は行わず、ベースライン計算・スクロール位置計算・スラッグ・明示 ID 抽出/衝突解決・アンカー解決・状態リセット・見出し数式のサイズ/キャッシュ分離・数式寸法のスケーリングは単体テストで検証する。

### M31: 検索正規表現の Boost.Regex 互換機能
- 正規表現エンジンを `regex` から `fancy-regex` 0.22 へ移行し、先読み・後読み（固定長・可変長）・後方参照（番号・名前）・`\K` に対応。通常パターンは `fancy-regex` 内部の `regex-automata` / `regex-syntax` 高速経路を使う。
- `find_all` / `find_next` / `replace_all` を `fancy-regex` の `RegexInput` と実行時エラー（`FindError::RegexRuntime`）へ対応。範囲検索は `haystack[..hi]` に `range(lo..hi)` を適用し、後読みは範囲開始前を参照でき、先読みは optimizer の有無にかかわらず Scintilla/Boost と同じく範囲終端までに制限される。置換は一致をストリーム処理し、`$1` / `${name}` / 名前付き参照を ASCII キャプチャ名規則（旧 `regex` 互換、`$1円` はグループ 1 + `円`）で展開する。単語単位の境界判定は `\K` 後の報告範囲で従来どおり行う。
- `FindError::RegexRuntime` は `find_in_files` / `find_in_files_list` / `replace_in_files_*`、エディタの単一置換、UI の開きタブ検索でも `Err` として伝播し、Find/Replace in Files のエラー表示（`fif.search_failed` / `fif.replace_failed`）へ出す。Replace in Files は全候補ファイルを事前検証してから書き込むため、実行時エラーでディスクが途中まで更新されない。開きタブも事前検証後に更新し、バックグラウンド側が失敗した場合は置換済みの開きタブ件数をエラー表示へ併記する。
- テストで先読み・肯定/否定後読み（可変長含む）・番号/名前付き後方参照・`\K` の検索と置換・`$1` の直後に非 ASCII が続く置換・空一致・後方検索/折り返し・範囲境界の look-around・バックトラック上限エラーの通常/FIF 伝播・不正パターンを検証。

### M30: 言語別インデントの langs.xml 相互変換
- 上流の言語別インデントは `stylers.xml` ではなくユーザー `langs.xml` の `<Language tabSettings="0x80|size">`（モデル既定は `langs.model.xml`、`Lang::setTabInfo` / `NppParameters::insertTabInfo`）に保存される。`LanguageDef` に `tab_width` / `use_spaces` / `backspace_unindent` を追加し、`tabSettings` のデコード・エンコード（`0x80` = スペース、下位 7bit = タブ幅、0/負値は設定上書きなし）を実装。実効インデントはユーザー上書き → 同梱モデル既定（python/yaml は 4 スペース）→ グローバルの順。
- `Config::import_langs_xml` / `merge_langs_xml` / `export_langs_xml` / `save_langs_xml` を追加。起動時は `config.json` の上書きを優先し、未設定言語だけ `langs.xml` の差分を取り込む。設定 Apply 時に既存 `langs.xml`（無ければ `langs.model.xml`）の `tabSettings` のみを更新して保存し、XML 破損時は途中出力せずエラーを返す（キーワード等は保持、上書きの無い言語はモデル既定を書き出す）。明示 `tabSettings="0"`/負値・属性欠落は `LanguageIndent::inherit_global` として保持し Reset 可能。非 UTF-8 の入力をデコードし、書き出しは UTF-8。開いているタブへの Apply も `indentation_for` に統一。`langs.xml` 保存失敗はステータス表示。テストで往復・モデル既定・明示リセット・XML エンティティ保持・非 UTF-8・config 優先マージを検証。

### M29: Project Panel とプロジェクト横断検索
- `npp-core::project` を追加: `<NotepadPlus><Project><Folder><File>` 形式のプロジェクトワークスペース XML の読み書き（相対/絶対パス解決、ネストフォルダ、名前・フォルダ編集ヘルパー）、ディレクトリからの再帰ツリー作成（隠しファイル/フォルダとシンボリックリンクを除外）、ファイル列挙と `FileFilter` 適用。テストで XML 往復・フィルタ・編集ヘルパー・ディレクトリ走査を検証。
- Project Panel 1/2/3 を `npp-ui` に追加（View メニュー、左パネル、3 パネル切替）。New/Open/Save/Save As/Reload、Add Project/Folder/Files/Directory、Remove、Find in Projects、ファイルを開く操作を実装。読み込み失敗時の空上書きを拒否、非同期追加の revision 検証、ディレクトリ追加の隠しファイル/シンボリックリンク除外、ツリーのスクロールに対応。`npp-core::config` の `project_panel_workspaces` と `fif_project_panels` を追加し、`config.xml` の `<ProjectPanels>` と `<FindHistory fifProjectPanel1..3>` を相互変換。
- Find in Files に Project 1/2/3 トグルを追加。`find_in_files_list` / `replace_in_files_list` を追加し、選択パネルのファイルに対してワークスペース基準の相対パスでフィルタ（`!\dir` / `!+\dir` 含む）・走査オプション・未保存バッファ方針・確認ダイアログ・置換の安全装置をディレクトリ検索と共通で適用。
- Project Panel の編集操作と終了時 dirty 確認を追加（上流 ProjectPanel.cpp / TreeView.cpp 照合）:
  - Project / Folder / File の rename（TextInput ダイアログ、ファイルは名前のみ変更）、兄弟要素の Move Up / Move Down（Project / Folder / File、選択・展開キー追従）、右クリックコンテキストメニュー（Workspace / Project / Folder / File）とショートカット（F2 / Ctrl+Up / Ctrl+Down / Delete）。
  - ツリーのドラッグ&ドロップ（上流 TreeView の可否判定に従い Folder/File を Project/Folder へ移動、別 Project 間も可、File へのドロップ不可・循環防止）。ドロップは `move_entry_between` で実施し、移動先の Project と全祖先 Folder を展開して移動先を選択。
  - Modify File Path（上流 FileRelocalizerDlg 相当。相対パスはワークスペース基準で解決、同じ解決結果なら変更なしとして dirty にしない、存在しないファイルは `⚠` とエラー色・ツールチップで表示）、Save a Copy As（現在の状態を変えずコピー先基準の相対パスで保存）。
  - 終了時は未保存の Project Panel ごとに Save / Don't Save / Cancel を確認し、Save As キャンセル・保存失敗時は終了を中止。回答後に他の dirty パネル・タブの確認へ継続する。
  - 上部ツールバーを上流同様の Workspace / Edit ドロップダウンボタンにし（Edit は選択ノード種別に応じたメニューを開き、未選択時は開かない）、New / Open 時の未保存確認を Yes（保存）/ No（破棄）/ Cancel（中止）モーダルに変更。保存失敗・キャンセル時は遷移を中止し、Open のキャンセル・読み込み失敗時は現在のワークスペースと dirty 状態を維持する。メニュー構成と dirty 分岐の単体テストを追加。
  - 未知の XML 要素・属性を `<NotepadPlus>` / `<Project>` / `<Folder>` / `<File>` で保持（`ProjectFile` を追加し、未知属性は順序保持、未知子要素は生 XML のまま往復。未知子要素が既知要素（Project/Folder/File）と混在する場合も `child_order` で読み込み時の相対順序を保持し、追加・削除・移動・Project 削除の編集操作後も未知要素の位置を維持する）。`npp-core::project` に rename/move/modify/save_copy/未知 XML 保持（混在順序・ネスト・round-trip・編集後）の単体テスト、`npp-ui` に欠落表示・ドロップ対象・名前検証・展開キー追従・ツリー行収集のテストを追加。ローカライズキーを英語・日本語の両方へ追加。

### M28: Replace in Files
- `replace_in_files_filtered_with_options` を追加（確認済みのパターン・置換語・フィルタ・走査オプションでディスクファイルを原子置換。検出文字コード/EOL を保持し、開いているタブは `skip_paths` で除外可能、失敗ファイルと打ち切りフラグを返す。コードページで表現不能な置換・ロスありデコードは書き込みを拒否）。
- Find in Files パネルに Replace with 欄と Replace in Files ボタンを追加。実行前に上流同様の確認ダイアログを表示し、`fif_prefer_disk=false` では開いているタブをメモリ上で置換・保存して残りをバックグラウンドで置換、`fif_prefer_disk=true` ではディスク置換後にクリーンなタブを再読込。ディレクトリ検証・実行中ガード・未更新件数・上限打ち切りをステータスへ表示。テストは regex キャプチャ・UTF-16・混在改行・除外/スキップ・不正 regex・上限打ち切り・文字コード拒否を検証。

### M27: Find in Files 走査オプション
- `WalkOptions`（サブフォルダ検索・隠しフォルダ検索）を追加し、`find_in_files_filtered_with_options` で走査。Find in Files パネルにトグルを追加し、未保存バッファの検索にも適用。`config.xml` の `<FindHistory fifRecuisive fifInHiddenFolder>` と相互変換。

### M26: 言語メニューのコンパクト表示
- Language メニューのコンパクト表示を上流同様、言語の先頭文字ごとのサブメニュー（A〜Z）にグループ化。グループ内は表示名のアルファベット順（大小文字無視）で、除外言語リストを反映して空になったグループは表示しない。非コンパクト時は従来のフラット一覧。長いメニューはスクロール可能。

### M25: 2GB 警告
- **2GB 警告**: `Config::needs_huge_file_warning` と `open_path` の確認ダイアログを追加（`Buffer.cpp:2143` のバッファ要求量と同じ閾値、`suppress2GBWarning` で抑制）。

### 持ち越し（構造的制約）
- **常に手前（always on top）**: GPUI 0.3.0 に API が無い。
- **Windows 統合（ファイル関連付け・シェル統合）**: Windows 実機での検証が必要。
- **Windows コード署名**: EXE / インストーラは未署名（証明書と Secrets の準備待ち）。
- **上流プラグインの DLL 互換**: Win32/C++ ABI のため非現実的。Rust/C ABI のみ対応。
- **クラウド連携（Cloud Link）**: 設定の Cloud settings path は実装済みだが、上流の Cloud Link 相当のクラウド同期は未実装（FTP/SFTP ブラウザは実装済み。SFTP はパスワード認証・鍵ファイル認証（OpenSSH/PEM/PKCS#8 とパスフレーズ付き暗号化鍵の復号を含む）・ssh-agent 認証と known_hosts 検証・未知鍵の確認付き TOFU に対応済みで、SSH 証明書認証・FTPS/TLS は未対応だが、暗号化鍵は RC2/単 DES/PBES1（MD2/MD5/SHA-1）/PKCS#12 PBE（3DES/2DES/RC2/RC4）にも対応済み）。
- **自動アップデート（WinGUp 相当）**: 不要と判断し未実装（`--version` と About のみ）。
- **Lexilla の完全移植**: 汎用 6 トークナイザで 85/97 言語をカバー（CSS と HTML/XML の基本色分けは拡充済みだが、言語固有の精度は上流に劣る）。
- **印刷の本文折り返し**: TrueType 実埋め込み（使用グリフのみのサブセット・`/FontFile2`・`/CIDToGIDMap /Identity`・`/W`・`/ToUnicode`）とフォールバックは実装済み。埋め込み本文フォントがある場合は折り返し幅をグリフ実測幅（hmtx / `/W`）、行送り・背景矩形高さを ascent/descent から算出し、行番号ガター幅・構文背景矩形の x/幅も同じ実測送り幅で揃える。本文は hhea の lineGap（OS/2 v4+ で USE_TYPO_METRICS 指定時は sTypoLineGap、負値 0・1em 上限）を行送りへ反映し、折り返しは空白境界優先（語が 1 行幅を超える場合は文字単位で強制分割）とする。残る制約は未収録グリフの幅計測と CJK Type0 等のフォールバック本文が近似幅（ASCII 0.6em・非 ASCII 1em）のまま（フォールバック本文は既定行送り 1.2 倍も維持）であること。
- **Boost.Regex 固有構文の完全互換**: `fancy-regex` が未対応の構文は不正な正規表現として扱う。
- **パラメータヒントの API XML**: 同梱せず、ユーザー配置の `<config_dir>/autoCompletion/` または文書内定義抽出を利用。
