//! Sets the desktop window icon from the approved Ecumenci Golden Tree PNG.
//!
//! Bevy 0.20 creates the winit window after startup systems may have run, so
//! the icon is applied on the first Update that sees a window, then the
//! resource is removed. The PNG is embedded so the working directory does not
//! matter. On Windows, `build.rs` also embeds `apokruphos.ico` into the
//! binary for the executable file icon.
//!
//! Web builds leave this module out: a browser page has its own favicon.

use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use image::imageops::FilterType;

/// Square PNG used for the window / taskbar icon (title bar is resized to 32).
const ICON_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../varif-art/app-icon/png/apokruphos_256.png"
));

/// Title-bar size: 16×16 at 100% display scale, 32×32 at 200%. Windows scales
/// a large image down poorly, so it is resized here.
const TITLE_BAR: u32 = 32;

/// Plugin that paints the Ecumenci Golden Tree on the window chrome.
pub struct WindowIconPlugin;

impl Plugin for WindowIconPlugin {
    fn build(&self, app: &mut App) {
        match icons(ICON_PNG) {
            Ok(icon) => {
                app.insert_resource(icon)
                    .add_systems(Update, set.run_if(resource_exists::<WindowIcon>));
            }
            Err(error) => warn!("Window icon: cannot read the embedded PNG: {error}"),
        }
    }
}

#[derive(Resource)]
struct WindowIcon {
    title_bar: winit::window::Icon,
    /// Windows taskbar / Alt+Tab; unused on Linux and macOS.
    #[cfg(target_os = "windows")]
    taskbar: winit::window::Icon,
}

fn icons(png: &[u8]) -> Result<WindowIcon, String> {
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|error| error.to_string())?
        .into_rgba8();
    let icon = |rgba: image::RgbaImage| -> Result<winit::window::Icon, String> {
        let (width, height) = rgba.dimensions();
        winit::window::Icon::from_rgba(rgba.into_raw(), width, height)
            .map_err(|error| error.to_string())
    };
    let title_bar = icon(image::imageops::resize(
        &image,
        TITLE_BAR,
        TITLE_BAR,
        FilterType::Lanczos3,
    ))?;
    #[cfg(target_os = "windows")]
    {
        Ok(WindowIcon {
            title_bar,
            taskbar: icon(image)?,
        })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = image;
        Ok(WindowIcon { title_bar })
    }
}

fn set(mut commands: Commands, icon: Res<WindowIcon>, _: NonSendMarker) {
    let set = bevy::winit::WINIT_WINDOWS.with_borrow(|winit_windows| {
        for window in winit_windows.windows.values() {
            window.set_window_icon(Some(icon.title_bar.clone()));
            #[cfg(target_os = "windows")]
            winit::platform::windows::WindowExtWindows::set_taskbar_icon(
                &**window,
                Some(icon.taskbar.clone()),
            );
        }
        !winit_windows.windows.is_empty()
    });
    if set {
        commands.remove_resource::<WindowIcon>();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_icon_decodes() {
        let icon = super::icons(super::ICON_PNG).expect("embedded apokruphos_256.png decodes");
        let _ = icon.title_bar;
    }
}
