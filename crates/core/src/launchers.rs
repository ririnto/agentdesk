use serde::Serialize;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Launcher {
    Codex,
    OpenCode,
    Freehand,
    Claude,
}

impl Launcher {
    const ALL: [Self; 4] = [Self::Codex, Self::OpenCode, Self::Freehand, Self::Claude];

    #[cfg(windows)]
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["claude.exe"],
            Self::Codex => &["codex.exe", "codex.cmd"],
            Self::OpenCode => &["opencode.exe", "opencode.cmd"],
            Self::Freehand => &["freehand.exe", "freehand.cmd"],
        }
    }

    #[cfg(not(windows))]
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["claude"],
            Self::Codex => &["codex"],
            Self::OpenCode => &["opencode"],
            Self::Freehand => &["freehand"],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Discovery {
    Unchecked,
    Missing,
    Found { path: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LauncherEvidence {
    pub launcher: Launcher,
    #[serde(flatten)]
    pub discovery: Discovery,
}

pub fn unchecked() -> Vec<LauncherEvidence> {
    Launcher::ALL
        .into_iter()
        .map(|launcher| LauncherEvidence {
            launcher,
            discovery: Discovery::Unchecked,
        })
        .collect()
}

pub fn discover(path: Option<&OsStr>) -> Vec<LauncherEvidence> {
    let directories: Vec<PathBuf> = path
        .into_iter()
        .flat_map(std::env::split_paths)
        .filter(|directory| directory.is_absolute())
        .collect();
    Launcher::ALL
        .into_iter()
        .map(|launcher| LauncherEvidence {
            launcher,
            discovery: discover_one(launcher, &directories),
        })
        .collect()
}

fn discover_one(launcher: Launcher, directories: &[PathBuf]) -> Discovery {
    let found = directories.iter().find_map(|directory| {
        launcher.names().iter().find_map(|name| {
            let resolved = directory.join(name).canonicalize().ok()?;
            is_launcher(&resolved).then_some(resolved)
        })
    });
    found.map_or(Discovery::Missing, |path| Discovery::Found {
        path: path.to_string_lossy().into_owned(),
    })
}

fn is_launcher(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write_launcher(path: &Path) {
        fs::write(path, "fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    fn found(path: &Path) -> Discovery {
        Discovery::Found {
            path: path.canonicalize().unwrap().to_string_lossy().into_owned(),
        }
    }

    #[test]
    fn reports_independent_launcher_evidence_and_rejects_relative_paths() {
        let fixture = tempfile::tempdir().unwrap();
        let path =
            std::env::join_paths([fixture.path().join("missing"), fixture.path().into()]).unwrap();
        assert!(
            unchecked()
                .iter()
                .all(|entry| entry.discovery == Discovery::Unchecked)
        );
        for path in [None, Some(OsStr::new("."))] {
            assert!(
                discover(path)
                    .iter()
                    .all(|entry| entry.discovery == Discovery::Missing)
            );
        }
        let codex = fixture.path().join(Launcher::Codex.names()[0]);
        let opencode = fixture.path().join(Launcher::OpenCode.names()[0]);
        let freehand = fixture.path().join(Launcher::Freehand.names()[0]);
        write_launcher(&codex);
        fs::create_dir(&opencode).unwrap();
        let evidence = discover(Some(&path));
        assert_eq!(evidence[0].discovery, found(&codex));
        assert_eq!(evidence[1].discovery, Discovery::Missing);
        assert_eq!(evidence[2].discovery, Discovery::Missing);

        fs::remove_dir(&opencode).unwrap();
        write_launcher(&opencode);
        write_launcher(&freehand);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&freehand, fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(discover(Some(&path))[2].discovery, Discovery::Missing);
            fs::set_permissions(&freehand, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let evidence = discover(Some(&path));
        assert_eq!(evidence[0].discovery, found(&codex));
        assert_eq!(evidence[1].discovery, found(&opencode));
        assert_eq!(evidence[2].discovery, found(&freehand));
        let serialized = serde_json::to_value(&evidence).unwrap();
        assert_eq!(serialized[1]["launcher"], "open_code");
        assert_eq!(serialized[1]["state"], "found");
    }

    #[cfg(unix)]
    #[test]
    fn resolves_the_first_launcher_to_its_symlink_target() {
        use std::os::unix::fs::symlink;

        let fixture = tempfile::tempdir().unwrap();
        let earlier = fixture.path().join("earlier");
        let later = fixture.path().join("later");
        fs::create_dir(&earlier).unwrap();
        fs::create_dir(&later).unwrap();
        let target = fixture.path().join("fixture runtime");
        let other = later.join(Launcher::OpenCode.names()[0]);
        for launcher in [&target, &other] {
            write_launcher(launcher);
        }
        symlink(
            "../fixture runtime",
            earlier.join(Launcher::OpenCode.names()[0]),
        )
        .unwrap();
        let path = std::env::join_paths([earlier, later]).unwrap();
        assert_eq!(discover(Some(&path))[1].discovery, found(&target));
    }
}
