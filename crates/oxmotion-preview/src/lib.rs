//! The preview window of oxmotion: it plays a project, and loads it again when a file is
//! saved.

mod app;
mod frames;
mod look;
mod playback;
mod session;
mod speaker;
#[cfg(test)]
mod testing;
mod watch;

use eframe::egui::ViewportBuilder;

pub use app::App;
pub use session::{Drawing, Found, MixedSound, ReadProps, Ready, Session, Source, Status};
pub use speaker::Samples;

/// The licence of Hack, the font that the window shows code in. It has to come with every
/// program that contains the font.
pub const HACK_LICENSE: &str = include_str!("../assets/Hack-LICENSE.txt");

/// Made by `assets/icon.tsx`.
const ICON: &[u8] = include_bytes!("../assets/icon.png");

/// Why the preview can't open.
#[derive(Debug, thiserror::Error)]
pub enum PreviewError {
    #[error("can't open a window: {0}")]
    Window(#[from] eframe::Error),
}

/// Opens the window, and returns when it is closed.
pub fn run(source: Source) -> Result<(), PreviewError> {
    let project = source.root.file_name().unwrap_or(source.root.as_os_str());
    let title = format!("{} · oxmotion", project.to_string_lossy());
    let icon = eframe::icon_data::from_png_bytes(ICON).expect("the icon is a PNG image");
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(title)
            .with_icon(icon)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([560.0, 360.0]),
        ..eframe::NativeOptions::default()
    };
    // The first name is for the window manager, which finds icons and settings with it.
    eframe::run_native(
        "oxmotion",
        options,
        Box::new(|window| Ok(Box::new(App::new(&window.egui_ctx, source)?))),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_icon_can_be_read() {
        let icon = eframe::icon_data::from_png_bytes(super::ICON).unwrap();
        assert_eq!((icon.width, icon.height), (256, 256));
    }
}
