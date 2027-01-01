# リモート実サーバー統合テスト

`crates/npp-core/tests/remote_live.rs` は実 FTP / FTPS（明示的 TLS・暗黙的 TLS）/ SFTP
サーバー向けの接続・一覧・アップロード・ダウンロード（`retrieve` と一時ファイルへの
`download_to_file`）・削除・パス検証の基本フローを確認する ignored 統合テストの雛形です。
`#[ignore]` 付きのため通常の `cargo test` では外部接続せず、`--ignored` を指定して実行しても
必須の環境変数が未設定ならスキップします。未設定・部分設定の解析、プロトコル別の既定値、
active モード設定、秘密情報の Debug マスクとエラー伏字は通常の単体テストでも検証されます。

環境変数（`<KIND>` は `FTP` / `FTPS` / `FTPSI` / `SFTP`。空文字は未設定扱い）:

```text
変数                                                 既定値     説明
---------------------------------------------------  ---------  -----------------------------------------------
NPP_REMOTE_TEST_<KIND>_HOST                          (必須)     接続先ホスト
NPP_REMOTE_TEST_<KIND>_USER                          (必須)     ユーザー名（anonymous でも明示指定）
NPP_REMOTE_TEST_<KIND>_PORT                          種別既定   1..=65535（FTP/FTPS 21・FTPSI 990・SFTP 22）
NPP_REMOTE_TEST_<KIND>_PASSWORD                      空         パスワード（前後空白も保持）
NPP_REMOTE_TEST_<KIND>_DIR                           /          テスト用一時ファイルを作るリモートディレクトリ
NPP_REMOTE_TEST_<KIND>_PASSIVE                       true       FTP/FTPS/FTPSI のみ。false で active（PORT/EPRT）
NPP_REMOTE_TEST_<FTPS|FTPSI>_CA_CERT_PATH            空         FTPS 追加信頼 CA の PEM パス
NPP_REMOTE_TEST_<FTPS|FTPSI>_ACCEPT_INVALID_CERTS    false      証明書/ホスト名検証を明示的に無効化
NPP_REMOTE_TEST_<FTPS|FTPSI>_CLIENT_CERT_PATH        空         クライアント証明書 PEM パス
NPP_REMOTE_TEST_<FTPS|FTPSI>_CLIENT_KEY_PATH         空         クライアント秘密鍵パス
NPP_REMOTE_TEST_<FTPS|FTPSI>_CLIENT_KEY_PASSPHRASE   空         クライアント鍵パスフレーズ
NPP_REMOTE_TEST_<FTPS|FTPSI>_DATA_PROTECTION         private    private(PROT P) / clear(PROT C)
NPP_REMOTE_TEST_SFTP_KEY_PATH                        空         SFTP 秘密鍵パス（OpenSSH/PEM/PKCS#8）
NPP_REMOTE_TEST_SFTP_KEY_PASSPHRASE                  空         SFTP 鍵パスフレーズ
NPP_REMOTE_TEST_SFTP_USE_SSH_AGENT                   false      鍵パスが空のとき ssh-agent/Pageant 認証
```

`<FTPS|FTPSI>` は `NPP_REMOTE_TEST_FTPS_CA_CERT_PATH` や
`NPP_REMOTE_TEST_FTPSI_CA_CERT_PATH` のように読み替えます。SFTP で `PASSIVE=false` は設定
エラーになります。

実行例:

```bash
export NPP_REMOTE_TEST_FTP_HOST=127.0.0.1
export NPP_REMOTE_TEST_FTP_USER=tester
export NPP_REMOTE_TEST_FTP_PASSWORD=secret
export NPP_REMOTE_TEST_FTP_PORT=2121
export NPP_REMOTE_TEST_FTP_DIR=/upload
cargo test -p npp-core --test remote_live -- --ignored --nocapture

# 特定のプロトコルだけ実行
cargo test -p npp-core --test remote_live remote::ftp_live_roundtrip -- --ignored --nocapture
```

前提と制約:

- FTP: 書き込み・削除可能なディレクトリを `DIR` に指定します。active モードは
  `PASSIVE=false` で有効になり、サーバーからクライアントの待ち受けポートへ到達できる
  必要があります（NAT/ファイアウォール環境では利用できない場合があります）。
- FTPS 明示的 TLS: `FTPS_` 変数を使い、サーバーが `AUTH TLS` に対応している必要があります。
  既定の `DATA_PROTECTION=private` は `PROT P`（TLS データ接続）、`clear` は `PROT C`
  （制御接続のみ TLS）です。自己署名証明書は `CA_CERT_PATH` を指定するか、テスト用途に
  限り `ACCEPT_INVALID_CERTS=true` を明示します。
- FTPS 暗黙的 TLS: `FTPSI_` 変数を使い、接続直後から TLS ハンドシェイクするサーバー
  （既定ポート 990）へ接続します。
- SFTP: 自動接続 API は未知のホスト鍵を拒否するため、事前にサーバーのホスト鍵を
  `~/.ssh/known_hosts`（`HOME` / `USERPROFILE` 基準）へ登録しておく必要があります。
  パスワード認証、`KEY_PATH` による鍵認証、`USE_SSH_AGENT=true`（Unix は `SSH_AUTH_SOCK`、Windows は OpenSSH agent の名前付きパイプと Pageant フォールバック）に対応します。
- テストは `npp-remote-live-<pid>-<nanos>-<seq>.tmp` という一意な一時ファイルを
  `DIR` 配下に作成して削除します。失敗時も削除を試みますが、接続断などで残る場合があります。
  ローカルのダウンロード先一時ファイルは OS の一時ディレクトリに作成し、成功・失敗時に削除します。
- パスワード・鍵パスフレーズ・クライアント鍵パスフレーズは環境変数からのみ読み取り、
  ログ・panic・`Debug` へ出しません。エラー文字列は設定済み秘密値と完全一致する部分を
  `***` に置換してから表示します。`HOST` を設定して `USER` を欠く部分設定や不正な値は
  黙ってスキップせず設定エラーとして失敗します。
- この雛形は実サーバーでの検証をまだ実施しておらず、実サーバー固有の挙動（独自 LIST 形式・
  権限制限・プロキシ等）の残差は残ります。
