use super::{MAX_SOURCES, Pack, Reason};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::Path;

fn attribute(dir: &Path, key: &str) -> Result<Option<String>, Reason> {
    let file = match File::open(dir.join(key)) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Reason::ReadFailed),
    };
    let mut value = String::new();
    file.take(129)
        .read_to_string(&mut value)
        .map_err(|_| Reason::ReadFailed)?;
    if value.len() > 128 {
        return Err(Reason::ReadFailed);
    }
    Ok(Some(value.trim().to_owned()))
}

fn capacity(dir: &Path, multiple: bool) -> Result<(u64, u64), Reason> {
    let number = |key| {
        attribute(dir, key)?
            .map(|s| s.parse::<u64>().map_err(|_| Reason::MissingField))
            .transpose()
    };
    if !multiple && let Some(percent) = number("capacity")? {
        return Ok((percent, 100));
    }
    if let (Some(now), Some(full)) = (number("energy_now")?, number("energy_full")?) {
        return Ok((now, full));
    }
    if multiple {
        return Err(Reason::IncompatibleUnits);
    }
    number("charge_now")?
        .zip(number("charge_full")?)
        .ok_or(Reason::MissingField)
}

fn charging(dir: &Path) -> Result<bool, Reason> {
    match attribute(dir, "status")?.as_deref() {
        Some("Charging") => Ok(true),
        Some("Discharging" | "Not charging" | "Full") => Ok(false),
        _ => Err(Reason::MissingField),
    }
}

pub(super) fn snapshot(root: &Path) -> Result<Vec<Pack>, Reason> {
    let mut dirs = Vec::new();
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
        Err(_) => return Err(Reason::ReadFailed),
    };
    for (i, entry) in entries.enumerate() {
        if i >= MAX_SOURCES {
            return Err(Reason::ReadFailed);
        }
        let entry = entry.map_err(|_| Reason::ReadFailed)?;
        let dir = entry.path();
        if attribute(&dir, "type")?.as_deref() != Some("Battery") {
            continue;
        }
        match attribute(&dir, "scope")?.as_deref() {
            Some("System") => (),
            None if entry.file_name().as_encoded_bytes().starts_with(b"BAT") => (),
            _ => continue,
        }
        match attribute(&dir, "present")?.as_deref() {
            Some("0") => continue,
            Some("1") | None => dirs.push(dir),
            _ => return Err(Reason::MissingField),
        }
    }
    let multiple = dirs.len() > 1;
    Ok(dirs
        .iter()
        .map(|dir| Pack {
            capacity: capacity(dir, multiple),
            energy: multiple,
            charging: charging(dir),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battery::readings;

    #[test]
    fn discovers_only_system_packs_and_recovers_from_removal() {
        let root = std::env::temp_dir().join(format!("ug-sysfs-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let supply = |name: &str, fields: &[(&str, &str)]| {
            let dir = root.join(name);
            fs::create_dir(&dir).unwrap();
            for (key, value) in fields {
                fs::write(dir.join(key), value).unwrap();
            }
            dir
        };
        let read = || readings(snapshot(&root));
        let values = || read().map(|s| s.value_bp());
        supply("UPS", &[("type", "UPS"), ("scope", "System")]);
        supply("BATmouse", &[("type", "Battery"), ("scope", "Device")]);
        supply("BAT2", &[("type", "Battery"), ("present", "0")]);
        supply("peripheral", &[("type", "Battery")]);
        assert!(read().iter().all(|s| s.reason() == Some(Reason::NoBattery)));
        let bat = supply(
            "BAT0",
            &[
                ("type", "Battery\n"),
                ("capacity", "75\n"),
                ("status", "Full\n"),
                ("energy_now", "1"),
                ("energy_full", "4"),
            ],
        );
        assert_eq!(values(), [Some(7500), Some(0)]);
        for (status, expected) in [
            ("Not charging", Some(0)),
            ("Discharging", Some(0)),
            ("Unknown", None),
            ("Charging", Some(10000)),
        ] {
            fs::write(bat.join("status"), status).unwrap();
            assert_eq!(values(), [Some(7500), expected]);
        }
        fs::remove_file(bat.join("status")).unwrap();
        assert_eq!(values(), [Some(7500), None]);
        let aux = supply(
            "internal",
            &[
                ("type", "Battery"),
                ("scope", "System"),
                ("capacity", "99"),
                ("status", "Discharging"),
            ],
        );
        assert_eq!(read()[0].reason(), Some(Reason::IncompatibleUnits));
        assert_eq!(values(), [None, None]);
        fs::write(aux.join("status"), "Charging").unwrap();
        fs::write(aux.join("energy_now"), "2").unwrap();
        fs::write(aux.join("energy_full"), "2").unwrap();
        assert_eq!(values(), [Some(5000), Some(10000)]);
        fs::remove_dir_all(aux).unwrap();
        fs::remove_file(bat.join("capacity")).unwrap();
        assert_eq!(values(), [Some(2500), None]);
        fs::remove_file(bat.join("energy_full")).unwrap();
        fs::write(bat.join("charge_full"), "3").unwrap();
        assert_eq!(values(), [None, None]);
        fs::write(bat.join("charge_now"), "2").unwrap();
        assert_eq!(values(), [Some(6667), None]);
        fs::write(bat.join("status"), "x".repeat(129)).unwrap();
        assert_eq!(read()[1].reason(), Some(Reason::ReadFailed));
        assert_eq!(values(), [Some(6667), None]);
        fs::write(bat.join("present"), "0").unwrap();
        assert_eq!(read()[0].reason(), Some(Reason::NoBattery));
        fs::write(bat.join("present"), "1").unwrap();
        assert_eq!(values(), [Some(6667), None]);
        fs::remove_dir_all(root).unwrap();
    }
}
