//! A height map's grey values packed small and exactly, for the web build's
//! download. `build.rs` packs `height.png` with [`pack`] when it builds for
//! the web, and [`crate::maps::HeightMap::from_packed`] reads it back with
//! [`unpack`]. The PNG stays the only file anyone edits.
//!
//! Every value is guessed from the ones before it, and only how far off the
//! guess was is kept, in an adaptive range coder (the kind LZMA uses):
//!
//! - **Level ground** (the sea, mostly) is kept as runs, so a row of open sea
//!   costs next to nothing to store or to read.
//! - **Anything else** is guessed by [`GUESSES`] rules that each carry the
//!   slope on from the neighbours another way. The guesses are averaged, and
//!   the rules that did best nearby count for most.
//!
//! Packing and unpacking are one walk over the map ([`walk`]), so the two
//! cannot drift apart. It is all integers, so every machine reads the same
//! values. `build.rs` compiles this file by itself: it can use nothing else
//! of the crate.

/// Packs `grey`, a row at a time from the top, `width` values to a row.
pub fn pack(width: u32, height: u32, grey: &[u16]) -> Vec<u8> {
    assert_eq!(grey.len(), width as usize * height as usize);
    let mut writer = Writer::new();
    writer.out.extend(width.to_le_bytes());
    writer.out.extend(height.to_le_bytes());
    walk(&mut writer, width as usize, height as usize, Some(grey));
    writer.finish()
}

/// The width, height and values [`pack`] packed into `bytes`, or `None` where
/// `bytes` are cut short.
pub fn unpack(bytes: &[u8]) -> Option<(u32, u32, Vec<u16>)> {
    let (width, rest) = bytes.split_first_chunk()?;
    let (height, rest) = rest.split_first_chunk()?;
    let (width, height) = (u32::from_le_bytes(*width), u32::from_le_bytes(*height));
    let mut reader = Reader::new(rest);
    let grey = walk(&mut reader, width as usize, height as usize, None);
    (reader.next <= rest.len()).then_some((width, height, grey))
}

/// How many rules guess each value.
const GUESSES: usize = 4;
/// Spare values at each end of a row, so that every value has neighbours.
const EDGE: usize = 2;
/// How many classes of nearby misses the coder keeps apart.
const CLASSES: usize = 24;
/// The most bits a miss or a run needs.
const BITS: usize = 18;

/// One row as the walk goes over it.
#[derive(Clone)]
struct Row {
    /// The values themselves.
    grey: Vec<i32>,
    /// How far off the guess was at each.
    miss: Vec<i32>,
}

/// Goes over the map value by value, coding each through `coder`. With
/// `source` the values come from there; without, the coder supplies them.
fn walk<C: Coder>(coder: &mut C, width: usize, height: usize, source: Option<&[u16]>) -> Vec<u16> {
    let mut odds = Odds::new();
    let blank = Row {
        grey: vec![0; width + 2 * EDGE],
        miss: vec![0; width + 2 * EDGE],
    };
    let (mut row, mut above, mut above2) = (blank.clone(), blank.clone(), blank);
    // How badly each rule has lately done in each column.
    let mut faults = vec![[0u32; GUESSES]; width + 2 * EDGE];
    let mut out = Vec::with_capacity(width * height);
    let end = EDGE + width;
    for y in 0..height {
        let from = source.map(|grey| &grey[y * width..(y + 1) * width]);
        let edge = above.grey[EDGE];
        row.grey[..EDGE].fill(edge);
        let mut left_faults = [0u32; GUESSES];
        let mut i = EDGE;
        while i < end {
            let w = row.grey[i - 1];
            if above.grey[i - 1] == w && above.grey[i] == w && above.grey[i + 1] == w {
                let level = &above.grey[i..end];
                let longest = level.iter().position(|v| *v != w).unwrap_or(level.len());
                let run = from.map_or(0, |from| {
                    let ahead = &from[i - EDGE..i - EDGE + longest];
                    ahead
                        .iter()
                        .position(|v| i32::from(*v) != w)
                        .unwrap_or(longest)
                });
                let run = code_run(coder, &mut odds, run, longest);
                row.grey[i..i + run].fill(w);
                row.miss[i..i + run].fill(0);
                left_faults = [0; GUESSES];
                i += run;
                if i == end {
                    break;
                }
            }
            let w = row.grey[i - 1];
            let (ww, n, nn) = (row.grey[i - 2], above.grey[i], above2.grey[i]);
            let (nw, ne) = (above.grey[i - 1], above.grey[i + 1]);
            let guesses = [w + n - nw, 2 * w - ww, 2 * n - nn, w + ne - n];
            let near = [&faults[i - 1], &faults[i], &faults[i + 1]];
            let guess = blend(&guesses, &left_faults, near).clamp(0, 65535);
            let class = class(
                2 * row.miss[i - 1].unsigned_abs()
                    + 2 * above.miss[i].unsigned_abs()
                    + above.miss[i - 1].unsigned_abs()
                    + above.miss[i + 1].unsigned_abs(),
            );
            let side = (row.miss[i - 1].signum() + 1) as usize;
            let miss = from.map_or(0, |from| i32::from(from[i - EDGE]) - guess);
            let miss = code_miss(coder, &mut odds, class, side, miss);
            let value = guess + miss;
            row.grey[i] = value;
            row.miss[i] = miss;
            for ((guess, left), column) in guesses.iter().zip(&mut left_faults).zip(&mut faults[i])
            {
                let fault = (guess - value).unsigned_abs();
                *left = *left - *left / 8 + fault;
                *column = *column / 2 + fault;
            }
            i += 1;
        }
        let last = row.grey[end - 1];
        row.grey[end..].fill(last);
        out.extend(row.grey[EDGE..end].iter().map(|v| *v as u16));
        std::mem::swap(&mut above, &mut above2);
        std::mem::swap(&mut row, &mut above);
    }
    out
}

