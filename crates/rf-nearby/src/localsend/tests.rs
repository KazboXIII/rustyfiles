use super::*;
use std::net::TcpListener;

#[test]
fn addresses_and_announcements_are_lan_only() {
    assert_eq!(address("192.168.2.3").unwrap().port(), PORT);
    assert_eq!(address("10.0.0.3:61000").unwrap().port(), 61000);
    for bad in ["8.8.8.8","https://host","10.0.0.7:22","169.254.169.254","::1","localhost"] {
        assert!(address(bad).is_err());
    }
    let mut msg = json!({"alias":"My Phone","version":"2.1","protocol":"https","port":53317,"fingerprint":"AB".repeat(32)});
    let parsed = |v:&Value| device(&serde_json::to_vec(v).unwrap(),address("192.168.1.9:60000").unwrap(),None);
    assert_eq!(parsed(&msg).unwrap().addr.port(),PORT);
    msg["protocol"] = json!("http");
    assert!(parsed(&msg).is_err());
    msg["protocol"] = json!("https");
    msg["fingerprint"] = json!("");
    assert!(parsed(&msg).is_err());
}

#[test]
fn bounded_responses_and_no_redirects() {
    assert_eq!(read_response(&b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n0\r\n\r\n"[..]).unwrap(),b"{}");
    for status in [302,400,403,409,429,500] {
        assert!(read_response(format!("HTTP/1.1 {status} test\r\n\r\n").as_bytes()).is_err());
    }
    assert!(read_response(&b"HTTP/1.1 401 pin\r\n\r\n"[..]).unwrap_err().is::<PinRequired>());
    assert!(read_response(&b"HTTP/1.1 200 OK\r\nContent-Length: 99999999\r\n\r\n"[..]).is_err());
    assert_eq!(query("a&b?c +").unwrap(),"a%26b%3Fc%20%2B");
}

#[test]
fn encrypted_round_trip_and_phone_identity_change() {
    let tmp = tempfile::tempdir().unwrap();
    let sender = Sender::open(tmp.path()).unwrap();
    assert_eq!(sender.me.fingerprint, Sender::open(tmp.path()).unwrap().me.fingerprint);
    let receiver = Identity::load_or_create(&tmp.path().join("mock")).unwrap();
    let config = Arc::new(crate::tls::test_receiver(&receiver).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let std::net::SocketAddr::V4(addr) = listener.local_addr().unwrap() else {unreachable!()};
    let phone_fp = receiver.fingerprint.clone();
    let expected = sender.me.fingerprint.clone();
    let server = std::thread::spawn(move || {
        for step in 0..6 {
            let (sock,_) = listener.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let server = rustls::ServerConnection::new(config.clone()).unwrap();
            let mut stream = StreamOwned::new(server,sock);
            let mut r = BufReader::new(&mut stream);
            let mut request = String::new();
            let first = r.read_line(&mut request);
            if step==5 {
                assert!(first.is_err() || request.is_empty(), "sent metadata after a certificate change");
                break;
            }
            assert!(first.unwrap()>0);
            let mut len = 0;
            loop {
                let mut h = String::new();
                assert!(r.read_line(&mut h).unwrap()>0);
                if h=="\r\n" {break}
                if let Some(n)=h.strip_prefix("Content-Length: ") {len=n.trim().parse().unwrap()}
            }
            let mut body=vec![0;len];
            r.read_exact(&mut body).unwrap();
            assert_eq!(fingerprint(&stream.conn.peer_certificates().unwrap()[0]), expected);
            let (code,data) = match step {
                0 => {
                    assert!(request.starts_with("POST /api/localsend/v2/register "));
                    (200,json!({"version":"2.1","alias":"Test iPhone","fingerprint":phone_fp}).to_string())
                }
                1 => (401,String::new()),
                2 => {
                    assert!(request.contains("/prepare-upload?pin=123456 "));
                    let meta:Value=serde_json::from_slice(&body).unwrap();
                    assert_eq!(meta["info"]["fingerprint"],expected.to_ascii_uppercase());
                    assert_eq!(meta["files"]["file-0"]["fileName"],"art ✓.png");
                    assert_eq!(meta["files"]["file-0"]["fileType"],"image/png");
                    assert_eq!(meta["files"]["file-1"]["fileType"],"image/jpeg");
                    assert_eq!(meta["files"]["file-0"]["size"],300000);
                    (200,json!({"sessionId":"s","files":{"file-0":"a&b","file-1":"b"}}).to_string())
                }
                3 => {
                    assert!(request.contains("upload?sessionId=s&fileId=file-0&token=a%26b "));
                    assert_eq!(body,vec![42;300000]);
                    (200,String::new())
                }
                _ => {
                    assert!(request.contains("fileId=file-1&token=b "));
                    assert_eq!(body,b"second");
                    (200,String::new())
                }
            };
            write!(stream,"HTTP/1.1 {code} result\r\nContent-Length: {}\r\n\r\n{data}",data.len()).unwrap();
            stream.flush().unwrap();
        }
    });
    let mut phone=sender.probe(addr,None).unwrap();
    let files=[tmp.path().join("art ✓.png"),tmp.path().join("other.jpg")];
    fs::write(&files[0],vec![42;300000]).unwrap();
    fs::write(&files[1],b"second").unwrap();
    let transfer=Transfer::default();
    assert!(sender.send(&phone,&files,None,&transfer).unwrap_err().is::<PinRequired>());
    assert_eq!(sender.send(&phone,&files,Some("123456"),&transfer).unwrap(),2);
    assert_eq!(transfer.bytes.load(Ordering::Relaxed),300006);
    phone.fingerprint="0".repeat(64);
    assert!(sender.send(&phone,&files,None,&transfer).unwrap_err().to_string().contains("certificate"));
    server.join().unwrap();
    transfer.stop();
    assert!(sender.send(&phone,&files,None,&transfer).is_err());
    assert!(sender.send(&phone,&[tmp.path().into()],None,&Transfer::default()).is_err());
}
