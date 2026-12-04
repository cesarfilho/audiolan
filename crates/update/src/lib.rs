//! Consulta e instalação de atualizações publicadas no GitHub Releases.
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use ring::digest::{digest, SHA256};
use semver::Version;
use serde::Deserialize;
use ureq::http::{HeaderMap, StatusCode};

mod install;
pub use install::{install_and_restart, Installation};

#[cfg(test)]
mod github_tests;

const LATEST_RELEASE: &str = "https://api.github.com/repos/cesarfilho/audiolan/releases/latest";
const DOWNLOAD_BASE: &str = "https://github.com/cesarfilho/audiolan/releases/download";
const MAX_RELEASE: u64 = 4 * 1024 * 1024;
const MAX_ARTIFACT: u64 = 128 * 1024 * 1024;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Copy)]
enum Platform {
    LinuxX64,
    WindowsX64,
}

impl Platform {
    fn current() -> Option<Self> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => Some(Self::LinuxX64),
            ("windows", "x86_64") => Some(Self::WindowsX64),
            _ => None,
        }
    }

    fn asset_name(self) -> &'static str {
        match self {
            Self::LinuxX64 => "audiolan-linux-x86_64",
            Self::WindowsX64 => "audiolan-windows-x86_64.exe",
        }
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<ReleaseAsset>,
}

#[derive(Deserialize)]
struct ReleaseAsset {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

#[derive(Debug, Clone)]
struct Artifact {
    url: String,
    bytes: u64,
    sha256: [u8; 32],
}

impl Artifact {
    fn from_release_asset(asset: ReleaseAsset, expected_url: String) -> Result<Self> {
        if asset.browser_download_url != expected_url {
            return Err("O endereço do executável difere da release do Audiolan.".into());
        }
        if asset.size == 0 || asset.size > MAX_ARTIFACT {
            return Err("A release informa um tamanho inválido para o executável.".into());
        }
        let digest = asset
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .ok_or("A release não informa o SHA-256 do executável.")?;
        let mut sha256 = [0; 32];
        hex::decode_to_slice(digest, &mut sha256)
            .map_err(|_| "A release informa um SHA-256 inválido para o executável.")?;
        Ok(Self {
            url: expected_url,
            bytes: asset.size,
            sha256,
        })
    }

    fn verify(&self, bytes: &[u8]) -> Result<()> {
        if bytes.len() as u64 != self.bytes || digest(&SHA256, bytes).as_ref() != self.sha256 {
            return Err("O executável baixado difere do publicado no GitHub.".into());
        }
        Ok(())
    }
}

/// Resultado da checagem. A versão, o endereço e o SHA-256 ficam fixos até a instalação.
#[derive(Debug, Clone)]
pub struct Offer {
    version: Version,
    artifact: Artifact,
}

impl Offer {
    pub fn version(&self) -> &Version {
        &self.version
    }
}

fn select_offer(raw: &[u8], current: &str, platform: Platform) -> Result<Option<Offer>> {
    let release: Release =
        serde_json::from_slice(raw).map_err(|_| "O GitHub retornou dados de release inválidos.")?;
    if release.draft || release.prerelease {
        return Ok(None);
    }

    let tag = &release.tag_name;
    let version = tag
        .strip_prefix('v')
        .and_then(|version| Version::parse(version).ok())
        .filter(|version| version.build.is_empty())
        .ok_or("A release do Audiolan usa uma tag de versão inválida.")?;
    let current = Version::parse(current)?;
    if !version.pre.is_empty() || !version.cmp_precedence(&current).is_gt() {
        return Ok(None);
    }

    let name = platform.asset_name();
    let Some(asset) = release
        .assets
        .into_iter()
        .find(|asset| asset.name == name && asset.state == "uploaded")
    else {
        return Ok(None);
    };
    let artifact = Artifact::from_release_asset(asset, format!("{DOWNLOAD_BASE}/{tag}/{name}"))?;
    Ok(Some(Offer { version, artifact }))
}

fn https_agent(timeout: Duration, redirects: u32) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(redirects)
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .timeout_connect(Some(Duration::from_secs(5)))
        .user_agent(concat!("Audiolan/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn check_release_status(status: StatusCode, headers: &HeaderMap) -> Result<()> {
    match status {
        StatusCode::OK => Ok(()),
        StatusCode::NOT_FOUND => Err("Não há uma release pública do Audiolan no GitHub.".into()),
        StatusCode::TOO_MANY_REQUESTS => {
            Err("O GitHub limitou as verificações. Tente novamente mais tarde.".into())
        }
        StatusCode::FORBIDDEN
            if headers.contains_key("retry-after")
                || headers
                    .get("x-ratelimit-remaining")
                    .is_some_and(|value| value == "0") =>
        {
            Err("O GitHub limitou as verificações. Tente novamente mais tarde.".into())
        }
        _ => Err(format!("O GitHub retornou HTTP {status} ao consultar a release.").into()),
    }
}

pub fn discover(current: &str) -> Result<Option<Offer>> {
    let platform = Platform::current().ok_or("Atualizações indisponíveis para este sistema.")?;
    let agent = https_agent(Duration::from_secs(10), 0);
    let mut response = agent
        .get(LATEST_RELEASE)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2026-03-10")
        .call()
        .map_err(|_| "Não foi possível conectar ao GitHub. Verifique a conexão com a internet.")?;
    check_release_status(response.status(), response.headers())?;
    let raw = response
        .body_mut()
        .with_config()
        .limit(MAX_RELEASE)
        .read_to_vec()
        .map_err(|_| "Não foi possível ler os dados da release do GitHub.")?;
    select_offer(&raw, current, platform)
}

fn download(offer: &Offer) -> Result<Vec<u8>> {
    let agent = https_agent(Duration::from_secs(90), 3);
    let mut response = agent
        .get(&offer.artifact.url)
        .call()
        .map_err(|_| "Não foi possível iniciar o download seguro no GitHub.")?;
    if response.status() != StatusCode::OK {
        return Err(format!("O GitHub retornou HTTP {} no download.", response.status()).into());
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(offer.artifact.bytes)
        .read_to_vec()
        .map_err(|_| "Não foi possível baixar o executável com o tamanho esperado.")?;
    offer.artifact.verify(&bytes)?;
    Ok(bytes)
}

fn bounded_file(path: &Path, max: u64) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    let mut data = Vec::new();
    if file.metadata()?.len() > max || file.take(max + 1).read_to_end(&mut data)? as u64 > max {
        return Err(format!("Arquivo excede o limite permitido. {}", path.display()).into());
    }
    Ok(data)
}
