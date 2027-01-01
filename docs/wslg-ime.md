# WSLg で日本語 IME を使う

WSLg は Windows の IME を Linux アプリへ橋渡しせず、Wayland コンポジタも GPUI が要求する
`zwp_text_input_manager_v3` を提供しません。そのため Wayland 実行では IME が使えません。
X11 バックエンド（XWayland + XIM）と Linux 側 IME（fcitx5 + Mozc）を組み合わせます。

```bash
sudo apt install -y \
  libxkbcommon-x11-dev libxcb1-dev libxcb-xkb-dev libxcb-xkb1 libxkbcommon-x11-0 \
  fcitx5 fcitx5-mozc fcitx5-config-qt fcitx5-frontend-gtk3 fcitx5-frontend-gtk4

# 任意: fcitx5 の候補表示用に Windows の日本語フォントを fontconfig へ登録
mkdir -p ~/.local/share/fonts
ln -sf /mnt/c/Windows/Fonts/meiryo.ttc ~/.local/share/fonts/
ln -sf /mnt/c/Windows/Fonts/YuGothM.ttc ~/.local/share/fonts/
fc-cache -f

cargo build -p npp-app --features x11
scripts/run-wslg-ime.sh path/to/file.txt
```

- `scripts/run-wslg-ime.sh` は fcitx5 を `--disable=wayland,waylandim` で起動し、`WAYLAND_DISPLAY` を外して
  X11 バックエンドでアプリを起動します。`Ctrl+Space` で日本語 on/off、Mozc では Space で変換・Enter で確定。
- 応急策として、Windows 側でコピーした日本語テキストを `Ctrl+V` で貼り付けることもできます。
- X11 バックエンドでは WSLg のサーバー側装飾（白いタイトルバー／枠）が付きます。WSLg の XWayland は
  クライアント側装飾（`_GTK_FRAME_EXTENTS`）に対応していないためで、Wayland 実行では出ませんが IME は使えません。
- `~/.local/bin/notepadpp-rs` を `scripts/run-wslg-ime.sh` へのシンボリックリンクにしておくと、
  `.desktop` や「Open with」から起動した場合も X11 + fcitx5 になります。

バイナリ名は `notepadpp-rs` です（`target/debug/notepadpp-rs`）。
