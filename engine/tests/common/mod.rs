//! A tiny programmable HTTP/1.1 server for integration tests. Every request
//! is logged with its headers, so tests can check exactly what each
//! destination received (cookies, Authorization, If-Range, ...).
#![allow(dead_code)]

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct Req {
    pub method: String,
    /// Path and query, e.g. `/blob?sig=1`.
    pub target: String,
    /// The Host header as sent (tells `localhost:p` from `127.0.0.1:p`).
    pub host: String,
    /// Lower-case header names.
    pub headers: HashMap<String, String>,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("")
    }
    pub fn query(&self) -> &str {
        self.target.split_once('?').map(|x| x.1).unwrap_or("")
    }
    /// Requested `(start, end_inclusive)`.
    pub fn range(&self) -> Option<(u64, u64)> {
        let v = self.header("range")?.strip_prefix("bytes=")?;
        let (a, b) = v.split_once('-')?;
        Some((a.parse().ok()?, b.parse().ok()?))
    }
}

pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Send the body slowly, in pieces of this size with this delay.
    pub pace: Option<(usize, Duration)>,
}

impl Resp {
    pub fn new(status: u16) -> Resp {
        Resp {
            status,
            headers: vec![],
            body: vec![],
            pace: None,
        }
    }
    pub fn header(mut self, k: &str, v: impl Into<String>) -> Resp {
        self.headers.push((k.into(), v.into()));
        self
    }
    pub fn redirect(to: impl Into<String>) -> Resp {
        Resp::new(302).header("Location", to)
    }
    pub fn paced(mut self, piece: usize, delay: Duration) -> Resp {
        self.pace = Some((piece, delay));
        self
    }
}

pub type Handler = Arc<dyn Fn(&Req) -> Resp + Send + Sync>;

pub struct Server {
    pub port: u16,
    pub log: Arc<Mutex<Vec<Req>>>,
}

impl Server {
    pub fn url(&self, target: &str) -> String {
        format!("http://127.0.0.1:{}{target}", self.port)
    }
    /// Same server under another host name: a different site for cookie
    /// and credential rules.
    pub fn other_host_url(&self, target: &str) -> String {
        format!("http://localhost:{}{target}", self.port)
    }
    pub fn requests(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }
}

pub fn serve(handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Arc::new(Mutex::new(vec![]));
    let handler: Handler = Arc::new(handler);
    let l = log.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (h, l) = (handler.clone(), l.clone());
            thread::spawn(move || {
                let _ = connection(stream, h, l);
            });
        }
    });
    Server { port, log }
}

fn connection(
    stream: TcpStream,
    handler: Handler,
    log: Arc<Mutex<Vec<Req>>>,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut out = stream;
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let host = headers.get("host").cloned().unwrap_or_default();
    let req = Req {
        method,
        target,
        host,
        headers,
    };
    log.lock().unwrap().push(req.clone());
    let resp = handler(&req);
    let reason = match resp.status {
        200 => "OK",
        206 => "Partial Content",
        302 => "Found",
        403 => "Forbidden",
        416 => "Range Not Satisfiable",
        _ => "Status",
    };
    let mut head = format!("HTTP/1.1 {} {reason}\r\n", resp.status);
    for (k, v) in &resp.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        resp.body.len()
    ));
    out.write_all(head.as_bytes())?;
    if req.method == "HEAD" {
        return Ok(());
    }
    match resp.pace {
        Some((piece, delay)) => {
            for c in resp.body.chunks(piece.max(1)) {
                out.write_all(c)?;
                out.flush()?;
                thread::sleep(delay);
            }
        }
        None => out.write_all(&resp.body)?,
    }
    out.flush()
}

/// Position-dependent bytes: data written at the wrong offset is detected.
/// `seed` makes different "files" with the same length.
pub fn pattern(seed: u64, len: usize) -> Vec<u8> {
    (0..len as u64)
        .map(|i| ((i.wrapping_mul(7) + i / 251 + seed.wrapping_mul(131)) % 251) as u8)
        .collect()
}

pub fn sha256(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Serve `data` with range support and a strong ETag, honouring If-Range
/// (a non-matching If-Range gets the whole file with 200, per RFC 9110).
pub fn ranged(req: &Req, data: &[u8], etag: &str) -> Resp {
    ranged_with(req, data, &[("ETag", etag)], etag)
}

/// Like [`ranged`] with any validator headers; `if_range` is the value an
/// If-Range must equal for a partial response.
pub fn ranged_with(req: &Req, data: &[u8], validators: &[(&str, &str)], if_range: &str) -> Resp {
    let full = |r: Resp| Resp {
        body: data.to_vec(),
        ..r
    };
    let mut base = Resp::new(200).header("Accept-Ranges", "bytes");
    for (k, v) in validators {
        base = base.header(k, *v);
    }
    let Some((a, b)) = req.range() else {
        return full(base);
    };
    if req.header("if-range").is_some_and(|v| v != if_range) {
        return full(base);
    }
    let n = data.len() as u64;
    if a >= n || b < a {
        return Resp::new(416).header("Content-Range", format!("bytes */{n}"));
    }
    let b = b.min(n - 1);
    let mut headers: Vec<(String, String)> = validators
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    headers.push(("Content-Range".into(), format!("bytes {a}-{b}/{n}")));
    Resp {
        status: 206,
        headers,
        body: data[a as usize..=b as usize].to_vec(),
        pace: None,
    }
}
