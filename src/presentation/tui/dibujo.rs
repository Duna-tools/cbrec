//! Dibujo de cada pantalla; registra las zonas pulsables en el estado.

use super::*;

const ACENTO: Color = Color::Rgb(111, 224, 206);
const TENUE: Color = Color::Rgb(120, 130, 145);
const SELECCION: Color = Color::Rgb(30, 48, 58);
const GRABANDO: Color = Color::Rgb(240, 98, 98);

pub(super) fn render(frame: &mut Frame, app: &mut DiscoveryTui) {
    frame.render_widget(
        Block::default().style(
            Style::default()
                .bg(BACKGROUND)
                .fg(Color::Rgb(224, 229, 237)),
        ),
        frame.area(),
    );
    app.buttons.clear();
    app.room_rows.clear();
    let [header, search, body, notice, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(if app.focused { 0 } else { 1 }),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    render_header(frame, header, app);
    if search.height > 0 {
        render_search(frame, search, app);
    }
    if app.screen == Screen::Recordings {
        render_recordings(frame, body, app);
    } else {
        render_catalog(frame, body, app);
    }
    frame.render_widget(
        Paragraph::new(sanitize_external_text(&app.notice))
            .style(Style::default().fg(Color::Yellow)),
        notice,
    );
    render_footer(frame, footer, app);
    if app.session_picker.is_some() || app.session_pending {
        render_session(frame, app);
    }
}

/// Dibuja botones de una línea desde `x` y los registra para el ratón; devuelve la x siguiente.
fn render_buttons(
    frame: &mut Frame,
    area: Rect,
    mut x: u16,
    items: Vec<(Line<'static>, KeyCode)>,
    app: &mut DiscoveryTui,
) -> u16 {
    for (line, code) in items {
        let width = line.width() as u16;
        if area.height == 0 || x.saturating_add(width) > area.right() {
            break;
        }
        let button = Rect::new(x, area.y, width, 1);
        frame.render_widget(Paragraph::new(line), button);
        app.buttons.push((button, code));
        x = x.saturating_add(width + 1);
    }
    x
}

fn render_header(frame: &mut Frame, area: Rect, app: &mut DiscoveryTui) {
    let tab = |label: String, active: bool| {
        Line::from(label).style(if active {
            Style::default()
                .fg(BACKGROUND)
                .bg(ACENTO)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(TENUE)
        })
    };
    let search = if app.tag.is_empty() {
        "Explorar".to_string()
    } else {
        app.tag.clone()
    };
    let logo =
        Line::from(" cbrec ").style(Style::default().fg(ACENTO).add_modifier(Modifier::BOLD));
    let logo_width = logo.width() as u16;
    frame.render_widget(Paragraph::new(logo), area);
    let tabs = vec![
        (
            tab(" Inicio ".into(), app.screen == Screen::Home),
            KeyCode::Char('h'),
        ),
        (
            tab(
                format!(" {search} "),
                matches!(app.screen, Screen::Browse | Screen::Room),
            ),
            KeyCode::Char('/'),
        ),
        (
            tab(
                format!(" Grabaciones {} ", app.active.len()),
                app.screen == Screen::Recordings,
            ),
            KeyCode::Char('g'),
        ),
    ];
    let end = render_buttons(frame, area, area.x + logo_width, tabs, app);
    let recording = app.active.len();
    let status = Line::from(vec![
        if app.session_present {
            Span::styled("● sesión", Style::default().fg(ACENTO))
        } else {
            Span::styled("○ sin sesión", Style::default().fg(TENUE))
        },
        Span::styled(
            format!("  ⏺ {recording}/{}", app.max_recordings),
            Style::default().fg(if recording > 0 { GRABANDO } else { TENUE }),
        ),
        Span::styled(format!("  {} ", app.quality), Style::default().fg(TENUE)),
    ]);
    let width = status.width() as u16;
    if end.saturating_add(width) <= area.right() {
        frame.render_widget(
            Paragraph::new(status),
            Rect::new(area.right() - width, area.y, width, area.height),
        );
    }
}

fn render_search(frame: &mut Frame, area: Rect, app: &mut DiscoveryTui) {
    let (text, style) = if app.query.is_empty() && !app.editing {
        (
            "buscar #tag, @usuario o URL de la sala".to_string(),
            Style::default().fg(TENUE),
        )
    } else if app.editing {
        (
            format!("{}▌", app.query),
            Style::default().fg(Color::Yellow),
        )
    } else {
        (app.query.clone(), Style::default())
    };
    // Si no cabe, se muestra el final de lo escrito.
    let width = usize::from(area.width.saturating_sub(4));
    let skip = text.chars().count().saturating_sub(width);
    let visible: String = text.chars().skip(skip).collect();
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                " / ",
                Style::default().fg(ACENTO).add_modifier(Modifier::BOLD),
            ),
            Span::styled(visible, style),
        ])),
        area,
    );
    app.buttons.push((area, KeyCode::Char('/')));
}

