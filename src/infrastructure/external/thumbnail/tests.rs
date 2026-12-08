use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn only_the_known_model_cdn_path_is_accepted() {
    let model = ModelName::try_from("alice").unwrap();
    assert_eq!(
        thumbnail_url(&model, None).unwrap().as_str(),
        "https://thumb.live.mmcdn.com/riw/alice.jpg"
    );
    assert!(thumbnail_url(
        &model,
        Some("https://thumb.live.mmcdn.com/riw/alice.jpg?1793720040")
    )
    .is_ok());
    for url in [
        "http://thumb.live.mmcdn.com/riw/alice.jpg",
        "https://evil.test/alice.jpg",
        "https://thumb.live.mmcdn.com/riw/bob.jpg",
        "https://user:secret@thumb.live.mmcdn.com/riw/alice.jpg",
        "https://thumb.live.mmcdn.com/riw/alice.jpg?url=http://localhost",
        "https://thumb.live.mmcdn.com:444/riw/alice.jpg",
    ] {
        assert!(thumbnail_url(&model, Some(url)).is_err());
    }
}

async fn response(headers: &str, body: &[u8]) -> Response {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let message = [
        format!("HTTP/1.1 200 OK\r\nConnection: close\r\n{headers}\r\n").into_bytes(),
        body.to_vec(),
    ]
    .concat();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 4096];
        let _ = socket.read(&mut request).await;
        let _ = socket.write_all(&message).await;
    });
    Client::new()
        .get(format!("http://{address}"))
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn response_limits_type_size_and_uses_remaining_cdn_freshness() {
    let image = read_image_response(response("Content-Type: image/jpeg\r\nContent-Length: 3\r\nCache-Control: public, max-age=15\r\nAge: 8\r\n", b"jpg").await).await.unwrap();
    assert_eq!(image.bytes, b"jpg");
    assert_eq!(image.freshness, Duration::from_secs(7));
    let image = read_image_response(response("Content-Type: image/png\r\nContent-Length: 0\r\nCache-Control: No-Store, Max-Age=15\r\n", b"").await).await.unwrap();
    assert!(image.freshness.is_zero());
    assert!(read_image_response(
        response("Content-Type: text/html\r\nContent-Length: 0\r\n", b"").await
    )
    .await
    .is_err());
    assert!(read_image_response(
        response(
            "Content-Type: image/jpeg\r\nContent-Length: 1048577\r\n",
            b""
        )
        .await
    )
    .await
    .is_err());
    let large = vec![0; 1048577];
    assert!(
        read_image_response(response("Content-Type: image/jpeg\r\n", &large).await)
            .await
            .is_err()
    );
}

#[test]
fn frame_url_points_to_the_live_frame_of_that_model_only() {
    let model = ModelName::try_from("alice").unwrap();
    assert_eq!(
        frame_url(&model, 42).unwrap().as_str(),
        "https://jpeg.live.mmcdn.com/stream?room=alice&f=42"
    );
}
