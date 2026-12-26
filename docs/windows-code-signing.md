# Windows Authenticode 署名と誤検出対応

## 1. 証明書の準備

推奨: オープンソース向け無償署名（SignPath Foundation）または OV/EV コード署名証明書。

- SignPath Foundation: 公開 OSS 向け。申請・審査後にプロジェクト ID や署名ポリシーが発行される。
- OV/EV 証明書: 購入し、PFX（パスワード付き）または HSM/クラウド署名を使う。
- 自己署名証明書は配布先で信頼されず、誤検出・SmartScreen 対策にならないため使わない。

## 2. GitHub Actions で署名する（PFX を Secrets に置く場合）

リポジトリの Settings → Secrets and variables → Actions に次を登録する。

```text
WINDOWS_CODESIGN_PFX      : .pfx ファイルを Base64 化した文字列
                              (例: [Convert]::ToBase64String([IO.File]::ReadAllBytes("codesign.pfx")))
WINDOWS_CODESIGN_PASSWORD : .pfx のパスワード
```

`Release` ワークフローは exe ビルド後とインストーラ生成後に
`scripts/sign-windows.ps1` を実行する。Secrets が未設定の場合は署名をスキップする
（ローカル・PR ビルドはそのまま動作する）。

手元で署名する場合:

```powershell
$env:WINDOWS_CODESIGN_PFX_B64 = [Convert]::ToBase64String([IO.File]::ReadAllBytes("C:\secure\codesign.pfx"))
$env:WINDOWS_CODESIGN_PASSWORD = "<パスワード>"
pwsh scripts/sign-windows.ps1 target\release\notepadpp-rs.exe
pwsh scripts/sign-windows.ps1 "target\installer\notepadpp-rs-setup-*.exe"
```

署名の検証:

```powershell
signtool verify /pa /v target\release\notepadpp-rs.exe
Get-AuthenticodeSignature target\release\notepadpp-rs.exe | Select-Object Status, SignerCertificate
```

注意:

- EV 証明書の HSM タイプは PFX をエクスポートできない。その場合は SignPath / Azure Trusted Signing などクラウド署名を使う。
- 署名後の exe は SHA-256 が変わる。誤検出報告は署名後のファイルで行う。
- 秘密鍵・PFX・パスワードをリポジトリやログへ出さない。

## 3. トレンドマイクロの誤検出報告（TSC_GENCLEAN など）

1. ウイルスバスターの検疫・隔離一覧から対象ファイルを復元し、SHA-256 を取得する。
2. トレンドマイクロ サポートの「疑わしいファイル（ウイルス検体）の調査依頼」フォームから
   対象ファイル・SHA-256・検出名（例: TSC_GENCLEAN）・誤検出である旨を送付する。
   https://success.trendmicro.com/ja-JP/solution/ka-0005626
3. 返信でパターン除外・ホワイトリスト化されたか確認する。調査完了まで使う場合のみ、
   自己責任でウイルスバスターの除外設定へ追加する。

報告文テンプレート:

```text
件名: 自作アプリの誤検出報告 (TSC_GENCLEAN)

対象: <ファイル名>
SHA-256: <署名後の SHA-256>
検出名: TSC_GENCLEAN
製品: ウイルスバスター
状況: 自作のオープンソースアプリを起動したところ、未署名の exe が検出されました。
      ソースコードは公開しており、マルウェアの挙動はありません。
      誤検出の確認とパターン除外をお願いします。
リポジトリ: <URL>
```
