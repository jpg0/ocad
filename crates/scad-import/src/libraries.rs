use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Library {
    Bosl2,
}

pub(crate) fn identify(path: &str) -> Option<Library> {
    let normalised = path.replace('\\', "/");
    match normalised.split('/').next()?.to_ascii_lowercase().as_str() {
        "bosl2" => Some(Library::Bosl2),
        _ => None,
    }
}

pub(crate) fn constants(library: Library) -> Vec<(&'static str, [f64; 3])> {
    match library {
        Library::Bosl2 => vec![
            ("TOP", [0.0, 0.0, 1.0]),
            ("UP", [0.0, 0.0, 1.0]),
            ("BOTTOM", [0.0, 0.0, -1.0]),
            ("BOT", [0.0, 0.0, -1.0]),
            ("DOWN", [0.0, 0.0, -1.0]),
            ("LEFT", [-1.0, 0.0, 0.0]),
            ("RIGHT", [1.0, 0.0, 0.0]),
            ("FRONT", [0.0, -1.0, 0.0]),
            ("FWD", [0.0, -1.0, 0.0]),
            ("FORWARD", [0.0, -1.0, 0.0]),
            ("BACK", [0.0, 1.0, 0.0]),
            ("CENTER", [0.0, 0.0, 0.0]),
        ],
    }
}

pub(crate) fn search_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(value) = std::env::var_os("OPENSCADPATH") {
        for part in std::env::split_paths(&value) {
            if !part.as_os_str().is_empty() {
                paths.push(part);
            }
        }
    }
    let home = if cfg!(windows) {
        std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
    } else {
        std::env::var_os("HOME")
    };
    if let Some(home) = home {
        paths.push(
            PathBuf::from(home)
                .join("Documents")
                .join("OpenSCAD")
                .join("libraries"),
        );
    }
    if cfg!(windows) {
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
            paths.push(
                PathBuf::from(local_app_data)
                    .join("OpenSCAD")
                    .join("libraries"),
            );
        }
    }
    paths
}
