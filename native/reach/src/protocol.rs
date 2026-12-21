use serde_json::{Value, json};

const DEVICE_PROTOCOL: u64 = 1;

#[derive(Debug)]
pub struct DeviceUpdateRequired;

impl std::fmt::Display for DeviceUpdateRequired {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Update required")
    }
}

impl std::error::Error for DeviceUpdateRequired {}

pub fn check_device_protocol(note: &Value) -> Result<(), DeviceUpdateRequired> {
    // The original paired application messages are the unversioned version 1.
    let version = match note.get("nativeProtocol") {
        None => Some(1),
        Some(value) => value.as_u64(),
    };
    if version == Some(DEVICE_PROTOCOL) && note["kind"] != "native-update-required" {
        Ok(())
    } else {
        Err(DeviceUpdateRequired)
    }
}

pub fn stamp_device_protocol(note: &mut Value) {
    note["nativeProtocol"] = json!(DEVICE_PROTOCOL);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_original_wire_and_rejects_unknown_versions() {
        let mut legacy = json!({"kind": "tasks"});
        assert!(check_device_protocol(&legacy).is_ok());
        stamp_device_protocol(&mut legacy);
        assert!(check_device_protocol(&legacy).is_ok());
        for version in [
            json!(0),
            json!(DEVICE_PROTOCOL + 1),
            json!("1"),
            Value::Null,
        ] {
            let note = json!({"kind": "tasks", "nativeProtocol": version});
            assert!(check_device_protocol(&note).is_err());
        }
        assert!(
            check_device_protocol(&json!({
                "kind": "native-update-required", "nativeProtocol": DEVICE_PROTOCOL,
            }))
            .is_err()
        );
    }
}
