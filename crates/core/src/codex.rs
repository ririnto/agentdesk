use std::ffi::OsStr;
use std::path::Path;

#[cfg(windows)]
const LAUNCHERS: &[&str] = &["codex.exe", "codex.cmd"];
#[cfg(not(windows))]
const LAUNCHERS: &[&str] = &["codex"];

pub fn on_path(path: Option<&OsStr>) -> bool {
    path.is_some_and(|path| {
        std::env::split_paths(path)
            .filter(|directory| directory.is_absolute())
            .any(|directory| {
                LAUNCHERS
                    .iter()
                    .any(|name| is_launcher(&directory.join(name)))
            })
    })
}

fn is_launcher(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn recognizes_a_launcher_in_an_absolute_path_entry() {
        let fixture = tempfile::tempdir().unwrap();
        let path =
            std::env::join_paths([fixture.path().join("missing"), fixture.path().into()]).unwrap();
        let launcher = fixture.path().join(LAUNCHERS[0]);
        assert!(!on_path(None));
        assert!(!on_path(Some(&path)));
        assert!(!on_path(Some(OsStr::new("."))));
        fs::write(&launcher, "fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&launcher, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(!on_path(Some(&path)));
            fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(on_path(Some(&path)));
        fs::remove_file(&launcher).unwrap();
        fs::create_dir(&launcher).unwrap();
        assert!(!on_path(Some(&path)));
    }
}
