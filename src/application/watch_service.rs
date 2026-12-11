use crate::application::recording::{
    descargar_grabacion, detener_tarea_progreso, preparar_ruta_grabacion, write_recording_metadata,
    RecordingProgress, ResultadoGrabacion,
};
use crate::domain::errors::DomainError;
use crate::domain::repositories::StreamRepository;
use crate::domain::value_objects::{EstadoModelo, ModelName, StreamUrl, VideoQuality};
use crate::infrastructure::{AppConfig, ChaturbateClient, InfrastructureError, WatchConfig};
use crate::presentation::Output;
use async_trait::async_trait;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch, Mutex, Semaphore};
use tokio::task::{Id, JoinSet};

const MAX_CONCURRENT_STATUS_CHECKS: usize = 5;
type RecordingCompletion = (String, Option<PathBuf>, bool);

pub(crate) struct WatchParams<R = ChaturbateClient> {
    pub client: Arc<R>,
    pub config: Arc<AppConfig>,
    pub modelos: Vec<ModelName>,
    pub ask: bool,
    pub raiz_salida: Option<PathBuf>,
    pub quality: VideoQuality,
    pub limite_concurrencia: usize,
    pub min_file_size: Option<u64>,
    pub cancel_rx: watch::Receiver<bool>,
    pub salida: Arc<dyn Output>,
    pub prompter: Arc<dyn WatchPrompter>,
}

#[async_trait]
#[allow(
    clippy::double_must_use,
    reason = "async_trait generates the redundant must_use attribute"
)]
pub(crate) trait WatchPrompter: Send + Sync {
    async fn confirmar_grabacion(&self, modelo: &str, cfg: &WatchConfig) -> bool;
}

#[derive(Default)]
pub(crate) struct ConsoleWatchPrompter {
    input: Mutex<Option<mpsc::Receiver<String>>>,
}

#[async_trait]
impl WatchPrompter for ConsoleWatchPrompter {
    async fn confirmar_grabacion(&self, modelo: &str, cfg: &WatchConfig) -> bool {
        let mut input = self.input.lock().await;
        let input = input.get_or_insert_with(|| {
            let (sender, receiver) = mpsc::channel(1);
            // A dedicated thread avoids Tokio stdin blocking runtime shutdown.
            std::thread::spawn(move || loop {
                let mut line = String::new();
                match std::io::stdin().read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if sender.blocking_send(line).is_err() {
                            break;
                        }
                    }
                }
            });
            receiver
        });
        preguntar_con_timeout(modelo, cfg, input).await
    }
}

pub(crate) async fn ejecutar_watch(params: WatchParams) -> anyhow::Result<()> {
    ejecutar_watch_con_repo(params).await
}

fn handle_recording_completion(
    result: Result<(Id, RecordingCompletion), tokio::task::JoinError>,
    task_models: &mut HashMap<Id, String>,
    states: &mut HashMap<String, EstadoModelo>,
    blocked_until: &mut HashMap<String, Instant>,
    failure_cooldown: Duration,
    output: &dyn Output,
) {
    let (model, final_path, failed) = match result {
        Ok((id, completion)) => {
            task_models.remove(&id);
            completion
        }
        Err(error) => {
            output.error_tarea_abortada(&error.to_string());
            let Some(model) = task_models.remove(&error.id()) else {
                return;
            };
            (model, None, true)
        }
    };

    if let Some(path) = final_path {
        output.watch_fin_grabacion(&model, &path);
    }
    if failed {
        blocked_until.insert(model.clone(), instante_tras(failure_cooldown));
    }
    states.insert(model, EstadoModelo::Offline);
}

