use super::*;
use crate::presentation::ConsoleOutput;

#[test]
fn removes_existing_models_and_ignores_missing_ones() {
    let mut watched = WatchedModels {
        models: vec!["alice".to_string(), "bob".to_string()],
    };
    let models = [
        ModelName::try_from("alice").unwrap(),
        ModelName::try_from("carol").unwrap(),
    ];

    let changed = remove_models(&mut watched, &models, &ConsoleOutput::new(false, true));

    assert!(changed);
    assert_eq!(watched.models, ["bob"]);
}

#[test]
fn rejects_invalid_model_before_accessing_persistence() {
    let error = eliminar_modelos(vec!["invalid model".to_string()], &ConsoleOutput::default())
        .expect_err("invalid model must fail");

    assert!(error.to_string().contains("Invalid model name"));
}
