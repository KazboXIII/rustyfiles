//! Outbound LocalSend v2. No HTTP listener or subnet probes. A receiver advertises
//! itself over multicast, or the user supplies its LAN address. No file metadata
//! leaves this machine until Send, over a connection pinned to that device.
use crate::identity::{Identity, fingerprint};
use anyhow::{Context, Result, bail, ensure};
use rustls::{ClientConnection, StreamOwned, pki_types::ServerName};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet}, fs::{self, File}, io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpStream, UdpSocket, Shutdown},
    path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}},
    time::{Duration, Instant},
};

const PORT: u16 = 53317;
const LIMIT: usize = 256 * 1024;
type Wire = StreamOwned<ClientConnection, TcpStream>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Phone {
    pub name: String,
    pub addr: SocketAddrV4,
    pub fingerprint: String,
}

#[derive(Default)]
pub struct Transfer {
    pub bytes: AtomicU64,
    pub total: AtomicU64,
    stopped: AtomicBool,
    current: Mutex<Option<TcpStream>>,
}

impl Transfer {
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(sock) = self.current.lock().unwrap().take() {
            let _ = sock.shutdown(Shutdown::Both);
        }
    }
    pub fn stopped(&self) -> bool { self.stopped.load(Ordering::Acquire) }
}

pub fn address(s: &str) -> Result<SocketAddrV4> {
    let s = s.trim();
    let addr = if let Ok(ip) = s.parse::<Ipv4Addr>() { SocketAddrV4::new(ip, PORT) }
        else { s.parse().context("Enter the phone's local IPv4 address")? };
    ensure!(local(addr), "Use a private LAN address, for example 192.168.1.42");
    Ok(addr)
}

fn local(addr: SocketAddrV4) -> bool {
    addr.port() >= 1024 && (addr.ip().is_private() || (cfg!(test) && addr.ip().is_loopback()))
}

fn device(data: &[u8], addr: SocketAddrV4, cert: Option<&str>) -> Result<Phone> {
    let v: Value = serde_json::from_slice(data)?;
    let name: String = v["alias"].as_str().unwrap_or("").chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(48).collect();
    ensure!(!name.trim().is_empty() && v["version"].as_str().is_some_and(|s| s.starts_with("2.") || s.starts_with("3.")), "Expected LocalSend v2");
    let fp = v["fingerprint"].as_str().unwrap_or("").to_ascii_lowercase();
    if let Some(real) = cert {
        ensure!(fp.is_empty() || fp == real, "Phone identity mismatch");
        return Ok(Phone { name, addr, fingerprint: real.into() });
    }
    ensure!(v["protocol"] == "https" && fp.len() == 64 && fp.bytes().all(|c| c.is_ascii_hexdigit()), "Invalid announcement");
    let port = u16::try_from(v["port"].as_u64().unwrap_or(PORT as u64))?;
    let addr = SocketAddrV4::new(*addr.ip(), port);
    ensure!(local(addr), "Invalid address");
    Ok(Phone { name, addr, fingerprint: fp })
}

/// Listen only while the user is finding a phone. Never connect to an
/// advertised address until the user chooses it.
pub fn listen(found: impl Fn(Phone) -> bool) -> Result<()> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, PORT))?;
    socket.join_multicast_v4(&Ipv4Addr::new(224,0,0,167), &Ipv4Addr::UNSPECIFIED)?;
    socket.set_read_timeout(Some(Duration::from_millis(400)))?;
    let start = Instant::now();
    let mut buf = [0; 4096];
    let mut seen = HashSet::new();
    while start.elapsed() < Duration::from_secs(12) && seen.len() < 16 {
        match socket.recv_from(&mut buf) {
            Ok((n, std::net::SocketAddr::V4(addr))) => {
                if let Ok(p) = device(&buf[..n], addr, None)
                    && seen.insert(p.fingerprint.clone()) && !found(p) { break; }
            }
            Err(e) if !matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => return Err(e.into()),
            _ => {}
        }
    }
    Ok(())
}

pub struct Sender {
    me: Identity,
    tls: Arc<rustls::ClientConfig>,
}

impl Sender {
    pub fn open(dir: &Path) -> Result<Self> {
        static LOCK: Mutex<()> = Mutex::new(());
        let _guard = LOCK.lock().unwrap();
        let me = Identity::load_or_create(&dir.join("phone"))?;
        let tls = Arc::new(crate::tls::localsend_client(&me)?);
        Ok(Self { me, tls })
    }

