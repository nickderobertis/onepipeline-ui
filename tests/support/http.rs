//! A client that speaks HTTP over a socket, for journeys that must be real.
//!
//! Hand-rolled rather than borrowed: a client library would decide for these
//! tests what a non-2xx means, when to give up on a body, and how much of a
//! stream to buffer — and every one of those is what the journeys assert. This
//! writes the request bytes and reads the response bytes, so the status, the
//! headers, the chunked framing, and the SSE frames are all the server's own.

#![allow(dead_code)] // Each test binary uses the part of the client it needs.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// How long any single read may block before the journey is declared hung.
pub const TIMEOUT: Duration = Duration::from_secs(20);

/// One complete response.
pub struct Response {
    /// The status line's code.
    pub status: u16,
    /// The body, decoded.
    pub body: String,
}

impl Response {
    /// The body as JSON. Panics with the body when it is not, because a journey
    /// that got HTML or a stack trace should say so rather than say "invalid".
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|err| panic!("{err}: the body was {:?}", self.body))
    }
}

fn connect(address: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect(address).expect("the server accepts connections");
    stream
        .set_read_timeout(Some(TIMEOUT))
        .expect("read timeout");
    stream
}

fn request(address: SocketAddr, path: &str, headers: &[(&str, &str)]) -> BufReader<TcpStream> {
    let mut stream = connect(address);
    let mut request = format!("GET {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    stream
        .write_all(request.as_bytes())
        .expect("write the request");
    stream.flush().expect("flush the request");
    BufReader::new(stream)
}

/// One complete response with its headers and its body as the bytes it came
/// as — for what is not JSON: a page, a stylesheet, a script.
pub struct Raw {
    /// The status line's code.
    pub status: u16,
    /// Every header, lower-cased name and trimmed value, in the order sent.
    pub headers: Vec<(String, String)>,
    /// The body, undecoded.
    pub body: Vec<u8>,
}

impl Raw {
    /// The value of the header `name`, or `None` when none was sent.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(sent, _)| sent == &name.to_ascii_lowercase())
            .map(|(_, value)| value.as_str())
    }
}

/// `GET path`, read to completion as bytes, headers kept.
///
/// What [`get`] is for a JSON route this is for the browser view: the body is
/// compared byte for byte against a file on disk, and the content type beside
/// it is part of what is asserted.
pub fn get_raw(address: SocketAddr, path: &str) -> Raw {
    get_raw_with(address, path, &[])
}

/// [`get_raw`], sending `headers` with the request: what a browser asks for
/// beside the path, such as the encodings it takes.
pub fn get_raw_with(address: SocketAddr, path: &str, headers: &[(&str, &str)]) -> Raw {
    let mut reader = request(address, path, headers);
    let (status, headers) = head_with_headers(&mut reader);
    let mut body = Vec::new();
    reader.read_to_end(&mut body).expect("read the body");
    let chunked = headers
        .iter()
        .any(|(name, value)| name == "transfer-encoding" && value.contains("chunked"));
    Raw {
        status,
        headers,
        body: if chunked { dechunk_bytes(&body) } else { body },
    }
}

/// The status line and every header, leaving the reader positioned at the body.
fn head_with_headers(reader: &mut BufReader<TcpStream>) -> (u16, Vec<(String, String)>) {
    let mut line = String::new();
    reader.read_line(&mut line).expect("read the status line");
    let status: u16 = line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("not an HTTP status line: {line:?}"));
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).expect("read a header");
        if header.trim().is_empty() {
            return (status, headers);
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
}

/// [`dechunk`], over bytes: a body that is not text cannot be joined as one.
fn dechunk_bytes(raw: &[u8]) -> Vec<u8> {
    let mut rest = raw;
    let mut out = Vec::new();
    while let Some(end) = rest.windows(2).position(|pair| pair == b"\r\n") {
        let Ok(size) = usize::from_str_radix(String::from_utf8_lossy(&rest[..end]).trim(), 16)
        else {
            break;
        };
        let tail = &rest[end + 2..];
        if size == 0 || tail.len() < size {
            break;
        }
        out.extend_from_slice(&tail[..size]);
        rest = tail[size..].strip_prefix(b"\r\n").unwrap_or(&[]);
    }
    out
}

