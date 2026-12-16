use super::Sample;
use anyhow::{Context, Result, ensure};
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication};
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::{
    CGWindowListCopyWindowInfo, CGWindowListOption as Options, kCGWindowAlpha, kCGWindowLayer,
    kCGWindowNumber, kCGWindowOwnerPID,
};

pub(super) fn sample(shell: u32, editors: &[u32]) -> Result<Sample> {
    let mut sample = Sample::new("CGWindowList / NSRunningApplication");
    let windows = CGWindowListCopyWindowInfo(
        Options::OptionOnScreenOnly | Options::ExcludeDesktopElements,
        0,
    )
    .context("The window server could not list visible windows.")?;
    // SAFETY: Core Graphics documents the owned result as an immutable
    // array of dictionaries with CFString keys and CFPropertyList values.
    let windows =
        unsafe { CFRetained::cast_unchecked::<CFArray<CFDictionary<CFString, CFType>>>(windows) };
    for row in windows.iter() {
        let number = |key: &CFString| {
            row.get(key)
                .and_then(|v| v.downcast_ref::<CFNumber>()?.as_f64())
        };
        // SAFETY: these static dictionary keys are provided by CoreGraphics.
        let (pid, layer, alpha, id) = unsafe {
            (
                number(kCGWindowOwnerPID),
                number(kCGWindowLayer),
                number(kCGWindowAlpha),
                number(kCGWindowNumber),
            )
        };
        let Some(pid) = pid.map(|n| n as u32) else {
            continue;
        };
        if pid != shell && !editors.contains(&pid) {
            continue;
        }
        if alpha.unwrap_or(1.) <= 0. {
            continue;
        }
        // AppKit may add higher-layer shadows, menu extras or tooltips
        // to the host. An editor should never own even an auxiliary panel.
        if pid == shell && matches!(layer, Some(0. | 3. | -1.)) {
            ensure!(
                layer == Some(-1.),
                "The diagnostic window must stay behind other apps."
            );
        }
        if pid != shell || matches!(layer, Some(-1. | 0. | 3.)) {
            sample
                .visible
                .push((pid, id.context("Missing window number.")? as u64));
        }
    }
    for &pid in editors {
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid as i32)
            .context("The editor could not be located in Launch Services.")?;
        if app.activationPolicy() == NSApplicationActivationPolicy::Regular {
            sample.taskbar.push(pid);
        }
    }
    Ok(sample)
}