async fn ejecutar_watch_con_repo<R>(params: WatchParams<R>) -> anyhow::Result<()>
where
    R: StreamRepository<Error = InfrastructureError> + 'static,
{
    let WatchParams {
        client,
        config,
        modelos,
        ask,
        raiz_salida,
        quality,
        limite_concurrencia,
        min_file_size,
        cancel_rx,
        salida,
        prompter,
    } = params;

    let nombres: Vec<&str> = modelos.iter().map(|m| m.as_str()).collect();
    salida.watch_inicio(&nombres);

    let mut estados: HashMap<String, EstadoModelo> = modelos
        .iter()
        .map(|m| (m.as_str().to_string(), EstadoModelo::Offline))
        .collect();

    let mut omitidos: HashSet<String> = HashSet::new();
    let mut invalidos: HashSet<String> = HashSet::new();
    let mut bloqueados_hasta: HashMap<String, Instant> = HashMap::new();
    let mut waiting: HashSet<String> = HashSet::new();
    let mut grabaciones: JoinSet<(String, Option<PathBuf>, bool)> = JoinSet::new();
    let mut task_models = HashMap::new();

    let mut ultima_actividad = Instant::now()
        .checked_sub(Duration::from_secs(
            config.watch.idle_threshold_mins * 60 + 1,
        ))
        .unwrap_or_else(Instant::now);

    'watch: loop {
        while let Some(result) = grabaciones.try_join_next_with_id() {
            handle_recording_completion(
                result,
                &mut task_models,
                &mut estados,
                &mut bloqueados_hasta,
                Duration::from_secs(config.watch.cooldown_tras_fallo_secs),
                salida.as_ref(),
            );
        }

        if *cancel_rx.borrow() {
            break;
        }

        let mut slots_disponibles = calcular_slots_disponibles(&estados, limite_concurrencia);
        let cooldown = Duration::from_secs(config.watch.cooldown_tras_fallo_secs);
        let prioritize_waiting = slots_disponibles > 0
            && waiting.iter().any(|name| {
                debe_consultar_modelo(name, &estados, &omitidos, &invalidos, &bloqueados_hasta)
            });

        // Checks de estado en paralelo acotados por semaforo
        let semaforo = Arc::new(Semaphore::new(MAX_CONCURRENT_STATUS_CHECKS));
        let mut checks: JoinSet<(String, Result<Option<StreamUrl>, InfrastructureError>)> =
            JoinSet::new();

        for modelo in &modelos {
            let nombre = modelo.as_str().to_string();
            // Se guardan candidatos, nunca URLs que podrían caducar mientras esperan.
            if prioritize_waiting && !waiting.contains(&nombre) {
                continue;
            }
            if !debe_consultar_modelo(&nombre, &estados, &omitidos, &invalidos, &bloqueados_hasta) {
                continue;
            }
            let client_c = Arc::clone(&client);
            let sem = Arc::clone(&semaforo);
            let m = modelo.clone();
            checks.spawn(async move {
                let _permit = sem.acquire().await.ok();
                (m.as_str().to_string(), client_c.get_stream_url(&m).await)
            });
        }

        loop {
            let completed = tokio::select! {
                result = checks.join_next() => result,
                completed = grabaciones.join_next_with_id(), if !grabaciones.is_empty() => {
                    if let Some(result) = completed {
                        handle_recording_completion(
                            result,
                            &mut task_models,
                            &mut estados,
                            &mut bloqueados_hasta,
                            cooldown,
                            salida.as_ref(),
                        );
                        slots_disponibles = calcular_slots_disponibles(&estados, limite_concurrencia);
                    }
                    continue;
                }
                _ = esperar_cancelacion(cancel_rx.clone()) => break 'watch,
            };
            let Some(completed) = completed else { break };
            let (nombre, resultado) = match completed {
                Ok(result) => result,
                Err(error) => {
                    salida.error_tarea_abortada(&error.to_string());
                    continue;
                }
            };
            waiting.remove(&nombre);
            let stream_url = match resultado {
                Ok(Some(url)) => {
                    ultima_actividad = Instant::now();
                    salida.watch_tick_online(&nombre);
                    url
                }
                Ok(None) => {
                    salida.watch_tick_offline(&nombre);
                    continue;
                }
                Err(InfrastructureError::Domain(DomainError::ModelNotFound(_))) => {
                    salida.error_fallo_grabacion(
                        &nombre,
                        "modelo no encontrado, eliminado de monitoreo",
                    );
                    invalidos.insert(nombre);
                    continue;
                }
                Err(e) => {
                    salida.advertir_error_consulta_estado(&nombre, &e.to_string());
                    bloqueados_hasta.insert(
                        nombre,
                        instante_tras(cooldown_para_error_consulta(&e, cooldown)),
                    );
                    continue;
                }
            };

            // Cada modelo puede iniciar sin esperar las demás consultas.
            if *cancel_rx.borrow() {
                break 'watch;
            }
            if slots_disponibles == 0 {
                waiting.insert(nombre);
                continue;
            }

            if ask {
                let accepted = tokio::select! {
                    answer = prompter.confirmar_grabacion(&nombre, &config.watch) => answer,
                    _ = esperar_cancelacion(cancel_rx.clone()) => break 'watch,
                };
                if !accepted {
                    salida.watch_modelo_omitido(&nombre);
                    omitidos.insert(nombre);
                    continue;
                }
            }

            salida.watch_inicio_grabacion(&nombre);
            estados.insert(nombre.clone(), EstadoModelo::Grabando);
            slots_disponibles = slots_disponibles.saturating_sub(1);

            let client_clone = Arc::clone(&client);
            let config_clone = Arc::clone(&config);
            let salida_clone = Arc::clone(&salida);
            let raiz_clone = raiz_salida.clone();
            let cancel_clone = cancel_rx.clone();
            let nombre_clone = nombre.clone();

            let task = grabaciones.spawn(async move {
                if *cancel_clone.borrow() {
                    return (nombre_clone, None, false);
                }

                let ruta_base =
                    config_clone.get_output_path(nombre_clone.as_str(), raiz_clone.as_deref());
                let ruta = match preparar_ruta_grabacion(ruta_base).await {
                    Ok(ruta) => ruta,
                    Err(e) => {
                        salida_clone.error_fallo_grabacion(&nombre_clone, &e.to_string());
                        return (nombre_clone, None, true);
                    }
                };

                let salida_p = Arc::clone(&salida_clone);
                let nombre_p = nombre_clone.clone();
                let output_path = ruta.clone();
                let progress_task = RecordingProgress(tokio::spawn(async move {
                    loop {
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        if let Ok(meta) = tokio::fs::metadata(&output_path).await {
                            salida_p.mostrar_progreso_grabacion(&nombre_p, meta.len());
                        }
                    }
                }));

                let started_at = chrono::Utc::now();
                let modelo = match ModelName::try_from(nombre_clone.as_str()) {
                    Ok(modelo) => modelo,
                    Err(e) => {
                        detener_tarea_progreso(progress_task).await;
                        salida_clone.error_fallo_grabacion(&nombre_clone, &e.to_string());
                        return (nombre_clone, None, true);
                    }
                };
                let result = descargar_grabacion(
                    client_clone.as_ref(),
                    &modelo,
                    &stream_url,
                    ruta,
                    quality,
                    min_file_size,
                )
                .await;
                detener_tarea_progreso(progress_task).await;

                if let Ok(recording) = &result {
                    if let Err(e) =
                        write_recording_metadata(recording, &nombre_clone, quality, started_at)
                            .await
                    {
                        salida_clone.error_fallo_grabacion(&nombre_clone, &e.to_string());
                        return (nombre_clone, None, true);
                    }
                }

                match result {
                    Ok(ResultadoGrabacion::Guardado(p)) => (nombre_clone, Some(p), false),
                    Ok(ResultadoGrabacion::Pequeno(p, _)) => (nombre_clone, Some(p), false),
                    Ok(ResultadoGrabacion::Interrupted(_, error)) => {
                        salida_clone.error_fallo_grabacion(&nombre_clone, &error);
                        (nombre_clone, None, true)
                    }
                    Ok(ResultadoGrabacion::Cancelado) => (nombre_clone, None, false),
                    Err(e) => {
                        salida_clone.error_fallo_grabacion(&nombre_clone, &e.to_string());
                        (nombre_clone, None, true)
                    }
                }
            });
            task_models.insert(task.id(), nombre);
        }

        if prioritize_waiting && slots_disponibles > 0 {
            continue 'watch;
        }

        let tiempo_idle = ultima_actividad.elapsed();
        let umbral_idle = Duration::from_secs(config.watch.idle_threshold_mins * 60);
        let intervalo_secs = if tiempo_idle >= umbral_idle {
            config.watch.poll_interval_idle_secs
        } else {
            config.watch.poll_interval_secs
        };

        salida.watch_proximo_check(intervalo_secs);

        let poll_delay = tokio::time::sleep(Duration::from_secs(intervalo_secs));
        tokio::pin!(poll_delay);
        loop {
            tokio::select! {
                _ = &mut poll_delay => break,
                completed = grabaciones.join_next_with_id(), if !grabaciones.is_empty() => {
                    if let Some(result) = completed {
                        handle_recording_completion(
                            result,
                            &mut task_models,
                            &mut estados,
                            &mut bloqueados_hasta,
                            Duration::from_secs(config.watch.cooldown_tras_fallo_secs),
                            salida.as_ref(),
                        );
                        if waiting.iter().any(|name| debe_consultar_modelo(name, &estados, &omitidos, &invalidos, &bloqueados_hasta)) {
                            break;
                        }
                    }
                }
                _ = esperar_cancelacion(cancel_rx.clone()) => {
                    break 'watch;
                }
            }
        }
    }

    salida.watch_deteniendo();
    finalizar_grabaciones(&mut grabaciones, salida.as_ref()).await;
    Ok(())
}

