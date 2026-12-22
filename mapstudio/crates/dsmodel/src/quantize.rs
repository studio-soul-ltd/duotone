//! Median-cut colour quantising, deterministic (the same picture always gives the same
//! palette, so converted models don't change from build to build).
//!
//! Colours are the DS's own: 5 bits per channel (BGR555), so two picture colours that the DS
//! can't tell apart count as one. The algorithm:
//!
//! 1. Count each distinct colour (a histogram), sorted by colour value.
//! 2. Start with one box holding them all. While there are fewer boxes than wanted, take the
//!    box with the widest channel range (ties: more pixels, then the earlier box) and cut it
//!    at the pixel-weighted median along that channel.
//! 3. Each box's colour = the pixel-weighted mean of its colours.
//! 4. Each pixel takes the nearest palette colour (ties: the lower index).

/// An RGB555 colour as the DS stores it: bits 0–4 red, 5–9 green, 10–14 blue.
pub type Rgb555 = u16;

/// RGBA8 → RGB555 (rounded).
pub fn to555(r: u8, g: u8, b: u8) -> Rgb555 {
    let c = |v: u8| ((v as u32 * 31 + 127) / 255) as u16;
    c(r) | (c(g) << 5) | (c(b) << 10)
}

/// The three 5-bit channels.
pub fn channels(c: Rgb555) -> [i32; 3] {
    [(c & 31) as i32, ((c >> 5) & 31) as i32, ((c >> 10) & 31) as i32]
}

/// RGB555 → RGBA8 (opaque), widening 5 bits as the DS does.
pub fn to888(c: Rgb555) -> [u8; 4] {
    let w = |x: i32| ((x << 3) | (x >> 2)) as u8;
    let [r, g, b] = channels(c);
    [w(r), w(g), w(b), 255]
}

/// A colour histogram: distinct colours and how many pixels have each, sorted by colour.
pub fn histogram(colors: impl Iterator<Item = Rgb555>) -> Vec<(Rgb555, u32)> {
    let mut counts = std::collections::BTreeMap::new();
    for c in colors {
        *counts.entry(c).or_insert(0u32) += 1;
    }
    counts.into_iter().collect()
}

/// A palette of at most `max` colours for the histogram `hist` (exact when it fits).
pub fn median_cut(hist: &[(Rgb555, u32)], max: usize) -> Vec<Rgb555> {
    if max == 0 || hist.is_empty() {
        return Vec::new();
    }
    if hist.len() <= max {
        return hist.iter().map(|&(c, _)| c).collect();
    }
    let mut boxes: Vec<Vec<(Rgb555, u32)>> = vec![hist.to_vec()];
    while boxes.len() < max {
        // The widest box (channel range), ties broken by pixel count, then by position.
        let mut best: Option<(usize, usize, i32, u64)> = None; // (box, channel, range, pixels)
        for (bi, b) in boxes.iter().enumerate() {
            if b.len() < 2 {
                continue;
            }
            let pixels: u64 = b.iter().map(|&(_, n)| n as u64).sum();
            for ch in 0..3 {
                let vals = b.iter().map(|&(c, _)| channels(c)[ch]);
                let range = vals.clone().max().unwrap_or(0) - vals.min().unwrap_or(0);
                let better = match best {
                    None => true,
                    Some((_, _, r, p)) => range > r || (range == r && pixels > p),
                };
                if better {
                    best = Some((bi, ch, range, pixels));
                }
            }
        }
        let Some((bi, ch, _, _)) = best else { break };
        let mut b = boxes.swap_remove(bi);
        // Sort along the channel; the colour value breaks ties so the order is always the same.
        b.sort_by_key(|&(c, _)| (channels(c)[ch], c));
        let total: u64 = b.iter().map(|&(_, n)| n as u64).sum();
        let mut acc = 0u64;
        let mut cut = 1;
        for (i, &(_, n)) in b.iter().enumerate() {
            acc += n as u64;
            if acc * 2 >= total {
                cut = (i + 1).clamp(1, b.len() - 1);
                break;
            }
        }
        let tail = b.split_off(cut);
        // Keep the boxes in a fixed order (by their first colour) so the result doesn't depend
        // on `swap_remove`'s shuffling.
        boxes.push(b);
        boxes.push(tail);
        boxes.sort_by_key(|b| b.iter().map(|&(c, _)| c).min().unwrap_or(0));
    }
    boxes
        .iter()
        .map(|b| {
            let total: u64 = b.iter().map(|&(_, n)| n as u64).sum::<u64>().max(1);
            let mean = |ch: usize| -> u16 {
                let s: u64 = b.iter().map(|&(c, n)| channels(c)[ch] as u64 * n as u64).sum();
                ((s + total / 2) / total) as u16
            };
            mean(0) | (mean(1) << 5) | (mean(2) << 10)
        })
        .collect()
}

/// The index of the palette colour nearest `c` (squared distance in 5-bit RGB; ties: lowest).
pub fn nearest(palette: &[Rgb555], c: Rgb555) -> usize {
    let a = channels(c);
    let mut best = (0, i32::MAX);
    for (i, &p) in palette.iter().enumerate() {
        let b = channels(p);
        let d = (0..3).map(|k| (a[k] - b[k]) * (a[k] - b[k])).sum::<i32>();
        if d < best.1 {
            best = (i, d);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_when_it_fits() {
        let h = histogram([1u16, 2, 2, 3].into_iter());
        assert_eq!(h, vec![(1, 1), (2, 2), (3, 1)]);
        assert_eq!(median_cut(&h, 4), vec![1, 2, 3]);
    }

    #[test]
    fn reduces_and_is_deterministic() {
        // A red-to-blue ramp of 32 colours cut to 4.
        let ramp: Vec<Rgb555> = (0..32).map(|i| (31 - i) | (i << 10)).collect();
        let h = histogram(ramp.iter().copied());
        let p = median_cut(&h, 4);
        assert_eq!(p.len(), 4);
        assert_eq!(p, median_cut(&h, 4));
        // The ends of the ramp land on different palette entries.
        assert_ne!(nearest(&p, ramp[0]), nearest(&p, ramp[31]));
        assert_eq!(to555(255, 0, 0), 31);
        assert_eq!(to888(31), [255, 0, 0, 255]);
    }
}
