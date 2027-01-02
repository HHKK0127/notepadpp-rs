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
  auto_close_brackets=false, show_wrap_marker=false,
  auto-save=7秒（上流 Parameters.h の _isSnapshotMode=true / _snapshotBackupTiming=7000 相当）、
  hot_exit=true（上流の _isSnapshotMode=true・_rememberLastSession=true 既定に相当。
  終了時に未保存タブをバックアップして次回起動時に復元）、remember_last_session=true、
  backup_on_save=false（上流 _backup=bak_none 相当）
- config.json の schema_version は 6。v5 以前の設定は移行時に hot_exit を true へ
  リセットして上流既定 ON へ合わせる（v5 以前に保存された明示 false も旧既定値として
  上書きし、v6 で保存した明示 false は保持する）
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
  本文はエディタフォント（`PrintContext::font_family`）、ヘッダー/フッターは
  設定フォント名・スタイルをシステムの TrueType/CFF フォント（`fontdb` で探索、
  内蔵 SFNT パーサーで解析）として埋め込む。TrueType は `/Type0` + `/CIDFontType2`
  + `/FontFile2` + `/CIDToGIDMap /Identity` + `/W` + `/ToUnicode`（テキストは
  グリフ ID）。CFF1 は `/Type0` + `/CIDFontType0` + `/FontFile3` で埋め込み、
  CID-keyed CFF は `/Subtype /CIDFontType0C` と CFF charset の CID
  （テキストコード・`/W`・`/ToUnicode` も CID）および一致する `/CIDSystemInfo`、
  name-keyed CFF は OTTO へ正規化した `/Subtype /OpenType`（CID = グリフ ID、
  PDF 1.6。必要な場合だけヘッダーを 1.6 に上げる）を使う。CFF1 は限定サブセット
  （全グリフ ID/CID スロットを維持し、未使用グリフの Type 2 charstring だけを
  `endchar` に置換し、Top DICT の Encoding（op 16）は除去。charset・FDSelect・
  Strings・Private/Subrs は保持）を試み、
  name-keyed は使用 charstring と到達する subr を静的検証し、`seac` や未解決の
  subr 呼び出し・再帰・未知の命令・flex 系のオペランド数不一致を含む場合や非縮小時は
  全体を埋め込む（subr 呼び出し・hintmask・escaped operator と flex 系
  （hflex=7 / flex=13 / hflex1=9 / flex1=11 のオペランド数一致）は検証できれば保持。
  サブセット時は 6 文字タグ+`+`）。
  OS/2 `fsType` の No subsetting（bit 8 / `0x0100`）が立つフォントは
  TrueType のサブセット処理と可変フォントの変動テーブル除去をスキップし、元フォント
  全体（可変テーブル含む）をサブセットタグなしで埋め込む。TTC（`ttcf`）は選択フェイス
  （`fontdb` のフェイス番号、PostScript 名一致、先頭の埋め込み可能フェイス）のテーブル
  を絶対オフセットから standalone SFNT へ抽出して同じ方式で埋め込む（TTC コンテナ自体は
  埋め込まず、No subsetting 時は抽出フェイスの全テーブルを保持）。TrueType 可変フォントは
  `fvar`/`gvar` 等の変動テーブルを除いた既定インスタンスとして埋め込み、No subsetting 時は
  変動テーブルを保持する。CFF2・可変 CFF・壊れた CFF、
  埋め込み制限（OS/2 `fsType` の Restricted / bitmap-only）・解析不能な OS/2
  （fail-closed）・壊れた TTC・未検出や
  未収録グリフは安全にフォールバックし、本文は標準 CJK
  Type0（`/HeiseiMin-W3`、`/Encoding /UniJIS-UTF16-H`、`/CIDFontType0`）、
  ヘッダー/フッターは埋め込みフォントに無い Latin-1 を標準 PDF Type1 フォント
  （Helvetica/Times/Courier 系 + Bold/Italic、ASCII/Latin-1 は WinAnsiEncoding）、
  その他を CJK Type0 で描画する。埋め込みフォントに無いグリフとフォールバック
  本文の幅は、埋め込み実測幅 → 標準 Type1（Latin-1）の AFM 幅 → CJK Type0 の
  決定的な幅クラス（ASCII/Latin-1 は Times-Roman AFM の比例幅でアクセント付き
  ラテン文字は基底文字の幅、その他の Latin-1 記号は 0.5em、Latin Extended-A/B は
  0.6em、CJK/Hangul/かな全角は 1em、半角カナは 0.5em、結合文字・書式制御・
  異体字セレクタは 0、その他非 ASCII は 1em、0..=1000 にクランプ）の順で測る。
  フォールバック本文の行送りは Type0 標準メトリクス（ascent 0.88em / descent 0.12em /
  line gap 0.2em）を使い、埋め込めない設定フォントから SFNT の垂直メトリクスを
  読める場合はその ascent/descent/lineGap（負値は 0・lineGap は 1em 上限、
  ascent/descent が両方 0 以下なら採用しない）を優先する。`/FontFile2` は使用グリフ
  （`.notdef`・複合グリフの構成要素を含む）だけを残した TrueType サブセット（グリフ
  ID 維持、`post` 形式3、可能なら短縮 `loca`、6 文字サブセットタグ+`+`）を
  埋め込み、失敗時・非縮小時はフォント全体へフォールバックする。printOption 0..3 は
  Scintilla EditView.cxx と同じ意味（画面色 / InvertLight / 黒白 / 前景色白背景）で
  PDF のページ背景・本文・行番号色へ反映し、ヘッダー/フッターは常に黒
- config.xml の Backup / auto-completion / openSaveDir / History /
  CheckHistoryFiles / langsExcluded（gr0..gr12 ビットマスク）の読み書き
- Margins/Border/Edge: エッジ線表示・ブックマーク/変更履歴余白・行番号幅設定、
  動的行番号幅の実描画、ブックマーク余白 OFF 時の幅詰め、フォルダマーカー種別
  （box/simple/arrow/circle/none、既定 box）。行番号ガター幅は動的では
  1..=最大行番号の有効なラベル、固定では 5 桁または最大桁数の代表ラベル
  （最大幅ラベル・同桁反復・桁間カーニングを考慮した候補）を GPUI で
  ラベル全体 1 ランとして実測シェイピングした幅（桁間カーニング/リガチャを
  含む）の最大＋余白から算出し（フォント/ズーム/行数/桁数/動的固定設定ごとに
  キャッシュして更新、GPUI 未接続時は桁ごとの実測幅の桁 DP へフォールバック）、
  エッジ線は Scintilla の edge column と同じくカラム数 × 実測スペース幅で
  算出し、フォント/ズーム変更に追従する
- Highlighting: MarkAll / SmartHighLight の大文字小文字・単語単位・検索設定連動、
  TagsMatchHighLight（タグ一致・属性ハイライト・HighLightNonHtmlZone、既定 ON）
- Searching: 選択/カーソル語の検索欄自動入力、閾値、等幅フォント、常時表示、
  1行1件、ディスク優先、現在文書ディレクトリ補完の設定
- Language: コンパクト表示（上流同様、表示名の先頭文字ごとのアルファベット順
  サブメニューにグループ化。除外言語はグループから除外）・SQL バックスラッシュ・
  VB 複数行文字列（`lexer.vb.strings.multiline`、既定 OFF）・除外言語リスト設定
- Editing 1/2: 右クリック選択維持・未選択行コピー/カット・選択ドラッグ無効・
  マルチ編集/矩形選択。スムーズフォント（GPUI のサブピクセル描画、適用は
  アプリ全体・プラットフォーム依存）と仮想空白（行末を越えるキャレット・
  選択・矩形選択とマルチキャレット各副キャレットの独立した仮想列、入力時および
  Delete 時の空白実体化）も実描画へ対応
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
  `langs.xml` 保存失敗は設定ダイアログのステータスにも表示する。
  有効なタブ幅はエディタのタブ描画・折り返し・横スクロール・キャレット/クリック/
  選択/IME/補完の計測にも反映する（設定 Apply・言語変更・再読込・タブ切替で
  `EditorState::set_tab_width` を更新し、行幅キャッシュと折り返しキャッシュの
  キーにタブ幅を含めて変更時に無効化する。タブ幅は 1..=256 に正規化する）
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
- Preferences の画面構成: 左カテゴリ一覧 + 右ページ（選択中カテゴリのみを縦スクロール
  表示）で、上流 Preferences の左カテゴリ一覧 + 右ページに合わせる。カテゴリは上流の
  流れに近い 20 件の順序（General / Editing / Display / Indentation /
  Indentation per language / Tab Bar / Margins/Border/Edge / Highlighting /
  Searching / Language / New documents / Recent Files History /
  Multi-Instance & Date / Delimiter / Performance / Cloud & Link / Search Engine /
  Print / Misc / Logging）で、ラベルは既存の `section.*` ローカライズキーを使う。
  初期選択は General、サイドバーで選択中カテゴリをハイライトし、カテゴリ切替時は
  右ページのスクロール要素 ID をカテゴリ別にしてスクロール位置を引き継がない。
  ダイアログ幅はサイドバー込みで 860px
- EOL 記号（¶）・空白記号（·/→）の表示
```

### 残差（未実装）

```text
- 横スクロール最大量・横方向キャレット追従・クリック位置・選択・補完/IME の
  位置は、GPUI のシェーピングで計測した書記素クラスタごとの送り幅（非等幅
  フォント・CJK・絵文字・結合文字を含む）と現在の文書の有効なタブ幅（言語別
  インデント設定を優先し、なければグローバル `tab_width`）に従う次のタブストップ
  から算出する。タブ送りはタブ文字を含む描画ラン（タブ前後のスタイル境界は
  タブ文字自身のランで決まる。太字/斜体ならそのスタイルの実測スペース幅）と
  有効タブ幅から共有の `styled_tab_advance_px` で次のタブストップを計算し、
  描画と計測で一致させる。タブストップは f64 と整数近傍の許容誤差（1e-4）で
  計算し、f32 累積誤差で停止直前に見える場合も停止位置として扱う。f64 から f32 への
  変換結果が非有限になる極端な入力では 0 を返し、inf を返さない。タブ幅
  0/極端値は 1..=256 に正規化し、可視カラム基準で次のタブストップまで進む。
  計測は描画と共有する `resolve_run_segments` が作る描画ラン（前景色・背景色・
  下線・太字/斜体の変化で分割）ごとに、描画の `TextRun` と同じフォント（太字・
  斜体を適用）で非タブ区間をまとめて整形し、
  `LineLayout::x_for_index` と幅から書記素の送り幅を得るため、ラン内のカーニングと
  リガチャも反映する。GPUI は `background_color` を無視して同一フォントランにまとめる
  ため、計測のシェーピング分割キー（`RunKey::same_shaping_run`）は前景色と下線のみを
  比較し、背景色は描画属性としてのみ保持する。クリック位置も描画と同じ描画ラン・
  タブ境界分割でシェーピングして一致させる。タブ描画は GPUI の固定 4
  スペース整形を使わず、行をタブ境界で分割して非タブ区間を実シェーピング、
  タブ区間を同じスタイル別実測送り幅で描画し、計測と一致させる。書記素幅・
  スタイル別スペース幅キャッシュは通常/太字/斜体/太字斜体の 4 種別、整形済みランは
  4096 件上限のキャッシュを持ち、フォント設定変更で破棄してスペース幅を再測する
  （描画は計測済みのスタイル別スペース幅を読む）。行幅は文書版・フォント・サイズ・
  タブ幅・構文スタイル改版でキャッシュし、行数が同じ単一編集（キャッシュが
  直前版）かつスタイル改版が同じ場合は編集行（`change_line`..`change_end_line`）に
  加え、LaTeX 任意引数・YAML フローキー判定の lookahead 依存行
  （`latex_lookahead_span` と `yaml_lookahead_span` の最大値）と、字句終端状態の
  変化が後続行へ伝わる範囲を再計測する。変更行以降は `LexCache` の再トークン化で
  新しい行頭状態を旧状態と照合し、一致した行から先を再利用する。ただし行数が変わる
  編集では前回文書の行数を保存して照合し、行番号がずれた旧状態を再利用せず残り全行を
  再トークン化する。行数変化・
  複数編集の版飛び（マクロ再生等）・タブ幅変更・フォント/ズーム変更・構文
  スタイル変更・折り返し切替後は全行再計測する。構文スタイル改版は言語/UDL/
  ユーザースタイル上書き/大規模ファイルの構文可否変更/レクサキャッシュ無効化に
  加え、テーマ（明暗パレット）切替と IME マーク下線範囲の変更でも進む。
  行番号ガター幅は描画と同じフォント/サイズ/スタイルでラベル全体を 1 ランとして
  GPUI で実測シェイピングし（桁間カーニング/リガチャを反映）、動的幅では
  1..=最大行番号の有効なラベル、固定幅では 5 桁または最大桁数の代表ラベルを
  桁ごとの実測送り幅・二桁ラベルから推定した桁間カーニング付き桁 DP と
  代表候補（最大幅ラベル・同桁反復・最大桁数内の分岐候補）で選んだ候補の
  最大幅＋余白とする（111 行では "99" や "109" も "111" と比較し、桁間
  カーニングで狭くなるラベルだけを基準にしない）。ラベル幅はフォント/ズーム/
  行数/桁数/動的固定設定ごとにキャッシュし、`TextMetrics::configure` で破棄して
  再計測する。GPUI テキストシステム未接続時は桁ごとの実測送り幅による従来の
  桁 DP にフォールバックし過小評価しない。エッジ線はカラム数 × 実測スペース幅
  （Scintilla の edge column 慣習）のままフォント/ズーム変更に追従し、タブ幅は
  タブ送りにのみ作用する。
  折り返しの行分割も同じスタイル別実測送り幅・有効タブ幅のタブストップ・利用可能な
  エディタ幅（ビューポート幅 - ガター - 縦スクロールバー）で行い、折り返し候補の
  各可視行範囲は描画と同じ範囲ごとに `StyleSpan` をスライスして個別シェーピングし、
  行全体の送り幅から得た候補境界を指数探索と二分探索で確認・補正する（候補が外れても
  行範囲シェーピングは O(log(行長)) 回。境界で分断されたリガチャ/カーニングも次行先頭で
  単独シェーピング時の幅になる）。空白
  （スペース/タブ/Unicode 空白）の直後を優先して語を次行へ送る（Scintilla の
  word wrap 相当）。行頭空白は語と一緒に残し、空白のみの行を作らない。
  語や書記素クラスタが 1 行幅を超える場合は書記素境界で強制分割し、結合文字や
  ZWJ 絵文字を途中で割らない。折り返し行キャッシュのキーは文書版・利用可能幅・
  フォントファミリ/実効サイズ（ズーム込み）・タブ幅・折り返し ON/OFF・
  折りたたみ改版・構文スタイル改版。行数が同じ単一編集（文書版がキャッシュの
  直前版 +1）で、幅・フォント・ズーム・タブ幅・折り返し・折りたたみ・構文
  スタイルのキーが一致する場合は、編集行・lookahead 依存行・字句終端状態が
  変化した後続行だけを再分割し、前後の行の折り返し結果を再利用して後続行の
  `line_start` マッピングだけを行数差でずらす。幅・フォント・タブ幅・構文スタイル等のキー
  変更、行数の増減、複数編集の版飛び（マクロ再生・バッチ Undo/Redo 等）、
  変更範囲が文書外の場合は全可視行を再分割する（書記素幅/整形ランキャッシュは
  再利用し、キーが一致するフレームは再計算しない）。上下移動は折り返し ON のとき
  可視行単位で跨ぎ、行内の相対 x を保持する。残る制約: GPUI
  テキストシステム未接続のフォールバック計測は Unicode 桁幅で、太字/斜体の幅差や
  カーニング、スタイル別スペース幅を反映しない（全スタイルが通常書体のスペース幅に
  フォールバックし、行番号ラベルも同状態では桁ごとの実測送り幅による桁 DP へ
  フォールバックする）。描画ラン境界・スタイル別タブ送りと計測の一致は偽シェイパーと
  単体テストで検証しており、GPUI 実ウィジェットでの結合テストは未実施
- スムーズフォントは GPUI のアプリ全体 `TextRenderingMode` で実現しており、
  Linux では Wayland/X11 とも GPU の dual-source blending 非対応時や非 Opaque
  ウィンドウでグレースケール描画のまま（上流の編集ビュー限定
  `SCI_SETFONTQUALITY` とは適用範囲が異なる）
- 本文は `PrintContext::font_family` のエディタフォント、ヘッダー/フッターは
  設定フォント名・スタイルをシステムの TrueType/CFF フォント（`fontdb` 探索 +
  内蔵 SFNT パーサー解析）として埋め込む。TrueType は `/CIDFontType2` +
  `/FontFile2` + `/CIDToGIDMap /Identity` + `/W` + `/ToUnicode` でグリフ ID 描画し、
  `/FontFile2` は使用グリフ（`.notdef`・複合グリフの構成要素を再帰的に含む）だけを
  残した TrueType サブセット（グリフ ID 維持、`post` 形式3、可能なら短縮 `loca`、
  6 文字サブセットタグ+`+`）を生成し、失敗時はフォント全体へフォールバックする。
  CFF1 は `/CIDFontType0` + `/FontFile3` で埋め込み、CID-keyed CFF は
  `/Subtype /CIDFontType0C` と CFF charset の CID（テキストコード・`/W`・
  `/ToUnicode` も CID）および一致する `/CIDSystemInfo`、name-keyed CFF は OTTO へ
  正規化した `/Subtype /OpenType`（CID = グリフ ID、PDF 1.6。必要な場合だけヘッダー
  を 1.6 へ上げる）を使う。CFF パーサは charset format 0/1/2・FDSelect format 0/3・
  ROS の registry/ordering 文字列（標準 SID 0..=390 と custom strings）と supplement を
  検証し、supplement は非負整数（`u32`）のみ受理する。DICT は長さ 4 KiB・エントリ数
  1024 件を上限とし、Top DICT と FDArray 各 Font DICT の内容および Private
  (op 18) の size/offset が CFF 内に収まることを検証する。負値など範囲外や不正
  オフセットは CFF 埋め込みを拒否してフォールバックする。CFF1 サブセットはグリフ
  ID/CID スロットを維持したまま未使用 charstring を `endchar` に置換し、Top DICT の
  Encoding（op 16）を除去する。charset・FDSelect・Strings・Private DICT（参照される
  Local Subrs INDEX を含む）は元の内容を保持する。CID-keyed は構造を検証できて縮小する場合に適用し、name-keyed は
  使用 charstring とそこから到達する subr を静的検証し、`seac`（4/5 引数の
  `endchar`）を含まず、subr 呼び出しはリテラル解決可能・再帰なし、hintmask は
  ヒント数とマスク長が整合、escaped operator は既知の flex/演算のみで、flex 系
  （hflex=7 / flex=13 / hflex1=9 / flex1=11）はスタック長が要求オペランド数と
  完全一致する場合に限る（条件を満たさない場合や非縮小時は全体埋め込みへフォールバック）。サブルーチンは
  Local/Global Subrs INDEX を元のまま保持し、未使用 charstring だけから参照される
  subr も書き換えず残すため実行されず安全である。OS/2 テーブルが存在するのに未知バージョン・長さ不足などで解析
  できない場合は埋め込みを許可せず fail-closed とし（読み取れる fsType の
  No subsetting ビットは保持する）、埋め込み時は `fsType` の
  No subsetting（bit 8 / `0x0100`）が立つフォントは、TrueType のサブセット処理と
  可変フォントの変動テーブル除去をスキップし、元フォント全体（可変テーブル含む）を
  サブセットタグなしで埋め込む。TTC は選択フェイス（`fontdb` のフェイス番号、PostScript
  名一致、先頭の埋め込み可能フェイス）を絶対オフセットから standalone SFNT へ抽出して
  埋め込み（TTC コンテナ自体は埋め込まず、No subsetting 時は抽出フェイスの全テーブルを
  保持）、TrueType 可変フォントは通常は変動テーブルを除いた既定インスタンスとして
  埋め込み、No subsetting 時は変動テーブルを保持する。CFF2・可変 CFF・壊れた CFF・
  埋め込み制限（OS/2 `fsType` の Restricted / bitmap-only）・壊れた TTC・未検出や
  未収録グリフはフォールバックし、本文は標準 CJK Type0（`/HeiseiMin-W3`、
  `/Encoding /UniJIS-UTF16-H`、`/CIDFontType0`）、ヘッダー/フッターは埋め込み
  フォントに無い Latin-1 を標準 PDF Type1 フォント（Helvetica / Times / Courier 系
  + Bold/Italic、ASCII/Latin-1 は WinAnsiEncoding）、その他を CJK Type0 で描画する。
  printOption 0..3 は
  Scintilla と同じ意味（0=画面色、1=InvertLight、2=黒/白、3=前景色/白背景）で
  PDF のページ背景・本文色・行番号色へ反映し、ヘッダー/フッターは常に黒で描画する。
  用紙・フォントサイズは config.xml の Print 要素に存在しないため JSON のみ。
  printOption 0/3 では本文の構文トークンごとの前景色も反映する（`EditorView::
  print_syntax_lines` が画面と同じレクサー・スタイル・UDL・ユーザー上書きから
  色ランを生成し、タブ展開・折り返し・改ページをまたいでも色を保持。1/2 は
  単色）。本文の折り返し幅は埋め込みフォントのグリフ実測幅（hmtx の送り幅 =
  `/W` の値）、行送りは埋め込みフォントの ascent/descent に hhea の lineGap
  （OS/2 v4+ で USE_TYPO_METRICS 指定時は sTypoLineGap）を加え、負値は 0・
  1em 超は 1em に丸めて算出する。背景矩形の高さは ascent/descent から算出し、
  行番号ガター幅・構文背景矩形の x/幅も同じ実測送り幅で揃える。本文折り返しは
  空白境界を優先し（連続空白はまとめて語境界、Scintilla の word wrap と同じく
  空白の直後で改行）、語が 1 行幅を超える場合は文字単位で強制分割する。
  埋め込みフォントに未収録のグリフは、標準 Type1 フォント（Latin-1）または
  CJK Type0 の幅（ASCII/Latin-1 は Times-Roman AFM の比例幅でアクセント付き
  ラテン文字は基底文字の幅、その他の Latin-1 記号は 0.5em、Latin Extended-A/B は
  0.6em、CJK/Hangul/かな全角は 1em、半角カナは 0.5em、結合文字・書式制御・
  異体字セレクタは 0、その他非 ASCII は 1em、0..=1000 クランプ）で計測し、
  埋め込み本文フォント自体が
  使えない場合（CFF2/可変 CFF/壊れた CFF/埋め込み制限/壊れた TTC/未検出 → CJK Type0）
  も同じ幅モデルを使う。フォールバック本文の行送りは、読み取り可能な設定フォントの
  SFNT メトリクス（TTC フェイスや CFF の SFNT メトリクスを含む。ascent/descent/
  lineGap、負値は 0・lineGap は 1em 上限、ascent/descent が両方 0 以下なら採用しない）
  を優先し、読めない場合は Type0 標準メトリクス
  （ascent 0.88em / descent 0.12em / line gap 0.2em）を使う。残差は、実際の
  Type0 フォント（`/HeiseiMin-W3`）の個別グリフ幅ではなく決定的な近似幅である
  こと、メトリクスを読めないフォントでは行送りが Type0 標準メトリクスになること、
  CFF1 は限定サブセット（未使用 charstring の `endchar` 置換のみで、グリフスロット・
  charset・FDSelect・Strings・Private/Subrs は保持し、Top DICT の Encoding（op 16）は
  除去）のため CID-keyed でも未使用
  グリフ分以外の索引・サブルーチンは残ること、name-keyed で `seac` や未解決の subr
  呼び出し・再帰・未知の命令・flex のオペランド数不一致を含む場合や非縮小、`fsType` No subsetting の
  フォントはフォント全体を埋め込むためファイルが大きくなること、TTC は選択フェイスを
  抽出して埋め込み TTC コンテナ自体は埋め込まないこと、name-keyed CFF は OTTO へ
  正規化すること、CFF2・可変 CFF は No subsetting でも埋め込み不可でフォールバック
  すること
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
- Boost.Regex 構文の正規化（`npp-core::find::normalize_boost_regex`）:
  上流の ECMAScript モード（Boost.Regex の normal / Perl 構文）で使われる
  次の構文を、意味を保ったまま `fancy-regex` が解釈できる形へ変換する。
  - `\Q...\E` のリテラル引用（文字クラス外）。Boost 同様に未終端の `\Q` は
    パターン末尾まで引用し、`\Q\E` は空、`\Q` 内の `\E` 以外の `\` は
    リテラルとして扱う。`(?x)` の空白・`#` も引用内ではリテラル。
    文字クラス内の `\Q` / `\E` は Boost 同様にリテラル `Q` / `E`。
  - `\C`（`.` 相当）、`\h` / `\H`（水平空白 `[\x20\t]` とその否定）、
    `\v` / `\V`（垂直空白 `\n\x0B\f\r\x{85}\x{2028}\x{2029}` とその否定）。
    `fancy-regex` の `\h`（16進数字）・`\v`（VT リテラル）とは意味が異なる
    ため Boost 定義へ合わせる。
  - `\l` / `\L` / `\u` / `\U`（Boost の小文字/大文字クラスとその否定。
    `fancy-regex` の `\uXXXX` hex 解釈と衝突するため `\p{lower}` / `\P{lower}` /
    `\p{upper}` / `\P{upper}` へ変換）。
  - 単一英字の `\pX` / `\PX`（Boost の `d`/`h`/`l`/`s`/`u`/`v`/`w` クラス、
    大文字・小文字を同一視）と、Boost のクラス名 `\p{digit}` / `\p{space}` /
    `\p{lower}` / `\p{upper}` / `\p{punct}` / `\p{cntrl}` / `\p{word}` /
    `\p{alnum}` / `\p{graph}` / `\p{print}` / `\p{blank}` /
    `\p{xdigit}` / `\p{unicode}`（U+0100 以上、否定は大文字 `\P`）。
    `\p{word}` は `\w`/`\W`、`\p{alnum}` は `[\p{L}\p{N}]`、`\p{graph}` は
    `[^\p{Z}\p{C}]`、`\p{print}` は `[^\p{C}\p{Zl}\p{Zp}]`、`\p{blank}` は
    `[\p{Zs}\t]` へ展開する。ただし標準 Unicode 一般カテゴリ
    （`L`/`M`/`N`/`P`/`S`/`Z`/`C` の 1 文字と `Lu`/`Ll`/`Nd`/`Cn` 等の 2 文字、
    および `\pL`/`\pS` 等の短縮形）は Boost のクラス名と衝突する場合でも
    Unicode カテゴリを優先し、大文字小文字を変えずに `fancy-regex` へそのまま
    渡す（`\p{L}` は `\p{lower}` ではなく Letter、`\p{S}` は `\p{space}` ではなく
    Symbol として扱う。`\p{l}` / `\p{s}` のような小文字綴りは従来どおり
    Boost の `lower` / `space`。Boost の `lookup_classname` は非カテゴリ名を
    大文字小文字同一視するため、`\p{DIGIT}` 等の POSIX 名展開は維持する）。
    ブレース付きの一般的な Unicode プロパティ
    （`\p{Lu}` / `\p{Greek}` 等）は `fancy-regex` へそのまま渡す。
  - `\p{In...}` / `\P{In...}` のブロック名・スクリプト名を正規化する。
    文字クラス外・クラス内の両方に対応し、大文字小文字・空白・ハイフン・
    アンダースコアを無視する UAX #44 loose matching で照合する。
    Unicode 16.0 の `Blocks.txt` と `PropertyValueAliases.txt` の `blk` 別名
    （`InGreek` → `Greek and Coptic`、`InBasicLatin`、`InLatin-1 Supplement`、
    `InCJK` 等）をブロックとして扱い、`[\x{...}-\x{...}]` の範囲クラスへ展開する
    （文字クラス内では範囲のみ、`\P{...}` はスカラー値の補集合）。ブロック名に
    一致しない名前は `regex-syntax` がサポートするスクリプト名へ
    `\p{Script}` / `\P{Script}` として写す（例: `InHan` → `\p{Han}`、
    `InCanadianAboriginal` → `\p{Canadian_Aboriginal}`）。ブロックを優先するため
    `InGreek` は Greek スクリプトではなく Greek and Coptic ブロックになり、
    Greek Extended には一致しない。`\p{Inherited}` や
    `\p{Inscriptional_Pahlavi}` のような既存プロパティ名、`\Q...\E` 内、
    エスケープされた `\p` は変換しない。既知の別名に一致しない `In...` 名は
    そのまま `fancy-regex` へ渡し、従来どおり `FindError::InvalidRegex` にする。
    上流 Notepad++ が使う Boost.Regex 1.92 の既定 traits は ICU 無効
    （`boostregex/boost/config/user.hpp` の `BOOST_HAS_ICU` はコメントアウト）で、
    `regex_traits_defaults.hpp` の `get_default_class_id` にある 21 クラス
    （`digit` / `space` / `unicode` 等）以外の `\p{...}` を解釈しないため、
    `\p{InGreek}` 等は上流ではエラーになる。本実装は `fancy-regex` の Unicode
    対応を拡張として補うもので、範囲は `regex-syntax` 0.8.12 と同じ Unicode 16.0。
  - `\0ddd` 8進エスケープ、`\cX` ASCII 制御文字。
  - `\g1` / `\g{1}` / `\g<1>` / `\g'1'` / `\g{name}` / `\g<name>` / `\g'name'`
    の後方参照を `\k<1>` / `\k<name>` / `\k'name'` へ変換（`fancy-regex` の
    `\g` はサブルーチン呼び出しなので意味が異なる）。数値の `\g` 後方参照は
    常に区切り付きの `\k<N>` にするため、直後の数字がグループ番号へ
    混入しない（`(a)\g{1}0` は `(a)\k<1>0`）。
  - `(?x)` / `(?x:...)` の拡張モードをスコープ付きで追跡し、`#` から行末までの
    コメントはグループ計数・branch reset 検出・後方参照書換えの対象外にする
    （エスケープされた `#`、`\Q...\E`、文字クラス内の `#` はコメントにしない）。
    グループ終端で親グループの拡張モード状態へ戻る。
  - 相対後方参照 `\g-1` / `\g{-1}` / `\g<-1>` / `\g'-1'` と `\k` の同形式を、
    参照位置までに開かれたキャプチャグループ数を使い Boost の
    `1 + (mark_count - N)` と同じ計算で絶対番号へ解決して `\k<N>` にする
    （`\g{name}` の `\k<name>` 変換後の番号に依存せず、桁の続きによる
    `\10` 曖昧化も避ける）。グループ範囲外を指す相対参照は
    `FindError::InvalidRegex` にする。
  - 絶対再帰 `(?R)` / `(?0)` / `(?N)` と有名再帰 `(?&name)` を
    `(?P>0)` / `(?P>N)` / `(?P>name)` へ変換（`fancy-regex` は `(?R)` を
    CRLF フラグと解釈するため）。
  - 相対再帰 `(?+N)` / `(?-N)` を、グループ数を基準に Boost の
    `mark_count + N` / `mark_count + 1 - N` で絶対番号へ解決し `(?P>N)` にする。
    範囲外を指すものは `FindError::InvalidRegex`。
  - `\N{name}` は Boost 既定の照合名テーブル（`NUL`〜`DEL`、制御文字・
    記号名・`A`〜`Z`/`a`〜`z`、および任意の 1 文字名）を解決して文字
    リテラルへ変換する。`\N`（ブレースなし）と未知の名前・複数文字の
    照合名は Boost 同様に `FindError::InvalidRegex`。
  - `\X` は Boost の実装（結合文字以外の 1 文字 + Boost の結合文字範囲
    `03xx`〜`FE2x` の連続）を `(?:[^<結合文字>][<結合文字>]*)` へ展開する。
    文字クラス内の `\X` は Boost 同様にリテラル `X`。
  - Boost が未知の英字エスケープとしてリテラル扱いするもの
    （`\F` `\I` `\J` `\M` `\O` `\T` `\Y` `\i` `\j` `\m` `\o` `\q` `\y` と
    クラス内の `\A`/`\B`/`\K`/`\G`/`\R`/`\z`/`\Z` 等）はリテラル文字へ
    正規化する（`fancy-regex` は将来の構文用に予約してエラーにするため）。
  - branch reset `(?|...)` は各分岐のキャプチャを物理グループへ展開し、
    Boost の論理グループ番号（分岐ごとに同じ番号を共有）から物理グループ番号への
    対応表を保持して、後方参照 `\1` / `\g...` / `\k...` / `(?P=name)`、相対
    後方参照、条件式 `(?(N)...)` / `(?(<name>)...)`、置換の `$1` / `${name}` を
    論理番号で解決する。後方参照が複数の物理グループに対応する場合は
    `(?:\k<A>|\k<B>)` へ、条件式は単一物理グループへ解決できる場合のみ書き換える。
    分岐内の名前付きグループは番号付きへ変換し、名前は対応表で論理番号へ結び付ける
    （同じ名前を同じ論理番号へ使う分岐は可、異なる論理番号への重複は明示エラー）。
    外側のグループ・ネストした branch reset・branch reset 前後の通常グループ番号・
    分岐で未参加のグループ（置換では空）も Boost の番号規則に合わせる。
    `fancy-regex` は物理グループごとに独立したキャプチャスロットを持ち、
    反復実行すると前回の分岐のスロットが残るため「最後に一致した分岐」を
    パターン内の後方参照や置換で選別できない。そのため branch reset が
    量子上で反復される場合（自身またはそれを含むグループの `*` / `+` /
    `{2,}` 等、`?` / `{0,1}` / `{1}` は許可）と、再帰・サブルーチン呼び出し
    （`(?R)` / `(?N)` / `(?+N)` / `(?-N)` / `(?&name)` / `(?P>name)`）を伴う
    場合は等価変換せず `FindError::InvalidRegex` にする。複数の物理グループに
    対応する論理グループを対象とする条件式も同様に明示エラー。条件式内の任意の
    アサーション式は通常のグループとして扱う。上流 Notepad++ の本体コード
    （`PowerEditor`）には branch reset や条件付き再帰を使う検索パターンは無く、
    Boost.Regex のパーサ実装（`boostregex/boost/regex/v5/basic_regex_parser.hpp` の
    `m_mark_reset` / `m_max_mark` と `(?(R...))` 解析）が動作仕様の根拠。
  - 置換文字列側の `$1` / `${name}` / `$$` 展開と `\Q...\E` のリテラル扱いは
    従来どおり変更しない。Find / Replace in Files も同じ `build_regex` を
    通るため正規化・エラー表示が一貫する。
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
- 検索マーカー系オプション: 上流 FindReplaceDlg の Mark タブ
  (`IDC_MARKLINE_CHECK` / `IDC_PURGE_CHECK`、`_doMarkLine` / `_doPurge`) と
  `FindHistory` の `bookmarkLine` / `purge`、Finder の
  `FinderConfig purgeBeforeEverySearch` 相当。
  - Mark All の「Bookmark line」(`mark_bookmark_line`): 一致が触れる行を
    ブックマークする（複数行一致は全行、空一致は開始行、既存ブックマークは維持）。
  - Mark All の「Purge for each search」(`mark_purge_before_search`): Mark All の
    前に既存の永続検索マークを消去する。Bookmark line 併用時はブックマークも消去し、
    In selection 有効時は選択範囲の行・範囲だけを対象にする（選択が空なら
    Mark All / Clear Marks / Purge は何も消去・検索しない）。無効時の Mark All は
    既存マークへ追記する（上流同様）。Clear Marks も Bookmark line 有効時は
    ブックマークを消去する。
  - Find in Files の「Purge for every search」(`fif_purge_before_every_search`):
    有効時は検索開始前に結果一覧を消去し、無効時は上流 Finder 同様に結果を累積する。
  - `config.json` と `config.xml` の `<FindHistory bookmarkLine purge>` /
    `<GUIConfig name="FinderConfig" purgeBeforeEverySearch>` を相互変換。
