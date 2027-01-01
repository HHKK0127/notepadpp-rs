# MCP サーバ（`npp-mcp`）

AI エージェントからファイルを編集するための JSON-RPC/stdio の MCP サーバです。

## 使用する場面

次のような場合に `npp-mcp`（mcpproxy 経由なら `npp-mcp:read_file` などのツール名）を使います:

- Windows 環境のファイル（`C:\...` のパス、Windows 版アプリの設定、Windows GUI で扱うファイル）を読み書き・検索・一覧表示する場合
- バッククォート、引用符、バックスラッシュ、エスケープ、複数行テキストを含む正確な置換で、シェルや Python の引用符エスケープが煩雑・危険な場合
- `edit` / `replace_string` / `replace_lines` / `replace_range` / `insert_at` / `search` / `read_file` / `list_dir` を JSON 引数で構造的に呼び出したい場合
- 起動中の Windows GUI 版 `notepadpp-rs.exe` でファイルを開きたい場合（`open_file`。ファイル操作系ツールは GUI が起動していなくても動作します）

通常の WSL リポジトリ内の作業は OpenCode の標準 `read` / `edit` / `write` / `glob` / `grep` を優先し、cargo / git / プロセス・ビルド操作は shell / `fastsh` を使います。Windows 版の配置先は
`C:\Users\hiroki.kogarumai\AppData\Local\Programs\notepadpp-rs\npp-mcp.exe` で、`~/.mcpproxy/mcp_config.json` の `npp-mcp` として登録されています（mcpproxy からは `/mnt/c/Users/hiroki.kogarumai/AppData/Local/Programs/notepadpp-rs/npp-mcp.exe` で起動）。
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
