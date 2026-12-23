//! Other apps on Windows: which window is in front, which field has the
//! cursor (UI Automation), and the keys that go into it.
use super::clipboard;
use crate::voice::field::{Caret, Desk, Element, Front, Lease, Role, Value};
use std::path::Path;
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{E_FAIL, HWND as Handle};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use windows::Win32::System::Variant::VT_BOOL;
use windows::Win32::UI::Accessibility::*;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, GetLastError, HANDLE, HWND,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The whole text of a field, or a sign that it is longer than Togle reads.
const TEXT: i32 = 200_001;
/// Right before the cursor. Longer than the longest dictation.
const BEFORE: i32 = 16_400;
/// An app that takes longer to answer one question has hung.
const PATIENCE: u32 = 2_000;

pub struct Apps {
    automation: Option<IUIAutomation>,
    /// Togle runs as administrator itself, so no window is out of its reach.
    elevated: bool,
}

impl Apps {
    /// Belongs to the thread that makes it.
    pub fn new() -> Self {
        // COM and DPI awareness are set for this thread only. A thread that
        // already has COM keeps it.
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        // Text boxes of other apps need it. Terminals work without.
        let automation: Option<IUIAutomation2> =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok();
        if let Some(automation) = &automation {
            unsafe {
                let _ = automation.SetConnectionTimeout(PATIENCE);
                let _ = automation.SetTransactionTimeout(PATIENCE);
            }
        }
        Self {
            automation: automation.map(Into::into),
            elevated: elevation(unsafe { GetCurrentProcess() }) == Some(true),
        }
    }

    /// Whether a window's program runs above this one: as administrator, or
    /// as someone whose rights may not even be read.
    fn above(&self, process: u32) -> bool {
        if self.elevated {
            return false;
        }
        match Process::open(process) {
            Ok(process) => elevation(process.0) != Some(false),
            Err(error) => error == ERROR_ACCESS_DENIED,
        }
    }
}

/// UI Automation fails without a reason while another thread of this program
/// starts it too, as Togle's own window does for screen readers.
fn patiently<T>(ask: impl Fn() -> windows::core::Result<T>) -> windows::core::Result<T> {
    for _ in 0..4 {
        match ask() {
            Err(error) if error.code() == E_FAIL => std::thread::sleep(Duration::from_millis(15)),
            answer => return answer,
        }
    }
    ask()
}

/// A process handle that is closed again.
struct Process(HANDLE);

impl Process {
    fn open(id: u32) -> Result<Self, u32> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };
        if handle.is_null() {
            return Err(unsafe { GetLastError() });
        }
        Ok(Self(handle))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Whether a process runs as administrator. None when it may not be read.
fn elevation(process: HANDLE) -> Option<bool> {
    let mut token = null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let token = Process(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0;
    let read = unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            (&raw mut elevation).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
    };
    (read != 0).then_some(elevation.TokenIsElevated != 0)
}

/// The program's name without its ending, such as "notepad".
pub fn program(process: u32) -> Option<String> {
    let process = Process::open(process).ok()?;
    let mut path = [0_u16; 1_024];
    let mut length = path.len() as u32;
    let read = unsafe { QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut length) };
    if read == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&path[..length as usize]);
    Some(Path::new(&path).file_stem()?.to_str()?.to_owned())
}

pub fn class(window: HWND) -> String {
    let mut name = [0_u16; 256];
    let length = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or(0)])
}

/// The window in front and its process.
pub fn front() -> Option<(HWND, u32)> {
    let window = unsafe { GetForegroundWindow() };
    let mut process = 0;
    let thread = unsafe { GetWindowThreadProcessId(window, &mut process) };
    (thread != 0).then_some((window, process))
}

impl Desk for Apps {
    fn front(&self) -> Option<Front> {
        let (window, process) = front()?;
        let own = process == unsafe { GetCurrentProcessId() };
        Some(Front {
            window: window as usize,
            class: class(window),
            app: program(process).unwrap_or_default(),
            above: !own && self.above(process),
            own,
        })
    }

    fn focused(&self) -> Option<Box<dyn Element>> {
        let automation = self.automation.as_ref()?;
        let element = patiently(|| unsafe { automation.GetFocusedElement() }).ok()?;
        Some(Box::new(Focused(element)))
    }

