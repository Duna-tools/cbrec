use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn resources() -> Resources {
    Resources {
        root: Url::parse("https://media.test/live/index.m3u8?secret=private").unwrap(),
        master: None,
        prefix: "http://127.0.0.1:1234/token/".into(),
        next: 1,
        urls: LruCache::new(NonZeroUsize::new(4).unwrap()),
        listas: Vec::new(),
        ultimas: HashMap::new(),
        renovacion: None,
    }
}

async fn read_request(socket: &mut TcpStream) -> String {
    String::from_utf8(read_header(socket).await.unwrap()).unwrap()
}

#[test]
fn playlist_rewriting_preserves_media_tags_ranges_keys_and_signed_queries() {
    let mut map = resources();
    let base = map.root.clone();
    let text = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key?secret=private\",IV=0x0000\n#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"50@0\"\n#EXT-X-BYTERANGE:100@50\nseg.ts?secret=private\n";
    let rewritten = String::from_utf8(map.rewrite(&base, text).unwrap()).unwrap();
    assert!(!rewritten.contains("private"));
    assert!(rewritten.contains("IV=0x0000"));
    assert!(rewritten.contains("BYTERANGE=\"50@0\""));
    assert!(rewritten.contains("#EXT-X-BYTERANGE:100@50"));
    assert!(rewritten.contains("/token/3.ts"));
    assert_eq!(
        map.urls.get(&3).unwrap().as_str(),
        "https://media.test/live/seg.ts?secret=private"
    );
    assert_eq!(
        map.register(&base, "seg.ts?secret=private").unwrap(),
        "http://127.0.0.1:1234/token/3.ts"
    );
    assert!(map
        .register(&base, base.as_str())
        .unwrap()
        .ends_with("/0.m3u8"));
    for bad in [
        "file:///etc/shadow",
        "https://user:pass@media.test/seg.ts",
        "data:secret",
    ] {
        assert!(map.register(&base, bad).is_err());
    }
    assert!(map
        .rewrite(&base, "#EXTM3U\n#EXT-X-KEY:URI=\"unterminated")
        .is_err());
    assert!(map.rewrite(&base, &"x".repeat(MAX_PLAYLIST + 1)).is_err());
    assert!(map.register(&base, &"x".repeat(8193)).is_err());
    for i in 0..10 {
        map.register(&base, &format!("seg{i}.ts")).unwrap();
    }
    assert_eq!(map.urls.len(), 4);
}

#[test]
fn only_authorized_gets_and_single_numeric_ranges_are_accepted() {
    let prefix = "/secret/";
    assert_eq!(
        parse_request(
            "GET /secret/1.ts HTTP/1.1\r\nRange: bytes=10-20\r\n\r\n",
            prefix
        ),
        Some((1, Some("bytes=10-20")))
    );
    for request in [
        "POST /secret/1.ts HTTP/1.1\r\n\r\n",
        "GET /other/1.ts HTTP/1.1\r\n\r\n",
        "GET /secret/http://evil.test HTTP/1.1\r\n\r\n",
        "GET /secret/1.ts?url=evil HTTP/1.1\r\n\r\n",
        "GET /secret/1.ts HTTP/1.1\r\nRange: bytes=-10\r\n\r\n",
        "GET /secret/1.ts HTTP/1.1\r\nRange: bytes=1-2,3-4\r\n\r\n",
        "GET /secret/1.ts HTTP/1.1\r\nRange: bytes=0-\r\nRange: bytes=1-\r\n\r\n",
    ] {
        assert!(parse_request(request, prefix).is_none(), "{request}");
    }
}

#[tokio::test]
async fn relay_never_exposes_a_truncated_body_or_browser_cookie() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = format!("http://{}/index.m3u8", listener.local_addr().unwrap());
    let attempts = Arc::new(AtomicUsize::new(0));
    let count = attempts.clone();
    let remote = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = read_request(&mut socket).await;
            assert!(!request.to_ascii_lowercase().contains("cookie:"));
            let (body, truncated) = if request.starts_with("GET /index.m3u8 ") {
                (
                    b"#EXTM3U\n#EXTINF:1,\nseg.ts\n#EXT-X-ENDLIST\n".as_slice(),
                    false,
                )
            } else {
                (
                    b"0123456789".as_slice(),
                    count.fetch_add(1, Ordering::SeqCst) == 0,
                )
            };
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            socket.write_all(header.as_bytes()).await.unwrap();
            socket
                .write_all(if truncated { &body[..3] } else { body })
                .await
                .unwrap();
        }
    });
    let client = Client::new();
    let relay = HlsRelay::start(client.clone(), &source, None, None)
        .await
        .unwrap();
    let playlist = client
        .get(&relay.url)
        .header("Cookie", "sessionid=must-not-forward")
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let segment = playlist
        .lines()
        .find(|line| line.starts_with("http://"))
        .unwrap();
    let body = client
        .get(segment)
        .header("Cookie", "sessionid=must-not-forward")
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(body.as_ref(), b"0123456789");
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    let unauthorized = Url::parse(&relay.url)
        .unwrap()
        .join("/wrong/0.m3u8")
        .unwrap();
    assert_eq!(
        client.get(unauthorized).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    remote.abort();
}

