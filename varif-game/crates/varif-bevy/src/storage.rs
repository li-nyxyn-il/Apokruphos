//! Where the game keeps what it writes: the saves ([`crate::game::save`])
//! and the player's settings ([`crate::settings`]).
//!
//! On the desktop each is a file. The web build has no files, so each is an
//! entry in the browser's local storage, named after the file it would be.
//! Everything that reads or writes one goes through here, and so behaves the
//! same in both.
//!
//! Local storage is small, about 5 million characters for the whole site,
//! and a save is a million characters and grows. So an entry is compressed
//! first (`packed`), to about a tenth.

#[cfg(target_arch = "wasm32")]
pub use browser::{changed, exists, name, read, write};
#[cfg(not(target_arch = "wasm32"))]
pub use files::{changed, exists, name, read, write};

#[cfg(not(target_arch = "wasm32"))]
mod files {
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    /// What to call the place `path` is kept, for the player.
    pub fn name(path: &Path) -> String {
        path.display().to_string()
    }

    pub fn exists(path: &Path) -> bool {
        path.exists()
    }

    /// When `path` was last written, if it is there.
    pub fn changed(path: &Path) -> Option<SystemTime> {
        std::fs::metadata(path).ok()?.modified().ok()
    }

    pub fn read(path: &Path) -> Result<String, String> {
        std::fs::read_to_string(path).map_err(|error| error.to_string())
    }

    /// Writes `text` to `path` by way of a file beside it, so that a write
    /// that fails half way leaves what was there.
    pub fn write(path: &Path, text: &str) -> Result<(), String> {
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let written = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, path));
        if written.is_err() {
            std::fs::remove_file(&part).ok();
        }
        written.map_err(|error| error.to_string())
    }
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    use super::packed;

    /// What to call the place `path` is kept, for the player.
    pub fn name(_path: &Path) -> String {
        "browser storage".to_string()
    }

    /// The page's local storage. A browser told to block it gives none.
    fn storage() -> Result<web_sys::Storage, String> {
        web_sys::window()
            .and_then(|window| window.local_storage().ok().flatten())
            .ok_or_else(|| "this browser lets the page keep nothing".to_string())
    }

    /// The entry's key. Other pages of the same site share the storage, so
    /// it says whose it is.
    fn key(path: &Path) -> String {
        format!("varif/{}", path.display())
    }

    fn entry(path: &Path) -> Result<Option<String>, String> {
        storage()?
            .get_item(&key(path))
            .map_err(|_| "the browser would not read it".to_string())
    }

    pub fn exists(path: &Path) -> bool {
        matches!(entry(path), Ok(Some(_)))
    }

    /// When `path` was last written, if it is there.
    pub fn changed(path: &Path) -> Option<SystemTime> {
        let written = packed::written(&entry(path).ok()??)?;
        Some(SystemTime::UNIX_EPOCH + Duration::from_millis(written))
    }

    pub fn read(path: &Path) -> Result<String, String> {
        let entry = entry(path)?.ok_or("there is none yet")?;
        packed::unpack(&entry)
    }

    /// Writes `text` to `path`. The browser takes the whole entry or, when
    /// there is no room, leaves what was there.
    pub fn write(path: &Path, text: &str) -> Result<(), String> {
        let entry = packed::pack(text, js_sys::Date::now() as u64);
        storage()?
            .set_item(&key(path), &entry)
            .map_err(|_| "the browser has no room for it".to_string())
    }
}

/// The text of a local storage entry: when it was written, in milliseconds
/// since 1970, a space, then what it holds, compressed (zlib) and as base64,
/// since the storage takes only text. Built for the tests too, so that they
/// check it on the desktop.
#[cfg(any(target_arch = "wasm32", test))]
mod packed {
    use std::io::{Read, Write};

    use base64::prelude::{Engine, BASE64_STANDARD};
    use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};

    pub fn pack(text: &str, written: u64) -> String {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        let bytes = encoder
            .write_all(text.as_bytes())
            .and_then(|()| encoder.finish())
            .expect("writing to memory does not fail");
        format!("{written} {}", BASE64_STANDARD.encode(bytes))
    }

    /// When an entry was written.
    pub fn written(entry: &str) -> Option<u64> {
        entry.split_once(' ')?.0.parse().ok()
    }

    /// What an entry holds. One that is damaged or cut short is an error.
    pub fn unpack(entry: &str) -> Result<String, String> {
        let damaged = || "it is damaged".to_string();
        let (_, held) = entry.split_once(' ').ok_or_else(damaged)?;
        let bytes = BASE64_STANDARD.decode(held).map_err(|_| damaged())?;
        let mut text = String::new();
        ZlibDecoder::new(bytes.as_slice())
            .read_to_string(&mut text)
            .map_err(|_| damaged())?;
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use varif_core::{GameSave, TerrainEdits};

    /// A whole save comes back from a browser entry as it was, and is small
    /// enough that the three the game keeps have room to grow in.
    #[test]
    fn a_save_fits_in_the_browser_and_comes_back_whole() {
        let world = crate::load_built_in_world().unwrap();
        let text = GameSave::new(&world, None, &TerrainEdits::new())
            .to_ron()
            .unwrap();
        let entry = packed::pack(&text, 1_798_000_000_123);
        assert_eq!(packed::unpack(&entry).as_ref(), Ok(&text));
        assert_eq!(packed::written(&entry), Some(1_798_000_000_123));
        assert!(entry.is_ascii());
        assert!(entry.len() < 400_000, "{} characters", entry.len());
    }

    #[test]
    fn a_damaged_entry_is_refused() {
        let entry = packed::pack("The road to Atzhaim is long. ".repeat(40).as_str(), 5);
        let cut = &entry[..entry.len() / 2];
        for bad in ["", "5", "5 ", "5 !!!", cut] {
            assert!(packed::unpack(bad).is_err(), "{:.20}", bad);
        }
    }

    /// A write that fails leaves the file that was there, and nothing beside
    /// it.
    #[test]
    fn a_failed_write_keeps_the_older_file() {
        let folder = std::env::temp_dir().join(format!("varif-storage-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("save.ron");
        write(&file, "older").unwrap();
        // The file it writes to first cannot be made.
        std::fs::create_dir(folder.join("save.ron.part")).unwrap();
        assert!(write(&file, "newer").is_err());
        assert_eq!(read(&file).unwrap(), "older");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