/// The status line and headers, leaving the reader positioned at the body.
fn head(reader: &mut BufReader<TcpStream>) -> (u16, bool) {
    let mut line = String::new();
    reader.read_line(&mut line).expect("read the status line");
    let status: u16 = line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("not an HTTP status line: {line:?}"));
    let mut chunked = false;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).expect("read a header");
        if header.trim().is_empty() {
            return (status, chunked);
        }
        let lowered = header.to_ascii_lowercase();
        if lowered.starts_with("transfer-encoding:") && lowered.contains("chunked") {
            chunked = true;
        }
    }
}

/// `POST path` with `body`, read to completion.
///
/// The body goes as bytes under a JSON content type, which is what a browser's
/// `fetch` sends and what every verb route reads — the reply route as the
/// envelope's bytes, verbatim, and the rest as the shape each documents.
pub fn post(address: SocketAddr, path: &str, body: &str) -> Response {
    post_within(address, path, body, TIMEOUT)
}

/// [`post`], waiting up to `patience` for the answer rather than the usual
/// ceiling — for a verb whose answer is owed only once something else has
/// happened, such as a note a held turn has not taken yet.
pub fn post_within(address: SocketAddr, path: &str, body: &str, patience: Duration) -> Response {
    let mut stream = connect(address);
    stream
        .set_read_timeout(Some(patience))
        .expect("read timeout");
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .expect("write the request");
    stream.flush().expect("flush the request");
    let mut reader = BufReader::new(stream);
    let (status, chunked) = head(&mut reader);
    let mut raw = Vec::new();
    reader.read_to_end(&mut raw).expect("read the body");
    let body = String::from_utf8_lossy(&raw).into_owned();
    Response {
        status,
        body: if chunked { dechunk(&body) } else { body },
    }
}

/// `DELETE path` with `headers`, read to completion with its headers kept.
pub fn delete_raw_with(address: SocketAddr, path: &str, headers: &[(&str, &str)]) -> Raw {
    let mut stream = connect(address);
    let mut request = format!("DELETE {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    stream
        .write_all(request.as_bytes())
        .expect("write the request");
    stream.flush().expect("flush the request");
    let mut reader = BufReader::new(stream);
    let (status, headers) = head_with_headers(&mut reader);
    let mut body = Vec::new();
    reader.read_to_end(&mut body).expect("read the body");
    Raw {
        status,
        headers,
        body,
    }
}

pub fn delete(address: SocketAddr, path: &str) -> Response {
    let mut stream = connect(address);
    stream
        .set_read_timeout(Some(TIMEOUT))
        .expect("read timeout");
    let request = format!("DELETE {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .expect("write the request");
    stream.flush().expect("flush the request");
    let mut reader = BufReader::new(stream);
    let (status, chunked) = head(&mut reader);
    let mut raw = Vec::new();
    reader.read_to_end(&mut raw).expect("read the body");
    let body = String::from_utf8_lossy(&raw).into_owned();
    Response {
        status,
        body: if chunked { dechunk(&body) } else { body },
    }
}

/// `GET path`, read to completion.
///
/// The request asks the server to close when it is done, so "the whole body" is
/// everything up to end of stream — which is what a client without a
/// `Content-Length` has to do anyway, and what makes this work for both framings.
pub fn get(address: SocketAddr, path: &str) -> Response {
    get_within(address, path, TIMEOUT)
}

/// [`get`], waiting up to `patience` for the answer rather than the usual ceiling —
/// for one the server starts many processes to give.
pub fn get_within(address: SocketAddr, path: &str, patience: Duration) -> Response {
    let mut reader = request(address, path, &[]);
    reader
        .get_ref()
        .set_read_timeout(Some(patience))
        .expect("read timeout");
    let (status, chunked) = head(&mut reader);
    let mut raw = Vec::new();
    reader.read_to_end(&mut raw).expect("read the body");
    let body = String::from_utf8_lossy(&raw).into_owned();
    Response {
        status,
        body: if chunked { dechunk(&body) } else { body },
    }
}

/// `GET path` with one header whose value is the bytes given — which need not
/// be text — read to completion.
pub fn get_with_header(address: SocketAddr, path: &str, name: &str, value: &[u8]) -> Response {
    let mut stream = connect(address);
    stream
        .set_read_timeout(Some(TIMEOUT))
        .expect("read timeout");
    let mut request =
        format!("GET {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n{name}: ")
            .into_bytes();
    request.extend_from_slice(value);
    request.extend_from_slice(b"\r\n\r\n");
    stream.write_all(&request).expect("write the request");
    stream.flush().expect("flush the request");
    let mut reader = BufReader::new(stream);
    let (status, chunked) = head(&mut reader);
    let mut raw = Vec::new();
    reader.read_to_end(&mut raw).expect("read the body");
    let body = String::from_utf8_lossy(&raw).into_owned();
    Response {
        status,
        body: if chunked { dechunk(&body) } else { body },
    }
}

/// A chunked body, joined. Sizes are hex, each chunk ends with CRLF, and a zero
/// size ends the body.
fn dechunk(raw: &str) -> String {
    let mut rest = raw;
    let mut out = String::new();
    while let Some((header, tail)) = rest.split_once("\r\n") {
        let Ok(size) = usize::from_str_radix(header.trim(), 16) else {
            break;
        };
        if size == 0 || tail.len() < size {
            break;
        }
        out.push_str(&tail[..size]);
        rest = tail[size..].strip_prefix("\r\n").unwrap_or("");
    }
    out
}

/// One server-sent event, as the client sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// The `id:` line.
    pub id: String,
    /// The `event:` line.
    pub event: String,
    /// The `data:` line.
    pub data: String,
}

impl Frame {
    /// The frame's data as JSON.
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.data)
            .unwrap_or_else(|err| panic!("{err}: the frame data was {:?}", self.data))
    }
}

