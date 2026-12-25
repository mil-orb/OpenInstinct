#[path = "../src/face.rs"]
#[allow(dead_code)]
mod face;
#[path = "../src/pickercore.rs"]
#[allow(dead_code)]
mod pickercore;
use pickercore::*;

const FACE: &[u8] = b"IFC1\x01\x00\x10\x00\x01\x00\x00\x00\x11\x00\x00\x00\x00";

fn slot(n: u8) -> Slot {
    Slot::new(n).unwrap()
}

fn installed(active: Option<Slot>, numbers: &[u8]) -> Picker {
    Picker::new(active, false, |s| numbers.iter().any(|&n| s == slot(n)))
}

fn unexpected(_: Slot) -> Result<(), Error> {
    panic!("unexpected activation")
}

#[derive(Default, Clone)]
struct Disk {
    files: [Vec<u8>; 2],
    read_error: Option<usize>,
    fail_close: bool,
    fail_verify: bool,
    writes: Vec<usize>,
}

impl Records for Disk {
    fn read(&mut self, index: usize) -> Result<Option<[u8; RECORD_LEN]>, ()> {
        if self.read_error == Some(index) {
            self.read_error = None;
            return Err(());
        }
        Ok(self.files[index].as_slice().try_into().ok())
    }

    fn write(&mut self, index: usize, bytes: &[u8; RECORD_LEN]) -> bool {
        self.writes.push(index);
        self.files[index] = bytes.to_vec();
        if std::mem::take(&mut self.fail_verify) {
            self.read_error = Some(index);
        }
        !std::mem::take(&mut self.fail_close)
    }
}

#[test]
fn filenames_and_sparse_navigation() {
    assert_eq!(slot(1).face_path().as_slice(), b"0:/GARMIN/FACES/FACE01.FACE\0");
    assert_eq!(slot(32).face_path().as_slice(), b"0:/GARMIN/FACES/FACE32.FACE\0");
    assert_eq!(slot(3).guard_path().as_slice(), b"0:/GARMIN/FACES/FACE03.BIN\0");
    assert!(Slot::new(0).is_none());
    assert!(Slot::new(33).is_none());
    let mut visited = Vec::new();
    let mut picker = Picker::new(Some(slot(12)), false, |s| {
        visited.push(s);
        [slot(2), slot(12), slot(32)].contains(&s)
    });
    assert_eq!(visited, (1..=32).map(slot).collect::<Vec<_>>());
    assert_eq!(picker.highlighted(), Some(slot(12)));
    for (key, expected) in [(KEY_DOWN, 32), (KEY_DOWN, 2), (KEY_UP, 32), (KEY_UP, 12)] {
        assert_eq!(picker.key(key, unexpected), Effect::Repaint);
        assert_eq!(picker.highlighted(), Some(slot(expected)));
    }
    assert_eq!(installed(Some(slot(10)), &[12, 32]).highlighted(), Some(slot(12)));
    assert_eq!(installed(None, &(1..=32).collect::<Vec<_>>()).highlighted(), Some(slot(1)));
}

#[test]
fn empty_disabled_and_single_slot() {
    let mut empty = installed(None, &[]);
    for key in [KEY_GPS, KEY_DOWN, KEY_UP, KEY_RELEASE_BACK, KEY_HOLD_BACK] {
        assert_eq!(empty.key(key, unexpected), Effect::Consumed);
    }
    assert_eq!(empty.highlighted(), None);
    assert_eq!(empty.key(KEY_BACK, unexpected), Effect::Close);

    let mut single = installed(None, &[32]);
    assert_eq!(single.key(KEY_UP, unexpected), Effect::Consumed);
    assert_eq!(single.highlighted(), Some(slot(32)));

    let mut off = Picker::new(Some(slot(32)), true, |_| true);
    assert_eq!(off.highlighted(), Some(slot(1)));
    assert_eq!(off.key(KEY_GPS, unexpected), Effect::Consumed);
}

