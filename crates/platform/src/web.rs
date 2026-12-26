//! Offline stub: no outbound network requests are made outside the device.
use windows::core::*;
use windows::Win32::Foundation::E_ACCESSDENIED;

pub fn get(_url: &str) -> Result<String> {
    Err(Error::new(E_ACCESSDENIED, "Offline mode"))
}
/// The server has answered that there is no such thing.
pub fn missing(_e: &Error) -> bool {
    false
}
/// Disabled in offline mode; never opens an outbound connection.
pub fn fetch(_url: &str, _limit: usize, _so_far: impl FnMut(usize)) -> Result<Vec<u8>> {
    Err(Error::new(E_ACCESSDENIED, "Offline mode"))
}
