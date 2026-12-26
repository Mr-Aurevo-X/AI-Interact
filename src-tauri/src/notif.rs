//! Permission of the app's own windows to show desktop notifications (setting `notifyOnWait`, off by default).
//! WebView2 refuses the page's request without asking and stores the refusal, so the answer is given here,
//! for the app origin only. This also lifts a refusal that an earlier version left in the profile.
//!
//! WebView2 signs a notification with the page address ("tauri.localhost"). It is shown through the tray icon
//! instead, so Windows signs it with the program name; if that fails, WebView2 shows it as before.

/// Lets the app page show notifications; called for every page load, the first moment the address is known
/// for sure. The setting still decides whether any is sent.
#[cfg(all(windows, not(test)))]
pub fn allow<R: tauri::Runtime>(page: &tauri::Webview<R>, url: &tauri::Url) {
    let Some(origin) = origin_of(url) else { return };
    let (app, label) = (tauri::Manager::app_handle(page).clone(), page.label().to_string());
    let done = page.with_webview(move |view| {
        let controller = view.controller();
        for r in unsafe { [set_allowed(&controller, &origin), sign_as_app(&controller, app, label)] } {
            if let Err(e) = r {
                crate::live::log(&format!("notifications: {e}"));
            }
        }
    });
    if let Err(e) = done {
        crate::live::log(&format!("notifications: {e}"));
    }
}

#[cfg(all(not(windows), not(test)))]
pub fn allow<R: tauri::Runtime>(_page: &tauri::Webview<R>, _url: &tauri::Url) {}

/// The origin to allow: the app page, never another site.
#[cfg(any(windows, test))]
fn origin_of(url: &tauri::Url) -> Option<String> {
    let page = matches!(url.scheme(), "http" | "https") && crate::nav::is_app_url(url, None);
    page.then(|| url.origin().ascii_serialization())
}

#[cfg(all(windows, not(test)))]
unsafe fn set_allowed(
    controller: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller,
    origin: &str,
) -> windows_core::Result<()> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Profile4, ICoreWebView2_13, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    };
    use windows_core::Interface;
    let profile = controller.CoreWebView2()?.cast::<ICoreWebView2_13>()?.Profile()?.cast::<ICoreWebView2Profile4>()?;
    let done = webview2_com::SetPermissionStateCompletedHandler::create(Box::new(|r| {
        if let Err(e) = r {
            crate::live::log(&format!("notifications: {e}"));
        }
        Ok(())
    }));
    let origin = windows_core::HSTRING::from(origin);
    profile.SetPermissionState(COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, &origin, COREWEBVIEW2_PERMISSION_STATE_ALLOW, &done)
}

/// Takes over the notifications of the page. Called again on a reload: the previous handler is replaced,
/// otherwise each reload would add one more copy of every notification.
#[cfg(all(windows, not(test)))]
unsafe fn sign_as_app<R: tauri::Runtime>(
    controller: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller,
    app: tauri::AppHandle<R>,
    label: String,
) -> windows_core::Result<()> {
    use std::{collections::HashMap, sync::Mutex};
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_24;
    use windows_core::{Interface, BOOL, PWSTR};
    static HANDLERS: Mutex<Option<HashMap<String, i64>>> = Mutex::new(None);

    let core = controller.CoreWebView2()?.cast::<ICoreWebView2_24>()?;
    let handler = webview2_com::NotificationReceivedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let n = args.Notification()?;
        let (mut title, mut body, mut silent) = (PWSTR::null(), PWSTR::null(), BOOL::default());
        n.Title(&mut title)?;
        let title = webview2_com::take_pwstr(title);
        n.Body(&mut body)?;
        let body = webview2_com::take_pwstr(body);
        n.IsSilent(&mut silent)?;
        if show_from_tray(&app, title, body, silent.as_bool()) {
            args.SetHandled(true)?;
            n.ReportShown()?;
        } else {
            crate::live::log("notifications: the tray icon was refused, shown by the window instead");
        }
        Ok(())
    }));
    let mut handlers = HANDLERS.lock().unwrap_or_else(|e| e.into_inner());
    let handlers = handlers.get_or_insert_with(HashMap::new);
    if let Some(old) = handlers.remove(&label) {
        let _ = core.remove_NotificationReceived(old);
    }
    let mut token = 0;
    core.add_NotificationReceived(&handler, &mut token)?;
    handlers.insert(label, token);
    Ok(())
}

/// Shows a notification from the app's tray icon. False when Windows refuses it.
#[cfg(all(windows, not(test)))]
fn show_from_tray<R: tauri::Runtime>(app: &tauri::AppHandle<R>, title: String, body: String, silent: bool) -> bool {
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_INFO, NIIF_NOSOUND, NIIF_RESPECT_QUIET_TIME, NIM_MODIFY, NOTIFYICONDATAW,
    };
    // The tray-icon crate keeps the number of the icon to itself: a small counter of the process. The window
    // belongs to that icon alone, so the one number Windows accepts for it is the right one.
    const NUMBERS: std::ops::RangeInclusive<u32> = 1..=16;
    let Some(tray) = app.tray_by_id(crate::tray::TRAY_ID) else { return false };
    tray.with_inner_tray_icon(move |icon| {
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = icon.window_handle();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_RESPECT_QUIET_TIME | if silent { NIIF_NOSOUND } else { 0 };
        data.szInfoTitle = fixed(&title);
        // Windows shows nothing at all when the text is empty.
        data.szInfo = fixed(if body.is_empty() { &title } else { &body });
        NUMBERS.into_iter().any(|n| {
            data.uID = n;
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) != 0 }
        })
    })
    .unwrap_or_else(|e| {
        crate::live::log(&format!("notifications: {e}"));
        false
    })
}

/// Text as a fixed, zero-ended UTF-16 field: cut between two characters, with "…", when it is too long.
#[cfg(any(windows, test))]
fn fixed<const N: usize>(text: &str) -> [u16; N] {
    let mut out = [0u16; N];
    let whole = text.encode_utf16().count() < N;
    let room = if whole { N - 1 } else { N - 2 };
    let (mut at, mut buf) = (0, [0u16; 2]);
    for c in text.chars() {
        let units = c.encode_utf16(&mut buf);
        if at + units.len() > room {
            break;
        }
        out[at..at + units.len()].copy_from_slice(units);
        at += units.len();
    }
    if !whole {
        out[at] = '…' as u16;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{fixed, origin_of};

    #[test]
    fn long_texts_are_cut_between_characters_and_always_end_with_zero() {
        let read = |f: &[u16]| String::from_utf16(&f[..f.iter().position(|&u| u == 0).expect("zero-ended")]).unwrap();
        assert_eq!(read(&fixed::<8>("été")), "été");
        assert_eq!(read(&fixed::<8>("1234567")), "1234567");
        assert_eq!(read(&fixed::<8>("12345678")), "123456…");
        assert_eq!(read(&fixed::<8>("12345🦀🦀")), "12345…");
        assert_eq!(read(&fixed::<8>("")), "");
    }

    #[test]
    fn only_the_app_page_gets_the_permission() {
        let of = |s: &str| origin_of(&s.parse().unwrap());
        assert_eq!(of("http://tauri.localhost/index.html").as_deref(), Some("http://tauri.localhost"));
        assert_eq!(of("https://tauri.localhost/").as_deref(), Some("https://tauri.localhost"));
        for other in ["about:blank", "https://evil.example/", "http://tauri.localhost.evil.example/", "http://127.0.0.1:3646/"] {
            assert_eq!(of(other), None, "{other}");
        }
    }
}
