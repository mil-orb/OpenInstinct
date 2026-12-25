//! Face slot browsing, selection records and screen layout shared with the PC.

#[path = "screen.rs"]
mod screen;

pub const MAX_SLOT: u8 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot(u8);

impl Slot {
    pub fn new(number: u8) -> Option<Self> {
        (1..=MAX_SLOT).contains(&number).then_some(Self(number))
    }

    pub fn digits(self) -> [u8; 2] {
        [b'0' + self.0 / 10, b'0' + self.0 % 10]
    }

    pub fn face_path(self) -> [u8; 28] {
        let mut path = *b"0:/GARMIN/FACES/FACE00.FACE\0";
        path[20..22].copy_from_slice(&self.digits());
        path
    }

    pub fn guard_path(self) -> [u8; 27] {
        let mut path = *b"0:/GARMIN/FACES/FACE00.BIN\0";
        path[20..22].copy_from_slice(&self.digits());
        path
    }
}

pub const RECORD_LEN: usize = 16;

pub trait Records {
    /// Missing or short files are None. I/O errors are Err.
    fn read(&mut self, index: usize) -> Result<Option<[u8; RECORD_LEN]>, ()>;
    /// Success includes flushing and closing the file.
    fn write(&mut self, index: usize, bytes: &[u8; RECORD_LEN]) -> bool;
}

#[derive(Clone, Copy)]
struct Record {
    slot: Slot,
    sequence: u32,
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

impl Record {
    fn encode(self) -> [u8; RECORD_LEN] {
        let mut bytes = [0; RECORD_LEN];
        bytes[..4].copy_from_slice(b"FSEL");
        bytes[4..8].copy_from_slice(&self.sequence.to_le_bytes());
        bytes[8] = self.slot.0;
        let crc = crc32(&bytes[..12]);
        bytes[12..].copy_from_slice(&crc.to_le_bytes());
        bytes
    }

    fn decode(bytes: [u8; RECORD_LEN]) -> Option<Self> {
        let (magic, sequence, slot, crc) = (&bytes[..4], &bytes[4..8], &bytes[8..12], &bytes[12..]);
        if magic != b"FSEL" || slot[1..] != [0, 0, 0] || crc != crc32(&bytes[..12]).to_le_bytes() {
            return None;
        }
        Some(Self { slot: Slot::new(slot[0])?, sequence: u32::from_le_bytes(sequence.try_into().ok()?) })
    }
}

fn latest(a: Option<Record>, b: Option<Record>) -> Option<(usize, Record)> {
    match (a, b) {
        // The copies are adjacent in sequence, including through u32 wrap.
        (Some(a), Some(b)) if (b.sequence.wrapping_sub(a.sequence) as i32) > 0 => Some((1, b)),
        (Some(a), _) => Some((0, a)),
        (None, Some(b)) => Some((1, b)),
        _ => None,
    }
}

pub fn selected(records: &mut impl Records) -> Option<Slot> {
    let a = records.read(0).ok().flatten().and_then(Record::decode);
    let b = records.read(1).ok().flatten().and_then(Record::decode);
    latest(a, b).map(|(_, record)| record.slot)
}

fn save(records: &mut impl Records, slot: Slot) -> Result<(), ()> {
    let a = records.read(0)?.and_then(Record::decode);
    let b = records.read(1)?.and_then(Record::decode);
    let (index, sequence) = match latest(a, b) {
        Some((_, record)) if record.slot == slot => return Ok(()),
        Some((index, record)) => (1 - index, record.sequence.wrapping_add(1)),
        None => (0, 0),
    };
    let bytes = Record { slot, sequence }.encode();
    if records.write(index, &bytes) && records.read(index) == Ok(Some(bytes)) {
        return Ok(());
    }
    // A write or verification failure may have left valid bytes in the
    // standby file. Invalidate it if possible, leaving the current file alone.
    records.write(index, &[0; RECORD_LEN]);
    Err(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidFace,
    CrashedFace,
    SaveFailed,
    Disabled,
}

pub fn activate(records: &mut impl Records, slot: Slot, validate: impl FnOnce(Slot) -> Result<(), Error>) -> Result<(), Error> {
    validate(slot)?;
    save(records, slot).map_err(|_| Error::SaveFailed)
}

/// Try the selected slot, then the legacy face. None leaves the stock face visible.
pub fn draw_face<T>(off: bool, selected: impl FnOnce() -> Option<Slot>, mut draw: impl FnMut(Option<Slot>) -> Option<T>) -> Option<T> {
    if off {
        return None;
    }
    selected().and_then(|slot| draw(Some(slot))).or_else(|| draw(None))
}

pub const KEY_HOLD_BACK: u8 = 0x21;
pub const KEY_BACK: u8 = 0x05;
pub const KEY_RELEASE_BACK: u8 = 0x85;
pub const KEY_GPS: u8 = 0x04;
pub const KEY_UP: u8 = 0x0d;
pub const KEY_DOWN: u8 = 0x08;

#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Unhandled,
    Consumed,
    Repaint,
    Close,
}

pub struct Picker {
    slots: [Slot; MAX_SLOT as usize],
    count: usize,
    index: usize,
    active: Option<Slot>,
    disabled: bool,
    error: Option<Error>,
}

impl Picker {
    pub fn new(active: Option<Slot>, disabled: bool, mut exists: impl FnMut(Slot) -> bool) -> Self {
        let mut picker = Self {
            slots: [Slot(1); MAX_SLOT as usize], count: 0, index: 0,
            active: if disabled { None } else { active }, disabled, error: None,
        };
        for number in 1..=MAX_SLOT {
            let slot = Slot(number);
            if exists(slot) {
                if Some(slot) == picker.active {
                    picker.index = picker.count;
                }
                picker.slots[picker.count] = slot;
                picker.count += 1;
            }
        }
        picker
    }