async fn preguntar_con_timeout(
    modelo: &str,
    cfg: &WatchConfig,
    input: &mut mpsc::Receiver<String>,
) -> bool {
    if cfg.desktop_notify {
        let cuerpo = cfg.notif_cuerpo.replace("{modelo}", modelo);
        let _ = tokio::process::Command::new("notify-send")
            .args(["--urgency=low", &cfg.notif_titulo, &cuerpo])
            .spawn();
    }

    print!(
        "[{}] ¿Grabar? [S/n] (auto en {}s): ",
        modelo, cfg.ask_timeout_secs
    );
    let _ = std::io::Write::flush(&mut std::io::stdout());

    match tokio::time::timeout(Duration::from_secs(cfg.ask_timeout_secs), input.recv()).await {
        Err(_) => true,
        Ok(Some(line)) => !line.trim().eq_ignore_ascii_case("n"),
        Ok(None) => false,
    }
}

async fn esperar_cancelacion(mut rx: watch::Receiver<bool>) {
    let _ = rx.wait_for(|v| *v).await;
}

async fn finalizar_grabaciones(
    grabaciones: &mut JoinSet<(String, Option<PathBuf>, bool)>,
    salida: &dyn Output,
) {
    // The shared cancellation receiver stops FFmpeg; let each task finalize its file.
    while let Some(result) = grabaciones.join_next().await {
        match result {
            Ok((model, Some(path), _)) => salida.watch_fin_grabacion(&model, &path),
            Err(error) => salida.error_tarea_abortada(&error.to_string()),
            _ => {}
        }
    }
}

