# Mind OS — внутрішня документація

Документ для тих, хто читає код або збирає лог з реального заліза. Користувацький опис проєкту — у [README](../README.md).

---

## 📂 Структура проєкту

```
mind_os/
├── .cargo/
│   └── config.toml        # Конфігурація цільової платформи та QEMU-раннера
├── src/
│   ├── main.rs            # UEFI Bootloader: налаштування GOP, збір карти пам'яті, exit_boot_services
│   └── kernel/            # Модульне автономне Bare-Metal ядро
│       ├── mod.rs         # Точка входу ядра, оркестрація стадій завантаження та терміналу
│       ├── ui.rs          # Метрики адаптивної розкладки (масштаб, шрифти, відступи)
│       ├── memory/        # Диспетчер пам'яті (Frame Allocator + пул динамічної пам'яті ядра)
│       │   ├── mod.rs     # Реєстрація #[global_allocator] та ініціалізація RAM
│       │   ├── frame.rs   # Виділення фізичних сторінок по 4 KiB
│       │   └── heap.rs    # Пул динамічної пам'яті ядра на 4 MiB для alloc (Vec, String)
│       ├── drivers/       # Апаратні драйвери
│       │   ├── mod.rs     # Реекспорт драйверів
│       │   ├── block.rs   # Спільний інтерфейс блочних пристроїв (trait BlockDevice)
│       │   ├── ata.rs     # Драйвер ATA / IDE PIO (реалізація BlockDevice)
│       │   ├── ata_identify.rs # Спільний розбір IDENTIFY: модель, LBA28/LBA48-ємність, прапорці
│       │   ├── ahci/      # Драйвер SATA AHCI (MSI + polling fallback)
│       │   │   ├── mod.rs # Детект портів, IDENTIFY/READ/WRITE DMA, реалізація BlockDevice
│       │   │   └── regs.rs # Регістри HBA/порта та структури DMA (CommandTable, PRDT)
│       │   ├── nvme/      # Драйвер NVMe (MSI-X + polling fallback)
│       │   │   ├── mod.rs # Адмін/IO черги, Identify, READ/WRITE через bounce-сторінку
│       │   │   └── regs.rs # Регістри контролера, Submission/Completion entries
│       │   ├── pci.rs     # Енумерація PCI через CF8/CFC (AHCI, NVMe, USB, I2C, мости)
│       │   ├── hid_core.rs # Чистий HIDI2C-дескриптор + HID report descriptor: парсинг і декодування
│       │   ├── i2c/       # DesignWare I2C master (polling, без переривань)
│       │   │   ├── mod.rs # I2cBus trait, I2cError, open(), спільні константи DesignWare
│       │   │   ├── designware.rs # IC_CON/IC_TAR/IC_DATA_CMD, конвеєр FIFO, recovery
│       │   │   ├── pipeline.rs # Чисті інваріанти видачі/завершення транзакції + тести
│       │   │   ├── lpss.rs # Intel LPSS: clock gate, RESETS, REMAP, очікування COMP_TYPE
│       │   │   └── lpss_spec.rs # Чисті LPSS-константи та CAPS (тип I2C/UART/SPI)
│       │   ├── i2c_hid.rs # HID over I2C: PCI-контролер → ACPI-адреси → SET_POWER/RESET → input
│       │   ├── usb/       # USB-стек: протокол, дескриптори, HCD, hub, спільна енумерація
│       │   │   ├── mod.rs # usb::init + HOSTS (життєвий цикл хостів) + delay_ms
│       │   │   ├── protocol.rs # Константи USB + SetupPacket (control-запити)
│       │   │   ├── descriptor.rs # Device/Configuration дескриптори
│       │   │   ├── device.rs # UsbDevice, DeviceKey, UsbTarget, Pipe (active), HubRoute/TtRoute/RoutePath, DeviceSpeed
│       │   │   ├── host.rs # Трейт UsbHost (контракт HCD) + PortEvent/PortLocation, poll_ports/release_port
│       │   │   ├── hotplug.rs # Гаряче підключення/від'єднання: root-порти й хаби → detach/attach HID/MSC
│       │   │   ├── enumerate.rs # Спільна енумерація для HCD і hub (SET_ADDRESS або slot-адресація xHCI)
│       │   │   ├── dma.rs # DmaMemory (schedule/буфери, identity-mapped)
│       │   │   ├── error.rs # UsbError
│       │   │   ├── pool.rs # AddressPool (u128-бітсет адрес 1..=127) + open_slot для повторного використання пайпів
│       │   │   ├── regs.rs # Маски регістрів EHCI/UHCI/OHCI/xHCI (зі специфікацією/QEMU)
│       │   │   ├── ohci_regs.rs # Регістри й біти OHCI, зсуви HCCA/ED/TD
│       │   │   ├── ohci_desc.rs # Чиста упаковка OHCI ED/TD, condition code, periodic interval
│       │   │   ├── hcd_ehci.rs # EHCI HCD (async + periodic, split для FS/LS за HS-хабом)
│       │   │   ├── hcd_uhci.rs # UHCI HCD (frame list, QH/TD, root-порти)
│       │   │   ├── hcd_ohci.rs # OHCI HCD (HCCA, control/bulk/periodic ED, root-порти)
│       │   │   ├── hcd_xhci.rs # xHCI HCD (TRB-кільця, slot-контексти, SuperSpeed)
│       │   │   ├── hub.rs # Hub-драйвер: порти, reset, вкладені хаби, change-біти портів
│       │   │   ├── hid.rs # USB HID: boot keyboard + mouse, interrupt IN → Key/MouseBatch
│       │   │   └── msc.rs # USB mass storage: BOT (CBW/CSW) + SCSI → BlockDevice
│       │   ├── cpu.rs     # Опитування процесора через CPUID
│       │   ├── display.rs # GOP Framebuffer & подвійна буферизація
│       │   ├── input.rs   # Нейтральний MouseBatch для суміщення PS/2 і USB
│       │   ├── keymap.rs  # Фізичні клавіші → символи для розкладок EN/UK; спільний стан розкладки
│       │   ├── keyboard.rs# PS/2-клавіатура: скан-коди → Key (Intel 8042)
│       │   ├── ps2.rs     # Контролер i8042: порти, IRQ1/IRQ12, маршрутизація байтів
│       │   └── ps2_mouse.rs # PS/2 AUX: ініціалізація, 3-байтні пакети → MouseBatch
│       ├── interrupts/      # Переривальна інфраструктура
│       │   ├── mod.rs       # Порядок ініціалізації: GDT → IDT → PIC → LAPIC → IF=1
│       │   ├── gdt.rs       # Власний GDT + TSS (RSP0, IST-стеки для #DF/#NMI/#MC)
│       │   ├── idt.rs       # Реєстрація хендлерів усіх винятків x86_64 + таймер
│       │   ├── apic.rs      # LAPIC: MMIO/MSR, калібрування по RTC UIP, тік 100 Hz
│       │   ├── pic.rs       # 8259 PIC: remap + маскування всіх ліній
│       │   └── exceptions.rs# Fault-екран з дампом регістрів + serial-лог
│       ├── fs/            # Віртуальна файлова система та драйвери ФС
│       │   ├── mod.rs     # Точка входу підсистеми
│       │   ├── vfs.rs     # VfsManager: монтування, writable-політика, path-aware операції
│       │   ├── path.rs    # Парсер шляхів, резолвер cwd/.., створення батьківських каталогів
│       │   ├── volume.rs  # Трейти FileSystem і FileReader
│       │   ├── partition.rs # MBR + GPT, типи розділів (ESP/MSR/recovery/data), choose_default
│       │   ├── detect.rs  # FsKind за boot-сектором
│       │   ├── entry.rs   # FsEntry, NodeId
│       │   ├── error.rs   # FsError, err_text
│       │   ├── name.rs    # Валідація імен
│       │   ├── unicode.rs # UTF-16 ↔ String
│       │   ├── fat_path.rs# Шляхові операції: каталоги, читання/запис/видалення файлів
│       │   ├── fat.rs     # FAT16/FAT32: фасад
│       │   ├── fat/       # table, dir, read, write, fs
│       │   ├── ntfs/      # boot, record, runlist, attr, mft, index, file (read-only)
│       │   └── exfat/     # boot, layout, fat, stream, bitmap, upcase, entry, dir, file, write, fs
│       ├── install/       # Встановлення Mind OS на ESP
│       │   ├── mod.rs     # Сценарій install/uninstall, runtime-таблиця UEFI
│       │   ├── target.rs  # Пошук придатного FAT-розділу на диску
│       │   └── boot_entry.rs # Boot####/BootOrder, кодування device path
│       ├── task/          # Планувальний фундамент
│       │   └── mod.rs     # Work-черга головного циклу, block_on, wait_until
│       ├── terminal/      # Підсистема інтерактивного терміналу
│       │   ├── mod.rs     # Геометрія, ввід, історія, активний рядок, курсор, ховер
│       │   ├── line_edit.rs # Чисте редагування рядка: UTF-8-межі, вставка, Backspace/Delete, вікно прокрутки, клік→курсор
│       │   ├── editor.rs  # Буфер файлу: рядки, UTF-8, CRLF/tab, стрілки/Home/End, клік, прокрутка, ліміт 256 KiB
│       │   ├── chip_layout.rs # Чиста геометрія чіпів і кнопки Dashboard: Rect, Layout, hit-testing, область перемальовки
│       │   ├── dashboard.rs # Головний екран: header, секції, іконки, чіпи команд, меню, ховер
│       │   ├── pager.rs   # Пагінатор cat/read, log, ls і багаторядкового виводу: streaming, UTF-8, колонки
│       │   ├── listing.rs # Чиста розкладка `ls` у 1–3 колонки з роздільником і переносом довгих імен
│       │   ├── theme.rs   # Палітра кольорів терміналу
│       │   ├── storage_view.rs # Рядки дисків і розділів: тип, розмір, ФС, позначка монтування
│       │   └── commands.rs# Командний процесор (help, cat/read, drive, lang, cpu, mem, ...)
│       └── utils/         # Системні утиліти
│           ├── mod.rs
│           ├── acpi.rs    # RSDP, ACPI-таблиці, MADT для IOAPIC, PNP0C50 → PCI-контролер
│           ├── acpi_fadt.rs # Чистий парсер адреси DSDT із FADT (X_DSDT / legacy DSDT)
│           ├── acpi_i2c.rs # Чистий парсер ACPI I2C Serial Bus descriptor (0x8E)
│           ├── aml.rs     # Чистий AML-сканер простору імен: _ADR, _HID, _CID, _CRS, батько-контролер
│           ├── bootlog.rs # Кільцевий журнал ядра (512 рядків), serial, BOOT.LOG
│           ├── buildinfo.rs # Build stamp (git-хеш + UTC) з build.rs
│           ├── events.rs  # Кільце подій старту й hot-plug для дашборда
│           ├── i18n.rs    # Багатомовність: Lang (En/Uk), каталог повідомлень tr(), plural()
│           ├── math.rs    # Таблиця синусів SIN_LUT, формат чисел, день тижня, розмір у GiB/MiB
│           ├── port.rs    # Асемблерні операції портів inb / outb
│           ├── cmos.rs    # CMOS RTC: регістри, UIP, секунди доби, повна дата-час (now)
│           ├── reboot.rs  # Reset: ACPI RESET_REG → 0xCF9 → 8042 → triple fault
│           ├── serial.rs  # Діагностичний UART COM1 (115200 8N1)
│           ├── sync.rs    # SpinMutex для безпечного доступу
│           └── timer.rs   # Системний тік 100 Hz: uptime, дедлайни, wait_timeout
├── scripts/               # Модульний Python-інструментарій
│   ├── config.py          # Автоматичне виявлення Rust, QEMU, OVMF та шляхів
│   ├── logger.py          # Стилізоване кольорове логування (Rich)
│   ├── builder.py         # Керування збіркою (Cargo/Rustup)
│   ├── runner.py          # Створення FAT32-диска (ESP + тестові файли) та запуск QEMU/тестів
│   ├── mkfat_image.py     # Генератор spec-compliant FAT32-образу (LFN, checksum, FAT-ланцюги)
│   ├── packager.py        # USB-дистрибутив: тека EFI/BOOT + образ диска для Rufus/Etcher
│   ├── ui_probe.py        # Автоматична UI-верифікація: HMP sendkey + screendump → PNG
│   ├── timer_check.py     # Верифікація частоти тіків: 100 тіків за RTC-секунду (TRACE uptime)
│   └── menu.py            # Інтерактивне кольорове меню
├── tests/
│   └── test_runner.py     # pytest-набір інструментарію + обгортки rustc --test (math, i18n, listing)
├── docs/
│   └── INTERNALS.md       # Цей документ
├── target/                # Згенеровані бінарні файли (target/x86_64-unknown-uefi/...)
├── Cargo.toml             # Залежності проєкту (uefi, embedded-graphics, x86_64, log, u8g2-fonts)
├── build.rs               # Вшиває build stamp: git-хеш [-dirty] + UTC
├── rust-toolchain.toml    # Закріплений nightly-канал (abi_x86_interrupt)
├── run.py                 # Головна точка входу консолі управління (Python)
├── LICENSE                # GNU GPL v3.0 only
├── README.md              # Сторінка проєкту для GitHub
└── info_project.md        # Пояснення проєкту простими словами (для батьків та друзів)
```