    pub fn highlighted(&self) -> Option<Slot> {
        (self.index < self.count).then(|| self.slots[self.index])
    }

    pub fn key(&mut self, key: u8, activate: impl FnOnce(Slot) -> Result<(), Error>) -> Effect {
        match key {
            // A tap sends KEY_BACK; releasing the opening hold sends 0x85.
            KEY_HOLD_BACK | KEY_RELEASE_BACK => Effect::Consumed,
            KEY_BACK => Effect::Close,
            KEY_UP | KEY_DOWN if self.count > 1 => {
                self.index = if key == KEY_DOWN {
                    (self.index + 1) % self.count
                } else {
                    (self.index + self.count - 1) % self.count
                };
                self.error = None;
                Effect::Repaint
            }
            KEY_GPS if !self.disabled => {
                let Some(slot) = self.highlighted() else { return Effect::Consumed };
                match activate(slot) {
                    Ok(()) => Effect::Close,
                    Err(error) => {
                        self.error = Some(error);
                        Effect::Repaint
                    }
                }
            }
            KEY_GPS | KEY_UP | KEY_DOWN => Effect::Consumed,
            _ => Effect::Unhandled,
        }
    }
}

pub const SMALL: u8 = 0;
pub const MEDIUM: u8 = 1;

pub trait Draw {
    fn clear(&mut self);
    fn text(&mut self, font: u8, x: i32, top: i32, text: &[u8]);
    fn width(&mut self, font: u8, text: &[u8]) -> i32;
    fn height(&self, font: u8) -> i32;
}

fn line(d: &mut impl Draw, font: u8, x: i32, y: i32, text: &[u8]) -> bool {
    let h = d.height(font);
    let w = d.width(font, text);
    let top = y - h / 2;
    if w <= 0 || w > 128 || !screen::box_ok(x - w / 2 - 1, top, x + (w + 1) / 2 + 1, top + h) {
        return false;
    }
    d.text(font, x, top, text);
    true
}

pub fn paint(d: &mut impl Draw, picker: &Picker) {
    d.clear();
    line(d, SMALL, 52, 35, b"Faces");
    let mut name = *b"FACE00";
    let slot = picker.highlighted();
    let title: &[u8] = if let Some(slot) = slot {
        name[4..].copy_from_slice(&slot.digits());
        &name
    } else {
        b"No faces"
    };
    if !line(d, MEDIUM, 64, 64, title) {
        line(d, SMALL, 64, 64, title);
    }
    let status: &[u8] = match picker.error {
        Some(Error::InvalidFace) => b"Invalid face",
        Some(Error::CrashedFace) => b"Face crashed",
        Some(Error::SaveFailed) => b"Can't save",
        Some(Error::Disabled) => b"Faces are off",
        None if picker.disabled => b"Faces are off",
        None if slot.is_none() => b"Copy via USB",
        None if slot == picker.active => b"Active",
        None => b"",
    };
    if !status.is_empty() {
        line(d, SMALL, 64, 86, status);
    }
    let hint: &[u8] = if slot.is_some() && !picker.disabled && picker.error != Some(Error::Disabled) {
        b"GPS Select"
    } else {
        b"BACK Close"
    };
    line(d, SMALL, 64, 106, hint);
}