    fn modifiers(&self) -> bool {
        [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
            .into_iter()
            .any(down)
    }

    fn type_text(&self, text: &str) -> bool {
        let keys = text
            .encode_utf16()
            .flat_map(|unit| [0, KEYEVENTF_KEYUP].map(|up| key(0, unit, KEYEVENTF_UNICODE | up)));
        send(&keys.collect::<Vec<_>>())
    }

    fn paste(&self) -> bool {
        send(&[
            key(VK_CONTROL, 0, 0),
            key(VK_V, 0, 0),
            key(VK_V, 0, KEYEVENTF_KEYUP),
            key(VK_CONTROL, 0, KEYEVENTF_KEYUP),
        ])
    }

    fn save_clipboard(&self) -> Result<Box<dyn Lease>, String> {
        Ok(Box::new(clipboard::Borrowed::take()?))
    }

    fn copy(&self, text: &str, picture: Option<&Path>) -> bool {
        clipboard::copy(text, picture).is_ok()
    }

    fn clipboard_number(&self) -> u32 {
        clipboard::number()
    }

    fn clipboard_text(&self) -> Option<String> {
        clipboard::text()
    }

    fn takes_paste(&self) -> bool {
        let desktop = |class: &str| {
            matches!(
                class,
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            )
        };
        if front().is_none_or(|(window, _)| desktop(&class(window))) {
            return false;
        }
        let focused = self
            .automation
            .as_ref()
            .and_then(|automation| unsafe { automation.GetFocusedElement() }.ok());
        let Some(focused) = focused else {
            return true;
        };
        let kind = unsafe { focused.CurrentControlType() }.unwrap_or_default();
        let enabled = unsafe { focused.CurrentIsEnabled() }.is_ok_and(|enabled| enabled.as_bool());
        const NOTHING_TO_PASTE: [UIA_CONTROLTYPE_ID; 9] = [
            UIA_ButtonControlTypeId,
            UIA_CheckBoxControlTypeId,
            UIA_HyperlinkControlTypeId,
            UIA_MenuBarControlTypeId,
            UIA_MenuItemControlTypeId,
            UIA_RadioButtonControlTypeId,
            UIA_ScrollBarControlTypeId,
            UIA_SliderControlTypeId,
            UIA_TabItemControlTypeId,
        ];
        enabled && !NOTHING_TO_PASTE.contains(&kind)
    }

    /// Answers other apps meanwhile: the clipboard belongs to a window of
    /// this thread while the words are on it.
    fn wait(&self, time: Duration) {
        let end = Instant::now() + time;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            let left = u32::try_from(left.as_millis()).unwrap_or(1).max(1);
            unsafe {
                MsgWaitForMultipleObjectsEx(0, null_mut(), left, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
            pump();
        }
    }
}

/// Handles what other apps sent to the windows of this thread.
pub fn pump() {
    let mut message = MSG::default();
    unsafe {
        while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

pub fn down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

fn key(code: VIRTUAL_KEY, unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: code,
                wScan: unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// All keys at once, so nothing the person types gets between them.
fn send(keys: &[INPUT]) -> bool {
    let count = u32::try_from(keys.len()).unwrap_or(0);
    let sent = unsafe { SendInput(count, keys.as_ptr(), size_of::<INPUT>() as i32) };
    count > 0 && sent == count
}

struct Focused(IUIAutomationElement);

impl Focused {
    fn values(&self) -> Option<IUIAutomationValuePattern> {
        unsafe { self.0.GetCurrentPatternAs(UIA_ValuePatternId) }.ok()
    }

    fn texts(&self) -> Option<IUIAutomationTextPattern> {
        unsafe { self.0.GetCurrentPatternAs(UIA_TextPatternId) }.ok()
    }

    fn selection(&self) -> windows::core::Result<Option<Caret>> {
        let Some(texts) = self.texts() else {
            return Ok(None);
        };
        // Safety: every call goes through a live COM pointer.
        unsafe {
            let selected = texts.GetSelection()?;
            if selected.Length()? != 1 {
                return Ok(None);
            }
            let chosen = selected.GetElement(0)?;
            let front = texts.DocumentRange()?;
            front.MoveEndpointByRange(
                TextPatternRangeEndpoint_End,
                &chosen,
                TextPatternRangeEndpoint_Start,
            )?;
            let before = chosen.Clone()?;
            before.MoveEndpointByRange(
                TextPatternRangeEndpoint_End,
                &chosen,
                TextPatternRangeEndpoint_Start,
            )?;
            before.MoveEndpointByUnit(
                TextPatternRangeEndpoint_Start,
                TextUnit_Character,
                -BEFORE,
            )?;
            Ok(Some(Caret {
                start: front.GetText(TEXT)?.len(),
                length: chosen.GetText(TEXT)?.len(),
                before: before.GetText(BEFORE)?.to_string(),
            }))
        }
    }
}

impl Element for Focused {
    fn id(&self) -> String {
        let id = unsafe { self.0.GetRuntimeId() }.ok();
        let Some(id) = id.filter(|id| !id.is_null()) else {
            let window = unsafe { self.0.CurrentNativeWindowHandle() }.unwrap_or_default();
            return format!("window {}", window.0 as usize);
        };
        // Safety: the array of 32-bit numbers is this function's own.
        unsafe {
            let first = SafeArrayGetLBound(id, 1).unwrap_or(0);
            let last = SafeArrayGetUBound(id, 1).unwrap_or(-1);
            let count = usize::try_from(last - first + 1).unwrap_or(0);
            let mut data = null_mut();
            let mut name = String::new();
            if count > 0 && SafeArrayAccessData(id, &mut data).is_ok() {
                let parts = std::slice::from_raw_parts(data.cast::<i32>(), count);
                let parts: Vec<_> = parts.iter().map(i32::to_string).collect();
                name = parts.join(",");
                let _ = SafeArrayUnaccessData(id);
            }
            let _ = SafeArrayDestroy(id);
            name
        }
    }

    fn app(&self) -> String {
        let process = unsafe { self.0.CurrentProcessId() }.unwrap_or(0);
        program(process.unsigned_abs()).unwrap_or_default()
    }

    fn class(&self) -> String {
        unsafe { self.0.CurrentClassName() }
            .map(|name| name.to_string())
            .unwrap_or_default()
    }

    fn role(&self) -> Role {
        const CONTROLS: [UIA_CONTROLTYPE_ID; 10] = [
            UIA_ButtonControlTypeId,
            UIA_CheckBoxControlTypeId,
            UIA_HyperlinkControlTypeId,
            UIA_ListItemControlTypeId,
            UIA_MenuItemControlTypeId,
            UIA_RadioButtonControlTypeId,
            UIA_ScrollBarControlTypeId,
            UIA_SliderControlTypeId,
            UIA_TabItemControlTypeId,
            UIA_TreeItemControlTypeId,
        ];
        let kind = unsafe { self.0.CurrentControlType() }.unwrap_or_default();
        if kind == UIA_EditControlTypeId {
            Role::Edit
        } else if kind == UIA_DocumentControlTypeId {
            Role::Document
        } else if CONTROLS.contains(&kind) {
            Role::Control
        } else {
            Role::Other
        }
    }

    fn password(&self) -> bool {
        // A field that does not answer could hold one.
        unsafe { self.0.CurrentIsPassword() }.is_ok_and(|yes| yes.as_bool())
            || unsafe { self.0.CurrentIsPassword() }.is_err()
    }

    fn enabled(&self) -> bool {
        unsafe { self.0.CurrentIsEnabled() }.is_ok_and(|yes| yes.as_bool())
    }

    fn focused(&self) -> bool {
        unsafe { self.0.CurrentHasKeyboardFocus() }.is_ok_and(|yes| yes.as_bool())
    }

    fn value(&self) -> Option<Value> {
        let values = self.values()?;
        Some(Value {
            text: unsafe { values.CurrentValue() }.ok()?.to_string(),
            read_only: unsafe { values.CurrentIsReadOnly() }.is_ok_and(|yes| yes.as_bool()),
        })
    }

    fn text(&self) -> Option<Option<bool>> {
        let whole = unsafe { self.texts()?.DocumentRange() }.ok()?;
        let locked = unsafe { whole.GetAttributeValue(UIA_IsReadOnlyAttributeId) }.ok();
        // Apps answer with something else when they don't know it, or when
        // only parts of the text are locked.
        let locked = locked.filter(|locked| locked.vt() == VT_BOOL);
        Some(locked.map(|locked| unsafe {
            // Safety: the kind says that this part of the union is set.
            locked.Anonymous.Anonymous.Anonymous.boolVal.as_bool()
        }))
    }

    fn words(&self) -> String {
        let whole = self
            .texts()
            .and_then(|texts| unsafe { texts.DocumentRange().ok()?.GetText(TEXT).ok() });
        whole.map(|text| text.to_string()).unwrap_or_default()
    }

    fn caret(&self) -> Option<Caret> {
        self.selection().ok()?
    }

    fn plain_caret(&self) -> Option<Caret> {
        let Handle(window) = unsafe { self.0.CurrentNativeWindowHandle() }.ok()?;
        if window.is_null() {
            return None;
        }
        const EM_GETSEL: u32 = 0x00b0;
        let (mut start, mut end, mut answer) = (0_u32, 0_u32, 0);
        // Windows carries both numbers over from the other app.
        let answered = unsafe {
            SendMessageTimeoutW(
                window,
                EM_GETSEL,
                &raw mut start as usize,
                &raw mut end as isize,
                SMTO_ABORTIFHUNG,
                PATIENCE,
                &mut answer,
            )
        };
        (answered != 0 && end >= start).then(|| Caret {
            start: start as usize,
            length: (end - start) as usize,
            before: String::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use windows_sys::w;

    /// An old Windows text box of this test that nobody sees.
    fn text_box(style: u32, check: impl FnOnce(HWND)) {
        let (send, window) = mpsc::channel();
        let (stop, stopped) = mpsc::channel::<()>();
        let owner = std::thread::spawn(move || unsafe {
            let window = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("EDIT"),
                w!("two boxes"),
                WS_POPUP | style,
                -4_000,
                -4_000,
                200,
                30,
                null_mut(),
                null_mut(),
                null_mut(),
                std::ptr::null(),
            );
            const EM_SETSEL: u32 = 0x00b1;
            SendMessageW(window, EM_SETSEL, 4, 7);
            send.send(window as usize).unwrap();
            while stopped.try_recv() == Err(mpsc::TryRecvError::Empty) {
                MsgWaitForMultipleObjectsEx(0, null_mut(), 10, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                pump();
            }
            DestroyWindow(window);
        });
        check(window.recv().unwrap() as HWND);
        drop(stop);
        owner.join().unwrap();
    }

    fn element(apps: &Apps, window: HWND) -> Focused {
        let automation = apps.automation.as_ref().unwrap();
        let found = patiently(|| unsafe { automation.ElementFromHandle(Handle(window)) });
        Focused(found.unwrap())
    }

    #[test]
    fn a_text_box_tells_its_words_its_cursor_and_what_it_is() {
        text_box(0, |window| {
            let apps = Apps::new();
            let field = element(&apps, window);
            assert_eq!(field.role(), Role::Edit);
            assert!(field.enabled() && !field.password() && !field.focused());
            assert!(!field.id().is_empty());
            assert_eq!(field.id(), element(&apps, window).id());
            let value = field.value().unwrap();
            assert_eq!((value.text.as_str(), value.read_only), ("two boxes", false));
            let caret = field.plain_caret().unwrap();
            assert_eq!((caret.start, caret.length), (4, 3));
            if let Some(caret) = field.caret() {
                assert_eq!((caret.start, caret.length), (4, 3));
                assert_eq!(caret.before, "two ");
            }
            assert_eq!(field.class(), "Edit");
            assert_eq!(field.app(), program(std::process::id()).unwrap());
        });
    }

    #[test]
    fn passwords_and_locked_boxes_are_recognized() {
        const ES_PASSWORD: u32 = 0x20;
        const ES_READONLY: u32 = 0x800;
        text_box(ES_PASSWORD, |window| {
            assert!(element(&Apps::new(), window).password());
        });
        text_box(ES_READONLY, |window| {
            let value = element(&Apps::new(), window).value().unwrap();
            assert!(value.read_only);
        });
    }

    #[test]
    fn a_program_of_the_same_person_is_within_reach() {
        let apps = Apps::new();
        assert!(!apps.above(std::process::id()));
        assert!(elevation(unsafe { GetCurrentProcess() }).is_some());
    }
}
