//! Estado de la TUI y su respuesta a teclado, ratón y eventos.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Screen {
    Home,
    Browse,
    Room,
    Recordings,
}

pub(super) struct DiscoveryTui {
    pub(super) screen: Screen,
    pub(super) query: String,
    pub(super) tag: String,
    pub(super) rooms: Vec<TuiRoom>,
    pub(super) selected: usize,
    pub(super) editing: bool,
    pub(super) loading: bool,
    pub(super) notice: String,
    pub(super) session_present: bool,
    pub(super) session_url: Option<String>,
    pub(super) active: BTreeMap<String, (PathBuf, u64)>,
    pub(super) preview: Option<(String, Arc<DynamicImage>)>,
    pub(super) preview_renderer: PreviewRenderer,
    pub(super) preview_pending: bool,
    pub(super) preview_error: Option<String>,
    pub(super) quality: VideoQuality,
    pub(super) focused: bool,
    pub(super) zoom: u16,
    pub(super) confirm_quit: bool,
    pub(super) max_recordings: usize,
    pub(super) output_folder: PathBuf,
    pub(super) buttons: Vec<(Rect, KeyCode)>,
    pub(super) room_rows: Vec<(Rect, usize)>,
    pub(super) offset: usize,
    pub(super) page_size: usize,
    pub(super) total: Option<usize>,
    pub(super) has_more: bool,
    pub(super) session_picker: Option<usize>,
    pub(super) session_browser: usize,
    pub(super) session_pending: bool,
    pub(super) last_request: (String, usize),
    pub(super) search_generation: u64,
}

impl DiscoveryTui {
    pub(super) fn new(initial: TuiInitial) -> Self {
        Self {
            search_generation: 0,
            last_request: (initial.tag.clone(), 0),
            query: initial.tag.clone(),
            tag: initial.tag,
            screen: Screen::Home,
            rooms: Vec::new(),
            selected: 0,
            editing: false,
            loading: false,
            notice: String::new(),
            session_present: initial.session_present,
            session_url: None,
            active: BTreeMap::new(),
            preview: None,
            preview_renderer: PreviewRenderer::new(),
            preview_pending: false,
            preview_error: None,
            quality: initial.quality,
            focused: false,
            zoom: 1,
            confirm_quit: false,
            max_recordings: initial.max_recordings,
            output_folder: initial.output_folder,
            buttons: Vec::new(),
            room_rows: Vec::new(),
            offset: 0,
            page_size: initial.page_size,
            total: None,
            has_more: false,
            session_picker: None,
            session_browser: 0,
            session_pending: false,
        }
    }

    pub(super) fn selected_model(&self) -> Option<String> {
        if self.screen == Screen::Recordings {
            self.active.keys().nth(self.selected).cloned()
        } else {
            self.rooms
                .get(self.selected)
                .map(|room| room.username.clone())
        }
    }

    pub(super) fn move_down(&mut self) {
        let count = if self.screen == Screen::Recordings {
            self.active.len()
        } else {
            self.rooms.len()
        };
        if self.selected + 1 < count {
            self.selected += 1;
        }
    }
    pub(super) fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub(super) fn request_preview(&mut self, refresh: bool) -> Option<TuiAction> {
        if self.screen == Screen::Recordings {
            return None;
        }
        let model = self.selected_model()?;
        self.preview_pending = true;
        self.preview_error = None;
        if self
            .preview
            .as_ref()
            .is_none_or(|(previous, _)| previous != &model)
        {
            self.preview = None;
            self.zoom = 1;
        }
        Some(if refresh {
            TuiAction::RefreshPreview(model)
        } else {
            TuiAction::Preview(model)
        })
    }

