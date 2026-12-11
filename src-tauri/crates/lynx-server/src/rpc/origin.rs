use url::Url;

const BAD_ORIGIN: &str =
    "Choose a direct HTTPS or SSH Git origin, without a password, token, query, or fragment.";

fn simple_path(value: &str) -> bool {
    value.bytes().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-' | b'+' | b'~')
    }) && value.split('/').any(|part| !part.is_empty())
        && value.split('/').all(|part| !matches!(part, "." | ".."))
}

fn simple_user(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn simple_host(value: &str) -> bool {
    if let Some(ip) = value.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return ip.parse::<std::net::Ipv6Addr>().is_ok();
    }
    !value.starts_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        && value.bytes().any(|byte| byte.is_ascii_alphanumeric())
}

pub fn validate_origin(value: &str) -> Result<&str, String> {
    let invalid = || BAD_ORIGIN.to_owned();
    if value.len() > 2048
        || value.is_empty()
        || value.bytes().any(|ch| !ch.is_ascii_graphic())
        || value.contains(['\\', '%', '?', '#'])
    {
        return Err(invalid());
    }
    if value.starts_with("https://") || value.starts_with("ssh://") {
        let url = Url::parse(value).map_err(|_| invalid())?;
        let rest = value
            .split_once("://")
            .map(|(_, rest)| rest)
            .ok_or_else(invalid)?;
        let (authority, raw_path) = rest.split_once('/').ok_or_else(invalid)?;
        let host = url.host_str().ok_or_else(invalid)?;
        let (user, host_port) = match authority.split_once('@') {
            Some((user, rest)) => (Some(user), rest),
            None => (None, authority),
        };
        if authority.contains('@') && (url.scheme() != "ssh" || !user.is_some_and(simple_user))
            || url.password().is_some()
            || !simple_host(host)
            || host_port.is_empty()
            || host_port.starts_with('-')
            || host_port.ends_with(':')
            || url.port() == Some(0)
            || !simple_path(raw_path)
        {
            return Err(invalid());
        }
        return Ok(value);
    }

    // OpenSSH's common scp-style spelling, retained verbatim so relative paths
    // on self-hosted Git origins keep their meaning.
    let (destination, path) = value.split_once(':').ok_or_else(invalid)?;
    let (user, host) = destination.split_once('@').ok_or_else(invalid)?;
    if !simple_user(user) || !simple_host(host) || !simple_path(path) {
        return Err(invalid());
    }
    Ok(value)
}
