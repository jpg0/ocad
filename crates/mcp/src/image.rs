fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    out.extend_from_slice(&[0x78, 0x01]);
    let mut chunks = data.chunks(65_535).peekable();
    if chunks.peek().is_none() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff]);
    }
    while let Some(chunk) = chunks.next() {
        let last = chunks.peek().is_none();
        out.push(if last { 1 } else { 0 });
        let length = chunk.len() as u16;
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&(!length).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for byte in data {
        a = (a + *byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in data {
        crc ^= *byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let checksum = crc32(&out[start..]);
    out.extend_from_slice(&checksum.to_be_bytes());
}

pub fn png(width: usize, height: usize, cells: &[bool]) -> Vec<u8> {
    let width = width.max(1);
    let height = height.max(1);
    let row_bytes = width.div_ceil(8);
    let mut raw = Vec::with_capacity((row_bytes + 1) * height);
    for row in 0..height {
        raw.push(0);
        let mut byte = 0u8;
        for column in 0..width {
            let index = row * width + column;
            let filled = cells.get(index).copied().unwrap_or(false);
            if !filled {
                byte |= 1 << (7 - column % 8);
            }
            if column % 8 == 7 {
                raw.push(byte);
                byte = 0;
            }
        }
        if !width.is_multiple_of(8) {
            raw.push(byte);
        }
    }

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&(width as u32).to_be_bytes());
    header.extend_from_slice(&(height as u32).to_be_bytes());
    header.extend_from_slice(&[1, 0, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &zlib_stored(&raw));
    chunk(&mut out, b"IEND", &[]);
    out
}

pub struct PixelCanvas {
    pub width: usize,
    pub height: usize,
    pub buffer: Vec<u8>,
}

impl PixelCanvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            buffer: vec![255; width * height * 3],
        }
    }

    #[cfg(test)]
    pub fn get_pixel(&self, x: usize, y: usize) -> [u8; 3] {
        if x < self.width && y < self.height {
            let offset = (y * self.width + x) * 3;
            [self.buffer[offset], self.buffer[offset + 1], self.buffer[offset + 2]]
        } else {
            [255, 255, 255]
        }
    }

    pub fn set_pixel(&mut self, x: usize, y: usize, rgb: [u8; 3]) {
        if x < self.width && y < self.height {
            let offset = (y * self.width + x) * 3;
            self.buffer[offset] = rgb[0];
            self.buffer[offset + 1] = rgb[1];
            self.buffer[offset + 2] = rgb[2];
        }
    }

    pub fn fill_rect(&mut self, x0: usize, y0: usize, x1: usize, y1: usize, rgb: [u8; 3]) {
        let start_x = x0.min(self.width);
        let end_x = x1.min(self.width);
        let start_y = y0.min(self.height);
        let end_y = y1.min(self.height);
        for y in start_y..end_y {
            for x in start_x..end_x {
                self.set_pixel(x, y, rgb);
            }
        }
    }

    pub fn draw_line(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, rgb: [u8; 3]) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let dist = (dx * dx + dy * dy).sqrt();
        let steps = (dist.ceil() as usize * 2).max(1);
        for s in 0..=steps {
            let t = s as f64 / steps as f64;
            let px = (x0 + t * dx).round() as isize;
            let py = (y0 + t * dy).round() as isize;
            if px >= 0 && py >= 0 && (px as usize) < self.width && (py as usize) < self.height {
                self.set_pixel(px as usize, py as usize, rgb);
            }
        }
    }

    pub fn draw_string(&mut self, text: &str, start_x: usize, start_y: usize, scale: usize, rgb: [u8; 3]) {
        let mut curr_x = start_x;
        for c in text.chars() {
            let pat = char_pattern(c);
            for (row_idx, row) in pat.iter().enumerate() {
                for col_idx in 0..5 {
                    if (row >> (4 - col_idx)) & 1 == 1 {
                        let rx = curr_x + col_idx * scale;
                        let ry = start_y + row_idx * scale;
                        self.fill_rect(rx, ry, rx + scale, ry + scale, rgb);
                    }
                }
            }
            curr_x += 6 * scale;
        }
    }

    pub fn to_png(&self) -> Vec<u8> {
        encode_png_rgb(self.width, self.height, &self.buffer)
    }
}

