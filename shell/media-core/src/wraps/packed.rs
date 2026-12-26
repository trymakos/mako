//! Sounds of which each sample is told in four bits: how far it is from where the last ones led.

/// How a block of them is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Packing {
    /// Of the makers of the first multimedia computers.
    Ima,
    /// Microsoft's.
    Microsoft,
}

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
const STEP_BY: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];
const LEADS: [(i32, i32); 7] = [
    (256, 0),
    (512, -256),
    (0, 0),
    (192, 64),
    (240, 0),
    (460, -208),
    (392, -232),
];
const GROWS: [i32; 16] = [
    230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230,
];

impl Packing {
    /// How many samples of each channel a block of `len` bytes has.
    pub(super) const fn samples(self, len: usize, channels: usize) -> usize {
        match self {
            Self::Ima => match len.checked_sub(4 * channels) {
                Some(rest) => rest / (4 * channels) * 8 + 1,
                None => 0,
            },
            Self::Microsoft => match len.checked_sub(7 * channels) {
                Some(rest) => rest * 2 / channels + 2,
                None => 0,
            },
        }
    }

    /// The samples of `block`, one channel after the other in turn.
    pub(super) fn unpack(self, block: &[u8], channels: usize) -> Vec<i16> {
        let count = self.samples(block.len(), channels);
        let mut out = vec![0; count * channels];
        if count > 0 {
            match self {
                Self::Ima => ima(block, channels, &mut out),
                Self::Microsoft => microsoft(block, channels, &mut out),
            }
        }
        out
    }
}

fn ima(block: &[u8], channels: usize, out: &mut [i16]) {
    for channel in 0..channels {
        let head = &block[channel * 4..channel * 4 + 4];
        let mut value = i32::from(i16::from_le_bytes([head[0], head[1]]));
        let mut step = i32::from(head[2]).min(88);
        out[channel] = value as i16;
        let words = block[channels * 4..].as_chunks::<4>().0.iter().skip(channel);
        let bytes = words.step_by(channels).flatten();
        let codes = bytes.flat_map(|b| [b & 15, b >> 4]);
        let places = out.iter_mut().skip(channels + channel).step_by(channels);
        for (to, code) in places.zip(codes) {
            let size = STEPS[step as usize];
            let mut by = size >> 3;
            for (bit, part) in [(4, size), (2, size >> 1), (1, size >> 2)] {
                if code & bit != 0 {
                    by += part;
                }
            }
            value = (if code & 8 != 0 {
                value - by
            } else {
                value + by
            })
            .clamp(-32_768, 32_767);
            step = (step + STEP_BY[usize::from(code & 7)]).clamp(0, 88);
            *to = value as i16;
        }
    }
}

fn microsoft(block: &[u8], channels: usize, out: &mut [i16]) {
    let word = |at: usize| i32::from(i16::from_le_bytes([block[at], block[at + 1]]));
    let mut states: Vec<_> = (0..channels)
        .map(|c| {
            let lead = LEADS[usize::from(block[c]).min(6)];
            let at = |n: usize| word(channels + (n * channels + c) * 2);
            (lead, at(0), at(1), at(2))
        })
        .collect();
    for (c, (_, _, last, before)) in states.iter().enumerate() {
        out[c] = *before as i16;
        out[channels + c] = *last as i16;
    }
    let codes = block[7 * channels..].iter().flat_map(|b| [b >> 4, b & 15]);
    for (i, (to, code)) in out[2 * channels..].iter_mut().zip(codes).enumerate() {
        let (lead, step, last, before) = &mut states[i % channels];
        let signed = i32::from(code) - if code & 8 != 0 { 16 } else { 0 };
        let led = (*last * lead.0 + *before * lead.1) >> 8;
        let value = (led + signed * *step).clamp(-32_768, 32_767);
        (*before, *last) = (*last, value);
        *step = ((GROWS[usize::from(code)] * *step) >> 8).clamp(16, 1 << 24);
        *to = value as i16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_bits_lead_from_one_sample_to_the_next() {
        // Starts at 100 with the smallest step: up by all of it, then down by the least.
        let mut block = vec![100, 0, 0, 0, 0x87, 0, 0, 0];
        let out = Packing::Ima.unpack(&block, 1);
        assert_eq!(out.len(), 9);
        assert_eq!(&out[..3], &[100, 111, 109]);
        // The other channel has its own.
        block.splice(4..4, [200, 0, 0, 0]);
        block.extend([0; 4]);
        let out = Packing::Ima.unpack(&block, 2);
        assert_eq!((out.len(), &out[..4]), (18, &[100, 200, 111, 200][..]));

        // The first pair of leads is "as the last one was"; the second code is minus one.
        let block = [0, 16, 0, 50, 0, 40, 0, 0x1F];
        let out = Packing::Microsoft.unpack(&block, 1);
        assert_eq!(out, [40, 50, 66, 50]);
        for len in 0..14 {
            for packing in [Packing::Ima, Packing::Microsoft] {
                packing.unpack(&[0xFF; 14][..len], 2);
            }
        }
    }
}
