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
```

### 残差（未実装）

```text
- タブバーホイール（横スクロール、Ctrl+ホイールでタブ切替、Shift+ホイールで移動）
- 一括クローズの Yes to All / No to All（NppIO.cpp:1443-1473）
- タブバー上級設定（vertical / hide / quitOnEmpty / drawTopBar / reduce 等）
- 既定メニューの独自扱いを一部維持（カスタム tabContextMenu.xml の Doc ID 対応）
```

## 設定 / Preferences

### 一致させた項目・既定値

```text
- backspace_unindent=false, scroll_beyond_last_line=true,
  auto_close_brackets=false, show_wrap_marker=false, auto-save=7秒
- config.xml: <GUIConfigs> ルート、RememberLastSession、ScintillaPrimaryView の
  whiteSpaceShow/eolShow/wrapSymbolShow/scrollBeyondLastLine/edgeMultiColumnPos、
  TabBar GUIConfig、DarkMode enableWindowsMode
- detect_encoding=false で default_encoding を使用
- max_recent_files 0..30
- Tab Bar 設定 UI、1行目タブ名 UI、multi_instance UI
- 先頭行タブ名（useContentAsTabName）
- auto_indent 3値（None/Basic/Advanced、MaintainIndent 0/1/2）
- highlight_active_line 3値（None/Highlight/Frame、currentLineIndicator）と枠線幅
- Default Directory 3モード（現在文書追従/最後に使用/ユーザー指定、openSaveDir）
- Toolbar ボタン表示切替、Recent Files 履歴設定（最大件数・存在確認・表示長）、
  印刷設定の永続化（用紙・フォントサイズ・余白）
- config.xml の Backup / auto-completion / openSaveDir / History /
  CheckHistoryFiles の読み書き
- Margins/Border/Edge: エッジ線表示・ブックマーク/変更履歴余白・行番号幅設定
- Highlighting: MarkAll / SmartHighLight の大文字小文字・単語単位・検索設定連動
- Searching: 選択/カーソル語の検索欄自動入力、閾値、等幅フォント、常時表示、
  1行1件、ディスク優先、現在文書ディレクトリ補完の設定
- Language: コンパクト表示・SQL バックスラッシュ・除外言語リスト設定
- Editing 1/2: 右クリック選択維持・未選択行コピー/カット・選択ドラッグ無効・
  マルチ編集/矩形選択・スムーズフォント・仮想空白の設定
- Indentation: 言語別のタブ幅/スペース設定、言語変更・再読込時の適用
- Multi-Instance & Date: 日時フォーマット・順序反転の設定
- Delimiter: 単語文字デフォルト/追加、区切り文字ペア、文書全体指定の設定
- Performance: Large File Restriction のサイズ・許可項目・警告抑制設定
- Cloud & Link: クリック可能リンク・下線・フルボックス・URI スキーム設定
- Search Engine: DuckDuckGo/Google/Yahoo!/Stack Overflow/カスタム設定
- 上記ページの config.xml 相互変換
```

### 残差（未実装）

```text
- Editing の EOL 非表示文字/スムーズフォント/仮想空白の実描画反映
- Indentation 言語別設定の XML 相互変換（JSON のみ）
- Large File Restriction の実際の適用（サイズ超過時の機能制限）
- 日時挿入・区切り文字選択・クリック可能リンク・クラウドパス・検索エンジン・
  SQL バックスラッシュ・Find 等幅フォント/常時表示/ディスク優先・
  言語メニューコンパクトの実挙動反映（設定 UI と保存のみ）
- Print 設定・除外言語リストなど一部設定が config.xml 未対応
- Margins/Border/Edge のフォルダスタイル種別・動的行番号幅の実描画
- ブックマーク余白 OFF 時の余白幅詰め（クリックは無効化済み）
- Highlighting のタグマッチングハイライト
- Recent Files のサブメニュー表示（設定は保存するがメニューはフラット表示）
- Preferences ピッカー見出し・一部ステータス文言の英語固定
- show_wrap_marker / auto_completion_brief の実動作
- Windows の同時起動時 IPC 排他の完全な原子性
```

## 意図的な独自差分

```text
- GPUI モーダル + ドラフト + Apply/Cancel/Reset 方式（上流は即時反映）
- エディタフォントを config.json で保持（上流は stylers.xml）
- spell_check / log_level / Markdown プレビューは上流に対応なし
- Backup on save (.bak) / Auto-Completion 詳細（候補ソース、最小文字数、
  Enter 確定、ペア別自動挿入）を実装済み。パラメータヒントは上流の
  プラグイン由来シグネチャ情報が本ポートに無いため未対応
```
