//! Face picker page, using the same firmware page and canvas calls as the
//! plane finder. Scans slots on open and repaints only on UI events.

use super::pickercore::{self, Draw, Effect, Error, Picker, Records, Slot, MEDIUM, RECORD_LEN};
use super::{
    close, exists, f0, f1, f2, f3, guard_status, load_face, open as file_open, read_full, write,
    Gfx, CUR_NODE, EVT, EV_KEY, EV_PAINT, EV_SHOWN, FILL_RECT, GET_DC, INSET_STATE,
    O_READ, O_WRITE, PAGE_POST, P_OFF, THEME_PP,
};
use core::mem::{size_of, transmute};
use core::ptr::read_unaligned;

const PAGE_OPEN: usize = 0x0004_c480;
const PAGE_CTL: usize = 0x0004_bf4c;
const PAGE_STATE: usize = 0x0004_c4f0;
const PAGE_LAYOUT: usize = 0x0004_7a44;
const OFFSCREEN: usize = 0x2002_13cc;
const HANDOFF: usize = 0x2001_f4f4;
const EV_CREATE: u32 = 0x82;
const EV_DESTROY: u32 = 0x53;
const MAGIC: u32 = 0x4650_4943;

const FONT: usize = 0x0004_8310;
const TEXT_POS: usize = 0x0006_c264;
const DRAW_TEXT: usize = 0x0006_c1a0;
const TEXT_WIDTH: usize = 0x0006_c188;
const RECORD_PATHS: [&[u8]; 2] = [
    b"0:/GARMIN/FACES/SELECT0.BIN\0",
    b"0:/GARMIN/FACES/SELECT1.BIN\0",
];

struct Files;

impl Records for Files {
    fn read(&mut self, index: usize) -> Result<Option<[u8; RECORD_LEN]>, ()> {
        unsafe {
            let path = RECORD_PATHS[index];
            if !exists(path) {
                return Ok(None);
            }
            let fd = file_open(path, O_READ);
            if fd < 0 {
                return Err(());
            }
            let mut bytes = [0; RECORD_LEN];
            let read = read_full(fd, &mut bytes);
            if !close(fd) {
                return Err(());
            }
            read.map(|complete| complete.then_some(bytes))
        }
    }

    fn write(&mut self, index: usize, bytes: &[u8; RECORD_LEN]) -> bool {
        unsafe {
            let fd = file_open(RECORD_PATHS[index], O_WRITE);
            if fd < 0 {
                return false;
            }
            let written = write(fd, bytes);
            close(fd) && written
        }
    }
}

pub unsafe fn selected() -> Option<Slot> {
    pickercore::selected(&mut Files)
}

#[inline(never)]
unsafe fn validate(slot: Slot) -> Result<(), Error> {
    let face = load_face(&slot.face_path(), true).ok_or(Error::InvalidFace)?;
    match guard_status(&slot.guard_path(), &face.signature).map_err(|_| Error::InvalidFace)? {
        Some(status) if status != b'G' => Err(Error::CrashedFace),
        _ => Ok(()),
    }
}

struct State {
    magic: u32,
    picker: Picker,
}

unsafe fn node() -> usize {
    *(CUR_NODE as *const usize)
}

unsafe fn state() -> Option<&'static mut State> {
    let node = node();
    if node == 0 {
        return None;
    }
    let ptr = *((node + 0xc) as *const *mut State);
    if ptr.is_null() || (*ptr).magic != MAGIC {
        return None;
    }
    Some(&mut *ptr)
}

pub unsafe fn open() {
    let open: extern "C" fn(i32, usize, u32, u32) = transmute(PAGE_OPEN | 1);
    open(-4, picker_page as *const () as usize | 1, 0, 0x10);
    *(HANDOFF as *mut u8) = 2;
}

unsafe fn repaint() {
    let node = node();
    if node != 0 {
        f2::<usize, u32, ()>(PAGE_POST)(node, EV_PAINT);
    }
}

unsafe fn close_page() {
    let ctl: extern "C" fn(i32, u32, u32, u32, u32) = transmute(PAGE_CTL | 1);
    ctl(1, 0, 0, 0xb0, 0);
}

#[inline(never)]
unsafe fn create() {
    let node = node();
    if node == 0 {
        return;
    }
    let alloc: extern "C" fn(usize, u32, u32, u32) -> *mut State = transmute(PAGE_STATE | 1);
    let ptr = alloc(node, size_of::<State>() as u32, 0, 1);
    if ptr.is_null() {
        close_page();
        return;
    }
    core::ptr::addr_of_mut!((*ptr).magic).write(0);

    // The default layout has one type-7 canvas. Initialise its parameters
    // as the stock canvas create handler does, before the first paint pass.
    f2::<usize, u32, ()>(PAGE_LAYOUT)(node, 0);
    if *((node + 0x35) as *const u8) == 0 {
        close_page();
        return;
    }
    let canvas = *((node + 0x14) as *const *mut usize);
    let flag = *((node + 0x18) as *const *mut u8);
    let pixels = *(OFFSCREEN as *const usize);
    if canvas.is_null() || flag.is_null() || pixels == 0 {
        close_page();
        return;
    }
    *canvas = pixels;
    *flag = 3;

    let off = exists(P_OFF);
    let active = if off { None } else { selected().filter(|&slot| validate(slot).is_ok()) };
    let picker = Picker::new(active, off, |slot| exists(&slot.face_path()));
    ptr.write(State { magic: MAGIC, picker });
    repaint();
}

