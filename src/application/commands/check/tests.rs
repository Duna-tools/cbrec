use super::*;

#[test]
fn model_check_json_uses_stable_status_names() {
    let result = ModelCheck {
        model: "alice".to_string(),
        status: CheckStatus::RequiresSession,
        detail: Some("private".to_string()),
    };

    assert_eq!(
        serde_json::to_string(&result).unwrap(),
        r#"{"model":"alice","status":"requires_session","detail":"private"}"#
    );
}
