use super::*;
use ratatui::{backend::TestBackend, Terminal};

fn app() -> DiscoveryTui {
    DiscoveryTui::new(TuiInitial {
        tag: String::new(),
        page_size: 20,
        session_present: false,
        max_recordings: 3,
        quality: VideoQuality::Best,
        output_folder: PathBuf::from("/tmp/cbrec-test"),
    })
}
fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
fn text(app: &mut DiscoveryTui, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| render(frame, app)).unwrap();
    terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect()
}

#[test]
fn paging_keeps_the_current_page_on_error_and_stops_at_the_end() {
    let mut app = app();
    assert!(matches!(app.home(), Some(TuiAction::Search(query, 0, _)) if query.is_empty()));
    app.update(TuiEvent::Rooms(
        "#gaming".into(),
        0,
        app.search_generation,
        Ok(TuiPage {
            rooms: vec![TuiRoom::new(
                "alice".into(),
                42,
                "public".into(),
                "hello".into(),
            )],
            total: Some(39),
            has_more: true,
        }),
    ));
    assert!(app.change_page(false).is_none());
    assert!(
        matches!(app.change_page(true), Some(TuiAction::Search(query, 20, _)) if query == "#gaming")
    );
    assert!(app.change_page(true).is_none());
    app.update(TuiEvent::Rooms(
        String::new(),
        20,
        app.search_generation,
        Err("Sin red".into()),
    ));
    assert_eq!(app.offset, 0);
    assert_eq!(app.selected_model().as_deref(), Some("alice"));
    assert!(app.has_more);
    app.update(TuiEvent::Rooms(
        "#gaming".into(),
        20,
        app.search_generation,
        Ok(TuiPage {
            rooms: vec![],
            total: Some(39),
            has_more: false,
        }),
    ));
    assert!(app.change_page(true).is_none());
    assert!(text(&mut app, 110, 36).contains("Página 2 de 2"));
    let (button, _) = app
        .buttons
        .iter()
        .find(|(_, code)| *code == KeyCode::PageUp)
        .unwrap();
    assert!(matches!(
        app.handle_mouse(MouseEvent {
            column: button.x,
            row: button.y,
            kind: MouseEventKind::Down(MouseButton::Left),
            modifiers: KeyModifiers::NONE
        }),
        Some(TuiAction::Search(_, 0, _))
    ));
}

#[test]
fn pasted_url_does_not_trigger_shortcuts_and_new_search_can_replace_loading() {
    let mut app = app();
    app.home();
    app.handle_key(key(KeyCode::Char('/')));
    for c in "https://chaturbate.com/alice/?q=record".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    assert_eq!(app.query, "https://chaturbate.com/alice/?q=record");
    assert!(
        matches!(app.handle_key(key(KeyCode::Enter)), Some(TuiAction::Search(query, 0, _)) if query.contains("/alice/"))
    );
    app.query.clear();
    app.editing = true;
    app.append_query("@bob\n\u{1b}");
    assert_eq!(app.query, "@bob");
    app.append_query(&"x".repeat(600));
    assert_eq!(app.query.len(), 512);
}

#[test]
fn stale_page_cannot_finish_a_newer_search_and_retry_repeats_the_failed_request() {
    let mut app = app();
    app.home();
    let old_generation = app.search_generation;
    app.query = "#music".into();
    app.search();
    let generation = app.search_generation;
    app.update(TuiEvent::Rooms(
        String::new(),
        0,
        old_generation,
        Ok(TuiPage {
            rooms: vec![],
            total: Some(0),
            has_more: false,
        }),
    ));
    assert!(app.loading);
    app.update(TuiEvent::Rooms(
        String::new(),
        0,
        generation,
        Err("Sin red".into()),
    ));
    assert!(!app.loading);
    assert!(
        matches!(app.handle_key(key(KeyCode::Char('R'))), Some(TuiAction::Search(query, 0, _)) if query == "#music")
    );
}

