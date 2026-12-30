//! TLS served with the deployment's certificate: the page and a window's socket over it, its cookie `Secure`, a
//! certificate renewed on disk served from the next connection without a stop, and one that cannot be read leaving the
//! one before served.

mod common;

use common::{Authority, folder, program};
use futures_util::{SinkExt, StreamExt};
use skelpy_core::log::event::record;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Options, TlsFiles, serve};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const PROGRAM: &str = "export shared count = 0\n\nexport effect add() {\n  allow anyone\n  count <- count + 1\n}\n";

// What this machine serves over TLS, and the certificate it served.
async fn fetch(tls: &tokio_rustls::TlsConnector, port: u16) -> (String, rustls::pki_types::CertificateDer<'static>) {
    let asked = format!("GET / HTTP/1.1\r\nhost: localhost:{port}\r\nconnection: close\r\n\r\n");
    ask(tls, port, asked.as_bytes()).await
}

async fn ask(
    tls: &tokio_rustls::TlsConnector,
    port: u16,
    asked: &[u8],
) -> (String, rustls::pki_types::CertificateDer<'static>) {
    let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it connects");
    let name = rustls::pki_types::ServerName::try_from("localhost").expect("a name");
    let mut stream = tls.connect(name, stream).await.expect("the handshake");
    let served = stream.get_ref().1.peer_certificates().expect("a certificate")[0].clone().into_owned();
    stream.write_all(asked).await.expect("sent");
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer).await;
    (String::from_utf8_lossy(&answer).into_owned(), served)
}

#[test]
fn a_server_serves_tls_with_the_certificate_on_disk_and_a_renewed_one_from_the_next_connection() {
    let dir = folder("tls");
    let authority = Authority::new(&dir);
    let first = authority.sign(&dir);
    let mut world = World::new(program(&dir, PROGRAM), Ids::Seeded(1));
    world.logs.echo = false;
    let files = TlsFiles { cert: dir.join("cert.pem"), key: dir.join("key.pem") };
    let opts = Options {
        port: 0,
        hostname: Some("127.0.0.1".into()),
        operator_token: "t".into(),
        log: Some(dir.join("app.sky.log")),
        tls: Some(files),
        ..Options::default()
    };
    let server = serve(vec![world], opts, None).expect("it listens");
    let port = server.port;
    std::thread::spawn(move || server.wait());
    let client = authority.client();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    runtime.block_on(async {
        // The page, its cookie Secure, since it came over TLS.
        let (page, shown) = fetch(&client, port).await;
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        let cookie = page.lines().find(|line| line.to_ascii_lowercase().starts_with("set-cookie:")).expect("a cookie");
        assert!(cookie.contains("; Secure"), "{cookie}");
        assert_eq!(shown, first);

        // A window's socket over TLS: its frames come and go.
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it connects");
        let name = rustls::pki_types::ServerName::try_from("localhost").expect("a name");
        let stream = client.connect(name, stream).await.expect("the handshake");
        let mut request = format!("wss://localhost:{port}/live").into_client_request().expect("a request");
        request.headers_mut().insert("origin", format!("https://localhost:{port}").parse().expect("an origin"));
        let (mut ws, _) = tokio_tungstenite::client_async(request, stream).await.expect("the socket opens");
        let hello = record(vec![("k", Value::text("hello")), ("seq", Value::Int(0)), ("base", Value::Bool(false))]);
        ws.send(Message::Binary(codec::encode(&hello).expect("a frame").into())).await.expect("sent");
        let call = record(vec![
            ("k", Value::text("call")),
            ("name", Value::text("add")),
            ("args", Value::List(Vec::new().into())),
            ("id", Value::text("c1")),
        ]);
        ws.send(Message::Binary(codec::encode(&call).expect("a frame").into())).await.expect("sent");
        let mut answered = false;
        while let Ok(Some(Ok(Message::Binary(bytes)))) = tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
            let frame = codec::decode(&bytes).expect("a value");
            if matches!(frame.field("k"), Some(Value::Text(k)) if &**k == "ok") {
                answered = true;
                break;
            }
        }
        assert!(answered, "the call is answered over TLS");

        // A certificate renewed on disk is served from the next connection, once the files are looked at again; a
        // client new to the server, which resumes no session of before, sees it.
        let second = authority.sign(&dir);
        assert_ne!(first, second);
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let (page, shown) = fetch(&authority.client(), port).await;
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert_eq!(shown, second);

        // One that cannot be read leaves the one before served, and the server's log says it once.
        std::fs::write(dir.join("cert.pem"), "not a certificate").expect("written");
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let (page, shown) = fetch(&authority.client(), port).await;
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert_eq!(shown, second);
        let read = record(vec![("read", Value::text("logs")), ("args", Value::List(vec![Value::text("20")].into()))]);
        let body = codec::encode(&read).expect("a value");
        let head = format!("POST /operator HTTP/1.1\r\nhost: localhost:{port}\r\nx-skelpy-operator: t");
        let head = format!("{head}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
        let (said, _) = ask(&authority.client(), port, &[head.as_bytes(), &body].concat()).await;
        assert_eq!(said.matches("; the certificate before it is served").count(), 1, "{said}");
    });
}

#[test]
fn a_certificate_and_its_key_are_given_together_and_of_each_other() {
    let given = |cert: Option<&str>, key: Option<&str>| {
        let (cert, key) = (cert.map(str::to_string), key.map(str::to_string));
        TlsFiles::of_env(move |name| match name {
            "SKELPY_TLS_CERT" => cert.clone(),
            "SKELPY_TLS_KEY" => key.clone(),
            _ => None,
        })
    };
    assert!(given(None, None).expect("none is fine").is_none());
    assert!(given(Some("cert.pem"), None).expect_err("a key is needed").contains("both, or neither"));
    // A key that is not the certificate's is refused before the server listens.
    let dir = folder("tls-keys");
    let authority = Authority::new(&dir);
    authority.sign(&dir);
    let cert = std::fs::read(dir.join("cert.pem")).expect("read");
    authority.sign(&dir);
    std::fs::write(dir.join("cert.pem"), cert).expect("written");
    let world = World::new(program(&dir, PROGRAM), Ids::Seeded(1));
    let opts = Options {
        port: 0,
        hostname: Some("127.0.0.1".into()),
        tls: Some(TlsFiles { cert: dir.join("cert.pem"), key: dir.join("key.pem") }),
        ..Options::default()
    };
    let refused = serve(vec![world], opts, None).err().expect("refused");
    assert!(refused.contains("is not the key of the certificate"), "{refused}");
}
