use crate::ini::Options;
use crate::measure::Readings;
use crate::measure::string;
use anyhow::Result;
use windows::{
    Win32::{
        Foundation::{CloseHandle, GENERIC_READ},
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE,
            GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
            OPEN_EXISTING,
        },
        System::IO::DeviceIoControl,
    },
    core::HSTRING,
};

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x2D1400;
const IOCTL_STORAGE_EJECT_MEDIA: u32 = 0x2D4808;
const FSCTL_LOCK_VOLUME: u32 = 0x90018;
const FSCTL_DISMOUNT_VOLUME: u32 = 0x90020;
const BUS_TYPE_USB: u32 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DriveKind {
    All,
    UDisk,
    Removable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Normal,
    NormalSilent,
    MultiThread,
    MultiThreadSilent,
    UDiskOnly,
}

impl Mode {
    fn background(self) -> bool {
        matches!(self, Self::MultiThread | Self::MultiThreadSilent)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Child {
    parent: String,
    parent_valid: bool,
    drive: u8,
    drive_space: u8,
    drive_label: u8,
}

#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Parent(DriveKind),
    Child(Child),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Command {
    pub background: bool,
    action: Action,
}

#[derive(Debug, PartialEq)]
enum Action {
    Open(char),
    Eject(char),
    EjectDrive(Vec<char>),
    RemoveAll,
    DisMount(char),
}

pub(crate) struct Measure {
    kind: Kind,
    exclude: u32,
    mode: Mode,
}

impl Measure {
    pub fn parse(opts: &Options) -> Self {
        let drive_measure = opts.get("drivemeasure").map(String::as_str).unwrap_or("");
        if !drive_measure.is_empty() {
            return Self {
                kind: Kind::Child(Child {
                    parent: drive_measure.to_owned(),
                    parent_valid: false,
                    drive: read_clamped(opts, "drive", 0, 1, 26),
                    drive_space: read_clamped(opts, "drivespace", 0, 0, 3),
                    drive_label: read_clamped(opts, "drivelabel", 0, 0, 2),
                }),
                exclude: 0,
                mode: Mode::MultiThreadSilent,
            };
        }

        let drive = match opts.get("drive") {
            None => DriveKind::Removable,
            Some(raw) => match raw.to_ascii_lowercase().as_str() {
                "all" => DriveKind::All,
                "udisk" => DriveKind::UDisk,
                "removable" => DriveKind::Removable,
                _ => {
                    log("Error", "QuickBang.dll: Unknown Option for Drive");
                    DriveKind::Removable
                }
            },
        };
        let mode = match opts.get("mode") {
            None => Mode::MultiThreadSilent,
            Some(raw) => match raw.to_ascii_lowercase().as_str() {
                "normal" => Mode::Normal,
                "normal_silent" => Mode::NormalSilent,
                "multithread" => Mode::MultiThread,
                "multithread_silent" => Mode::MultiThreadSilent,
                "udiskonly" => Mode::UDiskOnly,
                _ => {
                    log("Error", "QuickBang.dll: Unknown Option for Measure");
                    Mode::MultiThreadSilent
                }
            },
        };
        let exclude = opts.get("exclude").map_or(0, |raw| exclude_mask(raw));
        Self {
            kind: Kind::Parent(drive),
            exclude,
            mode,
        }
    }

    pub(crate) fn parent_name(&self) -> Option<&str> {
        match &self.kind {
            Kind::Child(child) => Some(&child.parent),
            Kind::Parent(_) => None,
        }
    }

    pub(crate) fn background(&self) -> bool {
        self.mode.background()
    }

    pub(crate) fn is_parent(&self) -> bool {
        matches!(self.kind, Kind::Parent(_))
    }

    pub(crate) fn set_parent_valid(&mut self, valid: bool) {
        if let Kind::Child(child) = &mut self.kind {
            child.parent_valid = valid;
        }
    }

    pub(crate) fn inherit(&mut self, previous: &Self) {
        if let (Kind::Child(next), Kind::Child(previous)) = (&mut self.kind, &previous.kind)
            && next.parent.eq_ignore_ascii_case(&previous.parent)
        {
            next.parent_valid = previous.parent_valid;
        }
    }

    pub fn read(&self, text: &mut Option<String>, values: &Readings) -> (f64, f64) {
        match &self.kind {
            Kind::Parent(drive) => {
                // SAFETY: GetLogicalDrives returns a bitmask without accessing caller memory.
                let mask = unsafe { GetLogicalDrives() };
                let drives = self.select(mask, removable, is_usb, *drive);
                let count = drives.len();
                *text = Some(drives.into_iter().collect());
                (count as f64, 1.)
            }
            Kind::Child(child) => self.read_child(child, text, values),
        }
    }

    fn read_child(
        &self,
        child: &Child,
        text: &mut Option<String>,
        values: &Readings,
    ) -> (f64, f64) {
        let Some(letter) = child_drive(child, values) else {
            *text = Some(String::new());
            return (0., 1.);
        };
        *text = Some(child_label(child, letter));
        if child.drive_space == 0 {
            return (1., 1.);
        }
        let Some((total, free)) = disk_space(letter) else {
            return (-1., 1.);
        };
        let value = match child.drive_space {
            1 => free,
            2 => total.saturating_sub(free),
            3 => total,
            _ => 1,
        };
        (value as f64, total as f64)
    }

    fn select(
        &self,
        mask: u32,
        removable: impl Fn(char) -> bool,
        usb: impl Fn(char) -> bool,
        drive: DriveKind,
    ) -> Vec<char> {
        ('A'..='Z')
            .enumerate()
            .filter(|(index, letter)| {
                mask & (1 << index) != 0
                    && self.exclude & (1 << index) == 0
                    && match drive {
                        DriveKind::All => true,
                        DriveKind::Removable => removable(*letter),
                        DriveKind::UDisk => removable(*letter) || usb(*letter),
                    }
            })
            .map(|(_, letter)| letter)
            .collect()
    }

    pub(crate) fn command(
        &self,
        action: &str,
        values: &Readings,
        parent_background: bool,
    ) -> Vec<Command> {
        match &self.kind {
            Kind::Parent(drive) => self.parent_command(action, *drive),
            Kind::Child(child) => self.child_command(child, action, values, parent_background),
        }
    }

    fn parent_command(&self, action: &str, drive: DriveKind) -> Vec<Command> {
        let action: String = action.chars().take(30).collect();
        let (verb, target) = match action.split_once('_') {
            Some((verb, rest)) => (verb, rest.chars().next()),
            None => (action.as_str(), None),
        };
        if verb.eq_ignore_ascii_case("RemoveAll") {
            return vec![Command {
                background: false,
                action: Action::RemoveAll,
            }];
        }
        if verb.eq_ignore_ascii_case("RemoveDrive") {
            return vec![Command {
                background: self.mode.background(),
                action: Action::EjectDrive(self.remove_drive_list(drive)),
            }];
        }
        if verb.eq_ignore_ascii_case("Remove") {
            let Some(letter) = target else {
                log("Warning", "UDisk.dll: Unknown Option for Bang");
                return Vec::new();
            };
            return self.drive_command(letter, self.mode.background(), true);
        }
        if verb.eq_ignore_ascii_case("DisMount") {
            let Some(letter) = target else {
                log("Warning", "UDisk.dll: Unknown Option for Bang");
                return Vec::new();
            };
            return self.drive_command(letter, false, false);
        }
        log("Warning", "UDisk.dll: Unknown Bang");
        Vec::new()
    }

    fn child_command(
        &self,
        child: &Child,
        action: &str,
        values: &Readings,
        parent_background: bool,
    ) -> Vec<Command> {
        let Some(letter) = child_drive(child, values) else {
            return Vec::new();
        };
        if action.eq_ignore_ascii_case("Open") {
            return vec![Command {
                background: false,
                action: Action::Open(letter),
            }];
        }
        if action.eq_ignore_ascii_case("Remove") {
            return vec![Command {
                background: parent_background,
                action: Action::Eject(letter),
            }];
        }
        log("Warning", "UDisk.dll: Not available for child measure");
        Vec::new()
    }

    fn drive_command(&self, letter: char, background: bool, eject: bool) -> Vec<Command> {
        if !letter.is_ascii_uppercase() {
            return Vec::new();
        }
        let action = if eject {
            Action::Eject(letter)
        } else {
            Action::DisMount(letter)
        };
        vec![Command { background, action }]
    }

    fn remove_drive_list(&self, drive: DriveKind) -> Vec<char> {
        // SAFETY: GetLogicalDrives returns a bitmask without accessing caller memory.
        let mask = unsafe { GetLogicalDrives() };
        let drives = self.select(mask, removable, is_usb, drive);
        if matches!(drive, DriveKind::All) {
            drives
                .into_iter()
                .filter(|letter| removable(*letter) || cdrom(*letter) || is_usb(*letter))
                .collect()
        } else {
            drives
        }
    }
}

impl Command {
    pub fn execute(&self) -> Result<()> {
        match &self.action {
            Action::Open(letter) => {
                let _ = crate::launch::drive_verb(*letter, false);
            }
            Action::Eject(letter) => {
                if ejectable(*letter) {
                    let _ = crate::launch::drive_verb(*letter, true);
                }
            }
            Action::EjectDrive(drives) => {
                for &letter in drives {
                    if ejectable(letter) {
                        let _ = crate::launch::drive_verb(letter, true);
                    }
                }
            }
            Action::RemoveAll => {
                for letter in all_ejectable() {
                    let _ = crate::launch::drive_verb(letter, true);
                }
            }
            Action::DisMount(letter) => {
                if ejectable(*letter) {
                    let _ = dismount(*letter, false);
                }
            }
        }
        Ok(())
    }
}

fn log(level: &'static str, message: &str) {
    crate::debug::push_log(level, "", message);
}

fn read_clamped(opts: &Options, key: &str, default: i32, min: i32, max: i32) -> u8 {
    let value = opts.get(key).map_or(f64::from(default), |raw| {
        string::read_float(raw, f64::from(default))
    });
    string::double_to_i32(value).clamp(min, max) as u8
}

fn exclude_mask(raw: &str) -> u32 {
    raw.chars()
        .filter(|letter| letter.is_ascii_alphabetic())
        .fold(0, |mask, letter| {
            mask | (1 << (letter.to_ascii_uppercase() as u8 - b'A'))
        })
}

fn child_drive(child: &Child, values: &Readings) -> Option<char> {
    if !child.parent_valid {
        return None;
    }
    let letters = values
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&child.parent))?
        .1
        .text
        .as_deref()?;
    let letter = letters
        .chars()
        .nth(usize::from(child.drive).checked_sub(1)?)?;
    letter.is_ascii_uppercase().then_some(letter)
}

