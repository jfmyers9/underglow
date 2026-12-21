use super::{MAX_SOURCES, Pack, Reason};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType,
};
use objc2_io_kit::{
    IOPSCopyPowerSourcesInfo, IOPSCopyPowerSourcesList, IOPSGetPowerSourceDescription,
    kIOPSCurrentCapacityKey, kIOPSInternalBatteryType, kIOPSIsChargingKey, kIOPSIsPresentKey,
    kIOPSMaxCapacityKey, kIOPSTypeKey,
};
use std::ffi::CStr;

type Description = CFDictionary<CFString, CFType>;

fn string(key: &CStr) -> CFRetained<CFString> {
    CFString::from_str(key.to_str().expect("IOPS constants are ASCII"))
}

fn pack(info: &Description) -> Result<Option<Pack>, Reason> {
    let field = |key| info.get(&string(key));
    let boolean = |key| {
        field(key)?
            .downcast_ref::<CFBoolean>()
            .map(CFBoolean::as_bool)
    };
    let number = |key| {
        field(key)?
            .downcast_ref::<CFNumber>()?
            .as_i64()?
            .try_into()
            .ok()
    };
    let kind = field(kIOPSTypeKey).ok_or(Reason::MissingField)?;
    if kind.downcast_ref::<CFString>() != Some(&*string(kIOPSInternalBatteryType)) {
        return Ok(None);
    }
    if !boolean(kIOPSIsPresentKey).ok_or(Reason::MissingField)? {
        return Ok(None);
    }
    Ok(Some(Pack {
        capacity: number(kIOPSCurrentCapacityKey)
            .zip(number(kIOPSMaxCapacityKey))
            .ok_or(Reason::MissingField),
        energy: false,
        charging: boolean(kIOPSIsChargingKey).ok_or(Reason::MissingField),
    }))
}

pub(super) fn snapshot() -> Result<Vec<Pack>, Reason> {
    let info = IOPSCopyPowerSourcesInfo().ok_or(Reason::ReadFailed)?;
    // SAFETY: IOPS returns an array of CFType power source handles for this
    // exact snapshot. The Copy wrappers own both the array and snapshot.
    let list = unsafe {
        let list = IOPSCopyPowerSourcesList(Some(&info)).ok_or(Reason::ReadFailed)?;
        CFRetained::cast_unchecked::<CFArray<CFType>>(list)
    };
    if list.len() > MAX_SOURCES {
        return Err(Reason::ReadFailed);
    }
    let mut packs = Vec::new();
    for source in list.iter() {
        // SAFETY: The handle belongs to the live list for info. IOPS returns
        // CFString keys and CFType values. The binding retains the borrowed
        // dictionary, and we only copy primitive fields while info is alive.
        let description = unsafe {
            let dict = IOPSGetPowerSourceDescription(Some(&info), Some(&source))
                .ok_or(Reason::ReadFailed)?;
            CFRetained::cast_unchecked::<Description>(dict)
        };
        if let Some(pack) = pack(&description)? {
            packs.push(pack);
        }
    }
    Ok(packs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battery::readings;

    #[test]
    fn internal_description_keeps_level_separate_from_explicit_charging_flag() {
        let description = |kind: &CStr, present: bool, charging: &CFType| {
            Description::from_slices(
                &[
                    &string(kIOPSTypeKey),
                    &string(kIOPSIsPresentKey),
                    &string(kIOPSCurrentCapacityKey),
                    &string(kIOPSMaxCapacityKey),
                    &string(kIOPSIsChargingKey),
                ],
                &[
                    string(kind).as_ref(),
                    CFBoolean::new(present).as_ref(),
                    CFNumber::new_i64(3).as_ref(),
                    CFNumber::new_i64(4).as_ref(),
                    charging,
                ],
            )
        };
        let off = CFBoolean::new(false);
        assert!(pack(&description(c"UPS", true, off)).unwrap().is_none());
        assert!(
            pack(&description(kIOPSInternalBatteryType, false, off))
                .unwrap()
                .is_none()
        );
        let read = |flag: &CFType| {
            let dict = description(kIOPSInternalBatteryType, true, flag);
            readings(Ok(vec![pack(&dict).unwrap().unwrap()])).map(|s| s.value_bp())
        };
        assert_eq!(read(off), [Some(7500), Some(0)]);
        assert_eq!(read(CFBoolean::new(true)), [Some(7500), Some(10000)]);
        assert_eq!(read(&CFString::from_str("unknown")), [Some(7500), None]);
    }
}
