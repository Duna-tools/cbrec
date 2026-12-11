use super::*;
use crate::presentation::ConsoleOutput;

#[test]
fn adds_only_models_not_already_watched() {
    let mut watched = WatchedModels {
        models: vec!["alice".to_string()],
    };
    let models = [
        ModelName::try_from("alice").unwrap(),
        ModelName::try_from("bob").unwrap(),
    ];

    let changed = add_models(&mut watched, &models, &ConsoleOutput::new(false, true));

    assert!(changed);
    assert_eq!(watched.models, ["alice", "bob"]);
}

#[test]
fn rejects_invalid_model_before_accessing_persistence() {
    let error = agregar_modelos(vec!["invalid model".to_string()], &ConsoleOutput::default())
        .expect_err("invalid model must fail");

    assert!(error.to_string().contains("Invalid model name"));
}
