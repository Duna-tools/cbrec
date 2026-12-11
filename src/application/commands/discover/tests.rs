use super::*;

#[test]
fn query_distinguishes_catalog_tags_and_profile_urls() {
    assert_eq!(parse_query(" ").unwrap(), DiscoveryQuery::Popular);
    assert_eq!(
        parse_query("Gaming").unwrap(),
        DiscoveryQuery::Tag("gaming".into())
    );
    assert_eq!(
        parse_query("#Gaming").unwrap(),
        DiscoveryQuery::Tag("gaming".into())
    );
    for raw in [
        "@Alice_1",
        "https://chaturbate.com/Alice_1/",
        "https://es.chaturbate.com/alice_1/?source=test#bio",
        "chaturbate.com/alice_1/",
    ] {
        assert!(
            matches!(parse_query(raw).unwrap(), DiscoveryQuery::Model(model) if model.as_str() == "alice_1"),
            "{raw}"
        );
    }
    for raw in [
        "https://evil.example/alice",
        "https://chaturbate.com.evil.example/alice",
        "https://chaturbate.com@evil.example/alice",
        "https://u:p@chaturbate.com/alice",
        "https://chaturbate.com:8443/alice",
        "file:///alice",
        "https://chaturbate.com/",
        "https://chaturbate.com/tags/gaming",
        "@",
        "@bad/name",
        "@álice",
        "#bad tag",
    ] {
        assert!(parse_query(raw).is_err(), "{raw}");
    }
}

#[test]
fn normalize_tag_accepts_hash_and_rejects_unsafe_input() {
    assert_eq!(normalize_tag(" #Gaming ").unwrap(), "gaming");
    assert!(normalize_tag("bad tag").is_err());
    assert!(normalize_tag("\u{1b}[31m").is_err());
}

#[test]
fn discovery_json_has_tag_and_rooms() {
    let result = DiscoveryResult {
        tag: "gaming".to_string(),
        rooms: vec![DiscoveredRoom {
            thumbnail_url: None,
            username: "alice".to_string(),
            subject: "hello".to_string(),
            viewers: 42,
            show: "public".to_string(),
            ..Default::default()
        }],
    };

    assert_eq!(
        serde_json::to_string(&result).unwrap(),
        r#"{"tag":"gaming","rooms":[{"username":"alice","subject":"hello","viewers":42,"show":"public"}]}"#
    );
}
