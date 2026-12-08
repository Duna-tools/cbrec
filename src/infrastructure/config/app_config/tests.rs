use super::*;

#[test]
fn shipped_config_example_is_valid() {
    let mut config = AppConfig::default();
    config
        .aplicar_toml(include_str!("../../../../config/config.toml.example"))
        .unwrap();
    assert!(config.normalizar_valores().is_empty());
}

#[test]
fn watch_config_defaults_son_razonables() {
    let cfg = WatchConfig::default();
    assert_eq!(cfg.poll_interval_secs, 60);
    assert_eq!(cfg.poll_interval_idle_secs, 300);
    assert_eq!(cfg.idle_threshold_mins, 30);
    assert_eq!(cfg.max_simultaneous, 3);
    assert_eq!(cfg.ask_timeout_secs, 5);
    assert!(cfg.desktop_notify);
    assert_eq!(cfg.notif_titulo, "cbrec");
    assert_eq!(cfg.notif_cuerpo, "{modelo}");
}

#[test]
fn auth_config_por_defecto_sin_cookie() {
    let cfg = AuthConfig::default();
    assert!(cfg.session_cookie.is_none());
}

#[test]
fn app_config_parcial_mantiene_defaults() {
    let mut cfg = AppConfig::default();
    let min_file_size_default = cfg.min_file_size;
    let min_free_space_default = cfg.min_free_space;
    let poll_idle_default = cfg.watch.poll_interval_idle_secs;

    cfg.aplicar_toml(
        r#"
[watch]
poll_interval_secs = 15

[auth]
session_cookie = "PHPSESSID=abc"
"#,
    )
    .expect("config válida");

    assert_eq!(cfg.watch.poll_interval_secs, 15);
    assert_eq!(cfg.watch.poll_interval_idle_secs, poll_idle_default);
    assert_eq!(cfg.min_file_size, min_file_size_default);
    assert_eq!(cfg.min_free_space, min_free_space_default);
    assert_eq!(cfg.auth.session_cookie.as_deref(), Some("PHPSESSID=abc"));
}

#[test]
fn app_config_aplica_valores_del_archivo() {
    let mut cfg = AppConfig::default();

    cfg.aplicar_toml(
        r#"
[general]
output_root = "/tmp/cbrec-videos"
min_file_size = 1024
min_free_space = 2048

[naming]
template = "{model}.mp4"

[watch]
poll_interval_secs = 10
poll_interval_idle_secs = 120
idle_threshold_mins = 5
max_simultaneous = 2
cooldown_tras_fallo_secs = 30
ask_timeout_secs = 8
desktop_notify = false
notif_titulo = "titulo"
notif_cuerpo = "cuerpo {modelo}"
"#,
    )
    .expect("config válida");

    assert_eq!(cfg.output_root, PathBuf::from("/tmp/cbrec-videos"));
    assert_eq!(cfg.min_file_size, 1024);
    assert_eq!(cfg.min_free_space, 2048);
    assert_eq!(cfg.naming_template, "{model}.mp4");
    assert_eq!(cfg.watch.poll_interval_secs, 10);
    assert_eq!(cfg.watch.poll_interval_idle_secs, 120);
    assert_eq!(cfg.watch.idle_threshold_mins, 5);
    assert_eq!(cfg.watch.max_simultaneous, 2);
    assert_eq!(cfg.watch.cooldown_tras_fallo_secs, 30);
    assert_eq!(cfg.watch.ask_timeout_secs, 8);
    assert!(!cfg.watch.desktop_notify);
    assert_eq!(cfg.watch.notif_titulo, "titulo");
    assert_eq!(cfg.watch.notif_cuerpo, "cuerpo {modelo}");
}

#[test]
fn app_config_toml_invalido_no_modifica_config() {
    let mut cfg = AppConfig::default();
    let min_file_size_default = cfg.min_file_size;
    let poll_default = cfg.watch.poll_interval_secs;

    assert!(cfg.aplicar_toml("[general").is_err());

    assert_eq!(cfg.min_file_size, min_file_size_default);
    assert_eq!(cfg.watch.poll_interval_secs, poll_default);
}

#[test]
fn app_config_load_from_path_reporta_config_invalida() {
    let path = ruta_temporal("config.toml");
    fs::write(&path, "[general").expect("crea config invalida");

    let loaded = AppConfig::load_from_path(Some(path.clone()));

    assert_eq!(
        loaded.config.min_file_size,
        AppConfig::default().min_file_size
    );
    assert!(matches!(
        loaded.warnings.as_slice(),
        [ConfigWarning::ConfigInvalida { .. }]
    ));
    let _ = fs::remove_file(path);
}