```

### 残差（未実装）

```text
- Boost.Regex 固有構文の完全互換は未達。上記の正規化で対応しない構文は次のとおり。
  - 条件付き再帰 `(?(R)...)` / `(?(R1)...)` / `(?(R&name)...)` は未対応。
    上流 Boost.Regex は VM の再帰スタック状態を条件評価するが、
    `fancy-regex` 0.22 のパーサは `(?(R...))` を再帰条件として解釈せず
    通常の条件式として誤解釈しうる。また Oniguruma 形式の相対再帰レベル条件
    `(?(1+0)...)` は `fancy-regex` が構文解析だけ行い、コンパイル時に
    `FeatureNotYetSupported` で拒否する（VM にも公開された再帰スタック条件が
    無い）。そのため `FindError::InvalidRegex` を明示エラーとして返す。
  - branch reset `(?|...)` の残差は次のとおり（上記の非反復・再帰非併用・
    単一スロット条件の範囲外）。量子上で反復される branch reset
    （`(?|...)+` や `(?:(?|...))+` 等）、`?` / `{0,1}` / `{1}` 以外の反復、
    再帰・サブルーチン呼び出しとの併用、複数スロットの論理グループを対象とする
    条件式は等価変換できないため明示的に `FindError::InvalidRegex` とする。
    反復時は `fancy-regex` の物理スロットに前回分岐のキャプチャが残り、
    最後に一致した分岐を後方参照・置換・条件で選択できないことが理由。
    グループと量詞の間に空白・コメントを挟む場合も安全側で反復とみなして拒否する。
  - `\N{name}` は Boost 既定の照合名（POSIX 照合要素名と 1 文字名）のみ対応し、
    Unicode 文字名（`\N{LATIN SMALL LETTER A}` 等）は未対応。Notepad++ が使う
    Boost.Regex の既定 traits も ICU/カスタム照合名を持たないため、これらは
    上流でもエラーになる。未知の名前・複数文字の照合名・未終端は
    `FindError::InvalidRegex`。
  - `\X` は Boost の結合文字列定義（結合文字以外 + Boost 固定の結合文字範囲）を
    正確に模倣するが、Unicode UAX #29 の拡張グラフェムクラスタ（絵文字 ZWJ
    連結・地域指示子・ハングル結合など）とは一致しない。これは上流 Boost の
    挙動に合わせた近似である。
  - `\p{In...}` は Unicode 16.0 のブロック名・`blk` 別名と `regex-syntax` が
    サポートするスクリプト名のみ対応する。未知の `In...` 名、サロゲート専用
    ブロック（High Surrogates / High Private Use Surrogates / Low Surrogates。
    UTF-8 のスカラー値には現れないため対応表から除外）、その他の未知
    プロパティ名は不正な正規表現。`\p{IsGreek}` / `\p{Greek}` / `\p{Lu}` などは
    `fancy-regex`（`regex-syntax` は UAX #44 の loose matching で `is` 接頭辞を
    無視する）の拡張として Boost 既定より広く受け付ける。
  - バックトラック上限超過は従来どおり `FindError::RegexRuntime` として
    Find/Replace in Files を含む全経路でエラー表示し、Replace in Files は
    事前検証でディスクを部分更新しない。
```

## Project Panel / プロジェクト検索（照合済み: 2026-12-30）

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
  ファイルクリックで開く。未保存変更がある状態での New / Open は上流同様の
  Yes（保存）/ No（破棄）/ Cancel（中止）確認を表示し、保存失敗・キャンセル時は
  遷移を中止、Open のファイル選択をキャンセルまたは読み込みに失敗した場合は
  現在のワークスペースと dirty 状態を維持する。Reload で保存済みファイルの
  再読込または破棄が可能。読み込み失敗時は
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
- 編集操作: 上部ツールバーの Workspace / Edit ドロップダウンボタン（上流
  `IDB_PROJECT_BTN` / `IDB_EDIT_BTN` 相当。Workspace は上流の
  New / Open / Reload / Save / Save As / Save a Copy As / 区切り /
  Add New Project / 区切り / Find in Projects 構成、Edit は選択ノード種別に
  応じて Project・Folder 用または File 用メニューを開き、未選択時は何も
  開かない）、右クリックのコンテキストメニュー（Workspace / Project /
  Folder / File で項目を切替）、およびショートカット（F2 名前の変更、
  Ctrl+Up / Ctrl+Down 上へ/下へ移動、Delete 削除）を追加。Project / Folder /
  File の rename は TextInput ダイアログで行い、ファイルは同一ディレクトリ内の
  名前だけを変更する（上流 TVN_ENDLABELEDIT 相当）。兄弟要素の move up/down は
  Project / Folder / File の並び順を入れ替え、選択と展開状態のキーを追従させる。
  ツリーのドラッグ&ドロップは上流 TreeView の可否判定（Project はドラッグ不可、
  Folder/File のみドラッグ可、File へのドロップ不可、自分自身・現在の親・
  配下へのドロップ不可）に従い、Project / Folder への移動（別 Project 間も含む）
  ができる。ドロップ後は移動先の Project と全祖先 Folder を展開して選択する。
  ファイル行クリックでも選択後は Project Panel にフォーカスを残し、
  F2 / Ctrl+Up / Ctrl+Down / Delete を継続して使える
- Modify File Path: ファイル選択時に上流 FileRelocalizerDlg 相当の
  「Change file full path name」ダイアログを開き、フルパスを編集できる。
  相対パス入力はワークスペースファイルのディレクトリ基準で解決し
  （`getAbsoluteFilePath` 相当）、同じ解決結果なら変更なしとして dirty にしない。
  存在しないファイルはツリー上で `⚠` とエラー色、ツールチップで欠落を表示する
  （`INDEX_LEAF_INVALID` 相当）
- Save a Copy As: 現在のワークスペースを別パスへ書き出す（書き出し先を基準に
  相対パスを再計算し、現在のパスと dirty 状態は変更しない。上流
  `saveWorkSpaceAs(true)` 相当）
- New / Open 時の dirty 確認: 未保存のワークスペースがある状態で New / Open を
  実行すると、上流 `ProjectPanelNewDoSaveDirtyWsOrNot` /
  `ProjectPanelOpenDoSaveDirtyWsOrNot` 相当の Yes（保存）/ No（破棄）/
  Cancel（中止）モーダルを表示する。Yes は既存パスへ保存、未保存なら Save As
  ダイアログを開き、保存失敗・キャンセル・load_failed 時は遷移を中止する。
  No の Open はファイル選択と読み込み成功後にだけ dirty を解除する。
- 終了時の dirty 確認: 終了（ウィンドウを閉じる / Ctrl+Q / Window メニュー）時に
  未保存の Project Panel ごとにファイル名（未保存ならパネル名）をタイトルにした
  「ワークスペースが変更されています。保存しますか？」を Save / Don't Save /
  Cancel で確認する。Save は既存パスがあれば上書き保存、未保存なら Save As
  ダイアログを開き、保存失敗・キャンセル時は終了を中止する（上流
  `checkIfNeedSave` 相当）。回答後も他の dirty パネルとタブの確認を続ける
- 未知の XML 要素・属性の保持: `<NotepadPlus>` / `<Project>` / `<Folder>` /
  `<File>` の未知属性（順序保持）と、未知の子要素（ネストやテキストを含む
  生 XML のまま）を読み込んで保存時にも出力する。未知の子要素が既知要素
  （`<Project>` / `<Folder>` / `<File>`）と混在する場合も、読み込み時と同じ
  相対順序で出力する（`child_order` に子要素の並びを保持し、追加・削除・
  移動・Project 削除の編集操作でも未知要素の位置を維持する）。未知要素内に
  ある既知名の要素は生 XML の一部として扱い、ツリーには追加しない。
  `ProjectEntry::File` は `ProjectFile`（path と未知属性・未知子要素）を持つ
```

## パラメータヒント / Auto-Completion（照合済み: 2026-12-28）

