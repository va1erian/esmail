//! What a page may load: `data:` URLs only. esMail rewrites a message's
//! inline (`cid:`) parts to `data:` URLs before showing it, and remote content
//! goes through the view's image fetcher, never through Blitz.

use std::sync::Arc;

use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};

/// Answers `data:` URLs from the URL itself and every other request with
/// nothing.
pub(crate) struct DataUrlProvider;

impl DataUrlProvider {
    pub(crate) fn new() -> Arc<dyn NetProvider> {
        Arc::new(DataUrlProvider)
    }
}

impl NetProvider for DataUrlProvider {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.as_str();
        // An empty answer rather than none: Blitz holds painting until every
        // render-blocking style sheet has answered.
        let body = decode(url).unwrap_or_default();
        handler.bytes(url.to_string(), Bytes::from(body));
    }
}

/// The bytes of a `data:` URL (RFC 2397), or `None` when `url` is not one or
/// is malformed.
fn decode(url: &str) -> Option<Vec<u8>> {
    let rest = url.get(..5)?.eq_ignore_ascii_case("data:").then(|| &url[5..])?;
    let (meta, data) = rest.split_once(',')?;
    let data = data.split_once('#').map_or(data, |(d, _)| d);
    let base64 = meta
        .rsplit_once(';')
        .is_some_and(|(_, b)| b.trim().eq_ignore_ascii_case("base64"));
    let bytes = percent_decode(data);
    if base64 { base64_decode(&bytes) } else { Some(bytes) }
}

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (b[i], b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// Standard or URL-safe base64, padding optional, whitespace ignored.
fn base64_decode(input: &[u8]) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in input {
        if c == b'=' {
            break;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        acc = (acc << 6) | value(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn plain_data_is_percent_decoded() {
        assert_eq!(decode("data:,Hello%2C%20World!").unwrap(), b"Hello, World!");
    }

    #[test]
    fn base64_data_is_decoded() {
        assert_eq!(decode("data:text/html;base64,PHA+aGk8L3A+").unwrap(), b"<p>hi</p>");
    }

    #[test]
    fn other_urls_and_malformed_data_give_nothing() {
        assert_eq!(decode("https://example.com/a.png"), None);
        assert_eq!(decode("data:text/plain"), None);
        assert_eq!(decode("data:;base64,!!!!"), None);
    }
}
