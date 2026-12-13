//! JSON file-backed persistence adapter implementing `relay_core::pairing::PairedDeviceStore`.
//!
//! Stores only non-secret paired device metadata (`device_id`, name, last address,
//! transport hint, capability flag, peer identity fingerprint) using versioned JSON and
//! atomic write-then-rename. Private keys belong in platform secure storage.

use std::{
    fmt,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use rand::Rng;
use relay_core::pairing::{PairedDeviceRecord, PairedDeviceStore};
use relay_protocol::{
    discovery::{DeviceId, DeviceKind},
    pairing::PeerFingerprint,
};
use serde::{Deserialize, Serialize};

const CURRENT_SCHEMA_VERSION: u32 = 1;

/// Errors returned by `JsonPairedDeviceStore`.
#[derive(Debug)]
pub enum DeviceStoreError {
    Io(io::Error),
    Json(serde_json::Error),
}

impl fmt::Display for DeviceStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "设备配置读写失败：{err}"),
            Self::Json(err) => write!(f, "设备配置 JSON 解析失败：{err}"),
        }
    }
}

impl std::error::Error for DeviceStoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Json(err) => Some(err),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct PersistedDeviceFile {
    #[serde(default = "default_schema_version")]
    schema_version: u32,
    #[serde(default)]
    local_device_id: Option<String>,
    #[serde(default)]
    devices: Vec<PersistedDeviceEntry>,
}

#[derive(Serialize, Deserialize)]
struct PersistedDeviceEntry {
    device_id: String,
    device_name: String,
    #[serde(default)]
    device_kind: String,
    #[serde(default)]
    custom_name: Option<String>,
    address: String,
    #[serde(default = "default_transport_badge")]
    transport_badge: String,
    #[serde(default)]
    has_camera: bool,
    fingerprint: String,
    #[serde(default)]
    paired_at_ms: u64,
}

fn default_schema_version() -> u32 {
    CURRENT_SCHEMA_VERSION
}

fn default_transport_badge() -> String {
    "局域网".into()
}

/// Atomic JSON file store for paired devices.
#[derive(Clone, Debug)]
pub struct JsonPairedDeviceStore {
    path: PathBuf,
}

impl JsonPairedDeviceStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads a persisted stable `DeviceId` for this host, or generates and persists one
    /// on first launch so restarts preserve identity with already-paired peers.
    pub fn load_or_create_local_device_id(
        &self,
        host_name: &str,
    ) -> Result<DeviceId, DeviceStoreError> {
        self.load_or_create_local_device_id_with_prefix("win", host_name)
    }

    /// Loads or creates a persisted stable `DeviceId` using a platform prefix (e.g. `"win"`, `"ios"`).
    pub fn load_or_create_local_device_id_with_prefix(
        &self,
        prefix: &str,
        host_name: &str,
    ) -> Result<DeviceId, DeviceStoreError> {
        let mut file_data = self.read_file_or_default()?;
        if let Some(existing) = file_data
            .local_device_id
            .as_deref()
            .and_then(|raw| DeviceId::new(raw).ok())
        {
            return Ok(existing);
        }

        let clean_prefix: String = prefix
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .map(|ch| ch.to_ascii_lowercase())
            .take(8)
            .collect();
        let prefix_label = if clean_prefix.is_empty() {
            "host"
        } else {
            clean_prefix.as_str()
        };

        let sanitized: String = host_name
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() {
                    ch.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .take(32)
            .collect();
        let suffix: u32 = rand::rng().random();
        let label = sanitized.trim_matches('-');
        let raw_id = if label.is_empty() {
            format!("{prefix_label}-host-{suffix:08x}")
        } else {
            format!("{prefix_label}-{label}-{suffix:08x}")
        };
        let created = DeviceId::new(raw_id)
            .unwrap_or_else(|_| DeviceId::new("airrelay-host").expect("static id is valid"));
        file_data.local_device_id = Some(created.as_str().to_string());
        self.write_file_atomic(&file_data)?;
        Ok(created)
    }

    fn read_file_or_default(&self) -> Result<PersistedDeviceFile, DeviceStoreError> {
        match fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str(&text).map_err(DeviceStoreError::Json),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(PersistedDeviceFile {
                schema_version: CURRENT_SCHEMA_VERSION,
                local_device_id: None,
                devices: Vec::new(),
            }),
            Err(err) => Err(DeviceStoreError::Io(err)),
        }
    }

    fn write_file_atomic(&self, payload: &PersistedDeviceFile) -> Result<(), DeviceStoreError> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(DeviceStoreError::Io)?;
        }

        let serialized = serde_json::to_string_pretty(payload).map_err(DeviceStoreError::Json)?;
        let tmp_path = temp_path_for(&self.path);

        let mut file = File::create(&tmp_path).map_err(DeviceStoreError::Io)?;
        file.write_all(serialized.as_bytes())
            .map_err(DeviceStoreError::Io)?;
        file.sync_all().map_err(DeviceStoreError::Io)?;
        drop(file);

        fs::rename(&tmp_path, &self.path).map_err(DeviceStoreError::Io)?;
        Ok(())
    }
}

