//! Notification-area icons. Programs send them to whatever window is called `Shell_TrayWnd`;
//! this one stands in front of Explorer's, keeps a copy, and passes every message on.
use crate::image::{self, Pixels};
use crate::util::{hwnd, id, text};
use crate::Post;
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE};
use windows::Win32::UI::Controls::{TBSTATE_HIDDEN, TB_BUTTONCOUNT, TB_GETBUTTON, TB_GETBUTTONTEXTW};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    pub hwnd: isize,
    pub uid: u32,
    guid: u128,
    pub tip: String,
    pub image: Option<std::sync::Arc<Pixels>>,
    pub hidden: bool,
    callback: u32,
    version: u32,
}

impl Icon {
    /// Volume, network, battery and notifications, which Windows itself puts there.
    pub fn of_windows(&self) -> bool {
        (0x7820_AE73..=0x7820_AE76).contains(&(self.guid as u32))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Icons(Vec<Icon>),
    /// An old-style balloon: icon owner, title, text.
    Balloon {
        hwnd: isize,
        title: String,
        body: String,
    },
}

/// One request to add, change or remove an icon, as it travels between processes.
#[derive(Debug, PartialEq)]
struct Request {
    what: u32,
    hwnd: isize,
    uid: u32,
    flags: u32,
    callback: u32,
    hicon: isize,
    tip: String,
    state: u32,
    mask: u32,
    info: String,
    version: u32,
    title: String,
    guid: u128,
}
fn parse(b: &[u8]) -> Option<Request> {
    let u = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let s = |at: usize, n: usize| b.get(at..at + n * 2).map(|x| text(&x.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>())).unwrap_or_default();
    if u(0)? != 0x3475_3423 {
        return None;
    }
    const N: usize = 8;
    Some(Request {
        what: u(4)?,
        // Handles travel as 32 bits and are sign-extended.
        hwnd: u(N + 4)? as i32 as isize,
        uid: u(N + 8)?,
        flags: u(N + 12)?,
        callback: u(N + 16)?,
        hicon: u(N + 20)? as i32 as isize,
        tip: s(N + 24, 128),
        state: u(N + 280).unwrap_or(0),
        mask: u(N + 284).unwrap_or(0),
        info: s(N + 288, 256),
        version: u(N + 800).unwrap_or(0),
        title: s(N + 804, 64),
        guid: b.get(N + 936..N + 952).map_or(0, |x| u128::from_le_bytes(x.try_into().unwrap())),
    })
}

const ADD: u32 = 0;
const MODIFY: u32 = 1;
const DELETE: u32 = 2;
const SETVERSION: u32 = 4;

/// Apply a request. Returns whether the list changed, or `None` if there was no such icon.
fn apply(list: &mut Vec<Icon>, r: &Request, image: impl Fn(isize) -> Option<Pixels>) -> Option<bool> {
    let by_guid = r.flags & NIF_GUID.0 != 0 && r.guid != 0;
    let at = list.iter().position(|i| if by_guid { i.guid == r.guid } else { i.hwnd == r.hwnd && i.uid == r.uid });
    match r.what {
        DELETE => at.map(|i| {
            list.remove(i);
            true
        }),
        SETVERSION => at.map(|i| {
            list[i].version = r.version;
            false
        }),
        ADD | MODIFY => {
            if r.what == MODIFY && at.is_none() {
                return None;
            }
            let i = at.unwrap_or_else(|| {
                list.push(Icon { hwnd: r.hwnd, uid: r.uid, guid: if by_guid { r.guid } else { 0 }, tip: String::new(), image: None, hidden: false, callback: 0, version: 0 });
                list.len() - 1
            });
            let before = list[i].clone();
            let o = &mut list[i];
            // A program that names its icon by GUID may leave its window out of later requests.
            // Keep the one we know, or the icon is taken for dead and removed.
            if r.hwnd != 0 {
                (o.hwnd, o.uid) = (r.hwnd, r.uid);
            }
            if r.flags & NIF_MESSAGE.0 != 0 {
                o.callback = r.callback;
            }
            if r.flags & NIF_TIP.0 != 0 {
                o.tip = r.tip.clone();
            }
            if r.flags & NIF_ICON.0 != 0 {
                if let Some(p) = image(r.hicon) {
                    if o.image.as_deref() != Some(&p) {
                        o.image = Some(p.into());
                    }
                }
            }
            if r.flags & NIF_STATE.0 != 0 && r.mask & NIS_HIDDEN.0 != 0 {
                o.hidden = r.state & NIS_HIDDEN.0 != 0;
            }
            Some(before != list[i] || at.is_none())
        }
        _ => Some(false),
    }
}

struct Host {
    icons: Vec<Icon>,
    explorer_keys: HashSet<(isize, u32)>,
    post: Post<Event>,
}
thread_local!(static HOST: RefCell<Option<Host>> = const { RefCell::new(None) });
static WINDOW: AtomicIsize = AtomicIsize::new(0);

struct ProcMem {
    proc: HANDLE,
    ptr: *mut core::ffi::c_void,
}
impl Drop for ProcMem {
    fn drop(&mut self) {
        unsafe {
            if !self.ptr.is_null() {
                let _ = VirtualFreeEx(self.proc, self.ptr, 0, MEM_RELEASE);
            }
            let _ = CloseHandle(self.proc);
        }
    }
}

fn explorer() -> Option<HWND> {
    crate::taskbar::explorer_bars().into_iter().next()
}

fn explorer_toolbars() -> Vec<HWND> {
    let mut out = vec![];
    unsafe {
        if let Some(shell) = explorer() {
            if let Ok(notify) = FindWindowExW(Some(shell), None, w!("TrayNotifyWnd"), None) {
                if let Ok(pager) = FindWindowExW(Some(notify), None, w!("SysPager"), None) {
                    if let Ok(tb) = FindWindowExW(Some(pager), None, w!("ToolbarWindow32"), None) {
                        out.push(tb);
                    }
                }
                if let Ok(tb) = FindWindowExW(Some(notify), None, w!("ToolbarWindow32"), None) {
                    if !out.contains(&tb) {
                        out.push(tb);
                    }
                }
            }
        }
        if let Ok(overflow) = FindWindowW(w!("NotifyIconOverflowWindow"), None) {
            if let Ok(tb) = FindWindowExW(Some(overflow), None, w!("ToolbarWindow32"), None) {
                out.push(tb);
            }
        }
    }
    out
}

fn is_windows_tray_owner(owner: isize) -> bool {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd(owner), Some(&mut pid)) };
    let is_explorer = crate::util::process_path(pid).is_some_and(|p| p.to_lowercase().ends_with("\\explorer.exe"));
    if !is_explorer {
        return false;
    }
    let mut cls = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd(owner), &mut cls) } as usize;
    let name = String::from_utf16_lossy(&cls[..len]);
    matches!(name.as_str(), "SystemTray_Main" | "Shell_TrayWnd" | "TrayNotifyWnd")
}

