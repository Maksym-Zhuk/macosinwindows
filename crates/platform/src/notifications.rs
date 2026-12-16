//! Windows notifications, through `UserNotificationListener`. Every function
//! blocks: call it off the UI thread.
//!
//! The listener gives the texts and lets a notification be removed, but not its
//! actions; and its change event does not work for a program without a
//! package, so the caller asks again while it shows them.

use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};

/// One toast of the notification centre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub id: u32,
    /// The program's name; empty when Windows does not tell.
    pub app: String,
    /// The program's AppUserModelID, to open it.
    pub aumid: Option<String>,
    pub title: String,
    pub body: String,
    /// When it arrived, in Windows file time (100 ns since 1601).
    pub created: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Allowed,
    Denied,
    /// The user has not been asked yet.
    Unasked,
}

fn access_of(status: UserNotificationListenerAccessStatus) -> Access {
    match status {
        UserNotificationListenerAccessStatus::Allowed => Access::Allowed,
        UserNotificationListenerAccessStatus::Denied => Access::Denied,
        _ => Access::Unasked,
    }
}

pub fn access() -> Access {
    UserNotificationListener::Current()
        .and_then(|listener| listener.GetAccessStatus())
        .map(access_of)
        .inspect_err(|error| tracing::warn!(%error, "notifications are not available"))
        .unwrap_or(Access::Denied)
}

/// Asks Windows for access; only for a click of the user's.
pub fn request_access() -> Access {
    UserNotificationListener::Current()
        .and_then(|listener| listener.RequestAccessAsync()?.join())
        .map(access_of)
        .inspect_err(|error| tracing::warn!(%error, "access to notifications was not granted"))
        .unwrap_or(Access::Denied)
}

fn describe(toast: &UserNotification) -> windows::core::Result<Notification> {
    let id = toast.Id()?;
    let info = toast.AppInfo();
    let app = info
        .as_ref()
        .ok()
        .and_then(|info| info.DisplayInfo().ok()?.DisplayName().ok())
        .map(|name| name.to_string())
        .unwrap_or_default();
    let aumid = info
        .ok()
        .and_then(|info| info.AppUserModelId().ok())
        .map(|id| id.to_string())
        .filter(|id| !id.is_empty());

    // Some toasts have no generic binding; they are listed without text.
    let texts: Vec<String> = toast
        .Notification()
        .and_then(|notification| notification.Visual())
        .and_then(|visual| visual.GetBinding(&KnownNotificationBindings::ToastGeneric()?))
        .and_then(|binding| binding.GetTextElements())
        .map(|elements| {
            elements
                .into_iter()
                .filter_map(|element| element.Text().ok())
                .map(|text| text.to_string())
                .collect()
        })
        .unwrap_or_default();
    let mut texts = texts.into_iter();

    Ok(Notification {
        id,
        app,
        aumid,
        title: texts.next().unwrap_or_default(),
        body: texts.collect::<Vec<_>>().join("\n"),
        created: toast.CreationTime().map_or(0, |time| time.UniversalTime),
    })
}

/// The toasts waiting, the newest first.
pub fn list() -> windows::core::Result<Vec<Notification>> {
    let found = UserNotificationListener::Current()?
        .GetNotificationsAsync(NotificationKinds::Toast)?
        .join()?;
    let mut notifications: Vec<Notification> = found
        .into_iter()
        .filter_map(|toast| describe(&toast).ok())
        .collect();
    notifications.sort_by_key(|notification| std::cmp::Reverse(notification.created));
    Ok(notifications)
}

pub fn remove(id: u32) -> windows::core::Result<()> {
    UserNotificationListener::Current()?.RemoveNotification(id)
}

/// Removes every notification. `ClearNotifications` answers "element not
/// found" to a program without a package, so they are removed one by one.
pub fn clear() -> windows::core::Result<()> {
    let listener = UserNotificationListener::Current()?;
    for notification in list()? {
        // One that has gone meanwhile is what was wanted anyway.
        if let Err(error) = listener.RemoveNotification(notification.id) {
            tracing::debug!(%error, "a notification was already gone");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only reads: nothing is removed.
    #[test]
    fn notifications_can_be_read_when_allowed() {
        if access() == Access::Allowed {
            let listed = list().expect("a list");
            assert!(
                listed
                    .windows(2)
                    .all(|pair| pair[0].created >= pair[1].created)
            );
        }
    }
}