---

## 🧾 Логи й ідентичність завантажувального тому

`MINDOS.LOG` (UEFI-стадія) і `BOOT.LOG` (ядро) пишуться на **завантажувальний том**, а не на «перший знайдений диск». UEFI-стадія передає ядру ідентифікатор завантажувального розділу (LBA + підпис MBR-диска або GUID GPT-розділу), і ВФС пише лог саме туди.

Ідентичність тому береться з першого доступного джерела:

1. `LoadedImageDevicePath` (типово);
2. `DevicePath` на пристрої завантаженого образу (`LoadedImage.device()`);
3. `DevicePath` на тому ж SimpleFileSystem-хендлі, яким пишеться `MINDOS.LOG`.

Прошивки без `LoadedImageDevicePath` (наприклад, Apple EFI) більше не блокують лог. Практично: якщо завантажились з флешки на машині з внутрішнім NVMe/SATA — обидва логи будуть **на флешці**, а не на внутрішньому ESP. Для тому без таблиці розділів (whole-disk FAT) том упізнається за VBR у LBA 0 та розміром диска. Якщо завантажувальний том **не вдалося впізнати**, але том із маркером `MINDOS.ID` знайдено — лог пишеться туди з рядком `BOOT: boot volume identity unavailable`; якщо не знайдено ні того, ні того — лог не пишеться нікуди (рядок `BOOT: log save failed: NoBootVolume`), жодних записів на інші диски немає.

Перший рядок журналу — `BUILD: mind_os <git-хеш>[-dirty] <UTC>`, далі `SESSION: YYYY-MM-DD HH:MM:SS (RTC local)` і `MACHINE: <CPU> | RAM… | GOP… | secure boot…`. `log` та `info` показують build-штамп завжди, навіть якщо кільцевий журнал уже витіснив початок; рамки `USB: init start` / `USB: init done` окреслюють USB-ініт.

`BOOT.LOG` — **знімок журналу**: базовий запис робиться на момент старту термінала, далі до трьох пізніх знімків із кроком 30 с у той самий файл, кожен із рядком `BOOT: late log N at … ms`, дампом interrupt-стану та лічильниками `USB: input: …`. Пізній знімок стартує лише тоді, коли ввід простоює ≥2 с (`LOG_IDLE_MS`); якщо момент настав під час набору чи руху мишки, у журнал пишеться `BOOT: late log N waits for input idle`, а запис чекає паузи. Пропущені слоти не наздоганяються залпом: робиться один знімок із поточним номером слота (одразу `late log 4`), далі знову рівний ритм. Гейт потрібен тому, що на окремих носіях одна USB-команда тримається ~0,75 с на першому читанні й ~1,3 с на першому за бут записі в нову ділянку FAT (виміряно на `1005:b113`, повторюється щобута незалежно від перепрошивки; тому таймаут bulk-передачі не опускається нижче `BULK_TIMEOUT_MS = 2000` і не залежить від залишку `RUNTIME_BUDGET_MS` — інакше повільна команда обривається посеред data-фази й recovery повторює її по колу), а запис іде з головного циклу і на цей час зупиняє опитування клавіатури. Повторний запис перевикористовує наявний ланцюг кластерів (зайві звільняються після оновлення запису каталогу), а дані йдуть багатосекторними `WRITE10` чанками по `UsbHost::bulk_limit()`; час вимірюється рядком `BOOT: log saved in N ms`, який потрапляє у наступний знімок. Рядки, що з'являються між знімками, лишаються лише в RAM (команда `log`). Борг: запис журналу досі блокуючий — перенести його у фон (по одній USB-команді за тік через task executor) або писати за подією чи командою `savelog`, щоб довгі прогони лишали слід і після третього знімка. `MINDOS.LOG` містить статус `SECUREBOOT: on|off|unknown`, а файли, створені через `write`, отримують реальну дату з CMOS RTC.

Журнал ядра на бут-екрані видно при затиснутому **Shift**, у терміналі — команда `log` (гортається як файл: `SPACE`/`ENTER` — далі, `Q` — вихід). Якщо клавіатури не знайдено (PS/2 identify без `0xAB` і жодного USB boot-keyboard інтерфейсу), журнал показується автоматично з автопрокруткою.

`INPUT: legacy keyboard N, legacy mouse N, USB keyboard N, diagnostics N` — перші три поля є **булеві** («джерело доступне й готове»), тоді як рядок-дайджест `USB: digest input | keyboard N, mouse N` показує **кількість** boot-інтерфейсів. Розбіжність 1 vs 2 нормальна: два інтерфейси, один bool. `legacy mouse` стає `1` лише після успішного `IDENTIFY` і `ENABLE` на AUX-порту i8042.

`USB: input: key calls …, polls …, reports …, mouse calls …, polls …, reports …, keyboards …, mice …` — лічильники живості вводу: `calls` — скільки разів цикл запитав HID, `polls` — скільки разів опитано трубу, `reports` — скільки звітів дійшло до розбору. `polls` ростуть без `reports` — труба не віддає даних; `reports` ростуть без руху курсора/символів — дефект розбору, а не транспорту. `hid::poll` за один тік обслуговує **всі** підключені клавіатури, а вже потім віддає першу клавішу з їхніх черг: інакше клавіатура з непорожньою чергою блокувала б опитування решти.

---

## 💾 Встановлення на ESP

`install` без аргументів показує диски, де є придатний FAT-розділ; `install <диск> check` — сухий прогін із ціллю, шляхом, розміром образу й вільним місцем; `install <диск>` копіює поточний образ у `\EFI\MindOS\BOOTX64.EFI` і створює завантажувальний запис. `uninstall <диск>` видаляє файл (разом із LFN-слотами) і всі записи Mind OS на цьому розділі.

Джерело образу — шлях запущеного `BOOTX64.EFI` з `LoadedImageDevicePath` (запасний варіант — `\EFI\BOOT\BOOTX64.EFI`); образ читається у пам'ять і обмежений 2 MiB, щоб не виснажити купу ядра. Ціль ніколи не обирається автоматично: потрібен явний номер диска, розділ мусить мати таблицю (superfloppy з `start_lba == 0` відхиляється), а пріоритет — ESP, далі FAT, далі BasicData. Форматування й перерозмічування не виконуються, `EFI\BOOT\BOOTX64.EFI` не перезаписується.