#[test]
fn app_config_load_from_path_ajusta_valores_peligrosos() {
    let path = ruta_temporal("config.toml");
    fs::write(
        &path,
        r#"
[general]
min_file_size = 0

[naming]
template = "../{model}.mp4"

[watch]
poll_interval_secs = 0
poll_interval_idle_secs = 1
idle_threshold_mins = 0
max_simultaneous = 99
cooldown_tras_fallo_secs = 0
ask_timeout_secs = 0

[auth]
session_cookie = "   "
"#,
    )
    .expect("crea config peligrosa");

    let loaded = AppConfig::load_from_path(Some(path.clone()));
    let defaults = AppConfig::default();

    assert_eq!(loaded.config.min_file_size, defaults.min_file_size);
    assert_eq!(loaded.config.naming_template, defaults.naming_template);
    assert_eq!(
        loaded.config.watch.poll_interval_secs,
        defaults.watch.poll_interval_secs
    );
    assert_eq!(
        loaded.config.watch.poll_interval_idle_secs,
        loaded.config.watch.poll_interval_secs
    );
    assert_eq!(
        loaded.config.watch.idle_threshold_mins,
        defaults.watch.idle_threshold_mins
    );
    assert_eq!(
        loaded.config.watch.max_simultaneous,
        defaults.watch.max_simultaneous
    );
    assert_eq!(
        loaded.config.watch.cooldown_tras_fallo_secs,
        defaults.watch.cooldown_tras_fallo_secs
    );
    assert_eq!(
        loaded.config.watch.ask_timeout_secs,
        defaults.watch.ask_timeout_secs
    );
    assert!(loaded.config.auth.session_cookie.is_none());
    assert!(loaded
        .warnings
        .iter()
        .any(|w| matches!(w, ConfigWarning::ValorAjustado { .. })));
    let _ = fs::remove_file(path);
}

#[test]
fn app_config_normaliza_cookie_con_espacios() {
    let path = ruta_temporal("config.toml");
    fs::write(
        &path,
        r#"
[auth]
session_cookie = "  PHPSESSID=abc  "
"#,
    )
    .expect("crea config con cookie");

    let loaded = AppConfig::load_from_path(Some(path.clone()));

    assert_eq!(
        loaded.config.auth.session_cookie.as_deref(),
        Some("PHPSESSID=abc")
    );
    let _ = fs::remove_file(path);
}

#[test]
fn expandir_tilde_deja_rutas_normales_igual() {
    assert_eq!(
        expandir_tilde("/tmp/cbrec-videos"),
        PathBuf::from("/tmp/cbrec-videos")
    );
}

#[test]
fn watched_models_add_dedup() {
    let mut w = WatchedModels::default();
    assert!(w.add("alice"));
    assert!(!w.add("alice"));
    assert_eq!(w.models.len(), 1);
}

#[test]
fn watched_models_remove() {
    let mut w = WatchedModels {
        models: vec!["alice".into(), "bob".into()],
    };
    assert!(w.remove("alice"));
    assert!(!w.remove("carol"));
    assert_eq!(w.models, vec!["bob"]);
}

#[test]
fn watched_models_serializa_y_deserializa() {
    let watched = WatchedModels {
        models: vec!["alice".into(), "bob".into()],
    };

    let contenido = toml::to_string(&watched).expect("serializa watched.toml");
    let parsed = toml::from_str::<WatchedModels>(&contenido).expect("parsea watched.toml");

    assert_eq!(parsed.models, vec!["alice", "bob"]);
}

#[test]
fn watched_models_save_to_path_escribe_archivo_valido() {
    let path = ruta_temporal("watched.toml");
    let watched = WatchedModels {
        models: vec!["alice".into()],
    };

    watched.save_to_path(&path).expect("guarda watched.toml");
    let contenido = fs::read_to_string(&path).expect("lee watched.toml");
    let parsed = toml::from_str::<WatchedModels>(&contenido).expect("parsea watched.toml");

    assert_eq!(parsed.models, vec!["alice"]);
    let _ = fs::remove_file(path);
}

#[test]
fn watched_models_save_to_path_reemplaza_archivo_existente() {
    let path = ruta_temporal("watched.toml");
    fs::write(&path, "models = [\"viejo\"]\n").expect("crea archivo anterior");
    let watched = WatchedModels {
        models: vec!["nuevo".into()],
    };

    watched.save_to_path(&path).expect("reemplaza watched.toml");
    let contenido = fs::read_to_string(&path).expect("lee watched.toml");

    assert!(contenido.contains("nuevo"));
    assert!(!contenido.contains("viejo"));
    let _ = fs::remove_file(path);
}

#[test]
fn watched_models_update_in_path_guarda_con_lock() {
    let path = ruta_temporal("watched.toml");

    WatchedModels::update_in_path(&path, |watched| {
        let cambio = watched.add("alice");
        ((), cambio)
    })
    .expect("actualiza watched.toml");

    let contenido = fs::read_to_string(&path).expect("lee watched.toml");
    assert!(contenido.contains("alice"));
    assert!(!ruta_lock_para(&path).exists());
    let _ = fs::remove_file(path);
}

#[test]
fn watched_lock_bloqueado_falla_sin_esperar_en_tests() {
    let path = ruta_temporal("watched.toml");
    let lock_path = ruta_lock_para(&path);
    fs::write(&lock_path, "pid=123\n").expect("crea lock");

    let error = WatchedLock::acquire_with(&path, Duration::ZERO, Duration::from_secs(300))
        .expect_err("lock activo bloquea");

    assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
    let _ = fs::remove_file(lock_path);
}

