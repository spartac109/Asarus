# Asarus

Asarus — мультизагрузочная USB-флешка с собственным меню, загрузчиками UEFI x64 и Legacy BIOS, настольной программой для Windows/Linux/macOS и сборщиком образов. Интерфейс и документация на русском языке.

## Возможности

- Собственный загрузчик UEFI x64 и Legacy BIOS с единым меню.
- Установка загрузчика на существующую FAT32-флешку в один клик: выберите USB-накопитель и нажмите **Install** (Update/Repair для обновления или восстановления). Файлы и ISO на флешке не удаляются.
- Прямая загрузка ISO-файлов из корня флешки или папки `ISO`:
  - CorePure64/Tiny Core — проверено;
  - CachyOS и archiso-подобные ISO — проверено на реальном MacBook Pro Retina 13 2015 (A1502);
  - Ubuntu/Casper (`/casper/vmlinuz`, `/casper/initrd`) — экспериментально.
- Поддержка Intel Mac: цель `Intel Mac` в настройках или `--target intel_mac` у сборщика; диагностический текстовый загрузчик без GOP, журнал `ASARUS.LOG`.
- Сборка образов `.img` для Legacy BIOS (MBR) и UEFI (GPT), а также образа с распакованным Windows Setup (`--windows`).
- Параметры записи в стиле Rufus: схема MBR/GPT, цель BIOS/UEFI/обе/Intel Mac, FAT32, метка тома, размер кластера.
- Запись готового `.img` на USB из GUI с подтверждением и прогрессом.
- Подробный журнал загрузки `ASARUS.LOG` в корне флешки (создаётся при Install/Update и сборке образов).

## Быстрый старт

1. Скачайте архив для своей ОС из раздела **Releases** (Windows x64, Linux x64 или macOS Intel) и распакуйте его в отдельную папку.
2. Подготовьте **запасную** USB-флешку, отформатированную в **FAT32**. Форматирование удалит данные; сделайте копию важных файлов заранее.
3. Запустите `asarus.exe` (Windows), `./asarus` (Linux) или `Asarus.app` (macOS).
4. Выберите флешку в списке и нажмите **Install**. Для уже установленного Asarus кнопка будет называться **Update**, для частичной установки — **Repair**.
5. Скопируйте нужные `.iso` в корень флешки или в папку `ISO`. Каждый файл должен быть меньше 4 ГиБ (ограничение FAT32), имя — без пробелов и кавычек.
6. Загрузитесь с флешки через EFI/UEFI (на Mac — удерживая **Option**, затем **EFI Boot**). В меню выберите ISO, при необходимости включите параметры и нажмите «Загрузить».

> Install/Update ставит **UEFI-загрузчик** и не форматирует флешку. Для Legacy BIOS нужен готовый MBR-образ `.img`, записанный кнопкой «Записать». Приложение не форматирует не-FAT32 накопители автоматически.

### Windows ISO

Произвольный Windows ISO пока нельзя запустить напрямую как файл в меню. Для установки Windows используется сборщик `asarus-image`:

```powershell
.\asarus-image.exe --windows "D:\ISO\Windows.iso"
```

Нужен 7-Zip (путь можно задать в переменной `ASARUS_7Z`) либо папка с распакованными файлами Windows. Результат — `asarus-windows.img` (MBR) или `asarus-gpt.img` с `--gpt`.

## Настройки

Настройки хранятся в `asarus.json` в корне загрузочного тома и задаются на странице «Настройки» приложения:

```json
{
  "theme": "gui",
  "default_iso": "",
  "show_sizes": true,
  "linux": {
    "nomodeset": false,
    "verbose": false,
    "toram": false
  },
  "format": {
    "scheme": "mbr",
    "target": "both",
    "filesystem": "fat32",
    "cluster_size": 0,
    "label": "ASARUS",
    "quick_format": true
  }
}
```

- `theme` — `gui` или `cli`;
- `default_iso` — имя файла для начального выбора (без автозапуска);
- `show_sizes` — показывать размеры ISO;
- `linux` — стартовые параметры для Linux ISO;
- `format.scheme` — `mbr` или `gpt`;
- `format.target` — `bios`, `uefi`, `both` или `intel_mac`;
- `format.filesystem` — `fat32`;
- `format.cluster_size` — `0` (авто), `512`, `4096`, `32768`;
- `format.label` — до 11 заглавных ASCII-символов.

## Сборщик образов

Рядом со сборщиком должны лежать `BOOTX64.EFI`, `bios.bin`, `bridge.bin`, `mbr.bin`, `asarus.json`; для диагностического образа Intel Mac также `ASARUS-TRACE.EFI`.

