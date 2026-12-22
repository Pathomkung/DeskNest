//! Static UI strings only. Never translate user file names.
use std::sync::atomic::{AtomicUsize, Ordering};
pub const LANGUAGES: [&str; 6] = ["ไทย", "English", "简体中文", "日本語", "한국어", "Español"];
static LANGUAGE: AtomicUsize = AtomicUsize::new(0);
pub fn select(index: usize) {
    LANGUAGE.store(
        if index < LANGUAGES.len() { index } else { 0 },
        Ordering::Relaxed,
    );
}
pub fn tr(key: &str) -> &str {
    translate(key, LANGUAGE.load(Ordering::Relaxed))
}
fn translate(key: &str, index: usize) -> &str {
    if index == 0 {
        return key;
    }
    let values: [&str; LANGUAGES.len() - 1] = match key {
        "พื้นที่ว่างไม่พอสำหรับขนาดนี้" => {
            [
                "Not enough room for this size",
                "空间不足",
                "空きスペースがありません",
                "공간이 부족합니다",
                "No hay espacio para este tamaño",
            ]
        }
        "มุมกลุ่มบน Desktop" => [
            "Desktop group corners",
            "桌面分组圆角",
            "デスクトップの角丸",
            "바탕 화면 그룹 모서리",
            "Esquinas del grupo",
        ],
        "ไอคอนในกลุ่มบน Desktop" => [
            "Desktop group icons",
            "桌面分组图标",
            "デスクトップのアイコン",
            "바탕 화면 그룹 아이콘",
            "Iconos del escritorio",
        ],
        "ไอคอนในหน้าต่างกลุ่ม" => [
            "Group window icons",
            "分组窗口图标",
            "グループ内のアイコン",
            "그룹 창 아이콘",
            "Iconos de la ventana",
        ],
        "ทั่วไป" => ["General", "常规", "一般", "일반", "General"],
        "เลือกสิ่งที่ให้ DeskNest ทำเมื่อเปิดโปรแกรมและใช้งาน Desktop" => {
            [
                "Startup and desktop options",
                "启动和桌面选项",
                "起動とデスクトップの設定",
                "시작 및 바탕 화면 옵션",
                "Inicio y escritorio",
            ]
        }
        "ชื่อกลุ่มบน Desktop" => [
            "Desktop group name",
            "桌面分组名称",
            "デスクトップのグループ名",
            "바탕 화면 그룹 이름",
            "Nombre del grupo",
        ],
        "แสดงเสมอ" => ["Always", "始终显示", "常に表示", "항상 표시", "Siempre"],
        "ซ่อน" => ["Hidden", "隐藏", "非表示", "숨기기", "Oculto"],
        "เมื่อชี้เมาส์" => [
            "On hover",
            "悬停时显示",
            "マウスオーバー",
            "마우스를 올릴 때",
            "Al pasar el cursor",
        ],
        "รูปลักษณ์" => ["Appearance", "外观", "外観", "모양", "Apariencia"],
        "ปรับธีมไอคอนกลุ่มบน Desktop และหน้าต่างกลุ่ม" => {
            [
                "Customize group icons and windows",
                "自定义分组图标和窗口",
                "グループのアイコンとウィンドウ",
                "그룹 아이콘 및 창 설정",
                "Iconos y ventanas de grupo",
            ]
        }
        "การทำงาน" => ["Behavior", "行为", "操作", "동작", "Comportamiento"],
        "ตั้งค่าการลาก การกดค้าง และการเปลี่ยนหน้า" => {
            [
                "Dragging, long press and paging",
                "拖动、长按和翻页",
                "ドラッグ、長押し、ページ移動",
                "끌기, 길게 누르기 및 페이지",
                "Arrastre, pulsación larga y páginas",
            ]
        }
        "หน้าต่างกลุ่ม" => [
            "Group window",
            "分组窗口",
            "グループウィンドウ",
            "그룹 창",
            "Ventana de grupo",
        ],
        "ปรับขนาด มุม สีขอบ และภาพเคลื่อนไหว" => {
            [
                "Size, corners, border and animations",
                "大小、圆角、边框和动画",
                "サイズ、角、枠線、アニメーション",
                "크기, 모서리, 테두리 및 애니메이션",
                "Tamaño, esquinas, borde y animaciones",
            ]
        }
        "แป้นพิมพ์ลัด" => {
            ["Shortcuts", "快捷键", "ショートカット", "단축키", "Atajos"]
        }
        "ใช้คำสั่งเหล่านี้เมื่อหน้าต่างกลุ่มเปิดอยู่" => {
            [
                "Available while a group is open",
                "打开分组时可用",
                "グループ表示中に使えるキー",
                "그룹이 열려 있을 때 사용 가능",
                "Disponibles con un grupo abierto",
            ]
        }
        "ข้อมูลและเกี่ยวกับ" => [
            "Data & about",
            "数据与关于",
            "データと情報",
            "데이터 및 정보",
            "Datos e información",
        ],
        "ข้อมูลโปรแกรมและการคืนค่าเริ่มต้น" => {
            [
                "App details, updates and defaults",
                "应用信息、更新和重置",
                "アプリ情報、更新、初期化",
                "앱 정보, 업데이트 및 초기화",
                "Aplicación, actualizaciones y ajustes",
            ]
        }
        "ตั้งค่าโหมดทดลอง" => [
            "Demo settings",
            "演示设置",
            "デモ設定",
            "데모 설정",
            "Ajustes de prueba",
        ],
        "การตั้งค่า" => ["Settings", "设置", "設定", "설정", "Ajustes"],
        "วิธีใช้งาน" => {
            ["How to use", "使用指南", "使い方", "사용 방법", "Cómo usar"]
        }
        "จัดกลุ่มบน Desktop ใน 3 ขั้นตอน" => [
            "Desktop groups in three steps",
            "三步整理桌面",
            "3 ステップでデスクトップを整理",
            "세 단계로 바탕 화면 정리하기",
            "Grupos de escritorio en tres pasos",
        ],
        "พัก GIF" => [
            "Pause GIFs",
            "暂停 GIF",
            "GIF を一時停止",
            "GIF 일시 정지",
            "Pausar GIF",
        ],
        "เล่น GIF" => [
            "Play GIFs",
            "播放 GIF",
            "GIF を再生",
            "GIF 재생",
            "Reproducir GIF",
        ],
        "ลากไอคอนบน Desktop ไปวางทับอีกไอคอน" => {
            [
                "Drag one desktop icon onto another.",
                "将一个桌面图标拖到另一个图标上。",
                "デスクトップのアイコンを別のアイコンに重ねます。",
                "바탕 화면 아이콘을 다른 아이콘 위에 놓으세요.",
                "Arrastra un icono del escritorio sobre otro.",
            ]
        }
        "ทั้งสองรายการจะย้ายเข้าโฟลเดอร์กลุ่มจริง" => {
            [
                "Both items move into a real folder.",
                "两个项目都会移入实际文件夹。",
                "両方の項目が実際のフォルダーに移動します。",
                "두 항목 모두 실제 폴더로 이동합니다.",
                "Ambos elementos se mueven a una carpeta real.",
            ]
        }
        "เปิดกลุ่ม" => [
            "Open a group",
            "打开分组",
            "グループを開く",
            "그룹 열기",
            "Abrir un grupo",
        ],
        "คลิกชื่อกลุ่มเพื่อดูรายการ แล้วคลิกไอคอนเพื่อเปิด" => {
            [
                "Click the group name, then click an item to open it.",
                "点击组名查看内容，再点击图标打开项目。",
                "グループ名をクリックし、開きたい項目をクリックします。",
                "그룹 이름을 클릭한 다음 열 항목을 클릭하세요.",
                "Haz clic en el nombre del grupo y luego en un elemento para abrirlo.",
            ]
        }
        "ลากรายการออกนอกหน้าต่างเพื่อคืนไปยัง Desktop" => {
            [
                "Drag an item out to return it to the desktop.",
                "将项目拖出窗口即可移回桌面。",
                "項目をウィンドウの外にドラッグするとデスクトップに戻せます。",
                "항목을 창 밖으로 끌어 바탕 화면으로 되돌리세요.",
                "Arrastra un elemento fuera de la ventana para devolverlo al escritorio.",
            ]
        }
        "ปรับขนาดกลุ่ม" => [
            "Resize a group",
            "调整分组大小",
            "サイズを変更する",
            "그룹 크기 조절",
            "Cambiar el tamaño",
        ],
        "ชี้ที่กลุ่มแล้วลากมุมขวาล่างเพื่อปรับขนาด" => {
            [
                "Point to the group and drag its lower-right corner.",
                "将鼠标移到分组上，拖动右下角调整大小。",
                "グループにポインターを合わせ、右下隅をドラッグします。",
                "그룹에 마우스를 올리고 오른쪽 아래 모서리를 드래그하세요.",
                "Sitúa el cursor sobre el grupo y arrastra la esquina inferior derecha.",
            ]
        }
        "ปล่อยเพื่อจัดเข้ากริด หรือกด Esc เพื่อยกเลิก" => {
            [
                "Release to snap to the grid or press Esc to cancel.",
                "松开以对齐网格，或按 Esc 取消。",
                "放すとグリッドに揃います。Esc でキャンセルします。",
                "놓으면 격자에 맞춰집니다. Esc 키로 취소하세요.",
                "Suelta para ajustar a la cuadrícula o pulsa Esc para cancelar.",
            ]
        }
        "งาน" => ["Work", "工作", "仕事", "업무", "Trabajo"],
        "รูปภาพ" => ["Photos", "图片", "写真", "사진", "Fotos"],
        "วิดีโอ" => ["Videos", "视频", "動画", "동영상", "Vídeos"],
        "โปรเจกต์" => ["Projects", "项目", "プロジェクト", "프로젝트", "Proyectos"],
        "ธีม" => ["Theme", "主题", "テーマ", "테마", "Tema"],
        "ใช้สีเน้นของ Windows" => [
            "Windows accent color",
            "Windows 强调色",
            "Windows のアクセント色",
            "Windows 강조 색",
            "Color de Windows",
        ],
        "เปลี่ยนสีจุดบอกหน้าและกรอบที่เลือกตามระบบ" => {
            [
                "Use the system color for page dots and selection",
                "页码和选框跟随系统颜色",
                "ページと選択枠にシステム色を使用",
                "페이지와 선택 영역에 시스템 색 사용",
                "Usar el color del sistema para páginas y selección",
            ]
        }
        "แสดงชื่อใต้ไอคอน" => [
            "Show icon labels",
            "显示图标名称",
            "アイコン名を表示",
            "아이콘 이름 표시",
            "Mostrar nombres",
        ],
        "แสดงชื่อไฟล์และโฟลเดอร์ในกลุ่ม" => {
            [
                "Show file and folder names in groups",
                "显示分组中的文件和文件夹名称",
                "ファイルとフォルダーの名前を表示",
                "그룹의 파일 및 폴더 이름 표시",
                "Ver nombres de archivos y carpetas",
            ]
        }
        "ความโปร่งใส" => [
            "Transparency",
            "透明度",
            "透明度",
            "투명도",
            "Transparencia",
        ],
        "ความเบลอ" => ["Blur", "模糊", "ぼかし", "흐림", "Desenfoque"],
        "เปิด" => ["On", "开", "オン", "켬", "Sí"],
        "ปิด" => ["Off", "关", "オフ", "끔", "No"],
        "ขอบหน้าต่าง" => ["Border", "边框", "枠線", "테두리", "Borde"],
        "ตามธีม" => ["Theme", "跟随主题", "テーマ", "테마", "Tema"],
        "เลือกสี…" => [
            "Pick color…",
            "选择颜色…",
            "色を選択…",
            "색 선택…",
            "Elegir color…",
        ],
        "แก้ไข…" => ["Edit…", "编辑…", "編集…", "편집…", "Editar…"],
        "ขนาดหน้าต่าง" => {
            ["Window size", "窗口大小", "サイズ", "창 크기", "Tamaño"]
        }
        "เล็ก" => ["Small", "小", "小", "작게", "Pequeña"],
        "ปกติ" => ["Normal", "中", "中", "보통", "Normal"],
        "ใหญ่" => ["Large", "大", "大", "크게", "Grande"],
        "ความโค้งของมุม" => {
            ["Corners", "圆角", "角の丸み", "모서리", "Esquinas"]
        }
        "โค้งน้อย" => ["Slight", "小", "弱", "약하게", "Suaves"],
        "มาตรฐาน" => ["Default", "标准", "標準", "기본", "Normal"],
        "โค้งมาก" => ["Round", "大", "強", "둥글게", "Redondas"],
        "ปิดเมื่อคลิกด้านนอก" => [
            "Click outside to close",
            "点击外部关闭",
            "外側のクリックで閉じる",
            "바깥 클릭 시 닫기",
            "Cerrar al hacer clic fuera",
        ],
        "ปิดหน้าต่างกลุ่มเมื่อสลับไปทำงานในแอปอื่น" => {
            [
                "Close the group when switching apps",
                "切换应用时关闭分组",
                "アプリ切替時に閉じる",
                "앱 전환 시 그룹 닫기",
                "Cerrar el grupo al cambiar de aplicación",
            ]
        }
        "ภาพเคลื่อนไหว" => [
            "Animations",
            "动画",
            "アニメーション",
            "애니메이션",
            "Animaciones",
        ],
        "ขยายและยุบหน้าต่างกลุ่ม เลื่อนหน้า ตามการตั้งค่าของ Windows" => {
            [
                "Animate groups and pages when Windows allows motion",
                "遵循 Windows 动画设置",
                "Windows の設定に従って開閉とページ移動をアニメーション化",
                "Windows 설정에 따라 그룹 및 페이지 전환 효과 사용",
                "Animar grupos y páginas según Windows",
            ]
        }
        "แสดงกลุ่มทั้งหมดเมื่อเปิดโปรแกรม" => {
            [
                "Show groups at startup",
                "启动时显示所有分组",
                "起動時に一覧を表示",
                "시작 시 그룹 표시",
                "Ver grupos al iniciar",
            ]
        }
        "หากปิดไว้ โปรแกรมจะเริ่มทำงานในถาดระบบข้างนาฬิกา" => {
            [
                "Otherwise start in the system tray",
                "关闭后在系统托盘启动",
                "オフの場合はトレイで起動",
                "끄면 시스템 트레이에서 시작",
                "Al desactivar, iniciar en la bandeja",
            ]
        }
        "คลิกกลุ่มครั้งเดียวเพื่อเปิด" => [
            "Open groups with one click",
            "单击打开分组",
            "シングルクリックで開く",
            "한 번 클릭으로 열기",
            "Abrir grupos con un clic",
        ],
        "ปิดตัวเลือกนี้เพื่อใช้การเปิดโฟลเดอร์แบบปกติของ Windows" => {
            [
                "Turn off to use standard Windows folder behavior",
                "关闭后使用 Windows 默认方式",
                "オフで Windows 標準の動作を使用",
                "끄면 Windows 기본 폴더 동작 사용",
                "Desactivar para usar el modo de Windows",
            ]
        }
        "พักการจัดกลุ่มบน Desktop" => [
            "Pause desktop grouping",
            "暂停桌面分组",
            "グループ化を一時停止",
            "그룹화 일시 중지",
            "Pausar agrupación",
        ],
        "หยุดรับคลิกและการลากทับกันจนกว่าจะเปิดใช้ใหม่ ยังเข้ากลุ่มทางถาดระบบได้" => {
            [
                "Disable clicks and drops. Groups remain available from the tray.",
                "暂停点击和拖放，仍可从托盘访问",
                "クリックとドラッグを停止。トレイからは利用可能",
                "클릭과 놓기를 중지합니다. 트레이에서 계속 이용할 수 있습니다.",
                "Desactivar clics y arrastre. Acceso desde la bandeja.",
            ]
        }
        "กลุ่มบน Desktop" => [
            "Desktop groups",
            "桌面分组",
            "デスクトップのグループ",
            "바탕 화면 그룹",
            "Grupos del escritorio",
        ],
        "ดูรายการกลุ่มและเลือกไอคอนเพื่อสร้างกลุ่มใหม่" => {
            [
                "Browse groups or select icons to create one",
                "浏览分组或选择图标创建分组",
                "一覧から表示またはアイコンを選んで作成",
                "그룹을 보거나 아이콘을 선택하여 만들기",
                "Ver grupos o elegir iconos para crear uno",
            ]
        }
        "ดูกลุ่มทั้งหมด" => [
            "All groups",
            "所有分组",
            "すべて表示",
            "모든 그룹",
            "Ver grupos",
        ],
        "ถามก่อนย้ายเข้ากลุ่มเดิม" => [
            "Confirm before adding",
            "移入分组前确认",
            "追加前に確認",
            "추가 전 확인",
            "Confirmar al añadir",
        ],
        "เมื่อปิดไว้ ให้วางบนกลุ่มที่ระบุได้ชัดเจนเพื่อย้ายทันที" => {
            [
                "Turn off to move items immediately on drop",
                "关闭后拖放即可移入",
                "オフでドロップ時に即移動",
                "끄면 놓는 즉시 이동",
                "Desactivar para mover al soltar",
            ]
        }
        "ลากออกเพื่อคืนรายการ" => [
            "Drag out to restore",
            "拖出以还原",
            "ドラッグで戻す",
            "끌어서 복원",
            "Arrastrar para devolver",
        ],
        "ปล่อยไฟล์นอกหน้าต่างกลุ่มเพื่อย้ายกลับไปที่ Desktop" => {
            [
                "Drop outside the group to return items to the desktop",
                "拖到分组外以移回桌面",
                "外にドロップしてデスクトップに戻す",
                "그룹 밖에 놓아 바탕 화면으로 이동",
                "Soltar fuera del grupo para devolver al escritorio",
            ]
        }
        "กดค้างเพื่อแก้ไขกลุ่ม" => [
            "Hold to edit",
            "长按编辑",
            "長押しで編集",
            "길게 눌러 편집",
            "Mantener para editar",
        ],
        "กดที่ไอคอนค้างไว้ครึ่งวินาทีเพื่อเปลี่ยนชื่อหรือนำรายการออก" => {
            [
                "Hold for half a second to rename or remove items",
                "按住半秒可重命名或移出",
                "0.5 秒長押しで名前変更や取り出し",
                "0.5초간 눌러 이름 변경 또는 제거",
                "Mantener medio segundo para renombrar o quitar",
            ]
        }
        "เปลี่ยนหน้าด้วยล้อเมาส์" => [
            "Scroll to change pages",
            "滚轮翻页",
            "ホイールでページ移動",
            "휠로 페이지 이동",
            "Páginas con la rueda",
        ],
        "เลื่อนขึ้นหรือลงเพื่อดูไอคอนอีกหน้าหนึ่ง" => {
            [
                "Scroll up or down to see more icons",
                "上下滚动查看更多图标",
                "上下にスクロールして表示",
                "위아래로 스크롤하여 더 보기",
                "Desplazarse para ver más iconos",
            ]
        }
        "กด Shift ค้างก่อนเริ่มลากเพื่อใช้การลากของ Windows เฉพาะครั้งนั้น" => {
            [
                "Hold Shift before dragging to use Windows drag and drop once",
                "拖动前按住 Shift 可临时使用 Windows 拖放",
                "Shift を押しながらドラッグすると一度だけ Windows 標準の操作",
                "Shift를 누르고 끌면 Windows 기본 끌기 사용",
                "Mantén Mayús al arrastrar para usar el modo de Windows",
            ]
        }
        "เปิดการตั้งค่า" => [
            "Open settings",
            "打开设置",
            "設定を開く",
            "설정 열기",
            "Abrir ajustes",
        ],
        "แก้ไขชื่อกลุ่ม" => [
            "Rename group",
            "重命名分组",
            "名前を変更",
            "그룹 이름 변경",
            "Renombrar grupo",
        ],
        "ค้นหารายการในโฟลเดอร์ปัจจุบัน" => {
            [
                "Search current folder",
                "搜索当前文件夹",
                "フォルダー内を検索",
                "현재 폴더 검색",
                "Buscar en la carpeta",
            ]
        }
        "เลิกทำการเพิ่มล่าสุด" => [
            "Undo last addition",
            "撤销上次添加",
            "追加を取り消す",
            "마지막 추가 취소",
            "Deshacer última adición",
        ],
        "เปลี่ยนหน้า" => [
            "Change page",
            "翻页",
            "ページ移動",
            "페이지 이동",
            "Cambiar página",
        ],
        "ย้ายไอคอนที่เลือก" => [
            "Move selected icon",
            "移动所选图标",
            "選択アイコンを移動",
            "선택한 아이콘 이동",
            "Mover icono seleccionado",
        ],
        "Alt + ลูกศร" => [
            "Alt + arrows",
            "Alt + 方向键",
            "Alt + 矢印",
            "Alt + 방향키",
            "Alt + flechas",
        ],
        "เลื่อนโฟกัสไปยังปุ่มหรือไอคอน" => {
            [
                "Focus next button or icon",
                "切换按钮或图标焦点",
                "次のボタンやアイコンへ",
                "다음 버튼 또는 아이콘",
                "Pasar al siguiente control",
            ]
        }
        "รีเฟรชรายการและรูปไอคอน" => [
            "Refresh items and icons",
            "刷新项目和图标",
            "項目とアイコンを更新",
            "항목과 아이콘 새로 고침",
            "Actualizar elementos e iconos",
        ],
        "ย้อนกลับจากโฟลเดอร์ย่อย" => [
            "Leave subfolder",
            "返回上级",
            "上に戻る",
            "상위 폴더로",
            "Salir de la subcarpeta",
        ],
        "ยกเลิกการลากหรือปิดหน้าต่าง" => [
            "Cancel drag or close window",
            "取消拖动或关闭窗口",
            "ドラッグ中止または閉じる",
            "끌기 취소 또는 창 닫기",
            "Cancelar arrastre o cerrar",
        ],
        "ข้อมูลของคุณ" => [
            "Your data",
            "您的数据",
            "データについて",
            "내 데이터",
            "Tus datos",
        ],
        "แต่ละกลุ่มเป็นโฟลเดอร์จริงบน Desktop ไฟล์จะย้ายตามรายการที่คุณจัดกลุ่ม" => {
            [
                "Grouping moves selected items into real folders on your desktop.",
                "分组会把所选项目移入桌面上的真实文件夹。",
                "選択した項目はデスクトップ上の実際のフォルダーに移動します。",
                "선택한 항목을 바탕 화면의 실제 폴더로 이동합니다.",
                "Los elementos se mueven a carpetas reales del escritorio.",
            ]
        }
        "การตั้งค่าและลำดับไอคอนเก็บไว้ในบัญชี Windows นี้" => {
            [
                "Settings and icon order are stored in this Windows account.",
                "设置和图标顺序保存在此 Windows 账户。",
                "設定と順序はこの Windows アカウントに保存されます。",
                "설정과 순서는 이 Windows 계정에 저장됩니다.",
                "Los ajustes y el orden se guardan en esta cuenta de Windows.",
            ]
        }
        "คืนค่าเริ่มต้น" => [
            "Reset settings",
            "恢复默认设置",
            "設定をリセット",
            "설정 초기화",
            "Restablecer ajustes",
        ],
        "รีเซ็ตเฉพาะการตั้งค่า กลุ่มและไฟล์ของคุณจะยังอยู่ครบ" => {
            [
                "Keep all groups and files. Only preferences will reset.",
                "仅重置设置，保留分组和文件。",
                "設定のみ初期化し、グループとファイルは保持します。",
                "그룹과 파일을 유지하고 설정만 초기화합니다.",
                "Se conservarán todos los grupos y archivos.",
            ]
        }
        "คืนค่าเริ่มต้น…" => {
            ["Reset…", "重置…", "リセット…", "초기화…", "Restablecer…"]
        }
        "คืนการตั้งค่า DeskNest ทั้งหมดเป็นค่าเริ่มต้นหรือไม่\nกลุ่มและไฟล์ของคุณจะยังอยู่เหมือนเดิม" => {
            [
                "Reset all DeskNest settings? Groups and files will be kept.",
                "重置所有设置并保留分组和文件？",
                "設定を初期化しますか？グループとファイルは保持されます。",
                "설정을 초기화할까요? 그룹과 파일은 유지됩니다.",
                "¿Restablecer ajustes? Se conservarán los grupos y archivos.",
            ]
        }
        "ลบกลุ่มเปล่า “{title}” ออกจาก Desktop หรือไม่" => {
            [
                "Delete empty group “{title}” from the desktop?",
                "从桌面删除空分组“{title}”？",
                "空のグループ「{title}」を削除しますか？",
                "빈 그룹 “{title}”을 삭제할까요?",
                "¿Eliminar el grupo vacío «{title}»?",
            ]
        }
        "ลบกลุ่มเปล่า" => [
            "Delete empty group",
            "删除空分组",
            "空のグループを削除",
            "빈 그룹 삭제",
            "Eliminar grupo vacío",
        ],
        "สร้างกลุ่มใหม่" => [
            "New group",
            "新建分组",
            "新規グループ",
            "새 그룹",
            "Nuevo grupo",
        ],
        "เลือกไอคอนเพื่อสร้างกลุ่ม" => [
            "Choose icons to group",
            "选择图标分组",
            "アイコンを選んで作成",
            "아이콘으로 그룹 만들기",
            "Elegir iconos para agrupar",
        ],
        "ตั้งค่า DeskNest…" => [
            "DeskNest settings…",
            "DeskNest 设置…",
            "DeskNest 設定…",
            "DeskNest 설정…",
            "Ajustes de DeskNest…",
        ],
        "ออกจาก DeskNest" => [
            "Exit DeskNest",
            "退出 DeskNest",
            "DeskNest を終了",
            "DeskNest 종료",
            "Salir de DeskNest",
        ],
        "ปล่อยเพื่อย้ายกลับไปที่ Desktop" => [
            "Release to return to desktop",
            "松开以移回桌面",
            "放すとデスクトップに戻る",
            "놓으면 바탕 화면으로 이동",
            "Soltar para devolver al escritorio",
        ],
        "เสร็จ" => ["Done", "完成", "完了", "완료", "Listo"],
        "สร้างกลุ่มเปล่า" => [
            "Empty group",
            "空分组",
            "空のグループ",
            "빈 그룹",
            "Grupo vacío",
        ],
        "เลือกไอคอน" => [
            "Pick icons",
            "选择图标",
            "アイコン選択",
            "아이콘 선택",
            "Elegir iconos",
        ],
        "กลุ่มทั้งหมด" => [
            "All groups",
            "所有分组",
            "一覧",
            "모든 그룹",
            "Todos los grupos",
        ],
        "ยกเลิก" => ["Cancel", "取消", "キャンセル", "취소", "Cancelar"],
        "สร้างกลุ่ม" => [
            "Create group",
            "创建分组",
            "作成",
            "그룹 만들기",
            "Crear grupo",
        ],
        "คัดลอกทางลัดส่วนกลาง ย้ายเฉพาะรายการส่วนตัว" => {
            [
                "Copy shared shortcuts and move personal items",
                "复制公共快捷方式，移动个人项目",
                "共有ショートカットはコピーし、個人の項目は移動します",
                "공용 바로 가기는 복사하고 개인 항목은 이동합니다",
                "Copiar accesos compartidos y mover elementos personales",
            ]
        }
        "เลือกไฟล์บน Desktop ของคุณ หรือทางลัด .lnk และ .url บน Public Desktop" => {
            [
                "Choose personal desktop items or public .lnk and .url shortcuts",
                "请选择个人桌面项目或公共桌面的 .lnk 和 .url 快捷方式",
                "個人のデスクトップ項目または共有の .lnk と .url を選んでください",
                "개인 바탕 화면 항목이나 공용 .lnk 및 .url 바로 가기를 선택하세요",
                "Elige elementos del escritorio personal o accesos públicos .lnk y .url",
            ]
        }
        "ย้ายเข้ากลุ่ม" => [
            "Move to group",
            "移入分组",
            "移動",
            "그룹으로 이동",
            "Mover al grupo",
        ],
        "ถัดไป" => ["Next", "下一步", "次へ", "다음", "Siguiente"],
        "จัดกลุ่ม" => ["Group", "分组", "まとめる", "그룹화", "Agrupar"],
        "เพิ่มรายการ" => {
            ["Add items", "添加项目", "項目を追加", "항목 추가", "Añadir"]
        }
        "เลิกทำ" => ["Undo", "撤销", "元に戻す", "취소", "Deshacer"],
        "ไม่พบรายการที่ค้นหา" => [
            "No matches",
            "未找到结果",
            "一致なし",
            "검색 결과 없음",
            "Sin resultados",
        ],
        "โฟลเดอร์นี้ว่างอยู่" => [
            "Empty folder",
            "空文件夹",
            "空のフォルダー",
            "빈 폴더",
            "Carpeta vacía",
        ],
        "การตั้งค่า DeskNest" => [
            "DeskNest settings",
            "DeskNest 设置",
            "DeskNest 設定",
            "DeskNest 설정",
            "Ajustes de DeskNest",
        ],
        "โปรดเปิด DeskNest ใหม่อีกครั้ง" => [
            "Restart DeskNest",
            "请重启 DeskNest",
            "DeskNest を再起動",
            "DeskNest 다시 시작",
            "Reinicia DeskNest",
        ],
        "ลากไอคอนบน Desktop ทับกัน แล้วปล่อยเมื่อเห็นสีฟ้า เพื่อตั้งชื่อกลุ่มแรก" => {
            [
                "Drag icons together and release on blue.",
                "将图标重叠，变蓝后松开。",
                "アイコンを重ねて青くなったら放します。",
                "아이콘이 겹쳐 파란색이 되면 놓으세요.",
                "Superpón iconos y suelta al ver azul.",
            ]
        }
        "ลากทับกัน หรือเลือกอย่างน้อยสองรายการจาก Desktop" => {
            [
                "Select at least two desktop icons",
                "请至少选择两个桌面图标",
                "アイコンを2個以上選択",
                "아이콘을 두 개 이상 선택",
                "Elige dos iconos o más",
            ]
        }
        "ไม่พบกลุ่ม" => [
            "Group not found",
            "找不到分组",
            "グループなし",
            "그룹 없음",
            "Grupo no encontrado",
        ],
        "เพิ่มใน “{}”" => [
            "Add to “{}”",
            "添加到“{}”",
            "「{}」に追加",
            "“{}”에 추가",
            "Añadir a «{}»",
        ],
        "ไม่มีรายการบน Desktop ที่เพิ่มได้" => [
            "No desktop items available",
            "没有可用项目",
            "追加できる項目なし",
            "추가할 항목 없음",
            "No hay elementos",
        ],
        "เลือกไฟล์หรือโฟลเดอร์จาก Desktop อย่างน้อยหนึ่งรายการ" => {
            [
                "Select desktop files or folders",
                "选择桌面文件或文件夹",
                "ファイルやフォルダーを選択",
                "파일 또는 폴더 선택",
                "Elige archivos o carpetas",
            ]
        }
        "ย้ายรายการเหล่านี้เข้าโฟลเดอร์กลุ่มบน Desktop" => {
            [
                "Move items into this group",
                "将项目移入分组",
                "項目をグループに移動",
                "그룹으로 이동",
                "Mover al grupo",
            ]
        }
        "รายการเหล่านี้จะย้ายเข้าโฟลเดอร์ใหม่บน Desktop" => {
            [
                "Move items into a new desktop folder",
                "移到新桌面文件夹",
                "新規フォルダーに移動",
                "새 폴더로 이동",
                "Mover a una nueva carpeta",
            ]
        }
        "เลือกไอคอนปลายทาง" => [
            "Choose target icon",
            "选择目标图标",
            "対象を選択",
            "대상 선택",
            "Elegir destino",
        ],
        "Windows แสดงหลายไอคอนตรงจุดที่วาง เลือกรายการที่จะรวมด้วย" => {
            [
                "Several icons here. Pick one to group.",
                "有多个图标，请选择一个。",
                "重なるアイコンから選択",
                "겹친 아이콘 중 선택",
                "Elige uno de los iconos superpuestos",
            ]
        }
        "เลือกอย่างน้อยหนึ่งรายการ" => [
            "Select one or more items",
            "至少选一项",
            "1個以上選択",
            "하나 이상 선택",
            "Elige al menos uno",
        ],
        "เลือกอย่างน้อยสองรายการ" => [
            "Select two or more items",
            "至少选两项",
            "2個以上選択",
            "두 개 이상 선택",
            "Elige al menos dos",
        ],
        "รายการเปลี่ยนไปแล้ว กรุณาลองอีกครั้ง" => {
            [
                "Items changed. Try again.",
                "项目已变更，请重试。",
                "項目が変わりました。再試行してください。",
                "항목 변경됨. 다시 시도하세요.",
                "Hubo cambios. Reinténtalo.",
            ]
        }
        "กลุ่มใหม่" => [
            "New group",
            "新建分组",
            "新規グループ",
            "새 그룹",
            "Nuevo grupo",
        ],
        "ภาษา / Language" => [
            "Language",
            "语言 / Language",
            "言語 / Language",
            "언어 / Language",
            "Idioma / Language",
        ],
        "อัปเดตอัตโนมัติ" => [
            "Automatic updates",
            "自动更新",
            "自動更新",
            "자동 업데이트",
            "Actualización automática",
        ],
        "ตรวจเมื่อเปิดแอปและทุกวัน รีสตาร์ต DeskNest เมื่ออัปเดตสำเร็จ" => {
            [
                "Checks at launch and daily. DeskNest restarts after updates.",
                "启动时和每天检查，更新成功后自动重启 DeskNest。",
                "起動時と毎日確認し、更新後に DeskNest を再起動します。",
                "시작할 때와 매일 확인하며 업데이트 후 DeskNest를 다시 시작합니다.",
                "Busca al iniciar y cada día. DeskNest se reinicia al actualizar.",
            ]
        }
        "กำลังดาวน์โหลด" => [
            "Downloading update",
            "正在下载更新",
            "更新をダウンロード中",
            "업데이트 다운로드 중",
            "Descargando actualización",
        ],
        "กำลังตรวจสอบลายเซ็น" => [
            "Verifying signature",
            "正在验证签名",
            "署名を確認中",
            "서명 확인 중",
            "Verificando firma",
        ],
        "กำลังติดตั้ง" => [
            "Installing update",
            "正在安装更新",
            "更新をインストール中",
            "업데이트 설치 중",
            "Instalando actualización",
        ],
        "อัปเดตสำเร็จ" => [
            "Update complete",
            "更新成功",
            "更新完了",
            "업데이트 완료",
            "Actualización completada",
        ],
        "กำลังเปิด DeskNest ใหม่" => [
            "Restarting DeskNest…",
            "正在重启 DeskNest…",
            "DeskNest を再起動しています…",
            "DeskNest 다시 시작 중…",
            "Reiniciando DeskNest…",
        ],
        "ลองอีกครั้ง" => {
            ["Try again", "重试", "再試行", "다시 시도", "Reintentar"]
        }
        "ตรวจสอบการเชื่อมต่อแล้วลองใหม่" => {
            [
                "Check your connection and try again.",
                "请检查网络连接后重试。",
                "接続を確認してもう一度お試しください。",
                "연결을 확인하고 다시 시도하세요.",
                "Comprueba tu conexión e inténtalo de nuevo.",
            ]
        }
        "ตรวจอัปเดต" => [
            "Check now",
            "检查更新",
            "更新を確認",
            "업데이트 확인",
            "Buscar ahora",
        ],
        "นำสำเนาออกแล้ว ต้นฉบับยังอยู่บน Desktop" => {
            [
                "Copy removed. Original stays on the desktop.",
                "已移除副本，原件仍在桌面。",
                "コピーを削除しました。元の項目はデスクトップにあります。",
                "복사본을 제거했습니다. 원본은 바탕 화면에 있습니다.",
                "Copia retirada. El original sigue en el escritorio.",
            ]
        }
        "ย้ายกลับไปที่ Desktop แล้ว" => [
            "Returned to desktop",
            "已移回桌面",
            "デスクトップに戻しました",
            "바탕 화면으로 이동됨",
            "Devuelto al escritorio",
        ],
        "เลิกทำแล้ว" => {
            ["Undone", "已撤销", "取り消しました", "취소됨", "Deshecho"]
        }
        "เปิดด้วย Windows" => [
            "Open with Windows",
            "用 Windows 打开",
            "Windows で開く",
            "Windows로 열기",
            "Abrir con Windows",
        ],
        "ย้ายกลับไปที่ Desktop" => [
            "Move to desktop",
            "移回桌面",
            "デスクトップに戻す",
            "바탕 화면으로 이동",
            "Mover al escritorio",
        ],
        "เพิ่มรายการจาก Desktop" => [
            "Add from desktop",
            "从桌面添加",
            "デスクトップから追加",
            "바탕 화면에서 추가",
            "Añadir del escritorio",
        ],
        "แก้ไขกลุ่ม" => [
            "Edit group",
            "编辑分组",
            "グループ編集",
            "그룹 편집",
            "Editar grupo",
        ],
        "ค้นหา" => ["Search", "搜索", "検索", "검색", "Buscar"],
        "เปิดโฟลเดอร์ใน Explorer" => [
            "Open in Explorer",
            "在资源管理器中打开",
            "エクスプローラーで開く",
            "탐색기에서 열기",
            "Abrir en el Explorador",
        ],
        "รีเฟรช" => ["Refresh", "刷新", "更新", "새로 고침", "Actualizar"],
        "ลบกลุ่มเปล่า…" => [
            "Delete empty group…",
            "删除空分组…",
            "空グループを削除…",
            "빈 그룹 삭제…",
            "Eliminar grupo vacío…",
        ],
        "แยกกลุ่ม…" => [
            "Ungroup…",
            "解散分组…",
            "グループ解除…",
            "그룹 해제…",
            "Desagrupar…",
        ],
        "แยกกลุ่ม" => [
            "Ungroup",
            "解散分组",
            "グループ解除",
            "그룹 해제",
            "Desagrupar",
        ],
        "ปิดหน้าต่าง" => ["Close", "关闭", "閉じる", "닫기", "Cerrar"],
        "ย้ายทุกรายการกลับไปที่ Desktop แล้วลบโฟลเดอร์กลุ่มที่ว่างหรือไม่" => {
            [
                "Return all items to the desktop and delete the empty group?",
                "将所有项目移回桌面并删除空分组？",
                "全項目をデスクトップに戻して空のグループを削除しますか？",
                "모두 바탕 화면으로 이동하고 빈 그룹을 삭제할까요?",
                "¿Devolver todo al escritorio y eliminar el grupo vacío?",
            ]
        }
        "เป็นเวอร์ชันล่าสุดแล้ว" => [
            "Already up to date",
            "已是最新版本",
            "最新版です",
            "최신 버전입니다",
            "Ya está actualizado",
        ],
        "อัปเดตไม่สำเร็จ" => [
            "Update failed",
            "更新失败",
            "更新失敗",
            "업데이트 실패",
            "Error de actualización",
        ],
        "กำลังตรวจอัปเดต" => [
            "Checking for updates",
            "正在检查更新",
            "更新を確認中",
            "업데이트 확인 중",
            "Buscando actualizaciones",
        ],
        _ => return key,
    };
    values[index - 1]
}
#[test]
fn language_options_cover_navigation_and_actions() {
    for i in 1..LANGUAGES.len() {
        for key in [
            "ทั่วไป",
            "การตั้งค่า",
            "สร้างกลุ่มใหม่",
            "วิธีใช้งาน",
            "ตรวจอัปเดต",
            "อัปเดตสำเร็จ",
            "กำลังเปิด DeskNest ใหม่",
            "ตรวจสอบการเชื่อมต่อแล้วลองใหม่",
            "ลองอีกครั้ง",
            "กำลังตรวจอัปเดต",
            "กำลังดาวน์โหลด",
            "กำลังติดตั้ง",
            "กำลังตรวจสอบลายเซ็น",
            "เป็นเวอร์ชันล่าสุดแล้ว",
            "อัปเดตไม่สำเร็จ",
            "คืนค่าเริ่มต้น",
            "ยกเลิก",
        ] {
            assert_ne!(translate(key, i), key);
        }
        assert_eq!(translate("myfile.txt", i), "myfile.txt");
    }
}