    fn info(&self) -> Value {
        json!({"alias":"RustyFiles Studio", "deviceModel":"Windows", "deviceType":"desktop",
            "version":"2.1", "port":PORT, "protocol":"https", "download":false,
            "fingerprint":self.me.fingerprint.to_ascii_uppercase()})
    }

    fn connect(&self, addr: SocketAddrV4, pin: Option<&str>, progress: &Transfer) -> Result<(Wire, String)> {
        ensure!(local(addr), "Invalid phone address");
        ensure!(!progress.stopped(), "Cancelled");
        let mut tcp = TcpStream::connect_timeout(&addr.into(), Duration::from_secs(4))
            .context("Open LocalSend and check the phone address and Wi-Fi")?;
        tcp.set_read_timeout(Some(Duration::from_secs(8)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(20)))?;
        *progress.current.lock().unwrap() = Some(tcp.try_clone()?);
        ensure!(!progress.stopped(), "Cancelled");
        let mut conn = ClientConnection::new(self.tls.clone(), ServerName::IpAddress((*addr.ip()).into()))?;
        while conn.is_handshaking() { conn.complete_io(&mut tcp).context("Enable encryption in LocalSend")?; }
        let fp = fingerprint(conn.peer_certificates().and_then(|c| c.first()).context("Missing phone certificate")?);
        ensure!(pin.is_none_or(|p| p == fp), "Phone certificate changed. Check the address and reconnect.");
        Ok((StreamOwned::new(conn,tcp), fp))
    }

    pub fn probe(&self, addr: SocketAddrV4, pin: Option<&str>) -> Result<Phone> {
        let (mut wire, fp) = self.connect(addr, pin, &Transfer::default())?;
        let body = serde_json::to_vec(&self.info())?;
        post(&mut wire, addr, "register", body.len() as u64, true)?;
        wire.write_all(&body)?;
        let reply = response(wire)?;
        device(&reply, addr, Some(&fp))
    }

    pub fn send(&self, peer: &Phone, paths: &[PathBuf], pin: Option<&str>, progress: &Transfer) -> Result<usize> {
        ensure!(!paths.is_empty() && paths.len() <= 250, "Select 1–250 files");
        let mut meta = serde_json::Map::new();
        let mut names = HashSet::new();
        let mut files = Vec::new();
        let mut total = 0u64;
        for (i, path) in paths.iter().enumerate() {
            ensure!(!progress.stopped(), "Cancelled");
            let name = path.file_name().and_then(|n| n.to_str()).context("Invalid filename")?;
            ensure!(names.insert(name.to_lowercase()), "Choose files with different names");
            let m = fs::symlink_metadata(path).context("Cannot read selection")?;
            ensure!(m.is_file(), "Select individual files, not folders or links");
            let f = File::open(path).context("Cannot open selected file")?;
            let size = f.metadata()?.len();
            total = total.checked_add(size).context("Selection too large")?;
            let id = format!("file-{i}");
            meta.insert(id.clone(), json!({"id":id, "fileName":name,"size":size,"fileType":mime(path)}));
            files.push((id,f,size));
        }
        progress.total.store(total, Ordering::Release);
        let mut route = "prepare-upload".to_string();
        if let Some(code) = pin {
            ensure!(!code.is_empty() && code.len() <= 32 && code.bytes().all(|c| c.is_ascii_digit()), "Check the PIN");
            route.push_str("?pin=");
            route.push_str(code);
        }
        let body = serde_json::to_vec(&json!({"info":self.info(),"files":meta}))?;
        let link = || self.connect(peer.addr, Some(&peer.fingerprint), progress).map(|p| p.0);
        let mut wire = link()?;
        wire.sock.set_read_timeout(Some(Duration::from_secs(90)))?;
        post(&mut wire, peer.addr, &route, body.len() as u64, true)?;
        wire.write_all(&body)?;
        let reply = response(wire)?;
        #[derive(Deserialize)]
        struct Offer {
            #[serde(rename="sessionId")] session: String,
            files: HashMap<String,String>,
        }
        let offer: Offer = serde_json::from_slice(&reply).context("No files accepted by the phone")?;
        let session = query(&offer.session)?;
        let result = (|| -> Result<usize> {
            let mut count = 0;
            let mut buf = vec![0u8; 128 * 1024];
            for (id, mut file, mut left) in files {
                let Some(token) = offer.files.get(&id) else {continue};
                let route = format!("upload?sessionId={session}&fileId={id}&token={}", query(token)?);
                let mut wire = link()?;
                wire.sock.set_read_timeout(Some(Duration::from_secs(45)))?;
                post(&mut wire, peer.addr, &route, left, false)?;
                while left > 0 {
                    ensure!(!progress.stopped(), "Cancelled");
                    let n = file.read(&mut buf[..left.min(128*1024) as usize])?;
                    ensure!(n != 0, "File changed during transfer");
                    wire.write_all(&buf[..n])?;
                    left -= n as u64;
                    progress.bytes.fetch_add(n as u64, Ordering::Relaxed);
                }
                response(wire)?;
                count += 1;
            }
            ensure!(count > 0, "No files accepted");
            Ok(count)
        })();
        if result.is_err() && let Ok((mut w,_)) = self.connect(peer.addr, Some(&peer.fingerprint), &Transfer::default()) {
            let _ = post(&mut w,peer.addr,&format!("cancel?sessionId={session}"),0,true).and_then(|_|response(w));
        }
        result
    }
}

