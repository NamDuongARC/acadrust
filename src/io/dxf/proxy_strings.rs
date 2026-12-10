//! AWE (T610/D11): where a proxy body's R2007+ string stream goes in DXF.
//!
//! An object filed in an R2007+ format (DWG data format 27 and up) has two bit streams: the
//! main data and the string stream. The reference application writes them, observed on
//! proxy objects it wrote itself:
//!
//! - DXF R2007 and later: the string stream in its own groups, `162 <bits>` then `311*`,
//!   ahead of `161 <bits>` and the main data in `310*`;
//! - DXF R2000/R2004 (no string-stream groups): the bits as the R2007+ DWG record lays them
//!   out, in one `93 <bits>` / `310*` run: main data, string stream, its size in bits as a
//!   16-bit little-endian word (with a second, high word in front when it does not fit in
//!   15 bits), and a final "has strings" bit. With no strings, the main data and one `0` bit.
//!
//! Bits are big-endian within a byte, as in the DWG streams.

/// A bit buffer, most significant bit first.
#[derive(Default)]
struct Bits {
    data: Vec<u8>,
    len: usize,
}

impl Bits {
    fn push(&mut self, bit: bool) {
        if self.len % 8 == 0 {
            self.data.push(0);
        }
        if bit {
            let last = self.data.len() - 1;
            self.data[last] |= 0x80 >> (self.len % 8);
        }
        self.len += 1;
    }

    fn extend(&mut self, data: &[u8], bits: usize) {
        for index in 0..bits.min(data.len() * 8) {
            self.push(bit_at(data, index));
        }
    }

    fn push_byte(&mut self, value: u8) {
        for index in 0..8 {
            self.push(value & (0x80 >> index) != 0);
        }
    }
}

fn bit_at(data: &[u8], index: usize) -> bool {
    data.get(index / 8)
        .is_some_and(|byte| byte & (0x80 >> (index % 8)) != 0)
}

fn read_word(data: &[u8], start: usize) -> u16 {
    let mut low = 0u8;
    let mut high = 0u8;
    for index in 0..8 {
        if bit_at(data, start + index) {
            low |= 0x80 >> index;
        }
        if bit_at(data, start + 8 + index) {
            high |= 0x80 >> index;
        }
    }
    u16::from_le_bytes([low, high])
}

fn take(data: &[u8], start: usize, bits: usize) -> Vec<u8> {
    let mut out = Bits::default();
    for index in start..start + bits {
        out.push(bit_at(data, index));
    }
    out.data
}

/// The pre-R2007 DXF run of a body: main data, string stream, size and flag (see the module
/// documentation). Returns the bytes and their bit count.
pub(crate) fn inline(main: &[u8], main_bits: u32, text: &[u8], text_bits: u32) -> (Vec<u8>, u32) {
    let mut out = Bits::default();
    out.extend(main, main_bits as usize);
    if text_bits == 0 {
        out.push(false);
    } else {
        out.extend(text, text_bits as usize);
        if text_bits >= 0x8000 {
            let [low, high] = ((text_bits >> 15) as u16).to_le_bytes();
            out.push_byte(low);
            out.push_byte(high);
            let [low, high] = (((text_bits & 0x7fff) as u16) | 0x8000).to_le_bytes();
            out.push_byte(low);
            out.push_byte(high);
        } else {
            let [low, high] = (text_bits as u16).to_le_bytes();
            out.push_byte(low);
            out.push_byte(high);
        }
        out.push(true);
    }
    let bits = out.len as u32;
    (out.data, bits)
}

/// Split a pre-R2007 DXF run written by [`inline`] back into (main data, main bits,
/// string stream, string bits). `None` when the trailing size does not fit the run.
#[allow(clippy::type_complexity)]
pub(crate) fn split_inline(data: &[u8], bits: u32) -> Option<(Vec<u8>, u32, Vec<u8>, u32)> {
    let bits = (bits as usize).min(data.len() * 8);
    if bits == 0 {
        return None;
    }
    let flag = bits - 1;
    if !bit_at(data, flag) {
        return Some((take(data, 0, flag), flag as u32, Vec::new(), 0));
    }
    let mut end = flag.checked_sub(16)?;
    let word = read_word(data, end);
    let mut text_bits = usize::from(word);
    if word & 0x8000 != 0 {
        end = end.checked_sub(16)?;
        let high = usize::from(read_word(data, end));
        text_bits = (text_bits & 0x7fff) | (high << 15);
    }
    let start = end.checked_sub(text_bits)?;
    Some((
        take(data, 0, start),
        start as u32,
        take(data, start, text_bits),
        text_bits as u32,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tail of the reference application's 2004 proxy: 105 string bits are followed by
    /// `01101001 00000000 1`.
    #[test]
    fn inline_appends_size_little_endian_and_flag() {
        let (data, bits) = inline(&[0xA0], 3, &[0xFF; 14], 105);
        assert_eq!(bits, 3 + 105 + 16 + 1);
        let tail: String = (bits as usize - 17..bits as usize)
            .map(|index| if bit_at(&data, index) { '1' } else { '0' })
            .collect();
        assert_eq!(tail, "01101001000000001");
        let (main, main_bits, text, text_bits) = split_inline(&data, bits).unwrap();
        assert_eq!((main, main_bits), (vec![0xA0], 3));
        assert_eq!(text_bits, 105);
        assert_eq!(&text[..13], &[0xFF; 13]);
        assert_eq!(text[13], 0x80);
    }

    #[test]
    fn no_strings_is_one_zero_bit() {
        let (data, bits) = inline(&[0xF0], 4, &[], 0);
        assert_eq!((data.clone(), bits), (vec![0xF0], 5));
        assert_eq!(
            split_inline(&data, bits),
            Some((vec![0xF0], 4, Vec::new(), 0))
        );
    }

    #[test]
    fn long_string_streams_take_a_high_word() {
        let text = vec![0x5A; 0x1001];
        let (data, bits) = inline(&[0x80], 1, &text, 0x8003);
        assert_eq!(bits, 1 + 0x8003 + 32 + 1);
        let (main, main_bits, back, back_bits) = split_inline(&data, bits).unwrap();
        assert_eq!((main, main_bits, back_bits), (vec![0x80], 1, 0x8003));
        assert_eq!(&back[..0x1000], &text[..0x1000]);
    }
}