#[test]
fn release_cancel_and_activate_with_immediate_draw_and_restart() {
    let mut disk = Disk::default();
    activate(&mut disk, slot(12), |_| Ok(())).unwrap();
    let mut picker = installed(selected(&mut disk), &[2, 12, 32]);
    assert_eq!(picker.key(KEY_RELEASE_BACK, unexpected), Effect::Consumed);
    assert_eq!(picker.key(KEY_DOWN, unexpected), Effect::Repaint);
    assert_eq!(picker.key(KEY_BACK, unexpected), Effect::Close);
    assert_eq!(selected(&mut disk), Some(slot(12)));
    assert_eq!(disk.writes, [0]);

    let mut picker = installed(selected(&mut disk), &[2, 12, 32]);
    picker.key(KEY_DOWN, unexpected);
    assert_eq!(picker.key(KEY_GPS, |s| activate(&mut disk, s, |_| Ok(()))), Effect::Close);
    assert_eq!(disk.writes, [0, 1]);
    // The resume paint reads the already-verified record without a tick or a restart.
    assert_eq!(draw_face(false, || selected(&mut disk), |s| s), Some(slot(32)));
    let mut restarted = Disk { files: disk.files, ..Disk::default() };
    assert_eq!(selected(&mut restarted), Some(slot(32)));
    activate(&mut restarted, slot(32), |_| Ok(())).unwrap();
    assert!(restarted.writes.is_empty());
    activate(&mut restarted, slot(2), |_| Ok(())).unwrap();
    assert_eq!(restarted.writes, [0]);
    assert_eq!(selected(&mut restarted), Some(slot(2)));
}

#[test]
fn corrupt_and_interrupted_saves_preserve_the_previous_selection() {
    let mut disk = Disk::default();
    activate(&mut disk, slot(1), |_| Ok(())).unwrap();
    activate(&mut disk, slot(2), |_| Ok(())).unwrap();
    let mut next = disk.clone();
    activate(&mut next, slot(32), |_| Ok(())).unwrap();
    for n in 0..RECORD_LEN {
        let mut interrupted = disk.clone();
        interrupted.files[0][..n].copy_from_slice(&next.files[0][..n]);
        assert_eq!(selected(&mut interrupted), Some(slot(2)), "torn write after {n} bytes");
    }
    for bit in 0..RECORD_LEN * 8 {
        let mut corrupted = next.clone();
        corrupted.files[0][bit / 8] ^= 1 << (bit % 8);
        assert_eq!(selected(&mut corrupted), Some(slot(2)), "flipped bit {bit}");
    }
    for (fail_close, fail_verify) in [(true, false), (false, true)] {
        let mut failed = Disk { fail_close, fail_verify, ..disk.clone() };
        let mut picker = installed(Some(slot(2)), &[2, 32]);
        picker.key(KEY_DOWN, unexpected);
        assert_eq!(picker.key(KEY_GPS, |s| activate(&mut failed, s, |_| Ok(()))), Effect::Repaint);
        assert_eq!(failed.files[1], disk.files[1]);
        assert_eq!(selected(&mut failed), Some(slot(2)));
    }
    let mut unreadable = Disk { read_error: Some(1), ..disk.clone() };
    assert_eq!(activate(&mut unreadable, slot(32), |_| Ok(())), Err(Error::SaveFailed));
    assert_eq!(unreadable.files, disk.files);
}

#[test]
fn invalid_or_crashed_face_keeps_previous_selection() {
    assert!(face::check(FACE).is_some());
    let mut overflow = FACE.to_vec();
    overflow[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    for invalid in [b"bad".as_slice(), &FACE[..16], overflow.as_slice()] {
        let mut disk = Disk::default();
        activate(&mut disk, slot(1), |_| Ok(())).unwrap();
        let mut picker = installed(selected(&mut disk), &[1, 2]);
        picker.key(KEY_DOWN, unexpected);
        assert_eq!(picker.key(KEY_GPS, |s| activate(&mut disk, s, |_| {
            face::check(invalid).map(|_| ()).ok_or(Error::InvalidFace)
        })), Effect::Repaint);
        assert_eq!(picker.key(KEY_GPS, |s| activate(&mut disk, s, |_| Err(Error::CrashedFace))), Effect::Repaint);
        assert_eq!(disk.writes, [0]);
        assert_eq!(selected(&mut disk), Some(slot(1)));
    }
}

#[test]
fn fallback_order_and_off() {
    let mut tried = Vec::new();
    let rendered = draw_face(false, || Some(slot(2)), |s| {
        tried.push(s);
        if s.is_none() { Some("legacy") } else { None }
    });
    assert_eq!(rendered, Some("legacy"));
    assert_eq!(tried, [Some(slot(2)), None]);
    assert_eq!(draw_face(false, || Some(slot(2)), |_| None::<()>), None);
    assert_eq!(draw_face(false, || None, |s| { assert!(s.is_none()); Some("legacy") }), Some("legacy"));
    assert_eq!(draw_face::<()>(true, || panic!("read with OFF"), |_| panic!("draw with OFF")), None);
}
