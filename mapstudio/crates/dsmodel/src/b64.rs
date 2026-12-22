//! Base64 decoding (glTF `data:` URIs and Blockbench's embedded PNGs), and `data:` URIs.
//!
//! Small enough to write ourselves rather than add a crate.

use crate::{bad, Result};

/// The value of one Base64 character (standard or URL-safe alphabet), or `None`.
fn value(c: u8) -> Option<u32> {
    Some(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' | b'-' => 62,
        b'/' | b'_' => 63,
        _ => return None,
    } as u32)
}

/// Decodes Base64 text; whitespace is skipped, `=` ends it.
pub fn decode(text: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in text.as_bytes() {
        if c == b'=' {
            break;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        let Some(v) = value(c) else { return bad(format!("bad Base64 character {:?}", c as char)) };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// Encodes bytes as standard Base64 (with `=` padding).
pub fn encode(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                out.push(A[((n >> (18 - 6 * k)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The bytes of a `data:[type];base64,...` URI, or `None` when `uri` isn't one.
pub fn data_uri(uri: &str) -> Option<Result<Vec<u8>>> {
    let rest = uri.strip_prefix("data:")?;
    let Some((head, body)) = rest.split_once(',') else { return Some(bad("data URI without a comma")) };
    if !head.ends_with(";base64") {
        return Some(bad("data URI that isn't Base64"));
    }
    Some(decode(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes() {
        assert_eq!(decode("TWFu").unwrap(), b"Man");
        assert_eq!(decode("TWE=").unwrap(), b"Ma");
        assert_eq!(decode("TQ==").unwrap(), b"M");
        assert_eq!(data_uri("data:application/octet-stream;base64,AAEC").unwrap().unwrap(), vec![0, 1, 2]);
        assert!(data_uri("file.bin").is_none());
        assert_eq!(encode(b"Ma"), "TWE=");
        assert_eq!(decode(&encode(&[1, 2, 3, 250])).unwrap(), vec![1, 2, 3, 250]);
    }
}
