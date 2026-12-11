use super::*;

#[tokio::test]
async fn doctor_preserves_existing_probe_file() {
    let root = std::env::temp_dir().join(format!(
        "cbrec_doctor_{}_{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap()
    ));
    let config = AppConfig::default();
    let path = config.get_output_path("alice", Some(&root));
    let dir = path.parent().unwrap();
    tokio::fs::create_dir_all(dir).await.unwrap();
    let existing = dir.join(".cbrec_doctor_write_test");
    tokio::fs::write(&existing, b"previous data").await.unwrap();

    probar_salida(&config, Some(&root)).await.unwrap();

    assert_eq!(tokio::fs::read(&existing).await.unwrap(), b"previous data");
    tokio::fs::remove_dir_all(root).await.unwrap();
}
