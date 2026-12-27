//! WinMM associates the current index with an endpoint ID. An index or
//! display name alone may be reused when a virtual device reconnects.
use windows_sys::Win32::Media::{
    Audio::{waveInMessage, WAVE_MAPPER},
    Multimedia::{
        DRVM_MAPPER_PREFERRED_GET, DRV_QUERYFUNCTIONINSTANCEID, DRV_QUERYFUNCTIONINSTANCEIDSIZE,
    },
};
use x_capture::{
    pcm::{Port, WinMm},
    Failure,
};

#[derive(PartialEq)]
struct Endpoint {
    index: u32,
    identity: Vec<u16>,
}

fn preferred() -> Option<Endpoint> {
    let mut index = WAVE_MAPPER;
    let mut flags = 0u32;
    let mut bytes = 0u32;
    // SAFETY: for these WinMM messages the "handle" is a device number.
    // The DWORDs and the bounded UTF-16 output buffer live through each call.
    unsafe {
        if waveInMessage(
            WAVE_MAPPER as usize as _,
            DRVM_MAPPER_PREFERRED_GET,
            (&raw mut index) as usize,
            (&raw mut flags) as usize,
        ) != 0
            || index == WAVE_MAPPER
        {
            return None;
        }
        let handle = index as usize as _;
        if waveInMessage(
            handle,
            DRV_QUERYFUNCTIONINSTANCEIDSIZE,
            (&raw mut bytes) as usize,
            0,
        ) != 0
            || !(4..=8192).contains(&bytes)
            || !bytes.is_multiple_of(2)
        {
            return None;
        }
        let mut identity = vec![0u16; bytes as usize / 2];
        if waveInMessage(
            handle,
            DRV_QUERYFUNCTIONINSTANCEID,
            identity.as_mut_ptr() as usize,
            bytes as usize,
        ) != 0
            || identity.pop() != Some(0)
            || identity.contains(&0)
        {
            return None;
        }
        Some(Endpoint { index, identity })
    }
}

pub fn default_input() -> Result<(Port, impl Fn() -> bool), Failure> {
    let selected = preferred().ok_or(Failure::Unavailable)?;
    // WinMm::enumerate encodes the index as a little-endian u32 and a
    // direction byte. Do not fall back to device zero on a missing index.
    let mut key = selected.index.to_le_bytes().to_vec();
    key.push(1);
    let mut port = WinMm::enumerate(true)
        .into_iter()
        .find(|port| port.input && port.id == key)
        .ok_or(Failure::Changed)?;
    port.default = true;
    Ok((port, move || preferred().as_ref() == Some(&selected)))
}