fn calcular_slots_disponibles(
    estados: &HashMap<String, EstadoModelo>,
    limite_concurrencia: usize,
) -> usize {
    let grabando_ahora = estados
        .values()
        .filter(|e| **e == EstadoModelo::Grabando)
        .count();
    limite_concurrencia.saturating_sub(grabando_ahora)
}

fn debe_consultar_modelo(
    nombre: &str,
    estados: &HashMap<String, EstadoModelo>,
    omitidos: &HashSet<String>,
    invalidos: &HashSet<String>,
    bloqueados_hasta: &HashMap<String, Instant>,
) -> bool {
    if estados.get(nombre) == Some(&EstadoModelo::Grabando) {
        return false;
    }
    if omitidos.contains(nombre) || invalidos.contains(nombre) {
        return false;
    }
    if bloqueados_hasta
        .get(nombre)
        .is_some_and(|hasta| Instant::now() < *hasta)
    {
        return false;
    }
    true
}

fn cooldown_para_error_consulta(error: &InfrastructureError, base: Duration) -> Duration {
    match error {
        InfrastructureError::HttpStatus(429) => base.saturating_mul(4).max(Duration::from_secs(60)),
        InfrastructureError::HttpStatus(status) if *status >= 500 => {
            base.saturating_mul(2).max(Duration::from_secs(30))
        }
        InfrastructureError::ExternalService(mensaje)
            if mensaje.starts_with("HTTP request failed") =>
        {
            base.saturating_mul(2).max(Duration::from_secs(30))
        }
        _ => base,
    }
}

fn instante_tras(duration: Duration) -> Instant {
    Instant::now()
        .checked_add(duration)
        .unwrap_or_else(Instant::now)
}

#[cfg(test)]
mod tests;
