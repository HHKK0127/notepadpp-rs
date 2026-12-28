# 上流 Notepad++ との差分台帳

正典は `~/src/notepad-plus-plus-upstream`（GPL-3.0）。
挙動を変えるときは上流の該当ファイル:行を確認し、ここに差分を記録する。

## タブバー（照合済み: 2026-12-27）

```text
一致させた項目
- 中クリックはマウスアップで閉じる（TabBar.cpp:1218-1232）
- ピン留めタブも個別に閉じられる（×・中クリック・Ctrl+W）
- Close All BUT Pinned のみピン留めを除外
- ピン切替時はピングループ内の先頭/末尾へ移動、領域越えの移動を拒否
- 右クリックでフォーカス中のペインを維持（NppNotification.cpp:1050）
- 未保存タブ名の重複・予約文字・長さ検証
- TabBar の閉じる/ピン/非アクティブ表示/ピン留めのみ/ダブルクリック/ドラッグ設定
- ダブルクリック閉じる（既定 OFF）、タブ余白ダブルクリックで新規タブ
- ピン/色のセッション保存、タブ色5色
- Ctrl+PageUp/Down で前後タブ
- 1行目をタブ名に使う設定（useContentAsTabName、既定 OFF）
- タブバーホイール（Ctrl=前後切替、Ctrl+Shift=先頭/末尾、Shift=移動/前後）
- 一括クローズの Yes to All / No to All 相当（Save All / Don't Save All、
  NppIO.cpp:1443-1473 の IDRETRY / IDIGNORE と同じ処理）
- タブバー上級設定（vertical / hide / multiLine / quitOnEmpty /
  drawTopBar / reduce / tabCompactLabelLen）
```

## 設定 / Preferences

### 一致させた項目・既定値

