# notepadpp-rs

**English** · [日本語](#notepadpp-rs-1)

An unofficial, incremental port of [Notepad++](https://notepad-plus-plus.org/) from C++ to
Rust, using [GPUI](https://gpui.rs/) (from Zed) for the GUI. Targets Linux/WSL first.

> **Note**: This project is not affiliated with Notepad++ or Don Ho. Because it
> references and ports code from Notepad++ (GPL-3.0), this project is also
> licensed **GPL-3.0-or-later**.

## Highlights

- Notepad++-style GPUI window: menu bar, tabs, virtualized editor, split view, status bar
- Syntax highlighting for 85 of 97 languages (generic tokenizers + dedicated lexers) and a
  User Defined Language manager (edit/import/export, multi-part keywords, `forcePureLC`)
- Find/Replace, Find in Files, bookmarks, multi-caret, column selection, indent-based folding,
  autocompletion with parameter hints, brace matching, smart indent
- Themes: light/dark/system UI palette, 22 bundled upstream Notepad++ syntax themes plus
  `Default` (selectable in the Style Configurator, saved as `config.json` `style_theme`),
  spell check, settings dialog (left category list + right pages), installed-font picker
- Workspaces, session restore, crash recovery, single-instance IPC
  (Hot Exit / unsaved-tab restore is enabled by default)
- Markdown preview (GFM + math and code highlighting, local/data images, anchors), outline,
  document map, compare, print to PDF
- Remote file browser: FTP / FTPS / SFTP (keys, OpenSSH certificates, ssh-agent/Pageant,
  `known_hosts`, TOFU, optional master-password encryption)
- 7 built-in plugins, a Rust / C-ABI plugin API, and the `npp-mcp` MCP server for AI agents
- Clipboard: plain text + history (30 entries), with HTML/RTF snippets in GPUI clipboard
  metadata (GPUI 0.3.0 does not publish native HTML/RTF clipboard formats, so external apps
  receive plain text only)

See [docs/porting-plan.md](docs/porting-plan.md) for roadmap and feature details, and
[docs/upstream-deviations.md](docs/upstream-deviations.md) for known deviations.

## Build and run (Ubuntu 24.04 / WSL2)

```bash
sudo apt install build-essential pkg-config libfontconfig-dev \
  libwayland-dev libxkbcommon-dev libvulkan1 libgtk-3-dev

cargo build
cargo test
cargo run -- path/to/file.txt
```

- Wayland is enabled by default. For X11, install `libxkbcommon-x11-dev libxcb1-dev
  libxcb-xkb-dev` and build with `cargo build --features x11`.
- A Vulkan driver (real GPU or Mesa lavapipe) is required. CJK fonts (for example
  `fonts-noto-cjk`) are needed for CJK display; on WSL2, CJK fonts under
  `/mnt/c/Windows/Fonts` are registered automatically.
- Japanese IME on WSLg: see [docs/wslg-ime.md](docs/wslg-ime.md).

## Windows build and test

```powershell
cargo build --locked -p npp-plugin-reverse
cargo build --locked --features windows -p npp-app
cargo test --locked --workspace --features windows
```

These are the same steps as the CI `windows-build` / `windows-test` jobs and require the
Rust MSVC toolchain with the Visual Studio Build Tools C compiler.

## Documentation

- [docs/porting-plan.md](docs/porting-plan.md) — roadmap and feature details
- [docs/upstream-deviations.md](docs/upstream-deviations.md) — known deviations and residual work
- [docs/todo.md](docs/todo.md) — current TODO list
- [docs/keybindings.md](docs/keybindings.md) — default keybindings
- [docs/mcp-server.md](docs/mcp-server.md) — `npp-mcp` MCP server usage
- [docs/remote-live-testing.md](docs/remote-live-testing.md) — optional live-server integration tests
- [docs/wslg-ime.md](docs/wslg-ime.md) — WSLg Japanese IME setup

## Packaging

```bash
cargo build --release
scripts/package-tarball.sh   # Linux tarball
cargo deb                    # Debian package (requires cargo-deb)
```

- Desktop integration: `scripts/install-desktop-entry.sh` installs the `.desktop` file and
  icons into `~/.local/share` and links `~/.local/bin/notepadpp-rs`.
- MSRV: Rust 1.89. Local checks: `cargo deny check` and `cargo check --manifest-path fuzz/Cargo.toml`.
- Release builds and installers are produced by `.github/workflows/release.yml`. The Windows
  installer is built with Inno Setup 6 from `packaging/windows/notepadpp-rs.iss` (per-user
  install, shortcuts, file associations, uninstaller). AppImage can be wrapped with linuxdeploy.

## License

**GNU General Public License v3.0 or later** (GPL-3.0-or-later).

Third-party code and license texts are listed in [THIRD-PARTY.md](THIRD-PARTY.md) and
[NOTICE](NOTICE). See [LICENSE](LICENSE) for the full license.

---

# notepadpp-rs

[English](#notepadpp-rs) · **日本語**

Notepad++ の C++ コードを Rust へ段階移植する非公式プロジェクトです。
GUI には [GPUI](https://gpui.rs/)（Zed 製）を使用し、まず Linux/WSL で動作することを目指します。

> **注意**: 本プロジェクトは Notepad++ および Don Ho 氏とは提携していません。
> Notepad++ 本体（GPL-3.0）のコードを参考・移植するため、本プロジェクトも **GPL-3.0-or-later** を継承します。

## 主な機能

- Notepad++ 風の GPUI ウィンドウ: メニューバー、タブ、仮想化エディタ、分割ビュー、ステータスバー
- 97 言語中 85 言語の構文ハイライト（汎用トークナイザ＋専用レクサー）と UDL マネージャ
  （編集・インポート/エクスポート、複数部キーワード、`forcePureLC`）
- 検索/置換、Find in Files、ブックマーク、マルチキャレット、矩形選択、インデントベース折りたたみ、
  自動補完（関数パラメータヒント）、括弧対応、スマートインデント
- テーマ: ライト/ダーク/システムの UI 配色、上流 Notepad++ 由来の構文テーマ 22 種＋`Default`
  （スタイル設定で選択、`config.json` の `style_theme` に保存）、スペルチェック、
  設定ダイアログ（左カテゴリ一覧 + 右ページ）、フォントピッカー
- ワークスペース、セッション復元、クラッシュ復旧、単一インスタンス IPC
  （Hot Exit / 未保存タブ復元は既定 ON）
- Markdown プレビュー（GFM・数式・コードハイライト・ローカル/data 画像・アンカー）、
  関数リスト/アウトライン、ドキュメントマップ、比較、PDF 印刷
- リモートファイルブラウザ: FTP / FTPS / SFTP（鍵・OpenSSH 証明書・ssh-agent/Pageant・
  `known_hosts`・TOFU・任意のマスターパスワード暗号化）
- 内蔵プラグイン 7 種、Rust / C ABI プラグイン API、AI エージェント向け `npp-mcp` MCP サーバ
- クリップボード: プレーンテキスト＋履歴（30 件）、GPUI クリップボードメタデータに HTML/RTF スニペットを併載
  （GPUI 0.3.0 はネイティブの HTML/RTF 形式を公開しないため、外部アプリへはプレーンテキストのみ渡る）

詳細と既知の差分は [docs/porting-plan.md](docs/porting-plan.md) と
[docs/upstream-deviations.md](docs/upstream-deviations.md) を参照してください。

## ビルドと実行（Ubuntu 24.04 / WSL2）

```bash
sudo apt install build-essential pkg-config libfontconfig-dev \
  libwayland-dev libxkbcommon-dev libvulkan1 libgtk-3-dev

cargo build
cargo test
cargo run -- path/to/file.txt
```

- 既定は Wayland のみ有効です。X11 を使う場合は `libxkbcommon-x11-dev libxcb1-dev
  libxcb-xkb-dev` を入れて `cargo build --features x11` でビルドします。
- Vulkan ドライバ（実 GPU または Mesa lavapipe）が必要です。CJK 表示には CJK フォント
  （例: `fonts-noto-cjk`）が必要で、WSL2 では `/mnt/c/Windows/Fonts` の CJK フォントを自動登録します。
- WSLg で日本語 IME を使う手順は [docs/wslg-ime.md](docs/wslg-ime.md) を参照してください。

## Windows でのビルドとテスト

```powershell
cargo build --locked -p npp-plugin-reverse
cargo build --locked --features windows -p npp-app
cargo test --locked --workspace --features windows
```

CI の `windows-build` / `windows-test` ジョブと同じ手順で、Visual Studio Build Tools の
C コンパイラを含む Rust の MSVC ツールチェーンが必要です。

## ドキュメント

- [docs/porting-plan.md](docs/porting-plan.md) — 移植計画・機能詳細
- [docs/upstream-deviations.md](docs/upstream-deviations.md) — 上流との差分・残差
- [docs/todo.md](docs/todo.md) — 現在の TODO
- [docs/keybindings.md](docs/keybindings.md) — 既定のキーバインド
- [docs/mcp-server.md](docs/mcp-server.md) — `npp-mcp` MCP サーバの使い方
- [docs/remote-live-testing.md](docs/remote-live-testing.md) — 実サーバー向け統合テスト（任意）
- [docs/wslg-ime.md](docs/wslg-ime.md) — WSLg の日本語 IME 設定

## パッケージング

```bash
cargo build --release
scripts/package-tarball.sh   # Linux tarball
cargo deb                    # Debian パッケージ（cargo-deb が必要）
```

- デスクトップ統合: `scripts/install-desktop-entry.sh` が `.desktop` とアイコンを
  `~/.local/share` へ配置し、`~/.local/bin/notepadpp-rs` をリンクします。
- MSRV は Rust 1.89。ローカル検証は `cargo deny check` と
  `cargo check --manifest-path fuzz/Cargo.toml` です。
- リリースビルドとインストーラは `.github/workflows/release.yml` で生成します。Windows 用
  インストーラは `packaging/windows/notepadpp-rs.iss` を Inno Setup 6 でコンパイルします
  （ユーザー単位インストール・ショートカット・関連付け・アンインストーラ）。AppImage は
  linuxdeploy 等でラップして作成できます。

## ライセンス

**GNU General Public License v3.0 or later**（GPL-3.0-or-later）。

第三者コードとライセンス本文は [THIRD-PARTY.md](THIRD-PARTY.md) と [NOTICE](NOTICE) を参照してください。
全文は [LICENSE](LICENSE) にあります。
