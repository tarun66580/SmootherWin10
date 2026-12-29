//! Outbound HTTP via WinHTTP, strictly restricted to SmootherWin10 GitHub releases.
use windows::core::*;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, E_ACCESSDENIED, E_FAIL, E_INVALIDARG};
use windows::Win32::Networking::WinHttp::*;

const ALLOWED_API: &str = "https://api.github.com/repos/tarun66580/SmootherWin10/";
const ALLOWED_WEB: &str = "https://github.com/tarun66580/SmootherWin10/";
const HTTP_STATUS_BASE: i32 = 0x8019_0000u32 as i32;

struct Handle(*mut core::ffi::c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn check_allowed(url: &str) -> Result<(&str, &str)> {
    if !(url.starts_with(ALLOWED_API) || url.starts_with(ALLOWED_WEB)) {
        return Err(Error::new(E_ACCESSDENIED, "Only SmootherWin10 GitHub release URLs are allowed"));
    }
    let rest = url.strip_prefix("https://").ok_or_else(|| Error::new(E_INVALIDARG, "HTTPS required"))?;
    let (host, path) = rest.split_once('/').ok_or_else(|| Error::new(E_INVALIDARG, "Missing URL path"))?;
    Ok((host, path))
}

pub fn get(url: &str) -> Result<String> {
    let bytes = fetch(url, 4 << 20, |_| {})?;
    String::from_utf8(bytes).map_err(|_| Error::new(E_FAIL, "Invalid UTF-8 response"))
}

/// The server has answered that there is no such thing.
pub fn missing(e: &Error) -> bool {
    let code = e.code();
    code == ERROR_FILE_NOT_FOUND.to_hresult() || code == HRESULT(HTTP_STATUS_BASE + 404)
}

pub fn fetch(url: &str, limit: usize, mut so_far: impl FnMut(usize)) -> Result<Vec<u8>> {
    let (host, path) = check_allowed(url)?;
    let full_path = format!("/{path}");
    let agent = HSTRING::from("SmootherWin10");
    let session = Handle(unsafe { WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0) });
    if session.0.is_null() {
        return Err(Error::from_thread());
    }
    let host_w = HSTRING::from(host);
    let conn = Handle(unsafe { WinHttpConnect(session.0, &host_w, INTERNET_DEFAULT_HTTPS_PORT, 0) });
    if conn.0.is_null() {
        return Err(Error::from_thread());
    }
    let verb = HSTRING::from("GET");
    let path_w = HSTRING::from(&full_path);
    let req = Handle(unsafe { WinHttpOpenRequest(conn.0, &verb, &path_w, None, None, core::ptr::null(), WINHTTP_FLAG_SECURE) });
    if req.0.is_null() {
        return Err(Error::from_thread());
    }
    let policy = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
    unsafe {
        let _ = WinHttpSetOption(Some(req.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&policy.to_le_bytes()));
    }
    let headers: Vec<u16> = "Accept: application/vnd.github+json\r\nUser-Agent: SmootherWin10\r\n".encode_utf16().collect();
    unsafe {
        WinHttpSendRequest(req.0, Some(&headers), None, 0, 0, 0)?;
        WinHttpReceiveResponse(req.0, core::ptr::null_mut())?;
    }
    let mut status: u32 = 0;
    let mut len = core::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(req.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut status as *mut u32 as _), &mut len, core::ptr::null_mut())?;
    }
    if !(200..300).contains(&status) {
        return Err(Error::new(HRESULT(HTTP_STATUS_BASE + status as i32), format!("HTTP {status}")));
    }
    let mut out = Vec::new();
    let mut chunk = [0u8; 32 * 1024];
    loop {
        let mut avail: u32 = 0;
        unsafe { WinHttpQueryDataAvailable(req.0, &mut avail)? };
        if avail == 0 {
            break;
        }
        let want = (avail as usize).min(chunk.len());
        let mut read: u32 = 0;
        unsafe { WinHttpReadData(req.0, chunk.as_mut_ptr() as _, want as u32, &mut read)? };
        if read == 0 {
            break;
        }
        if out.len().saturating_add(read as usize) > limit {
            return Err(Error::new(E_FAIL, "Response exceeds size limit"));
        }
        out.extend_from_slice(&chunk[..read as usize]);
        so_far(out.len());
    }
    Ok(out)
}
