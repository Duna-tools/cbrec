use super::sanitize_external_text;

#[test]
fn external_text_cannot_inject_terminal_controls() {
    assert_eq!(sanitize_external_text("ok\n\u{1b}[31m"), "ok  [31m");
    assert_eq!(sanitize_external_text(&"a".repeat(121)).len(), 120);
}
#[test]
fn detailed_status_cannot_inject_terminal_controls() {
    use crate::presentation::{ConsoleOutput, Output};
    const CHILD_FLAG: &str = "CBREC_TEST_STATUS_OUTPUT";
    if std::env::var_os(CHILD_FLAG).is_some() {
        ConsoleOutput::default().mostrar_estado_modelo_detalle(
            "alice",
            "SESION",
            "private\u{1b}[31m\nFAKE",
        );
        return;
    }
    // Sin el nombre del crate: el ejemplo tui_fixture incluye este módulo en otra ruta.
    let (_, modulo) = module_path!().split_once("::").unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("{modulo}::detailed_status_cannot_inject_terminal_controls"),
            "--nocapture",
        ])
        .env(CHILD_FLAG, "1")
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        !stdout.contains('\u{1b}'),
        "El detalle remoto no debe controlar la terminal"
    );
    assert!(stdout.contains("private [31m FAKE"));
}

#[test]
fn quiet_mode_keeps_warnings_errors_and_results_but_hides_progress_chatter() {
    use crate::presentation::{ConsoleOutput, Output};
    use std::path::Path;
    const CHILD_FLAG: &str = "CBREC_TEST_QUIET_OUTPUT";
    if let Some(mode) = std::env::var_os(CHILD_FLAG) {
        let salida = ConsoleOutput::new(false, mode == "quiet");
        let ruta = Path::new("/tmp/alice.mp4");
        salida.advertir_limite_concurrencia(2, 5);
        salida.mostrar_error_sin_modelo();
        salida.advertir_modelos_duplicados(1);
        salida.advertir_modelos_sobre_limite(5, 2);
        salida.advertir_no_se_pudo_guardar_lista("disco lleno");
        salida.advertir_error_consulta_estado("alice", "429");
        salida.error_tarea_abortada("panic");
        salida.mostrar_inicio_detallado("alice", "best");
        salida.mostrar_inicio_resumido("alice", "best");
        salida.mostrar_verificando_disponibilidad();
        salida.mostrar_modelo_online_detallado();
        salida.mostrar_detalle_inicio_grabacion(ruta);
        salida.mostrar_inicio_verificacion("alice");
        salida.mostrar_calidades("alice", &[(Some(720), Some(2_500_000)), (None, None)]);
        salida.mostrar_progreso_grabacion("alice", 1024);
        salida.doctor_inicio();
        salida.doctor_ok("ffmpeg", "listo");
        salida.discovery_started("gaming", 3);
        salida.discovery_empty("gaming");
        salida.watch_inicio(&["alice", "bob"]);
        salida.watch_tick_online("alice");
        salida.watch_tick_offline("bob");
        salida.watch_inicio_grabacion("alice");
        salida.watch_fin_grabacion("alice", ruta);
        salida.watch_modelo_omitido("bob");
        salida.watch_proximo_check(30);
        salida.watch_deteniendo();
        return;
    }
    let run = |mode: &str| {
        let (_, modulo) = module_path!().split_once("::").unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!(
                    "{modulo}::quiet_mode_keeps_warnings_errors_and_results_but_hides_progress_chatter"
                ),
                "--nocapture",
            ])
            .env(CHILD_FLAG, mode)
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap() + &String::from_utf8(output.stderr).unwrap()
    };
    let normal = run("normal");
    let quiet = run("quiet");
    for always in [
        "El limite recomendado es 2",
        "Debes especificar un modelo",
        "Se omitieron 1 modelo(s) duplicados",
        "disco lleno",
        "Error al consultar estado: 429",
        "ONLINE detectado",
        "Grabacion finalizada",
        "Omitido por el usuario",
        "Deteniendo daemon watch",
    ] {
        assert!(normal.contains(always), "falta {always:?} en modo normal");
        assert!(
            quiet.contains(always),
            "falta {always:?} en modo silencioso"
        );
    }
    for chatter in ["Monitorizando", "Próximo ciclo", "offline"] {
        assert!(normal.contains(chatter), "falta {chatter:?} en modo normal");
        assert!(
            !quiet.contains(chatter),
            "{chatter:?} debe ocultarse en modo silencioso"
        );
    }
    assert!(normal.contains("720p(2500kbps)") && normal.contains("desconocida"));
}