impl PairedDeviceStore for JsonPairedDeviceStore {
    type Error = DeviceStoreError;

    fn load(&self) -> Result<Vec<PairedDeviceRecord>, Self::Error> {
        let parsed = self.read_file_or_default()?;
        let _ = parsed.schema_version;

        let mut records = Vec::with_capacity(parsed.devices.len());
        for entry in parsed.devices {
            let Ok(device_id) = DeviceId::new(entry.device_id) else {
                continue;
            };
            let Ok(fingerprint) = PeerFingerprint::new(entry.fingerprint) else {
                continue;
            };
            records.push(PairedDeviceRecord {
                device_id,
                device_name: entry.device_name,
                device_kind: DeviceKind::from_txt_value(&entry.device_kind),
                custom_name: entry.custom_name,
                address: entry.address,
                transport_badge: entry.transport_badge,
                has_camera: entry.has_camera,
                fingerprint,
                paired_at_ms: entry.paired_at_ms,
            });
        }
        Ok(records)
    }

    fn save(&self, records: &[PairedDeviceRecord]) -> Result<(), Self::Error> {
        let existing_local_id = self
            .read_file_or_default()
            .ok()
            .and_then(|f| f.local_device_id);

        let payload = PersistedDeviceFile {
            schema_version: CURRENT_SCHEMA_VERSION,
            local_device_id: existing_local_id,
            devices: records
                .iter()
                .map(|rec| PersistedDeviceEntry {
                    device_id: rec.device_id.as_str().to_string(),
                    device_name: rec.device_name.clone(),
                    device_kind: rec.device_kind.as_txt_value().to_string(),
                    custom_name: rec.custom_name.clone(),
                    address: rec.address.clone(),
                    transport_badge: rec.transport_badge.clone(),
                    has_camera: rec.has_camera,
                    fingerprint: rec.fingerprint.as_str().to_string(),
                    paired_at_ms: rec.paired_at_ms,
                })
                .collect(),
        };

        self.write_file_atomic(&payload)
    }
}

fn temp_path_for(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("paired_devices.json");
    let tmp_name = format!("{file_name}.tmp.{}", std::process::id());
    path.with_file_name(tmp_name)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use relay_core::pairing::{PairedDeviceRecord, PairedDeviceStore};
    use relay_protocol::{
        discovery::{DeviceId, DeviceKind},
        pairing::PeerFingerprint,
    };

    use super::{JsonPairedDeviceStore, temp_path_for};

    fn unique_test_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir()
            .join(format!("airrelay-store-test-{}-{tag}", std::process::id()))
            .join("paired_devices.json")
    }

    #[test]
    fn missing_file_loads_empty_and_save_round_trips_atomically() {
        let path = unique_test_path("roundtrip");
        let _ = fs::remove_dir_all(path.parent().unwrap());

        let store = JsonPairedDeviceStore::new(&path);
        assert!(store.load().unwrap().is_empty());

        let records = vec![PairedDeviceRecord {
            device_id: DeviceId::new("android-pixel-9").unwrap(),
            device_name: "Pixel 9 Pro".into(),
            device_kind: DeviceKind::AndroidPhone,
            custom_name: Some("主摄手机".into()),
            address: "192.168.1.42:8899".into(),
            transport_badge: "Wi-Fi".into(),
            has_camera: true,
            fingerprint: PeerFingerprint::new("sha256:pixel9").unwrap(),
            paired_at_ms: 42_000,
        }];

        let local_id_1 = store.load_or_create_local_device_id("Studio PC").unwrap();
        store.save(&records).unwrap();
        assert!(path.exists());
        assert!(!temp_path_for(&path).exists());

        // Saving paired devices must preserve the persisted local_device_id.
        let local_id_2 = store.load_or_create_local_device_id("Studio PC").unwrap();
        assert_eq!(local_id_1, local_id_2);

        let reloaded = store.load().unwrap();
        assert_eq!(reloaded, records);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn tolerates_unknown_future_json_fields() {
        let path = unique_test_path("forward-compat");
        let _ = fs::remove_dir_all(path.parent().unwrap());
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        let json = r#"{
            "schema_version": 2,
            "future_root_flag": true,
            "devices": [
                {
                    "device_id": "android-future",
                    "device_name": "Future Phone",
                    "address": "192.168.1.88:8899",
                    "fingerprint": "sha256:future",
                    "future_field": "ignored"
                }
            ]
        }"#;
        fs::write(&path, json).unwrap();

        let store = JsonPairedDeviceStore::new(&path);
        let loaded = store.load().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].device_id.as_str(), "android-future");
        assert_eq!(loaded[0].transport_badge, "局域网");

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