#[test]
fn session_wizard_requires_browser_choice_and_supports_cancel() {
    let mut app = app();
    assert!(app.handle_key(key(KeyCode::Char('a'))).is_none());
    let rendered = text(&mut app, 110, 36);
    assert!(rendered.contains("¿Qué navegador tienes abierto?"));
    assert!(rendered.contains("sesión iniciada"));
    assert!(rendered.contains("Violentmonkey"));
    assert!(app.handle_key(key(KeyCode::Char('r'))).is_none());
    let (button, _) = app
        .buttons
        .iter()
        .find(|(_, code)| *code == KeyCode::Char('2'))
        .unwrap();
    assert!(matches!(
        app.handle_mouse(MouseEvent {
            column: button.x,
            row: button.y,
            kind: MouseEventKind::Down(MouseButton::Left),
            modifiers: KeyModifiers::NONE
        }),
        Some(TuiAction::ConnectSession)
    ));
    assert_eq!(app.session_browser, 1);
    assert!(app.handle_key(key(KeyCode::Char('a'))).is_none());
    assert!(matches!(
        app.handle_key(key(KeyCode::Esc)),
        Some(TuiAction::CancelSession)
    ));
    app.update(TuiEvent::SessionFinished(false, "Cancelada".into()));
    assert!(!app.session_pending);
    app.update(TuiEvent::SessionUrl(
        "http://127.0.0.1:1234/cancelled".into(),
    ));
    assert!(app.session_url.is_none());
    assert!(!app.session_pending);
    for (w, h) in [(1, 1), (20, 8), (80, 24)] {
        app.handle_key(key(KeyCode::Char('a')));
        text(&mut app, w, h);
        app.handle_key(key(KeyCode::Esc));
    }
}

#[test]
fn changing_room_requests_its_thumbnail() {
    let mut app = app();
    app.screen = Screen::Browse;
    app.rooms = vec![
        TuiRoom::new("alice".into(), 10, "public".into(), "Uno".into()),
        TuiRoom::new("bob".into(), 20, "public".into(), "Dos".into()),
    ];
    assert!(
        matches!(app.handle_key(key(KeyCode::Down)), Some(TuiAction::Preview(model)) if model == "bob")
    );
    assert!(app.preview_pending);
    assert!(app.handle_key(key(KeyCode::Down)).is_none());
    assert!(
        matches!(app.handle_key(key(KeyCode::Up)), Some(TuiAction::Preview(model)) if model == "alice")
    );
}

#[test]
fn obsolete_thumbnail_events_cannot_finish_the_selected_request() {
    let mut app = app();
    app.screen = Screen::Browse;
    app.rooms = vec![TuiRoom::new(
        "bob".into(),
        20,
        "public".into(),
        "Dos".into(),
    )];
    app.preview_pending = true;
    app.update(TuiEvent::Preview(
        "alice".into(),
        Err("Respuesta anterior".into()),
    ));
    assert!(app.preview_pending);
    assert!(!app.notice.contains("Respuesta anterior"));
}

#[test]
fn preview_failure_is_visible_and_retry_restores_loading() {
    let mut app = app();
    app.screen = Screen::Room;
    app.rooms = vec![TuiRoom::new(
        "alice".into(),
        10,
        "public".into(),
        "Uno".into(),
    )];
    app.update(TuiEvent::Preview(
        "alice".into(),
        Err("El CDN no respondió".into()),
    ));
    let rendered = text(&mut app, 110, 36);
    assert!(rendered.contains("No se pudo cargar la miniatura"));
    assert!(rendered.contains("El CDN no respondió"));
    assert!(
        matches!(app.handle_key(key(KeyCode::Char('t'))), Some(TuiAction::RefreshPreview(model)) if model == "alice")
    );
    assert!(app.preview_error.is_none());
    assert!(app.preview_pending);
    assert!(text(&mut app, 110, 36).contains("Cargando miniatura"));
    app.update(TuiEvent::Preview(
        "alice".into(),
        Ok(Arc::new(DynamicImage::new_rgb8(480, 270))),
    ));
    assert!(!app.preview_pending);
    assert!(app.preview_error.is_none());
    assert!(app.preview.is_some());
}