fn read_toolbar(tb: HWND) -> Vec<Icon> {
    let mut out = vec![];
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(tb, Some(&mut pid));
        if pid == 0 {
            return out;
        }
        let Ok(proc) = OpenProcess(PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE, false, pid) else {
            return out;
        };
        let ptr = VirtualAllocEx(proc, None, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        if ptr.is_null() {
            let _ = CloseHandle(proc);
            return out;
        }
        let guard = ProcMem { proc, ptr };
        let count = (SendMessageW(tb, TB_BUTTONCOUNT, Some(WPARAM(0)), Some(LPARAM(0))).0.max(0) as usize).min(256);
        let text_buf = (guard.ptr as usize + 512) as *mut core::ffi::c_void;

        for idx in 0..count {
            if SendMessageW(tb, TB_GETBUTTON, Some(WPARAM(idx)), Some(LPARAM(guard.ptr as isize))).0 == 0 {
                continue;
            }
            let mut btn = [0u8; 32];
            if ReadProcessMemory(guard.proc, guard.ptr, btn.as_mut_ptr() as _, btn.len(), None).is_err() {
                continue;
            }
            let id_cmd = i32::from_le_bytes(btn[4..8].try_into().unwrap());
            let fs_state = btn[8];
            let dw_data = usize::from_le_bytes(btn[16..24].try_into().unwrap());
            let i_string = isize::from_le_bytes(btn[24..32].try_into().unwrap());
            if dw_data == 0 {
                continue;
            }
            let mut td = [0u8; 32];
            if ReadProcessMemory(guard.proc, dw_data as *const _, td.as_mut_ptr() as _, td.len(), None).is_err() {
                continue;
            }
            let owner = isize::from_le_bytes(td[0..8].try_into().unwrap());
            let uid = u32::from_le_bytes(td[8..12].try_into().unwrap());
            let callback = u32::from_le_bytes(td[12..16].try_into().unwrap());
            let hicon = isize::from_le_bytes(td[24..32].try_into().unwrap());
            if owner == 0 || !IsWindow(Some(hwnd(owner))).as_bool() {
                continue;
            }
            let mut tip = String::new();
            let tlen = SendMessageW(tb, TB_GETBUTTONTEXTW, Some(WPARAM(id_cmd as usize)), Some(LPARAM(text_buf as isize))).0;
            if tlen > 0 && (tlen as usize) < 512 {
                let mut wbuf = vec![0u16; tlen as usize + 1];
                if ReadProcessMemory(guard.proc, text_buf, wbuf.as_mut_ptr() as _, wbuf.len() * 2, None).is_ok() {
                    tip = text(&wbuf);
                }
            } else if i_string > 0x10000 {
                let mut wbuf = [0u16; 256];
                if ReadProcessMemory(guard.proc, i_string as *const _, wbuf.as_mut_ptr() as _, wbuf.len() * 2, None).is_ok() {
                    tip = text(&wbuf);
                }
            }
            let img = (hicon != 0).then(|| image::from_hicon(HICON(hicon as _))).flatten().map(std::sync::Arc::new);
            let hidden = (fs_state as u32 & TBSTATE_HIDDEN) != 0;
            let guid = if is_windows_tray_owner(owner) { 0x7820_AE73 } else { 0 };
            out.push(Icon { hwnd: owner, uid, guid, tip, image: img, hidden, callback, version: 0 });
        }
    }
    out
}

