//! Undoing changes to the system however the shell ends: a normal exit, Ctrl+C,
//! closing the console or a panic. A killed process runs none of this; see
//! `taskbar::restore`.

use std::sync::{Mutex, Once};

use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::core::BOOL;

type Action = Box<dyn FnOnce() + Send>;

static ACTIONS: Mutex<Vec<Action>> = Mutex::new(Vec::new());

/// Runs `action` once, when the shell ends. Actions run newest first.
pub fn add(action: impl FnOnce() + Send + 'static) {
    install();
    if let Ok(mut actions) = ACTIONS.lock() {
        actions.push(Box::new(action));
    }
}

/// Runs and forgets all registered actions.
pub fn run() {
    // Taken out first: an action that panics must not deadlock the panic hook.
    let actions = match ACTIONS.lock() {
        Ok(mut actions) => std::mem::take(&mut *actions),
        Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
    };
    for action in actions.into_iter().rev() {
        action();
    }
}

fn install() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            run();
            previous(info);
        }));
        // SAFETY: the handler is a `'static` function.
        if let Err(error) = unsafe { SetConsoleCtrlHandler(Some(on_console_event), true) } {
            tracing::warn!(%error, "no Ctrl+C handler");
        }
    });
}

unsafe extern "system" fn on_console_event(_event: u32) -> BOOL {
    run();
    // Not handled: the default handler ends the process.
    false.into()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn runs_newest_first_and_only_once() {
        let order = Arc::new(Mutex::new(Vec::new()));
        for number in [1, 2] {
            let order = order.clone();
            add(move || order.lock().unwrap().push(number));
        }
        run();
        run();
        assert_eq!(*order.lock().unwrap(), [2, 1]);
    }
}
