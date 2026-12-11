use super::*;

#[tokio::test]
async fn process_output_is_drained_but_retained_bytes_are_bounded() {
    let data = vec![b'x'; 200_000];
    let mut reader = data.as_slice();
    let output = read_process_output(&mut reader).await.unwrap();
    assert_eq!(output.len(), 64 * 1024);
    assert!(reader.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn ffmpeg_probe_cancellation_reaps_the_child() {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::temp_dir().join(format!(
        "cbrec_cancel_probe_{}_{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap()
    ));
    std::fs::write(&path, "#!/bin/sh\necho $$ > \"$0.pid\"\nexec sleep 6\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let marker = PathBuf::from(format!("{}.pid", path.display()));
    let (sender, receiver) = tokio::sync::watch::channel(false);
    let operation = obtener_version_ffmpeg(&path, true, receiver);
    tokio::pin!(operation);
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while !marker.exists() {
                tokio::select! {
                    result = &mut operation => panic!("el proceso termino antes de cancelar: {result:?}"),
                    _ = tokio::time::sleep(std::time::Duration::from_millis(10)) => {}
                }
            }
        }).await.unwrap();
    let pid = std::fs::read_to_string(&marker).unwrap();
    sender.send(true).unwrap();
    let result = tokio::time::timeout(std::time::Duration::from_secs(1), &mut operation)
        .await
        .unwrap();
    assert!(result.unwrap_err().to_string().contains("cancelada"));
    #[cfg(target_os = "linux")]
    assert!(!Path::new("/proc").join(pid.trim()).exists());
    #[cfg(not(target_os = "linux"))]
    let _ = pid;
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_file(marker).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn ffmpeg_probe_has_a_deadline() {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::temp_dir().join(format!(
        "cbrec_probe_{}_{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap()
    ));
    std::fs::write(&path, "#!/bin/sh\nexec sleep 6\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let (_sender, receiver) = tokio::sync::watch::channel(false);
    let result = obtener_version_ffmpeg(&path, true, receiver).await;
    std::fs::remove_file(&path).unwrap();
    assert!(
        result.is_err(),
        "la validacion debe agotar su plazo antes de seis segundos"
    );
}

#[test]
fn extraer_nombre_acepta_url_de_chaturbate() {
    let nombre = extract_model_name("https://chaturbate.com/_sofy_smith_/").unwrap();

    assert_eq!(nombre, "_sofy_smith_");
}

#[test]
fn normalizar_modelo_acepta_url_y_lowercase() {
    let nombre = normalizar_modelo("https://chaturbate.com/Alice_123/").unwrap();

    assert_eq!(nombre.as_str(), "alice_123");
}

#[test]
fn normalizar_modelo_acepta_subdominio_de_chaturbate() {
    let nombre = normalizar_modelo("HTTPS://en.chaturbate.com/Alice_123/").unwrap();

    assert_eq!(nombre.as_str(), "alice_123");
}

#[test]
fn normalizar_modelos_deduplica_despues_de_normalizar() {
    let (modelos, duplicados) = normalizar_modelos(vec![
        "Alice".into(),
        "https://chaturbate.com/alice/".into(),
        "bob".into(),
    ])
    .unwrap();

    let nombres: Vec<&str> = modelos.iter().map(|m| m.as_str()).collect();
    assert_eq!(nombres, vec!["alice", "bob"]);
    assert_eq!(duplicados, 1);
}

#[test]
fn normalizar_modelo_rechaza_url_sin_modelo_valido() {
    let resultado = normalizar_modelo("https://chaturbate.com/");

    assert!(resultado.is_err());
}

#[test]
fn normalizar_modelo_rechaza_url_de_otro_dominio() {
    let resultado = normalizar_modelo("https://example.com/alice/");

    assert!(resultado.is_err());
}

#[test]
fn normalizar_modelo_rechaza_dominio_parecido() {
    let resultado = normalizar_modelo("https://notchaturbate.com/alice/");

    assert!(resultado.is_err());
}

#[test]
fn resolver_ffmpeg_path_prefiere_ruta_explicita() {
    let ruta = resolver_ffmpeg_path(Some(PathBuf::from("/tmp/ffmpeg-custom")));

    assert_eq!(ruta, PathBuf::from("/tmp/ffmpeg-custom"));
}

#[test]
fn candidatos_ffmpeg_empaquetado_busca_junto_al_binario() {
    let dir = Path::new("/opt/cbrec");
    let nombre = nombre_binario_ffmpeg();
    let candidatos = candidatos_ffmpeg_empaquetado(dir);

    assert_eq!(candidatos[0], dir.join(nombre));
    assert_eq!(candidatos[1], dir.join("bin").join(nombre));
    assert_eq!(candidatos[2], dir.join("ffmpeg").join("bin").join(nombre));
}

#[test]
fn resumen_salida_ffmpeg_omite_salida_vacia() {
    assert_eq!(resumen_salida_ffmpeg(b"\n  \n"), None);
}

#[test]
fn resumen_salida_ffmpeg_limita_lineas() {
    let resumen = resumen_salida_ffmpeg(b"1\n2\n3\n4\n5\n").unwrap();
    assert_eq!(resumen, "1 | 2 | 3 | 4");
}

#[test]
fn version_ffmpeg_usa_primera_linea() {
    let version = version_ffmpeg(b"ffmpeg version 6.1 Copyright\nbuilt with gcc\n").unwrap();

    assert_eq!(version, "ffmpeg version 6.1 Copyright");
}

#[test]
fn version_ffmpeg_omite_salida_vacia() {
    assert_eq!(version_ffmpeg(b"\n\n"), None);
}

#[test]
fn resumen_y_version_de_ffmpeg_se_recortan() {
    let resumen = resumen_salida_ffmpeg("x".repeat(2000).as_bytes()).unwrap();
    assert!(resumen.ends_with("..."));
    assert!(resumen.chars().count() < 2000);

    let version = version_ffmpeg("v".repeat(200).as_bytes()).unwrap();
    assert_eq!(version.chars().count(), 163);
    assert!(version.ends_with("..."));
}

#[test]
fn normalizar_modelo_rechaza_url_mal_formada_o_sin_host() {
    assert!(normalizar_modelo("https://[::1").is_err());
    assert!(normalizar_modelo("https:///alice/").is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn ffmpeg_que_falla_o_no_existe_explica_el_motivo() {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::temp_dir().join(format!(
        "cbrec_probe_falla_{}_{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap()
    ));
    std::fs::write(&path, "#!/bin/sh\necho 'codec roto' >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let (_sender, receiver) = tokio::sync::watch::channel(false);

    let error = obtener_version_ffmpeg(&path, true, receiver.clone())
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "ffmpeg respondio con error: codec roto");
    std::fs::remove_file(&path).unwrap();

    // Sin ruta explícita se busca en PATH: el error debe sugerir --ffmpeg-path.
    let error = obtener_version_ffmpeg(Path::new("cbrec-ffmpeg-inexistente"), false, receiver)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("--ffmpeg-path"), "{error}");
}