#[test]
fn toolbar_clicks_and_room_scrolling_use_the_keyboard_actions() {
    let mut app = app();
    text(&mut app, 110, 36);
    let (button, _) = app
        .buttons
        .iter()
        .find(|(_, code)| *code == KeyCode::Char('g'))
        .unwrap();
    let click = |column, row, kind| MouseEvent {
        column,
        row,
        kind,
        modifiers: KeyModifiers::NONE,
    };
    assert!(app
        .handle_mouse(click(
            button.x,
            button.y,
            MouseEventKind::Down(MouseButton::Left)
        ))
        .is_none());
    assert!(app.screen == Screen::Recordings);
    app.screen = Screen::Browse;
    app.rooms = vec![
        TuiRoom::new("alice".into(), 10, "public".into(), "Uno".into()),
        TuiRoom::new("bob".into(), 20, "public".into(), "Dos".into()),
    ];
    text(&mut app, 110, 36);
    let row = app.room_rows[1].0;
    assert!(
        matches!(app.handle_mouse(click(row.x, row.y, MouseEventKind::Down(MouseButton::Left))), Some(TuiAction::Preview(model)) if model == "bob")
    );
    assert!(
        matches!(app.handle_mouse(click(row.x, row.y, MouseEventKind::ScrollUp)), Some(TuiAction::Preview(model)) if model == "alice")
    );
    assert!(app
        .handle_mouse(click(
            row.x,
            row.y,
            MouseEventKind::Down(MouseButton::Right)
        ))
        .is_none());
    app.editing = true;
    assert!(app
        .handle_mouse(click(row.x, row.y, MouseEventKind::ScrollDown))
        .is_none());
    assert_eq!(app.selected, 0);
    app.editing = false;
    assert!(
        matches!(app.handle_mouse(click(row.x, row.y, MouseEventKind::ScrollDown)), Some(TuiAction::Preview(model)) if model == "bob")
    );
    // Un clic fuera de botones y filas no cambia nada.
    let (x, y) = (0..36)
        .flat_map(|y| (0..110).map(move |x| (x, y)))
        .find(|&(x, y)| {
            let punto = (x, y).into();
            !app.buttons.iter().any(|(area, _)| area.contains(punto))
                && !app.room_rows.iter().any(|(area, _)| area.contains(punto))
        })
        .unwrap();
    assert!(app
        .handle_mouse(click(x, y, MouseEventKind::Down(MouseButton::Left)))
        .is_none());
    assert_eq!(app.selected, 1);
    // Con el asistente de sesión pendiente, las filas de detrás no se seleccionan.
    let first = app.room_rows[0].0;
    app.session_pending = true;
    assert!(app
        .handle_mouse(click(
            first.x,
            first.y,
            MouseEventKind::Down(MouseButton::Left)
        ))
        .is_none());
    assert_eq!(app.selected, 1);
}

#[test]
fn toolbar_is_clipped_and_recording_rows_select_without_loading_images() {
    let mut app = app();
    for (width, height) in [(1, 1), (20, 8), (110, 36)] {
        text(&mut app, width, height);
        assert!(app
            .buttons
            .iter()
            .all(|(area, _)| area.right() <= width && area.bottom() <= height));
    }
    app.active.insert("alice".into(), ("alice.mp4".into(), 10));
    app.active.insert("bob".into(), ("bob.mp4".into(), 20));
    app.screen = Screen::Recordings;
    app.confirm_quit = true;
    text(&mut app, 110, 36);
    let row = app.room_rows[1].0;
    assert!(app
        .handle_mouse(MouseEvent {
            column: row.x,
            row: row.y,
            kind: MouseEventKind::Down(MouseButton::Left),
            modifiers: KeyModifiers::NONE
        })
        .is_none());
    assert_eq!(app.selected_model().as_deref(), Some("bob"));
    assert!(!app.confirm_quit);
}

