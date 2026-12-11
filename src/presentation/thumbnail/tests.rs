use super::*;
use ratatui::{backend::TestBackend, Terminal};

#[test]
fn classic_image_preserves_pixels_caches_and_clears_its_placement() {
    let image = Arc::new(DynamicImage::ImageRgb8(image::ImageBuffer::from_fn(
        480,
        270,
        |x, y| image::Rgb([(x % 251) as u8, (y % 251) as u8, 79]),
    )));
    let mut renderer = PreviewRenderer::new();
    renderer.native = true;
    let mut terminal = Terminal::new(TestBackend::new(80, 40)).unwrap();
    renderer.begin_frame();
    terminal
        .draw(|frame| renderer.render(frame, Rect::new(2, 3, 60, 20), &image, 1))
        .unwrap();
    let pixels = STANDARD
        .decode(&renderer.native_image.as_ref().unwrap().payload)
        .unwrap();
    assert_eq!(pixels, image.to_rgb8().into_raw());
    let mut output = Vec::new();
    renderer.flush(&mut output).unwrap();
    assert!(output.starts_with(b"\x1b[4;3H\x1b_Ga=T,f=24,s=480,v=270"));
    assert!(!output.windows(4).any(|part| part == b"U=1,"));
    output.clear();
    renderer.flush(&mut output).unwrap();
    assert!(
        output.is_empty(),
        "No retransmitir una imagen estática en cada frame"
    );
    renderer.erase(&mut output).unwrap();
    assert_eq!(
        String::from_utf8(output.clone()).unwrap(),
        format!("\x1b_Ga=d,d=I,i={},p=1,q=2;\x1b\\", image_id())
    );
    renderer.begin_frame();
    output.clear();
    renderer.flush(&mut output).unwrap();
    assert!(
        String::from_utf8(output.clone())
            .unwrap()
            .contains("f=32,s=1,v=1"),
        "Inicio debe forzar el repintado con un píxel transparente"
    );
    output.clear();
    renderer.flush(&mut output).unwrap();
    assert!(output.is_empty());
    terminal
        .draw(|frame| renderer.render(frame, Rect::new(2, 3, 20, 10), &image, 2))
        .unwrap();
    let cached = renderer.native_image.as_ref().unwrap();
    assert_eq!(cached.zoom, 2);
    assert_eq!((cached.width, cached.height), (200, 112));
    assert_eq!(
        STANDARD.decode(&cached.payload).unwrap().len(),
        200 * 112 * 3
    );
}

#[test]
fn classic_payload_chunks_and_final_marker_are_bounded() {
    let mut output = Vec::new();
    write_native_image(&mut output, &"A".repeat(9000), 100, 30).unwrap();
    let text = String::from_utf8(output).unwrap();
    let commands: Vec<_> = text
        .split("\x1b\\")
        .filter(|part| !part.is_empty())
        .collect();
    assert_eq!(commands.len(), 3);
    for (index, command) in commands.iter().enumerate() {
        let (header, payload) = command.split_once(';').unwrap();
        assert!(payload.len() <= 4096);
        assert!(header.ends_with(if index == 2 { "m=0" } else { "m=1" }));
    }
}

#[test]
fn native_query_accepts_only_complete_matching_success() {
    assert!(native_reply(b"noise\x1b_Gi=42;OK\x1b\\", 42));
    assert!(!native_reply(b"\x1b_Gi=41;OK\x1b\\", 42));
    assert!(!native_reply(b"\x1b_Gi=42;ERROR\x1b\\", 42));
    assert!(!native_reply(b"\x1b_Gi=42;OK", 42));
    assert!(!native_reply(b"", 42));
    assert_eq!(
        fit_pixels(480, 270, Rect::new(0, 0, 60, 20), 10, 20),
        (480, 270)
    );
    assert_eq!(
        fit_pixels(480, 270, Rect::new(0, 0, 20, 10), 10, 20),
        (200, 112)
    );
}