pub fn encode_png_rgb(width: usize, height: usize, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width * 3 + 1) * height);
    for y in 0..height {
        raw.push(0);
        let row_start = y * width * 3;
        raw.extend_from_slice(&rgb[row_start..row_start + width * 3]);
    }

    let mut out = Vec::with_capacity(raw.len() + 1024);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);

    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&(width as u32).to_be_bytes());
    header.extend_from_slice(&(height as u32).to_be_bytes());
    header.push(8);
    header.push(2);
    header.push(0);
    header.push(0);
    header.push(0);
    chunk(&mut out, b"IHDR", &header);

    let compressed = zlib_stored(&raw);
    chunk(&mut out, b"IDAT", &compressed);

    chunk(&mut out, b"IEND", &[]);
    out
}

pub fn scale_bar_size(span: f64) -> f64 {
    let target = 0.3 * span;
    let mut best = 1.0;
    for exp in -1..=4 {
        let base = 10f64.powi(exp);
        for mult in [1.0, 2.0, 5.0] {
            let candidate = mult * base;
            if candidate <= target + 1e-9 && candidate > best {
                best = candidate;
            }
        }
    }
    best
}

pub fn char_pattern(c: char) -> [u8; 7] {
    match c {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '=' => [0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        ':' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000],
        '[' => [0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110],
        ']' => [0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100, 0b01000],
        '>' => [0b10000, 0b01000, 0b00100, 0b00010, 0b00100, 0b01000, 0b10000],
        '^' => [0b00100, 0b01010, 0b10001, 0b00000, 0b00000, 0b00000, 0b00000],
        'x' => [0b00000, 0b00000, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001],
        'y' => [0b00000, 0b00000, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110],
        'z' => [0b00000, 0b00000, 0b11111, 0b00010, 0b00100, 0b01000, 0b11111],
        'm' => [0b00000, 0b00000, 0b11010, 0b10101, 0b10101, 0b10101, 0b10101],
        'u' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b10011, 0b01101],
        'v' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'n' => [0b00000, 0b00000, 0b10110, 0b11001, 0b10001, 0b10001, 0b10001],
        'a' => [0b00000, 0b00000, 0b01110, 0b00001, 0b01111, 0b10001, 0b01111],
        't' => [0b00100, 0b00100, 0b11110, 0b00100, 0b00100, 0b00101, 0b00010],
        _ => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn be_u32(bytes: &[u8], start: usize) -> u32 {
        u32::from_be_bytes([
            bytes[start],
            bytes[start + 1],
            bytes[start + 2],
            bytes[start + 3],
        ])
    }

    #[test]
    fn png_has_the_expected_header() {
        let cells = vec![true; 3 * 2];
        let bytes = png(3, 2, &cells);
        assert_eq!(&bytes[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        assert_eq!(&bytes[12..16], b"IHDR");
        assert_eq!(be_u32(&bytes, 16), 3);
        assert_eq!(be_u32(&bytes, 20), 2);
        assert_eq!(bytes[24], 1);
        assert_eq!(bytes[25], 0);
        assert_eq!(&bytes[bytes.len() - 8..bytes.len() - 4], b"IEND");
    }

    #[test]
    fn empty_and_zero_sizes_still_encode() {
        let bytes = png(0, 0, &[]);
        assert_eq!(&bytes[12..16], b"IHDR");
        assert_eq!(be_u32(&bytes, 16), 1);
        assert_eq!(be_u32(&bytes, 20), 1);
    }

    #[test]
    fn row_padding_matches_the_width() {
        for width in 1..=17 {
            let cells = vec![true; width * 2];
            let bytes = png(width, 2, &cells);
            assert_eq!(&bytes[12..16], b"IHDR");
            assert_eq!(be_u32(&bytes, 16), width as u32);
        }
    }

    #[test]
    fn crc_and_adler_match_known_values() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }
}
