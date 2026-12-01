use core::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Uk,
}

static CURRENT_LANG: AtomicU8 = AtomicU8::new(0);

pub fn current_lang() -> Lang {
    if CURRENT_LANG.load(Ordering::Relaxed) == Lang::Uk as u8 {
        Lang::Uk
    } else {
        Lang::En
    }
}

pub fn set_lang(lang: Lang) {
    CURRENT_LANG.store(lang as u8, Ordering::Relaxed);
}

#[derive(Clone, Copy)]
pub enum Msg {
    HelpTitle,
    HelpDrives,
    HelpDrive,
    HelpLs,
    HelpCd,
    HelpMkdir,
    HelpPwd,
    HelpCat,
    HelpLang,
    HelpMem,
    HelpCpu,
    HelpInfo,
    HelpAbout,
    HelpClear,
    HelpEcho,
    HelpReboot,
    HelpInt3,
    HelpUptime,
    HelpInstall,
    HelpUninstall,

    LogTitle,
    LogEmpty,
    HelpLog,
    HelpUsb,
    HelpSavelog,
    HelpBench,
    BadBenchSize,
    BenchPrefix,
    BenchIn,
    BenchMillis,
    BenchSpeed,
    InstallTitle,
    InstallUsage,
    InstallNoTargets,
    InstallNoPartition,
    InstallWholeDisk,
    InstallWholeDiskHint,
    InstallDryRunTitle,
    InstallDone,
    InstallEntryFailed,
    InstallSecureBoot,
    InstallImageMissing,
    InstallImageTooLarge,
    InstallVerifyFailed,
    InstallFreePrefix,
    UninstallDone,
    UninstallNotFound,
    UninstallEntryLeft,
    NoDrivesDetected,
    StorageTitle,
    ActiveMark,
    DriveRemovedSuffix,
    DriveAttachedSuffix,
    MountedShortMark,
    PartEsp,
    PartBasic,
    PartRecovery,
    PartMsr,
    PartOther,
    PartBitLocker,
    PartUnknownFs,
    PartWholeDisk,
    NoPartTable,
    UsageDrive,
    SwitchedPrefix,
    PartitionWord,
    PartitionNumber,
    ChoosePartitionHint,
    NoDataPartition,
    UnreadablePartition,
    PartitionNotFound,
    BadPartitionNumber,
    BadDriveNumber,
    CurrentPathPrefix,
    DirTitlePrefix,
    EmptyDir,
    UsageCat,
    EmptyFile,
    BinaryPrefix,
    CatHeaderPrefix,
    PagerHint,
    PagerEnd,
    LogEnd,
    ListingEnd,
    OutputEnd,
    PagerQuit,
    BadLang,
    LangNow,
    UnknownCommand,
    RebootMsg,
    BootOk,
    DashboardHint,
    BootLogSaved,
    BootLogFailed,
    BootDiagTitle,
    ErrNoDrive,
    ErrNoMount,
    ErrNoBootVolume,
    ErrDriveNotFound,
    ErrDriveOffline,
    ErrNotFound,
    ErrDirNotFound,
    ErrBadSignature,
    ErrNotFat,
    ErrSectorSize,
    ErrRead,
    ErrWrite,
    ErrReadOnly,
    ErrTimeout,
    ErrBufferTooSmall,
    ErrNoSpace,
    ErrExists,
    ErrReadOnlyFs,
    ErrUnsupportedFs,
    ErrEncrypted,
    ErrPartitionNotFound,
    ErrUnsupportedFeature,
    ErrCorrupt,
    ErrInvalidName,
    ErrIsDir,
    UsageWrite,
    WriteOkPrefix,
    UsageMkdir,
    MkdirOkPrefix,
    HelpWrite,
    KeysNowPrefix,
    BadKeys,
    HelpKeys,
    UsageEdit,
    HelpEdit,
    UsageRm,
    RmOkPrefix,
    HelpRm,
    EditorHint,
    EditorUnsaved,
    EditorSavedPrefix,
    EditorBinary,
    EditorTooLarge,
    EditorCopied,
    PasteUseEditor,
    Int3Ok,
    AboutTagline,
    AboutLicense,
    AboutWarranty,
    AboutLicenseFile,
    AboutSourcePrefix,
    AboutBuildPrefix,
    AboutCopyright,
    InfoTitlePrefix,
    InfoBuildPrefix,
    InfoArch,
    InfoStorage,
    InfoHeapPrefix,
    InfoHeapSuffix,
    InfoInput,
    InfoLicense,
    UptimePrefix,
    UptimeDays,
    UptimeHours,
    UptimeMinutes,
    UptimeSeconds,
    CpuPrefix,
    MemPhysicalPrefix,
    MemFreeOf,
    MemTotalSuffix,
    MemKernelPrefix,
    MemInUseOf,
    MemKernelTotalSuffix,
    MemHeapWalkPrefix,
    MemFreeSuffix,
    MemNodeOne,
    MemNodeFew,
    MemNodeMany,
    MemCycle,
    MemCorrupt,
    MemUpToPrefix,
    MemBytesSuffix,
    MemBlockOne,
    MemBlockFew,
    MemBlockMany,
    MemKiBSuffix,

