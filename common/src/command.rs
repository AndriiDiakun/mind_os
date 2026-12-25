use crate::i18n::Msg;

pub const HELP_GAP: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Kernel,
    Shell,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    Help,
    Exit,
    Start,
    Ls,
    Cd,
    Pwd,
    Cat,
    Write,
    Copy,
    Move,
    Rm,
    Mkdir,
    Rmdir,
    Echo,
    Run,
    Uptime,
    Lang,
    Drives,
    Drive,
    Install,
    Uninstall,
    Keys,
    Mem,
    Paging,
    Cpu,
    Info,
    About,
    Clear,
    Reboot,
    Shutdown,
    Theme,
    Int3,
    Edit,
    Log,
    Bench,
    Gguf,
    Model,
    Chat,
    Ram,
    Usb,
    Savelog,
}

impl Command {
    pub fn parse(name: &str) -> Option<Self> {
        for (alias, command) in ALIASES {
            if name.eq_ignore_ascii_case(alias) {
                return Some(*command);
            }
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HelpGroup {
    Files,
    System,
    Models,
    Shell,
}

pub const HELP_GROUPS: [HelpGroup; 4] = [
    HelpGroup::Files,
    HelpGroup::System,
    HelpGroup::Models,
    HelpGroup::Shell,
];

impl HelpGroup {
    pub fn title(self) -> Msg {
        match self {
            Self::Files => Msg::HelpGroupFiles,
            Self::System => Msg::HelpGroupSystem,
            Self::Models => Msg::HelpGroupModels,
            Self::Shell => Msg::HelpGroupShell,
        }
    }
}

pub fn group_of(command: Command) -> HelpGroup {
    match command {
        Command::Ls
        | Command::Cd
        | Command::Pwd
        | Command::Cat
        | Command::Write
        | Command::Copy
        | Command::Move
        | Command::Rm
        | Command::Mkdir
        | Command::Rmdir
        | Command::Edit => HelpGroup::Files,
        Command::Gguf | Command::Model | Command::Chat => HelpGroup::Models,
        Command::Help
        | Command::Exit
        | Command::Start
        | Command::Echo
        | Command::Run
        | Command::Lang
        | Command::Keys
        | Command::Theme
        | Command::Clear => HelpGroup::Shell,
        Command::Uptime
        | Command::Drives
        | Command::Drive
        | Command::Install
        | Command::Uninstall
        | Command::Mem
        | Command::Paging
        | Command::Cpu
        | Command::Info
        | Command::About
        | Command::Reboot
        | Command::Shutdown
        | Command::Int3
        | Command::Log
        | Command::Bench
        | Command::Ram
        | Command::Usb
        | Command::Savelog => HelpGroup::System,
    }
}

const ALIASES: &[(&str, Command)] = &[
    ("help", Command::Help),
    ("exit", Command::Exit),
    ("quit", Command::Exit),
    ("start", Command::Start),
    ("ls", Command::Ls),
    ("dir", Command::Ls),
    ("cd", Command::Cd),
    ("pwd", Command::Pwd),
    ("cat", Command::Cat),
    ("read", Command::Cat),
    ("type", Command::Cat),
    ("write", Command::Write),
    ("cp", Command::Copy),
    ("copy", Command::Copy),
    ("mv", Command::Move),
    ("move", Command::Move),
    ("rm", Command::Rm),
    ("del", Command::Rm),
    ("delete", Command::Rm),
    ("mkdir", Command::Mkdir),
    ("md", Command::Mkdir),
    ("rmdir", Command::Rmdir),
    ("rd", Command::Rmdir),
    ("echo", Command::Echo),
    ("run", Command::Run),
    ("uptime", Command::Uptime),
    ("lang", Command::Lang),
    ("theme", Command::Theme),
    ("drives", Command::Drives),
    ("disks", Command::Drives),
    ("drive", Command::Drive),
    ("disk", Command::Drive),
    ("install", Command::Install),
    ("uninstall", Command::Uninstall),
    ("keys", Command::Keys),
    ("mem", Command::Mem),
    ("paging", Command::Paging),
    ("cpu", Command::Cpu),
    ("info", Command::Info),
    ("about", Command::About),
    ("clear", Command::Clear),
    ("reboot", Command::Reboot),
    ("shutdown", Command::Shutdown),
    ("poweroff", Command::Shutdown),
    ("int3", Command::Int3),
    ("edit", Command::Edit),
    ("log", Command::Log),
    ("bench", Command::Bench),
    ("gguf", Command::Gguf),
    ("model", Command::Model),
    ("chat", Command::Chat),
    ("ram", Command::Ram),
    ("usb", Command::Usb),
    ("savelog", Command::Savelog),
];

pub struct HelpEntry {
    pub usage: &'static str,
    pub description: Msg,
    pub command: Command,
    pub kernel: bool,
    pub shell: bool,
}

const fn entry(
    usage: &'static str,
    description: Msg,
    command: Command,
    kernel: bool,
    shell: bool,
) -> HelpEntry {
    HelpEntry {
        usage,
        description,
        command,
        kernel,
        shell,
    }
}

pub const HELP: &[HelpEntry] = &[
    entry("help", Msg::HelpHelp, Command::Help, true, true),
    entry("exit", Msg::HelpExit, Command::Exit, false, true),
    entry("start", Msg::HelpStart, Command::Start, true, false),
    entry("ls [path]", Msg::HelpLs, Command::Ls, true, true),
    entry("cd [path]", Msg::HelpCd, Command::Cd, true, true),
    entry("pwd", Msg::HelpPwd, Command::Pwd, true, true),
    entry("cat <file>", Msg::HelpCat, Command::Cat, true, true),
    entry("write <file> [text]", Msg::HelpWrite, Command::Write, true, true),
    entry("cp <source> <dest>", Msg::HelpCopy, Command::Copy, false, true),
    entry("mv <source> <dest>", Msg::HelpMove, Command::Move, false, true),
    entry("rm <file>", Msg::HelpRm, Command::Rm, true, true),
    entry("mkdir <path>", Msg::HelpMkdir, Command::Mkdir, true, true),
    entry("rmdir <path>", Msg::HelpRmdir, Command::Rmdir, true, true),
    entry("echo <text>", Msg::HelpEcho, Command::Echo, true, true),
    entry("run <file>", Msg::HelpRun, Command::Run, false, true),
    entry("uptime", Msg::HelpUptime, Command::Uptime, true, true),
    entry("lang [en|uk]", Msg::HelpLang, Command::Lang, true, true),
    entry("theme [hud|classic]", Msg::HelpTheme, Command::Theme, true, true),
    entry("info", Msg::HelpInfo, Command::Info, true, true),
    entry("about", Msg::HelpAbout, Command::About, true, true),
    entry("keys [eng|uk]", Msg::HelpKeys, Command::Keys, true, true),
    entry("reboot [recovery]", Msg::HelpReboot, Command::Reboot, true, true),
    entry("shutdown", Msg::HelpShutdown, Command::Shutdown, true, true),
    entry("drives", Msg::HelpDrives, Command::Drives, true, true),
    entry("drive <C|0>", Msg::HelpDrive, Command::Drive, true, true),
    entry("install <drive>", Msg::HelpInstall, Command::Install, true, false),
    entry("uninstall <drive>", Msg::HelpUninstall, Command::Uninstall, true, false),
    entry("mem", Msg::HelpMem, Command::Mem, true, true),
    entry("paging", Msg::HelpPaging, Command::Paging, true, false),
    entry("cpu", Msg::HelpCpu, Command::Cpu, true, true),
    entry("clear", Msg::HelpClear, Command::Clear, true, true),
    entry("int3", Msg::HelpInt3, Command::Int3, true, false),
    entry("edit <file>", Msg::HelpEdit, Command::Edit, true, true),
    entry("log", Msg::HelpLog, Command::Log, true, false),
    entry("bench [MiB]", Msg::HelpBench, Command::Bench, true, false),
    entry("gguf <file> [scan]", Msg::HelpGguf, Command::Gguf, true, true),
    entry("model <file>", Msg::HelpModel, Command::Model, false, true),
    entry("chat <model> [--log <file>]", Msg::HelpChat, Command::Chat, false, true),
    entry("ram [on|off]", Msg::HelpRam, Command::Ram, true, true),
    entry("usb", Msg::HelpUsb, Command::Usb, true, false),
    entry("savelog", Msg::HelpSavelog, Command::Savelog, true, true),
];

pub fn help_entries(target: Target) -> impl Iterator<Item = &'static HelpEntry> {
    HELP.iter().filter(move |entry| match target {
        Target::Kernel => entry.kernel,
        Target::Shell => entry.shell,
    })
}

pub fn allowed(command: Command, target: Target) -> bool {
    HELP.iter().any(|entry| {
        entry.command == command
            && match target {
                Target::Kernel => entry.kernel,
                Target::Shell => entry.shell,
            }
    })
}

pub fn usage_width(target: Target) -> usize {
    help_entries(target)
        .map(|entry| entry.usage.chars().count())
        .max()
        .unwrap_or(0)
}

pub fn parse_drive_id(arg: &str) -> Option<u8> {
    let text = arg.trim();
    let bytes = text.as_bytes();
    if bytes.len() == 1 && bytes[0].is_ascii_alphabetic() {
        return Some(bytes[0].to_ascii_uppercase() - b'A');
    }
    text.parse::<u8>().ok()
}

pub fn split_command(line: &str) -> (&str, &str) {
    match line.find(char::is_whitespace) {
        Some(index) => (&line[..index], line[index..].trim()),
        None => (line, ""),
    }
}

pub fn split_quoted(rest: &str) -> (&str, &str) {
    let rest = rest.trim_start();
    if let Some(after) = rest.strip_prefix('"') {
        if let Some(end) = after.find('"') {
            return (&after[..end], after[end + 1..].trim());
        }
    }
    match rest.find(char::is_whitespace) {
        Some(index) => (&rest[..index], rest[index..].trim()),
        None => (rest, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::{allowed, help_entries, Command, Target, HELP};

    #[test]
    fn every_command_has_a_help_entry() {
        for entry in HELP {
            assert!(
                allowed(entry.command, Target::Kernel) || allowed(entry.command, Target::Shell),
                "command {:?} is not reachable from any target",
                entry.command
            );
        }
    }

    #[test]
    fn filesystem_commands_exist_in_both_targets() {
        for command in [
            Command::Ls,
            Command::Cd,
            Command::Pwd,
            Command::Cat,
            Command::Write,
            Command::Rm,
            Command::Mkdir,
            Command::Rmdir,
            Command::Echo,
        ] {
            assert!(allowed(command, Target::Kernel), "{command:?} missing from Ring 0");
            assert!(allowed(command, Target::Shell), "{command:?} missing from Ring 3");
        }
        assert!(!allowed(Command::Exit, Target::Kernel));
        assert!(allowed(Command::Exit, Target::Shell));
    }

    #[test]
    fn run_programs_only_from_ring3() {
        assert!(allowed(Command::Run, Target::Shell));
        assert!(!allowed(Command::Run, Target::Kernel));
        assert!(allowed(Command::Chat, Target::Shell));
        assert!(!allowed(Command::Chat, Target::Kernel));
    }

    #[test]
    fn recovery_owns_start_and_not_ring3() {
        assert!(allowed(Command::Start, Target::Kernel));
        assert!(!allowed(Command::Start, Target::Shell));
        assert!(!help_entries(Target::Kernel).any(|entry| entry.usage == "ring3"));
    }

    #[test]
    fn shared_system_commands_exist_in_both_targets() {
        for command in [
            Command::Help,
            Command::Uptime,
            Command::Lang,
            Command::Info,
            Command::About,
            Command::Keys,
            Command::Theme,
            Command::Reboot,
            Command::Shutdown,
            Command::Clear,
            Command::Drives,
            Command::Drive,
            Command::Mem,
            Command::Cpu,
        ] {
            assert!(allowed(command, Target::Kernel), "{command:?} missing from Ring 0");
            assert!(allowed(command, Target::Shell), "{command:?} missing from Ring 3");
        }
    }
}