```text
- backspace_unindent=false, scroll_beyond_last_line=true,
  auto_close_brackets=false, show_wrap_marker=false, auto-save=7秒
- config.xml: <GUIConfigs> ルート、RememberLastSession、ScintillaPrimaryView の
  whiteSpaceShow/eolShow/wrapSymbolShow/scrollBeyondLastLine/edgeMultiColumnPos/
  folderMarkStyle、TabBar GUIConfig（drawTopBar/reduce 含む）、DarkMode enableWindowsMode
- detect_encoding=false で default_encoding を使用
- max_recent_files 0..30
- Tab Bar 設定 UI、1行目タブ名 UI、multi_instance UI
- 先頭行タブ名（useContentAsTabName）
- auto_indent 3値（None/Basic/Advanced、MaintainIndent 0/1/2）
- highlight_active_line 3値（None/Highlight/Frame、currentLineIndicator）と枠線幅
- Default Directory 3モード（現在文書追従/最後に使用/ユーザー指定、openSaveDir）
- Recent Files 履歴設定（最大件数・存在確認・表示長）、History のサブメニュー表示
  （inSubMenu、File メニュー内の Recent Files ▸ サブメニュー）
- 印刷設定の永続化（用紙・フォントサイズ・余白・行番号・フォームフィード改ページ・
  印刷オプション・ヘッダー/フッター文字列とフォント設定。未指定時は上流既定の
  lineNumber=yes / printOption=3）と config.xml の Print 要素
  相互変換（lineNumber / formFeedPageBreak / printOption / header* / footer* /
  headerFont* / footerFont* / marge*）。PDF にヘッダー/フッター（左右中央・
  $(FULL_CURRENT_PATH) / $(FILE_NAME) / $(NAME_PART) / $(EXT_PART) /
  $(CURRENT_DIRECTORY) / $(CURRENT_PRINTING_PAGE) / $(SHORT_DATE) /
  $(LONG_DATE) / $(TIME) 展開）、行番号、フォームフィード改ページ、ページ範囲指定
  （上流 Printer.cpp の PD_PAGENUMS 相当、ヘッダー/フッターのページ番号は元のページ番号）を反映。
  ヘッダー/フッターのフォント名・スタイルは標準 PDF Type1 フォント
  （Helvetica/Times/Courier 系 + Bold/Italic、ASCII/Latin-1 は WinAnsiEncoding、
  非 Latin-1 は CJK Type0 フォールバック）へ代替。printOption 0..3 は
  Scintilla EditView.cxx と同じ意味（画面色 / InvertLight / 黒白 / 前景色白背景）で
  PDF のページ背景・本文・行番号色へ反映し、ヘッダー/フッターは常に黒
- config.xml の Backup / auto-completion / openSaveDir / History /
  CheckHistoryFiles / langsExcluded（gr0..gr12 ビットマスク）の読み書き
- Margins/Border/Edge: エッジ線表示・ブックマーク/変更履歴余白・行番号幅設定、
  動的行番号幅の実描画、ブックマーク余白 OFF 時の幅詰め、フォルダマーカー種別
  （box/simple/arrow/circle/none、既定 box）
- Highlighting: MarkAll / SmartHighLight の大文字小文字・単語単位・検索設定連動、
  TagsMatchHighLight（タグ一致・属性ハイライト・HighLightNonHtmlZone、既定 ON）
- Searching: 選択/カーソル語の検索欄自動入力、閾値、等幅フォント、常時表示、
  1行1件、ディスク優先、現在文書ディレクトリ補完の設定
- Language: コンパクト表示（上流同様、表示名の先頭文字ごとのアルファベット順
  サブメニューにグループ化。除外言語はグループから除外）・SQL バックスラッシュ・
  除外言語リスト設定
- Editing 1/2: 右クリック選択維持・未選択行コピー/カット・選択ドラッグ無効・
  マルチ編集/矩形選択。スムーズフォント（GPUI のサブピクセル描画、適用は
  アプリ全体・プラットフォーム依存）と仮想空白（行末を越えるキャレット・
  選択・矩形選択の仮想列、入力時の空白実体化）も実描画へ対応
- Indentation: 言語別のタブ幅/スペース設定、言語変更・再読込時の適用。
  上流は `langs.xml`（初期値は `langs.model.xml`）の
  `<Language name="..." tabSettings="0x80|size">` に保持する
  （`Parameters.h` の `Lang::setTabInfo` / `NppParameters::insertTabInfo`）。
  本ポートは `config.json` の `language_indents` と `langs.xml` を相互変換する:
  起動時は `config.json` の上書きを優先し、未設定の言語だけユーザー
  `langs.xml` の差分を取り込む（`Config::merge_langs_xml`）。設定の Apply 時に
  既存の `langs.xml`（無ければ同梱 `langs.model.xml`）の tabSettings だけを
  更新して書き出す（他の要素・属性・キーワードは保持。XML が壊れている場合は
  途中出力せず失敗を返し、既存ファイルを破壊しない）。ユーザー設定の優先順位は
  `config.json` の上書き → 同梱 `langs.model.xml` の `tabSettings`
  （例: python/yaml は 4 スペース）→ グローバル設定。
  `langs.xml` の明示的な `tabSettings="0"`/負値や属性欠落は
  `inherit_global` として保持し、モデル既定を持つ言語でもグローバル継承を
  ラウンドトリップできる（UI の Reset はこの状態を設定する）。モデル既定と同一の
  値は上書きとして保持しない。書き出し時は上書きの無い言語にモデル既定
  （無ければ従来の属性有無に応じて 0）を書く。非 UTF-8 の `langs.xml` は
  検出・デコードして読み、書き出しは UTF-8 に統一する。`langs.model.xml` の
  `tabSettings` / `backspaceUnindent` は `LanguageDef` に取り込む。
  `langs.xml` 保存失敗は設定ダイアログのステータスにも表示する
- Multi-Instance & Date: 日時フォーマット・順序反転の設定
- Delimiter: 単語文字デフォルト/追加、区切り文字ペア、文書全体指定の設定
- Performance: Large File Restriction のサイズ・許可項目・警告抑制設定と実適用
  （閾値超過時: 構文着色/折り返し/自動補完/括弧一致/スマートハイライト/リンクを
  Buffer.cpp:803-821,998-1006 と同じ条件で制限）。2GB 警告も Buffer.cpp:2143 と
  同じバッファ要求量（size + min(1MiB, size/6) > INT_MAX）で確認ダイアログを表示し、
  suppress2GBWarning で抑制
- Cloud & Link: クリック可能リンク・下線・フルボックス・URI スキーム設定
- Search Engine: DuckDuckGo/Google/Yahoo!/Stack Overflow/カスタム設定
- 上記ページの config.xml 相互変換
- EOL 記号（¶）・空白記号（·/→）の表示
```

