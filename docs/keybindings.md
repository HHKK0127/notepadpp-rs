# キーバインド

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
