//! One fresh, direct TLS connection per request. No ambient proxy, credentials,
//! cookie jar, redirects or connection reuse. No application data in log messages.
use super::*;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Instant, SystemTime},
};
use url::{Host, Url};

impl Request {
    pub fn url(&self) -> Result<Url> {
        let raw = &self.endpoint;
        if raw.len() > 2048
            || !raw.starts_with("https://")
            || raw.contains(['?', '#', '\\', '@'])
            || raw.chars().any(|c| c.is_whitespace() || c.is_control())
            || self.query.len() > 64
            || !(60..=86400).contains(&self.interval_seconds)
        {
            return Err(Error::Destination);
        }
        let mut url = Url::parse(raw).map_err(|_| Error::Destination)?;
        let Some(Host::Domain(host)) = url.host() else {
            return Err(Error::Destination);
        };
        if url.scheme() != "https"
            || url.port_or_known_default() != Some(443)
            || host.len() > 253
            || !host.contains('.')
            || host.split('.').any(|s| {
                s.is_empty()
                    || s.len() > 63
                    || s.starts_with('-')
                    || s.ends_with('-')
                    || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
            || [
                "localhost",
                "local",
                "internal",
                "lan",
                "home",
                "arpa",
                "onion",
                "invalid",
                "test",
                "example",
                "corp",
            ]
            .iter()
            .any(|t| host.rsplit('.').next() == Some(*t))
            || (self.weather && (host != "api.open-meteo.com" || url.path() != "/v1/forecast"))
        {
            return Err(Error::Destination);
        }
        let mut names = std::collections::BTreeSet::new();
        for (k, v) in &self.query {
            if k.is_empty()
                || k.len() + v.len() > 2048
                || k.contains('%')
                || fields::sensitive(k)
                || !names.insert(k)
                || k.chars().chain(v.chars()).any(char::is_control)
                || v.to_ascii_lowercase().starts_with("bearer ")
            {
                return Err(Error::Destination);
            }
            url.query_pairs_mut().append_pair(k, v);
        }
        if url.as_str().len() > 2048 {
            return Err(Error::Destination);
        }
        Ok(url)
    }
    pub fn host(&self) -> Result<String> {
        Ok(self.url()?.host_str().ok_or(Error::Destination)?.to_owned())
    }
}

// Conservative exclusions for special-use, transition and documentation blocks.
// Only native global unicast IPv6 is eligible, excluding all mapped addresses.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !matches!(a, 0 | 10 | 127 | 224..=255)
                && !matches!(
                    (a, b),
                    (100, 64..=127) | (169, 254) | (172, 16..=31) | (192, 168) | (198, 18..=19)
                )
                && !matches!(
                    (a, b, c),
                    (192, 0, 0 | 2) | (192, 88, 99) | (198, 51, 100) | (203, 0, 113)
                )
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&a)
                && a != 0x2002
                && !matches!((a, b), (0x2001, 0..=0x1ff | 0xdb8) | (0x3fff, 0..=0xff))
        }
    }
}
fn approved_address(answers: impl Iterator<Item = SocketAddr>) -> Result<SocketAddr> {
    let mut first = None;
    for addr in answers {
        if addr.port() != 443 || !public(addr.ip()) {
            return Err(Error::Destination);
        }
        if first.is_none() || (addr.is_ipv4() && first.is_some_and(|v: SocketAddr| v.is_ipv6())) {
            first = Some(addr)
        }
    }
    first.ok_or(Error::Offline)
}

pub trait ApiTransport: Send + Sync {
    fn publication(
        &self,
        source: &store::Source,
        cancel: &AtomicBool,
    ) -> Result<fields::Publication> {
        self.fetch(&source.request, cancel)?
            .extract(source, SystemTime::now())
    }
    fn fetch(&self, request: &Request, cancel: &AtomicBool) -> Result<Document>;
}
pub struct Https {
    pub dir: std::path::PathBuf,
    pub live: Option<store::Source>,
}
struct Socket<'a> {
    tcp: TcpStream,
    deadline: Instant,
    cancel: &'a AtomicBool,
}
impl Socket<'_> {
    fn remaining(&self) -> io::Result<Duration> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or(io::ErrorKind::TimedOut.into())
    }
}
impl Read for Socket<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.tcp.set_read_timeout(Some(self.remaining()?))?;
        self.tcp.read(buf)
    }
}
impl Write for Socket<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.tcp.set_write_timeout(Some(self.remaining()?))?;
        self.tcp.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Self::Timeout,
            _ => Self::Offline,
        }
    }
}

impl ApiTransport for Https {
    fn publication(
        &self,
        source: &store::Source,
        cancel: &AtomicBool,
    ) -> Result<fields::Publication> {
        // Pin approval and pacing to the exact revision this job was given.
        let live = Self {
            dir: self.dir.clone(),
            live: Some(source.clone()),
        };
        live.fetch(&source.request, cancel)?
            .extract(source, SystemTime::now())
    }