async fn upstream_once(response: Vec<u8>) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/resource", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let request = read_request(&mut socket).await;
        socket.write_all(&response).await.unwrap();
        request
    });
    (url, task)
}

#[tokio::test]
async fn cached_master_is_served_twice_without_contacting_upstream() {
    // Puerto cerrado: cualquier intento de descargar el master fallaría.
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/master.m3u8?token=once",
        closed.local_addr().unwrap()
    );
    drop(closed);
    let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",URI=\"audio.m3u8?token=x\"\n#EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO=\"a\"\nvideo.m3u8?token=y\n";
    let client = Client::new();
    let relay = HlsRelay::start(client.clone(), &url, Some(master.into()), None)
        .await
        .unwrap();
    for _ in 0..2 {
        let response = client.get(&relay.url).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.text().await.unwrap();
        assert!(body.contains("#EXT-X-MEDIA:TYPE=AUDIO"));
        assert!(!body.contains("token="));
    }
}

#[tokio::test]
async fn ranges_and_access_errors_keep_their_http_contract() {
    let (url, request) = upstream_once(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\nContent-Range: bytes 3-5/10\r\nConnection: close\r\n\r\n345".to_vec()).await;
    let client = Client::new();
    let relay = HlsRelay::start(client.clone(), &url, None, None)
        .await
        .unwrap();
    let response = client
        .get(&relay.url)
        .header("Range", "bytes=3-5")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        response.headers()[reqwest::header::CONTENT_RANGE],
        "bytes 3-5/10"
    );
    assert_eq!(response.bytes().await.unwrap().as_ref(), b"345");
    let request = request.await.unwrap().to_ascii_lowercase();
    assert!(request.contains("range: bytes=3-5"));
    assert!(request.contains("accept-encoding: identity"));
    let missing = relay.url.replace("0.m3u8", "9999.ts");
    assert_eq!(
        client.get(missing).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    let (url, request) = upstream_once(
        b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
    )
    .await;
    let relay = HlsRelay::start(client.clone(), &url, None, None)
        .await
        .unwrap();
    assert_eq!(
        client.get(&relay.url).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    request.await.unwrap();
    assert!(relay.last_error().await.unwrap().contains("403"));
}

#[tokio::test]
async fn oversized_resources_are_rejected_before_reading_the_body() {
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        MAX_BODY + 1
    );
    let (url, request) = upstream_once(response.into_bytes()).await;
    let result = download(&Client::new(), &Url::parse(&url).unwrap(), None).await;
    assert!(
        matches!(result, Err(InfrastructureError::ExternalService(message)) if message.contains("32 MiB"))
    );
    request.await.unwrap();
}

#[tokio::test]
async fn incomplete_chunked_bodies_are_retried_before_delivery() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/resource", listener.local_addr().unwrap());
    let remote = tokio::spawn(async move {
        for body in [
            b"5\r\nabc".as_slice(),
            b"5\r\nabcde\r\n0\r\n\r\n".as_slice(),
        ] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = read_request(&mut socket).await;
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            socket.write_all(body).await.unwrap();
        }
    });
    let result = download(&Client::new(), &Url::parse(&url).unwrap(), None)
        .await
        .unwrap();
    assert_eq!(result.bytes, b"abcde");
    remote.await.unwrap();
}

#[tokio::test]
async fn dropping_relay_cancels_an_incomplete_transfer() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = format!("http://{}/index.m3u8", listener.local_addr().unwrap());
    let (started, received) = tokio::sync::oneshot::channel();
    let remote = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let _ = read_request(&mut socket).await;
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nx")
            .await
            .unwrap();
        started.send(()).unwrap();
        std::future::pending::<()>().await;
    });
    let client = Client::new();
    let relay = HlsRelay::start(client.clone(), &source, None, None)
        .await
        .unwrap();
    let url = relay.url.clone();
    let request = tokio::spawn(async move { client.get(url).send().await });
    tokio::time::timeout(Duration::from_secs(2), received)
        .await
        .unwrap()
        .unwrap();
    drop(relay);
    assert!(tokio::time::timeout(Duration::from_secs(2), request)
        .await
        .unwrap()
        .unwrap()
        .is_err());
    remote.abort();
}

