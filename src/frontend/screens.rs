// 全画面出力で使うモニター一覧（Windows の API で取る）
//
// 並び順は winit の available_monitors() と同じ（どちらも EnumDisplayMonitors の順）なので、
// ここでの番号をそのまま egui の ViewportBuilder::with_monitor(番号) に渡せる。

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub index: usize,  // with_monitor に渡す番号（0 始まり）
    pub width: i32,    // 解像度（ピクセル）
    pub height: i32,
    pub primary: bool, // Windows のメインディスプレイか
    pub current: bool, // 操作画面（メインウィンドウ）が乗っているモニターか
}

impl Screen {
    // 「モニター 1 (1920x1080)」
    pub fn label(&self) -> String {
        format!("モニター {} ({}x{})", self.index + 1, self.width, self.height)
    }
}

// 今つながっているモニターの一覧。main_hwnd は操作画面（メインウィンドウ）のハンドル（分からなければ 0）
#[cfg(windows)]
pub fn list(main_hwnd: isize) -> Vec<Screen> {
    use windows_sys::Win32::Foundation::{LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MonitorFromWindow,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
    use windows_sys::core::BOOL;

    unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let monitors = unsafe { &mut *(data as *mut Vec<HMONITOR>) };
        monitors.push(m);
        1 // 続ける
    }

    let mut handles: Vec<HMONITOR> = Vec::new();
    let current = if main_hwnd != 0 {
        unsafe { MonitorFromWindow(main_hwnd as _, MONITOR_DEFAULTTONEAREST) }
    } else {
        std::ptr::null_mut()
    };
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            &mut handles as *mut Vec<HMONITOR> as LPARAM,
        );
    }
    handles
        .into_iter()
        .enumerate()
        .map(|(index, m)| {
            let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
            info.cbSize = size_of::<MONITORINFO>() as u32;
            unsafe { GetMonitorInfoW(m, &mut info) };
            let r = info.rcMonitor;
            Screen {
                index,
                width: r.right - r.left,
                height: r.bottom - r.top,
                primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
                current: !current.is_null() && m == current,
            }
        })
        .collect()
}

#[cfg(not(windows))]
pub fn list(_main_hwnd: isize) -> Vec<Screen> {
    Vec::new() // TODO: Windows 以外
}

// メインウィンドウのハンドル（Windows の HWND を数値で）。取れなければ 0
pub fn window_handle_of(w: &impl raw_window_handle::HasWindowHandle) -> isize {
    match w.window_handle().map(|h| h.as_raw()) {
        #[cfg(windows)]
        Ok(raw_window_handle::RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

#[cfg(all(test, windows))]
mod tests {
    // 少なくとも1枚は見つかり、解像度が入っている（ウィンドウ無しなので current は全部 false）
    #[test]
    fn lists_monitors() {
        let screens = super::list(0);
        assert!(!screens.is_empty());
        assert!(screens.iter().all(|s| s.width > 0 && s.height > 0 && !s.current));
        assert_eq!(screens.iter().filter(|s| s.primary).count(), 1);
        assert_eq!(screens[0].label(), format!("モニター 1 ({}x{})", screens[0].width, screens[0].height));
    }
}