```powershell
.\asarus-image.exe "D:\ISO\TinyCoreLinux.iso"
.\asarus-image.exe --gpt "D:\ISO\TinyCoreLinux.iso"
.\asarus-image.exe --target intel_mac --label "ASARUS MAC" "D:\ISO\CachyOS.iso"
```

Ключи: `--mbr`, `--gpt`, `--target bios|uefi|both|intel_mac`, `--label ТЕКСТ`, `--cluster-size 512|4096|32768`, `--config путь`, `--trace`, `--windows`.

| Файл | Назначение |
| --- | --- |
| `asarus-preview.img` | MBR с Legacy BIOS и EFI-загрузчиком |
| `asarus-gpt.img` | GPT с EFI-разделом для UEFI x64 и Intel Mac |
| `asarus-windows.img` | MBR с распакованным Windows Setup |

Запись `.img` на физический диск полностью заменяет разметку и уничтожает данные. Используйте запасную флешку.

## Журнал ASARUS.LOG

Загрузчик ведёт журнал в корне флешки. В нём есть маркер сборки, список ISO, выбранный образ, результат разбора ISO (при ошибке — список файлов и папок в корне ISO и в `/arch`, `/arch/boot`, `/arch/boot/x86_64`), UUID FAT32-тома, командная строка ядра и результат запуска EFI-ядра. Журнал помогает понять, какая раскладка ISO или шаг загрузки не сработали.

## Проверено

- QEMU/OVMF и SeaBIOS: CorePure64 загружается до `tc@box:~$` в UEFI и Legacy BIOS.
- Реальный MacBook Pro Retina 13 2015 (A1502, Apple EFI): меню Asarus через **EFI Boot** и загрузка CachyOS ISO с FAT32-флешки, установленной/обновлённой через Install/Update.
- QEMU: установка Windows 10 из `Asarus-Windows10.img` на виртуальный NVMe GPT (DISM apply, `bcdboot`, загрузка установленной Windows без USB до OOBE).
- Unit-тесты: конфигурация, сетевые/дисковые фильтры, разбор CachyOS archiso-layout, установка загрузчика на том, запись образа.

## Ограничения

- Загрузчики читают FAT32; файл ISO должен быть меньше 4 ГиБ, до 512 образов. Ядро до 64 МиБ, initrd до 512 МиБ.
- Legacy BIOS: x86-64, EDD, E820, VBE 800×600×32 (иначе CLI); прямая загрузка CachyOS в Legacy BIOS пока не поддержана.
- Реальный Legacy BIOS, 32-битная EFI, Secure Boot и запись готового `.img` на физический USB не проверялись. EFI-приложение не подписано.
- Binaries Linux x64 и macOS Intel собраны кросс-компиляцией в Windows и не проверялись в своих ОС; сборка macOS не подписана и не нотариализована.
- Приложение не форматирует флешку автоматически и не заменяет повреждённый `asarus.json`.

## Сборка из исходников

Нужны Rust, NASM (для Legacy BIOS) и Python 3 для сценариев. В корне проекта:

```powershell
rustup target add x86_64-unknown-uefi i686-unknown-linux-gnu
rustup component add llvm-tools-preview
cargo fetch --locked
cargo test --all-targets --locked
cargo build --release --locked
cargo build --release --locked -p asarus-boot --target x86_64-unknown-uefi --features diagnostics
Copy-Item target/x86_64-unknown-uefi/release/asarus-boot.efi target/asarus-boot-trace.efi
cargo build --release --locked -p asarus-boot --target x86_64-unknown-uefi
.\scripts\bios.ps1
```

Скрипт `scripts/package.py` собирает архивы для Windows x64, Linux x64 и macOS Intel в `target/dist`. Для кросс-сборки Linux/macOS нужны соответствующие линкеры/тулчейн (в исходном дереве разработки использовался zig cc); обычная сборка выполняется стандартными средствами Cargo под нужную ОС.

## Структура

- `src/` — настольное приложение (egui/eframe), работа с USB, запись образов, настройки.
- `boot/` — UEFI-загрузчик (`x86_64-unknown-uefi`), запуск Linux через EFI stub/LoadFile2, журнал.
- `legacy/` — Legacy BIOS загрузчик: MBR, real-mode мост и 32-битная стадия.
- `common/` — общие модели меню, конфигурация, экран, разбор ISO 9660 и archiso/CachyOS.
- `examples/image.rs` — сборщик образов `.img`.
- `scripts/` — сборка Legacy BIOS, QEMU-проверки и упаковка архивов.
