//! Pages of Windows Settings that can be searched for.

use crate::strings;

pub struct Page {
    ukrainian: &'static str,
    english: &'static str,
    pub uri: &'static str,
    /// Other words that mean the page, in Ukrainian and English.
    pub keywords: &'static [&'static str],
}

impl Page {
    /// The name in the shell's language.
    pub fn title(&self) -> &'static str {
        if strings::english() {
            self.english
        } else {
            self.ukrainian
        }
    }

    /// The name in the other language, which a search matches too.
    pub fn other_title(&self) -> &'static str {
        if strings::english() {
            self.ukrainian
        } else {
            self.english
        }
    }
}

const fn page(
    ukrainian: &'static str,
    english: &'static str,
    uri: &'static str,
    keywords: &'static [&'static str],
) -> Page {
    Page {
        ukrainian,
        english,
        uri,
        keywords,
    }
}

pub const PAGES: &[Page] = &[
    page(
        "Дисплей",
        "Display",
        "ms-settings:display",
        &[
            "display",
            "screen",
            "екран",
            "масштаб",
            "роздільна здатність",
        ],
    ),
    page(
        "Нічне світло",
        "Night light",
        "ms-settings:nightlight",
        &["night light", "нічний режим"],
    ),
    page(
        "Звук",
        "Sound",
        "ms-settings:sound",
        &["sound", "audio", "гучність", "мікрофон", "динаміки"],
    ),
    page(
        "Сповіщення",
        "Notifications",
        "ms-settings:notifications",
        &["notifications", "не турбувати", "фокус"],
    ),
    page(
        "Живлення та акумулятор",
        "Power and battery",
        "ms-settings:powersleep",
        &["power", "battery", "sleep", "батарея", "сон"],
    ),
    page(
        "Сховище",
        "Storage",
        "ms-settings:storagesense",
        &["storage", "disk", "диск", "місце"],
    ),
    page(
        "Багатозадачність",
        "Multitasking",
        "ms-settings:multitasking",
        &["multitasking", "snap", "прикріплення вікон"],
    ),
    page(
        "Про систему",
        "About the system",
        "ms-settings:about",
        &["about", "версія", "комп'ютер", "характеристики"],
    ),
    page(
        "Буфер обміну",
        "Clipboard",
        "ms-settings:clipboard",
        &["clipboard", "історія копіювання"],
    ),
    page(
        "Bluetooth і пристрої",
        "Bluetooth and devices",
        "ms-settings:bluetooth",
        &["bluetooth", "devices", "блютуз", "навушники"],
    ),
    page(
        "Принтери",
        "Printers",
        "ms-settings:printers",
        &["printers", "scanner", "сканер", "друк"],
    ),
    page(
        "Миша",
        "Mouse",
        "ms-settings:mousetouchpad",
        &["mouse", "курсор"],
    ),
    page(
        "Сенсорна панель",
        "Touchpad",
        "ms-settings:devices-touchpad",
        &["touchpad", "тачпад", "жести"],
    ),
    page(
        "Введення тексту",
        "Typing",
        "ms-settings:typing",
        &["typing", "клавіатура", "автовиправлення"],
    ),
    page(
        "Wi-Fi",
        "Wi-Fi",
        "ms-settings:network-wifi",
        &["wifi", "вайфай", "бездротова мережа"],
    ),
    page(
        "Мережа та інтернет",
        "Network and internet",
        "ms-settings:network",
        &["network", "internet", "інтернет"],
    ),
    page("VPN", "VPN", "ms-settings:network-vpn", &["vpn", "впн"]),
    page(
        "Проксі-сервер",
        "Proxy",
        "ms-settings:network-proxy",
        &["proxy", "проксі"],
    ),
    page(
        "Режим польоту",
        "Airplane mode",
        "ms-settings:network-airplanemode",
        &["airplane", "літак"],
    ),
    page(
        "Мобільний хот-спот",
        "Mobile hotspot",
        "ms-settings:network-mobilehotspot",
        &["hotspot", "точка доступу", "роздати інтернет"],
    ),
    page(
        "Тло робочого стола",
        "Desktop background",
        "ms-settings:personalization-background",
        &["wallpaper", "background", "фон", "шпалери"],
    ),
    page(
        "Кольори",
        "Colours",
        "ms-settings:colors",
        &["colors", "accent", "тема", "акцент"],
    ),
    page("Теми", "Themes", "ms-settings:themes", &["themes"]),
    page(
        "Екран блокування",
        "Lock screen",
        "ms-settings:lockscreen",
        &["lock screen", "заставка"],
    ),
    page(
        "Панель завдань",
        "Taskbar",
        "ms-settings:taskbar",
        &["taskbar", "таскбар"],
    ),
    page("Шрифти", "Fonts", "ms-settings:fonts", &["fonts"]),
    page(
        "Встановлені програми",
        "Installed apps",
        "ms-settings:appsfeatures",
        &["apps", "uninstall", "видалити програму", "деінсталяція"],
    ),
    page(
        "Програми за замовчуванням",
        "Default apps",
        "ms-settings:defaultapps",
        &[
            "default apps",
            "типові програми",
            "браузер за замовчуванням",
        ],
    ),
    page(
        "Автозавантаження",
        "Startup apps",
        "ms-settings:startupapps",
        &["startup", "автозапуск"],
    ),
    page(
        "Облікові записи",
        "Accounts",
        "ms-settings:yourinfo",
        &["account", "user", "користувач"],
    ),
    page(
        "Варіанти входу",
        "Sign-in options",
        "ms-settings:signinoptions",
        &["sign-in", "password", "pin", "пароль", "пін"],
    ),
    page(
        "Час і мова",
        "Date and time",
        "ms-settings:dateandtime",
        &["date", "time", "дата", "час", "годинник"],
    ),
    page(
        "Мова та регіон",
        "Language and region",
        "ms-settings:regionlanguage",
        &["language", "region", "мова", "розкладка"],
    ),
    page(
        "Ігровий режим",
        "Game mode",
        "ms-settings:gaming-gamemode",
        &["game mode", "ігри"],
    ),
    page(
        "Спеціальні можливості",
        "Accessibility",
        "ms-settings:easeofaccess",
        &["accessibility", "доступність"],
    ),
    page(
        "Конфіденційність",
        "Privacy",
        "ms-settings:privacy",
        &["privacy", "дозволи"],
    ),
    page(
        "Камера",
        "Camera",
        "ms-settings:privacy-webcam",
        &["camera", "webcam", "вебкамера"],
    ),
    page(
        "Розташування",
        "Location",
        "ms-settings:privacy-location",
        &["location", "геолокація"],
    ),
    page(
        "Windows Update",
        "Windows Update",
        "ms-settings:windowsupdate",
        &["update", "оновлення"],
    ),
    page(
        "Безпека Windows",
        "Windows Security",
        "ms-settings:windowsdefender",
        &["security", "defender", "антивірус"],
    ),
    page(
        "Відновлення",
        "Recovery",
        "ms-settings:recovery",
        &["recovery", "reset", "скидання"],
    ),
    page(
        "Для розробників",
        "For developers",
        "ms-settings:developers",
        &["developer", "розробник"],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_a_settings_address_with_its_own_title() {
        for (index, page) in PAGES.iter().enumerate() {
            assert!(page.uri.starts_with("ms-settings:"), "{}", page.english);
            assert!(
                PAGES[index + 1..].iter().all(|other| {
                    other.ukrainian != page.ukrainian && other.english != page.english
                }),
                "{}",
                page.english
            );
        }
    }
}
