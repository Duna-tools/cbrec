//! Panel de exploración y grabación; las operaciones externas llegan por canales.

use crate::domain::value_objects::VideoQuality;
use crate::presentation::output::sanitize_external_text;
use crate::presentation::thumbnail::{PreviewRenderer, BACKGROUND};
use image::DynamicImage;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};
use ratatui::Frame;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

pub(crate) struct TuiRoom {
    pub username: String,
    pub viewers: u64,
    pub show: String,
    pub subject: String,
    pub etiquetas: Vec<String>,
    pub inicio: Option<i64>,
}

impl TuiRoom {
    pub(crate) fn new(username: String, viewers: u64, show: String, subject: String) -> Self {
        Self {
            username,
            viewers,
            show: sanitize_external_text(&show),
            subject: sanitize_external_text(&subject),
            etiquetas: Vec::new(),
            inicio: None,
        }
    }

    /// Las etiquetas vienen del sitio: se limpian igual que el resto del texto externo.
    pub(crate) fn con_detalles(mut self, etiquetas: &[String], inicio: Option<i64>) -> Self {
        self.etiquetas = etiquetas
            .iter()
            .map(|etiqueta| sanitize_external_text(etiqueta))
            .collect();
        self.inicio = inicio;
        self
    }
}

pub(crate) enum TuiAction {
    Search(String, usize, u64),
    CancelSession,
    Preview(String),
    RefreshPreview(String),
    OpenRoom(String),
    OpenSite,
    ConnectSession,
    Record(String, VideoQuality),
    Stop(String),
    Quit,
}

pub(crate) struct TuiPage {
    pub rooms: Vec<TuiRoom>,
    pub total: Option<usize>,
    pub has_more: bool,
}

const BROWSERS: &[&str] = &[
    "Firefox",
    "Chrome",
    "Chromium",
    "Edge",
    "Brave",
    "Otro navegador",
];

pub(crate) enum TuiEvent {
    Rooms(String, usize, u64, Result<TuiPage, String>),
    Preview(String, Result<Arc<DynamicImage>, String>),
    Recording(String, PathBuf),
    Progress(String, u64),
    Finished(String, String),
    SessionUrl(String),
    SessionFinished(bool, String),
    Notice(String),
}

pub(crate) struct TuiInitial {
    pub tag: String,
    pub page_size: usize,
    pub session_present: bool,
    pub max_recordings: usize,
    pub quality: VideoQuality,
    pub output_folder: PathBuf,
}

mod dibujo;
mod estado;
#[cfg(test)]
mod tests;

use dibujo::render;
use estado::{DiscoveryTui, Screen};

struct MouseCaptureGuard;

impl Drop for MouseCaptureGuard {
    fn drop(&mut self) {
        let _ = execute!(
            std::io::stdout(),
            DisableMouseCapture,
            DisableBracketedPaste
        );
    }
}

