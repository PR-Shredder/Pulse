//! Net::json against a small local server.
use std::io::{Read, Write};

use pulse_net::http::Net;

/// Serves `answers` one after the other, one per connection.
fn serve(answers: &'static [&'static str]) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for a in answers {
            let mut s = l.accept().unwrap().0;
            let _ = s.read(&mut [0u8; 4096]);
            let _ = s.write_all(a.as_bytes());
        }
    });
    url
}

const GOOD: &str = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 7\r\n\r\n{\"a\":1}";
const CUT: &str = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 70\r\n\r\n{\"a\":";
const PAGE: &str = "HTTP/1.1 403 Forbidden\r\nConnection: close\r\nContent-Length: 6\r\n\r\n<html>";
const BUSY: &str = "HTTP/1.1 429 Too Many\r\nConnection: close\r\nContent-Length: 2\r\n\r\n{}";

#[tokio::test(flavor = "multi_thread")]
async fn asks_again_and_says_what_went_wrong() {
    let net = Net::new().unwrap();
    let ask = async |answers| net.json("YouTube", net.client.post(serve(answers)).body("{}")).await.map_err(|e| e.to_string());
    assert_eq!(ask(&[GOOD]).await.unwrap()["a"], 1);
    assert_eq!(ask(&[CUT, GOOD]).await.unwrap()["a"], 1);
    assert_eq!(ask(&[PAGE, GOOD]).await.unwrap()["a"], 1);
    assert!(ask(&[CUT, CUT]).await.unwrap_err().contains("cut off"));
    assert!(ask(&[PAGE, PAGE]).await.unwrap_err().contains("(403)"));
    // nobody listens there
    let e = net.json("YouTube", net.client.post("http://127.0.0.1:1/")).await.unwrap_err().to_string();
    assert!(e.starts_with("Couldn't reach YouTube.") && !e.contains("http"), "{e}");
    assert!(ask(&[BUSY, BUSY]).await.unwrap_err().contains("too many requests"));
}
