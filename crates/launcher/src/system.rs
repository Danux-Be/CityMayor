//! Ouvrir un dossier, un fichier ou une adresse avec le programme du système.

use std::process::Command;

pub fn open(target: &str) {
    let result = if cfg!(windows) {
        Command::new("explorer").arg(target).spawn()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(target).spawn()
    } else {
        Command::new("xdg-open").arg(target).spawn()
    };
    if let Err(e) = result {
        eprintln!("ouverture de {target} : {e}");
    }
}
