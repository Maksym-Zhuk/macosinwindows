//! Which program a window belongs to. Pure logic.

use config::AppTarget;
use platform::identity::AppIdentity;
use platform::windows_tracker::Snapshot;

/// A key that all windows of one program share, and what starts it again.
pub fn running_app(app: &AppIdentity) -> Option<(String, AppTarget)> {
    let exe_target = app.exe.clone().map(|path| AppTarget::Path { path });
    match &app.aumid {
        Some(id) => {
            // Package IDs look like `family!app` and can be launched as such.
            let packaged = AppTarget::Aumid { id: id.clone() };
            let target = if id.contains('!') {
                packaged
            } else {
                exe_target.unwrap_or(packaged)
            };
            Some((format!("run:{id}"), target))
        }
        None => {
            let key = format!("run:{}", app.exe.as_ref()?.display());
            Some((key, exe_target?))
        }
    }
}

/// The program that owns the active window.
pub fn active_program(snapshot: &Snapshot) -> Option<(String, AppTarget)> {
    let active = snapshot.foreground?;
    let window = snapshot.windows.iter().find(|window| window.id == active)?;
    running_app(&window.app)
}
