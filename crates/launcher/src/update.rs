//! Installation d'une version publiée, sur place.
//!
//! 1. Téléchargement de l'archive de la plateforme dans `.update/` du
//!    dossier du jeu, avec l'empreinte SHA-256 publiée à côté.
//! 2. Vérification de l'empreinte : une archive tronquée ou altérée n'est
//!    jamais installée.
//! 3. Extraction (`CityMayor/…` : le premier dossier est retiré ; aucun
//!    chemin ne sort du dossier d'extraction).
//! 4. Remplacement fichier par fichier : l'ancien est renommé en `.old`
//!    (Windows refuse d'écraser un exécutable lancé, pas de le renommer),
//!    puis le nouveau prend sa place. À la moindre erreur, les `.old`
//!    reviennent.
//! 5. Le lanceur relance sa nouvelle version ; au démarrage suivant,
//!    [`cleanup`] efface les `.old` et `.update/`.
//!
//! Les erreurs sont en anglais : elles s'affichent telles quelles.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use sha2::{Digest, Sha256};

use crate::releases::Asset;

/// Où en est l'installation.
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    /// Octets reçus, sur le total annoncé (0 : inconnu).
    Downloading(u64, u64),
    Verifying,
    Installing,
    /// Installée : le lanceur à relancer.
    Done(PathBuf),
    Failed(String),
}

const STAGING: &str = ".update";
const OLD: &str = "old";

/// Dossier du jeu : celui du lanceur.
#[must_use]
pub fn install_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// Lance l'installation en arrière-plan ; `wake` réveille la fenêtre.
pub fn start(archive: Asset, sum: Asset, dir: PathBuf, wake: impl Fn() + Send + 'static) -> Receiver<Progress> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let report = |p: Progress| {
            let _ = tx.send(p);
            wake();
        };
        let result = run(&archive, &sum, &dir, &report);
        report(match result {
            Ok(launcher) => Progress::Done(launcher),
            Err(e) => Progress::Failed(e),
        });
    });
    rx
}

fn run(archive: &Asset, sum: &Asset, dir: &Path, report: &dyn Fn(Progress)) -> Result<PathBuf, String> {
    let staging = dir.join(STAGING);
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| format!("{} : {e}", staging.display()))?;
    let expected = expected_sum(&fetch_text(&sum.url)?)?;
    let file = staging.join(&archive.name);
    let actual = download(&archive.url, &file, archive.size, &|done, total| report(Progress::Downloading(done, total)))?;
    report(Progress::Verifying);
    if actual != expected {
        return Err("the download does not match its published checksum".to_owned());
    }
    report(Progress::Installing);
    let unpacked = staging.join("new");
    unpack(&file, &unpacked)?;
    let files = replace(&unpacked, dir)?;
    let launcher = launcher_name();
    if !files.iter().any(|f| f == Path::new(launcher)) {
        return Err(format!("{launcher} is missing from the archive"));
    }
    Ok(dir.join(launcher))
}

fn launcher_name() -> &'static str {
    if cfg!(windows) { "citymayor-launcher.exe" } else { "citymayor-launcher" }
}

fn agent() -> ureq::Agent {
    ureq::Agent::new_with_defaults()
}

fn fetch_text(url: &str) -> Result<String, String> {
    let mut response = agent().get(url).header("User-Agent", "citymayor-launcher").call().map_err(|e| e.to_string())?;
    response.body_mut().read_to_string().map_err(|e| e.to_string())
}

/// Empreinte lue dans un fichier `sha256sum` (« hex  nom »).
fn expected_sum(text: &str) -> Result<String, String> {
    let hex = text.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) { Ok(hex) } else { Err("unreadable checksum".to_owned()) }
}

