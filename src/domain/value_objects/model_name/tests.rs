use super::*;

#[test]
fn test_model_name_valid() {
    let result = ModelName::new("validmodel");
    assert!(result.is_ok());
    assert_eq!(result.unwrap().as_str(), "validmodel");
}

#[test]
fn test_model_name_with_underscore() {
    let result = ModelName::new("model_name_123");
    assert!(result.is_ok());
}

#[test]
fn test_model_name_uppercase_converts_to_lowercase() {
    let result = ModelName::new("ModelName");
    assert!(result.is_ok());
    assert_eq!(result.unwrap().as_str(), "modelname");
}

#[test]
fn test_model_name_empty_fails() {
    let result = ModelName::new("");
    assert!(result.is_err());
    assert!(matches!(
        result.unwrap_err(),
        DomainError::InvalidModelName(_)
    ));
}

#[test]
fn test_model_name_too_long_fails() {
    let long_name = "a".repeat(21);
    let result = ModelName::new(long_name);
    assert!(result.is_err());
}

#[test]
fn test_model_name_invalid_characters_fails() {
    let invalid_names = vec!["model@name", "model name", "model.name", "model-name"];

    for name in invalid_names {
        let result = ModelName::new(name);
        assert!(result.is_err(), "Expected {} to fail", name);
    }
}

#[test]
fn test_model_name_display() {
    let model = ModelName::new("alice_123").unwrap();
    assert_eq!(format!("{model}"), "alice_123");
    assert_eq!(model.to_string(), "alice_123");
}
