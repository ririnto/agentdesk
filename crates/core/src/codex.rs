use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[cfg(windows)]
const LAUNCHERS: &[&str] = &["codex.exe", "codex.cmd"];
#[cfg(not(windows))]
const LAUNCHERS: &[&str] = &["codex"];

#[derive(Debug, Default, PartialEq, Eq)]
pub enum Discovery {
    #[default]
    Unchecked,
    Missing,
    Found(PathBuf),
}

pub fn discover(path: Option<&OsStr>) -> Discovery {
    let found = path
        .into_iter()
        .flat_map(std::env::split_paths)
        .filter(|directory| directory.is_absolute())
        .find_map(|directory| {
            LAUNCHERS.iter().find_map(|name| {
                let resolved = directory.join(name).canonicalize().ok()?;
                is_launcher(&resolved).then_some(resolved)
            })
        });
    found.map_or(Discovery::Missing, Discovery::Found)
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
        assert_eq!(discover(None), Discovery::Missing);
        assert_eq!(discover(Some(&path)), Discovery::Missing);
        assert_eq!(discover(Some(OsStr::new("."))), Discovery::Missing);
        fs::write(&launcher, "fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&launcher, fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(discover(Some(&path)), Discovery::Missing);
            fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(
            discover(Some(&path)),
            Discovery::Found(launcher.canonicalize().unwrap())
        );
        fs::remove_file(&launcher).unwrap();
        fs::create_dir(&launcher).unwrap();
        assert_eq!(discover(Some(&path)), Discovery::Missing);
    }

    #[cfg(unix)]
    #[test]
    fn resolves_the_first_launcher_to_its_symlink_target() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let fixture = tempfile::tempdir().unwrap();
        let earlier = fixture.path().join("earlier");
        let later = fixture.path().join("later");
        fs::create_dir(&earlier).unwrap();
        fs::create_dir(&later).unwrap();
        let target = fixture.path().join("fixture runtime");
        let other = later.join(LAUNCHERS[0]);
        for launcher in [&target, &other] {
            fs::write(launcher, "fixture").unwrap();
            fs::set_permissions(launcher, fs::Permissions::from_mode(0o755)).unwrap();
        }
        symlink("../fixture runtime", earlier.join(LAUNCHERS[0])).unwrap();
        let path = std::env::join_paths([earlier, later]).unwrap();
        assert_eq!(
            discover(Some(&path)),
            Discovery::Found(target.canonicalize().unwrap())
        );
    }
}