#[tokio::test]
async fn un_cuerpo_sin_tamano_declarado_se_corta_al_superar_el_limite_de_memoria() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/resource", listener.local_addr().unwrap());
    let servidor = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket).await;
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n")
            .await
            .unwrap();
        // Sin Content-Length el límite solo puede aplicarse mientras se lee: 1 MiB por trozo
        // hasta pasar de 32 MiB. El cliente corta antes; los errores de escritura son esperables.
        let trozo = vec![b'x'; 1024 * 1024];
        for _ in 0..=MAX_BODY / trozo.len() {
            let cabecera = format!("{:x}\r\n", trozo.len());
            if socket.write_all(cabecera.as_bytes()).await.is_err()
                || socket.write_all(&trozo).await.is_err()
                || socket.write_all(b"\r\n").await.is_err()
            {
                return;
            }
        }
        let _ = socket.write_all(b"0\r\n\r\n").await;
    });
    let result = download(&Client::new(), &Url::parse(&url).unwrap(), None).await;
    assert!(
        matches!(result, Err(InfrastructureError::ExternalService(message)) if message.contains("32 MiB"))
    );
    servidor.await.unwrap();
}

/// CDN falso: cada ruta responde su lista de respuestas en orden y repite la última.
async fn cdn(rutas: Vec<(&'static str, Vec<(u16, &'static str)>)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let rutas = Arc::new(Mutex::new(rutas));
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let peticion = read_request(&mut socket).await;
            let ruta = peticion
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_string();
            let (estado, cuerpo) = {
                let mut rutas = rutas.lock().await;
                match rutas.iter_mut().find(|(r, _)| *r == ruta) {
                    Some((_, respuestas)) if respuestas.len() > 1 => respuestas.remove(0),
                    Some((_, respuestas)) => respuestas[0],
                    None => (404, ""),
                }
            };
            let _ = socket
                .write_all(
                    format!(
                        "HTTP/1.1 {estado} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
                        cuerpo.len()
                    )
                    .as_bytes(),
                )
                .await;
        }
    });
    base
}

fn renovador_que_responde(
    respuesta: Result<Option<(String, String)>, InfrastructureError>,
) -> (Renovador, Arc<AtomicUsize>) {
    let llamadas = Arc::new(AtomicUsize::new(0));
    let contador = llamadas.clone();
    let respuesta = Arc::new(respuesta.map_err(|error| error.to_string()));
    let renovador: Renovador = Arc::new(move || {
        contador.fetch_add(1, Ordering::SeqCst);
        let respuesta = respuesta.clone();
        Box::pin(async move { (*respuesta).clone().map_err(|e| error(&e)) })
    });
    (renovador, llamadas)
}

/// Pide el master al relevo y devuelve la URL local de su única variante.
async fn variante_local(client: &Client, relay: &HlsRelay) -> String {
    let master = client
        .get(&relay.url)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    master
        .lines()
        .find(|linea| !linea.starts_with('#'))
        .unwrap()
        .to_string()
}

const MASTER: &str = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv.m3u8\n";
const LISTA: &str = "#EXTM3U\n#EXTINF:1,\nseg.ts\n";

#[tokio::test]
async fn una_lista_caducada_se_renueva_y_ffmpeg_sigue_con_la_misma_direccion_local() {
    let viejo = cdn(vec![("/v.m3u8", vec![(403, "")])]).await;
    let nuevo = cdn(vec![("/v2.m3u8", vec![(200, LISTA)])]).await;
    let (renovador, llamadas) = renovador_que_responde(Ok(Some((
        format!("{nuevo}/master.m3u8"),
        MASTER.replace("v.m3u8", "v2.m3u8"),
    ))));
    let client = Client::new();
    let relay = HlsRelay::start(
        client.clone(),
        &format!("{viejo}/master.m3u8"),
        Some(MASTER.into()),
        Some(renovador),
    )
    .await
    .unwrap();
    let local = variante_local(&client, &relay).await;
    for _ in 0..2 {
        let respuesta = client.get(&local).send().await.unwrap();
        assert_eq!(respuesta.status(), StatusCode::OK);
        assert!(respuesta.text().await.unwrap().contains("#EXTINF"));
    }
    // La segunda vez la dirección ya es la nueva: no hace falta otra renovación.
    assert_eq!(llamadas.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn sin_red_se_sirve_la_ultima_lista_y_sin_emision_termina() {
    for (respuesta, esperado) in [
        (Err(error("sin red")), StatusCode::OK),
        (Ok(None), StatusCode::FORBIDDEN),
    ] {
        let viejo = cdn(vec![("/v.m3u8", vec![(200, LISTA), (403, "")])]).await;
        let (renovador, llamadas) = renovador_que_responde(respuesta);
        let client = Client::new();
        let relay = HlsRelay::start(
            client.clone(),
            &format!("{viejo}/master.m3u8"),
            Some(MASTER.into()),
            Some(renovador),
        )
        .await
        .unwrap();
        let local = variante_local(&client, &relay).await;
        let primera = client
            .get(&local)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        let respuesta = client.get(&local).send().await.unwrap();
        assert_eq!(respuesta.status(), esperado);
        if esperado == StatusCode::OK {
            // Misma lista: FFmpeg no ve segmentos nuevos y vuelve a preguntar más tarde.
            assert_eq!(respuesta.text().await.unwrap(), primera);
        }
        assert_eq!(llamadas.load(Ordering::SeqCst), 1);
    }
}