### 残差（未実装）

```text
- 仮想空白のマルチキャレット（各副キャレットの独立した仮想列）は未対応。
  仮想位置での Delete キーは何もしない（上流は仮想空白を実体化して後続文字を
  削除する）。横スクロールの最大量は平均文字幅ベースの近似で、非等幅フォント
  やタブでは描画の実測幅と差が出る
- スムーズフォントは GPUI のアプリ全体 `TextRenderingMode` で実現しており、
  Linux では Wayland/X11 とも GPU の dual-source blending 非対応時や非 Opaque
  ウィンドウでグレースケール描画のまま（上流の編集ビュー限定
  `SCI_SETFONTQUALITY` とは適用範囲が異なる）
- 印刷のフォントファイル実埋め込み・サブセットは未対応。ヘッダー/フッターは
  設定されたフォント名を標準 PDF Type1 フォント（Helvetica / Times / Courier 系 +
  Bold/Italic）へ代替し、ASCII/Latin-1 は WinAnsiEncoding、非 Latin-1 は既存の
  CJK Type0 フォールバック（本文と同じ）で描画する。printOption 0..3 は
  Scintilla と同じ意味（0=画面色、1=InvertLight、2=黒/白、3=前景色/白背景）で
  PDF のページ背景・本文色・行番号色へ反映し、ヘッダー/フッターは常に黒で描画する。
  用紙・フォントサイズは config.xml の Print 要素に存在しないため JSON のみ。
  printOption 0/3 の本文色はテーマの単一前景色で、構文トークン単位の前景色は
  未反映（Scintilla の構文色付き印刷とはここが異なる）
```

## 検索 / Find in Files

```text
一致させた項目
- 正規表現検索・置換: `fancy-regex` により先読み/後読み（可変長を含む）、
  後方参照（番号・名前）、`\K`、`$1` / `${name}` の置換展開に対応。
  通常パターンは `fancy-regex` 内部の `regex-automata` / `regex-syntax`
  高速経路を使う。範囲検索は `haystack[..hi]` に `RegexInput::range(lo..hi)`
  を適用し、後読みは範囲開始前を参照でき、先読みは Scintilla/Boost と
  同じく範囲終端までに制限（optimizer の有無に依存しない）
- Find in Files のフィルタ（Common.cpp:1085-1123 の matchInList /
  matchInExcludeDirList 相当）: 空白区切りのファイル名ワイルドカード、
  ! で除外、!\dir で第1階層ディレクトリ除外、!+\dir で全階層の
  ディレクトリ除外、除外のみ指定時は *.* を補完
- Find in Files の走査オプション: サブフォルダ検索（fifRecuisive、既定 ON）と
  隠しフォルダ検索（fifInHiddenFolder、既定 OFF、未保存バッファにも適用）を
  パネルのトグルと config.xml の <FindHistory> へ対応
- Replace in Files の実行時エラー（バックトラック上限超過）は全候補を
  事前検証してから書き込むためディスクを部分更新せず、開きタブの変更件数を
  エラー表示に併記する
- Find in Files の置換（Replace in Files）: 上流 FindReplaceDlg の
  IDD_FINDINFILES_REPLACEINFILES / Notepad_plus::replaceInFilelist 相当。
  確認ダイアログ（対象ディレクトリ・フィルタ表示）後に置換を実行し、
  フィルタ・走査オプションを検索と同じ規則で適用する。
  fif_prefer_disk=false（既定）では対象範囲の開いているタブをメモリ上で置換して保存し、
  それ以外のディスクファイルをバックグラウンドで原子置換する。
  fif_prefer_disk=true ではディスクファイルを置換し、変更されたクリーンな開きタブを再読込する。
  開きタブも検索と同じ 5MB・バイナリ・VCS ディレクトリ除外に従う。
  検出した文字コード・改行コード（行数が変わらない場合は混在改行も含む）を保持し、
  コードページで表現不能な置換・ロスありデコードのファイル・読み取り専用タブ・
  保存失敗は書き込まず未更新として件数報告する。2000 ファイル上限での打ち切りも表示する。
  `npp-core::find::replace_in_files_filtered_with_options` とテストを追加。
```

### 残差（未実装）