fn sync_from_explorer(host: &mut Host) -> bool {
    let mut found: Vec<Icon> = vec![];
    for tb in explorer_toolbars() {
        for ic in read_toolbar(tb) {
            if let Some(prev) = found.iter_mut().find(|x| x.hwnd == ic.hwnd && x.uid == ic.uid) {
                prev.hidden &= ic.hidden;
                if prev.tip.is_empty() && !ic.tip.is_empty() {
                    prev.tip = ic.tip;
                }
                if prev.image.is_none() && ic.image.is_some() {
                    prev.image = ic.image;
                }
                if prev.callback == 0 && ic.callback != 0 {
                    prev.callback = ic.callback;
                }
            } else {
                found.push(ic);
            }
        }
    }
    if found.is_empty() {
        return false;
    }
    let before = host.icons.clone();
    let live_keys: HashSet<(isize, u32)> = found.iter().map(|i| (i.hwnd, i.uid)).collect();
    // Drop icons that were synced from Explorer and have since exited/been removed from Explorer.
    host.icons.retain(|i| {
        let k = (i.hwnd, i.uid);
        !host.explorer_keys.contains(&k) || live_keys.contains(&k)
    });
    host.explorer_keys = live_keys;

    for ic in found {
        if let Some(o) = host.icons.iter_mut().find(|x| x.hwnd == ic.hwnd && x.uid == ic.uid) {
            if o.callback == 0 && ic.callback != 0 {
                o.callback = ic.callback;
            }
            if !ic.tip.is_empty() && o.tip != ic.tip {
                o.tip = ic.tip;
            }
            if o.image.is_none() {
                o.image = ic.image;
            }
            o.hidden = ic.hidden;
        } else if ic.image.is_some() {
            host.icons.push(ic);
        }
    }
    host.icons != before
}
fn forward(m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(h) = explorer() else { return LRESULT(0) };
    let mut out = 0usize;
    unsafe {
        SendMessageTimeoutW(h, m, w, l, SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG, 1500, Some(&mut out));
    }
    LRESULT(out as isize)
}