/// Télécharge `url` dans `to` ; renvoie l'empreinte SHA-256 de ce qui est reçu.
fn download(url: &str, to: &Path, size: u64, progress: &dyn Fn(u64, u64)) -> Result<String, String> {
    let response = agent().get(url).header("User-Agent", "citymayor-launcher").call().map_err(|e| e.to_string())?;
    let total = response.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(size);
    let mut body = response.into_body();
    let mut reader = body.with_config().limit(u64::MAX).reader();
    let mut out = File::create(to).map_err(|e| format!("{} : {e}", to.display()))?;
    let (mut hasher, mut done, mut buffer) = (Sha256::new(), 0u64, vec![0u8; 1 << 16]);
    let mut shown = 0u64;
    loop {
        let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        out.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        if done - shown > 512 * 1024 {
            shown = done;
            progress(done, total);
        }
    }
    out.sync_all().map_err(|e| e.to_string())?;
    progress(done, total);
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Chemin d'une entrée d'archive sans son premier dossier, s'il reste dans
/// le dossier d'extraction.
fn inner_path(path: &Path) -> Option<PathBuf> {
    let mut parts = path.components();
    parts.next()?;
    let rest: PathBuf = parts.collect();
    let safe = rest.components().all(|c| matches!(c, Component::Normal(_)));
    (safe && !rest.as_os_str().is_empty()).then_some(rest)
}

fn unpack(archive: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    let name = archive.to_string_lossy();
    if name.ends_with(".zip") {
        let mut zip = zip::ZipArchive::new(File::open(archive).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let Some(rest) = entry.enclosed_name().as_deref().and_then(inner_path) else { continue };
            let target = to.join(rest);
            if entry.is_dir() {
                fs::create_dir_all(&target).map_err(|e| e.to_string())?;
                continue;
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out = File::create(&target).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        }
    } else {
        let gz = flate2::read::GzDecoder::new(File::open(archive).map_err(|e| e.to_string())?);
        let mut tar = tar::Archive::new(gz);
        tar.set_preserve_permissions(true);
        for entry in tar.entries().map_err(|e| e.to_string())? {
            let mut entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path().map_err(|e| e.to_string())?.into_owned();
            let Some(rest) = inner_path(&path) else { continue };
            let kind = entry.header().entry_type();
            if !(kind.is_file() || kind.is_dir()) {
                continue; // ni liens ni fichiers spéciaux
            }
            let target = to.join(rest);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            entry.unpack(&target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Fichiers d'un dossier, en chemins relatifs.
fn files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(rest) = path.strip_prefix(root) {
                out.push(rest.to_path_buf());
            }
        }
    }
    out.sort();
    Ok(out)
}

fn old_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(OLD);
    PathBuf::from(name)
}

/// Met les fichiers de `from` à leur place dans `dir` ; tout ou rien.
fn replace(from: &Path, dir: &Path) -> Result<Vec<PathBuf>, String> {
    let list = files(from).map_err(|e| e.to_string())?;
    if list.is_empty() {
        return Err("empty archive".to_owned());
    }
    let mut done: Vec<(PathBuf, bool)> = Vec::new();
    let mut step = |rest: &Path| -> io::Result<()> {
        let target = dir.join(rest);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let existed = target.exists();
        if existed {
            let old = old_of(&target);
            let _ = fs::remove_file(&old);
            fs::rename(&target, &old)?;
        }
        done.push((target.clone(), existed));
        fs::rename(from.join(rest), &target)
    };
    for rest in &list {
        if let Err(e) = step(rest) {
            // Retour arrière : chacun retrouve son ancien fichier.
            for (target, existed) in done.iter().rev() {
                if *existed {
                    let _ = fs::remove_file(target);
                    let _ = fs::rename(old_of(target), target);
                } else {
                    let _ = fs::remove_file(target);
                }
            }
            return Err(format!("{} : {e}", rest.display()));
        }
    }
    Ok(list)
}

/// Après une mise à jour : efface les anciens fichiers et le dossier de travail.
pub fn cleanup(dir: &Path) {
    let _ = fs::remove_dir_all(dir.join(STAGING));
    if let Ok(list) = files(dir) {
        for rest in list.iter().filter(|p| p.extension().is_some_and(|e| e == OLD)) {
            let _ = fs::remove_file(dir.join(rest));
        }
    }
}

/// Le dossier du jeu peut-il recevoir une mise à jour ?
#[must_use]
pub fn writable(dir: &Path) -> bool {
    let probe = dir.join(".citymayor-write-test");
    let ok = File::create(&probe).is_ok();
    let _ = fs::remove_file(probe);
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("citymayor-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn archive_paths_never_leave_the_folder() {
        assert_eq!(inner_path(Path::new("CityMayor/city-viewer")), Some(PathBuf::from("city-viewer")));
        assert_eq!(inner_path(Path::new("CityMayor/a/b.txt")), Some(PathBuf::from("a/b.txt")));
        assert_eq!(inner_path(Path::new("CityMayor/../evil")), None);
        assert_eq!(inner_path(Path::new("CityMayor")), None);
        assert_eq!(expected_sum(&format!("{}  x.tar.gz\n", "A".repeat(64))), Ok("a".repeat(64)));
        assert!(expected_sum("nope").is_err());
    }

    #[test]
    fn a_package_replaces_the_files_and_cleans_up_later() {
        let dir = scratch("replace");
        let game = dir.join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("city-viewer"), "ancien jeu").unwrap();
        fs::write(game.join(launcher_name()), "ancien lanceur").unwrap();
        fs::write(game.join("settings.cfg"), "réglages").unwrap();
        // Archive comme celle du workflow : CityMayor/…
        let archive = dir.join("CityMayor-v9.9.9-test.tar.gz");
        {
            let gz = flate2::write::GzEncoder::new(File::create(&archive).unwrap(), flate2::Compression::fast());
            let mut tar = tar::Builder::new(gz);
            for (name, text) in [("city-viewer", "nouveau jeu"), (launcher_name(), "nouveau lanceur"), ("README.md", "lisez-moi")] {
                let mut header = tar::Header::new_gnu();
                header.set_size(text.len() as u64);
                header.set_mode(0o755);
                header.set_cksum();
                tar.append_data(&mut header, format!("CityMayor/{name}"), text.as_bytes()).unwrap();
            }
            tar.into_inner().unwrap().finish().unwrap();
        }
        let unpacked = game.join(STAGING).join("new");
        unpack(&archive, &unpacked).unwrap();
        let list = replace(&unpacked, &game).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(fs::read_to_string(game.join("city-viewer")).unwrap(), "nouveau jeu");
        assert_eq!(fs::read_to_string(game.join("city-viewer.old")).unwrap(), "ancien jeu");
        assert_eq!(fs::read_to_string(game.join("settings.cfg")).unwrap(), "réglages", "les réglages restent");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(game.join("city-viewer")).unwrap().permissions().mode() & 0o111, 0o111, "exécutable");
        }
        cleanup(&game);
        assert!(!game.join("city-viewer.old").exists() && !game.join(STAGING).exists());
        assert!(game.join("README.md").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_replacement_puts_everything_back() {
        let dir = scratch("rollback");
        let (from, game) = (dir.join("new"), dir.join("game"));
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&game).unwrap();
        fs::write(from.join("a"), "nouveau a").unwrap();
        fs::write(game.join("a"), "ancien a").unwrap();
        // « b » ne peut pas remplacer un dossier non vide du même nom.
        fs::write(from.join("b"), "nouveau b").unwrap();
        fs::create_dir_all(game.join("b").join("plein")).unwrap();
        fs::write(game.join("b").join("plein").join("x"), "x").unwrap();
        fs::create_dir_all(game.join("b.old").join("plein")).unwrap();
        fs::write(game.join("b.old").join("plein").join("y"), "y").unwrap();
        assert!(replace(&from, &game).is_err());
        assert_eq!(fs::read_to_string(game.join("a")).unwrap(), "ancien a");
        let _ = fs::remove_dir_all(dir);
    }
}
