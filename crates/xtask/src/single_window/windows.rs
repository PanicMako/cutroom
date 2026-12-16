use super::Sample;
use anyhow::{Result, ensure};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    UI::WindowsAndMessaging::*,
};

pub(super) fn sample(shell: u32, editors: &[u32]) -> Result<Sample> {
    struct Query<'a> {
        sample: Sample,
        shell: u32,
        editors: &'a [u32],
    }
    unsafe extern "system" fn visit(hwnd: HWND, argument: LPARAM) -> i32 {
        // SAFETY: EnumWindows runs this callback synchronously and passes
        // back the exact live pointer supplied by this thread.
        unsafe {
            let query = &mut *(argument as *mut Query<'_>);
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if (pid == query.shell || query.editors.contains(&pid))
                && IsWindowVisible(hwnd) != 0
                && GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CHILD == 0
            {
                let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                let unowned = GetWindow(hwnd, GW_OWNER).is_null();
                if pid != query.shell || unowned {
                    query.sample.visible.push((pid, hwnd as usize as u64));
                }
                if pid != query.shell
                    && (style & WS_EX_APPWINDOW != 0
                        || (unowned && style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0))
                {
                    query.sample.taskbar.push(pid);
                }
            }
        }
        1
    }
    let mut query = Query {
        sample: Sample::new("EnumWindows / window styles"),
        shell,
        editors,
    };
    // SAFETY: query is immobile and exclusively borrowed until enumeration returns.
    ensure!(
        unsafe { EnumWindows(Some(visit), (&raw mut query) as LPARAM) } != 0,
        "Windows did not enumerate the desktop."
    );
    Ok(query.sample)
}