#[inline(never)]
unsafe fn key(code: u8) -> bool {
    let Some(st) = state() else {
        if code == pickercore::KEY_BACK {
            close_page();
            return true;
        }
        return code == pickercore::KEY_RELEASE_BACK;
    };
    match st.picker.key(code, |slot| {
        pickercore::activate(&mut Files, slot, |slot| {
            if exists(P_OFF) { Err(Error::Disabled) } else { validate(slot) }
        })
    }) {
        Effect::Close => close_page(),
        Effect::Repaint => repaint(),
        Effect::Consumed => {}
        Effect::Unhandled => return false,
    }
    true
}

struct Font {
    ptr: usize,
    height: i32,
    ascent: i32,
}

unsafe fn font(id: u32) -> Font {
    let ptr = f1::<u32, usize>(FONT)(id);
    if ptr != 0 {
        let height = read_unaligned((ptr + 0x16) as *const u16) as i32;
        let ascent = read_unaligned((ptr + 0x18) as *const u16) as i32;
        if (4..=48).contains(&height) && (1..=height).contains(&ascent) {
            return Font { ptr, height, ascent };
        }
    }
    Font { ptr: 0, height: 0, ascent: 0 }
}

struct Canvas {
    gfx: Gfx,
    fg: u8,
    bg: u8,
    small: Font,
    medium: Font,
}

impl Canvas {
    fn font(&self, font: u8) -> &Font {
        if font == MEDIUM { &self.medium } else { &self.small }
    }
}

impl Draw for Canvas {
    fn clear(&mut self) {
        unsafe { self.gfx.colour(self.bg) };
        self.gfx.fill(0, 0, 128, 128);
    }

    fn text(&mut self, font: u8, x: i32, top: i32, text: &[u8]) {
        let font = self.font(font);
        let mut string = [0; 24];
        if font.ptr == 0 || text.len() >= string.len() {
            return;
        }
        string[..text.len()].copy_from_slice(text);
        unsafe {
            let dc = self.gfx.dc;
            let p = dc as *mut u8;
            *p.add(0x26) = 0xff;
            *p.add(0x27) = self.fg;
            f3::<usize, i32, i32, ()>(TEXT_POS)(dc, x, top + font.ascent - 1);
            let draw: extern "C" fn(usize, usize, *const u8, i32, u32, u32) = transmute(DRAW_TEXT | 1);
            draw(dc, font.ptr, string.as_ptr(), 0, 1, 0);
        }
    }

    fn width(&mut self, font: u8, text: &[u8]) -> i32 {
        let font = self.font(font);
        let mut string = [0; 24];
        if font.ptr == 0 || text.len() >= string.len() {
            return 0;
        }
        string[..text.len()].copy_from_slice(text);
        unsafe {
            let width: extern "C" fn(usize, *const u8, u32, usize) -> i32 = transmute(TEXT_WIDTH | 1);
            width(font.ptr, string.as_ptr(), 1, self.gfx.dc)
        }
    }

    fn height(&self, font: u8) -> i32 {
        self.font(font).height
    }
}

#[inline(never)]
unsafe fn paint() {
    let Some(st) = state() else { return };
    let theme = *(THEME_PP as *const *const u8);
    let dc = f0::<usize>(GET_DC)();
    if dc == 0 || theme.is_null() {
        return;
    }
    let mut canvas = Canvas {
        gfx: Gfx { dc, rect: transmute(FILL_RECT | 1) },
        fg: *theme.add(3), bg: *theme.add(4),
        small: font(0x4000), medium: font(0x8000),
    };
    // Keep the stock inset painter from covering the picker.
    *(INSET_STATE as *mut u8) = 0x1f;
    *((INSET_STATE + 0xc) as *mut u32) = 0;
    pickercore::paint(&mut canvas, &st.picker);
}

#[no_mangle]
pub unsafe extern "C" fn picker_page() {
    let ev = read_unaligned((EVT + 4) as *const u16) as u32;
    match ev {
        EV_CREATE => create(),
        EV_PAINT => paint(),
        EV_DESTROY => {} // The UI frees the state block.
        EV_SHOWN => repaint(),
        EV_KEY if key(*((EVT + 6) as *const u8)) => {}
        _ => return,
    }
    // Use the same dispatcher hand-off as the stock popup.
    *(HANDOFF as *mut u8) = 2;
}
