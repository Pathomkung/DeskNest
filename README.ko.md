# DeskNest 0.9.13

[ไทย](README.md) · [English](README.en.md) · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · **한국어** · [Español](README.es.md)

Windows 11 x64 바탕 화면에서 파일, 폴더, 바로 가기를 그룹으로 정리하세요. 두 아이콘을 겹쳐 그룹을 만들고 클릭하면 옆에 작은 창이 열립니다.

[최신 버전](https://github.com/Pathomkung/DeskNest/releases/latest)  ·  [설치 파일](https://github.com/Pathomkung/DeskNest/releases/latest/download/DeskNest-Setup.exe)  ·  [포터블 버전](https://github.com/Pathomkung/DeskNest/releases/latest/download/DeskNest.exe)

<p align="center"><img src="docs/images/tools.png" width="350" alt="DeskNest · Tools"></p>

> **그룹은 실제 폴더입니다.** 개인 항목은 그룹 안으로 이동하므로 경로가 바뀝니다. 공용 바탕 화면의 .lnk 및 .url 바로 가기는 복사되며 모든 계정에서 원본을 계속 사용할 수 있습니다.

## 시작하기

| 아이콘을 다른 아이콘 위에 놓기 | 모서리를 끌어 크기 조절하기 |
| :---: | :---: |
| ![아이콘을 다른 아이콘 위에 놓기](icons/guide/group.gif) | ![모서리를 끌어 크기 조절하기](icons/guide/resize.gif) |

DeskNest를 실행하고 바탕 화면 아이콘을 다른 아이콘 위로 끌어 파란 테두리가 나타나면 놓으세요. 그룹 이름을 입력하고 **Enter**를 누르세요. 그룹 위에 항목을 놓으면 추가됩니다. 확장된 그룹의 빈 곳을 클릭하면 전체 목록이 열리고 큰 아이콘을 클릭하면 해당 항목이 바로 열립니다. 오른쪽 아래 모서리를 끌어 크기를 조절하세요.

## 그룹 이름 표시 방식

시스템 트레이 아이콘을 마우스 오른쪽 버튼으로 클릭하고 **설정 → 모양 → 바탕 화면 그룹 이름** 을 여세요.

| 바탕 화면 그룹 이름 | 그룹 이름 표시 방식 |
| --- | --- |
| **항상 표시** | 기본값으로 그룹 아래에 이름을 항상 표시합니다. |
| **숨기기** | 바탕 화면에서 그룹 이름을 숨깁니다. |
| **마우스를 올릴 때** | 그룹에 마우스를 올릴 때 이름을 표시합니다. 포인터를 아래로 움직여 이름을 클릭할 수도 있습니다. |

![시스템 트레이 아이콘을 마우스 오른쪽 버튼으로 클릭하고 설정 → 모양 → 바탕 화면 그룹 이름 을 여세요.](docs/images/appearance-ko.png)

모든 그룹에 즉시 적용되고 자동으로 저장됩니다. 팝업 안의 파일 이름은 **아이콘 이름 표시** 에서 따로 설정합니다. **그룹 창** 에서 두 아이콘 크기를 각각 조절할 수 있습니다.

## 그룹 관리 및 업데이트

**F2** 로 이름을 바꾸고 **Ctrl + F** 로 검색하세요. **Esc** 로 닫습니다. 창 밖으로 항목을 끌면 바탕 화면으로 돌아갑니다. 공용 바로 가기가 원본과 같으면 복사본만 제거합니다.

**일반** 에서 언어를 변경하고 **사용 방법** 에서 오프라인으로 예시를 볼 수 있습니다.

**데이터 및 정보 → 업데이트 확인** 을 선택하세요. 서명을 확인하고 설치에 성공하면 DeskNest가 자동으로 다시 시작됩니다. 0.9.7 이하에서 업데이트하는 경우 시스템 트레이에서 종료한 후 한 번 다시 여세요.

## 소스에서 빌드

Windows x64용 Rust, MSVC, Windows SDK를 설치한 후 저장소 루트에서 PowerShell로 다음 명령을 실행하세요.

```powershell
.\build.ps1 -Test
```

`dist\DeskNest.exe --demo` 로 예제 파일을 사용해 보세요. 비정상 종료 후 폴더가 계속 숨겨져 있으면 앱을 다시 열거나 종료한 상태에서 `dist\DeskNest.exe --restore-folders` 를 실행하세요.

[GitHub · @Pathomkung](https://github.com/Pathomkung) · [คู่มือฉบับละเอียด (ไทย)](docs/Manual.th.md)