#[test]
fn home_search_room_navigation_and_quit_are_distinct() {
    let mut app = app();
    assert!(text(&mut app, 100, 32).contains("Inicio"));
    assert!(
        matches!(app.handle_key(key(KeyCode::Enter)), Some(TuiAction::Search(tag, 0, _)) if tag.is_empty())
    );
    app.update(TuiEvent::Rooms(
        "#gaming".into(),
        0,
        app.search_generation,
        Ok(TuiPage {
            rooms: vec![TuiRoom::new(
                "alice".into(),
                42,
                "public".into(),
                "hello".into(),
            )],
            total: Some(1),
            has_more: false,
        }),
    ));
    app.move_up();
    app.move_down();
    assert_eq!(app.selected, 0);
    assert!(
        matches!(app.handle_key(key(KeyCode::Enter)), Some(TuiAction::Preview(model)) if model == "alice")
    );
    let rendered = text(&mut app, 100, 32);
    assert!(rendered.contains("alice"));
    assert!(rendered.contains("42 espectadores"));
    assert!(rendered.contains("hello"));
    assert!(app.handle_key(key(KeyCode::Esc)).is_none());
    assert!(app.screen == Screen::Browse);
    assert!(
        matches!(app.handle_key(key(KeyCode::Esc)), Some(TuiAction::Search(query, 0, _)) if query.is_empty())
    );
    assert!(app.screen == Screen::Home);
    assert!(matches!(
        app.handle_key(key(KeyCode::Esc)),
        Some(TuiAction::Quit)
    ));
}

#[test]
fn editing_does_not_activate_record_or_quit_shortcuts() {
    let mut app = app();
    app.query.clear();
    app.handle_key(key(KeyCode::Char('/')));
    assert!(app.handle_key(key(KeyCode::Char('q'))).is_none());
    assert!(app.handle_key(key(KeyCode::Char('r'))).is_none());
    assert_eq!(app.query, "qr");
    app.handle_key(key(KeyCode::Backspace));
    assert!(
        matches!(app.handle_key(key(KeyCode::Enter)), Some(TuiAction::Search(tag, 0, _)) if tag == "q")
    );
}

#[test]
fn recording_requires_selection_and_quit_confirms_active_jobs() {
    let mut app = app();
    assert!(app.handle_key(key(KeyCode::Char('r'))).is_none());
    app.update(TuiEvent::Recording("alice".into(), PathBuf::from("a.mp4")));
    assert!(app.handle_key(key(KeyCode::Char('q'))).is_none());
    assert!(matches!(
        app.handle_key(key(KeyCode::Char('q'))),
        Some(TuiAction::Quit)
    ));
    app.confirm_quit = false;
    app.editing = true;
    assert!(app
        .handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL))
        .is_none());
    assert!(!app.editing);
    assert!(matches!(
        app.handle_key(key(KeyCode::Char('q'))),
        Some(TuiAction::Quit)
    ));
    app.update(TuiEvent::Finished("alice".into(), "Conservado".into()));
    assert!(app.active.is_empty());
}