Після запису файл читається назад і порівнюється побайтово. Boot entry кодується вручну за специфікацією: `HardDrive`-вузол (GPT unique GUID або MBR-підпис диска + початок/розмір/номер розділу), `FilePath`-вузол і `End`. Запис `Boot####` пишеться з атрибутами `NON_VOLATILE | BOOTSERVICE_ACCESS | RUNTIME_ACCESS`, опис — `Mind OS`; наявний запис із тим самим описом і розділом переюзується, інакше береться перший вільний слот, а новий індекс додається на початок `BootOrder`. `uninstall` прибирає індекс із `BootOrder` і видаляє змінну.

Таблиця runtime-сервісів зберігається у `static UnsafeCell` до `kernel_main`, бо купа ядра ще не ініціалізована; шлях образу так само лежить у фіксованому буфері на 256 байт. Якщо Secure Boot увімкнено, файли все одно копіюються, але UX попереджає, що запис не завантажиться до вимкнення Secure Boot.

Для перевірки в QEMU: `-bios OVMF.fd` не зберігає NVRAM між запусками, тому повторний `install` бачить порожній простір. Щоб перевірити переюзу `Boot####` і видалення, використовуйте записуваний pflash-образ (`-drive if=pflash,format=raw,file=...`) або проганяйте `install` → `install` → `uninstall` в одній сесії.

---

## 🧪 QEMU-стенд

`python run.py --test` створює FAT32-образ, піднімає QEMU/OVMF headless, чекає появи `BOOT.LOG` полінгом (до 30 с — ядро калібрує APIC по RTC UIP, тож бут інколи довший за 8 с) і перевіряє цілісність FAT-ланцюгів. Три диски: `-drive` (ATA, whole-disk FAT32 для перевірки superfloppy-завантаження), `-device ich9-ahci` (AHCI) і `-device nvme` (NVMe), з маркерними файлами `AHCI.TXT`/`NVME.TXT`. AHCI та NVMe створюються як MBR-диски з FAT32-розділом на LBA 2048 і власними підписами (`0x19991025`/`0x19991026`), тому `install b`/`install c` перевіряються в тому ж стенді; `install a` показує пояснення про whole-disk FAT. USB у стенді — xHCI (`qemu-xhci`); EHCI/UHCI/OHCI перевіряються окремими пробами. Локальний EHCI-стенд (`-device usb-ehci` + HS-клавіатура й мишка на root-портах) відтворює interrupt-труби, просування buffer pointer у qTD і поведінку переозброєння; QEMU не емулює high-speed хаб (`usb-hub` лише full-speed), тому split-транзакції для FS/LS-пристроїв покриває тільки лайв.

OHCI-стенд: `-machine pc,i8042=off -device pci-ohci,id=ohci0` (PS/2 вимкнено, щоб ввід ішов лише через OHCI), пристрої на шині `ohci0.0` з явним портом — `-device usb-kbd,bus=ohci0.0`, `-device usb-mouse,bus=ohci0.0,port=2`, `-device usb-storage,drive=stick,bus=ohci0.0,port=3`. Він покриває control-ланцюг через `HcControlHeadED`, bulk-список для mass storage і periodic-таблицю з двома interrupt-ED (клавіатура й мишка). Прогін підтвердив усе: `ls` набрано з USB-клавіатури, мишка дає `dx/dy`, `drives` показує USB-диск `B`, `drive b` + `ls` читає флешку.

