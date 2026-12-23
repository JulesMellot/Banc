//! Reads what `diskutil` says about the APFS containers of a Mac. Apart from
//! the commands, so that it is tested on every system.

use banc_proto::local::Disk;
use serde_json::Value;

use super::disks::{Candidate, Kind};

/// A container of `diskutil apfs list -plist`.
pub(super) struct Container {
    /// Kept when the disk moves to another port, unlike `disk3`.
    id: String,
    reference: String,
    /// The partition it lives on, `disk0s2`.
    pub store: String,
    name: Option<String>,
    free: u64,
    total: u64,
    backup: bool,
}

pub(super) fn containers(list: &Value) -> Vec<Container> {
    let all = list["Containers"].as_array().into_iter().flatten();
    all.filter_map(container).collect()
}

fn container(value: &Value) -> Option<Container> {
    let text = |key: &str| value[key].as_str().map(str::to_owned);
    let volumes = value["Volumes"].as_array().map_or(&[][..], Vec::as_slice);
    let has = |volume: &Value, role: &str| {
        let roles = volume["Roles"].as_array();
        roles.is_some_and(|roles| roles.iter().any(|one| one == role))
    };
    // As the Finder shows it: the system's volume, or an ordinary one.
    let ordinary = |volume: &&Value| volume["Roles"].as_array().is_none_or(Vec::is_empty);
    let shown = volumes
        .iter()
        .find(|volume| has(volume, "System"))
        .or_else(|| volumes.iter().find(ordinary));
    Some(Container {
        id: text("APFSContainerUUID")?,
        reference: text("ContainerReference")?,
        store: text("DesignatedPhysicalStore")?,
        name: shown.and_then(|volume| Some(volume["Name"].as_str()?.to_owned())),
        free: value["CapacityFree"].as_u64()?,
        total: value["CapacityCeiling"].as_u64()?,
        backup: volumes.iter().any(|volume| has(volume, "Backup")),
    })
}

impl Container {
    /// With `diskutil info -plist` of its partition.
    pub fn on(self, store: &Value) -> Candidate {
        let text = |key: &str| store[key].as_str().unwrap_or_default();
        let is = |key: &str| store[key].as_bool();
        let kind = if text("BusProtocol") == "Disk Image" {
            Kind::Image
        } else if self.backup || text("Content") != "Apple_APFS" {
            // Time Machine, or the partitions that start and repair a Mac:
            // `Apple_APFS_ISC` and `Apple_APFS_Recovery`.
            Kind::Reserved
        } else if ["iSCSI", "Fibre Channel"]
            .iter()
            .any(|bus| text("BusProtocol").starts_with(bus))
        {
            Kind::Network
        } else if is("RemovableMedia") == Some(true) {
            Kind::Removable
        } else {
            Kind::Fixed
        };
        let name = self
            .name
            .or_else(|| store["MediaName"].as_str().map(str::to_owned))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.reference.clone());
        Candidate {
            disk: Disk {
                id: self.id,
                name,
                free: self.free,
                total: self.total,
                internal: is("Internal") == Some(true),
            },
            place: self.reference,
            kind,
            suitable: true,
            read_only: is("WritableMedia") == Some(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::disks::usable;
    use super::*;

    /// Written from the documented keys, not recorded on a Mac.
    fn list() -> Value {
        let container = |id: &str, disk: &str, store: &str, volumes: Value| {
            json!({
                "APFSContainerUUID": id, "ContainerReference": disk,
                "DesignatedPhysicalStore": store, "CapacityFree": 500, "CapacityCeiling": 1000,
                "Volumes": volumes,
            })
        };
        json!({ "Containers": [
            container("U-ISC", "disk1", "disk0s1", json!([{ "Name": "iSCPreboot", "Roles": ["Preboot"] }])),
            container("U-MAC", "disk3", "disk0s2", json!([
                { "Name": "Macintosh HD - Data", "Roles": ["Data"] },
                { "Name": "Macintosh HD", "Roles": ["System"] },
            ])),
            container("U-EXT", "disk5", "disk4s2", json!([{ "Name": "Rushes", "Roles": [] }])),
            container("U-TM", "disk7", "disk6s2", json!([{ "Name": "Backups", "Roles": ["Backup"] }])),
            container("U-DMG", "disk9", "disk8s1", json!([{ "Name": "Installer", "Roles": [] }])),
            { "ContainerReference": "disk11" },
        ] })
    }

    fn store(name: &str) -> Value {
        let (content, bus, internal) = match name {
            "disk0s1" => ("Apple_APFS_ISC", "Apple Fabric", true),
            "disk0s2" => ("Apple_APFS", "Apple Fabric", true),
            "disk8s1" => ("Apple_APFS", "Disk Image", false),
            _ => ("Apple_APFS", "USB", false),
        };
        json!({
            "Content": content, "BusProtocol": bus, "Internal": internal,
            "RemovableMedia": false, "WritableMedia": true,
        })
    }

    #[test]
    fn a_mac_offers_its_disk_and_the_external_one() {
        let found = containers(&list())
            .into_iter()
            .map(|container| {
                let store = store(&container.store);
                container.on(&store)
            })
            .collect::<Vec<_>>();
        assert_eq!(found.len(), 5, "the one without an identifier is left out");
        let shown: Vec<_> = usable(found)
            .into_iter()
            .map(|one| (one.disk.id, one.disk.name, one.place, one.disk.internal))
            .collect();
        let row = |id: &str, name: &str, place: &str, internal| {
            (id.to_owned(), name.to_owned(), place.to_owned(), internal)
        };
        assert_eq!(
            shown,
            [
                row("U-MAC", "Macintosh HD", "disk3", true),
                row("U-EXT", "Rushes", "disk5", false),
            ]
        );
    }

    #[test]
    fn a_stick_a_locked_card_or_a_network_disk_is_left_out() {
        for (key, value) in [
            ("RemovableMedia", json!(true)),
            ("WritableMedia", json!(false)),
            ("BusProtocol", json!("iSCSI")),
        ] {
            let mut store = store("disk4s2");
            store[key] = value;
            let found = containers(&list()).into_iter().map(|c| c.on(&store));
            assert!(usable(found.collect()).is_empty(), "{key}");
        }
    }
}
