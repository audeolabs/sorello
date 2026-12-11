//! HTTPS addresses: the pin's source, the files under it, and where a redirect leads. Only what the download needs:
//! an absolute `https://` address, and resolving a `Location` against the address it came from (RFC 3986 §5.2).

/// An absolute HTTPS address with a host, no user or password and no fragment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Address {
    /// `host` or `host:port`, as written.
    authority: String,
    /// The path, starting with `/`, and the query if there is one.
    path_and_query: String,
}

impl Address {
    /// `text` if it is such an address. A fragment is refused here; [`Address::resolve`] drops one instead.
    pub(crate) fn parse(text: &str) -> Option<Address> {
        if text.contains('#') {
            return None;
        }
        Self::parse_lenient(text)
    }

    fn parse_lenient(text: &str) -> Option<Address> {
        if text.bytes().any(|b| b <= b' ' || b == 0x7f || b == b'\\') {
            return None;
        }
        let (scheme, rest) = text.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        let rest = rest.split('#').next().unwrap_or_default();
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(end);
        if !valid_authority(authority) {
            return None;
        }
        let path_and_query = match tail.chars().next() {
            Some('/') => tail.to_owned(),
            _ => format!("/{tail}"),
        };
        Some(Address {
            authority: authority.to_owned(),
            path_and_query: normalise(&path_and_query),
        })
    }

    /// Whether the address has a query.
    pub(crate) fn has_query(&self) -> bool {
        self.path_and_query.contains('?')
    }

    /// The address with `/<relative>` after its path. `relative` is a checked pin path (no query, no dot segments).
    pub(crate) fn join(&self, relative: &str) -> Address {
        let base = self.path_and_query.trim_end_matches('/');
        Address {
            authority: self.authority.clone(),
            path_and_query: format!("{base}/{relative}"),
        }
    }

    /// Where `location`, a redirect's `Location`, leads from this address; `None` when it leads nowhere a request
    /// may go: it is empty or malformed, or names a scheme other than HTTPS.
    pub(crate) fn resolve(&self, location: &str) -> Option<Address> {
        let location = location.trim();
        if location.is_empty() {
            return None;
        }
        if has_scheme(location) {
            return Self::parse_lenient(location);
        }
        if let Some(rest) = location.strip_prefix("//") {
            return Self::parse_lenient(&format!("https://{rest}"));
        }
        let location = location.split('#').next().unwrap_or_default();
        if location.is_empty() {
            return Some(self.clone());
        }
        if location
            .bytes()
            .any(|b| b <= b' ' || b == 0x7f || b == b'\\')
        {
            return None;
        }
        let path = self.path_and_query.split('?').next().unwrap_or("/");
        let joined = if location.starts_with('/') {
            location.to_owned()
        } else if location.starts_with('?') {
            format!("{path}{location}")
        } else {
            let directory = &path[..path.rfind('/').map_or(0, |i| i + 1)];
            format!("{directory}{location}")
        };
        Some(Address {
            authority: self.authority.clone(),
            path_and_query: normalise(&joined),
        })
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "https://{}{}", self.authority, self.path_and_query)
    }
}

/// A scheme is letters, digits, `+`, `-` and `.` after a letter, then `:`, before any `/`, `?` or `#`.
fn has_scheme(text: &str) -> bool {
    let Some(colon) = text.find(':') else {
        return false;
    };
    let scheme = &text[..colon];
    let mut bytes = scheme.bytes();
    matches!(bytes.next(), Some(b) if b.is_ascii_alphabetic())
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

/// A host, optionally `:port`: no user or password, no empty host, a port of digits.
fn valid_authority(authority: &str) -> bool {
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let Some(close) = rest.find(']') else {
            return false;
        };
        let after = &rest[close + 1..];
        (
            &rest[..close],
            after
                .strip_prefix(':')
                .or(Some(after).filter(|a| a.is_empty())),
        )
    } else {
        match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    let port_ok = match port {
        None => !authority.starts_with('[') || authority.ends_with(']'),
        Some("") => authority.starts_with('[') && authority.ends_with(']'),
        Some(port) => port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()),
    };
    !host.is_empty() && port_ok
}

/// Removes `.` and `..` segments from the path (RFC 3986 §5.2.4), keeping the query as it is.
fn normalise(path_and_query: &str) -> String {
    let (path, query) = match path_and_query.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (path_and_query, None),
    };
    let mut segments: Vec<&str> = Vec::new();
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    for (i, segment) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        match *segment {
            "." => {
                if last {
                    segments.push("");
                }
            }
            ".." => {
                segments.pop();
                if last {
                    segments.push("");
                }
            }
            other => segments.push(other),
        }
    }
    let mut out = format!("/{}", segments.join("/"));
    if let Some(query) = query {
        out.push('?');
        out.push_str(query);
    }
    out
}
