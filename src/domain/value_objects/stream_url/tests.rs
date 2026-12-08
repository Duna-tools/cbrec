use super::*;

#[test]
fn test_stream_url_valid_https() {
    let result = StreamUrl::new("https://example.com/stream.m3u8");
    assert!(result.is_ok());
}

#[test]
fn test_stream_url_valid_http() {
    let result = StreamUrl::new("http://example.com/stream");
    assert!(result.is_ok());
}

#[test]
fn test_stream_url_empty_fails() {
    let result = StreamUrl::new("");
    assert!(result.is_err());
    assert!(matches!(
        result.unwrap_err(),
        DomainError::InvalidStreamUrl(_)
    ));
}

#[test]
fn test_stream_url_no_protocol_fails() {
    let result = StreamUrl::new("example.com/stream");
    assert!(result.is_err());
}

#[test]
fn test_stream_url_invalid_protocol_fails() {
    let result = StreamUrl::new("ftp://example.com/stream");
    assert!(result.is_err());
}

#[test]
fn test_stream_url_try_from() {
    let result = StreamUrl::try_from("https://test.com/video.m3u8");
    assert!(result.is_ok());
}

#[test]
fn test_stream_url_sin_host_falla() {
    assert!(StreamUrl::new("https://").is_err());
}

#[test]
fn test_stream_url_con_espacio_falla() {
    assert!(StreamUrl::new("https:// not valid").is_err());
}

#[test]
fn test_stream_url_display() {
    let url = StreamUrl::new("https://example.com/stream.m3u8").unwrap();
    assert_eq!(format!("{url}"), "https://example.com/stream.m3u8");
    assert_eq!(url.to_string(), "https://example.com/stream.m3u8");
}
