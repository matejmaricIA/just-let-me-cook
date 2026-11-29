//! The exe's icon, as files: an `.ico` with the pan at every size Windows
//! asks for, and a COFF object holding it as icon resource 1, which the
//! linker puts in `cook.exe` (step 7, Decision 12). Written by hand, so the
//! build needs no resource compiler and no crate: the formats are small.
//!
//! Used by `build.rs` and `examples/icon.rs` (both include it with
//! `#[path]`), and tested in the crate. The pixels come from `src/icon.rs`.

/// Sizes in the icon: Explorer's and the taskbar's at 100–250% scale.
pub const SIZES: [usize; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

/// One image of the icon: its size and its bytes as an `.ico` holds them (a
/// 32-bit DIB with its mask, or a PNG for 256 px).
pub struct Image {
    pub size: usize,
    pub data: Vec<u8>,
}

/// The pan in the app's color at every size.
pub fn images() -> Vec<Image> {
    SIZES
        .iter()
        .map(|&size| {
            let pixels = crate::icon::pixels(size, crate::icon::APP);
            let data = if size >= 256 {
                png(size, &pixels)
            } else {
                dib(size, &pixels)
            };
            Image { size, data }
        })
        .collect()
}

// ---- the .ico file and the resource ------------------------------------------------

fn put16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// The fields an `.ico` entry and a resource group entry share: width and
/// height (0 means 256), colors, reserved, planes, bits per pixel, size.
fn entry_head(out: &mut Vec<u8>, image: &Image) {
    let side = if image.size >= 256 {
        0
    } else {
        image.size as u8
    };
    out.extend_from_slice(&[side, side, 0, 0]);
    put16(out, 1);
    put16(out, 32);
    put32(out, image.data.len() as u32);
}

/// An `.ico` file.
pub fn ico(images: &[Image]) -> Vec<u8> {
    let mut out = Vec::new();
    put16(&mut out, 0);
    put16(&mut out, 1); // icon
    put16(&mut out, images.len() as u16);
    let mut offset = 6 + 16 * images.len();
    for image in images {
        entry_head(&mut out, image);
        put32(&mut out, offset as u32);
        offset += image.data.len();
    }
    for image in images {
        out.extend_from_slice(&image.data);
    }
    out
}

/// The icon group resource (`GRPICONDIR`): like the `.ico` header, but each
/// entry names the `RT_ICON` resource (`1..=n`) instead of an offset.
fn group(images: &[Image]) -> Vec<u8> {
    let mut out = Vec::new();
    put16(&mut out, 0);
    put16(&mut out, 1);
    put16(&mut out, images.len() as u16);
    for (i, image) in images.iter().enumerate() {
        entry_head(&mut out, image);
        put16(&mut out, i as u16 + 1);
    }
    out
}

/// A 32-bit DIB as icons store it: the header with twice the height, the
/// rows bottom-up in BGRA, then the 1-bit mask (set where see-through).
fn dib(size: usize, pixels: &[u32]) -> Vec<u8> {
    let mask_row = size.div_ceil(32) * 4;
    let mut out = Vec::with_capacity(40 + size * size * 4 + mask_row * size);
    put32(&mut out, 40);
    put32(&mut out, size as u32);
    put32(&mut out, 2 * size as u32);
    put16(&mut out, 1);
    put16(&mut out, 32);
    put32(&mut out, 0); // BI_RGB
    put32(&mut out, (size * size * 4) as u32);
    out.extend_from_slice(&[0; 16]);
    for row in pixels.chunks(size).rev() {
        for &p in row {
            out.extend_from_slice(&p.to_le_bytes()); // B, G, R, A
        }
    }
    for row in pixels.chunks(size).rev() {
        let mut bits = vec![0u8; mask_row];
        for (x, &p) in row.iter().enumerate() {
            if p >> 24 == 0 {
                bits[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend_from_slice(&bits);
    }
    out
}

/// What the linker needs to know about the target: the COFF machine type and
/// the relocation that makes a resource's address relative to the image.
pub struct Machine {
    pub id: u16,
    pub addr32nb: u16,
}

pub const X86_64: Machine = Machine {
    id: 0x8664,
    addr32nb: 3,
};
pub const X86: Machine = Machine {
    id: 0x014c,
    addr32nb: 7,
};
pub const ARM64: Machine = Machine {
    id: 0xaa64,
    addr32nb: 2,
};

/// A COFF object with one `.rsrc` section: `RT_ICON` 1..=n (the images) and
/// `RT_GROUP_ICON` 1 (the group that names them), language neutral. Each
/// data entry's address is relocated against the section, as a resource
/// compiler's output is.
pub fn coff(machine: &Machine, images: &[Image]) -> Vec<u8> {
    const RT_ICON: u32 = 3;
    const RT_GROUP_ICON: u32 = 14;
    let group = group(images);
    let blobs: Vec<&[u8]> = images
        .iter()
        .map(|i| i.data.as_slice())
        .chain([group.as_slice()])
        .collect();
    let n = images.len();

    // The directory tree: root (2 types) → icons (n names) and the group
    // (1 name) → one language each → the data entries, then the data.
    let dir = |entries: usize| 16 + 8 * entries;
    let icons_at = dir(2);
    let group_at = icons_at + dir(n);
    let langs_at = group_at + dir(1);
    let entries_at = langs_at + dir(1) * (n + 1);
    let mut data_at = entries_at + 16 * (n + 1);
    let mut offsets = Vec::new();
    for blob in &blobs {
        data_at = data_at.next_multiple_of(8);
        offsets.push(data_at);
        data_at += blob.len();
    }
    let section_len = data_at.next_multiple_of(4);

    let mut rsrc = Vec::with_capacity(section_len);
    let directory = |out: &mut Vec<u8>, ids: &[(u32, usize)], subdirectories: bool| {
        put32(out, 0); // characteristics
        put32(out, 0); // time stamp
        put32(out, 0); // version
        put16(out, 0); // named entries
        put16(out, ids.len() as u16);
        for &(id, at) in ids {
            put32(out, id);
            put32(
                out,
                at as u32 | if subdirectories { 0x8000_0000 } else { 0 },
            );
        }
    };
    directory(
        &mut rsrc,
        &[(RT_ICON, icons_at), (RT_GROUP_ICON, group_at)],
        true,
    );
    let icon_names: Vec<(u32, usize)> = (0..n)
        .map(|i| (i as u32 + 1, langs_at + dir(1) * i))
        .collect();
    directory(&mut rsrc, &icon_names, true);
    directory(&mut rsrc, &[(1, langs_at + dir(1) * n)], true);
    for i in 0..=n {
        directory(&mut rsrc, &[(0, entries_at + 16 * i)], false);
    }
    let mut relocations = Vec::new();
    for (i, blob) in blobs.iter().enumerate() {
        relocations.push(rsrc.len() as u32);
        put32(&mut rsrc, offsets[i] as u32); // + the section's address
        put32(&mut rsrc, blob.len() as u32);
        put32(&mut rsrc, 0); // code page
        put32(&mut rsrc, 0);
    }
    for (i, blob) in blobs.iter().enumerate() {
        rsrc.resize(offsets[i], 0);
        rsrc.extend_from_slice(blob);
    }
    rsrc.resize(section_len, 0);

    // The object: file header, one section header, the section, its
    // relocations, and the symbol table (the section's symbol and its
    // auxiliary record), then an empty string table.
    let raw_at = 20 + 40;
    let relocs_at = raw_at + rsrc.len();
    let symbols_at = relocs_at + 10 * relocations.len();
    let mut out = Vec::new();
    put16(&mut out, machine.id);
    put16(&mut out, 1); // sections
    put32(&mut out, 0); // time stamp: none, so builds repeat
    put32(&mut out, symbols_at as u32);
    put32(&mut out, 2); // symbols, counting the auxiliary record
    put16(&mut out, 0); // no optional header
    put16(&mut out, 0);
    out.extend_from_slice(b".rsrc\0\0\0");
    put32(&mut out, 0); // virtual size
    put32(&mut out, 0); // virtual address
    put32(&mut out, rsrc.len() as u32);
    put32(&mut out, raw_at as u32);
    put32(&mut out, relocs_at as u32);
    put32(&mut out, 0); // line numbers
    put16(&mut out, relocations.len() as u16);
    put16(&mut out, 0);
    // Initialized data, readable, 4-byte aligned.
    put32(&mut out, 0x0000_0040 | 0x4000_0000 | 0x0030_0000);
    out.extend_from_slice(&rsrc);
    for at in &relocations {
        put32(&mut out, *at);
        put32(&mut out, 0); // symbol 0: the section
        put16(&mut out, machine.addr32nb);
    }
    out.extend_from_slice(b".rsrc\0\0\0");
    put32(&mut out, 0); // value
    put16(&mut out, 1); // section number
    put16(&mut out, 0); // type
    out.push(3); // static
    out.push(1); // one auxiliary record:
    put32(&mut out, rsrc.len() as u32);
    put16(&mut out, relocations.len() as u16);
    put16(&mut out, 0);
    put32(&mut out, 0); // checksum
    put16(&mut out, 0);
    out.extend_from_slice(&[0; 4]);
    put32(&mut out, 4); // the string table: just its size
    out
}

// ---- PNG, with a small deflate --------------------------------------------------------

/// A PNG of the pixels (8-bit RGBA). Each row uses the Sub filter, which
/// turns runs of one color into zeros, and the deflate below packs those.
pub fn png(size: usize, pixels: &[u32]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(size * (size * 4 + 1));
    for row in pixels.chunks(size) {
        raw.push(1); // Sub
        let mut left = [0u8; 4];
        for &p in row {
            let [a, r, g, b] = p.to_be_bytes();
            let rgba = [r, g, b, a];
            for i in 0..4 {
                raw.push(rgba[i].wrapping_sub(left[i]));
            }
            left = rgba;
        }
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend_from_slice(&(size as u32).to_be_bytes());
    header.extend_from_slice(&(size as u32).to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bits, RGBA
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &zlib(&raw));
    chunk(&mut out, b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in bytes {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// A zlib stream: one deflate block with the fixed Huffman codes, and
/// greedy LZ77 matching over a hash of the next three bytes.
pub fn zlib(data: &[u8]) -> Vec<u8> {
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    const WINDOW: usize = 32 * 1024;

    let mut bits = Bits::default();
    bits.put(1, 1); // the last block
    bits.put(1, 2); // fixed Huffman codes
    let mut last_at = vec![usize::MAX; 1 << 15];
    let hash = |i: usize| {
        let h = (u32::from(data[i]) << 10) ^ (u32::from(data[i + 1]) << 5) ^ u32::from(data[i + 2]);
        (h as usize) & ((1 << 15) - 1)
    };
    let mut i = 0;
    while i < data.len() {
        let mut best = (0, 0);
        if i + 3 <= data.len() {
            let h = hash(i);
            let candidate = last_at[h];
            last_at[h] = i;
            // The byte before is the most common match for the Sub filter's
            // runs of zeros; the hash finds the rest.
            for from in [
                i.checked_sub(1),
                (candidate != usize::MAX).then_some(candidate),
            ]
            .into_iter()
            .flatten()
            {
                if i - from > WINDOW {
                    continue;
                }
                let len = (0..258.min(data.len() - i))
                    .take_while(|&k| data[from + k] == data[i + k])
                    .count();
                if len > best.0 {
                    best = (len, i - from);
                }
            }
        }
        if best.0 >= 3 {
            let (len, dist) = best;
            let l = LEN_BASE
                .iter()
                .rposition(|&b| usize::from(b) <= len)
                .unwrap_or(0);
            fixed_code(&mut bits, 257 + l as u16);
            bits.put((len - usize::from(LEN_BASE[l])) as u32, LEN_EXTRA[l]);
            let d = DIST_BASE
                .iter()
                .rposition(|&b| usize::from(b) <= dist)
                .unwrap_or(0);
            bits.put_reversed(d as u32, 5);
            bits.put((dist - usize::from(DIST_BASE[d])) as u32, DIST_EXTRA[d]);
            for k in i + 1..i + len {
                if k + 3 <= data.len() {
                    last_at[hash(k)] = k;
                }
            }
            i += len;
        } else {
            fixed_code(&mut bits, u16::from(data[i]));
            i += 1;
        }
    }
    fixed_code(&mut bits, 256);
    let mut out = vec![0x78, 0x01];
    out.extend_from_slice(&bits.finish());
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// A literal or length symbol in deflate's fixed Huffman code.
fn fixed_code(bits: &mut Bits, symbol: u16) {
    let s = u32::from(symbol);
    match symbol {
        0..=143 => bits.put_reversed(0x30 + s, 8),
        144..=255 => bits.put_reversed(0x190 + s - 144, 9),
        256..=279 => bits.put_reversed(s - 256, 7),
        _ => bits.put_reversed(0xc0 + s - 280, 8),
    }
}

/// Deflate's bit order: values least significant bit first, Huffman codes
/// most significant bit first.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u8,
}

impl Bits {
    fn put(&mut self, value: u32, count: u8) {
        self.acc |= u64::from(value) << self.n;
        self.n += count;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    fn put_reversed(&mut self, code: u32, count: u8) {
        let mut reversed = 0;
        for k in 0..count {
            reversed |= ((code >> k) & 1) << (count - 1 - k);
        }
        self.put(reversed, count);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16_at(b: &[u8], at: usize) -> usize {
        usize::from(u16::from_le_bytes([b[at], b[at + 1]]))
    }

    fn u32_at(b: &[u8], at: usize) -> usize {
        u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
    }

    #[test]
    fn the_ico_has_every_size_in_order() {
        let images = images();
        let file = ico(&images);
        assert_eq!(
            (u16_at(&file, 0), u16_at(&file, 2), u16_at(&file, 4)),
            (0, 1, 8)
        );
        let mut next = 6 + 16 * 8;
        for (i, &size) in SIZES.iter().enumerate() {
            let e = 6 + 16 * i;
            assert_eq!(usize::from(file[e]), size % 256, "width");
            let (len, at) = (u32_at(&file, e + 8), u32_at(&file, e + 12));
            assert_eq!(at, next);
            next += len;
            let data = &file[at..at + len];
            if size == 256 {
                assert_eq!(&data[..8], b"\x89PNG\r\n\x1a\n");
            } else {
                // The DIB: twice the height, 32 bits, pixels and the mask.
                assert_eq!((u32_at(data, 4), u32_at(data, 8)), (size, 2 * size));
                assert_eq!(u16_at(data, 14), 32);
                assert_eq!(len, 40 + size * size * 4 + size.div_ceil(32) * 4 * size);
            }
        }
        assert_eq!(next, file.len());
    }

    #[test]
    fn the_png_inflates_back_to_the_rows() {
        let pixels = crate::icon::pixels(256, crate::icon::APP);
        let file = png(256, &pixels);
        // IHDR right after the signature, then IDAT.
        assert_eq!(&file[12..16], b"IHDR");
        let idat_len = u32::from_be_bytes(file[33..37].try_into().unwrap()) as usize;
        assert_eq!(&file[37..41], b"IDAT");
        let stream = &file[41..41 + idat_len];
        let raw = inflate_fixed(&stream[2..stream.len() - 4]);
        assert_eq!(raw.len(), 256 * (256 * 4 + 1));
        assert_eq!(adler32(&raw).to_be_bytes(), stream[stream.len() - 4..]);
        // Undo the Sub filter on one row and compare with the pixels.
        let row = 140;
        let line = &raw[row * 1025..(row + 1) * 1025];
        assert_eq!(line[0], 1);
        let mut left = [0u8; 4];
        for x in 0..256 {
            let mut rgba = [0u8; 4];
            for c in 0..4 {
                rgba[c] = line[1 + 4 * x + c].wrapping_add(left[c]);
            }
            let [a, r, g, b] = pixels[row * 256 + x].to_be_bytes();
            assert_eq!(rgba, [r, g, b, a], "x {x}");
            left = rgba;
        }
        // Small: well under the 256 KB the pixels take.
        assert!(file.len() < 40_000, "{} bytes", file.len());
        let crc = crc32(&file[12..12 + 4 + 13]);
        assert_eq!(crc.to_be_bytes(), file[29..33]);
    }

    #[test]
    fn the_resource_object_names_every_image() {
        let images = images();
        let obj = coff(&X86_64, &images);
        assert_eq!(u16_at(&obj, 0), 0x8664);
        assert_eq!(u16_at(&obj, 2), 1);
        assert_eq!(&obj[20..28], b".rsrc\0\0\0");
        let (raw_len, raw_at) = (u32_at(&obj, 36), u32_at(&obj, 40));
        assert_eq!(
            u16_at(&obj, 52),
            images.len() + 1,
            "one relocation per data entry"
        );
        let rsrc = &obj[raw_at..raw_at + raw_len];
        // Root: RT_ICON (3) and RT_GROUP_ICON (14), both subdirectories.
        assert_eq!(u16_at(rsrc, 14), 2);
        assert_eq!(u32_at(rsrc, 16), 3);
        assert_eq!(u32_at(rsrc, 24), 14);
        let sub = |at: usize| u32_at(rsrc, at) & 0x7fff_ffff;
        let icons = sub(20);
        assert_eq!(u16_at(rsrc, icons + 14), images.len());
        // Follow the group: its one name, its language, its data entry.
        let names = sub(28);
        assert_eq!(u32_at(rsrc, names + 16), 1);
        let lang = sub(names + 20);
        let entry = u32_at(rsrc, lang + 20);
        let (at, len) = (u32_at(rsrc, entry), u32_at(rsrc, entry + 4));
        let group = &rsrc[at..at + len];
        assert_eq!((u16_at(group, 2), u16_at(group, 4)), (1, images.len()));
        for (i, image) in images.iter().enumerate() {
            let e = 6 + 14 * i;
            assert_eq!(u32_at(group, e + 8), image.data.len());
            assert_eq!(u16_at(group, e + 12), i + 1);
        }
    }

    /// Inflates one deflate block with fixed Huffman codes (all `zlib`
    /// writes), for checking it.
    fn inflate_fixed(data: &[u8]) -> Vec<u8> {
        let mut pos = 0usize;
        let mut bit = |n: u32| -> u32 {
            let mut v = 0;
            for k in 0..n {
                let b = (data[pos / 8] >> (pos % 8)) & 1;
                v |= u32::from(b) << k;
                pos += 1;
            }
            v
        };
        assert_eq!(bit(1), 1, "last block");
        assert_eq!(bit(2), 1, "fixed codes");
        const LEN_BASE: [u32; 29] = [
            3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99,
            115, 131, 163, 195, 227, 258,
        ];
        const LEN_EXTRA: [u32; 29] = [
            0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
        ];
        const DIST_BASE: [u32; 30] = [
            1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025,
            1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
        ];
        let mut out: Vec<u8> = Vec::new();
        loop {
            // Read a code most significant bit first.
            let mut code = 0;
            let mut len = 0;
            let symbol = loop {
                code = (code << 1) | bit(1);
                len += 1;
                match (len, code) {
                    (7, 0..=0x17) => break 256 + code,
                    (8, 0x30..=0xbf) => break code - 0x30,
                    (8, 0xc0..=0xc7) => break 280 + code - 0xc0,
                    (9, 0x190..=0x1ff) => break 144 + code - 0x190,
                    _ => assert!(len < 9),
                }
            };
            match symbol {
                0..=255 => out.push(symbol as u8),
                256 => return out,
                _ => {
                    let l = (symbol - 257) as usize;
                    let length = LEN_BASE[l] + bit(LEN_EXTRA[l]);
                    let mut d = 0;
                    for _ in 0..5 {
                        d = (d << 1) | bit(1);
                    }
                    let extra = if d < 4 { 0 } else { d / 2 - 1 };
                    let dist = (DIST_BASE[d as usize] + bit(extra)) as usize;
                    for _ in 0..length {
                        out.push(out[out.len() - dist]);
                    }
                }
            }
        }
    }
}
