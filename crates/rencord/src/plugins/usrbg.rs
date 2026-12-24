//! Port of Vencord's USRBG: custom profile banners from the public USRBG
//! list (https://github.com/AutumnVN/usrbg), for anyone without Nitro.
//!
//! This file holds the settings, the list's parsing and the banner matching,
//! so they can be tested on their own. The client fetches the list only while
//! the plugin is enabled, through its plain client (no Discord token or
//! headers), and draws the matching banner where it draws profile banners.

use crate::{Category, Plugin, PluginMeta, PluginSettings, SettingDef};
use discord::model::Id;
use serde::Deserialize;
use std::collections::BTreeMap;
use url::Url;

pub const ID: &str = "USRBG";

/// The public list of USRBG banners.
pub const API_URL: &str = "https://usrbg.is-hardly.online/users";
/// The only host banner URLs may point at.
pub const HOST: &str = "usrbg.is-hardly.online";

const NITRO_FIRST: &str = "nitroFirst";
const VOICE_BACKGROUND: &str = "voiceBackground";

const BANNER_CHOICES: &[(&str, &str)] = &[("true", "Nitro banner"), ("false", "USRBG banner")];

pub struct Usrbg;

impl Plugin for Usrbg {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: ID,
            name: "USRBG",
            description:
                "Displays user banners from USRBG, allowing anyone to get a banner without Nitro.",
            authors: &["RustCord", "AutumnVN", "katlyn", "pylix", "TheKodeToad"],
            vencord_equivalent: Some(ID),
            default_enabled: false,
            category: Category::Appearance,
        }
    }

    fn settings(&self) -> Vec<SettingDef> {
        vec![
            SettingDef::select(
                NITRO_FIRST,
                "Banner priority",
                "Banner to use if both Nitro and USRBG banners are present",
                "true",
                BANNER_CHOICES,
            ),
            SettingDef::bool(
                VOICE_BACKGROUND,
                "Voice backgrounds",
                "Use USRBG banners as voice chat backgrounds",
                true,
            ),
        ]
    }
}

/// The plugin's settings, read once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub nitro_first: bool,
    pub voice_background: bool,
}

impl Default for Options {
    /// Vencord's defaults.
    fn default() -> Self {
        Self {
            nitro_first: true,
            voice_background: true,
        }
    }
}

impl Options {
    pub fn new(s: &PluginSettings) -> Self {
        Self {
            nitro_first: s.text(NITRO_FIRST) != "false",
            voice_background: s.bool(VOICE_BACKGROUND),
        }
    }

    /// The USRBG banner to show instead of `nitro_banner`, if any. `None`
    /// keeps the profile's own banner (or colour).
    pub fn banner(
        &self,
        user: Id,
        nitro_banner: Option<&str>,
        data: Option<&Data>,
    ) -> Option<String> {
        if self.nitro_first && nitro_banner.is_some() {
            return None;
        }
        data?.image_url(user)
    }

    /// The USRBG banner to show behind a voice tile, if any.
    pub fn voice_background_url(&self, user: Id, data: Option<&Data>) -> Option<String> {
        if !self.voice_background {
            return None;
        }
        data?.image_url(user)
    }
}

/// The parsed USRBG list, keeping only entries that can make safe URLs on the
/// documented host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Data {
    endpoint: String,
    bucket: String,
    prefix: String,
    users: BTreeMap<u64, String>,
}

#[derive(Deserialize)]
struct RawData {
    endpoint: String,
    bucket: String,
    prefix: String,
    #[serde(default)]
    users: BTreeMap<String, String>,
}

impl Data {
    pub fn parse(json: &str) -> Result<Self, String> {
        let raw: RawData =
            serde_json::from_str(json).map_err(|e| format!("invalid USRBG data: {e}"))?;
        let endpoint = clean_endpoint(&raw.endpoint)
            .ok_or_else(|| "USRBG served an unexpected banner host".to_string())?;
        if !safe_segment(&raw.bucket) || !safe_prefix(&raw.prefix) {
            return Err("USRBG served an invalid banner path".into());
        }
        let users = raw
            .users
            .into_iter()
            .filter_map(|(id, etag)| {
                let id = id.parse::<u64>().ok()?;
                safe_etag(&etag).then_some((id, etag))
            })
            .collect();
        Ok(Self {
            endpoint,
            bucket: raw.bucket,
            prefix: raw.prefix,
            users,
        })
    }

    pub fn image_url(&self, user: Id) -> Option<String> {
        let etag = self.users.get(&user.0)?;
        Some(format!(
            "{}/{}/{}{}?{}",
            self.endpoint, self.bucket, self.prefix, user.0, etag
        ))
    }
}

fn clean_endpoint(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some(HOST)
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/")
    {
        return None;
    }
    Some(format!("https://{HOST}"))
}

fn safe_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn safe_prefix(s: &str) -> bool {
    s.is_empty()
        || s.strip_suffix('/')
            .unwrap_or(s)
            .split('/')
            .all(safe_segment)
}

fn safe_etag(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}
