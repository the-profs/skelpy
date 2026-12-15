//! What the address of a model or a service is, read as the URL standard of WHATWG reads an address of the web, as
//! browsers and the TypeScript build do: its scheme, its host, and whether it holds a user, a query, or a fragment.

/// An address of the web, as far as a secret's address is checked.
#[derive(Debug, PartialEq, Eq)]
pub struct Url {
    /// The scheme, in small letters, `https`.
    pub scheme: String,
    /// The host as the standard writes it: a name in small letters, an address of IPv4, or one of IPv6 in brackets.
    pub hostname: String,
    /// Whether it holds a user or a password.
    pub credentials: bool,
    /// Whether it holds a query or a fragment that is not empty.
    pub query_or_fragment: bool,
}

const SPECIAL: &[&str] = &["http", "https", "ws", "wss", "ftp", "file"];

/// The address, or none when it is not one: a scheme of the web that is not followed by a host, or a host with a
/// character a host does not hold, or a port that is not one.
#[must_use]
pub fn parse(address: &str) -> Option<Url> {
    // The standard takes away the space and the control characters at both ends, and every tab and line break.
    let text: String =
        address.trim_matches(|c: char| c <= ' ').chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    let colon = text.find(':')?;
    let scheme = &text[..colon];
    let valid = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !valid {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    let rest = &text[colon + 1..];
    if !SPECIAL.contains(&scheme.as_str()) || scheme == "file" {
        // Only the addresses of the web are asked of; any other is no host to reach.
        return Some(Url { scheme, hostname: String::new(), credentials: false, query_or_fragment: false });
    }
    // A scheme of the web is followed by its authority, after any number of slashes, either way.
    let rest = rest.trim_start_matches(['/', '\\']);
    let end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    let (authority, after) = rest.split_at(end);
    let (userinfo, hostport) = match authority.rfind('@') {
        Some(at) => (Some(&authority[..at]), &authority[at + 1..]),
        None => (None, authority),
    };
    let (host, port) = split_port(hostport)?;
    if host.is_empty() {
        return None;
    }
    if let Some(port) = port
        && !port.is_empty()
        && (!port.bytes().all(|b| b.is_ascii_digit()) || port.parse::<u32>().map_or(true, |n| n > 65_535))
    {
        return None;
    }
    let hostname = host_of(host)?;
    let credentials = userinfo.is_some_and(|info| !info.is_empty());
    let query = after.find('?').map(|at| &after[at + 1..]);
    let fragment = after.find('#').map(|at| &after[at + 1..]);
    let query = query.map(|q| q.split('#').next().unwrap_or(""));
    let query_or_fragment = query.is_some_and(|q| !q.is_empty()) || fragment.is_some_and(|f| !f.is_empty());
    Some(Url { scheme, hostname, credentials, query_or_fragment })
}

// The host and the port of an authority: a host of IPv6 is in brackets, and a colon in them is not the port's.
fn split_port(hostport: &str) -> Option<(&str, Option<&str>)> {
    if hostport.starts_with('[') {
        let close = hostport.find(']')?;
        let rest = &hostport[close + 1..];
        return match rest.strip_prefix(':') {
            Some(port) => Some((&hostport[..=close], Some(port))),
            None if rest.is_empty() => Some((hostport, None)),
            None => None,
        };
    }
    Some(match hostport.rfind(':') {
        Some(at) => (&hostport[..at], Some(&hostport[at + 1..])),
        None => (hostport, None),
    })
}

// A host as the standard writes it, or none when it holds a character a host does not.
fn host_of(host: &str) -> Option<String> {
    if host.starts_with('[') {
        let inner = &host[1..host.len() - 1];
        let valid = !inner.is_empty() && inner.chars().all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'));
        return valid.then(|| canonical_ipv6(inner)).flatten();
    }
    let decoded = percent_decoded(host)?;
    let lower = decoded.to_lowercase();
    // The characters a host never holds.
    let forbidden = |c: char| {
        c <= ' ' || matches!(c, '#' | '%' | '/' | ':' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|' | '\u{7f}')
    };
    if lower.is_empty() || lower.chars().any(forbidden) {
        return None;
    }
    // A host that ends in a number is an address of IPv4, written as the standard writes one.
    let last = lower.trim_end_matches('.').rsplit('.').next().unwrap_or("");
    if !last.is_empty() && (last.bytes().all(|b| b.is_ascii_digit()) || last.starts_with("0x")) {
        return ipv4(&lower);
    }
    Some(lower)
}

fn percent_decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(text.get(i + 1..i + 3).unwrap_or(""), 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

// An address of IPv4, its parts in decimal, octal, or hex, as the standard reads one.
fn ipv4(host: &str) -> Option<String> {
    let mut parts: Vec<&str> = host.split('.').collect();
    if parts.last() == Some(&"") && parts.len() > 1 {
        parts.pop();
    }
    if parts.len() > 4 {
        return None;
    }
    let numbers = parts
        .iter()
        .map(|part| {
            let (digits, radix) = if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
                (hex, 16)
            } else if part.len() > 1 && part.starts_with('0') {
                (&part[1..], 8)
            } else {
                (*part, 10)
            };
            if digits.is_empty() { Some(0) } else { u64::from_str_radix(digits, radix).ok() }
        })
        .collect::<Option<Vec<u64>>>()?;
    let (last, first) = numbers.split_last()?;
    if first.iter().any(|n| *n > 255) || *last >= 256u64.pow(u32::try_from(5 - numbers.len()).ok()?) {
        return None;
    }
    let mut value = *last;
    for (at, n) in first.iter().enumerate() {
        value += n << (8 * (3 - at));
    }
    Some(format!("{}.{}.{}.{}", value >> 24, (value >> 16) & 255, (value >> 8) & 255, value & 255))
}

// An address of IPv6 as the standard writes it: in brackets, each part in small hex without its leading zeros, and the
// longest run of two zero parts or more written `::`.
fn canonical_ipv6(text: &str) -> Option<String> {
    let mut parts: Vec<u16> = Vec::new();
    let (head, tail) = match text.find("::") {
        Some(at) => (&text[..at], Some(&text[at + 2..])),
        None => (text, None),
    };
    let read = |side: &str| -> Option<Vec<u16>> {
        if side.is_empty() {
            return Some(Vec::new());
        }
        side.split(':').map(|part| u16::from_str_radix(part, 16).ok().filter(|_| part.len() <= 4)).collect()
    };
    let first = read(head)?;
    match tail {
        Some(tail) => {
            let last = read(tail)?;
            if first.len() + last.len() > 7 {
                return None;
            }
            parts.extend(&first);
            parts.extend(std::iter::repeat_n(0, 8 - first.len() - last.len()));
            parts.extend(&last);
        }
        None if first.len() == 8 => parts = first,
        None => return None,
    }
    // The longest run of zeros, of two parts or more, the first of the longest.
    let (mut best, mut best_len, mut at) = (None, 1, 0);
    while at < 8 {
        if parts[at] == 0 {
            let start = at;
            while at < 8 && parts[at] == 0 {
                at += 1;
            }
            if at - start > best_len {
                best = Some(start);
                best_len = at - start;
            }
        } else {
            at += 1;
        }
    }
    let hex = |range: &[u16]| range.iter().map(|part| format!("{part:x}")).collect::<Vec<_>>().join(":");
    Some(match best {
        Some(start) => format!("[{}::{}]", hex(&parts[..start]), hex(&parts[start + best_len..])),
        None => format!("[{}]", hex(&parts)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(address: &str) -> Option<String> {
        parse(address).map(|url| url.hostname)
    }

    #[test]
    fn an_address_is_read_as_a_browser_reads_it() {
        assert_eq!(host("https://API.example.com/v1"), Some("api.example.com".into()));
        assert_eq!(host("http://localhost:8080/x"), Some("localhost".into()));
        assert_eq!(host("http://[0:0::1]:9/"), Some("[::1]".into()));
        assert_eq!(host("http://0x7f.1/"), Some("127.0.0.1".into()));
        assert_eq!(host("https:example.com"), Some("example.com".into()));
        assert_eq!(parse("https://"), None);
        assert_eq!(parse("https://a b.com"), None);
        assert_eq!(parse("https://x.com:99999"), None);
        assert_eq!(parse("crm.example.com"), None);
        assert!(parse("https://u:p@x.com").unwrap().credentials);
        assert!(parse("https://x.com/a?b=1").unwrap().query_or_fragment);
        assert!(!parse("https://x.com/a?#").unwrap().query_or_fragment);
    }
}