/// An open `text/event-stream`, read one frame at a time.
///
/// Dropping it closes the socket, which is exactly how a browser navigating away
/// ends a subscription — and what the server's own reader watches for.
pub struct Stream {
    reader: BufReader<TcpStream>,
    /// The status the stream opened with, so a journey can assert a refusal.
    pub status: u16,
    chunked: bool,
    buffered: String,
    /// When a bounded wait gives up, however much the server keeps the
    /// connection alive with comments in the meantime.
    deadline: Option<std::time::Instant>,
}

/// Open `path` as a stream, optionally resuming from a `Last-Event-ID`.
pub fn stream(address: SocketAddr, path: &str, last_event_id: Option<&str>) -> Stream {
    let headers: Vec<(&str, &str)> = last_event_id
        .map(|id| vec![("Last-Event-ID", id)])
        .unwrap_or_default();
    let mut reader = request(address, path, &headers);
    let (status, chunked) = head(&mut reader);
    Stream {
        reader,
        status,
        chunked,
        buffered: String::new(),
        deadline: None,
    }
}

impl Stream {
    /// The next frame, or `None` when the server closed the stream.
    ///
    /// Comments — the keep-alives — are skipped: they are the server proving it
    /// is there, and a client must never have to treat one as a frame.
    pub fn next_frame(&mut self) -> Option<Frame> {
        loop {
            if let Some(frame) = self.take_frame() {
                return Some(frame);
            }
            if let Some(deadline) = self.deadline {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() {
                    return None;
                }
                self.reader
                    .get_ref()
                    .set_read_timeout(Some(left))
                    .expect("read timeout");
            }
            let mut line = String::new();
            let read = match self.reader.read_line(&mut line) {
                Ok(read) => read,
                // A bounded wait that expired: the server said nothing, which is
                // an answer rather than a failure. Any other error is not.
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    // Whatever of a line arrived before the wait ran out is
                    // kept for the next read rather than dropped.
                    self.buffered.push_str(&line);
                    return None;
                }
                Err(err) => panic!("read from the stream: {err}"),
            };
            if read == 0 {
                return None;
            }
            if self.chunked {
                // A chunk header is a hex size on its own line; the payload
                // lines that follow are the ones this client cares about.
                if usize::from_str_radix(line.trim(), 16).is_ok() {
                    continue;
                }
            }
            self.buffered.push_str(&line);
        }
    }

    /// The next frame, or `None` if none arrives within `patience`.
    ///
    /// The one way to assert a frame did **not** arrive. `next_frame` blocks
    /// until the server sends something or drops the connection, so a journey
    /// about a subscriber deliberately *not* being woken has to bound the wait
    /// itself — and the bound is on the socket, so it is the server's silence
    /// being measured rather than this client's.
    ///
    /// The bound is a deadline over the whole wait, not a timeout per read: a
    /// keep-alive comment arriving inside it is not a frame and does not extend
    /// it. The stream's own read timeout is restored before returning, so a
    /// bounded wait does not leave every later read on a short fuse.
    pub fn frame_within(&mut self, patience: Duration) -> Option<Frame> {
        self.deadline = Some(std::time::Instant::now() + patience);
        let frame = self.next_frame();
        self.deadline = None;
        self.reader
            .get_ref()
            .set_read_timeout(Some(TIMEOUT))
            .expect("read timeout");
        frame
    }

    /// The next `count` frames, which is what a journey asserts on.
    pub fn frames(&mut self, count: usize) -> Vec<Frame> {
        (0..count)
            .map(|_| self.next_frame().expect("the stream stayed open"))
            .collect()
    }

    fn take_frame(&mut self) -> Option<Frame> {
        take_frame(&mut self.buffered)
    }
}