fn child_label(child: &Child, letter: char) -> String {
    match child.drive_label {
        0 => letter.to_string(),
        1 => volume_label(letter).unwrap_or_default(),
        2 => volume_label(letter)
            .map(|label| format!("{letter}: {label}"))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn drive_type(letter: char) -> u32 {
    let root = HSTRING::from(format!("{letter}:\\"));
    // SAFETY: root is a live NUL-terminated drive root for the synchronous call.
    unsafe { GetDriveTypeW(&root) }
}

fn removable(letter: char) -> bool {
    drive_type(letter) == 2
}

fn cdrom(letter: char) -> bool {
    drive_type(letter) == 5
}

fn ejectable(letter: char) -> bool {
    removable(letter) || cdrom(letter) || is_usb(letter)
}

fn all_ejectable() -> Vec<char> {
    // SAFETY: GetLogicalDrives returns a bitmask without accessing caller memory.
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(index, letter)| mask & (1 << index) != 0 && ejectable(*letter))
        .map(|(_, letter)| letter)
        .collect()
}

fn is_usb(letter: char) -> bool {
    let path = HSTRING::from(format!("\\\\.\\{letter}:"));
    // SAFETY: path is a live NUL-terminated device path for the synchronous call.
    let Ok(handle) = (unsafe {
        CreateFileW(
            &path,
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }) else {
        return false;
    };
    let query = [0u32; 3];
    let mut output = [0u8; 40];
    let mut returned = 0u32;
    // SAFETY: query and output are live buffers for the synchronous IOCTL.
    let result = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(query.as_ptr().cast()),
            std::mem::size_of_val(&query) as u32,
            Some(output.as_mut_ptr().cast()),
            output.len() as u32,
            Some(&mut returned),
            None,
        )
    };
    // SAFETY: handle was created by CreateFileW and is closed exactly once.
    let _ = unsafe { CloseHandle(handle) };
    result.is_ok()
        && output.len() >= 0x20
        && u32::from_le_bytes(output[0x1c..0x20].try_into().unwrap()) == BUS_TYPE_USB
}