fn render_catalog(frame: &mut Frame, body: Rect, app: &mut DiscoveryTui) {
    let [list, detail] = if app.focused {
        [Rect::default(), body]
    } else {
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(body)
    };
    if !app.focused {
        render_room_list(frame, list, app);
    }
    render_detail(frame, detail, app);
}

fn compact_viewers(viewers: u64) -> String {
    if viewers >= 1000 {
        format!("{:.1}k", viewers as f64 / 1000.0)
    } else {
        viewers.to_string()
    }
}

fn live_for(started: i64, now: i64) -> String {
    let minutes = (now - started).max(0) / 60;
    if minutes >= 60 {
        format!("{}h{:02}", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

fn hashtags(tags: &[String], limit: usize) -> String {
    tags.iter()
        .take(limit)
        .map(|tag| format!("#{tag}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn render_room_list(frame: &mut Frame, area: Rect, app: &mut DiscoveryTui) {
    let [list_area, pagination] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(TENUE))
        .title(format!(
            " {} · {} salas ",
            if app.tag.is_empty() {
                "Populares"
            } else {
                &app.tag
            },
            app.rooms.len()
        ));
    let inner = block.inner(list_area);
    if app.rooms.is_empty() {
        frame.render_widget(
            Paragraph::new(if app.loading {
                "Buscando…"
            } else {
                "Sin resultados · / buscar · R reintentar"
            })
            .style(Style::default().fg(TENUE))
            .block(block),
            list_area,
        );
    } else {
        let profile = app.tag.starts_with('@');
        let now = chrono::Utc::now().timestamp();
        let name_width = app
            .rooms
            .iter()
            .map(|room| room.username.chars().count())
            .max()
            .unwrap_or(0)
            .min(22);
        let items: Vec<ListItem> = app
            .rooms
            .iter()
            .map(|room| {
                let mut spans = vec![
                    Span::styled(
                        if app.active.contains_key(&room.username) {
                            "⏺ "
                        } else {
                            "  "
                        },
                        Style::default().fg(GRABANDO),
                    ),
                    Span::raw(format!("{:<name_width$}", room.username)),
                ];
                if !profile {
                    spans.push(Span::styled(
                        format!(" {:>6}", compact_viewers(room.viewers)),
                        Style::default().fg(ACENTO),
                    ));
                }
                if let Some(started) = room.inicio {
                    spans.push(Span::styled(
                        format!(" {:>5}", live_for(started, now)),
                        Style::default().fg(TENUE),
                    ));
                }
                if !room.etiquetas.is_empty() {
                    spans.push(Span::styled(
                        format!("  {}", hashtags(&room.etiquetas, 2)),
                        Style::default().fg(TENUE),
                    ));
                }
                ListItem::new(Line::from(spans))
            })
            .collect();
        let list = List::new(items)
            .block(block)
            .highlight_symbol("▶")
            .highlight_style(Style::default().bg(SELECCION).add_modifier(Modifier::BOLD));
        let mut selection = ListState::default().with_selected(Some(app.selected));
        frame.render_stateful_widget(list, list_area, &mut selection);
        for index in 0..usize::from(inner.height) {
            let room = selection.offset() + index;
            if room >= app.rooms.len() {
                break;
            }
            app.room_rows.push((
                Rect::new(inner.x, inner.y + index as u16, inner.width, 1),
                room,
            ));
        }
    }
    let page_button = |label: &str, enabled: bool| {
        Line::from(format!(" {label} ")).style(Style::default().fg(if enabled {
            ACENTO
        } else {
            TENUE
        }))
    };
    let mut buttons = Vec::new();
    if app.offset > 0 && !app.loading {
        buttons.push((page_button("‹ [ Anterior", true), KeyCode::PageUp));
    }
    if app.has_more && !app.loading {
        buttons.push((page_button("Siguiente ] ›", true), KeyCode::PageDown));
    }
    let x = render_buttons(frame, pagination, pagination.x, buttons, app);
    let summary = format!(
        "Página {}{}{}",
        app.offset / app.page_size.max(1) + 1,
        app.total
            .map(|total| format!(
                " de {} · {total} salas",
                total.div_ceil(app.page_size.max(1)).max(1)
            ))
            .unwrap_or_default(),
        if app.loading { " · cargando…" } else { "" }
    );
    frame.render_widget(
        Paragraph::new(summary).style(Style::default().fg(TENUE)),
        Rect::new(
            x.min(pagination.right()),
            pagination.y,
            pagination.right().saturating_sub(x),
            pagination.height,
        ),
    );
}

fn render_detail(frame: &mut Frame, area: Rect, app: &mut DiscoveryTui) {
    let room = app.rooms.get(app.selected);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(TENUE))
        .title(
            Line::from(
                room.map(|room| format!(" {} ", room.username))
                    .unwrap_or_default(),
            )
            .style(Style::default().fg(ACENTO).add_modifier(Modifier::BOLD)),
        );
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [info, preview, description] = Layout::vertical([
        Constraint::Length(if app.focused { 1 } else { 2 }),
        Constraint::Min(1),
        Constraint::Length(if app.focused { 0 } else { 4 }),
    ])
    .areas(inner);
    let info_text = match room {
        Some(room) => {
            let mut facts = vec![room.show.clone()];
            facts.push(if app.tag.starts_with('@') {
                "espectadores: sin datos".into()
            } else {
                format!("{} espectadores", room.viewers)
            });
            if let Some(started) = room.inicio {
                facts.push(format!(
                    "en directo {}",
                    live_for(started, chrono::Utc::now().timestamp())
                ));
            }
            vec![
                Line::from(facts.join(" · ")),
                Line::from(hashtags(&room.etiquetas, 8)).style(Style::default().fg(TENUE)),
            ]
        }
        None => vec![Line::from(if app.loading {
            "Buscando…"
        } else {
            "Sin resultados"
        })],
    };
    frame.render_widget(Paragraph::new(info_text), info);
    if app.session_picker.is_some() || app.session_pending {
        // Los gráficos nativos no respetan la superposición de celdas del diálogo.
    } else if let Some((model, pixels)) = &app.preview {
        if app.selected_model().as_deref() == Some(model) {
            app.preview_renderer
                .render(frame, preview, pixels, app.zoom);
        } else {
            frame.render_widget(
                Paragraph::new("Pulsa t o Enter para cargar la miniatura"),
                preview,
            );
        }
    } else {
        frame.render_widget(
            Paragraph::new(if let Some(error) = &app.preview_error {
                format!(
                    "No se pudo cargar la miniatura: {}\nPulsa t para reintentar.",
                    sanitize_external_text(error)
                )
            } else if app.preview_pending {
                "Cargando miniatura…".into()
            } else {
                "Pulsa t o Enter para cargar la miniatura".into()
            })
            .style(Style::default().fg(TENUE))
            .wrap(Wrap { trim: true }),
            preview,
        );
    }
    if description.height > 0 {
        frame.render_widget(
            Paragraph::new(room.map_or("Busca con / o reintenta con R", |room| {
                room.subject.as_str()
            }))
            .wrap(Wrap { trim: true })
            .block(
                Block::default()
                    .borders(Borders::TOP)
                    .border_style(Style::default().fg(TENUE)),
            ),
            description,
        );
    }
}

fn render_recordings(frame: &mut Frame, area: Rect, app: &mut DiscoveryTui) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(TENUE))
        .title(format!(" Grabaciones activas · {} ", app.active.len()))
        .title_bottom(
            Line::from(format!(
                " Carpeta: {} ",
                sanitize_external_text(&app.output_folder.display().to_string())
            ))
            .style(Style::default().fg(TENUE)),
        );
    let inner = block.inner(area);
    if app.active.is_empty() {
        frame.render_widget(
            Paragraph::new("No hay grabaciones activas. h: volver al inicio")
                .style(Style::default().fg(TENUE))
                .block(block),
            area,
        );
        return;
    }
    let items = app.active.iter().map(|(model, (path, bytes))| {
        ListItem::new(vec![
            Line::from(vec![
                Span::styled("⏺ ", Style::default().fg(GRABANDO)),
                Span::raw(model.clone()),
                Span::styled(
                    format!("  {:.1} MiB", *bytes as f64 / 1_048_576.0),
                    Style::default().fg(ACENTO),
                ),
            ]),
            Line::from(format!(
                "  {}",
                sanitize_external_text(&path.display().to_string())
            ))
            .style(Style::default().fg(TENUE)),
        ])
    });
    let list = List::new(items)
        .block(block)
        .highlight_symbol("▶")
        .highlight_style(Style::default().bg(SELECCION).add_modifier(Modifier::BOLD));
    let mut selection = ListState::default().with_selected(Some(app.selected));
    frame.render_stateful_widget(list, area, &mut selection);
    for index in 0..usize::from(inner.height / 2) {
        let room = selection.offset() + index;
        if room >= app.active.len() {
            break;
        }
        app.room_rows.push((
            Rect::new(inner.x, inner.y + index as u16 * 2, inner.width, 2),
            room,
        ));
    }
}

fn render_footer(frame: &mut Frame, area: Rect, app: &mut DiscoveryTui) {
    let shortcuts: &[(&str, &str, KeyCode)] = match app.screen {
        Screen::Home => &[
            ("↑↓", "sala", KeyCode::Down),
            ("Enter", "abrir", KeyCode::Enter),
            ("/", "buscar", KeyCode::Char('/')),
            ("]", "página", KeyCode::PageDown),
            ("g", "grabaciones", KeyCode::Char('g')),
            ("a", "sesión", KeyCode::Char('a')),
            ("l", "sitio", KeyCode::Char('l')),
            ("q", "salir", KeyCode::Char('q')),
        ],
        Screen::Recordings => &[
            ("↑↓", "grabación", KeyCode::Down),
            ("s", "detener", KeyCode::Char('s')),
            ("o", "abrir sala", KeyCode::Char('o')),
            ("h", "inicio", KeyCode::Char('h')),
            ("q", "salir", KeyCode::Char('q')),
        ],
        Screen::Browse | Screen::Room => &[
            ("Enter", "abrir", KeyCode::Enter),
            ("r", "grabar", KeyCode::Char('r')),
            ("s", "parar", KeyCode::Char('s')),
            ("o", "vídeo/chat", KeyCode::Char('o')),
            ("t", "miniatura", KeyCode::Char('t')),
            ("f", "ampliar", KeyCode::Char('f')),
            ("+", "zoom", KeyCode::Char('+')),
            ("c", "calidad", KeyCode::Char('c')),
            ("h", "inicio", KeyCode::Char('h')),
            ("q", "salir", KeyCode::Char('q')),
        ],
    };
    let items = shortcuts
        .iter()
        .map(|(key, label, code)| {
            (
                Line::from(vec![
                    Span::styled(
                        format!(" {key}"),
                        Style::default().fg(ACENTO).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(format!(" {label}"), Style::default().fg(TENUE)),
                ]),
                *code,
            )
        })
        .collect();
    render_buttons(frame, area, area.x, items, app);
}

fn render_session(frame: &mut Frame, app: &mut DiscoveryTui) {
    app.buttons.clear();
    app.room_rows.clear();
    let bounds = frame.area();
    let width = bounds.width.min(94);
    let height = bounds.height.min(19);
    let area = Rect::new(
        bounds.x + bounds.width.saturating_sub(width) / 2,
        bounds.y + bounds.height.saturating_sub(height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, area);
    let block = Block::bordered()
        .title(" Conectar sesión · Esc: cancelar ")
        .border_style(Style::default().fg(Color::Cyan));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let heading = if app.session_pending {
        format!("Navegador elegido: {}", BROWSERS[app.session_browser])
    } else {
        "¿Qué navegador tienes abierto?".into()
    };
    let [instructions, choices, hint, cancel] = Layout::vertical([
        Constraint::Length(6),
        Constraint::Length(if app.session_picker.is_some() { 6 } else { 4 }),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(inner);
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(heading).style(Style::default().fg(Color::Yellow)),
            Line::from("1. Mantén el navegador abierto y tu sesión iniciada en Chaturbate."),
            Line::from(
                "2. Instala Violentmonkey y scripts/cbrec-violentmonkey.user.js (ver README).",
            ),
            Line::from("3. En esa pestaña: «Enviar sesión a cbrec» y pega la dirección temporal."),
        ])
        .wrap(Wrap { trim: false }),
        instructions,
    );
    frame.render_widget(
        Paragraph::new("[Esc] Cancelar").style(Style::default().fg(Color::Cyan)),
        cancel,
    );
    app.buttons.push((cancel, KeyCode::Esc));
    if let Some(selected) = app.session_picker {
        let items = BROWSERS
            .iter()
            .enumerate()
            .map(|(index, browser)| ListItem::new(format!("[{}] {browser}", index + 1)));
        let mut state = ListState::default().with_selected(Some(selected));
        frame.render_stateful_widget(
            List::new(items)
                .highlight_symbol("> ")
                .highlight_style(Style::default().fg(Color::Cyan)),
            choices,
            &mut state,
        );
        for index in 0..usize::from(choices.height).min(BROWSERS.len()) {
            let browser = state.offset() + index;
            if browser >= BROWSERS.len() {
                break;
            }
            app.buttons.push((
                Rect::new(choices.x, choices.y + index as u16, choices.width, 1),
                KeyCode::Char(char::from(b'1' + browser as u8)),
            ));
        }
        frame.render_widget(
            Paragraph::new("↑/↓ y Enter, número o clic. No se leen perfiles automáticamente.")
                .wrap(Wrap { trim: true }),
            hint,
        );
    } else {
        let text = if let Some(url) = &app.session_url {
            format!("{url}\nCaduca en 120 s. Sesión solo en memoria durante esta ejecución.")
        } else {
            "Preparando la dirección temporal…".into()
        };
        frame.render_widget(
            Paragraph::new(text)
                .style(Style::default().fg(Color::Yellow))
                .wrap(Wrap { trim: false }),
            choices,
        );
    }
}