/// How much a rule counts for by how far it has missed by: one over the
/// square, so that a rule that does well soon outweighs the rest.
const WEIGHTS: [u32; 512] = {
    let mut weights = [0; 512];
    let mut missed = 0;
    while missed < weights.len() {
        let square = (missed as u32 + 1) * (missed as u32 + 1);
        weights[missed] = (1 << 20) / square;
        missed += 1;
    }
    weights
};

/// The guesses averaged, each weighing less the more its rule has missed by.
#[inline]
fn blend(guesses: &[i32; GUESSES], left: &[u32; GUESSES], near: [&[u32; GUESSES]; 3]) -> i32 {
    let faults: [u32; GUESSES] =
        std::array::from_fn(|k| left[k] + near[0][k] + near[1][k] + near[2][k]);
    // Only how the faults compare matters, so where all are large they are
    // scaled down to where the table tells them apart.
    let least = faults.into_iter().min().unwrap_or(0);
    let scale = (u32::BITS - least.leading_zeros()).saturating_sub(5);
    let (mut sum, mut weights) = (0i64, 0i64);
    for (guess, fault) in guesses.iter().zip(faults) {
        let place = (fault >> scale) as usize;
        let weight = i64::from(WEIGHTS[place.min(WEIGHTS.len() - 1)]);
        sum += weight * i64::from(guess - guesses[0]);
        weights += weight;
    }
    guesses[0] + (sum + weights / 2).div_euclid(weights) as i32
}

/// Sorts the size of the misses nearby into a class: two to a doubling.
#[inline]
fn class(misses: u32) -> usize {
    let misses = misses + 1;
    let bits = misses.ilog2();
    let half = (misses << 1 >> bits) & 1;
    ((2 * bits + half) as usize).min(CLASSES - 1)
}

/// The odds learnt so far for every kind of yes-or-no the coder is asked.
struct Odds {
    zero: [[Odd; 3]; CLASSES],
    negative: [[Odd; 3]; CLASSES],
    longer: [[Odd; BITS]; CLASSES],
    lower: [[Odd; 16]; BITS],
    run_full: Odd,
    run_longer: [Odd; BITS],
}

impl Odds {
    fn new() -> Odds {
        Odds {
            zero: [[Odd::EVEN; 3]; CLASSES],
            negative: [[Odd::EVEN; 3]; CLASSES],
            longer: [[Odd::EVEN; BITS]; CLASSES],
            lower: [[Odd::EVEN; 16]; BITS],
            run_full: Odd::EVEN,
            run_longer: [Odd::EVEN; BITS],
        }
    }
}

/// Codes how far off a guess was.
#[inline]
fn code_miss<C: Coder>(c: &mut C, odds: &mut Odds, class: usize, side: usize, miss: i32) -> i32 {
    if c.code(&mut odds.zero[class][side], miss == 0) {
        return 0;
    }
    let negative = c.code(&mut odds.negative[class][side], miss < 0);
    let size = code_size(
        c,
        &mut odds.longer[class],
        &mut odds.lower,
        miss.unsigned_abs(),
    );
    if negative {
        -(size as i32)
    } else {
        size as i32
    }
}

/// Codes how much of a level stretch `longest` values long the run covers.
fn code_run<C: Coder>(c: &mut C, odds: &mut Odds, run: usize, longest: usize) -> usize {
    if c.code(&mut odds.run_full, run == longest) {
        return longest;
    }
    code_size(c, &mut odds.run_longer, &mut odds.lower, run as u32 + 1) as usize - 1
}

