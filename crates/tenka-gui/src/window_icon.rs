use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use crate::{APP_ICON, APP_ID};

const DESKTOP_FILE: &str = if crate::STABLE {
    "io.github.yrmuq.tenka.desktop"
} else {
    "io.github.yrmuq.tenka.Dev.desktop"
};
const OWNER_MARKER: &str = "X-Tenka-WindowIcon=true";

pub(crate) fn register_appimage_icon() {
    if env::var_os("APPDIR").is_none() {
        cleanup_host_owned_desktop();
        return;
    }
    if let Some(data) = eframe::storage_dir(APP_ID) {
        let system_dirs = env::var_os("XDG_DATA_DIRS")
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let mut dirs: Vec<PathBuf> = env::split_paths(&system_dirs).collect();
        if let Some(data_home) = data.parent() {
            dirs.push(data_home.join("flatpak/exports/share"));
        }
        dirs.push(PathBuf::from("/var/lib/flatpak/exports/share"));
        let wayland =
            env::var_os("WAYLAND_DISPLAY").is_some() || env::var_os("WAYLAND_SOCKET").is_some();
        let _ = register_icon(&data, dirs, wayland);
    }
}

fn cleanup_host_owned_desktop() {
    if let Some(home) = env::var_os("HOME").filter(|value| !value.is_empty()) {
        remove_owned_desktop(&PathBuf::from(home).join(".local/share/applications"));
    }
    if let Some(data_home) =
        eframe::storage_dir(APP_ID).and_then(|dir| dir.parent().map(Path::to_path_buf))
    {
        remove_owned_desktop(&data_home.join("applications"));
    }
}

fn remove_owned_desktop(applications: &Path) {
    let desktop = applications.join(DESKTOP_FILE);
    if fs::read_to_string(&desktop).is_ok_and(|text| text.lines().any(|line| line == OWNER_MARKER))
    {
        let _ = fs::remove_file(desktop);
    }
}

fn register_icon(
    data: &Path,
    system_dirs: impl IntoIterator<Item = PathBuf>,
    wayland: bool,
) -> io::Result<()> {
    let Some(data_home) = data.parent() else {
        return Ok(());
    };
    let applications = data_home.join("applications");
    let desktop = applications.join(DESKTOP_FILE);
    let has_installed_desktop = system_dirs
        .into_iter()
        .any(|dir| dir.is_absolute() && dir.join("applications").join(DESKTOP_FILE).is_file());
    let existing_text = match fs::read_to_string(&desktop) {
        Ok(text) if text.lines().any(|line| line == OWNER_MARKER) => Some(text),
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    if has_installed_desktop {
        if existing_text.is_some() {
            let _ = fs::remove_file(&desktop);
        }
        return Ok(());
    }
    if !wayland {
        return Ok(());
    }

    let icon = data.join("window-icon.png");
    let Some(icon_name) = icon.to_str() else {
        return Ok(());
    };
    fs::create_dir_all(data)?;
    if fs::read(&icon).as_deref().ok() != Some(APP_ICON) {
        let mut png = tempfile::NamedTempFile::new_in(data)?;
        png.write_all(APP_ICON)?;
        png.persist(&icon)?;
    }
    let escaped_icon = icon_name
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    let expected_line = format!("Icon={escaped_icon}");
    let needs_desktop = existing_text
        .as_deref()
        .is_none_or(|text| !text.lines().any(|line| line == expected_line));
    if needs_desktop {
        fs::create_dir_all(&applications)?;
        let mut entry = tempfile::NamedTempFile::new_in(&applications)?;
        writeln!(
            entry,
            "[Desktop Entry]\nType=Application\nName={}\nExec=tenka\n{expected_line}\nNoDisplay=true\n{OWNER_MARKER}",
            crate::app_title(false)
        )?;
        entry.persist(&desktop)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_appimage_icon_uses_hidden_metadata_and_preserves_installed_launchers() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join(APP_ID);
        let applications = root.path().join("applications");
        let desktop = applications.join(DESKTOP_FILE);
        let icon = data.join("window-icon.png");

        register_icon(&data, [], false).unwrap();
        assert!(!desktop.exists());
        register_icon(&data, [], true).unwrap();
        let metadata = fs::read_to_string(&desktop).unwrap();
        assert_eq!(DESKTOP_FILE, format!("{APP_ID}.desktop"));
        assert!(metadata.contains(&format!("Name={}\n", crate::app_title(false))));
        assert!(metadata.contains("NoDisplay=true"));
        assert!(metadata.contains(&format!("Icon={}", icon.display())));
        assert_eq!(fs::read(&icon).unwrap(), APP_ICON);

        fs::write(&icon, b"old icon").unwrap();
        register_icon(&data, [], true).unwrap();
        assert_eq!(fs::read(&icon).unwrap(), APP_ICON);

        // Stale Icon= path in an owned entry is updated automatically.
        fs::write(
            &desktop,
            format!("[Desktop Entry]\nIcon=/stale/icon.png\nNoDisplay=true\n{OWNER_MARKER}\n"),
        )
        .unwrap();
        register_icon(&data, [], true).unwrap();
        assert!(
            fs::read_to_string(&desktop)
                .unwrap()
                .contains(&format!("Icon={}", icon.display()))
        );

        // When a real launcher is installed, our owned shadow file is removed.
        let installed_root = tempfile::tempdir().unwrap();
        fs::create_dir_all(installed_root.path().join("applications")).unwrap();
        fs::write(
            installed_root
                .path()
                .join("applications")
                .join(DESKTOP_FILE),
            "[Desktop Entry]\nName=Tenka\n",
        )
        .unwrap();
        register_icon(&data, [installed_root.path().to_owned()], false).unwrap();
        assert!(!desktop.exists());

        // Non-owned launchers are never touched or deleted.
        fs::create_dir_all(&applications).unwrap();
        fs::write(&desktop, "[Desktop Entry]\nIcon=custom\n").unwrap();
        register_icon(&data, [installed_root.path().to_owned()], false).unwrap();
        assert_eq!(
            fs::read_to_string(&desktop).unwrap(),
            "[Desktop Entry]\nIcon=custom\n"
        );

        let other_home = root.path().join("other");
        register_icon(&other_home.join(APP_ID), [root.path().to_owned()], true).unwrap();
        assert!(!other_home.exists());
    }
}
