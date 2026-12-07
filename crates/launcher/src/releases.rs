//! Versions publiées sur GitHub, avec leurs notes.

use std::sync::mpsc::{Receiver, channel};

/// Dépôt du jeu.
pub const REPOSITORY: &str = "Danux-Be/CityMayor";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub name: String,
    /// AAAA-MM-JJ.
    pub date: String,
    pub notes: String,
    pub url: String,
    pub prerelease: bool,
    /// Fichiers joints.
    pub assets: Vec<Asset>,
}

/// Un fichier joint à une version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// Plateforme de ce lanceur, comme dans le nom des archives publiées.
#[must_use]
pub fn platform() -> String {
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    format!("{os}-{}", std::env::consts::ARCH)
}

impl Release {
    /// Archive de cette plateforme et son empreinte SHA-256, si publiées.
    #[must_use]
    pub fn package(&self, platform: &str) -> Option<(&Asset, &Asset)> {
        let stem = format!("CityMayor-{}-{platform}.", self.tag);
        let archive = self.assets.iter().find(|a| a.name.starts_with(&stem) && (a.name.ends_with(".tar.gz") || a.name.ends_with(".zip")))?;
        let sum = self.assets.iter().find(|a| a.name == format!("{}.sha256", archive.name))?;
        Some((archive, sum))
    }
}

/// Demande la liste en arrière-plan ; `wake` réveille la fenêtre à la réponse.
pub fn fetch(wake: impl Fn() + Send + 'static) -> Receiver<Result<Vec<Release>, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(fetch_now());
        wake();
    });
    rx
}

fn fetch_now() -> Result<Vec<Release>, String> {
    // `CITYMAYOR_RELEASES_URL` : une autre liste (essais avec un serveur local).
    let url = std::env::var("CITYMAYOR_RELEASES_URL").unwrap_or_else(|_| format!("https://api.github.com/repos/{REPOSITORY}/releases?per_page=20"));
    let mut response =
        ureq::get(&url).header("User-Agent", "citymayor-launcher").header("Accept", "application/vnd.github+json").call().map_err(|e| e.to_string())?;
    let json: serde_json::Value = response.body_mut().read_json().map_err(|e| e.to_string())?;
    Ok(parse(&json))
}

/// Lit la réponse de l'API (les brouillons sont ignorés).
#[must_use]
pub fn parse(json: &serde_json::Value) -> Vec<Release> {
    let text = |v: &serde_json::Value, key: &str| v.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_owned();
    json.as_array()
        .into_iter()
        .flatten()
        .filter(|r| !r.get("draft").and_then(serde_json::Value::as_bool).unwrap_or(false))
        .map(|r| {
            let tag = text(r, "tag_name");
            let name = Some(text(r, "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| tag.clone());
            Release {
                name,
                date: text(r, "published_at").chars().take(10).collect(),
                notes: text(r, "body"),
                url: text(r, "html_url"),
                prerelease: r.get("prerelease").and_then(serde_json::Value::as_bool).unwrap_or(false),
                assets: r
                    .get("assets")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|a| Asset {
                        name: text(a, "name"),
                        url: text(a, "browser_download_url"),
                        size: a.get("size").and_then(serde_json::Value::as_u64).unwrap_or(0),
                    })
                    .collect(),
                tag,
            }
        })
        .collect()
}

/// Numéros d'une version (`v0.2.10` → `[0, 2, 10]`).
#[must_use]
pub fn numbers(tag: &str) -> Vec<u64> {
    tag.trim_start_matches(['v', 'V']).split(['.', '-', '+']).map_while(|p| p.parse().ok()).collect()
}

/// La dernière version stable, si elle est plus récente que `current`.
#[must_use]
pub fn newer<'a>(releases: &'a [Release], current: &str) -> Option<&'a Release> {
    releases.iter().filter(|r| !r.prerelease).max_by(|a, b| numbers(&a.tag).cmp(&numbers(&b.tag))).filter(|r| numbers(&r.tag) > numbers(current))
}

/// Lignes des notes, débarrassées du Markdown courant : (titre ?, texte).
#[must_use]
pub fn note_lines(notes: &str) -> Vec<(bool, String)> {
    notes
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("<!--"))
        .map(|l| {
            if let Some(title) = l.strip_prefix('#') {
                (true, title.trim_start_matches('#').trim().to_owned())
            } else {
                let item = l.strip_prefix("* ").or_else(|| l.strip_prefix("- ")).unwrap_or(l);
                (false, item.replace("**", "").replace('`', ""))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_are_read_and_compared() {
        let json = serde_json::json!([
            {"tag_name": "v0.3.0-rc1", "name": "", "published_at": "2027-01-10T10:00:00Z", "body": "", "html_url": "u3", "prerelease": true, "draft": false},
            {"tag_name": "v0.2.0", "name": "CityMayor 0.2", "published_at": "2027-01-02T10:00:00Z", "body": "## New\n* **Trams** in `avenues`", "html_url": "u2", "prerelease": false, "draft": false},
            {"tag_name": "v0.9.0", "name": "draft", "published_at": "", "body": "", "html_url": "", "prerelease": false, "draft": true}
        ]);
        let list = parse(&json);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "v0.3.0-rc1");
        assert_eq!(list[1].date, "2027-01-02");
        assert_eq!(newer(&list, "0.1.0").map(|r| r.tag.as_str()), Some("v0.2.0"));
        assert!(newer(&list, "0.2.0").is_none());
        assert_eq!(note_lines(&list[1].notes), vec![(true, "New".to_owned()), (false, "Trams in avenues".to_owned())]);
    }

    #[test]
    fn the_package_of_this_platform_needs_its_checksum() {
        let asset = |name: &str| serde_json::json!({"name": name, "browser_download_url": format!("https://x/{name}"), "size": 10});
        let json = serde_json::json!([{
            "tag_name": "v0.0.2", "name": "", "published_at": "", "body": "", "html_url": "", "prerelease": false, "draft": false,
            "assets": [asset("CityMayor-v0.0.2-linux-x86_64.tar.gz"), asset("CityMayor-v0.0.2-linux-x86_64.tar.gz.sha256"), asset("CityMayor-v0.0.2-windows-x86_64.zip")]
        }]);
        let list = parse(&json);
        let (archive, sum) = list[0].package("linux-x86_64").expect("archive Linux");
        assert_eq!((archive.size, sum.url.as_str()), (10, "https://x/CityMayor-v0.0.2-linux-x86_64.tar.gz.sha256"));
        assert!(list[0].package("windows-x86_64").is_none(), "pas d'empreinte : pas d'installation");
    }
}
