#[cfg(windows)]
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

#[cfg(windows)]
pub(crate) fn find_executable(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    let executable = executable_candidates(name, path).find(|file| file.is_file())?;
    Some(resolve_shim(&executable).unwrap_or(executable))
}

#[cfg(windows)]
pub(crate) fn executable_candidates(
    name: &str,
    path: Option<&OsStr>,
) -> impl Iterator<Item = PathBuf> {
    path.into_iter()
        .flat_map(std::env::split_paths)
        .filter(|directory| !directory.as_os_str().is_empty())
        .map(move |directory| directory.join(name))
}

#[cfg(windows)]
pub(crate) fn resolve_shim(executable: &Path) -> Option<PathBuf> {
    // Use the real process so we can stop it without leaving the shim's child running.
    let shim = match std::fs::read_to_string(executable.with_extension("shim")) {
        Ok(shim) => shim,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Some(executable.to_owned());
        }
        Err(_) => return None,
    };
    for line in shim.lines() {
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == "path"
        {
            let value = value.trim();
            let path = value
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .unwrap_or(value);
            if Path::new(path).is_file() {
                return Some(PathBuf::from(path));
            }
        }
    }
    None
}
