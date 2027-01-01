# MCP サーバ（`npp-mcp`）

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