    fn fetch(&self, request: &Request, cancel: &AtomicBool) -> Result<Document> {
        if cfg!(test) || crate::sdk::hardware_disabled() || std::env::var_os("CI").is_some() {
            return Err(Error::Disabled);
        }
        if self
            .live
            .as_ref()
            .is_some_and(|source| source.request != *request)
        {
            return Err(Error::Disabled);
        }
        let host = request.host()?;
        let now = || {
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        };
        store::pace(&self.dir, &host, self.live.as_ref(), now(), None)?;
        let result = send(request, cancel);
        if let Err(Error::Http(429, delay)) = result {
            let interval = Duration::from_secs(request.interval_seconds);
            store::pace(
                &self.dir,
                &host,
                self.live.as_ref(),
                now(),
                Some(delay.unwrap_or_default().max(interval)),
            )?;
        }
        result
    }
}

fn send(request: &Request, cancel: &AtomicBool) -> Result<Document> {
    let deadline = Instant::now() + DEADLINE;
    let url = request.url()?;
    let host = url.host_str().ok_or(Error::Destination)?;
    // The worker permit remains held during OS DNS. A late result cannot
    // start a connection, even when the resolver itself cannot be interrupted.
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    let address = approved_address((host, 443).to_socket_addrs()?)?;
    let timeout = deadline
        .checked_duration_since(Instant::now())
        .ok_or(Error::Timeout)?
        .min(Duration::from_secs(3));
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    let tcp = TcpStream::connect_timeout(&address, timeout)?;
    let socket = Socket {
        tcp,
        deadline,
        cancel,
    };
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| Error::Offline)?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let server = host.to_owned().try_into().map_err(|_| Error::Destination)?;
    let tls =
        rustls::ClientConnection::new(Arc::new(config), server).map_err(|_| Error::Offline)?;
    let mut stream = rustls::StreamOwned::new(tls, socket);
    let target = &url[url::Position::BeforePath..];
    write!(
        stream,
        "GET {target} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Underglow/0.1\r\nAccept: application/json\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
    )?;
    stream.flush()?;
    response(stream, SystemTime::now())
}

fn retry_after(s: &str, now: SystemTime) -> Option<Duration> {
    if let Ok(n) = s.parse::<u64>() {
        return Some(Duration::from_secs(n));
    }
    Some(
        httpdate::parse_http_date(s)
            .ok()?
            .duration_since(now)
            .unwrap_or_default(),
    )
}