```text
- 検索 / Find in Files のマーカー系オプション（Bookmark line・Purge for each search 相当）
- Boost.Regex 固有構文の完全互換（`fancy-regex` が未対応の構文は不正な正規表現、
  バックトラック上限超過は Find/Replace in Files を含む全経路でエラー表示する）
```

## Project Panel / プロジェクト検索（照合済み: 2026-12-28）

```text
一致させた項目
- Project Panel 1/2/3（View メニュー）と 3 スロットのワークスペース状態。
  config.xml の <ProjectPanels><ProjectPanel id="0..2" workSpaceFile="..." /> を
  読み書きし、読み込み失敗時はパネルにエラーを表示
- プロジェクトワークスペース XML（ProjectPanel.cpp の writeWorkSpace /
  buildProjectXml / openWorkSpace / buildTreeFrom 相当）:
  <NotepadPlus><Project name=""><Folder name=""><File name=""/></Folder></Project>
  の読み書き。相対ファイルパスはワークスペースファイル基準で解決し、保存時は
  ワークスペース配下を相対パス、それ以外を絶対パスで保存。ネスト Folder 対応
- パネル操作: New / Open / Save / Save As / Reload、Add Project、Add Folder、
  Add Files（複数選択）、Add Files from Directory（隠しファイル/フォルダと
  シンボリックリンクを除外して再帰追加）、Remove、Find in Projects。
  ファイルクリックで開く。未保存変更がある状態での New / Open は上書きを拒否し、
  Reload で保存済みファイルの再読込または破棄が可能。読み込み失敗時は
  load_failed を保持して Save による既存ファイルの空上書きを拒否する。
  非同期追加はパネル revision を確認し、追加中のツリー変更を検出したら中止する。
  ツリーはスクロール可能
- プロジェクト横断検索/置換: Find in Files の Project 1/2/3 トグル
  （config.xml <FindHistory fifProjectPanel1..3> と相互変換）で選択した
  パネルのファイルを列挙し、ワークスペースファイル基準の相対パスへ
  フィルタ（ファイル名・!\dir・!+\dir）と走査オプション（サブフォルダ・
  隠しフォルダ・VCS 除外）をディレクトリ検索と同様に適用して検索・置換。
  置換は確認ダイアログ（対象パネル・フィルタ表示）・開きタブ処理・
  文字コード/EOL 保持・未更新/打ち切り報告をディレクトリ検索と共通化
```

### 残差（未実装）

```text
- Project Panel の編集操作の一部（rename、move up/down、ドラッグ&ドロップ、
  Modify File Path、Save a Copy As、終了時の dirty 確認、存在しないファイルの
  アイコン表示、未知の XML 要素・属性の保持）
```

## 意図的な独自差分

```text
- ツールバーは設けない（上流のアイコンツールバーと Show Toolbar / ボタン表示設定は削除）
- GPUI モーダル + ドラフト + Apply/Cancel/Reset 方式（上流は即時反映）
- エディタフォントを config.json で保持（上流は stylers.xml）
- spell_check / log_level / Markdown プレビューは上流に対応なし
- 文書 ID はステータスバーに表示する。既定のタブ右クリックメニューは上流と同じく
  Doc ID 項目を含めないが、カスタム `tabContextMenu.xml` で
  `MenuItemName="Copy Document ID"` を指定した場合のみ移植版拡張として
  Copy Document ID を追加できる
- Markdown プレビューは独自機能で、画像は文書ディレクトリ配下のローカル
  ファイルのみ（`../`・絶対パスでの外参照と http/https 等のリモートは
  安全・プライバシー上表示しない）、数式は `latex-rust` の SVG（未対応構文は
  コード表示）、コードフェンスは `npp-core` レクサーとスタイル上書きで
  ハイライトする（`stylers.model.xml` に定義の無い言語は内蔵フォールバック色）。
  `data:` URI 画像と完全な TeX/KaTeX 互換は残差
- Backup on save (.bak) / Auto-Completion 詳細（候補ソース、最小文字数、
  Enter 確定、ペア別自動挿入）を実装済み。パラメータヒントは上流の
  プラグイン由来シグネチャ情報が本ポートに無いため未対応
- タブバーのアクティブ上部バー色はテーマのアクセント色を使用（上流は固定色）
```
