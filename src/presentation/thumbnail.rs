//! Conserva la imagen original y codifica para el protocolo gráfico del terminal una sola vez.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{imageops::FilterType, DynamicImage};
use ratatui::{layout::Rect, Frame};
use ratatui_image::{
    picker::{cap_parser::QueryStdioOptions, Picker, ProtocolType},
    protocol::StatefulProtocol,
    Resize, StatefulImage,
};
use std::io::{self, Write};
use std::sync::Arc;
use std::time::Duration;

pub(crate) const BACKGROUND: ratatui::style::Color = ratatui::style::Color::Rgb(16, 18, 24);

struct NativeImage {
    source: Arc<DynamicImage>,
    zoom: u16,
    area: Rect,
    payload: String,
    width: u32,
    height: u32,
}

pub(crate) struct PreviewRenderer {
    picker: Picker,
    encoded: Option<(Arc<DynamicImage>, u16, StatefulProtocol)>,
    native: bool,
    native_image: Option<NativeImage>,
    pending: bool,
    sent: bool,
    /// El terminal muestra una imagen real (no la colocación transparente).
    imagen_visible: bool,
}

impl PreviewRenderer {
    pub fn new() -> Self {
        Self {
            picker: Picker::halfblocks(),
            encoded: None,
            native: false,
            native_image: None,
            pending: false,
            sent: false,
            imagen_visible: false,
        }
    }

    pub fn detect(&mut self) -> anyhow::Result<()> {
        let selected = protocol_override(std::env::var("CBREC_IMAGE_PROTOCOL").ok().as_deref())?;
        if selected == Some(ProtocolType::Halfblocks) {
            self.picker = Picker::halfblocks();
            return Ok(());
        }
        // Consultar Kitty clásico evita depender de los placeholders Unicode de ratatui-image.
        self.native =
            (selected.is_none() || selected == Some(ProtocolType::Kitty)) && query_native_support();
        let options = QueryStdioOptions {
            timeout: Duration::from_millis(250),
            ..QueryStdioOptions::default()
        };
        self.picker =
            Picker::from_query_stdio_with_options(options).unwrap_or_else(|_| Picker::halfblocks());
        if let Some(protocol) = selected {
            self.picker.set_protocol_type(protocol);
        }
        self.encoded = None;
        Ok(())
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect, image: &Arc<DynamicImage>, zoom: u16) {
        if area.is_empty() || image.width() == 0 || image.height() == 0 {
            return;
        }
        let zoom = zoom.max(1);
        if self.native {
            let changed = !self.native_image.as_ref().is_some_and(|cached| {
                Arc::ptr_eq(&cached.source, image) && cached.zoom == zoom && cached.area == area
            });
            if changed {
                let font = self.picker.font_size();
                let view = image.crop_imm(
                    (image.width() - (image.width() / u32::from(zoom)).max(1)) / 2,
                    (image.height() - (image.height() / u32::from(zoom)).max(1)) / 2,
                    (image.width() / u32::from(zoom)).max(1),
                    (image.height() / u32::from(zoom)).max(1),
                );
                let (width, height) =
                    fit_pixels(image.width(), image.height(), area, font.width, font.height);
                let view = view.resize_exact(width, height, FilterType::Lanczos3);
                self.native_image = Some(NativeImage {
                    source: image.clone(),
                    zoom,
                    area,
                    width,
                    height,
                    payload: STANDARD.encode(view.to_rgb8().as_raw()),
                });
                self.sent = false;
            }
            self.pending = self.native_image.is_some();
            return;
        }
        if !self
            .encoded
            .as_ref()
            .is_some_and(|(original, previous_zoom, _)| {
                Arc::ptr_eq(original, image) && *previous_zoom == zoom
            })
        {
            let width = (image.width() / u32::from(zoom)).max(1);
            let height = (image.height() / u32::from(zoom)).max(1);
            let view = image.crop_imm(
                (image.width() - width) / 2,
                (image.height() - height) / 2,
                width,
                height,
            );
            self.encoded = Some((image.clone(), zoom, self.picker.new_resize_protocol(view)));
        }
        if let Some((_, _, protocol)) = &mut self.encoded {
            // Ampliar sin pedir zoom suaviza la imagen; en texto, más celdas sí aportan detalle.
            let resize = if zoom > 1 || self.picker.protocol_type() == ProtocolType::Halfblocks {
                Resize::Scale(Some(FilterType::Lanczos3))
            } else {
                Resize::Fit(Some(FilterType::Lanczos3))
            };
            frame.render_stateful_widget(StatefulImage::default().resize(resize), area, protocol);
        }
    }

    pub fn is_native(&self) -> bool {
        self.native
    }

    pub fn begin_frame(&mut self) {
        self.pending = false;
    }

    pub fn erase(&mut self, output: &mut impl Write) -> io::Result<()> {
        if self.native {
            write!(output, "\x1b_Ga=d,d=I,i={},p=1,q=2;\x1b\\", image_id())?;
            output.flush()?;
            self.sent = false;
        }
        Ok(())
    }

