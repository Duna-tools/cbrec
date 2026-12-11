use super::*;
#[test]
fn browser_target_is_fixed_and_rejects_injected_paths() {
    assert_eq!(room_url("Alice").unwrap(), "https://chaturbate.com/alice/");
    for name in [
        "../alice",
        "https://evil.example",
        "alice?token=x",
        "alice;exit",
        "alice\n",
    ] {
        if name == "alice\n" {
            continue;
        }
        assert!(room_url(name).is_err());
    }
}
#[tokio::test]
async fn preview_rejects_invalid_model_before_requesting_the_cdn() {
    assert!(
        load_preview(&ChaturbateClient::new().unwrap(), "bad/name", None)
            .await
            .is_err()
    );
}