    pub(super) fn handle_key(&mut self, key: KeyEvent) -> Option<TuiAction> {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return self.request_quit();
        }
        if self.session_pending {
            if key.code == KeyCode::Esc {
                self.session_pending = false;
                self.session_url = None;
                return Some(TuiAction::CancelSession);
            }
            return None;
        }
        if let Some(selected) = self.session_picker {
            match key.code {
                KeyCode::Esc => self.session_picker = None,
                KeyCode::Up => self.session_picker = Some(selected.saturating_sub(1)),
                KeyCode::Down => self.session_picker = Some((selected + 1).min(BROWSERS.len() - 1)),
                KeyCode::Enter => return self.connect_session(selected),
                KeyCode::Char(c) if ('1'..='6').contains(&c) => {
                    return self.connect_session(c as usize - '1' as usize)
                }
                _ => {}
            }
            return None;
        }
        if self.editing {
            match key.code {
                KeyCode::Esc => self.editing = false,
                KeyCode::Enter => {
                    self.editing = false;
                    return self.search();
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.query.clear()
                }
                KeyCode::Backspace => {
                    self.query.pop();
                }
                KeyCode::Char(character) => self.append_query(&character.to_string()),
                _ => {}
            }
            return None;
        }
        if key.code != KeyCode::Char('q') {
            self.confirm_quit = false;
        }
        match key.code {
            KeyCode::Char('q') => self.request_quit(),
            KeyCode::Esc => {
                if self.screen == Screen::Home && self.focused {
                    self.focused = false;
                } else if self.screen == Screen::Room {
                    self.screen = Screen::Browse;
                    self.focused = false;
                } else if matches!(self.screen, Screen::Browse | Screen::Recordings) {
                    return self.home();
                } else {
                    return self.request_quit();
                }
                None
            }
            KeyCode::Char('g') => {
                self.screen = Screen::Recordings;
                self.selected = 0;
                None
            }
            KeyCode::Char('h') => self.home(),
            KeyCode::Char('p') => self.home(),
            KeyCode::Char('/') => {
                self.editing = true;
                None
            }
            KeyCode::Enter if self.screen == Screen::Home && self.rooms.is_empty() => self.search(),
            KeyCode::Enter if self.screen != Screen::Recordings => {
                self.screen = Screen::Room;
                self.request_preview(false)
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let previous = self.selected;
                self.move_down();
                if self.selected != previous {
                    self.request_preview(false)
                } else {
                    None
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                let previous = self.selected;
                self.move_up();
                if self.selected != previous {
                    self.request_preview(false)
                } else {
                    None
                }
            }
            KeyCode::Home => {
                let previous = self.selected;
                self.selected = 0;
                if self.selected != previous {
                    self.request_preview(false)
                } else {
                    None
                }
            }
            KeyCode::End => {
                let count = if self.screen == Screen::Recordings {
                    self.active.len()
                } else {
                    self.rooms.len()
                };
                let previous = self.selected;
                self.selected = count.saturating_sub(1);
                if self.selected != previous {
                    self.request_preview(false)
                } else {
                    None
                }
            }
            KeyCode::Char('o') if self.screen != Screen::Home => {
                self.selected_model().map(TuiAction::OpenRoom)
            }
            KeyCode::Char('l') => Some(TuiAction::OpenSite),
            KeyCode::Char('a') => {
                self.session_picker = Some(self.session_browser);
                self.editing = false;
                None
            }
            KeyCode::PageDown | KeyCode::Char(']') => self.change_page(true),
            KeyCode::PageUp | KeyCode::Char('[') => self.change_page(false),
            KeyCode::Char('t') if self.screen != Screen::Home => self.request_preview(true),
            KeyCode::Char('r') if self.screen != Screen::Home => self
                .selected_model()
                .map(|model| TuiAction::Record(model, self.quality)),
            KeyCode::Char('s') if self.screen != Screen::Home => {
                self.selected_model().map(TuiAction::Stop)
            }
            KeyCode::Char('c') => {
                self.quality = match self.quality {
                    VideoQuality::Best => VideoQuality::P720,
                    VideoQuality::P720 => VideoQuality::P480,
                    VideoQuality::P480 => VideoQuality::AudioOnly,
                    _ => VideoQuality::Best,
                };
                self.notice = format!("Calidad para las próximas grabaciones: {}", self.quality);
                None
            }
            KeyCode::Char('f') if self.screen != Screen::Recordings => {
                self.focused = !self.focused;
                None
            }
            KeyCode::Char('+') | KeyCode::Char('=') => {
                self.zoom = (self.zoom + 1).min(4);
                None
            }
            KeyCode::Char('-') => {
                self.zoom = self.zoom.saturating_sub(1).max(1);
                None
            }
            KeyCode::Char('R') => self.load(
                self.last_request.0.clone(),
                self.last_request.1,
                self.screen,
            ),
            _ => None,
        }
    }