pub(crate) fn run_discovery_tui(
    initial: TuiInitial,
    commands: mpsc::Sender<TuiAction>,
    mut events: mpsc::Receiver<TuiEvent>,
) -> anyhow::Result<()> {
    let mut app = DiscoveryTui::new(initial);
    let action = if app.tag.is_empty() {
        app.home()
    } else {
        app.search()
    };
    if let Some(action) = action {
        commands
            .try_send(action)
            .map_err(|_| anyhow::anyhow!("No se pudo cargar el catálogo"))?;
    }
    let mut terminal = ratatui::try_init().inspect_err(|_| ratatui::restore())?;
    app.preview_renderer
        .detect()
        .inspect_err(|_| ratatui::restore())?;
    let result = (|| -> std::io::Result<()> {
        let _mouse_capture = MouseCaptureGuard;
        execute!(std::io::stdout(), EnableMouseCapture, EnableBracketedPaste)?;
        let mut distribucion_previa = None;
        let mut dirty = true;
        let mut last_draw = std::time::Instant::now();
        let mut ultima_actividad = std::time::Instant::now();
        loop {
            while let Ok(event) = events.try_recv() {
                dirty = true;
                ultima_actividad = std::time::Instant::now();
                let discovered = matches!(&event, TuiEvent::Rooms(_, _, generation, Ok(_)) if *generation == app.search_generation);
                app.update(event);
                if discovered {
                    if let Some(action) = app.request_preview(false) {
                        if commands.try_send(action).is_err() {
                            app.preview_pending = false;
                            app.preview_error = Some(
                                "No se pudo solicitar la miniatura. Pulsa t para reintentar."
                                    .into(),
                            );
                        }
                    }
                }
            }
            // Consultar el tamaño abre /dev/tty: en reposo no se toca la terminal. Teclas y eventos
            // marcan `dirty`; el refresco periódico solo mantiene al día los minutos «en vivo».
            if dirty || last_draw.elapsed() >= Duration::from_secs(30) {
                // Solo un cambio de distribución obliga a limpiar; mover la selección no.
                let distribucion = (
                    app.screen,
                    app.zoom,
                    app.session_picker,
                    app.session_pending,
                    terminal.size()?,
                );
                if app.preview_renderer.is_native()
                    && distribucion_previa.as_ref() != Some(&distribucion)
                {
                    app.preview_renderer.erase(&mut std::io::stdout())?;
                    execute!(std::io::stdout(), ratatui::crossterm::style::ResetColor)?;
                    terminal.clear()?;
                }
                distribucion_previa = Some(distribucion);
                app.preview_renderer.begin_frame();
                terminal.draw(|frame| render(frame, &mut app))?;
                app.preview_renderer.flush(&mut std::io::stdout())?;
                dirty = false;
                last_draw = std::time::Instant::now();
            }
            if commands.is_closed() {
                return Ok(());
            }
            // Cada vuelta cuesta ~0,9 ms de CPU (medido). Tras una tecla o un evento, o con algo
            // pendiente, se mira cada 100 ms; tras 5 s sin actividad, una vez por segundo.
            // Una tecla corta la espera al instante en ambos casos.
            let activo = ultima_actividad.elapsed() < Duration::from_secs(5)
                || app.loading
                || app.preview_pending
                || app.session_pending;
            let espera = Duration::from_millis(if activo { 100 } else { 1000 });
            if !event::poll(espera)? {
                continue;
            }
            dirty = true;
            ultima_actividad = std::time::Instant::now();
            let action = match event::read()? {
                Event::Key(key)
                    if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                {
                    app.handle_key(key)
                }
                Event::Mouse(mouse) => app.handle_mouse(mouse),
                Event::Paste(text) if app.editing => {
                    app.append_query(&text);
                    None
                }
                _ => None,
            };
            if let Some(action) = action {
                let quit = matches!(action, TuiAction::Quit);
                let preview = matches!(
                    &action,
                    TuiAction::Preview(_) | TuiAction::RefreshPreview(_)
                );
                if commands.try_send(action).is_err() {
                    app.loading = false;
                    if preview {
                        app.preview_pending = false;
                        app.preview_error = Some(
                            "No se pudo solicitar la miniatura. Pulsa t para reintentar.".into(),
                        );
                    }
                    app.notice = "Espera a que termine la operación anterior".into();
                } else if quit {
                    return Ok(());
                }
            }
        }
    })();
    let cleanup = (|| -> std::io::Result<()> {
        if app.preview_renderer.is_native() {
            app.preview_renderer.begin_frame();
            app.preview_renderer.erase(&mut std::io::stdout())?;
            execute!(std::io::stdout(), ratatui::crossterm::style::ResetColor)?;
            terminal.clear()?;
            terminal.draw(|frame| {
                frame.render_widget(
                    Block::default().style(Style::default().bg(BACKGROUND)),
                    frame.area(),
                )
            })?;
            app.preview_renderer.flush(&mut std::io::stdout())?;
        }
        Ok(())
    })();
    ratatui::restore();
    if !app.active.is_empty() {
        eprintln!("Finalizando grabaciones y metadatos; espera a que termine el cierre…");
    }
    result?;
    cleanup?;
    Ok(())
}
