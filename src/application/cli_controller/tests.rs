use super::*;
use clap::Parser;

#[tokio::test]
async fn ejecutar_cli_sin_modelos_devuelve_error_sin_salir_del_proceso() {
    let cli = Cli::parse_from(["cbrec"]);
    let client = ChaturbateClient::new().expect("crea cliente");

    let resultado = ejecutar_cli(cli, AppConfig::default(), Vec::new(), client).await;

    let error = resultado.expect_err("sin modelos debe fallar");
    assert_eq!(error.to_string(), "sin modelo");
}

#[tokio::test]
async fn ejecutar_cli_rechaza_duracion_cero() {
    let cli = Cli::parse_from(["cbrec", "--duration", "0", "alice"]);
    let client = ChaturbateClient::new().expect("crea cliente");

    let resultado = ejecutar_cli(cli, AppConfig::default(), Vec::new(), client).await;

    let error = resultado.expect_err("duracion cero debe fallar");
    assert_eq!(error.to_string(), "La duracion debe ser mayor a 0");
}

#[test]
fn resolver_session_cookie_prefiere_cli_sobre_entorno_y_config() {
    let cookie = resolver_session_cookie_desde(
        Some(" PHPSESSID=cli ".to_string()),
        Some("PHPSESSID=env".to_string()),
        Some("PHPSESSID=config".to_string()),
    );

    assert_eq!(cookie.0.as_deref(), Some("PHPSESSID=cli"));
    assert!(cookie.1);
}

#[test]
fn resolver_session_cookie_usa_entorno_antes_que_config() {
    let cookie = resolver_session_cookie_desde(
        None,
        Some(" PHPSESSID=env ".to_string()),
        Some("PHPSESSID=config".to_string()),
    );

    assert_eq!(cookie.0.as_deref(), Some("PHPSESSID=env"));
    assert!(!cookie.1);
}

#[test]
fn resolver_session_cookie_ignora_entorno_vacio() {
    let cookie = resolver_session_cookie_desde(
        None,
        Some("   ".to_string()),
        Some("PHPSESSID=config".to_string()),
    );

    assert_eq!(cookie.0.as_deref(), Some("PHPSESSID=config"));
    assert!(!cookie.1);
}

#[test]
fn resolver_session_cookie_devuelve_cookie_cli_normalizada() {
    let cookie = resolver_session_cookie(
        Some(" PHPSESSID=cli ".to_string()),
        None,
        &ConsoleOutput::default(),
    );

    assert_eq!(cookie.as_deref(), Some("PHPSESSID=cli"));
}

#[test]
fn browser_session_rechaza_comandos_que_no_consumen_cookie() {
    let result = validar_comando_con_sesion(&Some(Commands::Doctor));

    assert!(result.is_err());
}

#[test]
fn resolver_session_cookie_rechaza_crlf_y_controles() {
    let cookie = resolver_session_cookie(
        Some("PHPSESSID=abc\r\nInjected-Header: evil".to_string()),
        None,
        &ConsoleOutput::default(),
    );

    assert_eq!(cookie, None);
}
