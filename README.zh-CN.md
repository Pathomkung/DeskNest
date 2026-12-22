# DeskNest 0.9.12

[ไทย](README.md) · [English](README.en.md) · **简体中文** · [日本語](README.ja.md) · [한국어](README.ko.md) · [Español](README.es.md)

在 Windows 11 x64 桌面上整理文件、文件夹和快捷方式。将两个图标拖到一起即可分组，单击分组可在旁边打开小窗口。

[最新版本](https://github.com/Pathomkung/DeskNest/releases/latest)  ·  [安装版](https://github.com/Pathomkung/DeskNest/releases/latest/download/DeskNest-Setup.exe)  ·  [便携版](https://github.com/Pathomkung/DeskNest/releases/latest/download/DeskNest.exe)

<p align="center"><img src="docs/images/tools.png" width="350" alt="DeskNest · Tools"></p>

> **每个分组都是一个真实文件夹。** 个人项目会移入其中，路径随之改变。公共桌面上的 .lnk 和 .url 快捷方式会复制到分组，原件仍可供所有账户使用。

## 快速上手

| 将一个图标拖到另一个图标上 | 拖动右下角调整大小 |
| :---: | :---: |
| ![将一个图标拖到另一个图标上](icons/guide/group.gif) | ![拖动右下角调整大小](icons/guide/resize.gif) |

启动 DeskNest，拖动图标，看到蓝色边框后松开鼠标。输入组名并按 **Enter**。将更多项目拖到分组上即可添加。单击放大分组的空白处查看全部内容，单击大图标可直接打开项目。拖动右下角可调整大小。

## 分组名称的显示方式

右键单击系统托盘图标，打开 **设置 → 外观 → 桌面分组名称**。

| 桌面分组名称 | 分组名称的显示方式 |
| --- | --- |
| **始终显示** | 默认在每个分组下方显示名称。 |
| **隐藏** | 在桌面上隐藏分组名称。 |
| **悬停时显示** | 将鼠标移到分组上即可显示名称。向下移到名称上仍可单击，移出分组后名称消失。 |

![右键单击系统托盘图标，打开 设置 → 外观 → 桌面分组名称。](docs/images/appearance-zh-CN.png)

此选项会立即保存并应用于所有分组。**显示图标名称** 单独控制弹窗中的文件名。两种图标的大小均可在 **分组窗口** 中调整。

## 管理分组和更新

按 **F2** 重命名，按 **Ctrl + F** 搜索，按 **Esc** 关闭。将项目拖出窗口可将其移回桌面。如果公共快捷方式的副本与原件一致，则只移除副本。

在 **常规** 中选择语言，在 **使用指南** 中查看离线演示。

选择 **数据与关于 → 检查更新**。DeskNest 会验证签名，安装成功后自动重启。从 0.9.7 或更早版本升级时，请从系统托盘退出并重新打开一次。

## 从源码构建

安装适用于 Windows x64 的 Rust、MSVC 和 Windows SDK，在项目根目录的 PowerShell 中运行以下命令。

```powershell
.\build.ps1 -Test
```

运行 `dist\DeskNest.exe --demo` 试用示例文件。如果异常退出后文件夹仍被隐藏，请重新打开应用，或在应用关闭时运行 `dist\DeskNest.exe --restore-folders`。

[GitHub · @Pathomkung](https://github.com/Pathomkung) · [คู่มือฉบับละเอียด (ไทย)](docs/Manual.th.md)
