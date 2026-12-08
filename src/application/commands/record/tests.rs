use super::*;
use crate::presentation::ConsoleOutput;

#[tokio::test]
async fn pre_cancelled_batch_does_not_start_recording() {
    let (_cancel_tx, cancel_rx) = tokio::sync::watch::channel(true);
    let parameters = ParametrosGrabacion {
        raiz_salida: None,
        quality: VideoQuality::Best,
        limite_concurrencia: 4096,
        min_file_size: None,
        cancel_rx,
        salida: Arc::new(ConsoleOutput::new(false, true)),
    };

    let result = grabar_modelos(
        ChaturbateClient::new().expect("create client"),
        AppConfig::default(),
        vec!["alice".to_string()],
        parameters,
    )
    .await;

    assert!(result.is_ok());
}

#[tokio::test]
async fn queue_accepts_all_models_before_workers_start() {
    let models = [
        "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf",
    ]
    .into_iter()
    .map(|name| ModelName::try_from(name).expect("valid model name"))
    .collect::<Vec<_>>();
    let (sender, mut receiver) = mpsc::channel::<ModelName>(model_queue_capacity(models.len()));

    for model in models {
        tokio::time::timeout(Duration::from_millis(50), sender.send(model))
            .await
            .expect("the complete finite input must fit before workers start")
            .expect("the receiver remains open");
    }
    drop(sender);

    let mut received = 0;
    while receiver.recv().await.is_some() {
        received += 1;
    }
    assert_eq!(received, 7);
}