```text
一致させた項目
- 上流 FunctionCallTip.cpp / AutoCompletion.cpp 相当:
  <config_dir>/autoCompletion/<lang>.xml（無ければ <config_dir>/APIs/<lang>.xml）の
  AutoComplete / Environment / KeyWord(name, func="yes") / Overload(retVal, descr) /
  Param(name) を読み込む。UDL は <UserLang name> をファイル名として引く
- キャレット直前の同一行だけをトークン化し、文字列リテラル（バックスラッシュ
  エスケープ含む）、空白、ネストした開始/終了括弧、引数区切り、終端文字を
  上流と同じ規則で処理する。追加ワード文字・大文字小文字設定は
  <Environment> に従う
- 現在の引数を強調した `retVal name(params)`、オーバーロード件数、説明を
  ポップアップ表示する。引数番号とオーバーロード数から適合する
  オーバーロードを選び、手動切替後も引数数に収まる間は選択を保持する
- 入力時は `(` / `,` またはヒント表示中に更新し、関数呼び出しから外れたら
  閉じる。IME 入力（変換中・確定）と複数文字入力でも表示中のヒントを
  維持・更新する。function parameter hint 設定（config.xml `funcParams`）が
  OFF のとき自動表示しない（表示中の更新は継続）。Large File Restriction の
  `allowAutoCompletion` は自動入力を制御し、文書抽出フォールバックは
  `allowAutoCompletion` 無効時と 200 万文字超の文書でスキップする。手動の
  Function Parameters Hint は上流同様、Large File Restriction 中でも
  API XML に一致する関数のヒントは表示できる。ヒント表示中は同じ入力に
  対する単語自動補完を抑止する
- Edit メニュー: Function Parameters Hint（Ctrl+Shift+Space / 上流
  IDM_EDIT_FUNCCALLTIP）、Previous Hint（Alt+Up / 同 PREVIOUS）、Next Hint
  （Alt+Down / 同 NEXT）。オーバーロードが複数あるヒント表示中は前後へ
  切替える。ポップアップには上流 Scintilla のコールチップ矢印
  （`\001` / `\002`）に相当する前後矢印を表示し、矢印クリックで前後の
  オーバーロードへ切替える（`SCN_CALLTIPCLICK` の位置 1 = 前 / 2 = 次、
  それ以外のクリックは上流同様に何もしない）。Esc で閉じる。文字入力以外の
  編集やキャレット移動で閉じる
- config.xml `<GUIConfig name="auto-completion" funcParams="...">` と
  Preferences の設定は既存の `npp-core::config` 経由で相互変換する

移植版拡張 / 意図的な差分
- API XML は同梱しない。上流 installer の APIs/*.xml のうち関数定義を
  含むもの（autoit / c / cobol / cpp / cs / gdscript / go / lua / perl /
  php / python / rust / sql）を <config_dir>/autoCompletion/ へ置けば
  利用できる。上流は実行ファイル隣の autoCompletion/ を言語名マップで
  参照するが、本ポートは <config_dir>/{autoCompletion,APIs} をモデル名・
  UDL 名（と小文字名）・`javascript.js` 等の接頭辞・`baanc`→`BaanC` /
  `coffeescript`→`coffee` の別名で探し、lexer 名は使わない（共有 lexer に
  よる他言語 XML の誤ロードを避ける）。関数定義を含まない XML はスキップする
- API XML に該当関数が無い場合（または XML が無い言語・UDL）は、現在の
  文書から関数定義を抽出して簡易シグネチャとして使う。最大 16 行 / 2048
  バイトの複数行引数リスト、ネストした括弧・文字列内のカンマ・行コメントを
  扱い、Python / Rust / Go / JavaScript / TypeScript / PHP / Ruby / Lua /
  Pascal（引数区切り `;`）/ VB / Swift / C・C++・C#・Java・D 系 / 汎用の
  定義に対応する。UDL は汎用 `name(args)` 形式のみ。同じ名前は
  オーバーロードとしてまとめる。上流は API XML に無い関数を補完しないため、
  この点は移植版拡張
- Alt+Up / Alt+Down は上流ではヒント非表示時に何もしないが、本ポートは
  従来の変更履歴移動（Next/Prev Change）へフォールバックする。ヒント表示中
  でもオーバーロードが 1 つだけの場合はフォールバックする
- 上流の 1 行 256 バイト上限（FunctionCallTip.cpp の maxLen）は設けない。
  `retVal` が空のとき上流は先頭に空白を出すが本ポートは省く。設定で
  function parameter hints を OFF にした時点で表示中のヒントを閉じる
```

## 構文ハイライト / レクサー

```text
一致させた項目（照合: Lexilla LexCSS.cxx / LexHTML.cxx 相当の簡易実装）
- CSS: セレクタ（要素・.class・#id・:pseudo・::pseudo-element・属性セレクタ）、
  宣言ブロックのプロパティ（instre1 の既知 IDENTIFIER / 未知 UNKNOWN IDENTIFIER）、
  値（数値・単位・色・文字列）、!important、@media（MEDIA）・@import 等（DIRECTIVE）、
  --custom-property（VARIABLE）、複数行コメント、バックスラッシュ改行で続く複数行文字列を
  色分け。@media 等のグループ at-rule ブロックと宣言ブロックの入れ子を行またぎで保持する。
  疑似クラスは instre2 の既知（PSEUDOCLASS）/未知（UNKNOWN PSEUDOCLASS）、疑似要素は
  type3 の既知（PSEUDOELEMENT）/未知（UNKNOWN PSEUDOCLASS）、単一コロンのレガシー疑似要素は
  type5 から LEGACY PSEUDOELEMENT に分類する
- HTML/XML: タグ・閉じタグ・属性名・引用符付き/なし属性値・=・文字参照・DOCTYPE/PI・
  CDATA を個別トークン化し、script/style/php の埋め込み遷移とブロックコメント継続を維持。
  埋め込みトークンは Token.embedded にスコープ（Style/Script/Php）を持ち、SyntaxStyles が
  CSS は css スタイル表、JavaScript は javascript スタイル表、PHP は php スタイル表
  （ユーザー上書き含む）を引く。PHP 表に無い種別は文書スタイルへフォールバックする。
  エディター・印刷・Markdown プレビューで共通
- HTML/XML の `=` は上流 LexHTML の `SCE_H_OTHER`（styleID 8）相当だが、
  `stylers.model.xml` の html/xml に styleID 8 の WordsStyle が無いため Notepad++
  同様に既定色（トークンは `Operator`）になる。上流準拠として変更しない
- .php 文書のスタイル設定ダイアログは html（基本）と php（埋め込み PHP）のスタイル表を
  切り替えて編集でき、php 表への上書きは埋め込み PHP トークンに反映される
- 上流 `PowerEditor/installer/themes/` の 22 テーマ XML を `crates/npp-core/assets/themes/` に
  そのまま同梱し、各ファイルの著作権・ライセンスコメントを保持する。`Default` は既存の
  `stylers.model.xml`。`style::theme_names()` が `Default` + 22 テーマを決定的な順で返し、
  `set_active_theme()` でプロセス全体のアクティブテーマを切り替える（未設定・不明は
  `Default`）。`StyleTable::active()` はエディター・埋め込み CSS/JavaScript/PHP・印刷 PDF・
  Markdown プレビューのコードフェンスで使われ、`stylers.model.xml` の上に `stylers.json` の
  個別上書きが適用される。スタイル設定には上流の `Select theme:` 相当としてチップ一覧の
  テーマ選択を置き、選択時に全タブを `set_style_overrides` で再描画・revision bump し、
  Markdown プレビューと印刷にも反映する。選択は `config.json` の `style_theme` に保存し、
  起動時に適用する（上流はテーマを `themes/*.xml` / `stylers.xml` 経由で選び、保存先も
  設定モデルが異なる。`style_theme` は JSON 専用で `config.xml` には対応要素がなく、
  XML 往復では `Default` に戻る）。名前付きテーマ選択時はその `<GlobalStyles>` の
  `Default Style` の背景色・前景色をエディター・Markdown プレビュー・印刷のページ色に使い、
  構文色の明度補正も UI のライト/ダークではなく実際の構文背景の輝度に従う（暗色テーマ ×
  ライト UI、明色テーマ × ダーク UI でもコントラストを保つ）。`Default` テーマは従来どおり
  UI 配色のライト/ダークに追従する。UI 配色のライト/ダーク切替 `config.json` の `theme` は
  構文テーマとは独立で、上流の `darkModeTheme` 連動は行わない
- 埋め込み <style> / <script> / <?php ?> は専用 CSS / JavaScript / PHP レクサーで
  トークン化し、CSS のセレクタ・宣言・値・複数行ブロックコメント・複数行文字列と、
  JS のキーワード・テンプレート文字列・正規表現・複数行文字列/コメント、PHP の
  キーワード・// と # の行コメント（#[ は属性開始として扱う）・ブロックコメント・
  $var / $$var・バッククォート文字列・文字列・数値・ヒアドキュメントを扱う。終了タグで
  サブレクサー状態をリセットする。PHP のダブルクォート文字列と補間ヒアドキュメント
  （<<<EOT / <<<"EOT"）では変数補間を StringVariable（STRING VARIABLE）と
  ComplexVariable（COMPLEX VARIABLE）に分割する（単純補間は $arr[...] / $obj->prop の
  短縮形を含み、複合補間は複数行にまたがり、式内の引用符文字列も複数行継続できる。\$ は単純補間を抑止、\{ は {$...} 複合補間の
  開始を抑止し後続の $obj->name 等は単純補間として扱う。nowdoc <<<'EOT' は補間しない）。PHP 7.3 の柔軟なヒアドキュメント（空白/タブのインデント
  終端、終端後の ; やコード継続）にも対応する。PHP の終了タグ ?> は文字列（バッククォート
  実行文字列を含む）・ヒアドキュメント本文・ブロックコメント内では終了しない（行コメント内
  では終了可、ヒアドキュメント終端行の EOT; ?> は終端と終了タグを両方認識）。.php ファイルでも
  <?php / ?> の外側は HTML として扱い、基本スタイルは html。PHP の区切りタグ <?php / ?>
  は TokenKind::QuestionMark + Embedded::Php として php 表の QUESTION MARK スタイルで
  描画する
- Markdown の php コードフェンスは <?php を書かないコード断片を想定し、HTML 遷移なしの
  PHP コードレクサー（Lexer::for_php_code）と php スタイル表で色分けする
- TokenKind::style_names を stylers.model.xml の実際の WordsStyle 名（DOUBLE STRING /
  SINGLE STRING / TAG / TAG END / ATTRIBUTE / VALUE 等）へ対応
- substyle1〜substyle8 を TokenKind::Substyle(u8) として読み込み、PHP の PREDEFINED
  （substyle6）/ FUNCS AND METHODS 1（substyle7）/ FUNCS AND METHODS 2（substyle8）と
  R の BUILTIN OBJECTS（substyle1）を専用スタイルで色分けする。PHP はキーワード・
  substyle の照合を大文字小文字を無視する。R は . を含む識別子（.ArgsEnv / month.abb 等）を
  1トークンとして扱い、raw 文字列（r"(...)" / R'--[...]--'、複数行継続）、... / ..1
  キーワード、%in% などのインフィックス演算子（未閉は INFIXEOL）、バッククォート識別子（複数行継続）、
  .5 の先頭ドット数値、instre2/type1 の BASE PKG FUNCTION / REC PKG FUNCTION スタイルにも
  対応する。Ruby は class/module/def 名を CLASS NAME / MODULE NAME / DEF NAME
  （def self.foo の self はキーワードのまま）、$global / @ivar / @@cvar を GLOBAL /
  INSTANCE VAR / CLASS VAR、:symbol（:@ivar / :$global を含む）を SYMBOL、バッククォート
  文字列を BACKTICKS、単一引用符文字列（複数行継続を含む）を CHARACTER として色分けする。
  `.` 直後のメソッド呼び出し（`obj.class` 等）はキーワード扱いせず pending 名も立てない。
  `$!` / `$~` / `$1` / `$-w` などの特殊グローバルも GLOBAL として扱う
- キーワードクラスは WordsStyle の keywordClass 属性（instre1 / instre2 / type1〜type8 /
  substyle1〜substyle8）で解決し、対応が無い場合のみ従来のスタイル名候補へフォールバックする。
  type5〜type8 は独立した TokenKind（Type5〜Type8）として保持する。これにより Rust
  （KEYWORDS 1〜7）、Lua（FUNC1〜3 / USER KEYWORDS 1〜8）、Go（PREDECLARED
  IDENTIFIERS）、SQL（USER1 / KEYWORD2）、Ruby（INSTRUCTION）、MSSQL（STATEMENT /
  DATA TYPE / SYSTEM TABLE / GLOBAL / FUNCTION / SYSTEM STORED PROC）、JSON
  （LD KEYWORD）等の言語別キーワードクラスが正しいスタイルで描画される（実際に語が
  入っているクラスは langs.model.xml の定義による。HTML/CSS は keywordClass を
  TAG / IDENTIFIER / PSEUDOCLASS 等の非キーワード用途に使い、専用 TokenKind を
  発行するため影響しない）。Go は上流の _lexerID が cpp でも専用の go スタイル表を
  引くよう Language::lexer() の対応を追加した
- Rust: 専用 LexerKind::Rust / tokenize_rust を追加し、rust を汎用 C 系から専用
  LexRust へ移行する（CLike 側の rust_lifetime / rust_raw_string / rust_macro と
  scan_rust_raw は削除）。上流 LexRust.cxx に従い /* */ のネスト（深さは
  LexState::rust_block_comment_depth）、///・//!（LINE DOC COMMENT）と /**・/*!
  （BLOCK DOC COMMENT）の判定位置、'a の Lifetime と 'x' / b'x' の区別、識別子直後の !
  を Macro（a!=b は上流同様 Macro a! + Operator = + Identifier b）、raw identifier
  r#foo（crate/self/super/Self は LEXICAL ERROR）、通常/byte/C 文字列と raw 文字列群
  （複数行は LexState::rust_string = RustStringState / RustStringType で持ち越し）、
  7 種のキーワードクラス（instre1 / instre2 / type1〜type5）、数値とサフィックス、
  演算子、字句エラーをトークン化する。
  残差: 折りたたみは共通インデント方式。複数行 c"..." の継続行は上流の初回フルレクス
  （ResumeString、エスケープ解釈あり）に合わせる（上流の再レクス経路 initStyle →
  ResumeRawString はエスケープを解釈せず、上流自身が初回と再レクスで結果が異なる）。
  #! シェバングは文書先頭だけでなく各行頭で認識する（行単位トークナイザに文書
  オフセットが無く、上流 LexRust.cxx の pos==0 条件を再現できない）。raw 文字列の
  開始 # 数は u8 で飽和し（上流は int）、識別子のキーワード照合は 1023 文字で
  char 単位に切り詰める（上流は byte 単位。いずれも 256 個の # や 1024 文字超の
  非 ASCII 識別子という実在しない入力でのみ差が出る）
- bash: ${...} を Param（PARAM）、$var / $1 / $? / $@ / $* / $# / $$ / $! / $- / $_ を
  Scalar（SCALAR）として色分けする。\$ は展開しない。バッククォートと $(...)
  （ネスト括弧・引用符・$'...' を含む）を Backtick（BACKTICKS）にする。
  複数行にまたがる $(...) / ${...} は LexState::bash_expansion のフレームスタックで
  状態を持ち越し、ネスト・クォート・バックスラッシュ・# コメント・$'...' / $"..."・
  ネストしたバッククォートを扱う。$(...) 内（および ${...} 内のネストした $(...)）で
  行頭または空白/メタ文字（| & ; ( ) < >）後に現れる # は CommentLine として独立トークンに
  分割し、コメントは行末まで後続の ) などを隠しつつ展開フレームを維持する。展開内の
  バッククォート内でも、行頭・空白/メタ文字後・バッククォート直後の # を同様に
  CommentLine に分割し、コメントが閉じバッククォートや ) を隠してもバッククォートの
  継続状態と外側の展開フレームを維持する（バッククォート内の引用符内の # はコメントに
  しない）。${#var} / ${var#pattern} / ${var:-a # b} のように ${...} 内の # は bash 上
  コメントではないため Param のまま残す。上流 LexBash は既定
  （lexer.bash.command.substitution=0）では展開内を BACKTICKS の単一状態で処理し
  コメント分割しないため、この分割は意図的な差分。
  代入 x=$(...) / x=${...} でも展開が開始され、展開内の (( が算術深度へ漏れない。
  heredoc の開始デリミタと終端行を HereDelim（HERE DELIM）、本文行を HereQ（HERE Q）
  として色分けする。<<< here-string、$((...)) / ((...)) 内の << シフト（複数行の
  算術深度を含む）、開始行の後続コード（cat <<EOF > out）は heredoc と誤認しない。
  同一行の複数 heredoc（cat <<A <<B）は BashHeredocQueue で指定順に処理する。
  ダブルクォート文字列内・補間 heredoc 本文内の変数展開色分けは意図的な拡張で、上流既定の
  styling.inside.string = false / styling.inside.heredoc = false 相当は採用しない。
  ダブルクォート文字列 "..." 内の $var / $1 / $? 等を Scalar、${...} を Param、
  $(...) とバッククォートを Backtick に分割し、残りを String として保持する。
  補間 heredoc 本文（<<EOF / <<-EOF）内でも同様に Scalar / Param / Backtick に分割し、
  残りを HereQ として保持する。エスケープ（\" / \$ / \\）とバッククォート、複数行の
  文字列・heredoc・バッククォート継続を壊さない。単一引用符 '...' と $'...'、
  クォート/エスケープ済みデリミタ（<<'EOF' / <<"EOF" / <<\EOF）は補間しない。
  展開外のバッククォート（トップレベル・ダブルクォート文字列内・補間 heredoc 内）でも、
  行頭・空白/メタ文字後・バッククォート直後の # を CommentLine に分割し、コメントが
  閉じバッククォート（および文字列/heredoc の終端）を隠してもトップレベルは
  in_string、文字列/heredoc は bash_backtick_outer でバッククォート継続状態を維持し、
  次行で再開・閉じる。バッククォート内の引用符内の # やエスケープ済み # はコメントに
  しない。上流 LexBash にはデータセクション状態（SCE_SH_*）が無く ^D / ^Z の特別扱いも
  存在しないため、Shell にデータセクション残差は無い（本移植でも ^D / ^Z は通常の
  既定文字のまま扱う）。
- Perl: $scalar / @array / %hash / *glob を PerlScalar（SCALAR）/ PerlArray（ARRAY）/
  PerlHash（HASH）/ PerlSymbolTable（SYMBOL TABLE）として色分けする。特殊変数
  （$_ / @_ / %ENV / $1 / $? / $@ / $! / $$ / $& 等）、$#array、$Foo::Bar、
  旧式パッケージ区切り $Foo'Bar / @Foo'Bar / %Foo'Bar / *Foo'Bar（複数セグメント
  $Foo'Bar'Baz や $Foo::Bar'Baz、$#Foo'Bar、@$Foo'Bar 等のデリファレンスを含む。
  ' の後ろに識別子セグメントが続く場合のみ区切りとして扱い、単独の ' は文字列開始
  として残す。裸のパッケージ名・識別子 Foo'Bar も1識別子として消費し、未閉じ文字列
  状態を残さない）、@$ref 等のデリファレンスに対応し、} の直後の % / * は演算子として扱う。
  @{$ref} はシジルのみ ARRAY、${name} はシジルのみ SCALAR（波括弧は演算子）。
  ダブルクォート文字列・バッククォート・補間ヒアドキュメント・qq / qx / qr・
  正規表現 / s/// 内の変数補間を VAR IN STRING / VAR IN BACKTICKS /
  VAR IN HEREDOC DOUBLEQUOTE / VAR IN HEREDOC BACKTICK / VAR IN STRING QQ /
  VAR IN STRING QX / VAR IN STRING QR / VAR IN REGEX / VAR IN REGEX SUBSTITUTION の
  専用スタイルへ分割する（単一引用符・q{} / qw()・単一引用符ヒアドキュメントは
  非補間、%hash / *glob は文字列内で補間しない。補間内でも $Foo::Bar と
  $Foo'Bar'Baz を1変数トークンに分割し、現在の文字列デリミタと同じ ' は区切りに
  しない。上流 LexPerl の InterpolateSegment は変数部で ' を消費しないため、補間内の
  旧式区切り対応は本移植の拡張）。複数行 quote-like（q / qq / qw / qr / qx / m と
  2部構成の s / tr / y）は LexState::perl_quote で状態を保持して次行以降も継続し、
  括弧デリミタのネスト深度・バックスラッシュエスケープ・補間有無を引き継ぎ、1部目が
  行末で閉じて2部目が次行に続くケース（s{...} の2部目デリミタが次行、s/.../ の
  置換部が次行）や両部が複数行にまたがるケース、閉じデリミタ後の同じ行のコードも扱う
  （reset_embedded_code_state でクリア）。括弧デリミタの1部目と2部目の間は空白・改行・
  # コメントを挟め、コメントは CommentLine として色分けしつつ AwaitingSecondDelimiter
  状態を次行へ引き継ぐ（空白を伴わない # は上流同様2部目のデリミタ、非括弧デリミタの
  s/.../ では # を含む後続を置換部として扱う）。上流 LexPerl は括弧デリミタ間の空白を
  扱うが # コメントの後は2部目へ復帰しないため、コメント後も2部目を継続する点は本移植の
  拡張。同一行の複数ヒアドキュメント（print <<A, <<B;）は LexState::perl_heredoc_queue
  （HeredocQueue）に開始順で積み、終端行で次のヒアドキュメントへ切り替える（補間/非補間・
  バッククォート種別は各要素が保持し、reset_embedded_code_state でクリア）。上流 LexPerl は
  HereDoc を単一状態で持ち FIFO 化が TODO のため、この処理は本移植の拡張。
  行頭（先頭の非空白）かつ語境界の `__DATA__` / `__END__` を検出すると、マーカー行の
  マーカー以降と次行以降をすべて PerlDataSection（DATA SECTION、808080）とし、
  LexState::perl_data_section に保持して reset_embedded_code_state でクリアする。
  文字列・heredoc・POD・複数行 quote-like・コメント内では開始しない。上流 LexPerl は
  SCE_PL_WORD の `__DATA__` / `__END__` 終了時に SCE_PL_DATASECTION へ切り替える
  （コード上は行頭を検査せず語境界のみ。スタイル説明は "at beginning of line"）ため、
  行頭条件を明示する点は本移植の差分。さらに通常コード中（文字列・heredoc・POD・
  複数行 quote-like・コメント内を除く）で ^D (0x04) / ^Z (0x1A) を検出すると、その
  制御文字自体を含む行の残りと次行以降をすべて PerlDataSection とし、同じく
  LexState::perl_data_section に保持して reset_embedded_code_state でクリアする。
  上流 LexPerl は既定状態で `sc.ch == 4 || sc.ch == 26` のとき SCE_PL_DATASECTION へ
  遷移し、行頭や語境界は要求せず終端も無いため、本移植も位置を問わず通常コード中で
  開始し（制御文字より前の同行コードは通常どおりトークン化）、制御文字自体もデータと
  する点で上流と一致する。
- YAML: LexerKind::Yaml / tokenize_yaml を追加し、キー（IDENTIFIER）、# コメント
  （クォート外の行頭/空白後、a#b はプレーンスカラー）、クォート文字列、数値、
  true/false/yes/no/null/on/off/~（INSTRUCTION WORD）、&anchor / *alias とタグ
  （!!str / !!int / !custom / !<tag:...>、REFERENCE）、--- / ...（DOCUMENT、
  直後が行末/空白/# のときのみ）、| / > ブロックリテラルインジケータと本文（TEXT、
  LexState::yaml_block_indent で親インデントより深い行を継続、空行または同深度以下で
  終了。`- key: |` はキー桁、`- |` はシーケンス桁を親インデントにし、`&anchor |` /
  タグ `!!str |` の後もインジケータとして扱う。ブロックのプレーンスカラー内の
  [ / { / , はフロー状態を開かない）を色分けする。フローマッピング内キーは {a: 1, b: [x, y]}
  のように : 直前のプレーンスカラー/クォートキーを IDENTIFIER とし、フローシーケンス値・
  入れ子コレクション・同一行の複数エントリを扱い、LexState::yaml_flow_stack
  （YamlFlowContext のスタックで Mapping の key/value 位置と Sequence / KeySequence を
  保持）で複数行にまたがる {...} / [...] を継続する（reset_embedded_code_state でクリア）。
  フローコレクション自体をキーにする複合キー（{[a]: b}、{? [a, b]: c}、{ {a: 1}: b }、
  単一行のブロックキー [a]: b / {a: 1}: b）はフローとして内部を解析し、キー位置の
  フローシーケンス直下の要素を IDENTIFIER、内側のフローマッピングは key/value 位置に
  従って分類する。ブロックレベルの複数行フローコレクションキー（[a, 改行 b]: c、
  { 改行 a: 1 改行 }: c、- [a, 改行 b]: c）も yaml_flow_stack を次行へ持ち越し、
  キー位置のフローシーケンス/マッピングの要素を IDENTIFIER として扱い、入れ子・
  引用符付き要素もキーモードを保ち、閉じた後の : と値側は通常分類へ戻す（値側の
  フローコレクションも通常のフローとして解析する）。? key 明示キーは ? を OPERATOR、
  後続キーを IDENTIFIER として扱い、? key: value やフロー内 {? key: value} にも対応する。
  複数行の明示キーは LexState::yaml_explicit_key（YamlExplicitKey: ? の桁とキー本体の
  有無、値側プレーン継続行のキー桁 value_continuation_indent、空値キーのネスト値ノード桁
  pending_value_indent）を保持し、? と同じ桁の : 行を値区切り（: 単独の場合は次行を通常の
  ブロック値）として扱い、それより深い行をキー本体として解析する。キー本体が複数行の
  ブロックノードになる場合は、インデントされたブロックマッピング行（key: value の
  キー/値区切り）、ブロックシーケンス行（- と要素、- key: value のマッピング）、
  ブロックスカラー（| / > ヘッダと次行以降の TEXT 本文）を扱い、キー本体のトップレベルな
  プレーン継続行（? multi の次行など）とシーケンス直下の要素は従来どおり IDENTIFIER に
  する。ブロックマッピング行の値がインラインのプレーンスカラーならキー桁を記録し、その桁
  より深い後続行を値側プレーン継続行として数値/キーワード/文字列の値スカラーに分類する
  （コメントは分割し、同じキー桁の兄弟キーやより浅い行で解除）。`key:` のように値が空の
  ブロックマッピング行では深い行をネスト値ノードとして扱い、フローシーケンスは
  Sequence（要素は値）、ネストしたマッピングはキー/値を分類し、プレーンスカラー行は
  値として分類する（- key: value のシーケンス内マッピングもキー桁を追跡する）。明示キー
  本体の入れ子ブロックノードで値側（ブロックマッピングの値や `key:` 直下の値ノード）から
  始まったクォートは LexState::yaml_string_is_value で値側と記録し、複数行継続でも
  STRING のまま分類する（キー側のクォート継続は従来どおり IDENTIFIER。
  reset_embedded_code_state でクリア）。| / > の
  ヘッダは
  1〜9 の数字インデント指定子を1つまで、chomping (+/-) を1つまで任意順で許可し、
  0・複数桁・重複指定子は ERROR、ヘッダの後に空白/コメント以外のテキストが続く場合も
  その部分を ERROR にする。ブロック行頭で単一行に閉じないフローシーケンスは、
  tokenize_line_with_lookahead では後続行をルート閉じまで走査して（クォート・コメント・
  入れ子を考慮、最大 256 行）閉じ ] の直後に : があるかを判定し、: が無ければ開始行から
  Sequence として値分類する（開始行・途中行・閉じ行の要素が STRING）。tokenize_line 単体や
  先読みで EOF/上限まで未解決の場合はキー候補として yaml_tentative_flow_key 付きの
  KeySequence で解析し、後続行で閉じる ] の直後に : がある場合だけキーモードを維持する。
  : が無い閉じ行では開いているフローシーケンスを Sequence に降格し、その行の要素を値と
  して分類する。先読みした行数は LexState::yaml_lookahead_span に記録し、
  reset_embedded_code_state でクリアする。空値のブロックキー `key:` や空の
  シーケンス行 `-` の直下で深くインデントされたフローコレクションは値ノードとして解析し
  （フローシーケンスは Sequence、フローマッピングの内側キーは従来どおり Mapping の
  キー/値位置で分類）、キー候補にしない。上流 LexYAML は行単位の
  ColouriseYAMLLine が bInQuotes を各行でリセットし、複数行クォート・明示キーのブロック
  ノード・フローコレクションの複数行状態や先読みを持たない（行状態も TEXT/TEXT_PARENT
  等の限定用途のみ）。本移植の上記状態・先読みは上流より詳細な分類のための独自拡張で、
  先読みは Scintilla の文書全体走査に対し行単位呼び出しの制約を補う。残差: 行単位
  `tokenize_line` を直接使う呼び出しと、先読み上限（256 行）または EOF で未解決の場合は
  キー候補ヒューリスティックのまま（開始行・途中行の要素が IDENTIFIER になり得る）。
  YAML スタイル表に OPERATOR / STRING が
  無いため、コレクション記号とプレーンスカラーは実表では既定色になる
- JSON/JSON5: LexerKind::Json / tokenize_json を追加し、直後に : が続く文字列を
  PROPERTY NAME、文字列内エスケープを ESCAPE SEQUENCE、未閉文字列を STRING EOL、
  数値、true/false/null（KEYWORD）、JSON-LD instre2（LD KEYWORD）、URI / Compact IRI、
  演算子、不正トークン/エスケープを ERROR として色分けする。JSON 本体は
  lexer.json.allow.comments 既定無効に合わせてコメント無効（// 等は ERROR）、JSON5 は
  モデルのコメント設定に従い // と /* */ を許可し、単一引用符・非引用キーも受理する
  独自寛容モードを持ち、json 言語のキーワード集合（instre1 / instre2）を継承する。
  JSON5 の識別子は先頭以外の数字と Unicode 英数字を許可する。16進リテラルは上流同様に
  ERROR 扱い。TokenKind::Error は YAML と共通化し、Markdown フォールバック色は 0xCC0000
- TOML: LexerKind::Toml / tokenize_toml を追加し、[table] / [[array]]（TABLE）、
  キー（KEY、ドット/クォートキー）、基本/リテラル/複数行文字列、エスケープ
  （ESCAPE CHAR）、数値、日時（DATETIME）、true/false/inf/nan（KEYWORD）、# コメント、
  演算子、複数行配列/インラインテーブル（LexState::toml_brace_depth）、ERROR を色分け
  する。許可外エスケープや桁不足の \x / \u / \U は ERROR、複数行基本文字列の行末 \
  後の先頭空白はトリムする（LexState::toml_trim_indent）。上流の折りたたみ（fold）は言語別 fold パスを移植しない方針（「折りたたみ（fold）方針」
  参照）で共通インデント折りたたみを使い、lineState の tableLevel は対象外。値位置の不正文字は ERROR として明示する
- Makefile: LexerKind::Make / tokenize_make を追加し、ターゲット（TARGET）、レシピ行
  （IDEOL、変数参照のみ）、変数代入/参照（= := += ?=、$(VAR) / ${VAR}。内部の生の
  ( / { もネストとして数え、$(if ...) や $(shell (cmd)) を1参照として扱う）、GNU make
  主要ディレクティブ（include / ifeq / define / override define 等 → PREPROCESSOR）、
  define〜endef（LexState::in_make_define / LexState::make_define_depth で入れ子を
  追跡）、# コメント、演算子を色分けする。ターゲット LHS は空白区切りの要素ごとに
  走査し、$(TARGET): ... のような変数参照要素は TARGET ではなく IDENTIFIER として
  分割する（$(TARGET) extra: の混在も個別に IDENTIFIER / TARGET）。上流は $(...) のみ
  だが ${...} も対応し、演算子も拡張。GNU make 準拠の拡張として、レシピ行（タブまたは
  .RECIPEPREFIX の接頭辞）が行末に奇数個のバックスラッシュを持つ場合は
  LexState::make_recipe_continue を次行へ持ち越し、継続行もレシピ扱い（# でコメントを
  開始せず変数参照のみ色分け）にする。.RECIPEPREFIX の代入（override / export 等の
  前置きを含む）は追跡した単純変数代入（= / := / ::= / :::= / += / ?=、define 本文と
  undefine による削除を含む）で $(VAR) / ${VAR} を展開し、値の先頭文字を
  LexState::make_recipe_prefix に保持して空値でタブへ戻す。define .RECIPEPREFIX と
  override undefine / undefine .RECIPEPREFIX（タブへ戻す）にも対応する。define〜endef は
  LexState::make_define_depth で入れ子を数え（本文中の内側 define / override define /
  export define と endef を認識）、終了で減算する。define 本文の行末奇数バックスラッシュは
  論理行継続として次の物理行を本文へ連結し（GNU make 同様にバックスラッシュ改行前後の
  空白を 1 個の空白へ畳む）、継続行では define / endef を行頭ディレクティブとして認識
  しない。開いている define の名前と本文は LexState::make_define_stack に保持する
  （make_variables は Arc 共有の COW、define 本文は Arc<String> の COW とし、
  通常行の状態クローンでは変数表や本文の実体を複製しない。make_define_stack の
  Vec 自体はクローン時にフレーム（名前と Arc ハンドル）を複製する）。
  # コメントは直前の連続バックスラッシュ数が奇数ならエスケープ（コメントにしない）、
  偶数ならコメント開始と判定する。これら状態は reset_embedded_code_state で
  クリアする。残差: 上流 LexMake は行独立でこれら複数行状態を持たない。
  変数展開は追跡した単純変数への $(VAR) / ${VAR} 参照（再帰展開を含む。深さ 8・呼び出し 256 回・
  出力 64 KiB で打ち切り、展開中の変数は循環検出して空に展開する）のみで、関数呼び出し
  （$(shell ...) 等）・環境変数・コマンドライン上書き・条件分岐内の代入・未追跡の include 先は
  評価しない。レシピ継続は物理行ごとに状態を持ち越すのみで、未閉じ変数参照の論理行結合は
  行わない。define 入れ子は行頭の define / endef（override / export 接頭辞付き）のみ認識し、
  行中・関数内の define は対象外
- Properties/INI: LexerKind::Props / tokenize_props を追加し、props と ini を同じ
  トークナイザへ振り分ける（TokenKind::Section / Assignment / DefVal を追加）。
  先頭空白を除いた行頭の # / ! / ; を COMMENT、[ で始まる行を SECTION、行頭の @ を
  DEFVAL、最初の = / : の左を KEY（末尾空白は除く）、区切りを ASSIGNMENT とし、
  残りの値部分は DEFAULT のまま扱う。上流 LexProps と同じく行をまたぐ状態を持たず、
  \ 行継続・行中コメント・空キーへの KEY 付与は行わない。@ の後ろは上流の
  isAssignChar(lineBuffer[i++]) が @ 自身を検査して偽になる挙動に合わせ、@ のみ
  DEFVAL とする。lexer.props.allow.initial.spaces（既定 true）は常に有効で設定不能。
  上流の折りたたみ（fold）は本方針（「折りたたみ（fold）方針」参照）により共通インデント
  折りたたみを使う
- Batch: LexerKind::Batch / tokenize_batch を追加し、大文字小文字無視の REM / :: コメント
  （COMMENT）、:label（LABEL）とラベル後の残り（AFTER LABEL）、行頭 @（HIDE SYMBOL）、
  内部コマンド（KEYWORDS）、外部コマンド（COMMAND、instre2 未定義のため上流同様すべて
  COMMAND）、%VAR% / %1 / %* / %~dp0 / %%~nxF / %%a / !var!（VARIABLE）、演算子
  （OPERATOR、^ エスケープとクォート内は抑止）、ドライブ変更、echo / goto / prompt /
  set / choice の既定テキスト扱いを色分けする。行末 ^ の継続は
  LexState::batch_continued_line で次行へ持ち越す。バッチのスタイル表に STRING / NUMBER
  が無いため文字列・数値は上流同様 DEFAULT のまま。set の代入状態（直後の = 判定）は
  LexState::batch_set_assignment で行末 ^ の継続行へ持ち越し、継続行の最初の = を
  OPERATOR にする。上流 LexBatch は isNotAssigned を Lex() の関数スコープで保持し、
  ^ 継続を特別扱いせず continueProcessing だけを IsContinuation() で継続行へ引き継ぐ
  ため、継続なしの行をまたいでも isNotAssigned が残る。本移植は継続行に限定して
  持ち越し、= の消費・==・& / | / > / ) / ( の別コマンド/演算子・継続なしの行末・
  空行・reset_embedded_code_state で解除する（上流が == や | で解除しない点も含め
  本移植の改善）
- CMake: LexerKind::Cmake / tokenize_cmake を追加し、instre1 のコマンド
  （大文字小文字無視、COMMAND）、instre2 のパラメータ（大文字小文字区別、PARAMETER）、
  type1 のユーザー定義語（USER DEFINED）、if/elseif/else/endif（IFDEF）、
  while/endwhile（WHILEDEF）、foreach/endforeach（FOREACHDEF）、
  macro/endmacro（MACRODEF）、${VAR} / $ENV{VAR} / $<...>（VARIABLE）、
  "..." / '...' / `...` 文字列（STRING D / STRING R / STRING L）、文字列内の
  変数補間（STRING VARIABLE）、数値（NUMBER）、# 行コメントを色分けする。
  上流 LexCmake は # コメントの行末 \ 継続のみでブラケットコメント
  #[[...]] / #[=[...]=] と $ENV{...} / $<...> は未対応のため、本移植は
  #[[...]] / #[=[...]=] を複数行コメント（LexState::cmake_bracket_comment、任意個の = を
  数値レベルとして保持）として拡張し、$ENV{...} と $<...> を VARIABLE、文字列内は
  STRING VARIABLE として扱う。ブラケットコメントは CMake 仕様どおり非ネストで、異なる
  レベルの閉じデリミタや内側の開始デリミタは内容として扱い、同じレベルの最初の閉じ
  デリミタで終端して同一行の後続コードを通常解析へ戻す。閉じデリミタ未検出時は状態を
  次行以降へ保持する。
  文字列は \ エスケープと行末 \ による複数行継続に対応（上流は通常の \ エスケープを
  扱わず \" を行末継続と誤認し得る）。行コメント継続は LexState::cmake_comment_continue、
  継続行末の \ 自体は上流同様 COMMENT に含めず DEFAULT。未閉じの ${...} / $<...> と
  空の ${} / $ENV{} は未分類とし、内部の語を単独で分類しない。同梱 langs.model.xml では
  instre2 が空のため PARAMETER は語彙追加時のみ発火する。折りたたみ（fold）は本方針（「折りたたみ（fold）方針」参照）により共通インデント
  折りたたみを使い、型付き数値（3.14 等）は上流同様に対象外
- PowerShell: LexerKind::PowerShell / tokenize_powershell を追加し、# 行コメントと
  <# ... #> コメントストリーム（COMMENT / COMMENT STREAM、<#> は上流同様に開始側の #
  で閉じる）、コメントストリーム継続行の先頭 .SYNOPSIS 等（type4 の語 → COMMENT DOC
  KEYWORD）、'...'（CHARACTER）、"..."（STRING、バッククォートエスケープ）、@"..."@ /
  @'...'@ の here-string（HERE STRING / HERE CHARACTER、LexState::powershell_here_quote
  で複数行を持ち越し、行頭列 0 の閉じ記号のみ認識）、$var（VARIABLE）、数値（NUMBER、
  上流 IsNumericLiteral 相当）、演算子（OPERATOR）、大小文字無視のキーワードクラス
  （instre1 → INSTRUCTION WORD、instre2 → CMDLET、type1 → ALIAS、type2 → FUNCTION、
  type3 → USER KEYWORDS）を色分けする。単一引用符・二重引用符文字列も上流同様に行を
  またいで状態を保持する。スコープ付き変数 $env:PATH は上流が : で分断するのに対し
  1 つの VARIABLE にまとめる独自拡張。同梱モデルでは type3 が空のため USER KEYWORDS は
  語彙追加時のみ発火する。`#region` / `#endregion` は上流 `ColourisePowerShellDoc`
  では特別扱いされず通常の `#` 行コメント（COMMENT）であり、上流 `FoldPowerShellDoc`
  が `fold.comment` 有効時に折りたたみレベルを増減するだけなので、レクサー色分けの
  追加実装は不要（本移植でも通常の COMMENTS トークン）。上流の折りたたみ（fold）は
  本方針（「折りたたみ（fold）方針」参照）により共通インデント折りたたみを使う
- Diff: LexerKind::Diff / tokenize_diff を追加し、上流 LexDiff の StyleForLine と同じ
  行単位・無状態の判定で diff / Index: （COMMAND）、--- / +++ / *** / ==== / ? ヘッダ
  （HEADER、--- / +++ / *** の数値かつ / を含まない位置行は POSITION）、@@ ... @@ や
  先頭数字行（POSITION）、- / <（DELETED）、+ / >（ADDED）、!（COMMAND）、先頭空白以外の
  自由文（Only in ... / Binary files ... differ 等、COMMENT）を色分けする。上流の
  styles 7〜11（CHANGED / PATCH_ADD / PATCH_DELETE / REMOVED_PATCH_ADD /
  REMOVED_PATCH_DELETE）は同梱 stylers.model.xml の diff 表に無いため、CHANGED（! 行）は
  COMMAND、PATCH_ADD / PATCH_DELETE（++ / +-）は ADDED、REMOVED_PATCH_ADD /
  REMOVED_PATCH_DELETE（-+ / --）は DELETED へ割り当てる独自差分。行末の CR/LF はトークン
  範囲から除き、空行はトークンを出さない。上流の折りたたみ（fold）は本方針
  （「折りたたみ（fold）方針」参照）により共通インデント折りたたみを使う
- VB: LexerKind::Vb / tokenize_vb を追加し、upstream LexVB に合わせて ' と Rem の
  行コメント（COMMENT）、"" エスケープと閉じ引用符後の c サフィックスを含む文字列
  （STRING）、未閉文字列（STRING EOL）、#...# 日付リテラル（DATE。1〜3 桁の #1 等は
  行末/`,` までのファイル番号として NUMBER、4 桁目以降やその他の文字で DATE へ移行）、
  &H / &O / &B 進数と小数・指数・_ 区切りの数値（NUMBER）、大文字小文字無視の
  キーワードクラス（大文字小文字無視。上流 LexVB のワードリスト順に keywords =
  wordlist 0 / instre1 → TokenKind::Keyword（SCE_B_KEYWORD、WORD）、keywords2 =
  wordlist 1 / instre2 → TokenKind::Keyword2（SCE_B_KEYWORD2）、keywords3 = wordlist 2 /
  type1 → TokenKind::Type（SCE_B_KEYWORD3）、keywords4 = wordlist 3 / type2 →
  TokenKind::Type2（SCE_B_KEYWORD4）を照合し、同梱 vb モデルは instre1 のみ定義するため
  既定では従来と同一の結果になる）、行頭 # の
  プリプロセッサ（PREPROCESSOR）、\ を含む演算子（OPERATOR）、. と型宣言サフィックス
  （% & @ ! # $）と角括弧 [...] を含む識別子（IDENTIFIER。同梱 vb 表の DEFAULT に解決）
  を色分けする。TokenKind に Date を追加し style_names() を DATE へ解決させ、
  Identifier の style_names() 候補末尾に DEFAULT を追加する。Keyword2 / Type / Type2 の
  style_names() には上流 WordsStyle 名候補 KEYWORDS2 / KEYWORDS3 / KEYWORDS4 と
  既存スタイルへのフォールバック WORD を追加する（keywordClass="instre2" / "type1" /
  "type2" の WordsStyle があれば keywordClass 解決が優先）。同梱 vb 表には
  keywords2〜4 用の WordsStyle が無いため、語彙を追加した場合は WORD スタイルへ
  フォールバックする。
  複数行文字列オプション lexer.vb.strings.multiline（upstream 既定
  allowMultilineStr=false を維持。set_vb_multiline_strings / config.json の
  vb_multiline_strings / config.xml MISC vbMultilineStrings / 設定 UI から切替）:
  OFF では従来どおり文字列・日付・コメント・プリプロセッサが行末で終わり、
  未閉文字列は STRING EOL になる。ON では未閉文字列を STRING のまま
  LexState::vb_multiline_string（reset_embedded_code_state でクリア）で次行へ
  持ち越し、継続行は閉じ引用符（"" エスケープ・末尾 c サフィックス対応）までを
  STRING として、閉じ後は同行の残りを通常トークン化する。空行でも状態を維持し、
  文末まで未閉でも STRING EOL にはせず STRING のまま継続状態を残す点を上流
  LexVB の sc.atLineEnd 判定・initStyle に合わせる。fold は本方針（「折りたたみ（fold）方針」参照）により共通インデント折りたたみで、
  同梱 vb 表に無い STRING EOL は既定色へフォールバックする（keywords2〜4 は対応済みで、同梱モデルの
  語彙は空、専用 WordsStyle が無い場合は WORD へフォールバック）。
  残差: 同梱 stylers.model.xml（上流 PowerEditor/src/stylers.model.xml と sha256 一致）の vb 表には
  上流 LexVB の SCE_B_STRINGEOL（styleID 9）に対応する WordsStyle が無い。上流 Notepad++ も
  SCI_STYLECLEARALL で未定義スタイルを GlobalStyles の Default Style に落とすため、移植側の
  既定色フォールバックは上流と同一の見た目になる（移植側の実装漏れではない）。専用 WordsStyle を
  追加すると上流と同一の同梱 XML を改変することになるため、上流準拠を優先して追加しない。
- LaTeX: LexerKind::Latex / tokenize_latex を追加し、上流 LexLaTeX に従い % 行コメント
  （COMMENT）、begin{comment}〜end{comment} ブロックコメント（COMMENT BLOCK）、\command
  （COMMAND）、\begin{env} / \end{env} のタグ（TAG OPENING / TAG CLOSING、
  latexIsTagValid 同様にブランクと英字/* のみ）、コマンド直後の [...] 任意引数
  （COMMAND OPTIONAL ARGUMENT、latexIsCmdOpt 同様に [ 前の空白/* を許し、
  # $ % & _ { } が ] より前にあれば不成立）、インライン数式 $...$ / \(...\)
  （MATH INLINE）、ブロック数式 $$...$$ / \[...\] / math・align・align* 等の
  数式環境（MATH BLOCK）、\verb|...| と verbatim / lstlisting 環境（VERBATIM
  SEGMENT、開始行の残りも verbatim）、短コマンド \( / \) / \\ / $$ 等
  （SHORT COMMAND）、特殊文字 \# / \$ / \% / \& / \_ / \{ / \} / \ 等（SPECIAL
  CHAR）、不正なタグ（不正位置まで ERROR、残りは継続解析）・閉じ区切りのない
  \verb（区切り文字を欠く行末の \verb と \verb* / \verb  は上流同様に Command
  のみ）・行末の単一 \ の構文エラー（SYNTAX ERROR）を
  色分けする。任意引数は Lexer::tokenize_line_with_lookahead（エディタの LexCache・
  Markdown プレビュー・印刷が利用）で上流 latexIsCmdOpt と同様に文書全体を先読みし、
  コマンド行末の直後から次行以降の [ を空白・*・空行越しに許し、] が複数行後でも
  継続する。先読み中に ] より前の特殊文字（# $ % & _ { } や %）や文書末までの未閉 [
  を見つけた場合は開始行の時点で任意引数とせず通常解析するため、継続行不成立時に
  開始行で出力済みの COMMAND OPTIONAL ARGUMENT を取り消す必要がない。
  tokenize_line_with_lookahead は先読みで参照した後続行数を
  LexState::latex_lookahead_span に記録し、LexCache は変更行に先読みが届いた行まで
  巻き戻して再レキシングする。行単位の tokenize_line（先読みなし）は従来どおり同一行で
  [ が開いて次行へ続く場合のみ latex_cmdopt で継続し、継続行で ] より前に特殊文字が
  見つかればその行から通常解析へ戻す。複数行状態は LexState の latex_math_mode /
  latex_block_comment / latex_verbatim_env / latex_cmdopt / latex_lookahead_span に持ち、
  reset_embedded_code_state でクリアする。
  TokenKind に TagOpening / TagClosing / MathInline / MathBlock / CommentBlock /
  VerbatimSegment / ShortCommand / SpecialChar / CommandOptionalArgument を追加し、
  Error の style_names() に SYNTAX ERROR を追加して latex の実スタイル名へ解決させる。
  残差: 上流の折りたたみ（fold）は本方針（「折りたたみ（fold）方針」参照）により
  共通インデント折りたたみ。先読みを渡さない行単位 tokenize_line を
  直接使う呼び出し（ベンチマーク・単体テスト等）では、コマンド行末越しの任意引数先読みと
  継続行不成立時の開始行ロールバックは行われない。
  \verb* は上流同様に verbatim として扱わない
- MATLAB: LexerKind::Matlab / tokenize_matlab を追加し、上流 LexMatlab に従い % 行コメント
  （COMMENT）、行頭（先頭非空白）で末尾が空白のみの %{ / %} によるネスト可能なブロック
  コメント（COMMENT、LexState::matlab_comment_depth）、'...' 単一引用符文字列（'' エスケープ、
  STRING）、"..." 二重引用符文字列（DOUBLE QUOTE STRING、TokenKind::DoubleQuoteString を追加）、
  識別子・数値・閉じ括弧直後の ' と .' の転置演算子（OPERATOR）、.* / ./ / .\ / .^ の
  要素演算子（OPERATOR）、!（!= は除く）から行末までのコマンド（COMMAND）、... 行継続
  （上流同様に先頭 . を OPERATOR、残りを COMMENT）、数値（NUMBER、上流の広い継続文字集合）、
  @ と \ を含む
  演算子、instre1 の大文字小文字区別キーワード（INSTRUCTION WORD）、識別子（IDENTIFIER）、
  括弧内の end（allow_end_op により NUMBER）、arguments ブロックと classdef の
  properties / methods / events を折り返しレベル・スコープ状態で判定する。複数行状態は
  LexState の matlab_comment_depth / matlab_allow_end_op / matlab_fold_level /
  matlab_expecting_arguments_block / matlab_in_arguments_scope /
  matlab_in_class_scope に保持し、reset_embedded_code_state でクリアする。
  未終端文字列は上流にエラー / STRING EOL スタイルが無いため行末まで文字列スタイルのまま
  行末で終了する。npp-ui::markdown_preview のフォールバック色にも DoubleQuoteString を追加。
  Octave モード: 上流 LexMatlab.cxx に lexer.matlab.octave プロパティは無く、別レクサー
  lmOctave（SCLEX_OCTAVE / ColouriseOctaveDoc）が ColouriseMatlabOctaveDoc を
  ismatlab=false で呼び出す形で提供される。本移植は Config::matlab_octave_mode（既定 false =
  従来の MATLAB、config.json / config.xml の GUIConfig name="MISC" matlabOctaveMode /
  設定 UI の settings.matlab_octave_mode で切替）が true のとき Lexer::matlab_octave を
  有効にし、上流の ismatlab=false 分岐を反映する: # もコメント文字（#{ / #} のネスト可能
  ブロックコメントを含み、% と # は開閉で混在可）、!（!= は除く）は COMMAND ではなく
  OPERATOR、二重引用符文字列は \ エスケープと行末 \ による次行への文字列継続
  （LexState::matlab_octave_string_continued）、function 後の arguments ブロック待ち
  無効化（arguments スコープも無効）。単一引用符文字列・転置・数値・演算子・... 行継続・
  classdef スコープ・折り返しレベル・括弧内 end は MATLAB と共通。
  残差: 上流の折りたたみ（fold）は本方針（「折りたたみ（fold）方針」参照）により
  共通インデント折りたたみ。Octave は独立言語ではなく matlab 言語の
  グローバル切替で、文書単位/レクサー別プロパティではなく、Octave 専用のキーワード表・
  スタイル表も持たない（instre1 は matlab の表を共用）。上流 line state の 8 ビット
  折り返しレベルは再現せず i32 で保持する
- Fortran: LexerKind::Fortran / tokenize_fortran を追加し、自由形式 fortran と
  固定形式 fortran77 を langs/mod.rs の KIND_OVERRIDES で割り当てる。上流 LexFortran
  に従い、! 行コメント（COMMENT）、!dec$ / !dir$ / !gcc$ / !ms$ / !$omp 等の
  コンパイラ指令（PREPROCESSOR、次文字 $ を含む）、最初の非空白が # の行
  （PREPROCESSOR）、単一引用符文字列（STRING）・二重引用符文字列（STRING2）と
  '' / "" の二重クォートエスケープ、未閉文字列（STRING EOL）、数値（NUMBER。
  先頭 . の小数、b'1010' / o'77' / z'ff' を含む）、大文字小文字無視の
  instre1 / instre2 / type1 キーワード（INSTRUCTION WORD / FUNCTION1 / FUNCTION2）、
  isoperator に合わせた演算子（OPERATOR）、. 英字で始まるドット演算子（OPERATOR2。
  閉じ . が無ければ行末まで）、識別子（IDENTIFIER。% で終了）、自由形式の行頭
  5 桁までの文ラベル（LABEL）と & 継続（CONTINUATION。& の後ろが空白のみなら
  行継続、空白後に ! なら & とコメント、それ以外は演算子）を色分けする。
  固定形式では列 1 の C / c / * と列 1〜6 の ! をコメント/指令、列 1〜5 の数字を
  LABEL、列 6 の非空白文字を CONTINUATION（文字列継続の再開は非 0 のみ）、列 7〜72 を
  コード、列 73 以降を COMMENT（列 73 が ! 指令なら PREPROCESSOR）とする。自由形式の
  継続中の空行・コメント行は継続状態を保持する。文字列内の ! は文字列内容であり、
  文字列の継続は行末 & の後ろが空白のみのときに限る。文字列は無閉なら STRING EOL とし、
  自由形式は行末 &、固定形式は
  列 6 継続マーカーで次行へ状態を持ち越す（LexState の fortran_continued_line /
  fortran_string、reset_embedded_code_state でクリア）。TokenKind に String2 /
  Operator2 / Continuation を追加し、style_names() を STRING2 / OPERATOR2 /
  CONTINUATION へ解決させ、npp-ui::markdown_preview のフォールバック色にも追加する。
  上流 _lexerID が f77 の固定形式は同梱スタイル表名 fortran77 へ解決するよう
  Language::lexer() を補正した。
  残差: 上流の折りたたみ（fold、コメント折りたたみを含む）は本方針（「折りたたみ
  （fold）方針」参照）により共通インデント折りたたみ。数値は上流の
  SCE_F_NUMBER 同様に符号付き指数 1.0e-3 を 1.0e / - / 3 に分割する。同梱 fortran 表に
  STRING EOL（styleID 5）が無いため未閉文字列は既定色へフォールバックする。上流 LexFortran は
  SCE_F_STRING1/SCE_F_STRING2 の未閉時に SCE_F_STRINGEOL を発行するが、同梱 stylers.model.xml
  （上流と sha256 一致）にも専用 WordsStyle が無く、上流 Notepad++ は未定義スタイルを
  GlobalStyles の Default Style に落とすため、移植側の既定色フォールバックは上流と同一の
  見た目になる（移植側の実装漏れではない）。
  固定形式の列 6 が空白のときの上流の空白 CONTINUATION スタイルは見えないため
  トークンを出さない。prevState の行をまたぐ古い文字列状態は引き継がず、直前行が
  未閉かつ現行が列 6 継続マーカーのときだけ文字列を継続する
- Lua: LexerKind::Lua / tokenize_lua を追加し、langs/mod.rs の KIND_OVERRIDES で
  lua を専用レクサーへ割り当てる（CL_LIKE_OVERRIDES からは除外）。上流 LexLua に
  従い、-- 行コメント（COMMENT LINE）、--[[...]] / --[=[...]=] のレベル対応
  長括弧ブロックコメント（COMMENT。LongDelimCheck 相当で = は最大 254）、
  --- で始まり空白行を挟んで続くドキュメントコメント（COMMENT DOC、
  LexState::lua_doc_comment）、[[...]] / [=[...]=] の長括弧文字列
  （LITERAL STRING、TokenKind::LiteralString を追加して style_names() を
  LITERAL STRING へ解決。LexState::in_long_bracket にレベル、in_block_comment で
  コメント/文字列を区別して複数行継続）、'...' / "..." の引用符文字列
  （CHARACTER / STRING、\" / \' / \\ エスケープスキップ、行末バックスラッシュの
  複数行継続、\z の空白・改行スキップ、LexState::in_string / lua_string_ws）、
  未閉文字列（STRING EOL）、16 進・小数・指数・16 進浮動小数の数値（NUMBER、
  上流の広い継続文字集合）、instre1 / instre2 / type1〜type6 と substyle1〜4 の
  キーワードクラス（INSTRUCTION WORD / FUNC1〜3 / USER KEYWORDS 1〜8）、
  上流同様のドット/コロン区切り識別子チェーン最長一致（string.byte は FUNC2、
  math.ab は FUNC1 + 識別子 .ab、後続セグメントが instre1 キーワードなら区切りの
  前で分割）、演算子（OPERATOR）、goto 直後のラベルと ::label::（LABEL。ラベルが
  instre1 キーワードなら KEYWORD、空白を含む :: label :: は空白を既定色にして
  各 LABEL を分離）、行頭 $ のプリプロセッサ（PREPROCESSOR）、行頭 #! の行コメントを
  色分けする。npp-ui::markdown_preview のフォールバック色にも LiteralString を追加。
  残差: 上流の折りたたみ（fold）は本方針（「折りたたみ（fold）方針」参照）により
  共通インデント折りたたみ。同梱 stylers.model.xml の lua 表に
  STRING EOL の WordsStyle が無いため未閉文字列は既定色へフォールバックする。上流 LexLua は
  SCE_LUA_STRINGEOL（styleID 12）を発行するが、同梱 stylers.model.xml（上流と sha256 一致）
  にも専用 WordsStyle が無く、上流 Notepad++ は未定義スタイルを GlobalStyles の Default Style に
  落とすため、移植側の既定色フォールバックは上流と同一の見た目になる（移植側の実装漏れではない）。
  #! は行単位トークナイザのため文書先頭以外の行頭でも行コメントとして扱う
  （上流は文書先頭のみ）
- Erlang: LexerKind::Erlang / tokenize_erlang を追加し、erlang を langs/mod.rs の
  KIND_OVERRIDES で割り当てる。上流 LexErlang に従い、% コメント（DEFAULT COMMENT）、
  %% 関数コメント（FUNCTION COMMENT）・%%% モジュールコメント（MODULE COMMENT）、
  type3 / type4 のドキュメントヘルパー/マクロ語（DOCUMENTATION HELPER IN COMMENT /
  DOCUMENTATION MACRO IN COMMENT）、"..." 文字列（STRING、連続バックスラッシュの
  偶数/奇数による終端判定）、$c / $\n / $\\ 等の文字（CHARACTER）、'...' 引用アトム
  （ATOM QUOTED）と @ を含む引用ノード名（NODE NAME QUOTED）、abc アトム（ATOM）、
  node@host ノード名（NODE NAME）、Var / _ 変数（VARIABLE）、?MACRO マクロ
  （MACRO）と ?'...' 引用マクロ（MACRO QUOTED）、#rec レコード（RECORD）と #'...'
  引用レコード（RECORD QUOTED）、数値（NUMBER、16#FF / 2#1010 / 36#Z の基数付き、
  小数、指数、符号付き数値。指数は上流 NUMERAL_EXPONENT の符号スキップを再現し、
  符号と直後の 1 桁を exponent_digits に数えないため 1.0e-3 は Error、1e-34 は
  Number）、instre1 の予約語（RESERVED WORDS）と instre2 の BIF
  （BUILT-IN FUNCTIONS）、type1 のプリプロセッサ（PREPROCESSOR）と type2 の
  モジュール属性（MODULE ATTRIBUTES）、foo( / foo/1 の関数名（FUNCTION NAME）、
  mod: のモジュール名（MODULE NAME）、演算子（OPERATORS、.* / ./ / .\ / .^ / .'
  のドット結合を含む。単独の + / - は上流同様に既定色、-word は type1/type2 に
  一致すれば Type/Type2、不一致なら既定色）を色分けする。%% / %%% コメントの
  @... 検出は上流の Forward によるスキップ（%%@author / %%%@author は検出せず、
  %%%%@author は検出）とドキュメント語終端の非英数字文字を次のトリガにしない
  走査を再現し、{@macro} は type4 一致時のみ } または行末までを Type4 とする。
  不正な基数・基数直後の不正桁・桁のない基数表記
  （2# 等）・不完全な指数・
  後にマクロ/レコードが続かない ? / # は Error（UNKNOWN: ERROR）にする。
  ATOM_UNQUOTED / NODE_NAME_UNQUOTED / ATOM_QUOTED / NODE_NAME_QUOTED の状態遷移は
  上流の異常系も再現する: @ を複数含むノード名（'a@b@c' や a@b@c の2個目の @ で
  手前を UNKNOWN/Error として切り離し、@ の後ろから再解析）と引用アトム
  （'a@b@c' は Error "'a@b" + Atom "c"、末尾の ' は新しい未閉引用として扱う）、
  ノード名の2個目の @ でモジュール名状態（MODULES）が残る場合は同じく ModuleName で
  切り離す、モジュール名直後の文字を上流同様に読み飛ばす（foo:bar@baz の NodeName、
  foo:@bar の Atom 全体など）、`foo: bar` のコロン+空白では行末まで Error
  （UNKNOWN）にし、LexState::erlang_unknown_carry を立てて後続行の非空行全体も
  Error（UNKNOWN）にする（上流は UNKNOWN のまま後続行にも残る。文書末尾の通知が
  ない行単位トークナイザでは state の再生成または reset まで継続する）。
  ATOM_UNQUOTED / NODE_NAME_UNQUOTED の語境界・関数名判定も
  上流と同じく現在セグメントで行う。
  複数行の文字列・引用アトム・引用マクロ・引用レコードは LexState::erlang_quote
  （ErlangQuoteState）で次行へ持ち越し、reset_embedded_code_state でクリアする。
  未閉の単一引用符リテラル（引用アトム・引用ノード名・引用マクロ・引用レコード）は
  上流同様に閉じるまで Error（UNKNOWN）で出力し、後続行で閉じた場合はその行を
  字句スタイル（AtomQuoted / NodeNameQuoted / MacroQuoted / RecordQuoted）で出力する。
  空行は状態を保ったままトークンを出さず、文末まで未閉なら Error と erlang_quote の
  持ち越しが続く。モジュール接頭辞直後の引用アトム（`foo:'...`）は未閉時に上流の
  MODULES（ModuleName）のままにする。`'a@b@c'` の2個目の @ の後ろに現れる `'` も
  新しい未閉引用として Error で出力し erlang_quote を持ち越す。二重引用符文字列は
  上流でも未閉のまま STRING として複数行にわたり継続する（UNKNOWN にはならない）。
  TokenKind に CommentFunction / CommentModule / Atom / AtomQuoted / Record /
  RecordQuoted / NodeName / NodeNameQuoted / FunctionName / MacroQuoted を追加し、
  style_names() を erlang の実スタイル名へ解決させる。Comment の style_names() 末尾に
  DEFAULT COMMENT、Error の末尾に UNKNOWN: ERROR を追加する。npp-ui::markdown_preview
  のフォールバック色にも新規トークンを追加する。
  残差: 上流の折りたたみ（fold）は本方針（「折りたたみ（fold）方針」参照）により
  共通インデント折りたたみ。後続行で閉じた未閉の単一引用符リテラルは、上流では
  閉じた時点で複数行トークン全体を字句スタイルへ ChangeState するが、行単位
  トークナイザはすでに出力した前行のトークンを遡って書き換えないため、閉じる前の行を
  Error、閉じた行以降を字句スタイルとする。
- VHDL: LexerKind::Vhdl / tokenize_vhdl を追加し、vhdl を langs/mod.rs の KIND_OVERRIDES
  で割り当てる。上流 LexVHDL に従い、-- 行コメント（COMMENT）、--! 行コメント
  （COMMENT LINE BANG）、/* ... */ ブロックコメント（COMMENT BLOCK）、"..." 文字列
  （STRING、"" エスケープ、未終端は STRING EOL で複数行へ持ち越さない）、'x' 文字
  リテラル（上流同様 STRING）、属性 '（tick は既定色で event 等は type1 の ATTRIBUTE、
  '('x') の曖昧 tick 判定を含む）、数値（NUMBER、16#FF# / 2#1010# 等の基数付き、
  小数、指数。上流同様に指数の符号で数値を分割し 1.0e-3 は NUMBER 1.0e / OPERATOR -
  / NUMBER 3）、大文字小文字無視の instre1（INSTRUCTION）/ instre2（STD OPERATOR）/
  type1（ATTRIBUTE）/ type2（STD FUNCTION）/ type3（STD PACKAGE）/ type4（STD TYPE）/
  type5（USER DEFINE）、識別子（IDENTIFIER、. で終了）、\...\ 拡張識別子（閉じ \ または
  行末まで IDENTIFIER）、演算子（OPERATOR、1 文字ずつ。<<...>> 外部名と ? は上流同様に
  演算子文字）を色分けする。/* ... */ は LexState::vhdl_block_comment で次行へ持ち越し、
  reset_embedded_code_state でクリアする。TokenKind に CommentLineBang を追加し、
  style_names() を COMMENT LINE BANG へ解決させる。npp-ui::markdown_preview の
  フォールバック色にも追加する。
  残差: 上流の折りたたみ（fold）は本方針（「折りたたみ（fold）方針」参照）により
  共通インデント折りたたみを使う（符号付き指数の数値・演算子・数値への分割と、
  ブロックコメント開始直後の /*/ で */ の重なりを認める挙動は上流を再現済み）。
- Tcl: LexerKind::Tcl / tokenize_tcl を追加し、tcl を langs/mod.rs の KIND_OVERRIDES で
  割り当てる。上流 LexTCL に従い、# コメント（COMMENT / COMMENT LINE、行頭 ## / #-
  の COMMENT BOX 継続、#~ の BLOCK COMMENT、末尾奇数バックスラッシュによる
  COMMENT LINE 継続、コメント行・コメントボックス・行中コメント内の \#<数値文字> で
  コメントに \# を残したまま数値文字以降を NUMBER にし数値列後は通常コードへ復帰する
  prevSlash 切替）、コマンド位置のキーワードクラス（instre1 → TCL KEYWORD、
  instre2 → TK KEYWORD、type1 → iTCL KEYWORD、type2 → TK COMMAND、{expand} /
  {::expand} の type3 → EXPAND、type4〜type7 → USER1〜USER4、先頭 : を除く ::set 相当）、"..."
  引用符文字列（IN QUOTE、バックスラッシュエスケープ、複数行継続、引用符内の
  [ / ] / $ は OPERATOR に分割）、{ } [ ] ( ) の演算子と ;（; は既定色）、
  $var / $arr(idx) 変数（SUBSTITUTION、添字内の ( ) , は OPERATOR でカンマ後の
  引用符などは通常解析へ復帰。上流の ( は ForwardSetState + Forward で直後の 1 文字を
  スキップし、( が行末のときは行末処理ごとスキップして SUBSTITUTION と subParen を
  次行へ引き継ぐ。\# 直後の数値文字による NUMBER 切替も再現）、${...} 波括弧置換
  （$ と { は OPERATOR、中身は SUB BRACE、複数行継続。直後が } の ${} は上流同様に
  } を SUB BRACE のまま閉じない）、数値（NUMBER、16進文字を含む上流の広い継続文字集合、
  -数字と空白/演算子後の #FF 形式）、先頭 - の修飾子（MODIFIER）、バックスラッシュ
  による次文字スキップ、演算子（OPERATOR）を色分けする。TokenKind に CommentBox /
  Substitution / SubBrace / Modifier / InQuote を追加し、style_names() を
  COMMENT BOX / SUBSTITUTION / SUB BRACE / MODIFIER / IN QUOTE へ解決させる。
  CommentBlock の style_names() に BLOCK COMMENT を追加する。npp-ui::markdown_preview
  のフォールバック色にも追加する。複数行状態は LexState の tcl_line_state
  （TclLineState: Default / OpenComment / OpenDoubleQuote / CommentBox）、
  tcl_sub_brace、tcl_command_expected、tcl_in_substitution、tcl_sub_paren に保持し、
  reset_embedded_code_state でクリアする。テスト: subParen の行またぎ・( 後の 1 文字
  スキップ・${}・\# 数値切替（コメント行・コメントボックス・行中コメントを含む）、
  引用符内キーワードが WORD IN QUOTE にならないことを含む。
  残差: 上流の折りたたみ（fold）は本方針（「折りたたみ（fold）方針」参照）により
  共通インデント折りたたみ。上流の WORD IN QUOTE は分類条件が状態を
  IDENTIFIER / MODIFIER に限定するため IN_QUOTE と一致せず到達しないため出力しない。
  {...} のネストは上流同様に折りたたみ専用で行をまたぐ状態としては保持
  しない（引用符・${...}・行末 ( の置換が行をまたぐ）
- Verilog: LexerKind::Verilog / tokenize_verilog を追加し、verilog を langs/mod.rs の
  KIND_OVERRIDES で割り当てる。上流 LexVerilog に従い、// 行コメント（COMMENT LINE）、
  //! バングコメント（VHDL と共通の COMMENT LINE BANG）、/* ... */ ブロックコメント
  （COMMENT、複数行継続）、"..." 文字列（STRING、\" / \' / \\ エスケープ）と
  未終端文字列（STRING EOL、上流同様に次行へ継続しない）、基数付き（8'hFF / 4'b1010 /
  'd10 / 32'sh_FF / ? 桁）・指数付き数値（NUMBER。上流 SCE_V_NUMBER 同様に
  IsAWordChar（英数字・_・'・$）か ? が続く限り NUMBER を継続し、. と符号付き指数の
  符号で終了する。3.14 は NUMBER 3 / NUMBER .14、1e-3 は NUMBER 1e / OPERATOR - /
  NUMBER 3）、instre1 キーワード
  （INSTRUCTION WORD）、instre2 の $display 等（KEYWORD フォールバック）と
  type1〜type4 クラス、識別子（IDENTIFIER、. で分割しドット直後の語はキーワード判定を
  抑止、\escaped は空白まで）、演算子（OPERATOR、1 文字ずつ）、バックチックの
  コンパイラ指令（`define / `ifdef 等を PREPROCESSOR、直後の空白も取り込む）、
  `protected〜`endprotected 区間（既定色）、複数行 (* ... *) 属性（Attribute）を色分けする。
  TokenKind::CommentLineBang は VHDL と共有し style_names() を COMMENT LINE BANG へ
  解決させる（npp-ui::markdown_preview のフォールバック色も共有）。
  keywords3〜keywords5 は上流ワードリスト順に type1 = wordlist 2 keywords3
  （TokenKind::Type、SCE_V_WORD3 相当。同梱表に WORD3 style が無く keywordClass="type1" の
  KEYWORD へフォールバック）、type2 = wordlist 3 keywords4（TokenKind::Type2、
  SCE_V_USER 相当。style_names() に USER を追加して USER style へ解決）、type3 = wordlist 4
  keywords5（コメント内の語だけを TokenKind::CommentDocKeyword に分割し、
  SCE_V_COMMENT_WORD 相当。COMMENT WORD style が無く COMMENT へフォールバック）として
  対応する。コード中の語は keywords / keywords2 / keywords3 / keywords4 の順に照合する。
  上流 LexVerilog の trackPreprocessor / updatePreprocessor 相当として、
  LexState::verilog_pp_state に条件コンパイルのネスト（ifdef / ifndef / elsif / else /
  endif、各レベルの選択済みフラグ）と define マクロ表（オブジェクト/関数ライクなマクロ、
  引数、本体）、undef / undefineall を保持し、非アクティブ区間のトークンは
  TokenKind::Inactive（INACTIVE、npp-ui::markdown_preview のフォールバック色にも追加）へ
  置き換える。アクティブな `define は行末 \ の継続行を LexState::verilog_pp_continuation
  でつなぎ、継続行の本体を値へ連結し、継続行中のバックチック語は新たな条件指令として扱わない。
  ifdef / ifndef / elsif / undef のオペランドはコメント（// / /*）より前の最初の
  空白区切り語を採る。レクサープロパティは Config::verilog_track_preprocessor /
  verilog_update_preprocessor（既定 true。従来の常時追跡を維持するため、上流 LexVerilog の
  既定 false と異なる）/ verilog_port_styling（既定 false）/ verilog_allupper_keywords
  （既定 false）として lexer::set_verilog_*、config.json、config.xml の MISC 属性
  verilogTrackPreprocessor / verilogUpdatePreprocessor / verilogPortStyling /
  verilogAllUpperKeywords、設定 UI の settings.verilog_* に配線する。追跡無効時は条件追跡と
  マクロ更新を行わず、更新無効時は条件追跡のみ初期定義で行う。ポートスタイリング有効時は
  上流 LineState の kwInput / kwOutput / kwInout / kwDot を TokenKind::PortInput /
  PortOutput / PortInout / PortConnect と LexState::verilog_port_style（VerilogPortStyle）で
  再現し、input / output / inout 宣言は ; または . まで持続する（同梱表に専用 WordsStyle が
  無いため INPUT / OUTPUT / INOUT は INSTRUCTION WORD、PORT CONNECT は IDENTIFIER へ
  フォールバック）。allupperkeywords 有効時は keywords4 と同じ Type2 / USER へ分類する。
  初期定義 wordlist 5（ppDefinitions）は既存プロジェクトの流儀に合わせて langs.model.xml の
  type4 クラスに置き、NAME（値 "1"）/ NAME=VALUE / NAME(args)=VALUE を初期マクロとして
  読み込む（同梱 Verilog モデルでは空）。複数行状態は LexState の in_block_comment /
  verilog_attribute / verilog_protected / verilog_after_dot / verilog_pp_state /
  verilog_pp_continuation / verilog_port_style に保持し、reset_embedded_code_state で
  クリアする。npp-ui::markdown_preview のフォールバック色にも PortInput / PortOutput /
  PortInout / PortConnect を追加する。
  残差: 上流の折りたたみ（fold）と折りたたみ用プロパティ（lexer.verilog.fold.preprocessor.else
  等）は本方針（「折りたたみ（fold）方針」参照）により言語別 fold パスを使わず
  共通インデント折りたたみ（プロパティは読み込まない）。同梱 verilog 表に STRING EOL / ATTRIBUTE / INACTIVE / INPUT / OUTPUT / INOUT /
  PORT CONNECT / COMMENT WORD の WordsStyle が無いため既存スタイルまたは既定色へ
  フォールバックする。上流の非アクティブは基本スタイルに activeFlag（0x40）を付ける方式だが、
  本移植は基本種別を失う単一の Inactive にまとめる。define は \ 継続行の本体を連結する
  （上流の GetRestOfLine は1行のみ）。属性は上流 LexVerilog では特別扱いされないが、
  本移植では複数行対応の Attribute としてトークン化する。属性開始は直前の非空白が @ の
  感度リスト @(*) と空の (*) を除外し、属性内文字列の *) では閉じない。演算子は上流同様に
  1 文字ずつトークン化する
- SQL: LexerKind::Sql / tokenize_sql を追加し、sql を langs/mod.rs の KIND_OVERRIDES で
  割り当て、CL_LIKE_OVERRIDES から sql を除外する。上流 LexSQL に従い、-- 行コメント
  （COMMENT LINE）、# 行コメント（常時有効の独自拡張 lexer.sql.numbersign.comment。
  上流は既定 false だが本移植は # から行末までを CommentLine として色分けする。上流の
  COMMENT LINE DOC は同梱 sql 表に無いため COMMENT LINE へフォールバック）、
  /* ... */ ブロックコメント（COMMENT、上流同様に非ネスト）、
  /** / /*! ドキュメントコメント（COMMENT DOC）と内部の Doxygen/PLDoc キーワード
  （@ または \ が空白/* の直後で次が空白以外なら CommentDocKeyword を開始し、
  IsADoxygenChar の文字列を切り出す。type1 と組み込み既定語彙の照合に成功し空白で
  終われば COMMENT DOC KEYWORD、未知語・非空白終端・*/ 衝突は COMMENT DOC KEYWORD ERROR。
  同梱 sql 表に COMMENT DOC KEYWORD / COMMENT DOC KEYWORD ERROR が無いため両方
  COMMENT DOC へフォールバックする。上流 PLDoc 語彙は同梱 langs.model.xml で空のため
  param / return 等の組み込み既定語彙を併用する）、
  SQL*Plus コマンド（type2 と組み込み既定語彙を Lexilla の ~ 省略記法
  InListAbbreviated と同じ規則で照合し SqlPlus。語頭が rem なら行末まで SQLPLUS COMMENT、
  pro なら行末まで SQLPLUS PROMPT。同梱 sql 表に専用スタイルが無いため SqlPlus は
  KEYWORD、SqlPlusPrompt は STRING、SqlPlusComment は COMMENT LINE へフォールバック。
  上流 SQL*Plus 語彙も同梱 langs.model.xml で空のため a~ppend / pro~mpt / rem~ark 等の
  組み込み既定語彙を併用する）、単一引用符文字列（STRING2、'' エスケープ、
  sql_backslash_escape 設定に従うバックスラッシュエスケープ、複数行）、二重引用符文字列
  （STRING、上流 SCE_SQL_STRING と同じ "" エスケープ・複数行）、バッククォート/角括弧の
  引用識別子（QuotedIdentifier、二重デリミタエスケープ・複数行。上流既定の
  lexer.sql.backticks.identifier は無効だが本移植では常に有効、角括弧は上流に無い拡張。
  同梱表に QUOTED IDENTIFIER / IDENTIFIER が無いため STRING へフォールバック）、
  Oracle q'...' クォート演算子（QOperator / Q OPERATOR、[ -> ] / ( -> ) / { -> } / < -> >
  と任意文字の閉じデリミタ、複数行）、ドル引用文字列（STRING、$$...$$ / $tag$...$tag$、
  複数行）、数値（NUMBER、整数・小数・指数・符号・先頭ドット。0x / 0b は上流拡張）、
  大文字小文字を無視した instre1 / instre2 / type1（ドキュメントコメント内のみ）/
  type2（SQL*Plus）/ type3 キーワード（Keyword -> KEYWORD、Keyword2 -> USER1、
  Type3 -> KEYWORD2）、ドット付き識別子（常時有効の独自拡張
  lexer.sql.allow.dotted.word。. を含む語を1トークンにしてキーワードクラスと照合する）、
  1 文字ずつの演算子（OPERATOR）を色分けする。複数行状態は LexState::sql_line_state
  （SqlLineState: Default / BlockComment / BlockCommentDoc / SingleQuote / DoubleQuote /
  Backtick / Bracket / QOperator(char) / DollarQuote(String)）に保持し、
  reset_embedded_code_state でクリアする。TokenKind に QOperator / SqlPlus /
  SqlPlusPrompt / SqlPlusComment / QuotedIdentifier / CommentDocKeywordError を
  追加し、style_names() を対応スタイルへ解決させる
  （npp-ui::markdown_preview のフォールバック色にも追加）。上流 LexSQL には @var / :var の
  変数ルールが無いため : は演算子、@ は既定色のまま（$ はドル引用文字列のみ）とする。
  残差: 上流の折りたたみ（fold）は本方針（「折りたたみ（fold）方針」参照）により
  共通インデント折りたたみ
- Pascal: LexerKind::Pascal / tokenize_pascal を追加し、langs/mod.rs の KIND_OVERRIDES
  で pascal に割り当てる。上流 LexPascal に従い大文字小文字無視の instre1 キーワード、
  // 行コメント、{ ... } / (* ... *) ブロックコメント（非ネスト）、{$...} / (*$...*)
  プリプロセッサ指令（PREPROCESSOR / PREPROCESSOR2）、'...' 文字列（'' エスケープ）と
  '''...''' 複数行文字列（閉じ引用符の行頭空白と奇数引用符数の上流規則を再現）、
  #65 / #$41 文字リテラル、$FF 16進・%1010 2進・10進/小数/指数数値、演算子、asm ... end、
  property / exports 文脈の smart highlighting（lexer.pascal.smart.highlighting 相当、
  既定 true。config.json の pascal_smart_highlighting / config.xml MISC の
  pascalSmartHighlighting / 設定 UI の settings.pascal_smart_highlighting から切替）を
  トークン化する。複数行状態は
  LexState::pascal_line_state（PascalLineState）と pascal_in_asm / pascal_in_property /
  pascal_in_export に保持し reset_embedded_code_state でクリアする。TokenKind に
  Preprocessor2 / HexNumber / MultiLineString / Asm を追加し style_names() と
  npp-ui::markdown_preview のフォールバック色へ反映する。
  残差: 上流の折りたたみは共通インデント方式。スマートハイライト有効時の
  プリプロセッサ指令はディレクティブ内キーワード別ではなく全体を単一トークンにする。
  %10 進表記は上流 LexPascal に無い拡張。複数行文字列は行単位処理のため開き ''' 直後の
  行末を改行ありとして扱い、終端引用符列の直後 1 文字は上流の Forward 直後のスキップに
  合わせて空スタイルにする。asm 内の空白はトークン化しない。同梱 pascal 表は styleID と
  WordsStyle 名が上流 LexPascal と一部ずれる（COMMENT2 / COMMENTLINE / STRING EOL 等）ため
  名前解決ベースで既存スタイルへフォールバックする
- Haskell: LexerKind::Haskell / tokenize_haskell を追加し、haskell を KIND_OVERRIDES へ
  登録して CL_LIKE_OVERRIDES から外す。上流 LexHaskell に従い -- 行コメント（直後の記号で
  演算子になる分岐を踏襲）、{- -} ネストブロックコメント（深さで COMMENT BLOCK /
  COMMENT BLOCK2 / COMMENT BLOCK3 を循環）、{-# ... #-} プラグマ、文字列 "..." と
  文字リテラル、MagicHash、行末 \ の複数行文字列継続、10進/16進/8進/2進（0b は本移植の
  拡張）数値、CAPITAL 識別子、MODULE 名、instre1 キーワード、Haskell 記号演算子、
  module/import の文脈スタイル、行頭 # の CPP 行と \ 継続をトークン化する。CPP 行は
  Haskell 専用の TokenKind::HaskellPreprocessor にし、同梱 haskell 表に PREPROCESSOR が
  無いときだけ COMMENT LINE へフォールバックさせる（他言語の Preprocessor へ
  COMMENT LINE を混ぜない）。複数行状態は LexState::haskell_line_state
  （HaskellLineState）と haskell_keyword_mode に保持し reset_embedded_code_state で
  クリアする（既存の in_block_comment / comment_depth / in_string も同期）。
  TokenKind と style_names() を追加し markdown_preview のフォールバック色へ反映する。
  残差: 折りたたみは共通インデント方式。lexer.haskell.allow.hash / allow.quotes /
  allow.questionmark / import.safe / cpp の 5 オプション（既定 on / on / off / on / on）は
  config.json（haskell_allow_hash / haskell_allow_quotes / haskell_allow_questionmark /
  haskell_import_safe / haskell_cpp）・config.xml MISC（haskellAllowHash /
  haskellAllowQuotes / haskellAllowQuestionmark / haskellImportSafe / haskellCpp）・
  設定 UI（settings.haskell_*）から切替する。styling.within.preprocessor は未配線で、
  preprocessor 行全体を 1 トークン化する（上流既定 false と同義）。Literate Haskell は未実装。
  CLASS / DATA / IMPORT / INSTANCE は上流 LexHaskell でも出力されないため使用しない。
  同梱 haskell 表に無い PRAGMA / PREPROCESSOR / RESERVED OPERATOR / STRING EOL は
  既存スタイルまたは既定色へフォールバックする。Unicode カテゴリ判定は Rust 標準の
  文字特性で近似する
- Caml: LexerKind::Caml / tokenize_caml を追加し、caml を KIND_OVERRIDES へ登録する。
  上流 LexCaml に従い instre1 の andalso 有無で OCaml / Standard ML を判定し、
  (* ... *) ネスト複数行コメント（深さで COMMENT / COMMENT LINE / COMMENT DOC /
  COMMENT LINE DOC）、OCaml の `Tag（TAGNAME）、#123 行番号（LINENUM）、文字リテラルと
  型変数 'a の区別、複数行文字列、SML の #"..." と \ ... \ 空白エスケープ、0b/0o/0x・
  小数・指数数値、instre1/instre2/type1 キーワード、演算子をトークン化する。複数行状態は
  LexState::caml_comment_depth / caml_in_string / caml_sml_white に保持し
  reset_embedded_code_state でクリアする。TokenKind に TagName / LineNum /
  CommentLineDoc を追加し style_names() と markdown_preview のフォールバック色へ反映する。
  残差: 折りたたみは共通インデント方式。lexer.caml.magic（@rc 魔法コメント）は既定 0 の
  ため未実装。同梱 caml 表に WHITE（styleID 10）が無いため SML の空白エスケープ区間は
  トークンを出さず、終端の \ は後続の外側リテラルトークンへ含める。4 段以上の
  ネストコメントは COMMENT LINE DOC にまとめ、上流の状態オーバーフロー癖は再現しない。
  COMMENT DOC / COMMENT LINE DOC は上流同様にネスト階層で割り当てる
  （意味的なドキュメントコメント判定ではない）
- CoffeeScript: LexerKind::CoffeeScript / tokenize_coffeescript を追加し、coffeescript を
  KIND_OVERRIDES へ登録する。上流 LexCoffeeScript に従い # 行コメント、### ... ###
  複数行ブロックコメント（バックスラッシュエスケープ）、"..." / '...' 文字列と複数行継続、
  """ / ''' ヒアドキュメント（上流同様に連続クォートのトグルとして処理）、#{ ... } 補間
  （ブレース数と外側状態を最大 5 段のスタックで保持）、文脈判定付き /.../flags 正規表現
  （setOKBeforeRE / followsKeyword / FollowsPostfixOperator、ASCII 小文字フラグのみ消費）、
  ///.../// 冗長正規表現と内部 # コメント、数値、@name インスタンス変数、instre1 /
  instre2 / type2 キーワードをトークン化する。複数行状態は LexState::coffeescript
  （CoffeeScriptState / CoffeeScriptLineState）に保持し reset_embedded_code_state で
  クリアする。TokenKind に VerboseRegex / VerboseRegexComment を追加し style_names() と
  markdown_preview のフォールバック色へ反映する。
  残差: 折りたたみは共通インデント方式。上流でも VERBATIM / STRINGRAW / PREPROCESSOR /
  COMMENT DOC 系は出力されない。ヒアドキュメント専用状態は持たず連続クォートのトグル、
  正規表現フラグは ASCII 小文字のみ、数値は上流 setWord の広い継続のため 1e-3 を
  1e / - / 3 に分割し 1.2.3 を単一数値にする
- Markdown ソースレクサー: LexerKind::Markdown / tokenize_markdown を上流 LexMarkdown.cxx を
  参考に独自拡張する（上流 Notepad++ の langs/stylers モデルに markdown が無いため、
  langs.model.xml への markdown 登録と色分けは本移植の独自拡張）。ATX 見出し
  （#〜######、行全体 Keyword）と直前が内容行の Setext 見出し下線（=== / ---、Keyword）、
  強調 * / _（Operator）、取り消し線 ~~...~~（MarkdownStrikeout）、インラインコード
  （String、同数バッククォートの閉じ判定）、フェンスコードブロック（``` / ~~~ の開始・
  終了・本文を MarkdownCodeBlock、言語情報を MarkdownFenceInfo、LexState::markdown_fence
  で複数行保持し、同数以上の閉じフェンスで終了）、引用 >（MarkdownQuote）、
  箇条書き/番号付きリスト（MarkdownUlistMarker / MarkdownOlistMarker、1. / 1) / #.）、
  水平線（MarkdownHrule）、リンク [text](url) / 画像 ![alt](src) / 参照リンク
  [text][ref]・[id]: url / 自動リンク <https://...>・<user@host>（MarkdownLink）、
  HTML コメント（複数行を LexState::markdown_html_comment で保持し Comment）と HTML タグ
  （Tag / TagEnd / Attribute / String / Char / Operator、<!DOCTYPE> 等は Directive。
  複数行にまたがる開きタグと引用符内の属性値は LexState::markdown_html_tag で保持し、
  引用符内の > では閉じない）、4 スペース/タブ（4 カラム展開）のインデントコードブロック
  （MarkdownCodeBlock、LexState::markdown_indented_code で継続行・内部空行を保持）、
  バックスラッシュエスケープ（MarkdownEscape）を色分けする。インデントコードブロックは
  CommonMark に合わせて段落を中断せず、LexState::markdown_block_state で追跡するブロック
  境界（文書先頭・空行・見出し・水平線・フェンス・コメントのみの行・引用内の空行 `>` など）
  かつ直前が段落でない場合に開始し、リストの内容インデント（LexState::markdown_list_indent /
  markdown_list_indent_stack、ネストしたリストはスタックで外側インデントと整合）を
  考慮してリスト継続行を誤判定しない。ブロック引用は共通パーサで行頭の `>` マーカー列を
  解析する（各 `>` の後に 0〜1 スペース/タブ、連続する `>` の間は最大 3 カラムの空白/タブ
  （4 カラムタブ停止）を許容し、入れ子の深さ・引用内容の開始位置とカラムを返す。カラムは
  マーカーごとに増分計算し、入れ子マーカーごとに行頭から再走査しない）。`>` の
  入れ子深さを LexState::markdown_quote_depth に保持し、引用内のリスト（`> - item` /
  `> 1. item` / `>   > - item` 等の入れ子引用内マーカー、ネストしたリスト・継続行）は引用
  内容の先頭からの相対カラムで LexState::markdown_quote_list_indent /
  markdown_quote_list_indent_stack に追跡し、引用内インデントコードは引用内リストの内容
  インデント + 4 カラムを要求する。引用内容のインデント幅は引用内容の開始カラムを基準に
  タブを 4 カラム停止で展開して計算し、引用内のフェンス・見出し・リスト・インデントコード・
  空行の判定へ反映する。引用の空行 `>` は
  引用・リスト・引用内コードの状態を保ったブロック境界として扱い、引用符のない空行または
  引用外に出る行で引用スコープの状態をクリアする。段落の遅延継続行は先行空白を 4 カラム
  タブ停止で展開したカラム幅が 3 以下で、かつ行がブロック開始（見出し・水平線・フェンス・
  リスト・Setext 下線）でない場合のみ引用を維持する（先頭タブを含む 4 カラム以上の空白は
  インデントコード扱いで引用を終了させない）。
  空白行は複数行 HTML タグ状態を閉じ、
  HTML コメントのみの行（単一行コメント・複数行コメント終端）は段落状態をリセットし
  （終端行でも `-->` の後に実テキストが続く行は内容行として扱う）、インデントコード
  行は Setext 見出しの前内容に数えない。引用内の見出し・Setext 下線・水平線も認識し、
  入れ子のブロック引用内のフェンスコード（`> ```lang` / `> ~~~` 等）は引用の入れ子深さと
  マーカーを考慮して開始・終了・本文を MarkdownCodeBlock / MarkdownFenceInfo で処理する。
  フェンス本文の各引用レベルは `>` を MarkdownQuote として分離し、残りをコードとして扱う
  （フェンスの深さを超える `>` はコード本文に含める）。引用の空行 `>` はフェンスを維持し、
  マーカーが不足する行や引用外に出る行は引用コンテナとともにフェンスを終了して通常行として
  再処理する。閉じフェンスは文字一致・開始以上の長さ・コンテナ/リスト内容列を基準に最大 3
  カラムのインデントを許容する。引用内リスト配下のフェンス（リスト内容列の 0〜3 カラム
  インデントおよびリストマーカー直後のフェンス）も認識する。上流 LexMarkdown.cxx 自体はインデントコードブロックと
  埋め込み HTML を対象外とするため、これらは本移植の独自拡張。複数行状態は LexState
  （markdown_fence / markdown_indented_code / markdown_html_tag / markdown_html_comment /
  markdown_prev_content / markdown_prev_paragraph / markdown_block_state /
  markdown_quote_depth / markdown_quote_list_indent / markdown_quote_list_indent_stack /
  markdown_list_indent / markdown_list_indent_stack）に保持し、reset_embedded_code_state で
  クリアする。stylers.model.xml に markdown の WordsStyle 表が
  無いため、TokenKind::style_names() は上流スタイル名候補（CODE BLOCK / BLOCK QUOTE /
  ULIST ITEM / OLIST ITEM / HRULE / LINK / STRIKEOUT 等）と既存名フォールバックを持ち、
  エディター・印刷 PDF・Markdown プレビューのコードフェンスで共通の内蔵フォールバック色
  （npp-ui::markdown_preview::fallback_token_color）で描画する（スタイル表の無い言語は
  エディターと印刷でも共通フォールバック色を使う）。上流 LexMarkdown に fold パスは無く（本方針参照）、折りたたみは共通のインデント
  方式のみ。専用の WordsStyle 表は追加しない
- 明示的背景色: WordsStyle.bgColor が同じレクサー表の DEFAULT 背景と異なるトークン
  （HTML/XML の ENTITY / VALUE / SGML COMMAND、CSS の UNKNOWN PSEUDOCLASS、
  Makefile の PREPROCESSOR、Ruby の DEF NAME、bash の PARAM / HERE Q 等）を
  エディターの TextRun.background_color で描画する。アクティブ行の上、検索・選択
  ハイライトの下に描き、IME 分割・折り返しでも保持する。ダークテーマでは背景を
  Oklab で L<=0.32 に暗くし、背景付きトークンの前景を L>=0.85 に上げてコントラスト比
  4.5 以上を保つ。印刷 PDF では printOption 0（画面色）のときだけ背景矩形を描画し
  （タブ展開・折り返し・フォームフィード・行番号ガターと整合。埋め込み本文フォントが
  ある場合は実測グリフ幅と ascent/descent に基づく）、
  1/2/3 は描画しない。printOption 3 の白背景では背景付きトークンにも通常の前景補正
  （adapt_syntax_color）を使う。Markdown プレビューのコードフェンスも
  TextRun.background_color に反映し、hypertext フェンスを html スタイル表へマップする
- Python: @decorator を DECORATOR（ドット区切りを検証、PEP 614 の任意式
  @foo[0] / @(a + b) / @factory() / @lambda ... は先頭の識別子チェーンまたは @ を
  Decorator にし、括弧内・バックスラッシュ継続行の @ は演算子。末尾ドットが不正な
  @foo. / @foo..bar は対象外）、class/def の名前を CLASS NAME / DEF NAME（builtin/soft
  keyword 名や行継続にも対応）、通常/三重引用符/f-string/raw 文字列を STRING /
  CHARACTER / TRIPLE / TRIPLE DOUBLE / F STRING / F CHARACTER / F TRIPLE /
  F TRIPLEDOUBLE へ振り分け、複数行継続でも f-string/三重引用符の状態を保持する
- JS/TS: バッククォートテンプレートリテラルを TemplateString として扱う
  （JavaScript は TEMPLATE LIT. (CLIENT)、TypeScript は同スタイル未定義のため
  STRING フォールバック。Markdown の js/jsx/mjs/cjs フェンスは javascript.js へ
  解決し、演算子は SYMBOLS スタイルを使う。Go/D の raw 文字列と Perl のバッククォートは
  STRING のまま。Ruby のバッククォート文字列、bash のバッククォート/$(...)、
  R のバッククォート識別子は Backtick（BACKTICKS））

残差（未実装）
- Lexilla の完全移植ではなく行単位トークナイザ。Perl の複数行 quote-like・2部構成
  リテラルのデリミタ間コメント・同一行の複数ヒアドキュメント・`__DATA__` / `__END__`
  データセクション・^D / ^Z によるデータセクション開始は対応済み（Shell には上流
  LexBash にもデータセクションが無い）だが、その他言語固有のトークン、
  その他の専用レクサー状態（YAML/JSON/TOML/Makefile/Batch/CMake/Properties・INI/PowerShell/Diff/VB/LaTeX/MATLAB/Fortran/Lua/Erlang/Tcl/VHDL/Verilog/SQL/Pascal/Haskell/Caml/CoffeeScript は対応済み）は未対応。
  Diff は同梱 stylers.model.xml に styles 7〜11 が無いため既存スタイルへフォールバックし、折りたたみは本方針の共通インデント方式。
  CMake は折りたたみが本方針の共通インデント方式（#[[...]] / #[=[...]=] は非ネスト・レベル一致の閉じ判定と複数行状態に対応済み）。
  VB は STRING EOL および keywords2〜4 の専用 WordsStyle を未対応とする（折りたたみは本方針の共通インデント方式）
  （同梱 vb モデルの instre2 / type1 / type2 は空で、語彙追加時は WORD へフォールバック）。
  LaTeX は折りたたみが本方針の共通インデント方式（コマンド行末越しの任意引数先読みと継続行不成立時の開始行ロールバックは tokenize_line_with_lookahead で対応済み、先読みなしの tokenize_line では未適用）。
  MATLAB の折りたたみは本方針の共通インデント方式で、Octave モードは matlab 言語のグローバル切替（Config::matlab_octave_mode）として上流 ColouriseOctaveDoc 相当の差分を実装済みだが、独立言語ではなく Octave 専用キーワード表・スタイル表は持たない。上流 line state の 8 ビット折り返しレベルは再現せず i32 で保持、未終端文字列は上流同様にエラー専用スタイルを持たない。
  Fortran は STRING EOL の専用 WordsStyle を未対応とする（折りたたみは本方針の共通インデント方式）。
  Lua は STRING EOL の専用 WordsStyle を未対応とする（折りたたみは本方針の共通インデント方式）。
  Erlang は折りたたみが本方針の共通インデント方式で、単独の + / -、符号付き指数、
  コメントの @... 検出、@ を複数含む引用アトム/ノード名の2個目 @ での切り離し、
  `foo: bar` の UNKNOWN 化と後続行への持ち越し（erlang_unknown_carry）、未閉の単一引用符
  リテラルの Error 保持と閉じた行での字句スタイル出力は上流の挙動を再現済み。
  残差は、後続行で閉じた未閉の単一引用符リテラルについて前行のトークンを遡って
  字句スタイルへ書き換えない点（上流は閉じた時点で複数行トークン全体を ChangeState）。
  VHDL の折りたたみは本方針の共通インデント方式（符号付き指数は上流同様に数値・演算子・数値へ分割）。
  Tcl は折りたたみが本方針の共通インデント方式で、上流で到達しない WORD IN QUOTE を出力しない。
  subParen は ( が行末のとき次行へ引き継ぐ（上流の ( 二重フォワードを再現）。
  コメント行内の \#<数値文字> 以降の NUMBER 切替も再現済み。波括弧 {...} 自体は
  行をまたぐ状態として保持しない。
  Verilog は折りたたみと折りたたみ用プロパティを本方針の共通インデント方式とし（プロパティは読み込まない）、STRING EOL / ATTRIBUTE /
  INACTIVE / INPUT / OUTPUT / INOUT / PORT CONNECT / COMMENT WORD の専用 WordsStyle が
  同梱表に無いため既存スタイルまたは既定色へフォールバックする。プリプロセッサ追跡・更新の
  既定値は従来動作維持のため上流 LexVerilog の false と異なり true。define は \ 継続行の
  本体を連結する（上流は1行のみ）。数値は上流同様に . と符号付き指数の符号で NUMBER を
  終了する（3.14 は 3 / .14、1e-3 は 1e / - / 3）。
  SQL は折りたたみ（fold）が本方針の共通インデント方式（SQL*Plus キーワード、Doxygen コメント内キーワード、
  # コメント、ドット付き識別子は対応済み。# コメントとドット付き識別子は上流オプションを
  常時有効にした独自拡張、専用 WordsStyle が同梱 sql 表に無い SQLPLUS / COMMENT DOC
  KEYWORD / QUOTED IDENTIFIER 等は組み込み語彙と既存スタイルへのフォールバックで色分けする）。
  Pascal は折りたたみが本方針の共通インデント方式で、smart highlighting
  （lexer.pascal.smart.highlighting 相当、既定 ON）は config.json の
  pascal_smart_highlighting / config.xml MISC の pascalSmartHighlighting /
  設定 UI の settings.pascal_smart_highlighting から切り替えられる。有効時も
  プリプロセッサ指令は内部を分割しない。Haskell は
  折りたたみが共通インデント方式で、lexer.haskell.allow.hash / allow.quotes /
  allow.questionmark / import.safe / cpp の 5 オプションを Config/UI から切り替えられる
  （config.json の haskell_allow_hash / haskell_allow_quotes / haskell_allow_questionmark /
  haskell_import_safe / haskell_cpp、config.xml MISC の haskellAllowHash / haskellAllowQuotes /
  haskellAllowQuestionmark / haskellImportSafe / haskellCpp、設定 UI の settings.haskell_*。
  既定は上流と同じ on / on / off / on / on。styling.within.preprocessor は未配線）。
  Caml は折りたたみが共通インデント方式で、lexer.caml.magic は未実装、SML 空白エスケープは
  WHITE スタイルが無いため区間を空けて終端 \ を外側リテラルへ含める。CoffeeScript は折りたたみが共通インデント方式で、
  ヒアドキュメントは連続クォートのトグルとして扱う。
  Markdown は独自拡張のソースレクサーで、同梱モデルに専用 WordsStyle 表が無いため内蔵
  フォールバック色で色分けする。インデントコードブロックと複数行 HTML タグは上流
  LexMarkdown.cxx が対象外のため本移植の独自拡張として実装する。上流 LexMarkdown に
  fold パスは無いため fold 残差は無く、折りたたみは本方針の共通インデント方式を使う。
- 印刷 PDF の背景矩形・折り返し・行送りは埋め込み TrueType 本文フォントがある
  場合は実測グリフ幅・フォントメトリクス（ascent/descent + hhea の lineGap、
  OS/2 v4+ の USE_TYPO_METRICS 時は sTypoLineGap、負値 0・1em 上限）・空白境界
  優先（語が 1 行幅を超える場合は文字単位の強制分割）基準。未収録グリフと
  CJK Type0 等のフォールバック本文は、標準 Type1（Latin-1）の AFM 幅 →
  CJK Type0 の決定的な幅クラス（ASCII/Latin-1 は Times-Roman AFM の比例幅で
  アクセント付きラテン文字は基底文字の幅、その他の Latin-1 記号は 0.5em、
  Latin Extended-A/B は 0.6em、CJK/Hangul/かな全角は 1em、半角カナは 0.5em、
  結合文字・書式制御・異体字セレクタは 0、その他非 ASCII は 1em、0..=1000 クランプ）
  で折り返し、行送りは読み取り可能な設定フォントの SFNT メトリクス
  （ascent/descent/lineGap、負値は 0・lineGap は 1em 上限、ascent/descent が
  両方 0 以下なら採用しない）または Type0 標準メトリクス（ascent 0.88em /
  descent 0.12em / line gap 0.2em）を使う。残差は実際の Type0 フォント個別
  グリフ幅ではなく決定的な近似幅であることと、SFNT メトリクスを読めないフォントでは
  行送りが Type0 標準メトリクスになること。Markdown プレビューは
  コードフェンスの背景色反映までで、通常テキストはトークン背景色を描画しない。
```

## 折りたたみ（fold）方針（照合済み: 2026-12-31）

```text
決定: Lexilla の言語別 fold パス・fold プロパティは移植せず、全言語共通の
インデントベース折りたたみを維持する（意図的な独自差分）。個別言語の「fold 未対応」
という残差表記は本方針を参照する形へ整理する。Markdown は上流 LexMarkdown に
fold パスが無い（LexMarkdown.cxx:622 のファクトリ登録、DefaultLexer::Fold は
DefaultLexer.cxx:82 で no-op）ため、そもそも fold 残差ではない。
根拠（上流）:
- 上流はレクサーごとの fold 処理（多くの Lexilla レクサーは colourise とは別の
  Fold パス、Tcl は Colourise 内）で行ごとの Scintilla fold level
  （SC_FOLDLEVELBASE / HEADERFLAG / WHITEFLAG 等）を SetLevel し、Notepad++ の
  setLexer が fold=1 / fold.compact=0 / fold.comment=1 を既定設定する
  （ScintillaEditView.cpp:1597-1599）。レクサーごとに fold.at.else /
  fold.preprocessor / lexer.verilog.fold.preprocessor.else / UDL の
  foldersInCode1Open 等の追加プロパティ・キーワードリストを持つ。
- 個別レクサーの Fold は字句とは独立した構造判定: Diff は COMMAND / HEADER /
  POSITION の行種別（LexDiff.cxx:182）、CMake は制御コマンド（LexCmake.cxx:381）、
  VB は IndentAmount（LexVB.cxx:365）、LaTeX は \begin / \end と section 系
  コマンド（LexLaTeX.cxx:514）、MATLAB はキーワード折り返し点と %{ / %}（LexMatlab.cxx:433）、
  Fortran は begin / end 系キーワードとコメント折りたたみ（LexFortran.cxx:467）、
  Lua は if / do / function / repeat / end / until・括弧・長文字列/コメント
  （LexLua.cxx:562）、Erlang は case / fun / if / query / receive / end・%{ / %}・括弧
  （LexErlang.cxx:534）、VHDL は予約語とコメント（LexVHDL.cxx:230）、Tcl は波括弧の
  ネストとコメント（LexTCL.cxx:51、Colourise 内で設定）、Verilog はプリプロセッサ・括弧・コメント
  （LexVerilog.cxx:796）、SQL は SELECT / IF / LOOP / BEGIN / END 等のキーワード・
  コメント・括弧・セミコロン（LexSQL.cxx:626）、UDL はフォルダー用キーワードリスト
  （LexUser.cxx:1393）でレベルを決める。TOML / Props / PowerShell / JSON 等にも
  同様の fold パスがある。
- 上流 Notepad++ 自身も VB / Python / CoffeeScript / Haskell / Nimrod / YAML を
  インデント基準レベルの対象にする（ScintillaEditView.cpp:2524-2535
  isFoldIndentationBased）。
- 本移植のレクサーは行単位トークナイザで fold level を出力せず、UI の
  compute_fold_regions が文書全体の行インデントから領域を算出する
  （crates/npp-ui/src/editor_view.rs:3030-3040, 5690-5729）。全言語・UDL 共通で
  同じ方式。MATLAB の LexState::matlab_fold_level は classdef / arguments の
  字句スコープ判定用で、エディタの折りたたみには使わない。
決定の理由:
- fold は色分けとは独立した上流の別パスで、レクサーごとの状態・プロパティ・
  キーワードリストを持つ。Scintilla の行レベル格納・インクリメンタル再計算・
  言語別 fold 状態を持たない本移植へ個別移植すると、変更範囲と保守対象が大きい。
- 現行のインデント方式は整形されたコードで全言語共通に機能し、可視行・折り返し・
  ガターのレイアウトとも既に整合する。言語ごとに「fold 未対応」と列挙すると
  全言語で共通折りたたみが動く実態と食い違うため、1 つの意図的差分として明記する。
現在の挙動・制約:
- compute_fold_regions は空白のみの行を無視し、非空白行 i の直後の非空白行が
  より深いインデントなら i を開始行、開始行より深いインデントの最終非空白行を
  終了行とする（入れ子はスタックで処理、終了行 > 開始行のみ領域化、O(n)）。
  インデントは先頭の空白/タブ文字数をそのまま数える（タブ幅展開なし）。
- 文書版（state.version()）単位でキャッシュし、折りたたみ改版 fold_rev を可視行
  キャッシュのキーに含める。折りたたみ状態は開始行の集合で保持し、隠す行は
  (start + 1)..=end。
- 行番号ガター表示中の左マーカー（folderMarkStyle: box / simple / arrow / circle / none、
  既定 box）をクリックで切替（none では非表示・無効）。Ctrl+Alt+F はキャレット行を含む最も
  内側の領域を切替（該当なしは何もしない）。Alt+0 は全領域を折りたたみ、
  Alt+Shift+0 は全展開。上流のレベル指定折りたたみ（Level 1..8 等）は無い。
- 折りたたみ状態は編集・プログラム変更・再読込でクリアされ、セッションにも
  保存しない（開き直すと全展開）。上流の折りたたみ状態復元には対応しない。
- lexer 統合なし: fold / fold.compact / fold.comment / fold.at.else /
  fold.preprocessor / lexer.verilog.fold.preprocessor.else / UDL の fold 設定は
  読み込まず、UDL のフォルダー/折りたたみ用キーワードリストも XML 上は保持するが
  解釈しない。文字列・コメント状態や構文木を使った折りたたみもしない。
- そのため Diff のファイル/ハンク、LaTeX の section/環境、SQL の BEGIN/END、
  Verilog の ifdef、MATLAB / Fortran / Lua / Erlang / VHDL / Tcl / CMake の
  キーワード・括弧・コメントブロックは上流の単位にならず、インデントだけを
  基準に領域ができたり欠けたりする。逆にインデントされたコメント・継続行が
  領域になり得る。
将来実装する場合の設計方針:
- 折りたたみレベルをトークンとは別契約として Lexer 側に追加する（例: 行ごとの
  折りたたみレベル/ヘッダーフラグ、または fold パスの結果）。LexCache の行状態と
  先読み依存を使って変更行以降を再計算できるようにし、UI 側は
  Lexer → 折りたたみ領域（Lexer 未対応言語は現行インデントへフォールバック）の
  順で解決する。
- 上流既定（fold=1 / fold.compact=0 / fold.comment=1）と必要な fold.* プロパティを
  設定可能にする。上流に fold パスの無い Markdown 等は現行インデントを維持する。
  段階導入は (1) レベル API とキャッシュ/UI 統合、(2) 高頻度言語の構造 fold、
  (3) UDL のフォルダーキーワード対応、(4) 折りたたみ状態のセッション保存を
  候補タスクとする。
- 検証は言語別の fold フィクスチャで上流の fold level と領域を比較し、編集・
  先読み依存・折り返し・隠し行のキャレット移動を回帰テストする。
```

## User Defined Language（UDL）（照合済み: 2026-12-31）

```text
実装内容
- `userDefineLang.xml`（複数 `<UserLang>` 可）と `udl/*.xml` を読み込み、拡張子一致で
  文書へキーワード（Keywords1〜8 をそれぞれ KEYWORDS1〜8 スタイルへ）・行/ブロックコメント・
  スタイル・大文字小文字無視・Operators1/Operators2（旧 `Operators` 含む最長一致）・
  Numbers（prefix1/2, extras1/2, suffix1/2, range, 旧名エイリアス, `<Global decimalSeparator>`
  のドット/カンマ/両方）・Delimiters（`00`〜`23` の 8 グループ、エスケープ、`((EOL))` 終端、
  複数行継続、`DELIMITERS1`〜`DELIMITERS8` スタイル）・`<Prefix KeywordsN="yes">` の
  キーワード前方一致を適用する（`npp-core::udl`、`Lexer::for_udl`、`LexerStyle::from_udl`、
  `TokenKind::Delimiter`）。`<Global forcePureLC>`（`0`=任意、`1`=行頭のみ、`2`=空白・タブ
  のみの後）を行コメント開始条件へ反映し、属性の有無と値を書き戻しでも保持する。
  `<Keywords>` の複数部キーワードは上流 XML の引用句（`"else if"`→`\v` 区切り＝空白/タブ/
  改行、`'else if'`→`\b` 区切り＝空白/タブのみ）のほか `\v`/`\b` エスケープと実 VT/BS 文字を
  解釈し、Keywords1〜8 の各スタイル（`KEYWORDS1`〜`KEYWORDS8`）として最長一致で同じ行内の
  区切りを跨いで認識する。大文字小文字無視、キーワード境界、`<Prefix>` と複数部の併用
  （一致後に続く空白区切り 1 語をキーワードへ含める）にも対応し、引用句・エスケープを含む
  元の XML テキストはモデルで保持してラウンドトリップし、Keywords2〜8 の編集フォームでも
  引用句を 1 トークンとして扱い、実 VT/BS は `\v`/`\b` へ正規化して表示・受理する。
  Delimiters は 8 グループ・エスケープ・`((EOL))` 終端・複数行状態
  （`LexState::udl_delimiter` / `LexState::udl_frames`）を解釈し、`<WordsStyle name="DELIMITERSn">`・
  `COMMENTS`・`LINE COMMENTS` の上流 `nesting` ビットマスクに従って、デリミタ/コメント内の
  入れ子デリミタ・ネストコメント・キーワード1〜8・Operators1/2・Numbers を再帰判定する
  （入れ子フレームは行をまたいで保持し、内側の終端で外側の状態へ戻る）。Numbers は上流
  LexUser の `IsNumber` 状態機械（prefix1/2・negativePrefix・extras1/2・suffix1/2・range・
  小数・指数・境界）を移植する。Numbers/Operators が未設定の UDL では従来互換の汎用処理
  （`scan_number` による `0xFF`/`0b101`/`1_000` 等、`is_operator` による演算子トークン、
  C 風 `"..."`/`'...'` の String/Char）へフォールバックする。残差は下記のとおり。
  読み込み順は `userDefineLang.xml` → `udl/*.xml`（ファイル名昇順）で、`by_extension` は先勝ち。
- Language メニュー「Define your language…」の独自 GPUI モーダルで、読み込み済み UDL の
  一覧・削除・新規作成に加え、一覧をクリックして選択した既存 UDL の編集保存に対応する。
  編集フォームは名前・拡張子・Keywords1〜8・行コメント・ブロックコメント開始/終了・
  大文字小文字無視に加え、Operators1/2、Numbers（prefix1/2・extras1/2・suffix1/2・
  range・decimalSeparator）、Delimiters、Prefix（Keywords1..8）を編集できる。
  Keywords2〜8 はクラスごとに空白区切りの単語で入力し、引用句 `"else if"` / `'else if'` は
  1 トークンとして複数部キーワードを保持し、実 VT/BS は `\v`/`\b` へ正規化して表示・受理する。
  WordsStyle `KEYWORDS2`〜`KEYWORDS8` と対応する。Operators/Numbers も空白区切りのトークン、Delimiters は
  `N: open | escape | close`
  を `;` で区切ったグループ（N=1..8、`EOL` で行末終了、`| ; "` や `+ ,` を含むトークンと
  `((` 始まりのトークンは二重引用符で引用し `""` で引用符をエスケープ、`((` 始まりや `))` を
  含むトークンを含め空白以外のトークンはすべて受理し、XML 保存時は `)` や `"` を含む
  候補グループ内トークンを `((...))` 内の二重引用符と `""` エスケープで往復、空白入りトークンは拒否、
  XML グループ内の引用解釈は空白を含まず `)` か `"` を含むトークンに限定し、それ以外の引用符に
  見える範囲（旧版が `["\"", "a\""]` を書いた `((" a"))` 等）は従来どおり空白区切りで解釈して
  空白入りトークンがフォーム検証へ漏れない、
  スロット内は従来どおり空白区切りトークンを別エントリとしつつ、`,` でエントリ区切り、
  `+` で同一エントリ内の代替候補を表現し、`EOL` は各エントリの所属を保ったまま
  保存・再解析できる。上流 XML の空 Delimiters エントリ（`00` のみ等）は `""` の
  明示的な空エントリとして往復し、フォームは先頭/末尾カンマを出力せず空プレースホルダだけの
  グループは省略する。未変更グループ判定では空プレースホルダのみのエントリを無視するため、
  空エントリを含む元 XML を未変更のまま保存すると元の `Delimiters` エントリを保持する）、Prefix は
  `Keywords1..Keywords8` の空白/カンマ区切り、
  decimalSeparator は `0=dot, 1=comma, 2=both`（`.`, `,`, `both` 等も受理）で入力し、
  各欄のプレースホルダとヘルプ、検証エラーバナーを表示する。空欄は既存の Keywords1 と
  同様にクリアとして扱い、不正値（Keywords2〜8 の重複単語・制御文字、Operators/Numbers
  の重複トークン・重複グループや Prefix クラス・範囲外のグループ番号や
  decimalSeparator・引用符未終端・空グループ・3 スロット超・空白を含むトークン等）は
  保存せずエラーにする（`UdlVocabularyForm::from_def` / `apply_to`、検証は原子的で
  失敗時に定義を変更しない）。フォームを変更せず保存した場合も元の Delimiters エントリと
  モデル化済みの値・未変更のキーワードクラスの原文/未モデル属性を保持し、Delimiters は
  グループ単位で未変更のグループの元 XML エントリ（候補グループ・エントリ別 EOL を含む）を
  保持するため、別グループを編集して保存しても未編集グループは正規化されない。選択中 UDL の
  他のキーワードクラスとスタイルは保持する。
- 保存先と衝突処理: 新規作成は `udl/<sanitized name>.xml`（同名 UDL が既にあれば
  `DuplicateName`、拡張子なしは `MissingExtension`）。既存 UDL の編集は
  `userDefineLang.xml` の定義なら同ファイル内で更新し、`udl/*.xml` の定義なら元のファイルを
  更新（名前変更時は `udl/<sanitized new name>.xml` へ移動。移動先に無関係なファイルが
  ある場合は `-2`, `-3` … の一意名を選び上書きしない）。同じ名前の重複定義が複数
  ソースにある場合は先頭ソースを残して他ソースから除去する。
- インポート: ファイルピッカーで選んだ XML を `UdlDef::parse_strict` で検証し、
  ルート `<NotepadPlus>`・整形式・`<UserLang>` 1 件以上・ルート前後の非空白テキストなし・
  属性の重複/未引用/書式エラーなし・各定義の名前と拡張子・
  ファイル内重複名・既インストール名との衝突をすべて検査してから、1 定義ずつ
  `udl/<sanitized name>.xml`（ファイル名衝突時は一意名）へ原子的に書き込み、全タブへ
  即時反映する。検証失敗時は何も書かない（全件 all-or-nothing）。
- エクスポート: 選択中 UDL を `<NotepadPlus>` XML（`UdlDef::to_xml`）として保存し、
  UI の保存ダイアログは保存先拡張子が無い場合 `.xml` を補完する。書き出し先はユーザーが
  選んだ `dest` パスをそのまま使う（自動サニタイズは行わず、ファイル名の無いパスは
  `UdlError::Io` で拒否する）。ダイアログの既定ファイル名は `export_file_name` が
  サニタイズした単一コンポーネントで、`../` 等を含む UDL 名でもディレクトリトラバーサルに
  ならない。
- コメント定義: `<KeywordLists><Keywords name="Comments">` に加え、旧配置の
  `<Settings><Keywords name="Comments">` も読み込んでモデルへ取り込み、書き戻し時は
  `<KeywordLists>` の正規位置へ 1 箇所だけ出力する（二重化しない）。canonical と legacy の
  優先判定は `<UserLang>` 定義ごとに行い、別定義の canonical コメントが後続定義の legacy を
  隠さない。複数の `00`/`01`/`02`/`03`/`04`
  マーカーは各トークンの原文を保持し、上流形式の `01`/`02` は `comment_line_continue` /
  `comment_line_close` と追加分の `comment_line_continue_extras` /
  `comment_line_close_extras` として全件モデル化し（全件取得・置換は
  `comment_line_continues()` / `comment_line_closes()` と
  `set_comment_line_continues()` / `set_comment_line_closes()`）、旧形式の `02`/`03` は
  ブロックコメント開始/終了として解釈する。モデル（`comment_line` /
  `comment_line_continue(_extras)` / `comment_line_close(_extras)` / `comment_start` /
  `comment_end`）の編集は `00`/`03`/`04` では各種類の最初の 1 件へ反映し残りは原文を
  維持、`01`/`02` は全マーカーを順序どおり反映する。`01`/`02` の先頭値が `None` の種類は
  同種マーカーを全件省略し（旧形式および上流形式以外の 01/04 等 Raw マーカーは保持）、
  再パースで復活させない。未解決の `&foo;` エンティティ参照は専用の内部表現で保持し、
  書き戻しで `&foo;` のまま出力する（`&amp;foo;` へ二重エスケープしない）。空にした
  キーワードクラスは未モデル属性と要素スロットも合わせて除去し、孤立した属性を残さない。
  元から空のキーワードクラスに空フォームを適用した場合は未変更として要素スロットと
  未モデル属性を保持する。
- 未モデル XML の保持: `UdlXmlExtras` が `<UserLang>` 全体の未知属性（`darkModeTheme`・
  `udlVersion` 等）、`<Settings>` の未知属性と `<Prefix>` 等の子要素、`<Global>` の未知属性、
  `<KeywordLists>` / `<Keywords name="Comments">` の未知属性と旧形式および上流形式以外の
  01/04 等の Raw コメントマーカー、未モデルの `<Keywords>`（フォルダー/折りたたみ用リスト等）、キーワードクラスと
  `<WordsStyle>` の未知属性、`<Styles>` / `<UserLang>` 直下の未知要素・コメントを保持する。
  Operators/Numbers/Delimiters と `<Prefix>` はモデル化し、XML から解釈してレクサー・
  スタイルへ反映する。`<UserLang>` 内は編集・リネーム・エクスポート/インポートで保持し、
  モデル化フィールドの編集（Operators1/2・Numbers 各リスト・Delimiters・decimalSeparator・
  Prefix フラグ）は書き戻しへ反映する。既存 `<KeywordLists>` のレイアウトを保持しつつ、
  解析後に追加されたモデル化リスト（Operators1/2・Numbers 各リスト・Delimiters）は値が
  非空ならレイアウトに未出力でも書き出す（既存の別名要素とは重複させない）。既知フィールド
  （Name/Ext/Keywords/Comments/大文字小文字/スタイル色/上記語彙）は編集値で更新する。
  モデル化した `<Keywords>`（Keywords1〜8・Operators/Numbers/Delimiters・コメント、旧配置
  `<Settings><Keywords name="Comments">` を含む）と `<WordsStyle>` の直下にある未知子要素
  （ネストした要素・テキスト・既知要素名と同名の子要素・複数要素の混在を含む）は生 XML と
  して保持し、キーワード/コメントマーカー/スタイル色などの編集・リネーム・インポート/
  エクスポート・保存後も元の相対順序で書き戻す。未変更判定は空白区切りのトークンで
  正規化して比較するため、元テキストに改行や連続空白があっても未編集なら元のレイアウトと
  未知子要素の相対順序を保持し、編集時は新しいモデル値を反映しつつ未知子要素の順序を
  維持する。
- UDL マネージャの入力フォームは上記のとおり Operators/Numbers/Delimiters/Prefix を
  編集できるが、上流 `UserDefineDialog` の各タブのような専用エディタ（Delimiters の
  8 グループを個別欄で編集する UI、Numbers の色分け・個別設定、プレビュー等）ではなく、
  簡潔なテキスト入力形式とヘルプ・検証エラーで代替する。Delimiters の 8 グループ以外の
  未モデルコード（24 以上）は保存時にそのまま保持する。
- Delimiters の入れ子は上流 `LexUser` の `nesting` ビットマスク
  （DELIMITERS1〜8=0x1〜0x80、COMMENTS=0x100、LINE COMMENTS=0x200、KEYWORDS1〜8=0x400〜0x20000、
  OPERATORS1/2=0x1000000/0x2000000、NUMBERS=0x4000000）を解釈し、入れ子デリミタ・
  ネストブロックコメント・行コメント・キーワード・演算子・数値を再帰判定する。上流同様に、
  デリミタ/コメント内の演算子・数値は検出・消費しても外側のデリミタ/コメントのスタイルを
  維持し、キーワード・入れ子デリミタ・入れ子コメントはそれぞれのトークン種別になる。
  `SubGroup` の `((EOL `))` のような複合グループはスロットごとのトークンと EOL フラグへ
  展開し、`((...))` の複数トークンも各スロットへ展開する。EOL は open/escape/close の全
  スロットで解釈し、open の EOL は行末を開き手として次行からデリミタ状態を継続、escape の
  EOL は次行先頭の 1 文字をスキップ、close の EOL は行末で閉じる。open/escape/close は XML
  エントリの出現番号ごとに対応付け、同じ open コードに複数エントリがある場合はそれぞれの
  番号の close/escape を使う（番号が不足する escape/close は先頭エントリへフォールバック）。
  open の選択は従来どおり最長一致（同長は先勝ち）。行末の重なりは上流の評価順に合わせ、
  同じ行末で escape と close がともに成立する場合は escape を優先し、close-at-EOL は最も内側
  のフレームだけを閉じて外側のフレームは次行へ残す。行末で open トークンが成立して同じ EOL
  で close-at-EOL が成立する場合はその行末で開閉を完了し、外側のフレームが残っていない
  場合は、行末の close トークンまたは close-at-EOL と同じ行末に open の EOL は発生
  させない（外側のフレームが残る場合は nesting マスクに従い許される EOL open を継続する）。escape の EOL スキップは次行が
  空行ならその空行の改行をスキップ文字として消費して同じ行末で再発火せず、連続空行では
  各空行の改行ごとに再評価し、1 文字だけの行ではスキップ後の行末で再発火する。入れ子に
  なったデリミタ・コメント内でも nesting マスクで許可されたデリミタの open EOL を次行へ
  継続する。以下は残差:
  - 行単位トークナイザのため改行文字自体はトークン化せず、行ごとの改行種別
    （LF/CRLF/CR）も受け取らない。そのため上流 LexUser が `\r\n`/`\n`/`\r` を文字列
    トークンとして `Forward(2+1)` 等でバイト単位に跨る CRLF 空行での再発火や、行末
    トークン自体が改行文字を含む場合の位置関係までは一致しない。また open の EOL は
    本移植の行末 open 近似であり、上流 LexUser のトークン照合順（トップレベルコードの
    改行直前では空白処理が先に走る）と完全一致するとは限らない。エントリ内の複数候補と
    エントリ別 EOL 所属は Delimiters フォームの `+`（候補）・`,`（エントリ区切り）拡張形式と
    グループ単位の未変更保持でラウンドトリップし、`))`・`)`・`"` を含むトークンや
    `((` 始まりの特殊トークンも XML `((...))` グループ内の二重引用符・`""` エスケープ表現で
    保存・再解析できる。旧版の無引用 `((" a"))` 形式は 2 トークンへ空白分割して
    互換解釈し、フォーム保存・再出力では新しい引用表現へ移行できる。
  - 入れ子対応はデリミタ・ブロックコメント・行コメント・キーワード・演算子・数値に限る。
    上流の折りたたみ用フォルダー（FOLDERS_*）ビットは保持のみで不使用。
  - 上流 `Comments` は 00/01/02（行 open/continue/close）と 03/04（ブロック open/close）の
    番号差を検出して解釈する。検出は「非空の 01」「空または EOL 相当の 02」「非空の 03/04
    組（02 も非空なら 03/04 が対向デリミタのときのみ上流とし、02/03 の旧形式対向デリミタや
    非対向 02/03+04 は旧形式）」を条件とし、既存の旧形式（00=行、02=ブロック開始、
    03=ブロック終了、04 等は Raw 保持）は維持する。そのため上流
    形式でも 01 が空・02 が通常文字列・03/04 が非空で 02/03 が既知の対に見える定義は旧形式
    として解釈されうる。01 の行継続（行末文字列一致）、02 の行内早期終了（行コメント中の
    一致位置で終了し後続を通常コードへ戻す）、02 の `((EOL))` 行末終了は複数マーカーを
    全件モデル化してレクサーへ適用する。`00# 01\ 02!` から `01` を消したような場合でも、
    出力トークンに上流信号（非空 `01`・空/eol `02`・`03`/`04` 対）が無ければ最初の非空
    `02` の前に bare `02` プレースホルダを補うため、保存→再解析で上流形式判定が崩れない。
    UDL マネージャの簡潔なコメント欄は行 open と
    ブロック開始/終了のみ編集し、01/02 マーカーは XML とモデル API
    （`comment_line_continue(_extras)` / `comment_line_close(_extras)`、
    `comment_line_continues()` / `comment_line_closes()`、各 setter）で保持・編集する
    （フォーム保存でも保持される）。行継続は行コメント直下の継続のみ対応し、継続行を
    またぐ入れ子フレームの復元は行わない。
  - 入れ子内のキーワード境界は既存の識別子ベース判定を共用し、上流の任意語・後方一致
    （記号を含む単語キーワードなど）の完全互換ではない。
  - 入れ子の演算子は OPERATORS1 ビットで Operators1 リスト、OPERATORS2 ビットで
    Operators2 リストを別々に判定する（上流 LexUser は Operators1 を forwards、Operators2 を
    bwNesting の後方キーワード扱いにする）が、どちらも検出時は外側のデリミタ/コメントの
    スタイルを維持する近似とし、上流の後方キーワード探索順・境界の細部までは再現しない。
  - Numbers は上流 `IsNumber` を移植した（prefix1/2、negativePrefix、prefix2+extras1、
    prefix1 直後の10進数字必須と extras/suffix 不許可、extras2 は suffix1 必須、suffix1/2、
    range 前後の制約、指数表記、先頭 `.`/`,` 小数、`fwEndVectors` 相当の先頭文字境界判定、
    末尾に未認識文字がある場合は数値にしない）。無効な小数区切り文字に当たった場合は
    上流同様に候補全体を数値とせず、レクサーのトークン境界（空白・演算子・コメント・
    デリミタ等）から再開する（例 comma 小数点で `3.5` は `3` も `5` も数値にならない）。
    境界判定は上流の先頭文字一致方式を踏襲するが、演算子・コメント各マーカー・全8グループの
    デリミタ終了文字を対象にする（上流の固定12ベクタはデリミタ終了1〜3のみ）。
- `fold`（`foldCompact`・`allowFoldOfComments`・フォルダー/折りたたみ用キーワードリスト）は
  保持のみでレクサー挙動へは反映しない（折りたたみは「折りたたみ（fold）方針」の共通
  インデント方式）。`<WordsStyle nesting>` 属性はレクサーへ反映しつつ、XML 書き戻しでも
  値を保持する（フォームからの編集対象にはしない）。`colorStyle` 等は保持のみ。
  複数部キーワードは `LexState::udl_multipart_pending` に途中状態を保持し、`\v`（`"..."` 句）
  区切りをまたぐ部分一致を次の行へ継続する（空行・行頭/行末の空白も区切りに含め、`\b`
  （`'...'` 句）は改行をまたがない。入れ子フレーム・Delimiters/Comments の状態は維持し、
  `reset_embedded_code_state` で途中状態をクリアする）。後続境界は上流 `fwEndVectors` に
  合わせ、空白（行末の改行相当を含む）または Operators1・コメント開始/継続/終了マーカー・
  デリミタ終了トークンに一致する場合だけ成立する（トークンは完全一致で近似し、未設定の
  記号や括弧は後続境界にならない）。`<Prefix>` の複数部キーワード後続語は、境界が空白の
  ときだけ空白（最後の区切りが `\v` なら改行も）を挟んで次の語を 1 語まで伸ばし、上流の
  forward トークン境界で止まる。残差: 行単位の逐次処理のため、前行で途中まで一致した
  複数部キーワードが次行で不成立になっても前行の途中トークンは戻せない（先読みロールバック
  なし）。`\b` と `<Prefix>` の改行またぎ、複数候補が同じ前置まで一致してクラスが異なる
  場合の途中行の種別は上流のリスト順・先読み解決までは再現せず、`\b` は同一行内の近似、
  異クラスは先行候補の種別を採用する。上流 `fwEndVectors` の Folders は未モデルのため対象外、
  Operators2 は forward 境界に含めない。
  `forcePureLC` はコード中および入れ子デリミタ/コメント内の行コメント開始条件へ反映する。
- モデル化された要素内の未知属性や未知要素はそのまま書き戻し、破壊的変更を避ける。
  ルート `<NotepadPlus>` の属性・XML 宣言/先頭コメント・ルート直下の外部要素
  （例: `<LexerType>`）・末尾は、ソースファイルのその場更新/削除/リネームで保持する
  （BOM 付き入力も読み込み・書き戻しで互換）。複数 `<UserLang>` を含む
  `userDefineLang.xml` では対象定義だけを置き換え、他定義の未モデル部分も保持する。
  エクスポート/インポートは各 UDL の `<UserLang>` 内（未モデル要素・属性・CDATA/エンティティ
  由来の文字列を含む）をラウンドトリップで保持する。外部のルート兄弟要素は単一 UDL の
  エクスポートには持ち込まない。
- 空の `udl/*.xml` は削除し、空の `userDefineLang.xml` はルート文書（外部要素があれば保持）を残す。
- テスト: `cargo test -p npp-core udl::` と `cargo test -p npp-core lexer::`（既存の解析・
  適用・削除・round-trip 回帰、編集保存、リネーム/名前衝突/ファイル衝突、
  `userDefineLang.xml` 内更新、インポート/エクスポート round-trip、不正 XML/拡張子なし/
  重複名拒否、トラバーサル防止、読み込み優先順位、未知要素/属性/コメントマーカー保持の
  編集保存、BOM・CDATA・エンティティのラウンドトリップ、複数定義とルート外部要素の保持、
  リネーム時の保持、Operators/Numbers/Delimiters/Prefix の読み込み・トークン化・スタイル
  解決・複数行デリミタ状態・編集保存ラウンドトリップ、Numbers の prefix1 直後
  extras/suffix 不許可と無効小数区切りでの候補全体不成立、`UdlVocabularyForm` の各入力形式の
  パース/保存/round-trip と不正値（重複・範囲外・未終端など）の原子的拒否、空欄クリア、
  Keywords2〜8 の読み込み・編集保存・空欄クリア・重複/制御文字拒否・未変更クラスの原文と
  属性保持・エクスポート/インポートのラウンドトリップ・KEYWORDS2〜8 スタイル解決、
  複数部キーワード（引用句・`\v`/`\b` エスケープ・実 VT/BS の解析とフォーム正規化、
  `UdlVocabularyForm::from_def`→`apply_to` ラウンドトリップ、明示 `\v`/`\b` クラスの
  フォーム編集・保存・XML ラウンドトリップ）とレクサーの最長一致・行をまたぐ `\v` 継続と入れ子フレーム維持・
  `reset_embedded_code_state` クリア・上流後続境界（空白/Operators1/コメント/デリミタ終了）・大文字小文字無視・
  Prefix 境界と次行語・クラス別
  スタイル解決、Delimiters の open エントリ番号ごとの close 対応・escape フォールバック・
  open/escape/close 各スロットの `((EOL ...))` と行をまたぐ open/escape 状態・空行/1文字行を挟む
  escape スキップ・行末 open/close の重なり、上流
  `Comments` の 03/04 番号・01 行継続・02 行内早期終了の解釈とラウンドトリップ、
  `forcePureLC` の 0/1/2 解釈・行コメント開始条件・XML ラウンドトリップ、
  PUA キーワード/コメントの公開アクセサ・フォーム・レクサー復号と保存/再読込の整合、
  未解決 `&foo;` と実在 PUA の getter/setter・フォーム経由の未変更/変更ラウンドトリップ、
  strict のコメント/PI/宣言・未モデル要素内・開始/終了タグ/属性名の制御文字拒否、
  既存 UDL キーワード/コメントの
  回帰、レガシー `<Settings><Keywords name="Comments">` の取り込みと正規配置への一本化解消、
  複数定義での canonical/legacy コメント分離、複数コメントマーカーの原文保持と 01/02
  全件リストの編集・保存ラウンドトリップ、モデル値 `None` のマーカー全消去と Raw マーカー保持、
  `01` を消した `02` 行クローズの bare `02` プレースホルダ保存→再パース、
  Delimiters のエントリ内候補・エントリ別 EOL のフォームラウンドトリップと未編集グループの
  原文保持、空 Delimiters エントリを含む XML の未変更 `apply_to` 原文保持と `""` 往復、
  未解決 `&foo;` 参照の保持、
  strict のルート前後テキスト/不正属性拒否、エクスポート先検証と既定ファイル名サニタイズ、
  空にしたキーワードクラスの未モデル属性除去、元から空のキーワードクラス保持、
  既存レイアウトへのモデル化リスト追加出力、モデル化した `<Keywords>` / コメント /
  `<WordsStyle>` 直下の未知子要素（ネスト・テキスト・既知要素名との混在・順序）の
  parse/to_xml・編集保存・インポート/エクスポート保持）。UI バインディング（ダイアログ表示・ファイル
  ピッカー・タブ反映）は既存の GPUI アプリ側で、ロジックを `npp-core` に切り出して単体
  テストしている。

残差（未実装）
- 上流 `UserDefineDialog` の全タブ（フォルダー/スタイル色設定・「Save As」複製・
  テーマ連動の darkModeTheme 等）は再現せず、独自 GPUI UI のサブセット
  （名前・拡張子・Keywords1〜8・コメント・大文字小文字無視・Operators1/2・Numbers 各リスト・
  decimalSeparator・Delimiters グループ・Prefix）。Delimiters/Numbers の入力は
  上流のタブ別エディタではなくテキスト形式。
- 未モデル XML（折りたたみ用キーワードリスト・`<WordsStyle nesting>`・`colorStyle` 等）は
  保持のみで、レクサーや UI へ反映する解釈は行わない（折りたたみは共通方針の
  インデント方式）。Operators/Numbers/Delimiters・
  `<Prefix>`・`forcePureLC`・複数部キーワードは XML から解釈してレクサー（とスタイル）へ
  反映し、UDL マネージャのフォームから編集して書き戻しへ反映するのは
  Operators/Numbers/Delimiters/Prefix と Keywords2〜8。Keywords2〜8 は未変更クラスの原文と
  属性を保持する。
- ルート直下の外部要素・XML 宣言/先頭コメントの保持はソースファイルのその場更新・削除・
  リネームに限り、単一 UDL のエクスポートや `udl/*.xml` への分割インポートでは
  `<NotepadPlus>` と `<UserLang>` のみを書き出す。
- インポートは上流のように `userDefineLang.xml` へ追記せず各 UDL を `udl/*.xml` へ
  分割保存する。上流の 20 言語上限や `<NotepadPlus>` 1 言語前提のダイアログ挙動は
  採用しない。ファイルピッカー/保存ダイアログの見た目は OS ネイティブ（rfd）依存。
```

## リモートファイル（FTP / FTPS / SFTP）（照合済み: 2026-12-31）

```text
実装内容
- View メニュー「Remote Files」の内蔵ブラウザで FTP（平文）、FTPS（明示的 TLS /
  暗黙的 TLS）と SFTP（SSH、パスワード認証 / 秘密鍵ファイル認証 /
  OpenSSH 証明書認証 / ssh-agent・Pageant 認証）を選択可能。クイック接続はプロトコル切替で
  既定ポート（FTP 21 / FTPS 明示 21 / FTPS 暗黙 990 / SFTP 22）を設定しつつ、
  カスタムポート、接続先ディレクトリ（remote_dir）、鍵ファイルパス、鍵パスフレーズ
  （マスク表示）、ssh-agent トグル、FTPS 用 CA 証明書 PEM パス（ca_cert_path）、
  FTPS 用クライアント証明書 PEM パス・クライアント秘密鍵（PEM/OpenSSH）パス・
  クライアント鍵パスフレーズ（マスク表示）、
  証明書検証を無効化するトグル（accept_invalid_certs、有効時は赤色の警告を表示）、
  FTP/FTPS データ転送モード（パッシブ（既定）/アクティブ）のトグルを入力できる。
  FTPS データ保護は PROT P（既定、暗号化データ）と PROT C（制御接続は TLS のまま
  データ接続は平文 TCP）を明示選択でき、PROT C 選択時は UI に警告を表示する。
  保存済みプロファイルを一覧から接続するときもプロファイルのプロトコルと
  データ保護をフォームへ反映するため、再起動後に PROT C プロファイルを
  直接接続しても警告が表示される。
  プロトコル切替時にカスタムポートは保持し、プロファイル一覧に
  プロトコル://ホスト:ポート を表示する。SFTP 選択時はデータ転送モードを
  パッシブ（既定）へ戻し、SFTP でアクティブモードを指定した場合は保存・接続前に拒否する
- 接続プロファイルは remote-connections.json（Unix は 0600 の原子的書き込み、
  Windows は設定ディレクトリの ACL に従う）に保存する。マスターパスワード未設定時は
  従来どおり接続の JSON 配列を平文で保存し、既存形式と完全な後方互換を維持する。
  リモートパネルのマスターパスワード欄（マスク入力）から設定・ロック解除・
  暗号化解除でき、設定時はパスワード・鍵パスフレーズ・クライアント鍵パスフレーズを
  含む接続一覧全体を PBKDF2-HMAC-SHA256（600,000 反復・16 バイトランダムソルト）で
  導出した 256 ビット鍵と AES-256-GCM（12 バイトナンス、ヘッダを AAD として認証）で
  暗号化し、format="notepadpp-rs-remote-connections-encrypted"・version=1・kdf・
  iterations・salt・cipher・nonce・ciphertext を持つバージョン付き JSON エンベロープへ
  保存する（秘密情報はファイルに平文で残らない）。既存の平文プロファイルは
  マスターパスワード設定中でも読み込め、設定直後または次回保存で暗号化へ移行する。
  暗号化済みストアはマスターパスワード未入力・誤り・改ざん・破損時に秘密情報を
  返さず明確なエラーにし、平文へ黙ってフォールバックしない（既存が暗号化済みのときの
  平文上書き保存も拒否）。平文保存は既存ファイルが存在しない/空/確実に平文 JSON 配列の
  場合のみ許可し、破損 JSON・非 UTF-8・切詰め暗号化・形式不明オブジェクト・読込不能は
  Err にしてファイルを変更しない。読込前にファイルサイズ上限（64 MiB）を確認し、
  エンベロープの iterations 上限は 2,000,000（保存値 600,000 は受理）として UI スレッドの
  長時間ブロックを抑える。保存時の暗号化判定と書き込みは `.remote-connections.json.lock`
  （`<store>` のファイル名先頭に `.` を付けた `<store file name>.lock`）の助言ロックで
  単一クリティカルセクションにし、UI の保存は直前に `remote-connections.json` を
  再読込して最新プロファイルへマージする（別プロセス/手動編集の更新を上書きしない）。
  読込失敗時はキャッシュを破棄して失敗フラグを立て、再読込が成功するまで保存を拒否する
  （空/古いキャッシュで既存プロファイルを上書きしない）。誤パスワードまたは改ざん・破損
  （WrongMasterPasswordOrCorrupted）時は保持中のマスターパスワードも破棄する。
  残差: ロックファイルを無視する外部エディタによる同時書き換えは助言ロックの範囲外で、
  UI の再読込とコア保存の間の競合は保証しない（保存時に平文ダウングレードは拒否する）。
  リモートパネルを閉じる（ボタン・背景クリック・メニュー切替）とマスターパスワードと
  マスク入力欄をクリアしてロックする。マスターパスワードはメモリのみに保持し（Drop で
  ゼロ化、Debug は *** にマスク）、暗号文・導出鍵・パスワードをエラー/Debug/ログに出さない。
  暗号化解除は正しいマスターパスワードを要求し、解除時のみ平文配列へ書き戻す。
  protocol/port/key_path/key_passphrase/use_ssh_agent/ca_cert_path/accept_invalid_certs/
  client_cert_path/client_key_path/client_key_passphrase/passive/data_protection
  が欠落した旧プロファイルは FTP/21・空の鍵パス・空のパスフレーズ・
  use_ssh_agent=false・空の CA パス・accept_invalid_certs=false・空のクライアント
  証明書/鍵/パスフレーズ・passive=true（パッシブ）・data_protection="private"
  （PROT P）として読む。
  壊れたエントリがあっても他のプロファイルは保持する。クイック接続の
  ポート/remote_dir 欄が空のときは同名既存プロファイル（同一プロトコル）の値を
  維持し、それ以外は既定値（ポート 21/990/22、/）を使う。鍵ファイル欄・鍵パスフレーズ欄
  と ssh-agent トグルは認証情報として扱い、空欄・オフなら常にパスワード認証
  （既存プロファイルの鍵パス・パスフレーズ・agent 指定は引き継がない）。
  パスフレーズは入力値を trim せずそのまま保持する。認証方法は鍵ファイルパス >
  ssh-agent トグル > パスワードの優先順位（両方指定時は鍵ファイルを優先）。
  不正なポート（1..=65535 外・数値以外）、不正な remote_dir、制御文字・
  長すぎる・末尾がディレクトリ区切りの鍵ファイルパス/CA 証明書パス/クライアント
  証明書パス/クライアント秘密鍵パス、FTP/FTPS（明示・暗黙）での鍵ファイル指定・
  鍵パスフレーズ指定・ssh-agent 有効、FTP/SFTP での
  ca_cert_path/accept_invalid_certs/client_cert_path/client_key_path/
  client_key_passphrase 指定は保存・接続前に拒否する。FTP/SFTP での PROT C
  （data_protection="clear"）指定も保存・接続前に拒否する。FTPS のクライアント証明書認証は
  証明書と秘密鍵の両方が必須で、片方のみ・パスフレーズのみ・制御文字を含むパス・
  ディレクトリ指定も拒否する。鍵ファイル・CA 証明書・クライアント証明書/秘密鍵の
  存在・読み込み可否は接続時に確認する（プロファイル一覧からの
  直接接続でも FTP/FTPS の鍵パス/パスフレーズ/agent 指定や TLS オプションの
  不正な組み合わせは接続 API が拒否する。暗黙的 TLS も TLS オプション検証の対象）
- FTPS は明示的 TLS（RFC 4217: 平文バナー → AUTH TLS → 制御接続 TLS ハンドシェイク →
  PBSZ 0 → 選択した PROT P/PROT C → USER/PASS を TLS 上で送信）と暗黙的 TLS
  （既定ポート 990: 接続直後に TLS ハンドシェイク → TLS 上のバナー → USER/PASS →
  PBSZ 0 → 選択した PROT P/PROT C を送信して応答を検証。AUTH TLS は送信しない）に対応する。
  データ保護はプロファイルの data_protection（"private"（既定・欠落時も private）= PROT P、
  "clear" = PROT C）とクイック接続 UI で選択でき、サーバーの PROT 応答は 200 を要求して
  拒否時は明確なエラーにする。PROT P はデータ接続（LIST/RETR/STOR）をすべて TLS で保護し、
  PROT C は制御接続を TLS のまま維持してデータ接続を平文 TCP で行う（UI に警告表示、
  暗黙的フォールバックはしない）。FTP/SFTP での PROT C は保存・接続前に拒否する。
  STOR の終了時は close_notify 送信と TCP 書き込み側の shutdown に続けて、TLS 1.3 の
  セッションチケットやサーバーの close_notify などの受信残留データを短時間タイムアウトで
  読み切ってからソケットを閉じる（Windows で未読データを残して閉じると TCP RST になり、
  サーバーが最終応答 226/426 を返す前にアップロードを中断するのを防ぐ）。
  プロトコル値は明示的 TLS が ftps/ftpes、暗黙的 TLS が ftpsi
  （ftps_implicit/ftps-implicit も読込可）。FTPS のクライアント証明書認証に対応し、
  プロファイルの client_cert_path（クライアント証明書チェーン PEM、複数証明書可・
  ~ 展開可）と client_key_path（秘密鍵 PEM/OpenSSH、~ 展開可）、必要なら
  client_key_passphrase（マスターパスワード未設定時は平文保存・設定時は暗号化保存、UI はマスク表示）を制御 TLS 接続と PROT P のデータ TLS 接続で
  提示する（秘密鍵 DER は `Zeroizing` バッファから平文コピーせず ring の鍵ローダへ渡し、
  証明書との一致検証後にクライアント証明書リゾルバへ登録する）。秘密鍵は PEM の PKCS#8（PRIVATE KEY /
  ENCRYPTED PRIVATE KEY）・PKCS#1 RSA（RSA PRIVATE KEY）・SEC1 EC（EC PRIVATE KEY）と
  OpenSSH 秘密鍵形式（OPENSSH PRIVATE KEY、暗号化版とパスフレーズを含む）に対応し、
  OpenSSH の RSA/Ed25519/ECDSA (P-256/P-384) 鍵は PKCS#8/SEC1 DER へ変換して提示する
  （DSA・ECDSA P-521 など rustls が扱えない鍵種別は明確なエラーで拒否）。暗号化鍵は
  SFTP 鍵と同じ既存 PEM/PKCS#8 復号（従来 PEM の Proc-Type/DEK-Info、PKCS#8 の
  PBES2/PBES1/PKCS#12）と OpenSSH 鍵の ssh-key 復号を再利用する。秘密鍵の不在・
  通常ファイル以外・読み込み失敗・不正 PEM/不正 OpenSSH・非対応鍵種別・パスフレーズ
  未指定/誤り・証明書と鍵の不一致・サーバー要求時にクライアント証明書未設定または
  サーバーに拒否された場合は区別した明確なエラーにし、秘密鍵の内容とクライアント鍵
  パスフレーズはエラー/ログ/Debug に含めない。
  平文 FTP と FTPS は同じ FtpSession 実装・同じ一覧/転送/削除/mkdir/rmdir・
  パス検証・タイムアウト（接続 15 秒・操作 30 秒）・応答行長 8 KiB/継続行 100 行・
  一覧 10 万行の上限とチャンク単位のストリーミングダウンロード（既定上限 4 GiB、`DownloadOptions` で変更・無制限可）を共有する。TLS は rustls 0.23
  （暗号バックエンド ring、TLS 1.2/1.3、std）を使用し、OpenSSL 等のシステム TLS
  ライブラリには依存しない
- FTP/FTPS のデータ接続モードはプロファイルの passive（真で既定のパッシブ）で切り替える。
  パッシブモードは従来どおり IPv4 で PASV（ホストは制御接続のピア IP を採用し、
  0.0.0.0 は制御 IP へフォールバック）、IPv6 制御接続では EPSV（229 応答の
  ポートのみ採用しホストは制御ピア IP）を使う。アクティブモードは制御接続の
  ローカル IP にポート 0 の待ち受けソケットをバインドし、IPv4 は PORT
  （RFC 959: h1,h2,h3,h4,p1,p2）、IPv6 は EPRT |2|addr|port|（RFC 2428）を送って
  200 応答を確認した後に転送コマンドを発行する。サーバーからのデータ接続は
  15 秒タイムアウトで非ブロッキング待ち受けし、制御接続のピア IP と一致しない
  接続は拒否する。accept したデータソケットは直ちにブロッキングへ戻す（Windows は
  accept したソケットに待ち受け側の非ブロッキング設定を継承するため、戻さないと
  データ転送や TLS ハンドシェイクが WouldBlock / os error 10035 で失敗する）。
  バインド失敗・PORT/EPRT 拒否・待ち受けタイムアウト・想定外ピア・
  データ接続失敗は区別したエラーにする。各転送（LIST/RETR/STOR）ごとに新しい
  待ち受けソケットと PORT/EPRT を用意する。FTPS（明示的・暗黙的）のアクティブモードでも
  選択したデータ保護（PROT P は TLS、PROT C は平文 TCP）を適用し、PROT P では
  TCP 接続の向きによらず TLS ハンドシェイクを FTP クライアント側から開始する（RFC 4217）。SFTP でのアクティブモード指定は
  保存・接続前に拒否する。パスワード等の秘密情報はアクティブモードのエラーや Debug
  出力にも含めない。アクティブモードはサーバーからクライアントの待ち受けポートへの
  到達性が必要で、NAT/ファイアウォール環境では追加設定なしに利用できない
  （パッシブモードは既定として維持）
- FTPS の証明書検証は既定で有効。信頼ストアは OS のネイティブルート
  （rustls-native-certs）と同梱の Mozilla ルート（webpki-roots）を併用し、
  プロファイルの ca_cert_path に PEM ファイル（複数証明書可・~ 展開可）を指定すると
  追加の信頼済み CA として読み込む。検証対象のホスト名と SNI はプロファイルの
  host を使い、DNS 名では SNI を送り、IP アドレスでは SNI を送らず IP SAN で
  照合する。自己署名/未知 CA（UnknownIssuer）・ホスト名不一致（NotValidForName）・
  期限切れ/未到来は区別した分かりやすいエラーにし、自己署名エラーには
  ca_cert_path 追加または accept_invalid_certs の注意を表示する。accept_invalid_certs=true
  は明示的な設定時のみ証明書チェーンとホスト名検証を無効化し（ハンドシェイク署名は
  引き続き検証）、UI 入力欄で警告を表示する。クライアント証明書認証もこの検証設定の
  まま動作し、カスタム CA と併用できる。パスワード・鍵パスフレーズ・クライアント鍵
  パスフレーズや秘密鍵の内容はエラー/ログに含めない（RemoteConnection/
  QuickConnectSettings の Debug でもマスク）
- 一覧・ディレクトリ移動（enter / up）・ストリーミングダウンロードしてタブで開く・アップロード・
  削除・mkdir/rmdir を FTP と SFTP の共通インターフェース（RemoteSession）で提供。
  リモートパス結合と .. 移動は FTP/SFTP で共通の POSIX ロジックを使う。パスは
  結合後も長さ・NUL/制御文字/バックスラッシュ/.. を検証し、一覧名は単一
  コンポーネントのみ許可する
- SFTP は Rust 実装の russh（暗号バックエンドは ring。AES CTR/GCM・SHA-1・DH・
  ECDSA/RSA 鍵に限定した最小フィーチャーで、ring のビルドに C コンパイラが必要）
  + russh-sftp + Tokio（rt/time/net）+ ssh-key の encryption フィーチャー +
  pkcs8 の encryption/sha1-insecure/3des フィーチャー等（鍵復号用。russh の
  key-encryption は PPK 用 argon2 ^0.6 が安定版で解決できないため有効にせず、
  ssh-key/encryption と pkcs8/encryption 系のみ追加して Cargo.lock に
  bcrypt-pbkdf・blowfish・pkcs5・scrypt・salsa20 を追加。RSA/ECDSA/Ed25519 の
  鍵材料変換のため rsa・ed25519-dalek・p256/p384/p521、従来 PEM/PBES1 復号のため
  aes・cbc・des・rc2・md-5・md2・sha1・rc4、PEM 解析のため base64・zeroize、ハッシュ化
  ホスト名の @cert-authority/@revoked 照合のため hmac を直接依存に追加）。
  専用シングルスレッドランタイムを
  セッション内に保持し、接続全体 60 秒（TCP+SSH 15 秒・認証 30 秒・チャネル/
  初期化 30 秒）・各操作 30 秒のタイムアウト付きで block_on する（完全非同期化は
  していない）。一覧は READDIR を逐次処理して 10 万件上限で打ち切り、アップロードは
  一時ファイル + posix-rename（未対応時 rename）で置換、ダウンロードは 32 KiB チャンクのストリーミングで一時ファイル（0600）へ書き原子的に置換する（既定上限 4 GiB、`DownloadOptions` で変更・無制限可、失敗時は一時ファイル削除。小さいファイル向けの `retrieve()` は 64 MiB 上限を維持）
- SFTP の公開鍵認証（鍵ファイル）: 鍵ファイルパス指定時は OpenSSH/PEM/PKCS#8
  秘密鍵（Ed25519/RSA/ECDSA P-256/P-384/P-521）を読み込み、鍵認証を優先して
  パスワードは送信しない。~ 展開対応。非暗号鍵は russh::keys::load_secret_key で
  読み込む。パスフレーズ付きの暗号化鍵は RemoteConnection::key_passphrase
  （serde default で空文字）を使い、OpenSSH 鍵は ssh-key の PrivateKey::decrypt、
  従来 PEM（Proc-Type: 4,ENCRYPTED / DEK-Info）は EVP_BytesToKey（MD5、IV 先頭
  8 バイトを salt）+ CBC（AES-128/192/256-CBC・DES-EDE3-CBC・DES-CBC・
  RC2-CBC・RC2-40-CBC・RC2-64-CBC）、PKCS#8 の ENCRYPTED PRIVATE KEY は
  pkcs8/pkcs5 の PBES2（PBKDF2 HMAC-SHA1/SHA-2・scrypt、AES-128/192/256-CBC・
  3DES-CBC）に加え、PBES1（PBKDF1 MD2/MD5/SHA-1、DES-CBC・RC2-CBC）と PKCS#12 PBE
  （SHA-1 KDF、3-key/2-key 3DES-CBC・128-bit/40-bit RC2-CBC・128-bit/40-bit RC4）で
  復号する。
  RC2 の effective key bits は OpenSSL 互換の既定に従い、従来 PEM の RC2-CBC は
  16 バイト鍵・128bit（RC2-40-CBC は 5 バイト鍵・40bit、RC2-64-CBC は 8 バイト鍵・
  64bit）、PBES1 の RC2-CBC は 8 バイト鍵・64bit（RFC 8018）、PKCS#12 は OID 名の
  128bit/40bit を使う（PEM の DEK-Info に effective key bits は明記されないため
  暗号名から OpenSSL 既定を適用）。PKCS#12 の RC4 は鍵導出（SHA-1 KDF、16/5 バイト鍵）
  のみで IV を使わず、ストリーム暗号として復号する。その他の未知アルゴリズムは
  明確なエラーで拒否する。
  鍵ファイルの不在・ディレクトリ指定・不正パス・読み込み失敗・パスフレーズ未指定・
  誤ったパスフレーズ・不正/非対応 PEM・非対応暗号方式は分かりやすいエラーで拒否し、
  パスワードと鍵パスフレーズはエラー/ログに含めない（RemoteConnection の Debug
  でも両方マスクする）。
  RSA 鍵は rsa-sha2（SHA-256/512）のみ許可し、レガシー ssh-rsa（SHA-1）しか
  提示されないサーバーは明示エラーで拒否する（非 RSA 鍵では server-sig-algs
  待ちを行わない。パスフレーズ付き RSA 鍵でも同じ方針）
- SFTP の SSH 証明書認証（ユーザー証明書）: 鍵ファイルパスが秘密鍵を指し、
  同じ場所に <key>-cert.pub がある場合はその OpenSSH ユーザー証明書を使って
  authenticate_openssh_cert で認証する（<key>-cert.pub 自体を鍵ファイルパスに
  指定した場合は -cert.pub を除いたパスの秘密鍵と組にする）。証明書は
  Certificate::from_openssh で解析し、ユーザー証明書（CertType::User）である
  ことと秘密鍵の公開鍵と一致することを接続前に検証する。一致しない証明書、
  ホスト証明書、壊れた証明書、証明書ファイル不在は秘密情報を含まない明確な
  エラーで拒否する。証明書ファイル名は OpenSSH 慣例の -cert.pub 形式のみ
  対応し、RSA 証明書も秘密鍵と同様に rsa-sha2 を強制する
- SFTP の公開鍵認証（ssh-agent）: 鍵ファイルパスが空で use_ssh_agent が true の
  とき、Unix は SSH_AUTH_SOCK のソケット、Windows は OpenSSH agent の名前付き
  パイプ（\\.\pipe\openssh-ssh-agent）へ接続し、接続と identity 取得をネットワーク
  接続前にまとめて行う。Unix はこの agent 接続全体を 15 秒でタイムアウトする。
  Windows は OpenSSH パイプの接続と identity 取得をそれぞれ 5 秒、Pageant の
  接続と identity 取得もそれぞれ 5 秒でタイムアウトし、OpenSSH パイプの接続失敗・
  タイムアウト（russh の ERROR_PIPE_BUSY 再試行ループでパイプが busy/ハングした
  場合を含む）・identity なし・取得失敗/タイムアウト時に PuTTY Pageant へ
  フォールバックする（タイムアウトを汎用の接続タイムアウトとして打ち切らず、
  OpenSSH agent の失敗詳細に含めて Pageant を試す。認証優先順位は鍵ファイル >
  ssh-agent > パスワードのままで、use_ssh_agent が Pageant も含む agent 認証を選ぶ）。
  Pageant は russh 0.67.1 の Windows 専用 pageant トランスポート
  （AgentClient::connect_pageant）を利用し、PuTTY 0.75 以降のユーザー別難読化
  名前付きパイプ \\.\pipe\pageant.<username>.<obfuscated-suffix> を先に試し、
  失敗時は旧方式の WM_COPYDATA（Pageant ウィンドウ + PageantRequest<cookie>
  共有メモリ）へフォールバックする（固定名 \\.\pipe\pageant は試さない）。
  Pageant のプロトコルは OpenSSH agent と同じ 4 バイト big-endian 長（長さ自身を
  含まない）のフレームで、SSH_AGENTC_REQUEST_IDENTITIES(11) に対する
  SSH_AGENT_IDENTITIES_ANSWER(12) の (公開鍵 blob, コメント) 一覧、
  SSH_AGENTC_SIGN_REQUEST(13) の (鍵 blob, 署名対象, flags) に対する
  SSH_AGENT_SIGN_RESPONSE(14) / SSH_AGENT_FAILURE(5) を扱う。Pageant 自体は
  RSA/DSA/ECDSA/Ed25519/Ed448 と証明書 identity を返し得るが、本ビルドの
  ssh-key/russh は Ed25519/RSA/ECDSA (P-256/P-384/P-521) と OpenSSH 証明書
  identity を扱い、未対応の identity blob は鍵エラーで拒否する。RSA 署名は
  rsa-sha2 を強制し、署名フラグは SHA-256=2 (SSH_AGENT_RSA_SHA2_256)、
  SHA-512=4 (SSH_AGENT_RSA_SHA2_512) を使い、レガシー ssh-rsa (SHA-1, flags=0)
  へフォールバックしない。サーバーがレガシー ssh-rsa のみを示す場合は RSA
  identity（証明書 identity を含む）をスキップする（非 RSA identity があれば試行）。
  agent の plain identity（Ed25519/RSA/ECDSA）と OpenSSH 証明書 identity
  （AgentIdentity::Certificate）を agent が返す順に試す（russh の
  authenticate_publickey_with / authenticate_certificate_with に agent を署名器
  として渡す）。SSH_AUTH_SOCK 未設定/空・ソケット不在・identity なし・署名失敗・
  認証拒否、Windows で OpenSSH agent と Pageant の両方が利用不能な場合は
  分かりやすいエラーで拒否し（両方失敗時は OpenSSH agent と Pageant それぞれの
  失敗詳細・タイムアウトを併記）、パスワードと鍵パスフレーズはエラー/ログに含めない。
  Windows の各ステップのタイムアウトと Pageant フォールバックの補助ロジックは
  Linux でも単体テスト済み。Pageant の実機・名前付きパイプ接続は未検証（モック
  agent によるプロトコル encode/decode と RSA flags は Linux でも単体テスト済み）
- ホスト鍵検証: ~/.ssh/known_hosts を OpenSSH 互換のパーサ（タブ・連続空白・
  ワイルドカード・否定・ブラケット付きポート・ハッシュ化ホスト名）で読み、
  通常鍵も @revoked/@cert-authority と同じパターン照合と鍵データ比較で照合して
  一致した鍵のみ許可する。ホスト名・パターンは ASCII 小文字化して照合し、
  ハッシュ化ホスト名も OpenSSH と同じく小文字化したホスト名で HMAC-SHA1 を計算する
  （大文字を含むホスト/パターンや @revoked/@cert-authority でも一致する）。OpenSSH と同様に、ホストに一致するエントリのいずれかが
  提示鍵と一致すれば（旧鍵のワイルドカードと現鍵の具体エントリが重なる場合や複数鍵の
  ローテーション時も）一致を優先して許可し、一致がなく同アルゴリズムの別鍵がある
  場合のみ変更された鍵として拒否する。@revoked は一致より優先する。変更された鍵・
  読み取り不能/破損した known_hosts・不明なマーカーや壊れた行は常に接続を拒否し、
  エラーに鍵種別・SHA256 フィンガープリント・known_hosts パスを表示する。@revoked エントリ
  （ハッシュ化ホスト名・ワイルドカード・否定・ブラケット付きポート指定に対応）に
  一致するホスト鍵は、既知ホスト一致や @cert-authority 検証より優先して拒否し、
  TOFU チャレンジを返さず known_hosts も変更しない。ホスト証明書では証明書の
  公開鍵と署名 CA 鍵の双方を @revoked と照合する。サーバーがホスト証明書を提示
  した場合は平文ホスト鍵の known_hosts 照合や TOFU へフォールバックせず、ホストに
  一致する @cert-authority エントリの CA 鍵（ハッシュ化ホスト名対応、HMAC-SHA1 は
  hmac クレート）による署名検証、有効期間 [valid_after, valid_before) の現在時刻
  照合、ホスト証明書種別（CertType::Host）、ホスト principal（空 principals は
  全ホスト有効、指定時はホスト名を ASCII 小文字化したうえで `*`/`?` ワイルドカード
  と大文字小文字を無視したパターン照合）、未知の critical options の拒否をすべて満たす
  場合のみ接続を許可する（ssh-key の Certificate::verify_signature と known_hosts
  パーサを使用）。CA 不一致・署名不正・期限切れ/未到来・principal 不一致・
  critical options 付き・非ホスト証明書・@cert-authority なしは鍵種別と
  フィンガープリントを含む明確なエラーで拒否し、known_hosts は変更しない。
  未知のホスト鍵は自動学習せず、UI の確認
  ダイアログで鍵種別・SHA256 フィンガープリント・known_hosts パスを提示し、
  ユーザーが明示的に承認した場合のみ known_hosts に追記して接続する（TOFU）。
  拒否・キャンセル・背景クリック・Esc では接続せず known_hosts を変更しない。
  追記は既存エントリを保持し末尾改行を補完、重複エントリを書かず、ファイルロック
  で同時追記を直列化し、新規 parent ディレクトリを Unix 0700・ファイルを 0600 で
  作成し、危険なホスト名・変更鍵・書き込み失敗時は接続しない。追記は平文ホスト名
  形式で、既存のハッシュ化エントリも保持・照合する。既定の自動接続 API
  （RemoteSession::connect / SftpSession::connect）は厳格検証のままで未知鍵を拒否
  する。レガシー ssh-rsa（SHA-1 署名）は preferred key から除外する
- ダウンロードは 32 KiB 単位のストリーミングで受信し、<config_dir>/remote-cache/
  （Unix 0700）内の一時ファイル（0600）へ書いて fsync 後の原子的置換で保存する。
  単一ファイル名検証・パストラバーサル拒否・シンボリックリンクへの上書き拒否・
  失敗時（上限超過/書き込みエラー）の一時ファイル削除を行い、UI もこの経路を使う。
  既定上限は 4 GiB（DownloadOptions で変更・無制限可）だが、無制限時やディスク
  残量不足は OS の書き込みエラーとして失敗し既存ファイルを変更しない（無制限は
  ディスク消費を自動制限しないため残量管理は利用者/OS 側）。retrieve() のメモリ
  返却 API は小さいファイル向けに 64 MiB 上限を維持する

制約・差分
- 上流のリモート機能は NppFTP プラグイン依存だが、本ポートは内蔵実装の独自簡略版。
  上流リポジトリ（照合時点 commit 1c7b23e）には NppFTP のソースが同梱されない
  （PowerEditor/src にも submodule にも無く、FunctionList テストデータに文字列が出るのみ）ため、
  挙動照合は NppFTP の仕様と RFC 4217 / OpenSSH 準拠に基づく。FTPS（明示 AUTH TLS / 暗黙 990）の
  制御・データ接続、PROT P/PROT C、パッシブ/アクティブ、サーバー証明書・ホスト名検証、カスタム CA、
  accept_invalid_certs、クライアント証明書認証、SFTP の known_hosts 検証・確認付き TOFU・@revoked・
  @cert-authority・ホスト証明書・ユーザー証明書はすべて実装済みで、cargo test -p npp-core remote::
  （131 件）と環境変数ゲートの crates/npp-core/tests/remote_live.rs（ignored 4 件）で検証している
- SFTP はパスワード・秘密鍵ファイル（OpenSSH/PEM/PKCS#8 とパスフレーズ付き
  暗号化鍵の復号を含む）・OpenSSH ユーザー証明書（-cert.pub 形式）・ssh-agent 認証
  （Windows は OpenSSH agent 優先で Pageant フォールバック、証明書 identity を含む）に
  対応。ホスト証明書は known_hosts の @cert-authority で
  検証し、@revoked の鍵（ホスト証明書の署名 CA 鍵を含む）は拒否する。不明なマーカー
  や壊れた known_hosts も拒否する。RC2/単 DES/PBES1（MD2/MD5/SHA-1）/
  PKCS#12 PBE（3DES/2DES/RC2/RC4）の暗号化鍵に対応済みで、その他の未知暗号は
  未対応。Windows の Pageant は OpenSSH agent のフォールバックとして実装済み
  （OpenSSH パイプ接続・identity 取得と Pageant 接続・identity 取得を各 5 秒で
  タイムアウトし、OpenSSH 側の busy/ハング/失敗時も Pageant を試す）だが
  実機・名前付きパイプ接続は未検証。ダウンロードはストリーミング対応（既定上限 4 GiB、`DownloadOptions` で変更・無制限可。`retrieve()` は 64 MiB 上限）
- FTPS は明示的 TLS と暗黙的 TLS（990）の制御/データ接続に対応し、既定で証明書と
  ホスト名を検証する（カスタム CA は ca_cert_path、検証無効は accept_invalid_certs
  のみ）。クライアント証明書認証（PEM 秘密鍵の PKCS#8/PKCS#1/SEC1 と暗号化 PEM/
  PKCS#8 復号、OpenSSH 秘密鍵の RSA/Ed25519/ECDSA P-256/P-384 と暗号化 OpenSSH 鍵の
  復号）に対応済み。FTP/FTPS のデータ接続は既定のパッシブ（IPv4 は PASV、IPv6 制御
  接続は EPSV）とアクティブ（IPv4 は PORT、IPv6 は EPRT |2|、FTPS の PROT P では
  データも TLS、PROT C では平文 TCP）をプロファイルの passive と UI から切り替えられる。SFTP でのアクティブ指定は
  保存・接続前に拒否する。データ保護は PROT P（既定）と PROT C（平文データ、UI 警告付き）を
  選択できる（上流 NppFTP は UTCP に SetDataSecure を持つが UI では FTPS 常に PROT P を
  使うため、PROT C の明示選択は本ポートの RFC 4217 準拠拡張）。証明書失効確認
  （CRL/OCSP）の対話的取得、DSA/ECDSA P-521 など rustls が扱えない OpenSSH 鍵種別は未対応。
  FTP は平文も引き続き選択できる。クラウドは設定の Cloud settings path のみで、
  Cloud Link 相当の同期は未実装
- 残差の切り分け: 移植側の実装漏れは確認されていない。外部制約として、rustls(ring) が扱えない
  鍵種別（DSA・ECDSA P-521 など）を TLS クライアント認証に使えないこと、証明書失効確認
  （CRL/OCSP）の対話的取得 API が rustls に無いこと（OCSP ステープリングの検証は可能でも
  取得はしない）がある。実機・実サーバーでしか確認できない項目は #115.006 の持ち越しとして、
  実 FTP/FTPS/SFTP サーバーでの統合テスト（remote_live.rs の ignored 雛形、環境変数
  NPP_REMOTE_TEST_<FTP|FTPS|FTPSI|SFTP>_HOST / _USER 等）、アクティブモードの
  NAT/ファイアウォール越え、Windows Pageant 実機・名前付きパイプ接続が残る
- テストはネットワーク不要の単体テスト、ローカルソケットのモック agent、ローカル
  モック FTP/FTPS サーバー（自己署名テスト証明書、明示的 TLS の AUTH TLS・PBSZ・
  PROT P・TLS データ接続、PROT C の制御 TLS・平文データ接続と PROT 応答検証/拒否、
  暗黙的 TLS の接続直後 TLS・ログイン後 PBSZ 0/PROT P・PROT C・TLS/平文データ接続と
  AUTH TLS/FEAT 不送出・PBSZ/PROT 応答拒否、独自 CA 検証成功、
  accept_invalid_certs、検証失敗/ホスト名不一致、
  AUTH TLS 拒否、クライアント証明書要求/検証（明示的/暗黙的 TLS の正常提示、OpenSSH
  秘密鍵の RSA/ECDSA/Ed25519 と暗号化 OpenSSH 鍵の復号、証明書なし/不受信の失敗、
  カスタム CA 併用、不在/不正 PEM/不正 OpenSSH/非対応鍵種別/不一致鍵/パスフレーズ
  未指定・誤り、暗号化 PKCS#8 と従来 PEM 鍵の復号、クライアント認証の FTP/SFTP 拒否、
  Debug マスク）、平文 FTP 回帰、STOR 書き込み失敗時の即時エラー・原因保持・
  データ接続クローズと制御セッション継続、ストリーミングダウンロード（チャンク境界・上限制御/
  上限超過時の一時ファイル削除と FTP 制御セッション同期・アクティブ/パッシブ・FTPS
  ストリーミング・シンボリックリンク拒否・キャッシュ 0700/0600・パス検証）、
  FTP/FTPS のパッシブ/アクティブ両モードの
  一覧・取得・保存・削除・mkdir/rmdir/cwd、PORT/EPRT 発行と PASV 不使用、
  PORT 拒否エラー、アクティブ待ち受けタイムアウト・想定外ピア拒否、
  PORT/EPRT コマンド生成と EPSV パース）で
  （プロトコル選択・既定ポート・プロファイル互換/保存・マスターパスワード暗号化の
  ラウンドトリップ/平文後方互換/誤パスワード・改ざん・未入力拒否/平文移行/
  暗号化解除/破損・非 UTF-8・切詰め暗号化・形式不明ストアの平文保存拒否/
  サイズ上限・iterations 上限・保存ロックの並行保存・0600 パーミッション/秘密情報非漏洩/
  Debug マスク・UI 保存マージ・閉じる時のマスターパスワードクリア・クイック接続の
  ポート/remote_dir/鍵パス/鍵パスフレーズ/agent 解決・プロトコル切替時のポート連動・
  TLS オプション検証・
  鍵パス検証・鍵ファイル読み込み（Ed25519/RSA/ECDSA、不在・ディレクトリ・不正内容、
  暗号化 OpenSSH 鍵・従来 PEM・PKCS#8 鍵（PBES2/PBES1/PKCS#12、DES-CBC・RC2(-40/-64)-CBC・
  PBES1 MD2/MD5/SHA-1 + DES/RC2・PKCS#12 3DES/2DES/RC2/RC4 含む）の復号成功・
  パスフレーズ未指定・誤パスフレーズ・不正/非対応 PEM/非対応 PKCS#8 アルゴリズム）・
  FTPS クライアント証明書認証のプロファイル互換/検証/復号（PEM/PKCS#8 と OpenSSH の
  RSA/ECDSA/Ed25519・暗号化 OpenSSH 鍵・非対応鍵種別）/モック接続・
  認証方法の優先順位・
  SSH_AUTH_SOCK 未設定/空・ソケット不在・モック agent の identity なし・
  bounded Windows agent step のタイムアウト/エラー変換と OpenSSH→Pageant フォール
  バック補助ロジック（プライマリタイムアウト時のフォールバック、両方失敗時の詳細併記）・
  モック Pageant agent の identity 回答（Ed25519/RSA/ECDSA）・署名要求フレームと
  RSA SHA2 flags（2=SHA-256/4=SHA-512）・FAILURE 応答・
  モック agent の証明書 identity 取得と RSA ポリシー分類・
  RSA ポリシー（レガシー SHA-1 を選ばない）・FTP/FTPS での鍵パス/パスフレーズ/agent 拒否・
  パスワード/パスフレーズ非漏洩・Debug マスク・暗黙的 TLS の CA 検証/検証失敗/
  SFTP 資格情報拒否・パス処理・FTP 一覧パース・
  SFTP 属性/時刻変換・known_hosts の一致/未知/変更（タブ・連続空白・ワイルドカード/
  否定・ブラケット付きポート・ハッシュ化ホスト名・マーカー付きエントリ非流用・
  行番号維持・重なりパターンで一致優先/一致なし同アルゴリズム変更/revoked 優先）・確認付き TOFU（鍵種別/SHA256
  フィンガープリント表示文字列、承認後の追記と再検証、拒否時不変、重複防止、
  変更鍵拒否、末尾改行補完、書き込み失敗時拒否、ハッシュ化エントリ保持、危険
  ホスト名拒否、Unix パーミッション）・known_hosts の @revoked 拒否（平文鍵・
  ハッシュ化ホスト名・ワイルドカード/否定/ポート指定・証明書鍵/CA 鍵の revoked・
  TOFU 不発と known_hosts 不変・不明マーカー拒否）・ユーザー証明書ファイルの読み込み/明示
  指定/暗号化鍵との併用/不一致・非ユーザー証明書・壊れた証明書の拒否・
  ホスト証明書の @cert-authority 検証（一致・ハッシュ化ホスト名・ワイルドカード/
  否定・ポート指定・未信頼 CA・平文鍵エントリ非流用・期限切れ・principal 不一致・
  principal ワイルドカード/大文字小文字・critical options・非ホスト証明書）・
  クライアント鍵 DER の zeroize・passive 欠落時の既定パッシブ・
  SFTP アクティブ拒否・クイック接続フォームのモード設定）。`cargo test -p npp-core remote::`
  で実行。実 FTP/FTPS/SFTP サーバー向けには環境変数ゲートの ignored 統合テスト雛形
  `crates/npp-core/tests/remote_live.rs` を追加した（接続・一覧・アップロード・
  `retrieve` と一時ファイルへの `download_to_file`・削除・パス検証。`NPP_REMOTE_TEST_
  <FTP|FTPS|FTPSI|SFTP>_HOST` と `_USER` を必須、`_PORT`/`_PASSWORD`/`_DIR`/`_PASSIVE`
  （FTP/FTPS/FTPSI、false で active モード）、FTPS の `_CA_CERT_PATH`/
  `_ACCEPT_INVALID_CERTS`/`_CLIENT_CERT_PATH`/`_CLIENT_KEY_PATH`/`_CLIENT_KEY_PASSPHRASE`/
  `_DATA_PROTECTION`、SFTP の `_KEY_PATH`/`_KEY_PASSPHRASE`/`_USE_SSH_AGENT` を環境変数
  からのみ読み、未設定なら `--ignored` 指定時も外部接続せずスキップ、秘密情報はログ・
  エラー・`Debug` に出さない。詳細は README のビルド節を参照）。通常の `cargo test` でも
  ゲート・既定値・設定エラー・秘密情報マスクの単体テストを実行する。実サーバーでの
  テスト実行およびアクティブモードの実サーバー/NAT 越え検証は未実施（Windows ビルドは
  CI で確認）。Windows の Pageant 実機・名前付きパイプ/WM_COPYDATA 接続は未検証
  （Linux 上のモック agent テストとタイムアウト/フォールバック補助ロジックの単体
  テストのみ）。FTPS クライアント認証での
  DSA/ECDSA P-521 など rustls が扱えない OpenSSH 鍵種別は未対応
```

## クリップボード（照合済み: 2026-12-31）

```text
上流 Notepad++ の仕様（~/src/notepad-plus-plus-upstream）
- コピー/カットはプレーンテキストのみ:
  NppCommands.cpp:495-540 が WM_CUT / WM_COPY / SCI_COPYALLOWLINE を実行し、
  リッチ形式（HTML/RTF）を生成するコピー処理は無い。
  矩形選択コピーの列フラグは Windows 専用の "MSDEVColumnSelect" 形式
  （ScintillaEditView.cpp:4913-4915、FindReplaceDlg.cpp:5418）。
- HTML/RTF 形式が使われるのは Paste Special の貼り付け側だけ:
  Notepad_plus.rc:597-605 に Paste HTML Content / Paste RTF Content /
  Copy Binary Content / Cut Binary Content / Paste Binary Content。
  NppCommands.cpp:895-917 が CF_HTML ("HTML Format") または
  CF_RTF ("Rich Text Format") を RegisterClipboardFormat で開き、
  取得した生データを SCI_REPLACESEL でそのままテキスト挿入する
  （HTML/RTF の解析・描画や、HTML/RTF 形式へのコピーはしない）。
  clipboardFormats.h:21-23 に CF_HTML / CF_RTF / CF_NPPTEXTLEN の定義。
- したがって「上流準拠のコピー」はプレーンテキストであり、移植版の通常
  コピー/カット/ペースト/クリップボード履歴（最大 30 件）もプレーンテキスト。

移植版の実装と GPUI 0.3.0 の制約
- crates/npp-ui/src/rich_clipboard.rs:
  エディタのコピー/カット時に、プレーンテキストを維持したまま
  GPUI の ClipboardString::metadata へ版付き JSON
  { version: 1, html, rtf } を載せる（ClipboardItem::new_string_with_json_metadata）。
  HTML は UTF-8 の <pre> 文書で、&, <, >, ", ' を実体参照（&amp; / &lt; / &gt; /
  &quot; / &#39;）へエスケープし、CRLF/CR は LF へ正規化、LF/タブはそのまま、
  その他の ASCII 制御文字は除去、非 ASCII はそのまま出力する。
  RTF は \rtf1 の等幅テキスト文書で、\, {, } をバックスラッシュエスケープし、
  CRLF/CR/LF/タブを \par / \tab へ、その他の ASCII 制御文字を除去、
  非 ASCII を UTF-16 の \uN? へ変換して生成する。
  256 KiB（RICH_METADATA_TEXT_LIMIT）ちょうどまではメタデータを付け、
  256 KiB 超の選択と空文字列はメタデータを付けずプレーンテキストのみ。
  clipboard history（app::CLIP_HISTORY）と貼り付けは従来どおり item.text() のみを使う。
  text_input のコピー/カットも従来どおりプレーンテキストのみ。
- GPUI 0.3.0 の ClipboardItem / ClipboardEntry / ClipboardString / metadata:
  gpui-0.3.0/src/platform.rs:3332-3520,3785-3845。
  entries は String / Image / ExternalPaths の列だが、metadata を持てるのは
  単一 String エントリ時のみで、metadata は公開 API では不透明な String。
- プラットフォーム実装が公開する形式（レジストリの gpui_platform_* 0.3.0）:
  - Windows (gpui_platform_windows-0.3.0/src/clipboard.rs:27-30,180-199):
    CF_UNICODETEXT と GPUI 専用の "GPUI internal metadata" /
    "GPUI internal text hash" のみ書き込む。ネイティブの
    "HTML Format" / "Rich Text Format" 形式は書き込まない。
  - Linux Wayland (gpui_platform_linux-0.3.0/src/linux/wayland/clipboard.rs:20-22,98-118、
    同 wayland/client.rs:1484-1508):
    外部へ提供する MIME は text/plain;charset=utf-8 / UTF8_STRING / text/plain と
    自プロセス識別の pid/<pid> のみ。metadata は自プロセスが所有者の間だけ
    保持され、外部アプリへは渡らない。
  - Linux X11 (gpui_platform_linux-0.3.0/src/linux/x11/client.rs:1849-1877、
    同 x11/clipboard.rs:1027-1073):
    set_text で UTF8_STRING 等のテキストのみ公開し、clipboard_item を
    自プロセス内キャッシュとして保持。metadata は他アプリから読めない。
  - macOS (gpui_platform_macos-0.3.0/src/pasteboard.rs:27,52-55,205-224):
    public.utf8-plain-text と GPUI 専用の "zed-metadata" 等の非公開型のみ。
- 結論: 外部アプリへ本当の HTML/RTF を渡すリッチコピーは GPUI 0.3.0 の
  公開 API では実現できない。現状のメタデータは GPUI 利用アプリ/自プロセス間の
  内部ペイロードであり、外部アプリにはプレーンテキストだけが見える。

残差
- 外部アプリ向けの HTML Format / Rich Text Format / text/html / text/rtf 公開は
  未対応（GPUI にプラットフォーム別クリップボード形式の API が無い）。
  GPUI やバックエンドへ形式別 API が追加された場合に置き換える。
- 上流の Paste Special（Paste HTML Content / Paste RTF Content、
  Copy/Cut/Paste Binary Content）と "MSDEVColumnSelect" 列フラグは未移植。
  これらも GPUI の公開 API では任意のネイティブクリップボード形式を
  読み書きできないため、現状はプレーンテキストのコピー/ペーストのみ。
```

## 意図的な独自差分

```text
- 折りたたみは全言語共通のインデントベース（Lexilla の言語別 fold パス・fold プロパティは
  移植しない。詳細は「折りたたみ（fold）方針」）
- ツールバーは設けない（上流のアイコンツールバーと Show Toolbar / ボタン表示設定は削除）
- GPUI モーダル + ドラフト + Apply/Cancel/Reset 方式（上流は即時反映）。Preferences は
  上流と同じ左カテゴリ一覧 + 右ページ構成だが、単一モーダル内のカテゴリ切替で実装する
- エディタフォントと構文テーマ選択を config.json で保持（`font_name` / `font_size` / `style_theme`、上流は stylers.xml と themes/*.xml）
- spell_check / log_level / Markdown プレビューは上流に対応なし
- 文書 ID はステータスバーに表示する。既定のタブ右クリックメニューは上流と同じく
  Doc ID 項目を含めないが、カスタム `tabContextMenu.xml` で
  `MenuItemName="Copy Document ID"` を指定した場合のみ移植版拡張として
  Copy Document ID を追加できる
- Markdown プレビューは独自機能で、画像は文書ディレクトリ配下のローカル
  ファイルと `data:` URI 画像（base64 / パーセントエンコード、MIME パラメータ
  許容、デコード後 8 MiB 上限、GPUI が扱える PNG/JPEG/GIF/WebP/SVG/BMP/TIFF/
  ICO/PNM。一時ファイルは作らずメモリから描画し、デコード結果は保持データ量
  16 MiB 上限（キー/URI/デコード済みバイトを計上）のメモリキャッシュで再利用する。
  SVG は既存の画像扱いでスクリプトを実行せず、
  フォールバック表示は URI 全文を出さず先頭 64 文字と文字数の短縮ラベルにする。
  未知 MIME・不正/空/過大データは代替表示）を
  表示する（`../`・絶対パスでの外参照と http/https 等のリモートは
  安全・プライバシー上表示しない）。ローカル画像・data URI 画像はクリックで
  モーダル拡大表示し再クリック・背景クリック・Esc で閉じる（文書切替・再読込・
  内容編集でリセット、リンク付き画像は文書内アンカーまたは安全な URL なら
  リンクを優先する）。文書内アンカーリンク（`[text](#heading)`）は外部ブラウザへ
  渡さず、GitHub 互換に近いスラッグ（小文字化・記号除去・空白→`-`、重複は
  `-1` / `-2`、URL エンコード対応）で該当見出しへプレビュー内をスクロールする。
  見出し末尾の明示 ID 属性 `{#id}` は表示テキストから属性部分を除き、正規化
  （`%XX` デコード・小文字化・空白→`-`、Unicode/記号保持）した明示 ID を自動スラッグ
  より優先してアンカーに使う。明示 ID は自動スラッグより先に予約するため衝突時は
  明示 ID が勝ち自動スラッグは `-1` 等へ退避、重複明示 ID は最初の見出しを採用して
  後続は自動スラッグへフォールバック、空 ID・制御文字・不正記法 `{#}` は無視する
  （引用・リスト内の見出しも対象、見出し先頭を可視領域上部へ寄せ、文書切替・
  再読込・プレビュー OFF/ON で位置と文書キーをリセット。同一文書内の編集による
  再レンダリングでは位置を保持）。
  `#` の無い相対リンクや `javascript:` / `file:` 等は開かず、http/https/mailto/ftp
  のみ OS で開く。拡大ビューアでは
  ドラッグでパン、ホイールでカーソル基準のズーム（Ctrl+= / Ctrl+- は中央基準、
  Ctrl+0 で等倍フィットへリセット）ができ、ドラッグとクリック閉じを区別する。
  数式は `latex-rust` の SVG（未対応構文はコード表示。インライン数式は
  見出し h1〜h6 の文字サイズに追従して SVG を生成し、サイズ別にキャッシュする）、
  `latex-rust` 2.1.1 が解析できないよく使う TeX/KaTeX 構文は描画前に前処理で
  正規化する。数式内の単純なマクロ定義（`\newcommand`/`\renewcommand`/
  `\providecommand`（`*` 付きを含む）の引数なし・`[n]` の必須引数・
  `[n][default]` の省略可能引数付き、`\def`/`\gdef`/`\edef`/`\xdef` の
  引数なし・`#1`〜`#9` 引数・区切り文字付き引数・`#1` より前の先頭区切り・
  制御記号（`\,`・`\{` 等）を含む区切り付き引数（`\edef`/`\xdef` は定義時に
  その時点で既知のマクロを既存の展開器・上限で本文へ展開してから保存し、
  未定義マクロは保持、再帰・展開上限超過・不正形はコード表示へフォールバック）、
  `\let` によるマクロ別名
  （`\let\alias=\target` / `\let\alias\target`。定義済みマクロは引数・
  省略可能引数・区切りを含む定義をコピーし、未定義ターゲットは制御語のまま
  残す。制御記号ターゲット `\let\alias=\%` 等と `=` 付きの1文字ターゲット
  `\let\plus=+` はリテラル別名として展開）、`\newenvironment{name}[n][default]{begin}{end}`
  と `\renewenvironment{name}[n][default]{begin}{end}` の簡易環境展開
  （共通解析で既存環境を上書きし、未定義への `\renewenvironment` は定義する。
  `\begin{name}`/`\end{name}` を begin/end 本体へ展開し、`[n]` 必須引数と
  `[n][default]` 省略可能引数は `\newcommand` と共通の規則で処理、begin 本体で
  `#1`〜`#9` を参照でき、同名環境のネストを扱い、end 本体は引数なし））は
  文書内の数式を
  順に解析して同一文書のインライン/ディスプレイ数式間で共有し、定義自体を
  除いて本文へ展開してから前処理する（`[n][default]` は呼び出し側の
  `[opt]` 省略時に default を使い、`[]` のネストとエスケープを扱う。
  `\def`/`\gdef` の区切り引数は波括弧のネストとエスケープを考慮して分割する。
  `%` コメントは TeX 同様に除去し `\%` は保持。未定義マクロはそのまま、
  再帰・相互参照・展開深さ/回数/出力長/引数長の上限超過・
  `\edef`/`\xdef` の定義時展開失敗・制御語を含む区切りや空白制御記号の区切り・
  カテゴリコードに依存するパラメータテキスト・未対応の `\let` ターゲット・
  不正/未終端の引数・未終端/対応しない環境は無限ループせずコード表示へフォールバック）。前処理で正規化する内容は
  （`\bm`→`\boldsymbol`、`\textnormal`/`\textup`/`\textmd`→`\text`、
  環境名 `align*`→`align`・`aligned*`→`aligned`・`gather*`/`gathered`→`gather`・
  `multline*`→`multline`・`equation*`/`displaymath`→`equation`・
  `cases*`/`dcases`→`cases`・`eqnarray`/`eqnarray*`→`array{rcl}`・
  `alignat`/`alignat*`（列数引数を消費）→`align`・`alignedat`/`alignedat*`→`aligned`・
  `rcases`/`rcases*`/`drcases`/`drcases*`→`cases`・`smallmatrix`→`matrix`・
  `psmallmatrix`/`bsmallmatrix`/`Bsmallmatrix`/`vsmallmatrix`/`Vsmallmatrix` を
  対応する行列環境へ、`array`/`aligned`/`alignedat`/`gathered` の位置指定
  `[t]`/`[b]`/`[c]` 除去（不正・未対応の位置指定はフォールバック）、
  `array` プリアンブルの `@{}`/`!{}`/`>{}`/`<{}` 除去・
  `p{}`/`m{}`/`b{}`→`l`/`c`・`*{n}{spec}` 展開（回数・長さ上限付き）、
  `\\[<dim>]`/`\\*` の行間・改ページ指定除去、`\lbrace`/`\rbrace`/`\lbrack`/`\rbrack`/
  `\lparen`/`\rparen`、`\middle` 除去（後続区切りは通常サイズ）、
  `\mathnormal`/`\mathord`/`\mathbin`/`\mathrel`/`\mathop`/`\mathopen`/`\mathclose`/
  `\mathpunct`/`\mathinner`/`\mathclap`/`\mathllap`/`\mathrlap`/`\smash`/`\rlap`/`\llap`
  の外側ラップ除去、`\thinspace`/`\medspace`/`\thickspace`/`\negthinspace`/
  `\negmedspace`/`\negthickspace`/`\enspace`/`\space`/`\nobreakspace`、
  `\argmax`/`\argmin`/`\bmod`/`\mod`、`\pmod`/`\pod`（`{...}` 引数または
  単一トークン引数。引数なし・空・不正・未終端はフォールバック）、`\degree`→`^{\circ}`、
  `\operatorname*` の `*` 除去と `\operatorname{...}` 内の空白コマンド変換、`~`→`\ `、
  `\overparen`/`\wideparen`→`\overset{\frown}{...}`・`\underparen`→`\underset{\smile}{...}`、
  `\overbracket`/`\underbracket`→`\overbrace{...}`/`\underbrace{...}`、
  `\xRightarrow`/`\xLeftarrow`/`\xleftrightarrow`/`\xLeftrightarrow`/`\xmapsto` 等の
  拡張矢印→`\overset{...}{\Longrightarrow}` 等（下側省略可能引数は `\underset`）、
  `\href{url}{text}`→`{text}`（URL は破棄）、`\url{...}`→`\text{...}`
  （`_`/`^`/`&`/`$`/`%`/`#`/`~` はバックスラッシュエスケープし `\` は `\\`）、
  `\eqref{key}`→`(\text{key})`、`\textcolor{...}`/`\color{...}` の CSS 色名→
  `[HTML]{rrggbb}`（基本 8 色・dvipsnames は大文字小文字を区別して優先し、
  その後 CSS 色名を ASCII 大文字小文字を無視して照合。`[named]` 明示時も同じ）、
  `\text{...}` 内のトップレベル `$...$`→隣接する `\text{...}` と数式グループへ分割）。
  既に `latex-rust` が対応する `\text`/`\textrm`/`\mathbf`/`\operatorname`/
  `\displaystyle`/`\dfrac`/`\tfrac`/`\binom`/`aligned`/`cases`/各種環境/
  `\,` `\;` `\!` は変換しない。空・不正・前処理後も未対応の構文はコード表示へ
  フォールバックする。
  残差: 完全な TeX/KaTeX 互換ではない。`\edef`/`\xdef` の高度な TeX 展開順序や
  保護トークン（`\noexpand` 等）・カテゴリコード依存の展開、制御語・空白制御記号を
  含む `\def`/`\gdef` 区切り、カテゴリコード依存のパラメータテキスト、
  `\let` の非制御語エイリアスや未対応ターゲット（意味コピーではなく
  リテラル別名のみ）、`\newenvironment`/`\renewenvironment` の高度な構文
  （`*` 付き・end 本体の引数参照・同名以外の環境境界の解釈を要する入れ子・
  名前に使える文字の制限）等
  （安全にコード表示へフォールバック）、
  一覧外の環境・プリアンブル記法・位置指定、一覧外の拡張矢印、
  `\overparen`/`\underbracket` の近似表示（伸縮する括弧ではなく `\overset{\frown}`/
  `\underbrace` 相当）、`\href` のリンク機能は持たずテキストのみ表示、
  `\eqref` は参照番号を解決せずラベル文字列を `(key)` として表示、
  STIX Two Math にグリフの無い `\text{...}` 文字（CJK 等）、
  `\text{...}` 内の `$...$` のうちトップレベル以外（入れ子の波括弧内や
  `\text` の入れ子内）にあるもの・`$$...$$`・空の `$ $`・閉じ `$` の無いものは未対応
  （安全にコード表示へフォールバック）。`\text{...}` のグループ内容は前処理せず
  そのままコピーするため、`\text{...}` 内の `\textcolor`/`\color`（CSS 色名）・
  `\pmod`/`\pod` 等の正規化対象コマンドは未対応（`$...$` 分割時のテキスト部分も
  同様に生のまま保持）。CSS 色名は `\textcolor`/`\color` の
  裸の色名または `[named]` 指定のみ対応し、`\colorbox`/`\fcolorbox` の CSS 色名や
  `transparent` は未対応。`\pmod`/`\pod` は `{...}` 引数または単一トークン引数
  （`\pmod n` / `\pmod \alpha`）のみ対応で、空引数・引数なし・不正・未終端は
  コード表示へフォールバック。
  混在行は数式 SVG のレイアウト寸法、明示行高、GPUI テキストシステムで
  シェイピングしたテキストの ascent/descent から下マージンを計算して
  テキスト・数式・画像を共通ベースラインへ揃える（GPUI の描画と同一の
  `(line_height - ascent - descent) / 2 + ascent`。ハード改行 `\n` を含む
  テキストは `TextSystem::shape_text` で明示行ごとに分割・シェイピングし、
  行ボックス高を集計した高さと最終行の実測 ascent/descent から最終行
  ベースラインを算出する。テキストシステム未接続時は代表的な font
  ascent/descent 比で単一行近似）、
  コードフェンスは
  `npp-core` レクサーとスタイル上書きでハイライトする
  （`stylers.model.xml` に定義の無い言語は内蔵フォールバック色）。
  混在行のベースライン揃えは実装済み（実測シェイピングと近似フォールバック、
  ハード改行を含む複数行テキストの最終行ベースライン・高さ・末尾空行・
  行をまたぐスタイル付きランを単体テストで検証。折り返し行数は描画幅が
  未確定のため高さへ計上せず、実ウィジェットのピクセル比較も未対応）
- Backup on save (.bak) / Auto-Completion 詳細（候補ソース、最小文字数、
  Enter 確定、ペア別自動挿入、パラメータヒント）を実装済み。パラメータヒントは
  上流の `autoCompletion/*.xml` を同梱せず、ユーザー配置の XML が無い場合は
  現在文書の関数定義からシグネチャを抽出する移植版拡張
- タブバーのアクティブ上部バー色はテーマのアクセント色を使用（上流は固定色）
```