/// The first whole frame `buffered` holds, taken off its front; comments are
/// dropped on the way.
fn take_frame(buffered: &mut String) -> Option<Frame> {
    loop {
        let end = buffered.find("\n\n")?;
        let block: String = buffered.drain(..end + 2).collect();
        let field = |name: &str| {
            block
                .lines()
                .find_map(|line| line.strip_prefix(name))
                .map(|value| value.trim().to_owned())
        };
        // A block with no `data:` is a comment: a keep-alive, not a frame.
        let Some(data) = field("data:") else {
            continue;
        };
        return Some(Frame {
            id: field("id:").unwrap_or_default(),
            event: field("event:").unwrap_or_default(),
            data,
        });
    }
}

/// An open `text/event-stream` the request asked to be served gzip-encoded,
/// read one frame at a time by decoding each chunk as it arrives.
///
/// A frame read from this is one the server's encoder had already flushed:
/// nothing here waits for the body to end, so a frame the encoder held back
/// is a frame that does not arrive.
pub struct GzipStream {
    reader: BufReader<TcpStream>,
    /// The status the stream opened with.
    pub status: u16,
    /// Every header, lower-cased name and trimmed value, in the order sent.
    pub headers: Vec<(String, String)>,
    decoder: flate2::write::GzDecoder<Vec<u8>>,
    decoded: String,
    /// Part of a chunk-size line a bounded wait ran out in the middle of.
    partial: String,
    /// How many encoded body bytes have arrived: what crossed the wire.
    pub wire: usize,
}

/// Open `path` as a stream, asking for it gzip-encoded.
pub fn gzip_stream(address: SocketAddr, path: &str) -> GzipStream {
    let mut reader = request(address, path, &[("Accept-Encoding", "gzip")]);
    let (status, headers) = head_with_headers(&mut reader);
    GzipStream {
        reader,
        status,
        headers,
        decoder: flate2::write::GzDecoder::new(Vec::new()),
        decoded: String::new(),
        partial: String::new(),
        wire: 0,
    }
}

impl GzipStream {
    /// The value of the header `name`, or `None` when none was sent.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(sent, _)| sent == &name.to_ascii_lowercase())
            .map(|(_, value)| value.as_str())
    }

    /// The next frame, or `None` if none decodes within `patience` or the
    /// stream ended.
    pub fn frame_within(&mut self, patience: Duration) -> Option<Frame> {
        let deadline = std::time::Instant::now() + patience;
        let frame = loop {
            if let Some(frame) = take_frame(&mut self.decoded) {
                break Some(frame);
            }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break None;
            }
            self.reader
                .get_ref()
                .set_read_timeout(Some(left))
                .expect("read timeout");
            let mut line = std::mem::take(&mut self.partial);
            match self.reader.read_line(&mut line) {
                Ok(0) => break None,
                Ok(_) => {}
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    self.partial = line;
                    break None;
                }
                Err(err) => panic!("read from the stream: {err}"),
            }
            let size = usize::from_str_radix(line.trim(), 16)
                .unwrap_or_else(|_| panic!("not a chunk size: {line:?}"));
            if size == 0 {
                break None;
            }
            // The chunk itself is read whole: the server writes it at once.
            self.reader
                .get_ref()
                .set_read_timeout(Some(TIMEOUT))
                .expect("read timeout");
            let mut chunk = vec![0; size + 2];
            self.reader
                .read_exact(&mut chunk)
                .expect("read a whole chunk");
            self.wire += size;
            self.decoder
                .write_all(&chunk[..size])
                .expect("the chunk decodes as gzip");
            self.decoder.flush().expect("flush the decoder");
            let out = std::mem::take(self.decoder.get_mut());
            self.decoded
                .push_str(std::str::from_utf8(&out).expect("the stream is UTF-8"));
        };
        self.reader
            .get_ref()
            .set_read_timeout(Some(TIMEOUT))
            .expect("read timeout");
        frame
    }
}
