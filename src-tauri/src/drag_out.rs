//! Dragging saved captures into other apps, like files out of a folder.

use crate::downloads::blocking;
use crate::pictures;
use crate::xbox::{log, Error, Result};
use std::path::PathBuf;
use tauri::WebviewWindow;
use tokio::sync::oneshot;

/// What the user sees under the pointer when there is no picture of the capture.
const TILE: &[u8] = include_bytes!("../icons/drag.png");

/// Goes on with a drag that began in the window. Other apps get copies of the files. The user sees
/// the `card` picture of the capture they grabbed.
pub async fn start(window: WebviewWindow, files: Vec<PathBuf>, card: Option<Vec<u8>>) -> Result<()> {
    let picture = card.and_then(|card| blocking(|| pictures::for_drag(&card)).ok());
    let picture = picture.unwrap_or_else(|| TILE.to_vec());
    let (report, outcome) = oneshot::channel();
    let handle = window.clone();
    let queued = window.run_on_main_thread(move || {
        let _ = report.send(begin(&handle, files, picture));
    });
    match queued {
        Ok(()) => outcome.await.unwrap_or(Err(Error::Canceled)),
        Err(error) => Err(failed(&error)),
    }
}

fn failed(error: &dyn std::error::Error) -> Error {
    // Some errors end with the name of the file, which is nobody else's business.
    let text = error.to_string();
    let reason = text.split(": ").next().unwrap_or_default();
    log::write(format!("drag: could not start ({reason})"));
    Error::msg("Couldn't drag this out of Greenroom. Choose Show in folder instead.")
}

fn begin(window: &WebviewWindow, files: Vec<PathBuf>, picture: Vec<u8>) -> Result<()> {
    #[cfg(target_os = "linux")]
    let window = &window.gtk_window().map_err(|error| failed(&error))?;
    // Without it, the files would stick to the pointer and land wherever the user clicks next.
    if !button_is_down(window) {
        return Ok(());
    }
    let count = files.len();
    drag::start_drag(
        window,
        drag::DragItem::Files(files),
        drag::Image::Raw(picture),
        move |result, _| log::write(format!("drag: files={count} {result:?}")),
        drag::Options::default(),
    )
    .map_err(|error| failed(&error))
}

#[cfg(target_os = "macos")]
fn button_is_down(_: &WebviewWindow) -> bool {
    objc2_app_kit::NSEvent::pressedMouseButtons() & 1 != 0
}

#[cfg(target_os = "linux")]
fn button_is_down(window: &gtk::ApplicationWindow) -> bool {
    use gtk::prelude::{SeatExt, WidgetExt};
    let mouse = window.display().default_seat().and_then(|seat| seat.pointer());
    window.window().zip(mouse).is_some_and(|(window, mouse)| {
        let (_, _, _, state) = window.device_position(&mouse);
        state.contains(gtk::gdk::ModifierType::BUTTON1_MASK)
    })
}

/// Windows ends such a drag by itself.
#[cfg(windows)]
fn button_is_down(_: &WebviewWindow) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tile_is_a_picture() {
        // On macOS, dragging would crash without one.
        let tile = image::load_from_memory(TILE).unwrap();
        assert_eq!((tile.width(), tile.height()), (128, 128));
    }
}
