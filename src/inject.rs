//! Smart Windows text delivery:
//! - Inspects the active foreground window (process name, class name, UIPI elevation).
//! - For terminals (Windows Terminal, PowerShell, cmd, Conhost, Mintty, Alacritty, WezTerm, etc.),
//!   elevated/admin apps, or desktop/shell surfaces where direct typing is unsafe or blocked,
//!   copies the text cleanly to the Windows clipboard so the user can paste it (`Ctrl+V`).
//! - For regular desktop & web applications (browsers, editors, chat apps, Office, Electron, Win32),
//!   waits briefly for hotkey modifiers to release and injects Unicode text via `SendInput`
//!   (`KEYEVENTF_UNICODE`), automatically falling back to the clipboard if Windows blocks input.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeliveryOutcome {
    /// Typed directly into the active application.
    Inserted { app_name: Option<String> },
    /// Copied to the system clipboard for safe manual pasting.
    CopiedToClipboard { reason: String },
    /// Delivery failed completely.
    Failed(String),
}

impl DeliveryOutcome {
    pub fn hud_toast(&self) -> &'static str {
        match self {
            Self::Inserted { .. } => "Inserted",
            Self::CopiedToClipboard { .. } => "Copied to clipboard",
            Self::Failed(_) => "Could not insert text",
        }
    }
}

/// Delivers transcribed text to the active window or copies it to the clipboard.
pub fn deliver_text(text: &str) -> DeliveryOutcome {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return DeliveryOutcome::Inserted { app_name: None };
    }

    #[cfg(target_os = "windows")]
    {
        win32::deliver_windows(trimmed)
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = trimmed;
        DeliveryOutcome::CopiedToClipboard {
            reason: "Windows direct typing unavailable on this OS".into(),
        }
    }
}

/// Writes `text` directly to the OS clipboard.
#[allow(dead_code)]
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        win32::set_clipboard_text(text)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = text;
        Err("Clipboard helper is Windows-only".into())
    }
}

/// Checks whether a Windows process executable name or window class represents a terminal emulator
/// or console window where pasting via clipboard is preferred over raw synthetic keystrokes.
pub fn is_terminal_target(process_name: Option<&str>, class_name: Option<&str>) -> bool {
    if let Some(cls) = class_name {
        let lower = cls.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "consolewindowclass"
                | "cascadia_hosting_window_class"
                | "mintty"
                | "virtualconsoleclass"
                | "putty"
                | "puttyconfigbox"
                | "kitty"
        ) {
            return true;
        }
    }

    if let Some(proc) = process_name {
        let lower = proc.to_ascii_lowercase();
        let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
        if matches!(
            stem,
            "windowsterminal"
                | "wt"
                | "conhost"
                | "openconsole"
                | "cmd"
                | "powershell"
                | "pwsh"
                | "mintty"
                | "alacritty"
                | "wezterm"
                | "wezterm-gui"
                | "kitty"
                | "hyper"
                | "tabby"
                | "conemu"
                | "conemu64"
                | "conemuc"
                | "conemuc64"
                | "cmder"
                | "putty"
                | "mobaxterm"
                | "teraterm"
                | "ttermpro"
                | "rio"
                | "warp"
        ) {
            return true;
        }
    }

    false
}

/// Checks whether the foreground window is the Windows desktop, taskbar, or lock screen.
pub fn is_non_editable_shell_class(class_name: Option<&str>) -> bool {
    let Some(cls) = class_name else {
        return false;
    };
    matches!(
        cls.to_ascii_lowercase().as_str(),
        "progman"
            | "workerw"
            | "shell_traywnd"
            | "shell_secondarytraywnd"
            | "notifyiconoverflowwindow"
            | "windows.ui.core.corewindow" // start menu / action center when not an editor
    )
}