    pub(super) fn handle_mouse(&mut self, mouse: MouseEvent) -> Option<TuiAction> {
        let position = (mouse.column, mouse.row).into();
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some((_, code)) = self
                    .buttons
                    .iter()
                    .find(|(area, _)| area.contains(position))
                {
                    let code = *code;
                    self.editing = false;
                    return self.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
                }
                if self.session_picker.is_some() || self.session_pending {
                    return None;
                }
                if let Some((_, index)) = self
                    .room_rows
                    .iter()
                    .find(|(area, _)| area.contains(position))
                {
                    self.selected = *index;
                    self.editing = false;
                    self.confirm_quit = false;
                    return self.request_preview(false);
                }
                None
            }
            MouseEventKind::ScrollDown
                if !self.editing && self.session_picker.is_none() && !self.session_pending =>
            {
                self.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE))
            }
            MouseEventKind::ScrollUp
                if !self.editing && self.session_picker.is_none() && !self.session_pending =>
            {
                self.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE))
            }
            _ => None,
        }
    }

    pub(super) fn request_quit(&mut self) -> Option<TuiAction> {
        self.editing = false;
        if !self.active.is_empty() && !self.confirm_quit {
            self.confirm_quit = true;
            self.notice =
                "Hay grabaciones activas. Pulsa q otra vez para detenerlas, conservarlas y salir."
                    .into();
            None
        } else {
            Some(TuiAction::Quit)
        }
    }

    pub(super) fn append_query(&mut self, text: &str) {
        for c in text
            .chars()
            .filter(|c| c.is_ascii() && !c.is_ascii_control())
        {
            if self.query.len() >= 512 {
                break;
            }
            self.query.push(c);
        }
    }

    pub(super) fn connect_session(&mut self, browser: usize) -> Option<TuiAction> {
        self.session_browser = browser;
        self.session_picker = None;
        self.session_pending = true;
        self.notice = format!("Esperando la sesión desde {}…", BROWSERS[browser]);
        Some(TuiAction::ConnectSession)
    }

    pub(super) fn home(&mut self) -> Option<TuiAction> {
        self.focused = false;
        self.query.clear();
        self.load(String::new(), 0, Screen::Home)
    }

    pub(super) fn search(&mut self) -> Option<TuiAction> {
        self.load(self.query.clone(), 0, Screen::Browse)
    }

    pub(super) fn load(
        &mut self,
        query: String,
        offset: usize,
        screen: Screen,
    ) -> Option<TuiAction> {
        self.last_request = (query.clone(), offset);
        self.search_generation = self.search_generation.wrapping_add(1);
        self.loading = true;
        self.focused = false;
        self.screen = screen;
        self.notice = "Cargando salas…".into();
        Some(TuiAction::Search(query, offset, self.search_generation))
    }

    pub(super) fn change_page(&mut self, next: bool) -> Option<TuiAction> {
        if self.loading || self.screen == Screen::Recordings {
            return None;
        }
        let offset = if next {
            if !self.has_more {
                return None;
            }
            self.offset.checked_add(self.page_size)?
        } else {
            if self.offset == 0 {
                return None;
            }
            self.offset.saturating_sub(self.page_size)
        };
        let screen = if self.screen == Screen::Room {
            Screen::Browse
        } else {
            self.screen
        };
        self.load(self.tag.clone(), offset, screen)
    }

    pub(super) fn update(&mut self, event: TuiEvent) {
        match event {
            TuiEvent::Rooms(tag, offset, generation, result) => {
                if generation != self.search_generation {
                    return;
                }
                self.loading = false;
                match result {
                    Ok(page) => {
                        self.tag = tag;
                        self.offset = offset;
                        self.total = page.total;
                        self.has_more = page.has_more;
                        self.rooms = page.rooms;
                        if self.screen != Screen::Recordings {
                            self.selected = 0;
                        }
                        self.preview = None;
                        self.preview_pending = false;
                        self.preview_error = None;
                        // Los atajos ya están en el pie; el aviso queda para mensajes reales.
                        self.notice = if self.rooms.is_empty() {
                            "Sin resultados. /: cambiar búsqueda · R: reintentar".into()
                        } else {
                            String::new()
                        };
                    }
                    Err(error) => self.notice = error,
                }
            }
            TuiEvent::Preview(model, result) => {
                if self.selected_model().as_deref() == Some(&model) {
                    self.preview_pending = false;
                    match result {
                        Ok(image) => {
                            self.preview = Some((model, image));
                            self.preview_error = None;
                        }
                        Err(error) => {
                            self.preview = None;
                            self.preview_error = Some(error.clone());
                            self.notice = error;
                        }
                    }
                }
            }
            TuiEvent::Recording(model, path) => {
                self.active.insert(model, (path, 0));
            }
            TuiEvent::Progress(model, bytes) => {
                if let Some(info) = self.active.get_mut(&model) {
                    info.1 = bytes;
                }
            }
            TuiEvent::Finished(model, message) => {
                self.active.remove(&model);
                if self.screen == Screen::Recordings {
                    self.selected = self.selected.min(self.active.len().saturating_sub(1));
                }
                self.notice = message;
            }
            TuiEvent::SessionUrl(url) => {
                if self.session_pending {
                    self.session_url = Some(url);
                }
            }
            TuiEvent::SessionFinished(present, message) => {
                self.session_url = None;
                self.session_pending = false;
                self.session_present = present;
                self.notice = message;
            }
            TuiEvent::Notice(message) => self.notice = message,
        }
    }
}