    StorageOffline,
    WeekdaySun,
    WeekdayMon,
    WeekdayTue,
    WeekdayWed,
    WeekdayThu,
    WeekdayFri,
    WeekdaySat,
    SectionSystem,
    SectionStorage,
    SectionUsb,
    SectionEvents,
    LabelCpu,
    LabelRam,
    LabelBoot,
    LabelBuild,
    ChipFiles,
    ChipDrives,
    ChipLang,
    ChipLog,
    ChipHelp,
    ChipAbout,
    DashboardChip,
    ThreadsOne,
    ThreadsFew,
    ThreadsMany,
    StorageMoreSuffix,
    UsbDevicesOne,
    UsbDevicesFew,
    UsbDevicesMany,
    UsbNoControllers,
    UsbKeyboard,
    UsbMouse,
    UsbStorage,
    UsbHub,
    UsbNone,
    EventsEmpty,
    EventTerminalReady,
    EventLogSaved,
    EventLogFailed,
    EventDrivePrefix,
}

pub fn plural(count: u32, one: Msg, few: Msg, many: Msg) -> &'static str {
    let msg = match plural_form(count, current_lang()) {
        0 => one,
        1 => few,
        _ => many,
    };
    tr(msg)
}

fn plural_form(count: u32, lang: Lang) -> u8 {
    let n100 = count % 100;
    let n10 = count % 10;
    match lang {
        Lang::En => {
            if count == 1 {
                0
            } else {
                2
            }
        }
        Lang::Uk => {
            if n10 == 1 && n100 != 11 {
                0
            } else if (2..=4).contains(&n10) && !(12..=14).contains(&n100) {
                1
            } else {
                2
            }
        }
    }
}

pub fn tr(msg: Msg) -> &'static str {
    text(msg, current_lang() == Lang::Uk)
}