/// Codes a number from 1 up: how many bits it has, then the bits under the
/// top one.
#[inline]
fn code_size<C: Coder>(
    c: &mut C,
    longer: &mut [Odd; BITS],
    lower: &mut [[Odd; 16]; BITS],
    size: u32,
) -> u32 {
    let bits = size.checked_ilog2().unwrap_or(0) as usize;
    let mut n = 0;
    while n < BITS - 1 && c.code(&mut longer[n], n < bits) {
        n += 1;
    }
    let mut value = 1;
    for (place, i) in (0..n).rev().enumerate() {
        // The first three bits are told apart by those before them, the rest
        // only by their place.
        let slot = if place < 3 {
            value as usize
        } else {
            8 + place.min(7)
        };
        value = value << 1 | u32::from(c.code(&mut lower[n][slot], size >> i & 1 == 1));
    }
    value
}

/// The odds that a yes-or-no is a no, out of 65536, learnt at two speeds.
#[derive(Clone, Copy)]
struct Odd {
    quick: u16,
    slow: u16,
}

impl Odd {
    const EVEN: Odd = Odd {
        quick: 1 << 15,
        slow: 1 << 15,
    };

    /// The part of `range` that stands for a no.
    #[inline]
    fn split(self, range: u32) -> u32 {
        let no = (u32::from(self.quick) + u32::from(self.slow)) >> 5;
        (range >> 12) * no.clamp(1, 4095)
    }

    #[inline]
    fn learn(&mut self, yes: bool) {
        if yes {
            self.quick -= self.quick >> 4;
            self.slow -= self.slow >> 7;
        } else {
            self.quick += (u16::MAX - self.quick) >> 4;
            self.slow += (u16::MAX - self.slow) >> 7;
        }
    }
}

/// Writes yes-or-nos, or reads them back.
trait Coder {
    /// Codes `yes` at `odd` and gives it back. A reader ignores `yes` and
    /// gives what was written.
    fn code(&mut self, odd: &mut Odd, yes: bool) -> bool;
}

/// The coder's range is kept above this by moving a byte at a time.
const LOWEST_RANGE: u32 = 1 << 24;

struct Writer {
    low: u64,
    range: u32,
    /// The last byte, and how many 0xFF bytes follow it, held back while a
    /// carry may still reach them.
    held: Option<u8>,
    full: usize,
    out: Vec<u8>,
}

impl Writer {
    fn new() -> Writer {
        Writer {
            low: 0,
            range: u32::MAX,
            held: None,
            full: 0,
            out: Vec::new(),
        }
    }

    fn move_byte(&mut self) {
        let carry = (self.low >> 32) as u8;
        let byte = (self.low >> 24) as u8;
        if byte == 0xFF && carry == 0 {
            self.full += 1;
        } else {
            self.out.extend(self.held.map(|held| held + carry));
            let settled = 0xFFu8.wrapping_add(carry);
            self.out.extend(std::iter::repeat_n(settled, self.full));
            self.full = 0;
            self.held = Some(byte);
        }
        self.low = (self.low & 0x00FF_FFFF) << 8;
    }

    fn finish(mut self) -> Vec<u8> {
        for _ in 0..5 {
            self.move_byte();
        }
        self.out
    }
}

impl Coder for Writer {
    #[inline]
    fn code(&mut self, odd: &mut Odd, yes: bool) -> bool {
        let split = odd.split(self.range);
        if yes {
            self.low += u64::from(split);
            self.range -= split;
        } else {
            self.range = split;
        }
        odd.learn(yes);
        while self.range < LOWEST_RANGE {
            self.range <<= 8;
            self.move_byte();
        }
        yes
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    next: usize,
    code: u32,
    range: u32,
}

impl Reader<'_> {
    fn new(bytes: &[u8]) -> Reader<'_> {
        let mut reader = Reader {
            bytes,
            next: 0,
            code: 0,
            range: u32::MAX,
        };
        for _ in 0..4 {
            reader.take_byte();
        }
        reader
    }

    #[inline]
    fn take_byte(&mut self) {
        let byte = self.bytes.get(self.next).copied().unwrap_or(0);
        self.code = self.code << 8 | u32::from(byte);
        self.next += 1;
    }
}

impl Coder for Reader<'_> {
    #[inline]
    fn code(&mut self, odd: &mut Odd, _: bool) -> bool {
        let split = odd.split(self.range);
        let yes = self.code >= split;
        if yes {
            self.code -= split;
            self.range -= split;
        } else {
            self.range = split;
        }
        odd.learn(yes);
        while self.range < LOWEST_RANGE {
            self.range <<= 8;
            self.take_byte();
        }
        yes
    }
}