#[cfg(target_os = "windows")]
mod win32 {
    use super::{is_non_editable_shell_class, is_terminal_target, DeliveryOutcome};
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::Path;
    use std::ptr;
    use std::thread;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HWND};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
        KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VK_CONTROL, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN,
        VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId,
    };

    const CF_UNICODETEXT: u32 = 13;

    pub fn deliver_windows(text: &str) -> DeliveryOutcome {
        // Wait briefly for any trigger modifiers (Ctrl/Alt/Shift/Win) to be released so
        // synthetic Unicode input isn't swallowed as a shortcut chord.
        wait_for_modifiers_release(Duration::from_millis(220));

        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_null() {
            return fallback_clipboard(text, "No active window");
        }

        let class_name = window_class_name(hwnd);
        let mut pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }

        // If our own Dictate settings window is focused, copy to clipboard so the user can paste
        // wherever they want rather than typing into the non-editable settings surface.
        if pid == std::process::id() {
            return fallback_clipboard(text, "Dictate window focused");
        }

        let process_name = process_exe_name(pid);

        if is_terminal_target(process_name.as_deref(), class_name.as_deref()) {
            let label = process_name
                .as_deref()
                .map(friendly_app_name)
                .unwrap_or_else(|| "Terminal".into());
            return fallback_clipboard(text, &format!("Terminal ({label})"));
        }

        if is_non_editable_shell_class(class_name.as_deref()) {
            return fallback_clipboard(text, "Desktop active");
        }

        if is_target_elevated_above_us(pid) {
            return fallback_clipboard(text, "Admin window (Ctrl+V to paste)");
        }

        // Attempt direct Unicode text injection via SendInput.
        match send_unicode_text(text) {
            Ok(()) => DeliveryOutcome::Inserted {
                app_name: process_name.as_deref().map(friendly_app_name),
            },
            Err(reason) => fallback_clipboard(text, &reason),
        }
    }

    fn fallback_clipboard(text: &str, reason: &str) -> DeliveryOutcome {
        match set_clipboard_text(text) {
            Ok(()) => DeliveryOutcome::CopiedToClipboard {
                reason: reason.to_string(),
            },
            Err(err) => DeliveryOutcome::Failed(err),
        }
    }

    fn friendly_app_name(exe: &str) -> String {
        let stem = exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(exe);
        let mut chars = stem.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            None => exe.to_string(),
        }
    }

    fn wait_for_modifiers_release(timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let mods = [
            VK_CONTROL as i32,
            VK_MENU as i32,
            VK_SHIFT as i32,
            VK_LWIN as i32,
            VK_RWIN as i32,
        ];
        while Instant::now() < deadline {
            let any_down = mods
                .iter()
                .any(|&vk| unsafe { (GetAsyncKeyState(vk) as u16) & 0x8000 != 0 });
            if !any_down {
                break;
            }
            thread::sleep(Duration::from_millis(12));
        }
        // Small settle pause after key release before sending Unicode events.
        thread::sleep(Duration::from_millis(18));
    }

    fn window_class_name(hwnd: HWND) -> Option<String> {
        let mut buf = [0u16; 256];
        let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 {
            return None;
        }
        Some(OsString::from_wide(&buf[..len as usize]).to_string_lossy().into_owned())
    }

    fn process_exe_name(pid: u32) -> Option<String> {
        if pid == 0 {
            return None;
        }
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(handle);
            if ok == 0 || len == 0 {
                return None;
            }
            let full = OsString::from_wide(&buf[..len as usize]).to_string_lossy().into_owned();
            Path::new(&full)
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
        }
    }

    fn is_process_elevated(handle: HANDLE) -> Option<bool> {
        unsafe {
            let mut token: HANDLE = ptr::null_mut();
            if OpenProcessToken(handle, TOKEN_QUERY, &mut token) == 0 {
                return None;
            }
            let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
            let mut ret_len = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                (&mut elevation as *mut TOKEN_ELEVATION).cast(),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut ret_len,
            );
            CloseHandle(token);
            if ok == 0 {
                None
            } else {
                Some(elevation.TokenIsElevated != 0)
            }
        }
    }

    fn is_target_elevated_above_us(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        unsafe {
            let self_elevated = is_process_elevated(GetCurrentProcess()).unwrap_or(false);
            if self_elevated {
                return false;
            }
            let target = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if target.is_null() {
                // Access denied on PROCESS_QUERY_LIMITED_INFORMATION typically means a protected
                // or elevated process that UIPI will also block SendInput from reaching.
                return true;
            }
            let elevated = is_process_elevated(target).unwrap_or(false);
            CloseHandle(target);
            elevated
        }
    }

    fn send_unicode_text(text: &str) -> Result<(), String> {
        let mut inputs: Vec<INPUT> = Vec::with_capacity(text.len() * 2);

        for ch in text.chars() {
            if ch == '\r' {
                continue;
            }
            if ch == '\n' {
                inputs.push(vk_input(VK_RETURN, 0));
                inputs.push(vk_input(VK_RETURN, KEYEVENTF_KEYUP));
                continue;
            }
            let mut utf16 = [0u16; 2];
            for &mut unit in ch.encode_utf16(&mut utf16) {
                inputs.push(unicode_input(unit, KEYEVENTF_UNICODE));
                inputs.push(unicode_input(unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
        }

        if inputs.is_empty() {
            return Ok(());
        }

        // Send in modest batches so Electron/Chromium/WPF input queues never drop events.
        const CHUNK_EVENTS: usize = 64;
        let input_size = std::mem::size_of::<INPUT>() as i32;
        for chunk in inputs.chunks(CHUNK_EVENTS) {
            let sent = unsafe { SendInput(chunk.len() as u32, chunk.as_ptr(), input_size) };
            if sent as usize != chunk.len() {
                return Err("App blocked direct typing".into());
            }
            if inputs.len() > CHUNK_EVENTS {
                thread::sleep(Duration::from_millis(3));
            }
        }

        Ok(())
    }

    fn unicode_input(unit: u16, flags: u32) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: unit,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn vk_input(vk: u16, flags: u32) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    pub fn set_clipboard_text(text: &str) -> Result<(), String> {
        let mut utf16: Vec<u16> = text.encode_utf16().collect();
        utf16.push(0);
        let byte_len = utf16.len() * std::mem::size_of::<u16>();

        // Retry OpenClipboard briefly in case another app (e.g. clipboard manager) holds the lock.
        let mut opened = false;
        for _ in 0..10 {
            if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
                opened = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        if !opened {
            return Err("Clipboard is busy".into());
        }

        let result = unsafe {
            EmptyClipboard();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            if hmem.is_null() {
                Err("GlobalAlloc failed".into())
            } else {
                let dst = GlobalLock(hmem) as *mut u16;
                if dst.is_null() {
                    GlobalFree(hmem);
                    Err("GlobalLock failed".into())
                } else {
                    ptr::copy_nonoverlapping(utf16.as_ptr(), dst, utf16.len());
                    GlobalUnlock(hmem);
                    if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
                        GlobalFree(hmem);
                        Err("SetClipboardData failed".into())
                    } else {
                        Ok(())
                    }
                }
            }
        };

        unsafe {
            CloseClipboard();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_windows_terminals() {
        assert!(is_terminal_target(Some("WindowsTerminal.exe"), None));
        assert!(is_terminal_target(Some("pwsh.exe"), None));
        assert!(is_terminal_target(Some("cmd.exe"), None));
        assert!(is_terminal_target(Some("alacritty.exe"), None));
        assert!(is_terminal_target(Some("wezterm-gui.exe"), None));
        assert!(is_terminal_target(None, Some("ConsoleWindowClass")));
        assert!(is_terminal_target(None, Some("CASCADIA_HOSTING_WINDOW_CLASS")));

        assert!(!is_terminal_target(Some("chrome.exe"), Some("Chrome_WidgetWin_1")));
        assert!(!is_terminal_target(Some("Code.exe"), Some("Chrome_WidgetWin_1")));
        assert!(!is_terminal_target(Some("notepad.exe"), Some("Notepad")));
    }
}
