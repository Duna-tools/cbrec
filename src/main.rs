use cbrec::application::ejecutar_cli;
use cbrec::infrastructure::{AppConfig, ChaturbateClient};
use cbrec::presentation::Cli;
use clap::Parser;

fn main() -> anyhow::Result<()> {
    devolver_memoria_al_sistema();
    principal()
}

// Un solo hilo: el trabajo es esperar red y disco. Medido en emisiones reales, baja la memoria
// propia de ~5,4 MiB a ~2,4 MiB y los hilos de 14 a 2. Lo que bloquea va a spawn_blocking.
#[tokio::main(flavor = "current_thread")]
async fn principal() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let loaded_config = AppConfig::load_with_warnings();
    let client = ChaturbateClient::new()?;

    ejecutar_cli(cli, loaded_config.config, loaded_config.warnings, client).await?;

    Ok(())
}

/// glibc se queda la memoria de bloques grandes ya liberados (miniaturas, segmentos HLS) y no la
/// devuelve. Fijar el umbral de mmap la devuelve: medido, el TUI baja de 13,4 a 4,1 MiB y la
/// grabación de 3,2 a 1,2 MiB (FFmpeg hereda el ajuste: de 29 a 20 MiB). Sin `unsafe` solo puede
/// fijarse antes de arrancar, así que el proceso se reemplaza una vez a sí mismo (mismo PID).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn devolver_memoria_al_sistema() {
    use std::os::unix::process::CommandExt;
    // Ya aplicado, o el usuario eligió sus propios ajustes: se respetan.
    if std::env::var_os("GLIBC_TUNABLES").is_some() {
        return;
    }
    let Ok(ejecutable) = std::env::current_exe() else {
        return;
    };
    // exec solo vuelve si falla (p. ej. binario reemplazado): se sigue sin el ajuste.
    let _ = std::process::Command::new(ejecutable)
        .args(std::env::args_os().skip(1))
        .env("GLIBC_TUNABLES", "glibc.malloc.mmap_threshold=131072")
        .exec();
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn devolver_memoria_al_sistema() {}