#[test]
fn preview_and_empty_error_states_render_at_small_sizes() {
    let mut app = app();
    app.update(TuiEvent::Rooms(
        "#gaming".into(),
        0,
        app.search_generation,
        Err("Sin conexión".into()),
    ));
    assert!(!app.loading);
    assert!(app.notice.contains("Sin conexión"));
    app.update(TuiEvent::Rooms(
        "#gaming".into(),
        0,
        app.search_generation,
        Ok(TuiPage {
            rooms: Vec::new(),
            total: Some(0),
            has_more: false,
        }),
    ));
    app.screen = Screen::Browse;
    for (width, height) in [(1, 1), (20, 8), (80, 24), (160, 50)] {
        text(&mut app, width, height);
    }
    app.rooms.push(TuiRoom::new(
        "alice".into(),
        1,
        "public\n".into(),
        "hello\u{1b}[31m".into(),
    ));
    assert_eq!(app.rooms[0].subject, "hello [31m");
    app.update(TuiEvent::Preview(
        "alice".into(),
        Ok(Arc::new(DynamicImage::new_rgb8(480, 270))),
    ));
    assert!(!text(&mut app, 100, 40).contains("Kitty"));
    assert_eq!(app.preview.as_ref().unwrap().1.width(), 480);
    app.update(TuiEvent::Preview(
        "alice".into(),
        Err("Imagen no válida".into()),
    ));
    assert!(app.notice.contains("Imagen no válida"));
    app.handle_key(key(KeyCode::Char('f')));
    app.handle_key(key(KeyCode::Char('+')));
    text(&mut app, 160, 50);
    assert!(app.focused);
    assert_eq!(app.zoom, 2);
}
#[test]
fn recordings_remain_selectable_after_changing_search_and_home_cannot_record_a_hidden_room() {
    let mut app = app();
    app.rooms.push(TuiRoom::new(
        "alice".into(),
        1,
        "public".into(),
        "hello".into(),
    ));
    assert!(app.handle_key(key(KeyCode::Char('r'))).is_none());
    app.update(TuiEvent::Recording("bob".into(), PathBuf::from("bob.mp4")));
    app.handle_key(key(KeyCode::Char('g')));
    assert!(
        matches!(app.handle_key(key(KeyCode::Char('s'))), Some(TuiAction::Stop(model)) if model == "bob")
    );
    app.handle_key(key(KeyCode::End));
    assert_eq!(app.selected, 0);
    app.update(TuiEvent::Progress("bob".into(), 1024));
    assert!(text(&mut app, 100, 32).contains("bob"));
    app.handle_key(key(KeyCode::Char('h')));
    assert!(app.screen == Screen::Home);
    app.session_pending = true;
    app.update(TuiEvent::SessionUrl(
        "http://127.0.0.1:1234/cbrec-session/test".into(),
    ));
    assert!(text(&mut app, 110, 36).contains("Violentmonkey"));
    app.update(TuiEvent::SessionFinished(true, "Recibida".into()));
    assert!(app.session_url.is_none());
    assert!(app.session_present);
    assert!(app.handle_key(key(KeyCode::Char('a'))).is_none());
    assert!(matches!(
        app.handle_key(key(KeyCode::Enter)),
        Some(TuiAction::ConnectSession)
    ));
}

#[test]
fn preview_zoom_keeps_source_resolution() {
    let mut app = app();
    let image = Arc::new(DynamicImage::new_rgb8(480, 270));
    app.rooms.push(TuiRoom::new(
        "alice".into(),
        1,
        "public".into(),
        "hello".into(),
    ));
    app.screen = Screen::Room;
    app.update(TuiEvent::Preview("alice".into(), Ok(image.clone())));
    app.handle_key(key(KeyCode::Char('+')));
    text(&mut app, 80, 24);
    assert_eq!(app.zoom, 2);
    assert_eq!((image.width(), image.height()), (480, 270));
}

#[test]
fn home_shows_tabs_one_shortcut_row_and_room_details() {
    let mut app = app();
    let rendered = text(&mut app, 110, 36);
    assert!(rendered.contains("Inicio"));
    assert!(rendered.contains("buscar #tag, @usuario o URL"));
    assert_eq!(
        rendered.matches("grabaciones").count(),
        1,
        "atajos sin duplicar"
    );
    let (tab, _) = app
        .buttons
        .iter()
        .find(|(_, code)| *code == KeyCode::Char('g'))
        .unwrap();
    assert_eq!(tab.y, 0, "Grabaciones es una pestaña de la cabecera");
    app.handle_mouse(MouseEvent {
        column: tab.x,
        row: tab.y,
        kind: MouseEventKind::Down(MouseButton::Left),
        modifiers: KeyModifiers::NONE,
    });
    assert!(app.screen == Screen::Recordings);

    app.screen = Screen::Browse;
    let now = chrono::Utc::now().timestamp();
    app.rooms = vec![
        TuiRoom::new("alice".into(), 1500, "public".into(), "hola".into())
            .con_detalles(&["latina".into(), "new\u{1b}[31m".into()], Some(now - 7500)),
    ];
    app.update(TuiEvent::Recording("alice".into(), PathBuf::from("a.mp4")));
    let rendered = text(&mut app, 110, 36);
    assert!(rendered.contains("⏺"));
    assert!(rendered.contains("1.5k"));
    assert!(rendered.contains("2h05"));
    assert!(rendered.contains("#latina"));
    assert!(!rendered.contains('\u{1b}'));
}

