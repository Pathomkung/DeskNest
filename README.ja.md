# DeskNest 0.9.13

[ไทย](README.md) · [English](README.en.md) · [简体中文](README.zh-CN.md) · **日本語** · [한국어](README.ko.md) · [Español](README.es.md)

Windows 11 x64 のデスクトップでファイル、フォルダー、ショートカットを整理できます。アイコンを重ねてグループを作り、クリックすると隣に小さなウィンドウが開きます。

[最新版](https://github.com/Pathomkung/DeskNest/releases/latest)  ·  [インストーラー](https://github.com/Pathomkung/DeskNest/releases/latest/download/DeskNest-Setup.exe)  ·  [ポータブル版](https://github.com/Pathomkung/DeskNest/releases/latest/download/DeskNest.exe)

<p align="center"><img src="docs/images/tools.png" width="350" alt="DeskNest · Tools"></p>

> **グループは実際のフォルダーです。** 個人用の項目は移動するため、パスが変わります。パブリック デスクトップの .lnk と .url はコピーされ、元のショートカットはすべてのアカウントで引き続き使えます。

## 使い始める

| アイコンを重ねてグループを作成 | 右下隅をドラッグしてサイズを変更 |
| :---: | :---: |
| ![アイコンを重ねてグループを作成](icons/guide/group.gif) | ![右下隅をドラッグしてサイズを変更](icons/guide/resize.gif) |

DeskNest を起動し、アイコンを別のアイコンに重ねます。青い枠が出たらマウスを放し、名前を入力して **Enter** を押します。追加する項目はグループにドロップします。拡大したグループの余白をクリックすると一覧が開き、大きなアイコンをクリックすると直接開けます。右下隅をドラッグするとサイズが変わります。

## グループ名の表示方法

通知領域のアイコンを右クリックし、**設定 → 外観 → デスクトップのグループ名** を開きます。

| デスクトップのグループ名 | グループ名の表示方法 |
| --- | --- |
| **常に表示** | グループの下に常に名前を表示します。初期設定です。 |
| **非表示** | デスクトップのグループ名を隠します。 |
| **マウスオーバー** | ポインターを重ねたときだけ名前を表示します。そのまま下に移動して名前をクリックできます。 |

![通知領域のアイコンを右クリックし、設定 → 外観 → デスクトップのグループ名 を開きます。](docs/images/appearance-ja.png)

設定はすべてのグループに適用され、すぐに保存されます。ポップアップ内のファイル名は **アイコン名を表示** で個別に切り替えられます。アイコンのサイズは **グループウィンドウ** で調整できます。

## グループの操作と更新

**F2** で名前の変更、**Ctrl + F** で検索、**Esc** で閉じます。項目をウィンドウの外へドラッグするとデスクトップに戻ります。共有ショートカットが元のファイルと同じ場合はコピーだけを取り除きます。

言語は **一般** で変更できます。**使い方** ではオフラインで操作例を確認できます。

**データと情報 → 更新を確認** を選択します。署名の検証とインストールに成功すると DeskNest が自動で再起動します。0.9.7 以前から更新する場合は、通知領域から一度終了して開き直してください。

## ソースからビルド

Windows x64 用の Rust、MSVC、Windows SDK をインストールし、リポジトリのルートで PowerShell から以下を実行します。

```powershell
.\build.ps1 -Test
```

`dist\DeskNest.exe --demo` でサンプルを試せます。異常終了後にフォルダーが非表示のままの場合はアプリを開き直すか、終了した状態で `dist\DeskNest.exe --restore-folders` を実行してください。

[GitHub · @Pathomkung](https://github.com/Pathomkung) · [คู่มือฉบับละเอียด (ไทย)](docs/Manual.th.md)
