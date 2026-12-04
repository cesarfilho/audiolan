use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use ring::digest::{digest, SHA256};

use super::{bounded_file, download, Offer, Result, MAX_ARTIFACT};

#[derive(Debug, Clone)]
pub struct Installation {
    executable: PathBuf,
    digest: Vec<u8>,
}

impl Installation {
    /// Memoriza o executável desta instância para detectar trocas concorrentes.
    pub fn current() -> Result<Self> {
        let executable = std::env::current_exe()?.canonicalize()?;
        let bytes = bounded_file(&executable, MAX_ARTIFACT)?;
        Ok(Self {
            executable,
            digest: digest(&SHA256, &bytes).as_ref().to_vec(),
        })
    }
}

pub fn install_and_restart(installation: &Installation, offer: &Offer) -> Result<()> {
    let bytes = download(offer)?;
    replace_and_restart(installation, &bytes)
}

fn replace_and_restart(installation: &Installation, bytes: &[u8]) -> Result<()> {
    let target = &installation.executable;
    let directory = target.parent().ok_or("Pasta do aplicativo indisponível.")?;
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(".audiolan-update.lock"))?;
    lock.try_lock()
        .map_err(|_| "Outra instância está instalando uma atualização.")?;

    let installed = bounded_file(target, MAX_ARTIFACT)?;
    if digest(&SHA256, &installed).as_ref() != installation.digest {
        return Err("O executável mudou desde a abertura. Feche e abra o Audiolan.".into());
    }
    let permissions = fs::metadata(target)?.permissions();
    let mut staged = tempfile::NamedTempFile::new_in(directory)?;
    staged.write_all(bytes)?;
    staged.as_file().set_permissions(permissions.clone())?;
    staged.as_file().sync_all()?;
    let staged = staged.into_temp_path();

    let backup = preserve_original(target, &installed, permissions)?;
    if let Err(error) = fs::rename(&staged, target) {
        #[cfg(windows)]
        restore(&backup, target)?;
        return Err(error.into());
    }

    if let Err(error) = Command::new(target).spawn() {
        restore(&backup, target)?;
        return Err(
            format!("A nova versão não abriu. A versão anterior foi restaurada. {error}").into(),
        );
    }
    Ok(())
}

#[cfg(not(windows))]
fn preserve_original(
    target: &Path,
    installed: &[u8],
    permissions: fs::Permissions,
) -> Result<PathBuf> {
    let directory = target.parent().ok_or("Pasta do aplicativo indisponível.")?;
    let mut backup = tempfile::NamedTempFile::new_in(directory)?;
    backup.write_all(installed)?;
    backup.as_file().set_permissions(permissions)?;
    backup.as_file().sync_all()?;
    let previous = target.with_extension("anterior");
    backup.persist(&previous)?;
    Ok(previous)
}

#[cfg(windows)]
fn preserve_original(target: &Path, _: &[u8], _: fs::Permissions) -> Result<PathBuf> {
    // O Windows permite mover o executável em uso, mas impede sua substituição direta.
    let previous = target.with_extension("anterior.exe");
    fs::rename(target, &previous)?;
    Ok(previous)
}

fn restore(backup: &Path, target: &Path) -> Result<()> {
    fs::rename(backup, target).map_err(|error| {
        format!(
            "Não foi possível restaurar automaticamente. A versão anterior está em {}. {error}",
            backup.display(),
        )
    })?;
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fixture() -> (tempfile::TempDir, Installation) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("audiolan");
        let old = b"#!/bin/sh\nexit 0\n";
        fs::write(&path, old).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let installation = Installation {
            executable: path,
            digest: digest(&SHA256, old).as_ref().to_vec(),
        };
        (directory, installation)
    }

    #[test]
    fn replaces_and_runs_new_executable_and_preserves_old_version() {
        let (directory, installation) = fixture();
        let marker = directory.path().join("started");
        let updated = format!("#!/bin/sh\ntouch '{}'\n", marker.display());
        replace_and_restart(&installation, updated.as_bytes()).unwrap();
        assert_eq!(
            fs::read(&installation.executable).unwrap(),
            updated.as_bytes()
        );
        assert_eq!(
            fs::read(installation.executable.with_extension("anterior")).unwrap(),
            b"#!/bin/sh\nexit 0\n"
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !marker.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(marker.exists(), "o processo da nova versão deve iniciar");
        assert!(replace_and_restart(&installation, b"stale installer").is_err());
        assert_eq!(
            fs::read(&installation.executable).unwrap(),
            updated.as_bytes()
        );
    }

    #[test]
    fn restores_original_when_relaunch_fails() {
        let (_directory, installation) = fixture();
        let invalid = b"#!/path/that/does/not/exist\n";
        assert!(replace_and_restart(&installation, invalid).is_err());
        assert_eq!(
            fs::read(&installation.executable).unwrap(),
            b"#!/bin/sh\nexit 0\n"
        );
    }
}