#[cfg(unix)]
#[test]
fn native_query_handles_fragmented_replies_timeout_and_closed_peer() {
    use std::{io::Read, os::unix::net::UnixStream};
    let (mut client, mut server) = UnixStream::pair().unwrap();
    let peer = std::thread::spawn(move || {
        server
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let expected = format!("\x1b_Gi={},s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\", image_id() - 1);
        let mut request = vec![0; expected.len()];
        server.read_exact(&mut request).unwrap();
        assert_eq!(request, expected.as_bytes());
        write!(server, "\x1b_Gi={};O", image_id() - 1).unwrap();
        std::thread::sleep(Duration::from_millis(10));
        server.write_all(b"K\x1b\\").unwrap();
    });
    assert!(query_native(&mut client));
    peer.join().unwrap();
    let (mut client, server) = UnixStream::pair().unwrap();
    let start = std::time::Instant::now();
    assert!(!query_native(&mut client));
    assert!(start.elapsed() < Duration::from_secs(2));
    drop(server);
    assert!(!query_native(&mut client));
}

#[test]
fn native_protocol_encodes_the_source_and_reuses_the_state() {
    let image = Arc::new(DynamicImage::new_rgb8(480, 270));
    let mut renderer = PreviewRenderer::new();
    renderer.picker.set_protocol_type(ProtocolType::Kitty);
    let mut terminal = Terminal::new(TestBackend::new(30, 12)).unwrap();
    terminal
        .draw(|frame| renderer.render(frame, frame.area(), &image, 1))
        .unwrap();
    let symbols = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect::<String>();
    assert!(
        symbols.contains("\u{1b}_G"),
        "Kitty debe recibir una imagen, no bloques de texto"
    );
    let encoded = &renderer.encoded.as_ref().unwrap().0;
    assert!(Arc::ptr_eq(encoded, &image));
    terminal
        .draw(|frame| renderer.render(frame, frame.area(), &image, 1))
        .unwrap();
    terminal
        .draw(|frame| renderer.render(frame, frame.area(), &image, 2))
        .unwrap();
    assert_eq!(renderer.encoded.as_ref().unwrap().1, 2);
    assert_eq!((image.width(), image.height()), (480, 270));
}
#[test]
fn graphical_preview_keeps_natural_pixels_until_zoom_is_requested() {
    let image = Arc::new(DynamicImage::ImageRgb8(image::ImageBuffer::from_fn(
        480,
        260,
        |x, y| image::Rgb([(x % 251) as u8, (y % 251) as u8, 79]),
    )));
    let mut renderer = PreviewRenderer::new();
    renderer.picker.set_protocol_type(ProtocolType::Iterm2);
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    let pixels = |renderer: &PreviewRenderer| {
        let protocol = &renderer.encoded.as_ref().unwrap().2;
        let ratatui_image::protocol::StatefulProtocolType::ITerm2(encoded) =
            protocol.protocol_type()
        else {
            panic!("Se esperaba iTerm2");
        };
        let payload = encoded
            .data
            .split_once("doNotMoveCursor=1:")
            .unwrap()
            .1
            .trim_end_matches('\u{7}');
        image::load_from_memory(&STANDARD.decode(payload).unwrap())
            .unwrap()
            .to_rgb8()
    };
    terminal
        .draw(|frame| renderer.render(frame, frame.area(), &image, 1))
        .unwrap();
    let original = pixels(&renderer);
    assert_eq!(original.dimensions(), image.to_rgb8().dimensions());
    assert!(
        original == image.to_rgb8(),
        "Un panel grande debe conservar cada píxel original"
    );
    terminal
        .draw(|frame| renderer.render(frame, frame.area(), &image, 2))
        .unwrap();
    assert!(
        pixels(&renderer).width() > image.width() / 2,
        "El zoom explícito debe seguir ampliando el recorte"
    );
    terminal
        .draw(|frame| renderer.render(frame, Rect::new(0, 0, 20, 8), &image, 1))
        .unwrap();
    let fitted = pixels(&renderer);
    assert!(fitted.width() <= 200 && fitted.height() <= 160);
    assert_eq!((image.width(), image.height()), (480, 260));
}

#[test]
fn small_text_preview_uses_available_cells_for_detail() {
    let image = Arc::new(DynamicImage::ImageRgb8(image::ImageBuffer::from_pixel(
        10,
        10,
        image::Rgb([240, 80, 40]),
    )));
    let mut renderer = PreviewRenderer::new();
    let mut terminal = Terminal::new(TestBackend::new(30, 12)).unwrap();
    terminal
        .draw(|frame| renderer.render(frame, frame.area(), &image, 1))
        .unwrap();
    let painted = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .filter(|cell| matches!(cell.fg, ratatui::style::Color::Rgb(240, 80, 40)))
        .count();
    assert!(
        painted > 1,
        "El modo texto debe aprovechar más de una celda"
    );
}

#[test]
fn protocol_selection_is_explicit_and_validated() {
    assert_eq!(protocol_override(None).unwrap(), None);
    for (name, protocol) in [
        ("text", ProtocolType::Halfblocks),
        ("kitty", ProtocolType::Kitty),
        ("sixel", ProtocolType::Sixel),
        ("iterm2", ProtocolType::Iterm2),
    ] {
        assert_eq!(protocol_override(Some(name)).unwrap(), Some(protocol));
    }
    assert!(protocol_override(Some("invalid")).is_err());
}
#[test]
fn text_fallback_paints_pixels_without_reducing_the_source() {
    let image = Arc::new(DynamicImage::ImageRgb8(image::ImageBuffer::from_fn(
        480,
        270,
        |_, y| image::Rgb([240, (y % 255) as u8, 40]),
    )));
    let mut renderer = PreviewRenderer::new();
    let mut terminal = Terminal::new(TestBackend::new(30, 12)).unwrap();
    terminal
        .draw(|frame| renderer.render(frame, frame.area(), &image, 1))
        .unwrap();
    assert!(terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .any(
            |cell| matches!(cell.fg, ratatui::style::Color::Rgb(240, _, 40))
                || matches!(cell.bg, ratatui::style::Color::Rgb(240, _, 40))
        ));
    assert_eq!((image.width(), image.height()), (480, 270));
}

#[test]
fn moving_between_rooms_replaces_the_image_without_erasing_the_screen() {
    let image = Arc::new(DynamicImage::ImageRgb8(image::ImageBuffer::new(48, 27)));
    let area = Rect::new(2, 3, 60, 20);
    let mut renderer = PreviewRenderer::new();
    renderer.native = true;
    let mut terminal = Terminal::new(TestBackend::new(80, 40)).unwrap();
    let mut fotograma = |renderer: &mut PreviewRenderer, con_imagen: bool| {
        renderer.begin_frame();
        if con_imagen {
            terminal
                .draw(|frame| renderer.render(frame, area, &image, 1))
                .unwrap();
        }
        let mut output = Vec::new();
        renderer.flush(&mut output).unwrap();
        String::from_utf8(output).unwrap()
    };

    assert!(fotograma(&mut renderer, true).contains("f=24,s=48,v=27"));
    assert!(
        fotograma(&mut renderer, true).is_empty(),
        "la misma imagen en el mismo sitio no se retransmite al mover la selección"
    );
    // La sala nueva aún carga: la imagen anterior se sustituye por un píxel transparente.
    assert!(fotograma(&mut renderer, false).contains("f=32,s=1,v=1"));
    assert!(fotograma(&mut renderer, false).is_empty(), "solo una vez");
    // Vuelve la misma imagen (desde el caché): debe transmitirse otra vez.
    assert!(fotograma(&mut renderer, true).contains("f=24,s=48,v=27"));
}

#[test]
fn empty_area_draws_nothing() {
    let image = Arc::new(DynamicImage::ImageRgb8(image::ImageBuffer::new(48, 27)));
    let mut renderer = PreviewRenderer::new();
    renderer.native = true;
    let mut terminal = Terminal::new(TestBackend::new(80, 40)).unwrap();
    terminal
        .draw(|frame| renderer.render(frame, Rect::new(2, 3, 0, 0), &image, 1))
        .unwrap();
    assert!(renderer.native_image.is_none());
}
