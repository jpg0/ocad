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
    if let Ok(value) = std::env::var("OPENSCADPATH") {
        for part in value.split(':') {
            if !part.is_empty() {
                paths.push(PathBuf::from(part));
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        paths.push(
            PathBuf::from(home)
                .join("Documents")
                .join("OpenSCAD")
                .join("libraries"),
        );
    }
    paths
}