fn disk_space(letter: char) -> Option<(u64, u64)> {
    let root = HSTRING::from(format!("{letter}:"));
    let mut total = 0u64;
    let mut free = 0u64;
    // SAFETY: root is a live NUL-terminated drive path and outputs are valid locals.
    unsafe { GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)) }.ok()?;
    Some((total, free))
}

fn volume_label(letter: char) -> Option<String> {
    let root = HSTRING::from(format!("{letter}:"));
    let mut buffer = [0u16; 261];
    // SAFETY: root is live and buffer is valid for 261 UTF-16 code units.
    unsafe { GetVolumeInformationW(&root, Some(&mut buffer[..]), None, None, None, None) }.ok()?;
    let length = buffer
        .iter()
        .position(|&value| value == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..length]))
}

fn dismount(letter: char, eject_media: bool) -> Result<()> {
    let path = HSTRING::from(format!("\\\\.\\{letter}:"));
    // SAFETY: path is a live NUL-terminated device path for the synchronous call.
    let Ok(handle) = (unsafe {
        CreateFileW(
            &path,
            GENERIC_READ.0,
            FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }) else {
        return Ok(());
    };
    let mut returned = 0u32;
    for code in [FSCTL_LOCK_VOLUME, FSCTL_DISMOUNT_VOLUME] {
        // SAFETY: handle is live and this IOCTL takes no input or output buffers.
        let _ =
            unsafe { DeviceIoControl(handle, code, None, 0, None, 0, Some(&mut returned), None) };
    }
    if eject_media {
        // SAFETY: handle is live and this IOCTL takes no input or output buffers.
        let _ = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_EJECT_MEDIA,
                None,
                0,
                None,
                0,
                Some(&mut returned),
                None,
            )
        };
    }
    // SAFETY: handle was created by CreateFileW and is closed exactly once.
    let _ = unsafe { CloseHandle(handle) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::Reading;

    fn opts(entries: &[(&str, &str)]) -> Options {
        entries
            .iter()
            .map(|(key, value)| ((*key).into(), (*value).into()))
            .collect()
    }

    #[test]
    fn parent_options_select_drives_and_log_unknown_options() {
        let disks = Measure::parse(&opts(&[
            ("drive", "Removable"),
            ("exclude", "D:"),
            ("mode", "MultiThread"),
        ]));
        assert_eq!(
            disks.select(
                0b111100,
                |letter| letter != 'C',
                |_| false,
                DriveKind::Removable
            ),
            vec!['E', 'F']
        );
        assert_eq!(
            disks.select(0b111100, |_| false, |_| false, DriveKind::All),
            vec!['C', 'E', 'F']
        );
        assert_eq!(
            disks.select(
                0b111100,
                |letter| letter == 'C',
                |letter| letter == 'D',
                DriveKind::UDisk
            ),
            vec!['C']
        );
        assert_eq!(
            disks.select(
                0b111100,
                |letter| letter == 'C',
                |letter| letter == 'E',
                DriveKind::UDisk
            ),
            vec!['C', 'E']
        );
        let text: String = disks
            .select(
                0b111100,
                |letter| letter != 'C',
                |_| false,
                DriveKind::Removable,
            )
            .into_iter()
            .collect();
        assert_eq!(text, "EF");

        Measure::parse(&opts(&[("mode", "Bogus")]));
        Measure::parse(&opts(&[("drive", "Bogus")]));
        let messages = crate::debug::test_log_messages();
        assert!(
            messages
                .iter()
                .any(|message| message == "QuickBang.dll: Unknown Option for Measure")
        );
        assert!(
            messages
                .iter()
                .any(|message| message == "QuickBang.dll: Unknown Option for Drive")
        );
    }

    #[test]
    fn parent_and_child_commands_match_plugin_parsing() {
        let parent = Measure::parse(&opts(&[("mode", "MultiThread")]));
        let values = Readings::new();
        let command = parent.command("Remove_E:", &values, false);
        assert_eq!(command.len(), 1);
        assert!(command[0].background);
        assert_eq!(command[0].action, Action::Eject('E'));
        assert!(parent.command("Remove_e:", &values, false).is_empty());
        assert!(parent.command("Unknown_Z:", &values, false).is_empty());
        assert!(parent.command("Open_1:", &values, false).is_empty());
        assert!(parent.command("Remove", &values, false).is_empty());
        assert!(parent.command("Remove_", &values, false).is_empty());
        assert_eq!(
            parent.command("RemoveAll", &values, false)[0].action,
            Action::RemoveAll
        );

        let mut child = Measure::parse(&opts(&[("drivemeasure", "MeasureUDisk"), ("drive", "1")]));
        child.set_parent_valid(true);
        let values = Readings::from([(
            "MeasureUDisk".into(),
            Reading {
                text: Some("CD".into()),
                ..Reading::default()
            },
        )]);
        let command = child.command("Open", &values, true);
        assert_eq!(command.len(), 1);
        assert_eq!(command[0].action, Action::Open('C'));
        assert!(!command[0].background);
        let command = child.command("Remove", &values, true);
        assert_eq!(command.len(), 1);
        assert_eq!(command[0].action, Action::Eject('C'));
        assert!(command[0].background);
        assert!(child.command("Remove_Bad", &values, true).is_empty());
        let messages = crate::debug::test_log_messages();
        assert!(
            messages
                .iter()
                .any(|message| message == "UDisk.dll: Unknown Bang")
        );
        assert!(
            messages
                .iter()
                .any(|message| message == "UDisk.dll: Unknown Option for Bang")
        );
        assert!(
            messages
                .iter()
                .any(|message| message == "UDisk.dll: Not available for child measure")
        );
    }

    #[test]
    fn child_reads_drive_letter_and_space_without_querying_the_os() {
        let mut child = Measure::parse(&opts(&[
            ("drivemeasure", "Parent"),
            ("drive", "1"),
            ("drivespace", "0"),
            ("drivelabel", "0"),
        ]));
        child.set_parent_valid(true);
        let values = Readings::from([(
            "Parent".into(),
            Reading {
                text: Some("CD".into()),
                ..Reading::default()
            },
        )]);
        let mut text = None;
        assert_eq!(child.read(&mut text, &values), (1., 1.));
        assert_eq!(text.as_deref(), Some("C"));

        let mut invalid = Measure::parse(&opts(&[("drivemeasure", "Missing"), ("drive", "1")]));
        let mut text = None;
        assert_eq!(invalid.read(&mut text, &values), (0., 1.));
        assert_eq!(text.as_deref(), Some(""));
        invalid.set_parent_valid(true);
        let mut text = None;
        assert_eq!(invalid.read(&mut text, &values), (0., 1.));
    }
}
