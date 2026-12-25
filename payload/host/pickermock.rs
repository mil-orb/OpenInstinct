// Drawing calls for tools/mock/screens.py, using the same layout as the watch.
#[path = "../src/pickercore.rs"]
#[allow(dead_code)]
mod pickercore;
use pickercore::*;

struct Mock {
    height: [i32; 2],
    advance: [[i32; 256]; 2],
}

impl Draw for Mock {
    fn clear(&mut self) {
        println!("R 0 0 0 128 128");
    }

    fn text(&mut self, font: u8, x: i32, top: i32, text: &[u8]) {
        println!("T {font} {x} {top} 1 {}", String::from_utf8_lossy(text));
    }

    fn width(&mut self, font: u8, text: &[u8]) -> i32 {
        let widths = &self.advance[font as usize];
        (text.iter().map(|&c| widths[c as usize]).sum::<i32>() + 32) / 64
    }

    fn height(&self, font: u8) -> i32 {
        self.height[font as usize]
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("metrics file");
    let mut gfx = Mock { height: [16, 27], advance: [[6 * 64; 256]; 2] };
    for line in std::fs::read_to_string(path).expect("read metrics").lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        match fields.as_slice() {
            ["M", font, h, _] => gfx.height[font.parse::<usize>().unwrap()] = h.parse().unwrap(),
            ["W", font, c, w] => {
                gfx.advance[font.parse::<usize>().unwrap()][c.parse::<usize>().unwrap()] = w.parse().unwrap();
            }
            _ => {}
        }
    }

    let a = Slot::new(2).unwrap();
    let b = Slot::new(32).unwrap();
    let present = |slot| slot == a || slot == b;
    let mut picker = Picker::new(Some(a), false, present);
    println!("CASE active");
    paint(&mut gfx, &picker);
    picker.key(KEY_UP, |_| unreachable!());
    println!("CASE other_slot");
    paint(&mut gfx, &picker);
    for (case, error) in [
        ("invalid", Error::InvalidFace),
        ("crashed", Error::CrashedFace),
        ("save_failed", Error::SaveFailed),
    ] {
        picker.key(KEY_GPS, |_| Err(error));
        println!("CASE {case}");
        paint(&mut gfx, &picker);
    }
    println!("CASE empty");
    paint(&mut gfx, &Picker::new(None, false, |_| false));
    println!("CASE disabled");
    paint(&mut gfx, &Picker::new(Some(a), true, present));
}