#[test]
fn keyboard_shortcuts_cycle_quality_zoom_and_selection_limits() {
    let mut app = app();
    app.screen = Screen::Browse;
    app.rooms = ["alice", "bob", "carol"]
        .into_iter()
        .map(|name| TuiRoom::new(name.into(), 1, "public".into(), String::new()))
        .collect();

    for expected in [
        VideoQuality::P720,
        VideoQuality::P480,
        VideoQuality::AudioOnly,
        VideoQuality::Best,
    ] {
        app.handle_key(key(KeyCode::Char('c')));
        assert_eq!(app.quality, expected);
    }
    assert!(app.notice.contains("Calidad"));

    app.handle_key(key(KeyCode::Char('-')));
    assert_eq!(app.zoom, 1, "el zoom no baja de 1");
    for _ in 0..6 {
        app.handle_key(key(KeyCode::Char('+')));
    }
    assert_eq!(app.zoom, 4, "el zoom no pasa de 4");

    assert!(
        matches!(app.handle_key(key(KeyCode::End)), Some(TuiAction::Preview(model)) if model == "carol")
    );
    assert!(app.handle_key(key(KeyCode::End)).is_none());
    assert!(
        matches!(app.handle_key(key(KeyCode::Home)), Some(TuiAction::Preview(model)) if model == "alice")
    );
    assert!(app.handle_key(key(KeyCode::Home)).is_none());

    assert!(
        matches!(app.handle_key(key(KeyCode::Char('o'))), Some(TuiAction::OpenRoom(model)) if model == "alice")
    );
    assert!(
        matches!(app.handle_key(key(KeyCode::Char('r'))), Some(TuiAction::Record(model, VideoQuality::Best)) if model == "alice")
    );
    assert!(matches!(
        app.handle_key(key(KeyCode::Char('l'))),
        Some(TuiAction::OpenSite)
    ));
    assert!(
        app.handle_key(key(KeyCode::Char(']'))).is_none(),
        "sin más páginas no se pide otra"
    );
    assert!(matches!(
        app.handle_key(key(KeyCode::Char('p'))),
        Some(TuiAction::Search(query, 0, _)) if query.is_empty()
    ));
    assert!(app.screen == Screen::Home);
}

#[test]
fn browser_picker_stays_in_range_and_recordings_selection_follows_finished_jobs() {
    let mut app = app();
    app.handle_key(key(KeyCode::Char('a')));
    app.handle_key(key(KeyCode::Up));
    assert_eq!(app.session_picker, Some(0));
    for _ in 0..10 {
        app.handle_key(key(KeyCode::Down));
    }
    assert_eq!(app.session_picker, Some(BROWSERS.len() - 1));
    assert!(app.handle_key(key(KeyCode::Char('x'))).is_none());
    app.handle_key(key(KeyCode::Esc));
    assert!(app.session_picker.is_none());

    app.update(TuiEvent::Recording("alice".into(), PathBuf::from("a.mp4")));
    app.update(TuiEvent::Recording("bob".into(), PathBuf::from("b.mp4")));
    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.selected_model().as_deref(), Some("bob"));
    app.update(TuiEvent::Finished("bob".into(), "Guardado".into()));
    assert_eq!(
        app.selected, 0,
        "la selección vuelve a una grabación existente"
    );
    assert_eq!(app.notice, "Guardado");
    app.update(TuiEvent::Notice("Aviso".into()));
    assert_eq!(app.notice, "Aviso");
}