const RAISE: usize = 1;

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_COPYDATA => {
                let c = &*(l.0 as *const COPYDATASTRUCT);
                let through = forward(m, w, l);
                if c.dwData != 1 || c.lpData.is_null() {
                    return through;
                }
                let bytes = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
                let Some(r) = parse(bytes) else { return through };
                let mut ok = through;
                let mut events = vec![];
                HOST.with_borrow_mut(|host| {
                    let Some(host) = host else { return };
                    match apply(&mut host.icons, &r, |i| image::from_hicon(HICON(i as _))) {
                        Some(changed) => {
                            ok = LRESULT(1);
                            if changed {
                                events.push((host.post.clone(), Event::Icons(host.icons.clone())));
                            }
                        }
                        None => ok = LRESULT(0),
                    }
                    if r.what <= MODIFY && r.flags & NIF_INFO.0 != 0 && !r.info.is_empty() {
                        events.push((host.post.clone(), Event::Balloon { hwnd: r.hwnd, title: r.title.clone(), body: r.info.clone() }));
                    }
                });
                for (p, e) in events {
                    p(e);
                }
                ok
            }
            WM_TIMER => {
                // Explorer raises its own window now and then; whoever is in front gets the icons.
                if FindWindowW(w!("Shell_TrayWnd"), None).is_ok_and(|f| f != h) {
                    let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
                let changed = HOST.with_borrow_mut(|host| {
                    let host = host.as_mut()?;
                    let n = host.icons.len();
                    host.icons.retain(|i| IsWindow(Some(hwnd(i.hwnd))).as_bool());
                    let pruned = n != host.icons.len();
                    let synced = sync_from_explorer(host);
                    (pruned || synced).then(|| (host.post.clone(), host.icons.clone()))
                });
                if let Some((p, i)) = changed {
                    p(Event::Icons(i));
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            // Everything else that programs ask of the taskbar goes to the real one.
            _ if m >= WM_USER => forward(m, w, l),
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

/// Start collecting icons. Programs are asked to send theirs again.
pub fn start(post: Post<Event>) {
    if WINDOW.load(Relaxed) != 0 {
        return;
    }
    crate::util::thread("tray", move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(hi) = GetModuleHandleW(None) else { return };
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi.into(), lpszClassName: w!("Shell_TrayWnd"), ..Default::default() };
        RegisterClassW(&wc);
        HOST.set(Some(Host { icons: vec![], explorer_keys: HashSet::new(), post }));
        let Ok(h) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("Shell_TrayWnd"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(hi.into()), None) else { return };
        // Programs look for the notification area inside.
        let _ = CreateWindowExW(Default::default(), w!("Static"), None, WS_CHILD, 0, 0, 0, 0, Some(h), None, Some(hi.into()), None);
        // Programs running as administrator are allowed to talk to us, and so are the ones below.
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        WINDOW.store(id(h), Relaxed);
        SetTimer(Some(h), RAISE, 1000, None);
        let initial = HOST.with_borrow_mut(|host| {
            let host = host.as_mut()?;
            sync_from_explorer(host).then(|| (host.post.clone(), host.icons.clone()))
        });
        if let Some((p, i)) = initial {
            p(Event::Icons(i));
        }
        let _ = SendNotifyMessageW(HWND_BROADCAST, RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        WINDOW.store(0, Relaxed);
        let _ = UnregisterClassW(w!("Shell_TrayWnd"), Some(hi.into()));
    });
}
pub fn stop() {
    let h = WINDOW.load(Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        for _ in 0..100 {
            if WINDOW.load(Relaxed) == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Left,
    /// The second click; the first was already sent.
    Double,
    Right,
    Middle,
}

/// Tell the icon's owner it was clicked at a point on screen.
pub fn click(i: &Icon, c: Click, x: i32, y: i32) {
    unsafe {
        if i.callback == 0 || !IsWindow(Some(hwnd(i.hwnd))).as_bool() {
            return;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd(i.hwnd), Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let modern = i.version >= 4;
        let send = |msg: u32| {
            let (w, l) = if modern { (((y as u16 as usize) << 16) | x as u16 as usize, ((i.uid << 16) | msg) as isize) } else { (i.uid as usize, msg as isize) };
            let _ = SendNotifyMessageW(hwnd(i.hwnd), i.callback, WPARAM(w), LPARAM(l));
        };
        send(WM_MOUSEMOVE);
        match c {
            Click::Left => {
                send(WM_LBUTTONDOWN);
                send(WM_LBUTTONUP);
                if i.version >= 3 {
                    send(NIN_SELECT);
                }
            }
            Click::Double => {
                send(WM_LBUTTONDBLCLK);
                send(WM_LBUTTONUP);
            }
            Click::Right => {
                send(WM_RBUTTONDOWN);
                send(WM_RBUTTONUP);
                if i.version >= 3 {
                    send(WM_CONTEXTMENU);
                }
            }
            Click::Middle => {
                send(WM_MBUTTONDOWN);
                send(WM_MBUTTONUP);
            }
        }
    }
}
pub fn owner_pid(i: &Icon) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd(i.hwnd), Some(&mut pid)) };
    pid
}
pub fn double_click_time() -> std::time::Duration {
    std::time::Duration::from_millis(unsafe { GetDoubleClickTime() } as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wire(what: u32, uid: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut b = vec![0u8; 8 + 956];
        let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, 0x3475_3423);
        put(4, what);
        put(8 + 4, 0xFFFF_FF00);
        put(8 + 8, uid);
        put(8 + 12, flags);
        put(8 + 16, 1234);
        for (i, u) in tip.encode_utf16().enumerate() {
            b[8 + 24 + i * 2..][..2].copy_from_slice(&u.to_le_bytes());
        }
        b
    }
    #[test]
    fn life_of_an_icon() {
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, b: Vec<u8>| apply(l, &parse(&b).unwrap(), |_| None);
        assert_eq!(go(&mut l, wire(MODIFY, 7, 5, "x")), None, "changing an unknown icon fails");
        assert_eq!(go(&mut l, wire(ADD, 7, 5, "Zażółć")), Some(true));
        assert_eq!((l[0].tip.as_str(), l[0].hwnd, l[0].callback), ("Zażółć", -256, 1234));
        assert_eq!(go(&mut l, wire(MODIFY, 7, 4, "Zażółć")), Some(false), "same tip, nothing to redraw");
        assert_eq!(go(&mut l, wire(DELETE, 7, 0, "")), Some(true));
        assert!(l.is_empty());
    }
    /// As Proton VPN does it: the window comes with the icon and is left out afterwards.
    #[test]
    fn an_icon_named_by_guid_keeps_its_window() {
        let named = |what: u32, window: u32, state: u32| {
            let mut b = wire(what, 0, NIF_GUID.0 | NIF_STATE.0, "");
            let mut put = |at: usize, v: u32| b[8 + at..][..4].copy_from_slice(&v.to_le_bytes());
            put(4, window);
            put(280, state);
            put(284, NIS_HIDDEN.0);
            put(936, 0x5048_7227);
            b
        };
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, b: Vec<u8>| apply(l, &parse(&b).unwrap(), |_| None);
        assert_eq!(go(&mut l, named(ADD, 67296, NIS_HIDDEN.0)), Some(true));
        assert_eq!(go(&mut l, named(MODIFY, 0, 0)), Some(true), "it comes out of hiding");
        assert_eq!((l.len(), l[0].hwnd, l[0].hidden), (1, 67296, false));
    }
    #[test]
    fn rubbish_is_refused() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[1; 40]), None);
        assert!(parse(&wire(ADD, 1, 0, "a")[..40]).is_some_and(|r| r.tip.is_empty()));
    }
}
