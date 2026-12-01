//! Anonymous usage ping, so Ohmstead can tell how many copies of Cowpoke are running.
//!
//! Once a minute after start, then once a day, a hub or agent POSTs a small JSON document
//! to `COWPOKE_TELEMETRY_URL`. It holds a random install id (kept in `telemetry_id` in the
//! data folder), the version, the OS and CPU, whether it runs in a container, and how many
//! services of each protocol and mode it has. Never names, addresses, tags, values or users.
//!
//! Off unless `COWPOKE_TELEMETRY=on` (or `1`, `true`, `yes`). `DO_NOT_TRACK=1` keeps it off
//! even then.
//! A failed send is logged at debug level and otherwise ignored.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde::Serialize;

use crate::model::Config;

pub const DEFAULT_URL: &str = "https://ohmstead.io/api/telemetry/cowpoke";
const FIRST_DELAY: Duration = Duration::from_secs(60);
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Serialize, Debug, PartialEq)]
pub struct Ping {
    pub install_id: String,
    pub version: &'static str,
    /// `hub` or `agent`.
    pub role: &'static str,
    pub os: &'static str,
    pub arch: &'static str,
    pub container: bool,
    /// `"<kind>_<mode>"` → count, for example `"modbus_server": 2`. Empty for agents.
    pub services: BTreeMap<String, usize>,
}

/// Whether the ping is on, from the environment.
pub fn enabled() -> bool {
    enabled_from(std::env::var("COWPOKE_TELEMETRY").ok().as_deref(), std::env::var("DO_NOT_TRACK").ok().as_deref())
}

fn enabled_from(telemetry: Option<&str>, do_not_track: Option<&str>) -> bool {
    telemetry.is_some_and(is_on) && !do_not_track.is_some_and(|v| !v.trim().is_empty() && !is_off(v))
}

fn is_on(v: &str) -> bool {
    matches!(v.trim().to_ascii_lowercase().as_str(), "on" | "1" | "true" | "yes")
}

fn is_off(v: &str) -> bool {
    matches!(v.trim().to_ascii_lowercase().as_str(), "off" | "0" | "false" | "no")
}

/// The install's random id, made on first use and kept in the data folder.
fn install_id(data_dir: &Path) -> String {
    let path = data_dir.join("telemetry_id");
    if let Ok(id) = std::fs::read_to_string(&path) {
        if let Ok(id) = uuid::Uuid::parse_str(id.trim()) {
            return id.to_string();
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    if let Err(e) = std::fs::write(&path, &id) {
        tracing::debug!("telemetry: can't save {}: {e}", path.display());
    }
    id
}

pub fn build(install_id: String, role: &'static str, cfg: Option<&Config>) -> Ping {
    let mut services = BTreeMap::new();
    for s in cfg.map(|c| c.services.as_slice()).unwrap_or_default() {
        let key = format!("{}_{}", enum_name(&s.kind), enum_name(&s.mode));
        *services.entry(key).or_insert(0) += 1;
    }
    Ping {
        install_id,
        version: env!("CARGO_PKG_VERSION"),
        role,
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        container: Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists(),
        services,
    }
}

/// The serde name of a unit variant (`Kind::Eip` → `eip`).
fn enum_name<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// Ping now and then daily, until the process ends. `config` is read fresh each time.
pub fn spawn(data_dir: &Path, role: &'static str, config: impl Fn() -> Option<Config> + Send + 'static) {
    if !enabled() {
        tracing::debug!("anonymous usage ping is off (COWPOKE_TELEMETRY=on sends it)");
        return;
    }
    let url = std::env::var("COWPOKE_TELEMETRY_URL").unwrap_or_else(|_| DEFAULT_URL.into());
    tracing::info!(
        "sending an anonymous usage ping (version, OS, service counts) to {url} once a day; \
         unset COWPOKE_TELEMETRY to stop it"
    );
    let id = install_id(data_dir);
    tokio::spawn(async move {
        let client = match reqwest::Client::builder()
            .timeout(TIMEOUT)
            .user_agent(concat!("cowpoke/", env!("CARGO_PKG_VERSION")))
            .build()
        {
            Ok(c) => c,
            Err(e) => return tracing::debug!("telemetry: no HTTP client: {e}"),
        };
        tokio::time::sleep(FIRST_DELAY).await;
        loop {
            let ping = build(id.clone(), role, config().as_ref());
            match client.post(&url).json(&ping).send().await {
                Ok(r) => tracing::debug!("telemetry: {}", r.status()),
                Err(e) => tracing::debug!("telemetry: {e}"),
            }
            tokio::time::sleep(INTERVAL).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opt_in() {
        assert!(!enabled_from(None, None));
        assert!(!enabled_from(Some(""), None));
        assert!(!enabled_from(Some("maybe"), None));
        for v in ["off", "OFF", "0", "false", "no", " off "] {
            assert!(!enabled_from(Some(v), None), "{v}");
        }
        for v in ["on", "ON", "1", "true", "yes", " on "] {
            assert!(enabled_from(Some(v), None), "{v}");
            assert!(enabled_from(Some(v), Some("0")), "{v}");
            assert!(enabled_from(Some(v), Some("")), "{v}");
        }
        assert!(!enabled_from(Some("on"), Some("1")));
        assert!(!enabled_from(Some("on"), Some("true")));
        assert!(!enabled_from(None, Some("1")));
    }

    #[test]
    fn counts_services_without_details() {
        let cfg: Config = serde_yaml::from_str(
            "services:\n\
             - {id: a, name: Secret pump, kind: modbus, mode: server}\n\
             - {id: b, kind: modbus, mode: server}\n\
             - {id: c, kind: eip, mode: client}\n",
        )
        .unwrap();
        let ping = build("id".into(), "hub", Some(&cfg));
        assert_eq!(ping.services, BTreeMap::from([("eip_client".into(), 1), ("modbus_server".into(), 2)]));
        let json = serde_json::to_string(&ping).unwrap();
        assert!(!json.contains("Secret"));
    }

    #[test]
    fn install_id_is_stable() {
        let dir = std::env::temp_dir().join(format!("cowpoke-telemetry-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = install_id(&dir);
        assert_eq!(a, install_id(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