Стенд гарячого підключення/від'єднання: `python target/probe_hotplug.py xhci|ehci|uhci|ohci` (кількість циклів — `CYCLES=N`) — той самий запуск, але з `-monitor tcp:...` і HMP `device_del` → `device_add` для флешки та клавіатури. Перевіряє `port N: removed, K device(s) released`, `msc addr N: device detached`, `HID keyboard addr N …: detached`, потім `port N: attached, scanning`, повторний `mass storage at addr N` / `boot keyboard, taken` і `VFS: drive 1 mounted` після `drive b`. Бекенд диска — `-blockdev` (`node-name=stick`), бо в QEMU 10 `-drive if=none` гине разом із пристроєм і повторний `device_add` падає з `can't find value 'stick'`. Порти задаються явно: xHCI-клавіатура без `port=` (USB2-порти 5–8 на тій самій шині `xhci0.0`, явні значення 5–8 QEMU не приймає), решта — `port=1`; UHCI без явного порту створює на port 1 USB-хаб і вішає пристрій за ним. UHCI-стенд — `piix3-usb-uhci` (2 порти, флешка на порту 2).

Стенд хабів: `HUB=1 python target/probe_hotplug.py uhci|ohci` — `usb-hub` на порту 1, клавіатура на `port=1.1` (QEMU `usb-hub` лише full-speed, тому UHCI/OHCI); `HUB=1 NEST=1` додає другий хаб на `1.1` і клавіатуру на `1.1.1`. Перевіряє `port 1.1: removed/attached`, реліз піддерева (`port 1.1: removed, 2 device(s) released`, `port 1: removed, 3 device(s) released`) і повторну енумерацію після `device_add` хаба та його дитини.

Стенд виймання носія: `python target/probe_removed.py xhci|ehci|uhci|ohci` — після `device_del` флешки набирає `drives`, `drive b`, `ls`, `pwd`, потім повертає носія й монтує його знову. Критерій: у терміналі одразу з'являється `USB drive B removed`, `drives` показує лише `A`, `drive b` відповідає `Drive is removed or offline: insert the media and retry`, після `device_add` — `USB drive B connected` і `drive b` монтує. Окремий стенд мишки — `python target/probe_mouse.py` (xHCI): attach, `SET_PROTOCOL`/`SET_IDLE`, рух, re-plug і повторні репорти без `desync`.

Стрес-стенд ресурсів: `python target/probe_stress.py xhci|ehci` (цикли — `CYCLES=N`, типово 10) — серія `device_del` → `device_add` для флешки й клавіатури з перевіркою після кожного циклу. Дивиться не лише на відсутність `PANIC`, а й на облік купи з `MEM hotplug`: `live + walk_free = total`, `lost 0`, без `corrupt`, `(cycle)` і `no free pipe`; окремо звіряє, що термінал, мишка, флешка й пайпи повернулися. `live` після ~19 циклів виходить на плато ~155 КБ (кільце boot-логу на 512 рядків), тож ріст сам по собі не є витоком — критерій саме `lost`/`corrupt`/`no free pipe`. Виходи 0 лише коли всі перевірки пройшли.

---

## 🗂️ Історія реалізації (детально)

Записи згруповані за шарами; кожен пункт — конкретна поведінка, яку можна перевірити в журналі або командою.

### Завантаження, графіка, UI

- [x] Ініціалізація UEFI Boot Services, GOP, `exit_boot_services`, перехід у власне ядро Ring 0.
- [x] Екран завантаження з процедурною анімацією («Thinking» Swirling Smoke) і 60 FPS подвійною буферизацією.
- [x] Адаптер `DrawTarget` для `embedded-graphics`; векторні примітиви й растрові шрифти (`u8g2-fonts`, кирилиця).
- [x] Адаптивний UI: розкладка бут-екрану, анімація, журнал і термінал масштабуються під роздільність (фіксований масштаб від 1280×800 з бустом на більших екранах, без зменшення); на збільшених екранах більші шрифти — 10x20 для бут-екрану і журналу, кириличний 10x20 для терміналу.
- [x] Ранні тіки прогресу буту: видимі стадії (EBS → memory → GDT → APIC prepare → IDT → PIC → APIC старт → keyboard → CPU) прямо у фреймбуфері до першого flush — локалізація зависань без serial.
- [x] Dirty-rect термінала: часткові перемалювання (`TerminalDirty{full, lines_from, input}`) замість clear + повний редроу; час у шапці оновлюється раз на хвилину; band-геометрія за реальними метриками шрифту (baseline-якір u8g2 — фікс «скелетних» гліфів).
- [x] Головний екран термінала — дашборд із живих даних (`terminal/dashboard.rs`): header із годинником, днем тижня й кнопкою `Dashboard`, секції SYSTEM/STORAGE/USB/RECENT EVENTS з іконками, чіпи `Files`/`Drives`/`Lang`/`Log`/`Help`/`About` із hit-testing; випадаючі списки дисків і мов малюються над чіпами, перемикають активний диск чи мову на місці, hover підсвічується. Напис `Dashboard` підкреслений кольором `SURFACE2`, а при наведенні підкреслення зникає й напис отримує фон кнопки та рамку; чіпи при наведенні змінюють заливку, рамку й текст. Геометрію чіпів і кнопки збирає `terminal/chip_layout.rs` (`Layout`, `Rect`, `chip_at`/`home_at`/`hover_at`), термінал кешує її й перебудовує лише при зміні мови; ховер не перемальовує екран: заголовок, чіпи й рядки меню мають окремі прямокутники, тож мишка не гальмує при швидкому проведенні. Друга колонка зсунута праворуч, довгі значення переносяться на наступний рядок за піксельною шириною (`utils/text::wrap_px`). Активний диск виділено зеленим у STORAGE. Розміри RAM, дисків, розділів і файлів проходять через `utils/math::format_size` (`B`/`KB`/`MB`/`GB`/`TB`, база 1024, один десятковий знак до 10). Історія витісняє дашборд, `clear` або клік по `Dashboard` повертає; події старту й hot-plug зберігає кільце `utils/events.rs`. Активний рядок редагує `terminal/line_edit.rs`: курсор стоїть на UTF-8-межі, `Left`/`Right`/`Home`/`End`/`Delete`, `Backspace` з автоповтором, вставка й клік мишею в смугу введення працюють у координатах видимого вікна; довгий рядок прокручується так, щоб курсор лишався видимим.
- [x] Діагностика на бут-екрані за запитом: журнал ядра під карткою малюється лише при затиснутому Shift (`BOOT.LOG` і команда `log` доступні завжди).
- [x] Редактор файлів (`terminal/editor.rs`, малювання в `terminal/mod.rs`): `edit <файл>` і `write <файл>` без тексту відкривають буфер, `Ctrl+S` пише через `VfsManager::write_file`, `Ctrl+V` вставляє багаторядковий текст (`Editor::insert_text`: нормалізація CRLF, таби в 4 пробіли, відкидання керівних символів, обрізання по UTF-8-межі й ліміту), `Ctrl+C` копіює поточний рядок, `Esc` виходить; із незбереженими змінами перший `Esc` показує попередження, другий — виходить без запису. Буфер — `Vec<String>` із байтовим обліком, нормалізацією CRLF і табів (4 пробіли), лімітом `EDITOR_MAX_BYTES = 256 KiB`; двійкові та завеликі файли відхиляються повідомленням. Курсор рухається стрілками (колонка зберігається в символах), `Home`/`End`, кліком миші; довгі рядки не переносяться, а прокручуються горизонтально навколо курсора (`line_edit::visible_window`), вертикальна прокрутка тримає курсор у видимих рядках. Рядок стану показує шлях, рядок:колонку, розкладку, розмір, `*` для змін і підказки; часткова перемальовка — `TerminalDirty.editor` (рядок або тіло + статус).
- [x] Розкладки клавіатури (`drivers/keymap.rs`): таблиці EN/UK над спільними фізичними клавішами PS/2 і USB HID; `Alt+Shift` циклічно перемикає на фронті натискання модифікатора (typematic не крутить розкладку), `keys eng|uk` — явно, `keys` без аргументу показує поточну. Розкладка вводу не залежить від мови інтерфейсу (`lang`), а `Key::Layout` змушує редактор одразу перемалювати статус. Українська таблиця повторює стандартну розкладку Windows (й ц у к е н г ш щ з х ї / ф і в а п р о л д ж є / я ч с м и т ь б ю .), цифри й символи лишаються ASCII. Командний рядок приймає будь-який неконтрольний символ (`!c.is_control()`), тому кирилиця працює і поза редактором.
- [x] Буфер обміну й пейджер (`terminal/mod.rs`, `terminal/pager.rs`): `Ctrl+C` копіює виділення мишею, а без виділення — весь вивід останньої команди (`last_output` заповнюється в `enter`, тому копія не залежить від того, скільки сторінок пейджера вже прокручено). У пейджері `Ctrl+C` копіює весь буфер (`Pager::all_text`), а не видиму сторінку; `TextPager::next_page` клонує рядки замість `mem::replace`, тому пейджер не втрачає вміст. `Esc` і `Q` закривають пейджер (у UK-розкладці фізична `Q` дає `й`). Багаторядковий або задовгий текст у командному рядку не обрізається, а показує підказку відкрити редактор (`PasteUseEditor`).
- [x] Локалізація (`utils/i18n.rs`, `utils/events.rs`): усі UI-рядки йдуть через `Msg` і `text(msg, uk)`, `tr()` лише вибирає мову; події дашборда зберігають `EventText` (`Msg`, `Drive`, `DriveModel`, `Text`) і перекладаються під час малювання, тому після `lang uk` події завантаження теж українською. Сирі дампи `usb`/`log` і бут-екран лишаються англійською як технічний вивід.
- [x] Пер-хендл GOP-діагностика: `MINDOS.LOG` логує режим (WxH, stride, fb-адресу) кожного GOP-хендла — ключ до машин з кількома відеоадаптерами.
- [x] Формати пікселів GOP за специфікацією: RGB, BGR і bitmask (канали декодуються з `PixelBitmask` за shift/bits), `BltOnly` відсікається з поясненням у `MINDOS.LOG`; backbuffer виділяється за `stride × height × 4`.

### Процесор, переривання, час

- [x] Власний GDT/TSS (RSP0 + три IST-стеки по 4 сторінки), LAPIC-таймер з калібруванням по RTC UIP (100 Hz), remap/mask 8259 PIC.
- [x] IDT з хендлерами всіх винятків x86_64, fault-екран з дампом регістрів і serial-логом, самотест `int3`.
- [x] Диспетч векторів з класами пріоритетів (TPR), черга відкладених робіт, hlt-idle з dirty-рендером; IOAPIC-роутинг через ACPI MADT; клавіатура PS/2 на IRQ1 (вектор 0x41) з safety-drain проти загублених edge.
- [x] Диски на перериваннях: AHCI через MSI (0x42), NVMe через MSI-X (0x43), чекання через hlt замість busy-polling, polling як fallback.
- [x] `kernel::task`: work-черга головного циклу, `block_on`/`wait_until` — єдиний механізм очікування для драйверів.
- [x] Дата-час сесії та стан машини: `SESSION:` (BCD/binary, 12/24 год, century-регістр, подвійне читання, валідація), `MACHINE:` (CPU, RAM, GOP, Secure Boot), `SECUREBOOT:` у `MINDOS.LOG`.
- [x] Коректне перезавантаження: `reboot` тригерить reset після рендерингу повідомлення; ланцюг ACPI RESET_REG → порт 0xCF9 → 8042 → triple fault.

### Пам'ять, диски, файлова система

- [x] Frame Allocator (4 KiB) і пул динамічної пам'яті ядра (4 MiB, `GlobalAlloc`), колекції `Vec`/`String`/`Box`.
- [x] Алокатор купи: вільні блоки — відсортований список `FreeBlock` із сирим `*mut` (на nightly `Option<*mut T>` займає 16 байтів, тож заголовок роздувався до 24 і переставав бути степенем двійки). `HEADER_BYTES = BLOCK_ALIGN = size_of::<FreeBlock>() = 16` з `const`-assert на степінь двійки; вирівнювання запиту піднімається до `BLOCK_ALIGN`, залишок менший за заголовок рахується в `lost_bytes`, а не губиться мовчки. Облік живих блоків — `live_bytes` + 32-класова гістограма (`class_of` за старшим бітом, `HEAP_CLASSES = 32`); `dealloc` перевіряє межі купи, вирівнювання й те, що блок ще не у вільному списку (`free_contains`), інакше ставить `corrupt` замість повторної вставки. `walk` обмежений `WALK_LIMIT = 1 << 14` вузлами й повертає `walk_ok = false` на циклі. Інваріант справного стану: `live_bytes + walk_free + lost_bytes = total_bytes`, `corrupt = false`; у стрес-прогоні `lost` тримається на 0, але сам по собі хвостовий залишок `< HEADER_BYTES` — не витік. Діагностика: команда `mem` (фізична RAM, live/total, walk, класи), рядок `MEM hotplug: live A -> B (Δ) | walk … | lost …` у журналі після кожної hot-plug події, `MEM trace` кожні 500 мс протягом 5 с після неї (тільки serial, щоб не забивати кільце журналу) і повний знімок у `panic_screen`.
- [x] ATA PIO, AHCI (IDENTIFY/READ/WRITE DMA, PRDT, MSI), NVMe (адмін/IO черги, PRP, Identify, MSI-X) — усі як `BlockDevice`. Ємність і адресацію розбирає спільний `drivers/ata_identify.rs`: слова 100–103 IDENTIFY дають повну 48-бітну LBA-ємність (слова 60–61 — лише LBA28, тобто 128 GiB), а прапорці слів 83/86 вирішують, чи можна слати EXT-команди. Без нульової ємності (fallback `2048` секторів) і з обрізанням до `u32::MAX`, бо `BlockDevice::sectors()` — `u32`.
- [x] Багатосекторні передачі на всіх трьох шляхах: PIO `READ SECTORS`/`WRITE SECTORS` до `MAX_PIO_SECTORS = 255` з одним `FLUSH CACHE` після батчу й очікуванням за таймером (`PIO_DATA_TIMEOUT_MS = 2000`, `PIO_IDLE_TIMEOUT_MS = 5000`, спін-фолбек `PIO_READY_SPINS`, поки тіки не пішли); AHCI `READ DMA`/`WRITE DMA` по `MAX_DMA_SECTORS = 128` (64 KiB, один PRDT-запис — більше не дозволяє однобайтове поле кількості у FIS); NVMe пачками по 8 команд (див. нижче). Коли диск і адреса виходять за LBA28, обидва драйвери автоматично переходять на `READ/WRITE SECTORS EXT` (`0x24`/`0x34`, шість регістрів адреси) і `READ/WRITE DMA EXT` (`0x25`/`0x35`, старші байти LBA у `fis[8..10]`), тому дані за межею 128 GiB доступні.
- [x] NVMe з глибиною черги: модуль розділено на `dma.rs` (арена DMA-пам'яті), `queue.rs` (`QueuePair`: tail/head/phase, push/pop завершень), `identify.rs` (чистий парсинг Identify: модель, `nsze`, `MDTS`) і `mod.rs` (драйвер). DMA-пам'ять береться з `FRAME_ALLOCATOR.allocate_contiguous_frames`, а не з купи ядра: 4 KiB сторінки під адмін-чергу, IO-чергу, Identify, по одній сторінці PRP-списку на слот і `MAX_IN_FLIGHT = 8` слотів по `SLOT_PAGES = 32` (128 KiB). Подання — один запис у SQ-doorbell на пачку, збирання — усі завершення з CQ за один прохід, один запис у CQ-doorbell. Завершення матчаться за `cid`; чуже завершення (запізніле після таймауту) просто з'їдається з кільця, тож черга не розсинхронізується. Розмір команди — `min(MDTS, 128 KiB)`, `const`-assert тримає `MAX_IN_FLIGHT < IO_QUEUE_ENTRIES`. QEMU/OVMF: NVMe ~640 MiB/s проти ~525 MiB/s із QD=1 (і ~497 MiB/s із 64 KiB на команду).
- [x] `bench [MiB]` міряє швидкість поточного диска; час — за TSC (`timer::tsc_hz()` кешує частоту з трьох вікон по 2 тіки й мінімуму, бо один тік 10 мс квантував результат). QEMU/OVMF: AHCI ~1015 MiB/s, NVMe ~640 MiB/s, ATA PIO ~5.5 MiB/s, xHCI USB ~57 MiB/s. Лайв ASUS Q505U (`PM951 NVMe`): `bench 4` — 121.8 MiB/s, `bench 256` — 789.1 MiB/s; `uptime` за 60 с по секундоміру дав рівно 60 с, тож TSC і тіки збігаються і цифра валідна.
- [x] Багатошинова PCI-енумерація через CF8/CFC з обходом PCI-to-PCI мостів.
- [x] FAT16/FAT32: VBR, ланцюги кластерів, LFN з checksum, 8.3 з `~N`, читання й запис на всіх накопичувачах, allocate-then-free з rollback, обидві FAT-копії, streaming `FilePager`. `rm` позначає 8.3-запис і всі його LFN-слоти як видалені (`0xE5`), звільняє ланцюг кластерів і відмовляє для каталогу (`FsError::IsDir`).
- [x] Спільний VFS-шар: `FileSystem`/`FileReader`, `NodeId`, `FsEntry`, `FsKind`, `partition.rs` (MBR+GPT, ESP/data) і `detect.rs`; FAT переведено за той самий інтерфейс без зміни UX. `partition.rs` віддає кожен розділ чесно: номер (GPT entry+1, MBR слот+1, `0` — весь диск), тип (ESP, basic data, recovery, MSR, FAT), розмір у МБ і фактичну ФС (FAT/NTFS/exFAT/BitLocker/unknown); `choose_default` вибирає лише читабельні розділи даних, ніколи ESP, recovery, MSR чи BitLocker. `Mount` зберігає повний `PartitionInfo`, тому `ensure_mount` перевикористовує вже змонтований розділ, а `mount_partition(drive, number)` монтує явно вказаний. Шляхи розбирає `path.rs`: префікс диска (`C:`, `C:\dir`), розділювачі `/` і `\`, `.` і `..` (clamp до кореня), багатосегментні `cd`/`ls`/`cat`/`write`/`mkdir`; `mkdir` створює відсутні батьківські каталоги. `..` тримається на стеку `(ім'я, батько)`, тому невдалий `cd` не змінює cwd, а `ls <path>` не перемикає поточний каталог. Порядок у `ls` задає `entry::sort_for_listing`: спершу каталоги, потім файли, всередині — без урахування регістру з точним іменем як tie-break; правило однакове для FAT, exFAT і NTFS. Розкладку `ls` робить `terminal/listing.rs`: ширина тексту ділиться на 1–3 колонки по ~30 символів, елементи йдуть зліва направо, каталоги й файли ніколи не ділять рядок, довге ім'я переноситься з відступом, розмір переходить на наступний рядок за потреби, між колонками ASCII-роздільник `" | "`. Розмір файлу форматує `math::format_size`, тому `ls`, `cat`/`read`, `drives` і дашборд показують однакові `KB`/`MB`/`GB`. Якщо список не вміщається у вільні рядки історії, його показує `pager.rs`: будь-яка клавіша — наступна порція, `q` — вихід, заголовок `Directory:` повторюється на кожній сторінці. Той самий пейджер обслуговує `help`, `drives` та інший багаторядковий вивід.
- [x] Мітки томів у `drives`: `fs::partition_label` диспетчеризує за `part.fs` і читає рівно стільки, скільки треба, без повного монтування: FAT — поле VBR `0x47` (відкидає `NO NAME`), exFAT — запис `0x83` у корені (UTF-16, до 11 символів за полем довжини), NTFS — резидентний атрибут `$VOLUME_NAME` (`0x60`) із запису MFT №3 (boot + MFT-runlist, без up-case таблиці). Це не додає рядків у `BOOT.LOG` і не тягне зайвих кілобайтів на кожен `drives`. Літер дисків (як у Windows) навмисно немає: вони живуть у реєстрі Windows і не є властивістю носія.
- [x] NTFS **read-only**: boot-сектор, MFT-записи з fixup, runlists (resident/non-resident), атрибути, каталогові індекси; перелік і пошук через MFT/index entries, потокове читання файлів будь-якого розміру. `NodeId` каталогу — `sequence << 48 | record`; перелік маскує його до номера запису і для читання запису, і для фільтра `parent`, інакше будь-який каталог нижче кореня давав `NotFound`. Індекс читається як `min(data_size, initialized_size)` з межею розміру розділу; блоки `INDX`, що не прочиталися, рахуються, дублікати ключів із вузлів B-tree прибираються за `(record, name)`, а якщо блоки були, але жоден не розібрано — `Corrupt` і рядок у `BOOT.LOG` замість порожнього списку. Запис навмисно відсутній — ризик пошкодити чужий том не виправданий.
- [x] exFAT **read/write**: boot-сектор і checksum, FAT, allocation bitmap, up-case table і NameHash, набори File/Stream/FileName із SetChecksum, каталоги на FAT-ланцюзі з розширенням на нові кластери, `NoFatChain` для суцільних файлів, створення/перезапис файлів і каталогів, потокове читання. Імена до 255 UTF-16 з валідацією за спекою. `rm` знімає біт InUse в усіх слотах набору та звільняє кластери в bitmap; каталог відхиляється.
- [x] Host-тести ФС: `tests/ntfs_unit.rs` (20, разом із синтетичним образом вкладених каталогів), `tests/entry_unit.rs` (5: порядок `ls`), `tests/exfat_unit.rs` (16, разом із парсером шляхів, резолвером і міткою тому) і `tests/partition_unit.rs` (5: GPT-скан із ESP/MSR/BitLocker, MBR 0x27, superfloppy, `choose_default`) на in-memory образах; Python-валідатори `tests/test_ntfs.py`/`test_exfat.py` розбирають записаний образ і звіряють boot-поля, ланцюги, bitmap, checksums і NameHash. Розкладку `ls` покриває `tests/listing_unit.rs` (8: кількість колонок, потік зліва направо, поділ тек і файлів, перенос довгого імені та розміру, готові одиниці, роздільник, порожній список), редагування рядка — `tests/line_edit_unit.rs` (13: UTF-8-межі, вставка/видалення посередині, ліміт, вікно прокрутки, клік→курсор), буфер редактора — `tests/editor_unit.rs` (23: CRLF/tab, двійкові та завеликі файли, вставка/склейка рядків, стрілки й колонка в символах, клік, прокрутка, ліміт, round-trip, багаторядкова вставка з CRLF/табами/кирилицею й лімітом), розкладки — `tests/keymap_unit.rs` (9: PS/2↔HID відповідність, shift/caps, українські рядки, цикл), а `format_size` — тести в `utils/math.rs`.
- [x] GPT: protective MBR → header → масив записів (ESP і Microsoft Basic Data з пріоритетом); офсети полів за спекою UEFI; повна діагностика мовчазних виходів парсера.
- [x] Алокатор FAT: вирівнювання скану на початок сектора FAT (зсув `start % entries_per_sector` виділяв зайняті кластери й перезаписував `BOOTX64.EFI`); повторна перевірка вільного кластера перед записом; безпечний `free_chain`.
- [x] Запис файлів `<1` кластера на реальних ESP (8 секторів/кластер): хвостові сектори пишуться нулями.

### PS/2 ввід (i8042)

- [x] Єдиний власник контролера `drivers/ps2.rs`: команди через `0x64`, дані через `0x60`, `0xAE`/`0xA8`, probe обох портів, config-байт (IRQ1 + IRQ12, translate, обидва clock-enable), вектори `0x41`/`0x44`, IOAPIC IRQ1/IRQ12.
- [x] Розподіл байтів за `STATUS.AUX` (біт 5): клавіатура й мишка не крадуть байти одна одної; окремі черги по 128 байт, увесь шлях — під `without_interrupts`, тож IRQ1/IRQ12 не інтерліваються посеред `status → data`.
- [x] PS/2 AUX мишка/тачпад: `RESET` (`0xFF` → `FA AA 00`) повертає пристрій у стандартний 3-байтний режим навіть після IntelliMouse/absolute-режиму прошивки; якщо reset не підтвердився — `SET_DEFAULTS` (`0xF6`), далі `ENABLE` (`0xF4`). ACK/self-test читаються синхронно до вмикання IRQ12; пакет 3-байтний із ресинхронізацією за бітом 3, інверсія Y (PS/2 — вгору, екран — вниз), кнопки, overflow → `saturated`. Це стандартний PS/2 mouse protocol, не vendor-specific: працює і з мишею, і з тачпадом у fallback-режимі.
- [x] Немає AUX-пристрою — `MOUSE: PS/2 aux not present` після 80 мс probe, далі працюють USB та I2C HID шляхи; на машині без i8042 (`0xFF`) контролер не чіпається взагалі.
- [x] QEMU (типові PS/2-пристрої машини): `MOUSE: PS/2 aux identify 0x00`, `MOUSE: IRQ12 -> vector 0x44`, рух `INPUT: mouse dx 120 dy 60`; повний `probe_mouse` 16/16 (клавіатура, виділення, клік, clipboard) і `run.py --test` — без регресій.

### HID over I2C (PNP0C50)

- [x] PCI-детект контролера: Intel LPSS описується класом `11/80` (Signal processing / Other), новіші платформи — `0C/80` (Serial bus / Other). Приймаються обидва класи; остаточний відбір — memory BAR, перехід у D0, `IC_COMP_TYPE = 0x44570140` і допустимі біти `IC_CON`. Скануються всі 8 функцій кожного пристрою: деякі прошивки не виставляють multi-function bit у header type, і функції 1–7 інакше невидимі. Serial bus з іншим subclass (SMBus тощо) логується й відсіюється. Кандидати беруться з ACPI (`_ADR` батьківського контролера), тому thermal/DPTF-блоки з тим самим класом не чіпаються.
- [x] Intel LPSS private bring-up: якщо `IC_COMP_TYPE` не DesignWare, для Intel-вендора й CAPS-типу I2C виконується послідовність із `intel-lpss`: clock gate (`priv+0x00`, біт 0), `RESETS = 0` → `0x7` (`priv+0x04`, FUNC|IDMA), 64-бітний remap BAR (`priv+0x40`), очікування `IC_COMP_TYPE`. Приватний блок — `BAR+0x200`. Лог показує CAPS, тип, component до/після; на не-Intel і не-I2C LPSS reset не виконується.
- [x] DesignWare I2C master: polling без переривань, 7-bit, збереження прошивних таймінгів, `IC_RX_TL`/`IC_TX_TL = 0`, `IC_DMA_CR = 0`, очищення 10-bit master. Бітова карта `IC_STATUS` звірена з `i2c-designware-core.h`: `ACTIVITY 0x1`, `TFNF 0x2`, `TFE 0x4`, `RFNE 0x8`, `RFF 0x10`, `MST_ACTIVITY 0x20`. Регресія `9b5b56f` мала `RFNE = 0x4`, тобто `TFE`: цикл читав `IC_DATA_CMD` на порожньому RX FIFO, отримував `RX_UNDER` і нулі замість даних, а «дескриптор» на `0x0003` був запізнілими байтами. Дані тепер ідуть конвеєром: read-команда ставиться лише за вільного місця в RX FIFO (глибини з `IC_COMP_PARAM_1`) і лише на потрібну кількість байтів, RX вичитується за `RFNE`, завершення — `STOP_DET` + усі команди видані + усі байти отримані. Коротке читання після `STOP_DET` — помилка, а не нулі; остання команда несе `STOP`. `TX_ABRT` знімається `IC_CLR_TX_ABRT` перед транзакцією і після NACK. Recovery: `ENABLE.ABORT` за наявності `MST_ACTIVITY`, disable → `drain_rx` → `clear` (індивідуальні `IC_CLR_*`, без `IC_CLR_INTR`) → enable. Таймаут транзакції масштабується від довжини (100 мс + 1 мс/байт), на збої логуються `IC_STATUS`, `IC_ENABLE_STATUS`, `IC_RAW_INTR_STAT`, `IC_TX_ABRT_SOURCE`, TX/RX FIFO level. Чисті інваріанти конвеєра винесено в `i2c/pipeline.rs` (5 host-тестів).
- [x] ACPI: DSDT береться з FADT (`X_DSDT`, fallback на legacy `DSDT`), SSDT — з XSDT/RSDT. DSDT не входить у XSDT, тому перша версія скану бачила лише 6 SSDT і давала хибні нулі на ASUS. Маркери `PNP0C50`/`ACPI0C50` шукаються і як ASCII, і як EisaId (4 байти little-endian). Парсер I2C Serial Bus descriptor (`0x8E`, TypeSpecificFlags, TypeDataLength, vendor data, ResourceSource) знаходить 7-bit адреси; вони йдуть першими, повний скан `0x08..0x77` — лише fallback.
- [x] AML-сканер простору імен (без інтерпретатора): `Name`, `Scope`, `Device`, `Method`, `If`, `Field`/`OperationRegion`, `Package`/`Buffer`, EisaId; витягує `_ADR`, `_HID`, `_CID`, `_CRS`. PNP0C50-вузол прив'язується до найближчого предка з `_ADR`, тобто до конкретної PCI-функції (`0x00150001` → `0:15.1`). Для кожного `Device` зберігається байтовий діапазон тіла (PkgLength), тому serial-bus дескриптор приписується найглибшому `Device`, у якому він лежить, і додатково звіряється з `ResourceSource` контролера. Це працює навіть коли `_CRS` — метод: шаблон ресурсу лежить у тілі цього ж пристрою. `_CRS`-метод позначається окремо, бо без інтерпретатора його не обчислити.
- [x] HIDI2C: читання HID descriptor за кандидатними регістрами (`0x0001`, `0x0003`, `0x0020`, `0x0010`) однією транзакцією з repeated start (2-байтна адреса регістра + 30 байтів) і суворою валідацією (довжина 30, bcdVersion `0x01xx`, report length, max input, ненульові регістри). `0x0001` стоїть першим, бо HIDI2C фіксує HID descriptor саме за цією адресою; решта — резерв. Повтор (2 спроби) виконується лише на транспортну помилку, хибний заголовок одразу переводить пошук на наступний регістр — інакше запізнілі байти попередньої транзакції приймаються за відповідь. NACK адреси (`IC_TX_ABRT_SOURCE` біт 0) зупиняє пробу цього кандидата й логується як `not acknowledged`. Кожна спроба пише один рядок зі станом контролера до і після (`status`, `enable`, `raw`, `abort`, `txflr`, `rxflr`), заголовком і першими 8 сирими байтами; порожній/недобраний FIFO не доповнюється нулями — така транзакція завершується помилкою `timeout`. Пошук обмежений бюджетом контролера (700 мс разом із bring-up): після вичерпання — лог `descriptor budget exhausted` і перехід до наступного кандидата. `_DSM` не викликається (без AML-інтерпретатора неможливо), але його тіло логується (`ACPI: HIDI2C _DSM at <path> in <block> offset <addr>, body N B: [hex]`) для звірки адреси дескриптора з прошивкою.
- [x] Послідовність bring-up за протоколом HID over I2C: команда пишеться в `wCommandRegister` як `[reg_lo, reg_hi, opcode, param]` (`SET_POWER=0x08` з `0x00`, `RESET=0x01` з `0x00`); порядок opcode/param — вимога специфікації, зворотний порядок пристрій ігнорує. Далі `SET_POWER(ON)` з повторною спробою, 60 мс, `RESET`, читання рівно 2 байтів відповіді (`0x00 0x00`) до 1000 мс, повторний `SET_POWER(ON)`, читання report descriptor з 3 спробами.
- [x] Input polling: читання input-регістру звичайним I2C read (без запису адреси регістру), формат `[len_lo, len_hi, payload…]`, де довжина **включає** 2-байтний заголовок (payload = `len - 2`), дедуплікація payload, ліміт 100 Гц, лічильник помилок і безпечне вимкнення пристрою. Якщо `wMaxInputLength` менший за оголошений у report descriptor звіт — лог і робота з урізаним буфером, а не відмова від пристрою.
- [x] Декодування HID: report ID, relative/absolute осі, Tip Switch (пріоритетніший за Contact Count), кнопки, колесо, масштабування абсолютних координат у пікселі екрана, `Logical Maximum` як беззнакове при невід'ємному мінімумі.
- [x] Host-тести без заліза: `tests/test_hid_core.py`, `tests/test_acpi_i2c.py`, `tests/test_acpi_fadt.py`, `tests/test_aml.py`, `tests/test_lpss.py`, `tests/test_i2c_pipeline.py` і `tests/test_ohci_desc.py` компілюють чисті модулі через `rustc --test`; QEMU не має моделі I2C-HID, тому реальна поведінка перевіряється лише лайв-тестом.
- [x] Лайв ASUS `21fcb80` — тачпад працює. `0:15.1 address 0x15 register 0x0001 attempt 1/2` → `header 0x001e` з першої спроби, `raw [1e, 00, 00, 01, 64, 01, 02, 00]`, стан після — `raw 0x110` (`TX_EMPTY|ACTIVITY`), без `RX_UNDER` і без `abort`; дескриптор `04f3:306f`, `report 0x0002/356 B`, `input 0x0003/16 B`, `command 0x0005`, `data 0x0006`; `pointer ready: 2 report(s), 3 button(s), absolute, input 16 B`; `INPUT: … I2C pointer 1`. Адреси без пристрою (`0x20` на `0:15.0`, `0x4c` на `0:15.1`) дають `not acknowledged` і не блокують пошук. `_DSM` логується як `ACPI: HIDI2C _DSM at \_SB_.PCI0.I2C1.ETPD._DSM …`, тобто адресу дескриптора підбирати не довелося — `0x0001` збігся з HIDI2C.
- [ ] Бюджет часу I2C HID: `storage ready` — 3240 мс проти 2320 мс до I2C-роботи; `I2C: digest | pointer device(s) N, M ms` показує фазу. Далі — зменшити `IDLE_TIMEOUT_MS`/`DISABLE_TIMEOUT_MS` на шляху NACK і перевірити, що LPSS bring-up не чекає повний таймаут.

### USB

- [x] Детект контролерів за PCI class `0C/03` і prog_if (UHCI `0x00`, OHCI `0x10`, EHCI `0x20`, xHCI `0x30`).
- [x] UHCI (frame list, QH/TD) і EHCI (async + periodic, QH/qTD, doorbell, legacy handoff).
- [x] OHCI: HCCA з 32-слотовою interrupt-таблицею і `DoneHead`, один постійний control-ED у `HcControlHeadED`, bulk-ED-и в `HcBulkHeadED`, interrupt-ED-и в periodic-таблиці сортувальним вставлянням за інтервалом (як `periodic_link` у Linux, включно з пропуском уже вставленого ED — без цього другий interrupt-ED створював самопосилання і HC зациклювався). Кожен TD-ланцюг закінчується dummy tail-TD; переозброєння зберігає hardware toggle з `ED_HEAD`, помилка його скидає. Control/bulk/interrupt мають окремі DMA-сторінки (HCCA, control, pipes, bulk buffer), порти живляться за `RH_A` (`NPS`/`PSM`/`POTPGT`), LS визначається за `RH_PS_LSDA`.
- [x] xHCI: command/transfer/event rings на TRB з cycle-інверсією, slot-контексти, Enable Slot → Address Device → Evaluate/Configure Endpoint, scratchpad, route string, TT-поля.
- [x] Hub-драйвер: дескриптор, живлення портів за `wHubCharacteristics`, reset/enable, вкладені хаби, визначення швидкості зі статусу порту.
- [x] HID-клавіатура й мишка (boot protocol, interrupt IN → ті самі `Key`, що й PS/2; колесо як 4-й байт).
- [x] USB mass storage (BOT): CBW/CSW, TEST UNIT READY / INQUIRY / READ CAPACITY(10) / READ10 / WRITE10, Bulk-Only Reset; флешка стає `BlockDevice` і монтується як FAT. Читання й запис ідуть багатосекторними `READ10`/`WRITE10` чанками (межа — `UsbHost::bulk_limit()`), а `FileReader` читає наперед до 8 секторів, тож пейджер і `cat` не роблять окремий BOT-round-trip на кожні 512 байт.
- [x] Fail-safe BOT: будь-яка транспортна помилка (`Timeout`, `Transaction`, `Halted`) проходить `settle()` — abort обох bulk-пайпів → Bulk-Only Reset → ClearFeature обох кінцевих точок → `reset_toggle` обох пайпів (до двох спроб) — і лише потім повтор. Якщо recovery не підтверджено повністю, диск позначається dead до кінця сесії й жодного нового CBW не отримує. Раніше data-таймаут `WRITE10` завершувався помилкою без скидання, пристрій лишався в data-фазі, і наступний CBW записувався як дані у FAT (лайв ASUS: `FAT[0] = 0x43425355`, ланцюг `BOOT.LOG` захопив чужий кластер).
- [x] Таймаути передач під бюджетом: `Budget` несе окремі зрізи для bulk (`transfer_cap_ms`) і control (`control_cap_ms`); `transfer_timeout_ms`/`control_timeout_ms` беруть менше із залишку бюджету й зрізу. На етапі probe накопичувача діють 300 мс на bulk і 300 мс на control, у звичайній роботі — 2000/1000 мс. Раніше control-передачі ігнорували бюджет, і мертвий пристрій тримав головний цикл по 1000 мс на кожну з п'яти команд reset recovery. Runtime-I/O (`read_sector`/`read_sectors`/`write_sector`/`write_sectors`) виставляє хосту власний бюджет на команду й повертає relaxed, тож тривала операція не лишає протухлий бюджет для наступного reset recovery.
- [x] Живлення root-портів (`PP`/`PPOWER`) до читання `CCS`/`CONNECT`, PCI Bus Master для всіх DMA-контролерів, сирі `PORTSC` і покрокові причини збою в журналі.
- [x] EHCI companion handover (`PORT_OWNER`): FS/LS-порт віддається UHCI або OHCI до першого скану, скани ідемпотентні.
- [x] EHCI legacy handoff: `EECP` з `HCCPARAMS[15:8]` як зсув у PCI config space, семофери BIOS/OS Owned, глушіння SMI, розрізнення `not found` / `has id` / `not required` / `complete` / `timed out`.
- [x] xHCI на реальному залізі: `CRCR`/`DCBAAP`/`ERSTBA`/`ERDP` двома 32-бітними записами low-first, `fence` перед doorbell, Link TRB у командному кільці; `halt()` до двох спроб із фактичним станом; кожна команда логує completion code і `USBSTS/CRCR/DCBAAP`.
- [x] Універсальні USB-порти xHCI: розбір Supported Protocol capabilities, запис `PORTSC` нейтральним значенням (`RO`+`RWS`), `PR` для обох протоколів, вихід із U3, `OCC`, power-cycle на повторній спробі, окремі бюджети скану/HID/storage, таймлайн переходів і рядки-дайджести.
- [x] EHCI periodic schedule для interrupt-передач: frame list з коректним типом QH, перебудова розкладу при нових трубах, split-транзакції для FS/LS за HS-хабом, одноразовий лог `periodic schedule running|NOT running` і дамп труби (токен qTD, overlay QH, `FRINDEX`, `USBSTS`).
- [x] Неблокуюче опитування interrupt-труби: `poll_interrupt` не чекає таймаут, а перевіряє активність qTD і повертає `None`, лишаючи переозброєння на наступний виклик. Блокуюче очікування на кожну трубу давало ~8–17 опитувань/с, release-звіти губились і клавіша «залипала».
- [x] Переозброєння qTD перед кожним звітом: скидання buffer pointer (`QTD_BUF0` і решти слотів), `QH_CURRENT_QTD`, overlay, потім current → alt → next. Контролер просуває buffer pointer після транзакції, тож без скидання наступний звіт писався в сусідній слот і псував `EP_CHAR`/`QH next`.
- [x] Розкладка мікрофреймів для кількох FS-труб на одному TT: `S-mask` — один біт на трубу (мікрофрейми 0..3), `C-mask` — біти +2..+4 від старту (USB 2.0 §11.18.4), групування за адресою TT-хаба. Коли всі труби стартували в мікрофреймі 0, контролер обслуговував їх по черзі.
- [x] Діагностика псування слотів: canary у кожному слоті (`slot canary … expected …`) і порівняння `EP_CHAR`/`EP_CAP` з розрахунковими (`QH damaged: … expected …`), плюс `microframe N` у дампі труби.
- [x] Запис FAT без перевиділення: `write_file` перевикористовує наявний ланцюг кластерів, добирає/звільняє його кінець і пише дані багатосекторними `WRITE10` чанками (межа — `UsbHost::bulk_limit()`); це прибрало ~1.4 с паузу на кожен пізній знімок `BOOT.LOG` і вікно, у якому губились release-звіти.
- [x] Швидке читання FAT: `UsbDrive::read_sectors` ріже `READ10` на чанки за `UsbHost::bulk_limit()` (xHCI/EHCI/OHCI — 8 секторів, UHCI — 2), `FileReader` тримає кеш до 8 секторів і віддає пейджеру по 512 байт без нового CBW, `entries_with_slots` читає каталог смугами по 8 секторів. QEMU xHCI: 4 MiB за 70 мс (57.1 MB/s) проти 470 мс (8.5 MB/s) із посекторним читанням; `usb bench` показує це на кожній машині.
- [x] Пакетні оновлення FAT: `apply_fat_updates` групує зміни за сектором таблиці — один read і один запис на кожну копію FAT замість read + два записи на кожен запис; `scan_free_clusters` шукає вільні кластери за один прохід, `cluster_chain` і `free_chain` кешують поточний сектор FAT. Раніше перший пізній знімок `BOOT.LOG`, який добирав кластери, робив десятки USB round-trip'ів по ~20 мс і блокував головний цикл на ~1.5 с.
- [x] `hid::poll` обслуговує всі клавіатури за тік, потім віддає першу клавішу з черг; раніше перша клавіатура з непорожньою чергою блокувала решту.
- [x] Періодичний idle-звіт boot-клавіатури: `SET_IDLE` зі скінченним інтервалом 32 мс (8 × 4 мс, HID 1.11 §7.2.4) як страховка від втраченого release. `GET_IDLE` після `SET_IDLE` у журналі показує фактичну поведінку пристрою: вбудована Apple-клавіатура `05ac:0253` повертає `8`, але idle-звітів не надсилає, BT-клавіатура `05ac:820a` повертає `0`. Тому залипання лікує не idle, а коректний data toggle у EHCI (нижче); `SET_IDLE` лишається для пристроїв, які його дотримують.
- [x] EHCI interrupt QH з `DTC=0`: toggle зберігається в overlay QH, а не в кожному qTD. Переозброєння після завершення переписує qTD (буфер, довжину, `Active`) і публікує `QH_NEXT_QTD`, не чистячи overlay. Раніше `DTC=1`, `clear_qh_overlay` і повторний arm зі старим toggle (перемикання в `interrupt_drain` відбувалося вже після arm) давали втрату першого release після простою. Програмний toggle у HID лишається джерелом істини тільки для UHCI; EHCI та xHCI ним не користуються.
- [x] UHCI NAK як «немає даних»: `poll_interrupt` зупиняє очікування на `NAK` у статусі TD і повертає `Ok(None)` замість `Timeout`. За специфікацією UHCI контролер не знімає `Active` з TD, який отримав NAK, тому колишній код чекав повні 10 мс і писав `drain error` на кожен холостий цикл опитування клавіатури (QEMU: 244 рядки за кілька секунд → 2 поодинокі збої під навантаженням).
- [x] Гаряче від'єднання USB: `poll_ports` у кожному HCD порівнює `CCS` з `claimed` без читання/скидання `CSC`, `release_port` знімає все піддерево локації (адреси, пайпи, слоти) і повертає `DeviceKey`, `hotplug.rs` викликає `hid::detach`/`msc::detach`, `poll_hotplug` у головному циклі з інтервалом 500 мс. Пристрої не видаляються, а позначаються неактивними (надгробки), щоб індекси, літери дисків і `Storage.id` лишалися стабільними; диск, чий пристрій зник, лишається у VFS із тим самим id, а читання падає через `dead`. Перевірено в QEMU на xHCI, EHCI, UHCI та OHCI (`device_del` флешки й клавіатури).
- [x] Гаряче підключення USB (Етапи 2 і 4): `poll_ports` віддає **крайові** події `Attached`/`Removed`, а не рівень `CCS`; прапорець `attach_reported` глушить повторний `Attached`, поки енумерація не вдалася; повтор тепер робить черга `Pending` (нижче), а не фізичне перетикання. `hotplug.rs` на `Attached` бере свіжий `Budget::after(HOST_SCAN_BUDGET_MS)`, викликає `rescan_ports` і probe лише одного пристрою (`probe_hid`/`probe_storage` — спільні з `usb::init`). Ресурси перевикористовуються: `usb/pool.rs` дає `AddressPool` (u128-бітсет адрес `1..=127`) для UHCI/EHCI/OHCI і `open_slot` (перший неактивний, інакше push до `MAX_PIPES`) для всіх HCD; xHCI додатково перевикористовує слоти через `drop_address`/`enable_slot`. `msc::attach` «оживляє» dead-запис того самого `DeviceKey`, зберігаючи `Storage.id` і літеру диска; `UsbHost::close_pipe` звільняє пайпи при невдалому attach. VFS оновлюється через `VfsManager::rescan_usb`: `BlockDevice::is_removable` відрізняє USB-диски, `msc::detect` віддає їх зі стабільними id, VFS замінює handle на місці, тож `drive b` після re-plug знову монтує диск. Перевірено в QEMU: xHCI/EHCI/UHCI/OHCI, по 3 цикли `device_del` → `device_add` для флешки й клавіатури, адреси й слоти (s1/s2) повторно використані, `VFS: drive 1 mounted` після кожного повернення.
- [x] Гаряче підключення USB (Етап 3, хаби): `PortLocation { root_port, path }` несе повний шлях (`RoutePath`), тож подія для пристрою за хабом має вигляд `port 3.1` (вкладений — `port 1.1.1`). `hub::poll` читає `C_PORT_CONNECTION` кожного порту хаба, скидає change-біт і віддає `Attached`/`Removed` лише на фронті (повторний `Attached` для вже відомого порту глушиться перевіркою `route.hub_address`/`hub_port`). `UsbHost::release_port` знімає пристрій і все піддерево за префіксом шляху (`RoutePath::is_prefix_of`): видалення хаба релізить його дітей, root-claim скидається лише для root-подій. `hub::rescan` — тихий варіант `hub::scan` для hot-plug (без повторного «hub addr N: X port(s)»), `root_port_connected` не дає опитувати хаби на вже від'єднаному root-порті. Перевірено в QEMU: UHCI й OHCI з `usb-hub`, клавіатура за хабом, вкладений хаб, видалення хаба (`port 1.1: removed, 2 device(s) released`, `port 1: removed, 3 device(s) released`) і повторна енумерація всього піддерева після `device_add`.
- [x] Вийнятий носій зникає з `drives`: `BlockDevice::is_online()` (типово `true`, у `UsbDrive` — `storage.alive()`) відрізняє живий пристрій від надгробка; `drives`/`disks` фільтрує офлайн-записи, а `mount_drive`/`list_dir`/`open_file`/`write_file`/`read_next`/`write_boot_log` повертають `FsError::DriveOffline` («Drive is removed or offline: insert the media and retry») замість «ATA sector read error». Індекси й літери при цьому не зсуваються, бо мертвий запис лишається у `VfsManager::drives`. Термінал реагує сам: головний цикл тримає `known_online = vfs.online_ids()` і після `poll_hotplug` додає `USB drive B removed` / `USB drive B connected` (en/uk) у кільце подій; на дашборді це оновлює секцію RECENT EVENTS, у режимі виводу — додає рядок історії.
- [x] Інваріант hotplug-синхронізації: `hotplug::poll` після релізу портів викликає `hid::sync`/`msc::sync` на кожному поллі — запис живий лише поки його `DeviceKey` є в `host.devices()`. Це прибирає клас panic, коли `detach` не збігався за ключем (наприклад, подія хаба чи повторна адресація), і робить стан HID/MSC самокоригованим. Panic тепер завжди пише рядок `PANIC: <msg> at <file>:<line>` у serial, щоб лайв-збій лишався в лозі.
- [x] Порядок teardown xHCI: `Disable Slot` → дочекатися completion → `DCBAA[slot] = 0` → лише потім `drop(Slot)`. Раніше `drop_address` звільняв `Slot` (контексти DMA й `ep0`) до завершення `Disable Slot`, а сторінки бралися з тієї ж 4-МіБ купи — контролер міг дописати в уже перевикористану пам'ять (DMA-UAF). Якщо `Disable Slot` не підтвердився, слот не звільняється, а їде в `quarantine: Vec<Slot>`: пам'ять лишається зарезервованою до кінця сесії, бо повертати її контролеру, який досі вважає слот активним, небезпечно. Слот у стані `Disabled` потребує лише `DCBAA = 0`. Труби звільняються і в синхронному шляху: `hid::detach(hosts, keys)`/`msc::detach(hosts, keys)` викликають `close_pipe`, а `msc::attach` закриває `in_pipe`, якщо `out_pipe` відкрити не вдалося.
- [x] Діагностика hot-plug у RAM: `usb/events.rs` — кільце на 96 подій (uptime, тип, хост, локація, адреса, етап, результат: `ok`/`failed (<error>)`/лічильник/мілісекунди), нічого не пише на диск і працює, навіть коли носій вийнято. `usb/trace.rs` — `AttachTrace` для накопичувача: `start → pipes → inquiry → capacity → done` з дельтою й сумарним часом, `failed (<error>)` на місці збою. `usb/diagnostics.rs` — знімок для команди `usb`: контролери, порти з `PORTSC`/`pls`/`claimed`/`reported`, активні пайпи з поточним dequeue й лічильником `desync`, записи накопичувачів, VFS-диски й boot-id, останні 24 події; `usb bench` читає 4 MiB з поточного диска чанками й друкує `MiB / ms / MB/s`. `savelog` — примусовий знімок журналу, коли носій на місці.
- [x] Придушення шторму `desync` у журналі: перші 8 рядків на пайп, далі кожен 64-й із номером (`(#N)`), решта подій мовчки; кільце boot-логу на 512 рядків більше не витісняється спамом одного слота. Сам цикл recovery поки не змінювався — спершу діагноз.
- [x] Обмежений probe накопичувача й повторна енумерація (2026-11-27): `msc::attach_location` повертає `AttachOutcome { Attached, Ignored, Failed }`, а режим `Recovery::Probe` зменшує `HARD_ATTEMPTS` до 1, `RECOVERY_ATTEMPTS` до 1 і `CAPACITY_ATTEMPTS` до 1 — невдала спроба коштує ~0.6 с замість 6.6 с. `hotplug::poll` тримає чергу `Pending { host, location, attempts, due, replug }`, виконує один крок за тік і після `Failed` планує software replug через 300 мс: `release_port` → `hid::detach`/`msc::detach` → `rescan_ports` → `hub::rescan` → probe, до 3 спроб. Енумерація hot-plug обмежує control-передачі 300 мс (`HOTPLUG_CONTROL_MS`), тож загублений після address device `GET_DESCRIPTOR` коштує 300 мс, а не 1000. `Removed` прибирає задачі за префіксом шляху, повторний `Attached` для тієї самої локації не дублюється. `settle` більше не робить `ClearFeature` після невдалого Bulk-Only Reset і не повторює коло, якщо reset не підтвердився. Стадія BOT (`cbw`/`data`/`csw`) пишеться в кільце подій, тож `usb` показує `failed Timeout [data]` без окремого журналу.
- [x] Етапні таймінги hot-plug: `hotplug::poll` міряє `scan`, `hub`, `hid`, `storage` для кожної `Attached`-події й пише `attach scan N ms, hub N ms, hid N ms, storage N ms`; подія `scanned` несе сумарний час. Це відділяє повільний reset порту від повільної BOT-команди.
- [x] Переприв'язка boot-тому після re-plug: якщо `boot_drive_id` офлайн, `VfsManager::rescan_usb` викликає `rebind_boot_drive` — пошук за `BootVolume` (`start_lba`/`sectors`/`signature`) і маркером `MINDOS.ID`, оновлення `boot_drive_id`, повторне монтування й запис `VFS: boot volume rebound X -> Y`. Без цього `write_boot_log`/`is_writable` трималися старого id, і журнал після повернення носія не писався.

### Плани

- [ ] Діагностика лайв-проб: перші сирі HID-репорти в hex, runtime-дамп журналу на флешку після старту термінала.
- [ ] Гаряче підключення USB на реальному залізі: QEMU покриває root-порти всіх чотирьох HCD, хаби на UHCI/OHCI і стрес `probe_stress.py` (облік купи, `lost 0`, без `corrupt`/`no free pipe`); виправлено порядок `Disable Slot → DCBAA = 0 → drop` з карантином слотів і повернення труб у sync-шляху. Лайв `bb97ae5`: мишка переживає перетикання, виймання флешки не дає panic; лишився окремий збій — після повторної вставки флешки система підвисає ~2 с і диск не повертається. Код-підтверджена причина шторму: `route_interrupt` ставить `desync`, а `recover_pipe` бере `ring.next_dequeue()` (хвіст продюсера) і доливає 16 TRB за ним — старі completion не матчаться, кожен цикл зсуває dequeue на `0x100`. 2 с збігається з `BULK_TIMEOUT_MS`. Діагностичний білд додає кільце подій, `usb`, `savelog` і етапні таймінги attach; фікс recovery (dequeue на найстаріший outstanding TRB, ліміт спроб) і повторів `attach_reported` — після лайв-діагнозу.
- [x] LED і цифровий блок: спільний стан `led_state`, PS/2 `0xED` і USB HID `SET_REPORT` (обидва кодування в `leds.rs`), `control_write_data` з data-стадією в xHCI/EHCI/UHCI; `drivers/keys.rs` — `numpad_key(pad, num_lock)` як єдина семантика (оператори й Enter не залежать від Num Lock, Num OFF дає стрілки на `8/2/4/6`). Перевірено в QEMU на трьох контролерах і в лайві на трьох машинах; частина клавіатур фізично без LED, тому стан підтверджено набраним текстом.
- [x] OHCI HCD: повний HCD для USB 1.1 (AMD/NVIDIA/VIA, промислові плати) — HID-клавіатура, мишка й mass storage; QEMU-стенд із `pci-ohci` і вимкненим i8042 підтвердив control, bulk IN/OUT і два interrupt-ED одночасно.
- [x] HID over I2C (`PNP0C50`): підтверджено на ASUS Q505U лайвом `21fcb80` — HID descriptor читається з першої спроби на `0x0001`, `pointer ready: 2 report(s), 3 button(s), absolute, input 16 B`, `INPUT: … I2C pointer 1`. `04f3:0903` на ASUS Q505U — це ELAN **fingerprint reader** (class `ff-00-00`), а не тачпад; тачпад тієї машини — I2C HID (`ELAN1200&COL02`).
- [ ] Бюджет часу I2C HID: `storage ready` виріс до 3240 мс проти 2320 мс до I2C-роботи; `I2C: digest | pointer device(s) N, M ms` покаже, скільки з цього припадає на фазу I2C (очікувано — таймаути NACK/`wait_idle` на адресах без пристрою).
- [ ] Базове віконне середовище.