fn query(s: &str) -> Result<String> {
    ensure!(!s.is_empty() && s.len() <= 1024, "Invalid session from phone");
    Ok(s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
        (b as char).to_string()
    } else {format!("%{b:02X}")}).collect())
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e|e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "png"=>"image/png", "jpeg"|"jpg"=>"image/jpeg", "gif"=>"image/gif",
        "webp"=>"image/webp","heic"=>"image/heic","heif"=>"image/heif","avif"=>"image/avif",
        "mov"=>"video/quicktime","mp4"|"m4v"=>"video/mp4","mkv"=>"video/x-matroska",
        "pdf"=>"application/pdf","txt"=>"text/plain","zip"=>"application/zip",
        _=>"application/octet-stream",
    }
}

fn post(wire: &mut Wire, addr: SocketAddrV4, route: &str, size: u64, json: bool) -> Result<()> {
    let mime = if json {"application/json"} else {"application/octet-stream"};
    write!(wire, "POST /api/localsend/v2/{route} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: {mime}\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n")?;
    Ok(())
}

#[derive(Debug, thiserror::Error)]
#[error("Enter the LocalSend PIN")]
pub struct PinRequired;

fn response(mut wire: Wire) -> Result<Vec<u8>> {
    wire.flush()?;
    read_response(BufReader::new(wire))
}

// LocalSend uses both fixed-length and chunked replies. Bound all input and
// never redirect a signed-in transfer or surface tokens in the error text.
fn read_response(mut r: impl BufRead) -> Result<Vec<u8>> {
    fn line(r: &mut impl BufRead) -> Result<String> {
        let mut s = String::new();
        r.take(8192).read_line(&mut s)?;
        ensure!(s.ends_with("\r\n"), "Incomplete HTTP reply");
        Ok(s.trim().into())
    }
    let status = line(&mut r)?;
    match status.split_whitespace().nth(1) {
        Some("200"|"201"|"204")=>{},
        Some("401")=>return Err(PinRequired.into()),
        Some("403")=>bail!("Transfer declined"),
        Some("409")=>bail!("LocalSend is busy"),
        Some("429")=>bail!("Too many attempts. Wait and try again."),
        _=>bail!("Unexpected LocalSend response"),
    }
    let mut len = None;
    let mut chunked = false;
    for _ in 0..80 {
        let h = line(&mut r)?;
        if h.is_empty() {
            let mut out = Vec::new();
            if chunked {
                for _ in 0..4096 {
                    let s = line(&mut r)?;
                    let n = usize::from_str_radix(s.split(';').next().unwrap_or(""),16)?;
                    if n == 0 {return Ok(out)}
                    ensure!(n <= LIMIT-out.len(), "Response too large");
                    let old = out.len();
                    out.resize(old+n,0);
                    r.read_exact(&mut out[old..])?;
                    ensure!(line(&mut r)?.is_empty(),"Invalid chunk");
                }
                bail!("Too many chunks")
            }
            if let Some(n) = len {
                ensure!(n <= LIMIT, "Response too large");
                out.resize(n,0);
                r.read_exact(&mut out)?;
            } else if !status.starts_with("HTTP/1.1 204") {
                r.take(LIMIT as u64 + 1).read_to_end(&mut out)?;
                ensure!(out.len() <= LIMIT, "Response too large");
            }
            return Ok(out)
        }
        if let Some((key,value)) = h.split_once(':') {
            if key.eq_ignore_ascii_case("content-length") {len = Some(value.trim().parse::<usize>()?)}
            if key.eq_ignore_ascii_case("transfer-encoding") {chunked = value.trim().eq_ignore_ascii_case("chunked")}
        }
    }
    bail!("Too many HTTP headers")
}

#[cfg(test)]
mod tests;
