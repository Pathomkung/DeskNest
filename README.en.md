# DeskNest 0.9.12

[ไทย](README.md) · **English** · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Español](README.es.md)

Organize files, folders and shortcuts on your Windows 11 x64 desktop. Drag two icons together, then click the group to open a small window beside it.

[Latest release](https://github.com/Pathomkung/DeskNest/releases/latest)  ·  [Installer](https://github.com/Pathomkung/DeskNest/releases/latest/download/DeskNest-Setup.exe)  ·  [Portable app](https://github.com/Pathomkung/DeskNest/releases/latest/download/DeskNest.exe)

<p align="center"><img src="docs/images/tools.png" width="350" alt="DeskNest · Tools"></p>

> **Each group is a real folder.** Personal items move into it, so their paths change. DeskNest copies .lnk and .url shortcuts from the Public Desktop, keeping the originals available to every account.

## Get started

| Drop one icon onto another | Drag the corner to resize |
| :---: | :---: |
| ![Drop one icon onto another](icons/guide/group.gif) | ![Drag the corner to resize](icons/guide/resize.gif) |

Launch DeskNest. Drag one desktop icon onto another, release when the blue outline appears, name the group and press **Enter**. Drop more items onto the group to add them. Click empty space inside an expanded group to see everything, or click a large icon to open it directly. Drag the lower-right corner to resize.

## Group name visibility

Right-click the tray icon and open **Settings → Appearance → Desktop group name**.

| Desktop group name | Group name visibility |
| --- | --- |
| **Always** | Show the name below each group by default. |
| **Hidden** | Keep the name hidden on the desktop. |
| **On hover** | Point at a group to reveal its name. You can move down to click the name before leaving the group. |

![Right-click the tray icon and open Settings → Appearance → Desktop group name.](docs/images/appearance-en.png)

The choice applies to every group and saves immediately. **Show icon labels** controls filenames inside the popup separately. Change both icon sizes under **Group window**.

## Manage groups and updates

Press **F2** to rename, **Ctrl + F** to search and **Esc** to close. Drag an item out to return it to the desktop. Removing an unchanged public shortcut copy leaves the shared original in place.

Choose a language under **General**. Open **How to use** for offline demonstrations.

Select **Data & about → Check now**. DeskNest verifies the signature and restarts after a successful update. When upgrading from 0.9.7 or earlier, quit from the system tray and reopen once.

## Build from source

Install Rust for Windows x64 with MSVC and the Windows SDK. Run this in PowerShell from the repository root.

```powershell
.\build.ps1 -Test
```

Run `dist\DeskNest.exe --demo` to try sample files. If folders remain hidden after an unexpected exit, reopen the app or run `dist\DeskNest.exe --restore-folders` while DeskNest is closed.

[GitHub · @Pathomkung](https://github.com/Pathomkung) · [คู่มือฉบับละเอียด (ไทย)](docs/Manual.th.md)