    pub fn flush(&mut self, output: &mut impl Write) -> io::Result<()> {
        // Sin vista previa en este fotograma: se sustituye la imagen sin limpiar la pantalla.
        if self.native && !self.pending && (!self.sent || self.imagen_visible) {
            // La colocación transparente fuerza el repintado tras borrar la última imagen en Konsole.
            write!(
                output,
                "\x1b_Ga=T,f=32,s=1,v=1,i={},p=1,C=1,q=2;AAAAAA==\x1b\\",
                image_id()
            )?;
            output.flush()?;
            self.sent = true;
            self.imagen_visible = false;
            // Si vuelve la misma imagen hay que retransmitirla.
            self.native_image = None;
        }
        if self.pending && !self.sent {
            if let Some(image) = &self.native_image {
                write!(output, "\x1b[{};{}H", image.area.y + 1, image.area.x + 1)?;
                write_native_image(output, &image.payload, image.width, image.height)?;
                output.flush()?;
                self.sent = true;
                self.imagen_visible = true;
            }
        }
        Ok(())
    }
}

fn image_id() -> u32 {
    (std::process::id() & 0x3fff_ffff) | 0x4000_0000
}

fn fit_pixels(
    width: u32,
    height: u32,
    area: Rect,
    font_width: u16,
    font_height: u16,
) -> (u32, u32) {
    let scale = (f64::from(area.width) * f64::from(font_width.max(1)) / f64::from(width))
        .min(f64::from(area.height) * f64::from(font_height.max(1)) / f64::from(height))
        .min(1.0);
    (
        (f64::from(width) * scale).floor().max(1.0) as u32,
        (f64::from(height) * scale).floor().max(1.0) as u32,
    )
}

fn write_native_image(
    output: &mut impl Write,
    payload: &str,
    width: u32,
    height: u32,
) -> io::Result<()> {
    for (index, chunk) in payload.as_bytes().chunks(4096).enumerate() {
        let more = u8::from((index + 1) * 4096 < payload.len());
        if index == 0 {
            write!(
                output,
                "\x1b_Ga=T,f=24,s={width},v={height},i={},p=1,C=1,q=2,m={more};",
                image_id()
            )?;
        } else {
            write!(output, "\x1b_Gm={more};")?;
        }
        output.write_all(chunk)?;
        output.write_all(b"\x1b\\")?;
    }
    Ok(())
}

#[cfg(unix)]
fn query_native_support() -> bool {
    use std::fs::OpenOptions;
    let Ok(mut tty) = OpenOptions::new().read(true).write(true).open("/dev/tty") else {
        return false;
    };
    query_native(&mut tty)
}

#[cfg(unix)]
fn query_native(tty: &mut (impl std::io::Read + Write + std::os::fd::AsFd)) -> bool {
    use rustix::event::{poll, PollFd, PollFlags, Timespec};
    use std::time::Instant;
    let id = image_id() - 1;
    if write!(tty, "\x1b_Gi={id},s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\")
        .and_then(|_| tty.flush())
        .is_err()
    {
        return false;
    }
    let deadline = Instant::now() + Duration::from_millis(250);
    let mut reply = Vec::new();
    while Instant::now() < deadline && reply.len() < 512 {
        let Ok(timeout) = Timespec::try_from(deadline.saturating_duration_since(Instant::now()))
        else {
            break;
        };
        let mut fds = [PollFd::new(&*tty, PollFlags::IN)];
        match poll(&mut fds, Some(&timeout)) {
            Err(rustix::io::Errno::INTR) => continue,
            Ok(ready) if ready > 0 && fds[0].revents().contains(PollFlags::IN) => {}
            _ => break,
        }
        let mut buffer = [0; 128];
        match tty.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => reply.extend_from_slice(&buffer[..count]),
        }
        if native_reply(&reply, id) {
            return true;
        }
    }
    false
}

fn native_reply(reply: &[u8], id: u32) -> bool {
    let expected = format!("\x1b_Gi={id};OK\x1b\\");
    reply
        .windows(expected.len())
        .any(|part| part == expected.as_bytes())
}

#[cfg(not(unix))]
fn query_native_support() -> bool {
    false
}

fn protocol_override(value: Option<&str>) -> anyhow::Result<Option<ProtocolType>> {
    Ok(match value.unwrap_or("auto") {
        "auto" => None,
        "text" => Some(ProtocolType::Halfblocks),
        "kitty" => Some(ProtocolType::Kitty),
        "sixel" => Some(ProtocolType::Sixel),
        "iterm2" => Some(ProtocolType::Iterm2),
        _ => anyhow::bail!("CBREC_IMAGE_PROTOCOL debe ser auto, text, kitty, sixel o iterm2"),
    })
}

#[cfg(test)]
// Ruta explícita: los ejemplos incluyen este archivo con #[path].
#[path = "thumbnail/tests.rs"]
mod tests;