fn response(stream: impl Read, now: SystemTime) -> Result<Document> {
    let mut input = BufReader::new(stream.take((BODY_LIMIT + 65536) as u64));
    let mut head = vec![];
    loop {
        let n = input
            .by_ref()
            .take(16385 - head.len() as u64)
            .read_until(b'\n', &mut head)?;
        if n == 0 || head.len() > 16384 {
            return Err(Error::Response);
        }
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Response::new(&mut headers);
    if !parsed
        .parse(&head)
        .map_err(|_| Error::Response)?
        .is_complete()
    {
        return Err(Error::Response);
    }
    let header = |name: &str| -> Result<Option<&str>> {
        let mut values = parsed
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case(name));
        let value = values
            .next()
            .map(|h| {
                std::str::from_utf8(h.value)
                    .map(str::trim)
                    .map_err(|_| Error::Response)
            })
            .transpose()?;
        if values.next().is_some() {
            return Err(Error::Response);
        }
        Ok(value)
    };
    let code = parsed.code.ok_or(Error::Response)?;
    if code != 200 {
        return Err(Error::Http(
            code,
            header("Retry-After")?.and_then(|s| retry_after(s, now)),
        ));
    }
    let mime = header("Content-Type")?
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if !(mime == "application/json"
        || (mime.starts_with("application/") && mime.ends_with("+json")))
        || header("Content-Encoding")?.is_some_and(|s| !s.eq_ignore_ascii_case("identity"))
    {
        return Err(Error::Response);
    }
    let length = header("Content-Length")?
        .map(|s| s.parse::<usize>().map_err(|_| Error::Response))
        .transpose()?;
    let mut body = vec![];
    if let Some(encoding) = header("Transfer-Encoding")? {
        if length.is_some() || !encoding.eq_ignore_ascii_case("chunked") {
            return Err(Error::Response);
        }
        loop {
            let mut line = vec![];
            input.by_ref().take(1024).read_until(b'\n', &mut line)?;
            let httparse::Status::Complete((_, size)) =
                httparse::parse_chunk_size(&line).map_err(|_| Error::Response)?
            else {
                return Err(Error::Response);
            };
            if size > (BODY_LIMIT - body.len()) as u64 {
                return Err(Error::Response);
            }
            let begin = body.len();
            body.resize(begin + size as usize, 0);
            input.read_exact(&mut body[begin..])?;
            let mut end = [0; 2];
            input.read_exact(&mut end)?;
            if end != *b"\r\n" {
                return Err(Error::Response);
            }
            if size == 0 {
                break;
            }
        }
    } else if let Some(size) = length {
        if size > BODY_LIMIT {
            return Err(Error::Response);
        }
        body.resize(size, 0);
        input.read_exact(&mut body)?;
    } else {
        input.take(BODY_LIMIT as u64 + 1).read_to_end(&mut body)?;
        if body.len() > BODY_LIMIT {
            return Err(Error::Response);
        }
    }
    Document::parse(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_ambiguous_and_credential_bearing_destinations() {
        let mut req = super::super::tests::draft().request;
        let canonical = req.endpoint.clone();
        for url in [
            "http://example.org",
            "https://example.org:80",
            "https://example.org?q=1",
            "https://user:secret@example.org",
            "https://@example.org",
            "https://example.org/#x",
            "https://example.org\\@localhost",
            "https://127.0.0.1",
            "https://0x7f000001",
            "https://[::1]",
            "https://[::ffff:127.0.0.1]",
            "https://localhost.",
            "https://gateway.local",
            "https://metadata.google.internal",
            "https://host",
            "https://invalid..org",
        ] {
            req.endpoint = url.into();
            assert!(req.url().is_err(), "{url}");
        }
        req.endpoint = canonical;
        for k in [
            "X-API-Key",
            "access_token",
            "password",
            "auth",
            "key",
            "sig",
            "AP%49Key",
        ] {
            req.query = vec![(k.into(), "canary".into())];
            assert_eq!(
                req.url().unwrap_err().to_string(),
                Error::Destination.to_string()
            );
        }
        req.query = vec![("literal".into(), "a b&c=1#d".into())];
        assert_eq!(
            req.url().unwrap().as_str(),
            "https://example.org/readings?literal=a+b%26c%3D1%23d"
        );
    }

    #[test]
    fn reject_entire_resolution_if_any_answer_is_special() {
        let ok: SocketAddr = "1.1.1.1:443".parse().unwrap();
        assert_eq!(approved_address([ok].into_iter()), Ok(ok));
        for ip in [
            "0.0.0.0",
            "127.1.1.1",
            "169.254.169.254",
            "10.0.0.1",
            "172.31.1.1",
            "192.168.1.1",
            "100.64.0.1",
            "192.0.2.1",
            "198.18.0.1",
            "198.51.100.10",
            "203.0.113.1",
            "224.1.1.1",
            "255.255.255.255",
            "::1",
            "fe80::1",
            "fc00::12",
            "::ffff:1.1.1.1",
            "64:ff9b::1",
            "2001:db8::1",
            "2002::1",
            "3fff::1",
        ] {
            let addr = SocketAddr::new(ip.parse().unwrap(), 443);
            assert_eq!(
                approved_address([ok, addr].into_iter()),
                Err(Error::Destination)
            );
        }
        let v6 = "[2606:4700:4700::1111]:443".parse().unwrap();
        assert_eq!(approved_address([v6].into_iter()), Ok(v6));
    }

    #[test]
    fn framed_json_only_limits_all_body_modes_and_never_reflects_error_pages() {
        let parse = |data: &str| response(data.as_bytes(), SystemTime::UNIX_EPOCH);
        let ok = "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.api+json; charset=utf-8\r\n";
        assert!(parse(&format!("{ok}Content-Length: 2\r\n\r\n[]")).is_ok());
        assert!(
            parse(&format!(
                "{ok}Transfer-Encoding: chunked\r\n\r\n1\r\n[\r\n1\r\n]\r\n0\r\n\r\n"
            ))
            .is_ok()
        );
        for suffix in [
            "Content-Encoding: gzip\r\n\r\n[]",
            "Content-Length: 1\r\nContent-Length: 2\r\n\r\n[]",
            "Content-Length: 524289\r\n\r\n{}",
            "Transfer-Encoding: chunked\r\n\r\n80001\r\n",
            "Content-Length: 2\r\nTransfer-Encoding: chunked\r\n\r\n",
            "Content-Type: text/plain\r\n\r\n{}",
        ] {
            assert!(matches!(
                parse(&format!("{ok}{suffix}")),
                Err(Error::Response)
            ));
        }
        assert!(matches!(
            parse(&format!("{ok}\r\n{}[]", " ".repeat(BODY_LIMIT))),
            Err(Error::Response)
        ));
        for code in [301, 302, 307, 308, 401, 403, 404, 500, 503] {
            let Err(error) = parse(&format!(
                "HTTP/1.1 {code} Error\r\nLocation: https://private\r\n\r\nsecret"
            )) else {
                panic!()
            };
            assert_eq!(error, Error::Http(code, None));
            assert_eq!(error.to_string(), format!("HTTP {code}"));
        }
        for value in ["120", "Thu, 01 Jan 1970 00:02:00 GMT"] {
            assert!(
                matches!(parse(&format!("HTTP/1.1 429 Busy\r\nRetry-After: {value}\r\n\r\n")),Err(Error::Http(429,Some(t))) if t==Duration::from_secs(120))
            );
        }
    }
}