#[test]
fn watched_lock_vencido_se_recupera() {
    let path = ruta_temporal("watched.toml");
    let lock_path = ruta_lock_para(&path);
    fs::write(&lock_path, "pid=123\n").expect("crea lock");

    let lock = WatchedLock::acquire_with(&path, Duration::from_secs(1), Duration::ZERO)
        .expect("recupera lock vencido");

    assert!(lock_path.exists());
    drop(lock);
    assert!(!lock_path.exists());
}

#[test]
fn lock_vencido_respeta_edad_y_reloj_futuro() {
    let ahora = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
    let viejo = ahora - Duration::from_secs(301);
    let reciente = ahora - Duration::from_secs(299);
    let futuro = ahora + Duration::from_secs(1);

    assert!(lock_vencido(viejo, ahora, Duration::from_secs(300)));
    assert!(!lock_vencido(reciente, ahora, Duration::from_secs(300)));
    assert!(!lock_vencido(futuro, ahora, Duration::from_secs(300)));
}

#[test]
fn watched_models_load_from_path_respalda_archivo_invalido() {
    let path = ruta_temporal("watched.toml");
    fs::write(&path, "models = [").expect("crea watched invalido");

    let loaded = WatchedModels::load_from_path(&path);

    assert!(loaded.watched.models.is_empty());
    assert!(!path.exists());
    let backup_path = match loaded.warnings.as_slice() {
        [ConfigWarning::WatchedInvalidoRespaldado { backup_path, .. }] => backup_path.clone(),
        other => panic!("warning inesperado: {other:?}"),
    };
    assert!(backup_path.exists());
    let _ = fs::remove_file(backup_path);
}

#[test]
fn app_config_normaliza_session_cookie_con_crlf() {
    let mut cfg = AppConfig::default();
    cfg.aplicar_toml(
        r#"
[auth]
session_cookie = "PHPSESSID=abc\r\nInjected: header"
"#,
    )
    .expect("toml valido");

    let warnings = cfg.normalizar_valores();
    assert!(cfg.auth.session_cookie.is_none());
    assert!(warnings.iter().any(|w| matches!(
        w,
        ConfigWarning::ValorAjustado {
            campo: "auth.session_cookie",
            ..
        }
    )));
}

fn ruta_temporal(nombre: &str) -> PathBuf {
    let nombre = nombre.replace('.', "_");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    std::env::temp_dir().join(format!("cbrec_config_test_{}_{}", nombre, nanos))
}

#[test]
fn watchlist_read_error_does_not_invoke_mutator() {
    let root = ruta_temporal("read_error");
    let path = root.join("watched.toml");
    fs::create_dir_all(&path).unwrap();
    let result = WatchedModels::update_in_path(&path, |_| -> ((), bool) {
        panic!("no debe modificarse una lista ilegible")
    });
    assert!(result.is_err());
    assert!(path.is_dir());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn concurrent_watchlist_updates_keep_both_entries() {
    let root = ruta_temporal("concurrent_updates");
    let path = root.join("watched.toml");
    std::thread::scope(|scope| {
        for name in ["alice", "bob"] {
            let path = &path;
            scope.spawn(move || {
                WatchedModels::update_in_path(path, |models| ((), models.add(name))).unwrap()
            });
        }
    });
    let result = WatchedModels::load_from_path(&path);
    assert_eq!(result.watched.models.len(), 2);
    assert!(result.watched.models.iter().any(|model| model == "alice"));
    assert!(result.watched.models.iter().any(|model| model == "bob"));
    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn watchlist_backup_failure_preserves_invalid_original() {
    let root = ruta_temporal("backup_failure");
    fs::create_dir_all(&root).unwrap();
    // El respaldo supera NAME_MAX; el original y su lock siguen teniendo nombres válidos.
    let path = root.join(format!("{}.toml", "w".repeat(220)));
    let original = b"models = [";
    fs::write(&path, original).unwrap();
    let result = WatchedModels::update_in_path(&path, |_| -> ((), bool) {
        panic!("no debe modificarse una lista sin respaldo");
    });
    assert!(result.is_err());
    assert_eq!(fs::read(path).unwrap(), original);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn config_warnings_explain_what_happened_and_what_is_used_instead() {
    let respaldo = ConfigWarning::WatchedInvalidoRespaldado {
        path: PathBuf::from("/c/watched.toml"),
        backup_path: PathBuf::from("/c/watched.toml.bak"),
        error: "linea 1".into(),
    }
    .to_string();
    assert!(respaldo.contains("/c/watched.toml invalido: linea 1"));
    assert!(respaldo.contains("Respaldo creado en /c/watched.toml.bak"));

    let ajustado = ConfigWarning::ValorAjustado {
        campo: "jobs",
        valor: "0".into(),
        reemplazo: "1".into(),
        motivo: "debe ser mayor que cero",
    }
    .to_string();
    assert_eq!(
        ajustado,
        "jobs=0 invalido: debe ser mayor que cero. Usando 1"
    );
}
