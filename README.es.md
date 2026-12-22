# DeskNest 0.9.11

[ไทย](README.md) · [English](README.en.md) · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · **Español**

Organiza archivos, carpetas y accesos directos en el escritorio de Windows 11 x64. Arrastra un icono sobre otro para crear un grupo. Haz clic en el grupo para abrir una ventana pequeña a su lado.

[Última versión](https://github.com/Pathomkung/DeskNest/releases/latest)  ·  [Instalador](https://github.com/Pathomkung/DeskNest/releases/latest/download/DeskNest-Setup.exe)  ·  [Versión portátil](https://github.com/Pathomkung/DeskNest/releases/latest/download/DeskNest.exe)

<p align="center"><img src="docs/images/tools.png" width="350" alt="DeskNest · Tools"></p>

> **Cada grupo es una carpeta real.** Los elementos personales se mueven a ella y cambian de ruta. DeskNest copia los accesos .lnk y .url del escritorio público y conserva los originales para todas las cuentas.

## Primeros pasos

| Arrastra un icono sobre otro | Arrastra la esquina para cambiar el tamaño |
| :---: | :---: |
| ![Arrastra un icono sobre otro](icons/guide/group.gif) | ![Arrastra la esquina para cambiar el tamaño](icons/guide/resize.gif) |

Abre DeskNest y arrastra un icono sobre otro. Suelta el botón al ver el borde azul, escribe el nombre y pulsa **Enter**. Arrastra más elementos al grupo para añadirlos. Haz clic en un espacio vacío del grupo ampliado para ver todo o en un icono grande para abrirlo directamente. Arrastra la esquina inferior derecha para cambiar el tamaño.

## Visibilidad del nombre

Haz clic derecho en el icono de la bandeja del sistema y abre **Ajustes → Apariencia → Nombre del grupo**.

| Nombre del grupo | Visibilidad del nombre |
| --- | --- |
| **Siempre** | Muestra el nombre debajo del grupo de forma predeterminada. |
| **Oculto** | Oculta el nombre en el escritorio. |
| **Al pasar el cursor** | Muestra el nombre al situar el puntero sobre el grupo. Puedes bajar el puntero y hacer clic en el nombre. |

![Haz clic derecho en el icono de la bandeja del sistema y abre Ajustes → Apariencia → Nombre del grupo.](docs/images/appearance-es.png)

El ajuste se guarda al instante y se aplica a todos los grupos. **Mostrar nombres** controla por separado los nombres de archivo dentro de la ventana. Ajusta ambos tamaños de icono en **Ventana de grupo**.

## Gestión de grupos y actualizaciones

Pulsa **F2** para cambiar el nombre, **Ctrl + F** para buscar y **Esc** para cerrar. Arrastra un elemento fuera de la ventana para devolverlo al escritorio. Si un acceso público sigue siendo idéntico al original, solo se retira la copia.

Elige el idioma en **General**. En **Cómo usar** encontrarás ejemplos sin conexión.

Abre **Datos e información → Buscar ahora**. DeskNest verifica la firma y se reinicia si la instalación se completa correctamente. Si actualizas desde la versión 0.9.7 o una anterior, sal de DeskNest desde la bandeja del sistema y vuelve a abrirlo una vez.

## Compilar desde el código fuente

Instala Rust para Windows x64, MSVC y el SDK de Windows. Ejecuta el siguiente comando en PowerShell desde la raíz del repositorio.

```powershell
.\build.ps1 -Test
```

Usa `dist\DeskNest.exe --demo` para probar con archivos de ejemplo. Si las carpetas siguen ocultas después de un cierre inesperado, abre la aplicación de nuevo o ejecuta `dist\DeskNest.exe --restore-folders` con DeskNest cerrado.

[GitHub · @Pathomkung](https://github.com/Pathomkung) · [คู่มือฉบับละเอียด (ไทย)](docs/Manual.th.md)