fn text(msg: Msg, uk: bool) -> &'static str {
    match msg {
        Msg::HelpTitle => {
            if uk {
                "Доступні команди:"
            } else {
                "Available commands:"
            }
        }
        Msg::HelpDrives => {
            if uk {
                "показати знайдені накопичувачі (ATA/AHCI/NVMe/USB)"
            } else {
                "List detected ATA/IDE storage devices"
            }
        }
        Msg::HelpDrive => {
            if uk {
                "перемкнути диск або його розділ (drive A, drive A 3)"
            } else {
                "Switch a drive or one of its partitions (drive A, drive A 3)"
            }
        }
        Msg::HelpLs => {
            if uk {
                "показати вміст каталогу (ls [шлях])"
            } else {
                "List directory contents (ls [path])"
            }
        }
        Msg::HelpCd => {
            if uk {
                "перейти до каталогу (cd <шлях>, cd .., cd /, cd C:\\)"
            } else {
                "Change directory (cd <path>, cd .., cd /, cd C:\\)"
            }
        }
        Msg::HelpMkdir => {
            if uk {
                "створити каталог разом з відсутніми батьківськими"
            } else {
                "Create a directory and any missing parents"
            }
        }
        Msg::HelpPwd => {
            if uk {
                "показати поточний шлях"
            } else {
                "Print current working path"
            }
        }
        Msg::HelpCat => {
            if uk {
                "прочитати та показати текстовий файл сторінками (cat або read)"
            } else {
                "Read and display a text file page by page (cat or read)"
            }
        }
        Msg::HelpLang => {
            if uk {
                "змінити мову інтерфейсу"
            } else {
                "Switch interface language"
            }
        }
        Msg::HelpMem => {
            if uk {
                "показати статистику RAM та динамічної пам'яті ядра"
            } else {
                "Display RAM and kernel memory pool statistics"
            }
        }
        Msg::HelpCpu => {
            if uk {
                "показати модель процесора через CPUID"
            } else {
                "Display CPU model via CPUID"
            }
        }
        Msg::HelpInfo => {
            if uk {
                "показати архітектуру системи"
            } else {
                "Display kernel system architecture"
            }
        }
        Msg::HelpAbout => {
            if uk {
                "автор, ліцензія та джерело коду"
            } else {
                "Author, licence and source code"
            }
        }
        Msg::HelpClear => {
            if uk {
                "очистити екран терміналу"
            } else {
                "Clear terminal buffer"
            }
        }
        Msg::HelpEcho => {
            if uk {
                "вивести повідомлення"
            } else {
                "Print message arguments"
            }
        }
        Msg::HelpReboot => {
            if uk {
                "апаратне перезавантаження"
            } else {
                "Hardware system reset"
            }
        }
        Msg::HelpInt3 => {
            if uk {
                "самоперевірка IDT: навмисний breakpoint-виняток"
            } else {
                "IDT self-test: trigger a breakpoint exception"
            }
        }
        Msg::HelpUptime => {
            if uk {
                "час роботи системи від старту ядра"
            } else {
                "Time since the kernel started"
            }
        }
        Msg::HelpInstall => {
            if uk {
                "встановити Mind OS на ESP диска (додайте check для перевірки)"
            } else {
                "Install Mind OS to a disk ESP (add check for a dry run)"
            }
        }
        Msg::HelpUninstall => {
            if uk {
                "видалити Mind OS з ESP і прибрати завантажувальний запис"
            } else {
                "Remove Mind OS from an ESP and drop its boot entry"
            }
        }
        Msg::HelpLog => {
            if uk {
                "показати журнал ядра з моменту старту"
            } else {
                "Show the kernel log since boot"
            }
        }
        Msg::HelpUsb => {
            if uk {
                "стан USB: контролери, порти, пайпи, накопичувачі, події"
            } else {
                "USB state: controllers, ports, pipes, storage, events"
            }
        }
        Msg::HelpBench => {
            if uk {
                "виміряти швидкість читання поточного диска (типово 4 MiB)"
            } else {
                "Measure the current drive read speed (4 MiB by default)"
            }
        }
        Msg::BadBenchSize => {
            if uk {
                "вкажи розмір у MiB, напр. bench 16"
            } else {
                "Specify the size in MiB, e.g. bench 16"
            }
        }
        Msg::BenchPrefix => {
            if uk {
                "Тест читання: "
            } else {
                "Storage read: "
            }
        }
        Msg::BenchIn => {
            if uk {
                " за "
            } else {
                " in "
            }
        }
        Msg::BenchMillis => {
            if uk {
                " мс, "
            } else {
                " ms, "
            }
        }
        Msg::BenchSpeed => {
            if uk {
                " MiB/с"
            } else {
                " MiB/s"
            }
        }
        Msg::HelpSavelog => {
            if uk {
                "примусово зберегти журнал у BOOT.LOG"
            } else {
                "Force-save the kernel log to BOOT.LOG"
            }
        }
        Msg::LogTitle => {
            if uk {
                "Журнал ядра:"
            } else {
                "Kernel log:"
            }
        }
        Msg::LogEmpty => {
            if uk {
                "Журнал порожній."
            } else {
                "Log is empty."
            }
        }
        Msg::InstallTitle => {
            if uk {
                "Куди встановлювати Mind OS:"
            } else {
                "Mind OS install targets:"
            }
        }
        Msg::InstallUsage => {
            if uk {
                "Використання: install <диск> [check] | uninstall <диск>"
            } else {
                "Usage: install <drive> [check] | uninstall <drive>"
            }
        }
        Msg::InstallNoTargets => {
            if uk {
                "Не знайдено жодного FAT32-розділу, придатного для ESP."
            } else {
                "No FAT32 partition suitable for an ESP was found."
            }
        }
        Msg::InstallNoPartition => {
            if uk {
                "На цьому диску немає FAT32-розділу з таблицею розділів."
            } else {
                "This drive has no FAT32 partition with a partition table."
            }
        }
        Msg::InstallWholeDisk => {
            if uk {
                "FAT на весь диск без таблиці розділів:"
            } else {
                "Whole-disk FAT without a partition table:"
            }
        }
        Msg::InstallWholeDiskHint => {
            if uk {
                "Для встановлення потрібен ESP або FAT-розділ на MBR/GPT."
            } else {
                "Installation needs an ESP or a FAT partition on MBR/GPT."
            }
        }
        Msg::InstallDryRunTitle => {
            if uk {
                "Перевірка — нічого не записано:"
            } else {
                "Dry run — nothing was written:"
            }
        }
        Msg::InstallDone => {
            if uk {
                "Mind OS встановлено. Перезавантажтеся й виберіть «Mind OS» у меню завантаження."
            } else {
                "Mind OS installed. Reboot and pick \"Mind OS\" in the boot menu."
            }
        }
        Msg::InstallEntryFailed => {
            if uk {
                "Файли скопійовано, але завантажувальний запис UEFI створити не вдалося. Додайте \\EFI\\MindOS\\BOOTX64.EFI вручну."
            } else {
                "Files copied, but the UEFI boot entry could not be created. Add \\EFI\\MindOS\\BOOTX64.EFI manually."
            }
        }
        Msg::InstallSecureBoot => {
            if uk {
                "Secure Boot увімкнено: новий запис не завантажиться, доки Secure Boot не вимкнено."
            } else {
                "Secure Boot is on: the new entry will not boot until Secure Boot is disabled."
            }
        }
        Msg::InstallImageMissing => {
            if uk {
                "Не вдалося прочитати поточний образ із завантажувального тому."
            } else {
                "Cannot read the running image from the boot volume."
            }
        }
        Msg::InstallImageTooLarge => {
            if uk {
                "Поточний образ завеликий для копіювання в пам'яті."
            } else {
                "The running image is too large to copy in memory."
            }
        }
        Msg::InstallVerifyFailed => {
            if uk {
                "Перевірка не пройдена: скопійований файл відрізняється від образу."
            } else {
                "Verification failed: the copied file does not match the image."
            }
        }
        Msg::InstallFreePrefix => {
            if uk {
                "  вільно: "
            } else {
                "  free: "
            }
        }
        Msg::UninstallDone => {
            if uk {
                "Mind OS видалено з цього диска."
            } else {
                "Mind OS removed from this drive."
            }
        }
        Msg::UninstallNotFound => {
            if uk {
                "Mind OS не встановлено на цьому диску."
            } else {
                "Mind OS is not installed on this drive."
            }
        }
        Msg::UninstallEntryLeft => {
            if uk {
                "Завантажувальний запис не видалено: служби виконання UEFI недоступні."
            } else {
                "Boot entry not removed: UEFI runtime services are unavailable."
            }
        }
        Msg::NoDrivesDetected => {
            if uk {
                "Накопичувачів ATA не виявлено."
            } else {
                "No ATA storage devices detected."
            }
        }
        Msg::StorageTitle => {
            if uk {
                "Підключені накопичувачі:"
            } else {
                "Connected Storage Devices:"
            }
        }
        Msg::ActiveMark => {
            if uk {
                "  <-- АКТИВНИЙ"
            } else {
                "  <-- ACTIVE"
            }
        }
        Msg::DriveRemovedSuffix => {
            if uk {
                " вийнято"
            } else {
                " removed"
            }
        }
        Msg::DriveAttachedSuffix => {
            if uk {
                " підключено"
            } else {
                " connected"
            }
        }
        Msg::MountedShortMark => {
            if uk {
                " <-- змонтований"
            } else {
                " <-- mounted"
            }
        }
        Msg::PartEsp => {
            if uk {
                "EFI система"
            } else {
                "EFI system"
            }
        }
        Msg::PartBasic => {
            if uk {
                "дані"
            } else {
                "basic data"
            }
        }
        Msg::PartRecovery => {
            if uk {
                "відновлення"
            } else {
                "recovery"
            }
        }
        Msg::PartMsr => {
            if uk {
                "MSR"
            } else {
                "MSR"
            }
        }
        Msg::PartOther => {
            if uk {
                "розділ"
            } else {
                "partition"
            }
        }
        Msg::PartBitLocker => {
            if uk {
                "BitLocker (заблоковано)"
            } else {
                "BitLocker (locked)"
            }
        }
        Msg::PartUnknownFs => {
            if uk {
                "невідома ФС"
            } else {
                "unknown FS"
            }
        }
        Msg::PartWholeDisk => {
            if uk {
                "весь диск"
            } else {
                "whole disk"
            }
        }
        Msg::NoPartTable => {
            if uk {
                "таблиця розділів не розпізнана"
            } else {
                "partition table not recognised"
            }
        }
        Msg::UsageDrive => {
            if uk {
                "Використання: drive <літера|номер> [розділ] (наприклад, drive C або drive C 3)"
            } else {
                "Usage: drive <letter|number> [partition] (e.g. drive C or drive C 3)"
            }
        }
        Msg::SwitchedPrefix => {
            if uk {
                "Перемкнено на диск "
            } else {
                "Switched to drive "
            }
        }
        Msg::PartitionWord => {
            if uk {
                ", розділ "
            } else {
                ", partition "
            }
        }
        Msg::PartitionNumber => {
            if uk {
                "номер"
            } else {
                "number"
            }
        }
        Msg::ChoosePartitionHint => {
            if uk {
                "Явно виберіть розділ: drive "
            } else {
                "Pick a partition explicitly: drive "
            }
        }
        Msg::NoDataPartition => {
            if uk {
                "Немає читабельних розділів даних: ESP, recovery, MSR і BitLocker автоматично не монтуються"
            } else {
                "No readable data partitions: ESP, recovery, MSR and BitLocker are not mounted automatically"
            }
        }
        Msg::UnreadablePartition => {
            if uk {
                "Розділ не читається: невідома або зашифрована файлова система"
            } else {
                "Partition is not readable: unknown or encrypted filesystem"
            }
        }
        Msg::PartitionNotFound => {
            if uk {
                "Розділ не знайдено на диску "
            } else {
                "Partition not found on drive "
            }
        }
        Msg::BadPartitionNumber => {
            if uk {
                "Некоректний номер розділу"
            } else {
                "Invalid partition number"
            }
        }
        Msg::BadDriveNumber => {
            if uk {
                "Некоректний диск. Введи літеру (A, B, C, ...) або число (0..3)"
            } else {
                "Invalid drive. Enter a letter (A, B, C, ...) or a number (0..3)"
            }
        }
        Msg::CurrentPathPrefix => {
            if uk {
                "Поточний шлях: "
            } else {
                "Current path: "
            }
        }
        Msg::DirTitlePrefix => {
            if uk {
                "Каталог: "
            } else {
                "Directory: "
            }
        }
        Msg::EmptyDir => {
            if uk {
                "  (каталог порожній)"
            } else {
                "  (directory is empty)"
            }
        }
        Msg::UsageCat => {
            if uk {
                "Використання: cat|read <назва_файлу>"
            } else {
                "Usage: cat|read <filename>"
            }
        }
        Msg::EmptyFile => {
            if uk {
                "(файл порожній)"
            } else {
                "(file is empty)"
            }
        }
        Msg::BinaryPrefix => {
            if uk {
                "[Бінарний файл] Розмір: "
            } else {
                "[Binary file] Size: "
            }
        }
        Msg::CatHeaderPrefix => {
            if uk {
                "Вміст файлу "
            } else {
                "Contents of "
            }
        }
        Msg::PagerHint => {
            if uk {
                "-- Далі -- SPACE/ENTER: далі, ESC/Q: вихід"
            } else {
                "-- More -- SPACE/ENTER: next page, Q: quit"
            }
        }
        Msg::PagerEnd => {
            if uk {
                "(кінець файлу)"
            } else {
                "(end of file)"
            }
        }
        Msg::LogEnd => {
            if uk {
                "(кінець журналу)"
            } else {
                "(end of log)"
            }
        }
        Msg::ListingEnd => {
            if uk {
                "(кінець списку)"
            } else {
                "(end of listing)"
            }
        }
        Msg::OutputEnd => {
            if uk {
                "(кінець виводу)"
            } else {
                "(end of output)"
            }
        }
        Msg::PagerQuit => {
            if uk {
                "(перегляд скасовано)"
            } else {
                "(view cancelled)"
            }
        }
        Msg::BadLang => {
            if uk {
                "Невідома мова. Варіанти: en, uk"
            } else {
                "Unknown language. Options: en, uk"
            }
        }
        Msg::LangNow => {
            if uk {
                "Мова: українська"
            } else {
                "Language: English"
            }
        }
        Msg::UnknownCommand => {
            if uk {
                "Невідома команда. Введи 'help' для списку команд."
            } else {
                "Unknown command. Type 'help' for available commands."
            }
        }
        Msg::RebootMsg => {
            if uk {
                "Апаратне перезавантаження..."
            } else {
                "Rebooting hardware..."
            }
        }
        Msg::Int3Ok => {
            if uk {
                "Breakpoint-виняток (#BP) перехоплено IDT — виконання продовжено."
            } else {
                "Breakpoint exception (#BP) caught by IDT — execution resumed."
            }
        }
        Msg::UptimePrefix => {
            if uk {
                "Час роботи: "
            } else {
                "Uptime: "
            }
        }
        Msg::UptimeDays => {
            if uk {
                "д "
            } else {
                "d "
            }
        }
        Msg::UptimeHours => {
            if uk {
                "год "
            } else {
                "h "
            }
        }
        Msg::UptimeMinutes => {
            if uk {
                "хв "
            } else {
                "m "
            }
        }
        Msg::UptimeSeconds => {
            if uk {
                "с"
            } else {
                "s"
            }
        }
        Msg::CpuPrefix => {
            if uk {
                "Процесор: "
            } else {
                "CPU: "
            }
        }
        Msg::MemPhysicalPrefix => {
            if uk {
                "Фізична RAM : "
            } else {
                "Physical RAM : "
            }
        }
        Msg::MemFreeOf => {
            if uk {
                " MB вільно / "
            } else {
                " MB free / "
            }
        }
        Msg::MemTotalSuffix => {
            if uk {
                " MB всього"
            } else {
                " MB total"
            }
        }
        Msg::MemKernelPrefix => {
            if uk {
                "Пам'ять ядра: "
            } else {
                "Kernel Memory: "
            }
        }
        Msg::MemInUseOf => {
            if uk {
                " KiB використано / "
            } else {
                " KiB in use / "
            }
        }
        Msg::MemKernelTotalSuffix => {
            if uk {
                " KiB всього"
            } else {
                " KiB total"
            }
        }
        Msg::MemHeapWalkPrefix => {
            if uk {
                "Обхід купи  : "
            } else {
                "Heap walk    : "
            }
        }
        Msg::MemFreeSuffix => {
            if uk {
                " KiB вільно, "
            } else {
                " KiB free, "
            }
        }
        Msg::MemNodeOne => {
            if uk {
                " вузол"
            } else {
                " node"
            }
        }
        Msg::MemNodeFew => {
            if uk {
                " вузли"
            } else {
                " nodes"
            }
        }
        Msg::MemNodeMany => {
            if uk {
                " вузлів"
            } else {
                " nodes"
            }
        }
        Msg::MemCycle => {
            if uk {
                ", цикл"
            } else {
                ", cycle"
            }
        }
        Msg::MemCorrupt => {
            if uk {
                ", пошкоджено"
            } else {
                ", corrupt"
            }
        }
        Msg::MemUpToPrefix => {
            if uk {
                "  до "
            } else {
                "  up to "
            }
        }
        Msg::MemBytesSuffix => {
            if uk {
                " B: "
            } else {
                " B: "
            }
        }
        Msg::MemBlockOne => {
            if uk {
                " блок, "
            } else {
                " block, "
            }
        }
        Msg::MemBlockFew => {
            if uk {
                " блоки, "
            } else {
                " blocks, "
            }
        }
        Msg::MemBlockMany => {
            if uk {
                " блоків, "
            } else {
                " blocks, "
            }
        }
        Msg::MemKiBSuffix => {
            if uk {
                " KiB"
            } else {
                " KiB"
            }
        }
        Msg::BootOk => {
            if uk {
                "Ядро Mind OS успішно завантажено."
            } else {
                "Mind OS bare-metal kernel loaded successfully."
            }
        }
        Msg::DashboardHint => {
            if uk {
                "Введи 'help' для списку команд або натисни кнопку нижче:"
            } else {
                "Type 'help' for commands or click a button below:"
            }
        }
        Msg::BootLogSaved => {
            if uk {
                "Діагностичний лог збережено в BOOT.LOG на поточному диску."
            } else {
                "Verbose boot log saved to BOOT.LOG on the current drive."
            }
        }
        Msg::BootDiagTitle => {
            if uk {
                "Журнал завантаження:"
            } else {
                "Boot log:"
            }
        }
        Msg::BootLogFailed => {
            if uk {
                "Не вдалося зберегти BOOT.LOG (немає доступного диска)."
            } else {
                "Could not save BOOT.LOG (no writable disk)."
            }
        }
        Msg::ErrNoDrive => {
            if uk {
                "Не вибрано активний диск"
            } else {
                "No active storage drive"
            }
        }
        Msg::ErrNoMount => {
            if uk {
                "Файлову систему не змонтовано"
            } else {
                "Filesystem not mounted"
            }
        }
        Msg::ErrNoBootVolume => {
            if uk {
                "Том завантаження не знайдено серед дисків"
            } else {
                "Boot volume not found among drives"
            }
        }
        Msg::ErrDriveNotFound => {
            if uk {
                "Диск не знайдено серед підключених пристроїв"
            } else {
                "Drive not found among connected devices"
            }
        }
        Msg::ErrDriveOffline => {
            if uk {
                "Диск вийнято або недоступний: вставте носій і повторіть"
            } else {
                "Drive is removed or offline: insert the media and retry"
            }
        }
        Msg::ErrNotFound => {
            if uk {
                "Файл не знайдено в поточному каталозі"
            } else {
                "File not found in current directory"
            }
        }
        Msg::ErrDirNotFound => {
            if uk {
                "Каталог не знайдено"
            } else {
                "Directory not found"
            }
        }
        Msg::ErrBadSignature => {
            if uk {
                "Некоректний підпис завантажувального сектора (немає 0x55AA)"
            } else {
                "Invalid boot sector signature (missing 0x55AA)"
            }
        }
        Msg::ErrNotFat => {
            if uk {
                "Це не файлова система FAT"
            } else {
                "Not a FAT filesystem"
            }
        }
        Msg::ErrSectorSize => {
            if uk {
                "Підтримуються тільки диски з розміром сектора 512 байт"
            } else {
                "Only disks with 512-byte sectors are supported"
            }
        }
        Msg::ErrRead => {
            if uk {
                "Помилка читання сектора ATA (ERR/DF)"
            } else {
                "ATA sector read error (ERR/DF)"
            }
        }
        Msg::ErrTimeout => {
            if uk {
                "Таймаут очікування сектора ATA"
            } else {
                "ATA sector read timeout"
            }
        }
        Msg::ErrBufferTooSmall => {
            if uk {
                "Буфер сектора менший за 512 байтів"
            } else {
                "Sector buffer is smaller than 512 bytes"
            }
        }
        Msg::ErrWrite => {
            if uk {
                "Помилка запису сектора"
            } else {
                "Sector write error"
            }
        }
        Msg::ErrReadOnly => {
            if uk {
                "Диск доступний лише для читання: запис дозволено тільки на завантажувальний диск"
            } else {
                "Disk is read-only: writes are allowed only on the boot drive"
            }
        }
        Msg::ErrNoSpace => {
            if uk {
                "Немає вільного місця (диск або каталог заповнені)"
            } else {
                "No free space (disk or directory is full)"
            }
        }
        Msg::ErrExists => {
            if uk {
                "Файл з таким іменем вже існує"
            } else {
                "A file with this name already exists"
            }
        }
        Msg::ErrReadOnlyFs => {
            if uk {
                "Файлова система доступна лише для читання"
            } else {
                "Filesystem is read-only"
            }
        }
        Msg::ErrUnsupportedFs => {
            if uk {
                "Файлова система не підтримується"
            } else {
                "Filesystem is not supported"
            }
        }
        Msg::ErrEncrypted => {
            if uk {
                "Розділ зашифровано BitLocker — читання не підтримується"
            } else {
                "Partition is BitLocker-encrypted — reading is not supported"
            }
        }
        Msg::ErrPartitionNotFound => {
            if uk {
                "Розділ не знайдено"
            } else {
                "Partition not found"
            }
        }
        Msg::ErrUnsupportedFeature => {
            if uk {
                "Операція не підтримується цією файловою системою"
            } else {
                "Operation is not supported by this filesystem"
            }
        }
        Msg::ErrCorrupt => {
            if uk {
                "Пошкоджена структура файлової системи"
            } else {
                "Filesystem structure is corrupt"
            }
        }
        Msg::ErrInvalidName => {
            if uk {
                "Некоректна назва файлу"
            } else {
                "Invalid file name"
            }
        }
        Msg::UsageWrite => {
            if uk {
                "Використання: write <файл> [текст]"
            } else {
                "Usage: write <file> [text]"
            }
        }
        Msg::WriteOkPrefix => {
            if uk {
                "Записано у файл: "
            } else {
                "Written to file: "
            }
        }
        Msg::UsageMkdir => {
            if uk {
                "Використання: mkdir <шлях>"
            } else {
                "Usage: mkdir <path>"
            }
        }
        Msg::MkdirOkPrefix => {
            if uk {
                "Створено каталог: "
            } else {
                "Directory created: "
            }
        }
        Msg::HelpWrite => {
            if uk {
                "записати текст або відкрити редактор для файлу"
            } else {
                "Write text or open the file editor"
            }
        }
        Msg::KeysNowPrefix => {
            if uk {
                "Розкладка клавіатури: "
            } else {
                "Keyboard layout: "
            }
        }
        Msg::BadKeys => {
            if uk {
                "Невідома розкладка. Доступні: eng, uk"
            } else {
                "Unknown layout. Available: eng, uk"
            }
        }
        Msg::HelpKeys => {
            if uk {
                "змінити розкладку клавіатури (Alt+Shift — циклічно)"
            } else {
                "Change the keyboard layout (Alt+Shift cycles)"
            }
        }
        Msg::UsageEdit => {
            if uk {
                "Використання: edit <файл>"
            } else {
                "Usage: edit <file>"
            }
        }
        Msg::HelpEdit => {
            if uk {
                "редактор файлу: стрілки/миша, Ctrl+S — зберегти, Esc — вийти"
            } else {
                "File editor: arrows/mouse, Ctrl+S saves, Esc exits"
            }
        }
        Msg::UsageRm => {
            if uk {
                "Використання: rm <файл>"
            } else {
                "Usage: rm <file>"
            }
        }
        Msg::RmOkPrefix => {
            if uk {
                "Файл видалено: "
            } else {
                "Deleted file: "
            }
        }
        Msg::HelpRm => {
            if uk {
                "видалити файл на диску"
            } else {
                "Delete a file on the disk"
            }
        }
        Msg::ErrIsDir => {
            if uk {
                "Це каталог, а не файл"
            } else {
                "That is a directory, not a file"
            }
        }
        Msg::EditorHint => {
            if uk {
                "Ctrl+S — зберегти   Esc — вийти   стрілки/миша — курсор"
            } else {
                "Ctrl+S save   Esc exit   arrows/mouse move cursor"
            }
        }
        Msg::EditorUnsaved => {
            if uk {
                "Є незбережені зміни: Esc ще раз — вийти без збереження"
            } else {
                "Unsaved changes: press Esc again to exit without saving"
            }
        }
        Msg::EditorSavedPrefix => {
            if uk {
                "Збережено: "
            } else {
                "Saved: "
            }
        }
        Msg::EditorBinary => {
            if uk {
                "Двійковий файл не відкривається в редакторі"
            } else {
                "Binary files cannot be opened in the editor"
            }
        }
        Msg::EditorTooLarge => {
            if uk {
                "Файл завеликий для редактора (максимум 256 KiB)"
            } else {
                "File is too large for the editor (256 KiB maximum)"
            }
        }
        Msg::EditorCopied => {
            if uk {
                "Рядок скопійовано"
            } else {
                "Line copied"
            }
        }
        Msg::PasteUseEditor => {
            if uk {
                "Багаторядковий текст вставляй у редакторі: write <файл> або edit <файл>"
            } else {
                "Paste multi-line text in the editor: write <file> or edit <file>"
            }
        }
        Msg::AboutTagline => {
            if uk {
                "Mind OS 0.1.0 - експериментальна ОС для x86_64"
            } else {
                "Mind OS 0.1.0 - experimental x86_64 operating system"
            }
        }
        Msg::AboutLicense => {
            if uk {
                "Ліцензія: GNU General Public License, версія 3 тільки (GPL-3.0-only)"
            } else {
                "License: GNU General Public License version 3 only (GPL-3.0-only)"
            }
        }
        Msg::AboutWarranty => {
            if uk {
                "Ця програма поширюється БЕЗ ЖОДНИХ ГАРАНТІЙ."
            } else {
                "This program comes with ABSOLUTELY NO WARRANTY."
            }
        }
        Msg::AboutLicenseFile => {
            if uk {
                "Повний текст ліцензії: файл LICENSE у дереві коду."
            } else {
                "Full licence text: the LICENSE file in the source tree."
            }
        }
        Msg::AboutSourcePrefix => {
            if uk {
                "Джерело: "
            } else {
                "Source : "
            }
        }
        Msg::AboutBuildPrefix => {
            if uk {
                "Збірка : "
            } else {
                "Build  : "
            }
        }
        Msg::AboutCopyright => {
            if uk {
                "Автор: Андрій Дякун, 2026"
            } else {
                "Copyright (C) 2026 Andrii Diakun"
            }
        }
        Msg::InfoTitlePrefix => {
            if uk {
                "Ядро Mind OS v"
            } else {
                "Mind OS kernel v"
            }
        }
        Msg::InfoBuildPrefix => {
            if uk {
                "Збірка       : "
            } else {
                "Build        : "
            }
        }
        Msg::InfoArch => {
            if uk {
                "Архітектура  : x86_64 Long Mode (Ring 0, без ОС)"
            } else {
                "Architecture : x86_64 Long Mode (Ring 0 Bare-Metal)"
            }
        }
        Msg::InfoStorage => {
            if uk {
                "Накопичувачі : ATA / AHCI / NVMe / USB + FAT/exFAT/NTFS VFS"
            } else {
                "Storage      : ATA / AHCI / NVMe / USB + FAT/exFAT/NTFS VFS"
            }
        }
        Msg::InfoHeapPrefix => {
            if uk {
                "Купа пам'яті  : "
            } else {
                "Memory Heap  : "
            }
        }
        Msg::InfoHeapSuffix => {
            if uk {
                " MiB, розподілювач вільного списку"
            } else {
                " MiB Linked-List Free-List Allocator"
            }
        }
        Msg::InfoInput => {
            if uk {
                "Ввід         : PS/2 + USB HID + I2C HID"
            } else {
                "Input Driver : PS/2 + USB HID + I2C HID"
            }
        }
        Msg::InfoLicense => {
            if uk {
                "Ліцензія     : GPL-3.0-only (введи 'about')"
            } else {
                "License      : GPL-3.0-only (type 'about')"
            }
        }
        Msg::StorageOffline => {
            if uk {
                "НЕМАЄ ДИСКІВ"
            } else {
                "NO STORAGE"
            }
        }
        Msg::WeekdaySun => {
            if uk {
                "Неділя"
            } else {
                "Sunday"
            }
        }
        Msg::WeekdayMon => {
            if uk {
                "Понеділок"
            } else {
                "Monday"
            }
        }
        Msg::WeekdayTue => {
            if uk {
                "Вівторок"
            } else {
                "Tuesday"
            }
        }
        Msg::WeekdayWed => {
            if uk {
                "Середа"
            } else {
                "Wednesday"
            }
        }
        Msg::WeekdayThu => {
            if uk {
                "Четвер"
            } else {
                "Thursday"
            }
        }
        Msg::WeekdayFri => {
            if uk {
                "П'ятниця"
            } else {
                "Friday"
            }
        }
        Msg::WeekdaySat => {
            if uk {
                "Субота"
            } else {
                "Saturday"
            }
        }
        Msg::SectionSystem => {
            if uk {
                "СИСТЕМА"
            } else {
                "SYSTEM"
            }
        }
        Msg::SectionStorage => {
            if uk {
                "ДИСКИ"
            } else {
                "STORAGE"
            }
        }
        Msg::SectionUsb => {
            "USB"
        }
        Msg::SectionEvents => {
            if uk {
                "ОСТАННІ ПОДІЇ"
            } else {
                "RECENT EVENTS"
            }
        }
        Msg::LabelCpu => {
            "CPU"
        }
        Msg::LabelRam => {
            "RAM"
        }
        Msg::LabelBoot => {
            if uk {
                "ЗАВАНТАЖЕННЯ"
            } else {
                "BOOT"
            }
        }
        Msg::LabelBuild => {
            if uk {
                "ЗБІРКА"
            } else {
                "BUILD"
            }
        }
        Msg::ChipFiles => {
            if uk {
                "Файли"
            } else {
                "Files"
            }
        }
        Msg::ChipDrives => {
            if uk {
                "Диски"
            } else {
                "Drives"
            }
        }
        Msg::ChipLang => {
            if uk {
                "Мова"
            } else {
                "Lang"
            }
        }
        Msg::ChipLog => {
            if uk {
                "Журнал"
            } else {
                "Log"
            }
        }
        Msg::ChipHelp => {
            if uk {
                "Довідка"
            } else {
                "Help"
            }
        }
        Msg::ChipAbout => {
            if uk {
                "Про проєкт"
            } else {
                "About"
            }
        }
        Msg::DashboardChip => {
            if uk {
                "Дашборд"
            } else {
                "Dashboard"
            }
        }
        Msg::ThreadsOne => {
            if uk {
                " потік"
            } else {
                " Thread"
            }
        }
        Msg::ThreadsFew => {
            if uk {
                " потоки"
            } else {
                " Threads"
            }
        }
        Msg::ThreadsMany => {
            if uk {
                " потоків"
            } else {
                " Threads"
            }
        }
        Msg::StorageMoreSuffix => {
            if uk {
                " ще"
            } else {
                " more"
            }
        }
        Msg::UsbDevicesOne => {
            if uk {
                " пристрій"
            } else {
                " Device"
            }
        }
        Msg::UsbDevicesFew => {
            if uk {
                " пристрої"
            } else {
                " Devices"
            }
        }
        Msg::UsbDevicesMany => {
            if uk {
                " пристроїв"
            } else {
                " Devices"
            }
        }
        Msg::UsbNoControllers => {
            if uk {
                "USB-контролерів не знайдено"
            } else {
                "No USB controllers"
            }
        }
        Msg::UsbKeyboard => {
            if uk {
                "Клавіатура"
            } else {
                "Keyboard"
            }
        }
        Msg::UsbMouse => {
            if uk {
                "Миша"
            } else {
                "Mouse"
            }
        }
        Msg::UsbStorage => {
            if uk {
                "Флешка"
            } else {
                "Flash drive"
            }
        }
        Msg::UsbHub => {
            if uk {
                "Хаб"
            } else {
                "Hub"
            }
        }
        Msg::UsbNone => {
            if uk {
                "USB-пристроїв немає"
            } else {
                "No USB devices"
            }
        }
        Msg::EventsEmpty => {
            if uk {
                "Останніх подій немає"
            } else {
                "No recent events"
            }
        }
        Msg::EventTerminalReady => {
            if uk {
                "Термінал готовий"
            } else {
                "Terminal ready"
            }
        }
        Msg::EventLogSaved => {
            if uk {
                "BOOT.LOG записано"
            } else {
                "BOOT.LOG written"
            }
        }
        Msg::EventLogFailed => {
            if uk {
                "BOOT.LOG не збережено"
            } else {
                "BOOT.LOG not saved"
            }
        }
        Msg::EventDrivePrefix => {
            if uk {
                "Диск "
            } else {
                "Drive "
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{plural_form, text, Lang, Msg};

    #[test]
    fn english_plural_has_two_forms() {
        assert_eq!(plural_form(1, Lang::En), 0);
        assert_eq!(plural_form(0, Lang::En), 2);
        assert_eq!(plural_form(2, Lang::En), 2);
        assert_eq!(plural_form(64, Lang::En), 2);
    }

    #[test]
    fn ukrainian_plural_follows_slavic_rules() {
        for count in [1, 21, 31, 101] {
            assert_eq!(plural_form(count, Lang::Uk), 0, "count {count}");
        }
        for count in [2, 3, 4, 22, 34, 103] {
            assert_eq!(plural_form(count, Lang::Uk), 1, "count {count}");
        }
        for count in [0, 5, 11, 12, 13, 14, 25, 111, 112] {
            assert_eq!(plural_form(count, Lang::Uk), 2, "count {count}");
        }
    }

    #[test]
    fn ukrainian_ui_labels_are_translated() {
        assert_eq!(text(Msg::CpuPrefix, true), "Процесор: ");
        assert_eq!(text(Msg::LabelBoot, true), "ЗАВАНТАЖЕННЯ");
        assert_eq!(text(Msg::LabelBuild, true), "ЗБІРКА");
        assert_eq!(text(Msg::AboutCopyright, true), "Автор: Андрій Дякун, 2026");
        assert!(text(Msg::MemFreeOf, true).contains("вільно"));
        assert!(text(Msg::InfoHeapSuffix, true).contains("розподілювач"));
        assert!(text(Msg::PasteUseEditor, true).contains("редактор"));
    }

    #[test]
    fn english_ui_labels_stay_english() {
        assert_eq!(text(Msg::CpuPrefix, false), "CPU: ");
        assert_eq!(text(Msg::LabelBoot, false), "BOOT");
        assert_eq!(text(Msg::LabelBuild, false), "BUILD");
        assert_eq!(text(Msg::AboutCopyright, false), "Copyright (C) 2026 Andrii Diakun");
        assert!(text(Msg::MemFreeOf, false).contains("free"));
    }

    #[test]
    fn ukrainian_text_has_no_english_sentences() {
        let messages = [
            Msg::InfoArch,
            Msg::InfoStorage,
            Msg::InfoInput,
            Msg::InfoLicense,
            Msg::MemKernelPrefix,
            Msg::MemHeapWalkPrefix,
            Msg::DashboardHint,
            Msg::UnknownCommand,
            Msg::ErrNotFound,
            Msg::ErrDirNotFound,
            Msg::ErrNoSpace,
            Msg::RmOkPrefix,
            Msg::DirTitlePrefix,
            Msg::EmptyDir,
            Msg::PagerHint,
            Msg::PagerEnd,
            Msg::CatHeaderPrefix,
        ];
        for msg in messages {
            let uk = text(msg, true);
            let en = text(msg, false);
            assert_ne!(uk, en, "missing translation: {uk}");
        }
    }
}
