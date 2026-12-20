//! User-visible text in Ukrainian and English, each string beside its
//! translation. `[general] language` chooses; the panels are remade on a change.
//! Dates and times follow the Windows locale instead.

use std::sync::atomic::{AtomicBool, Ordering};

use config::Language;

macro_rules! strings {
    ($($name:ident: $uk:expr, $en:expr;)*) => {
        pub struct Strings {
            $(pub $name: &'static str,)*
        }

        pub static UK: Strings = Strings { $($name: $uk,)* };
        pub static EN: Strings = Strings { $($name: $en,)* };

        /// Every name with its two texts.
        #[cfg(test)]
        const PAIRS: &[(&str, &str, &str)] = &[$((stringify!($name), $uk, $en),)*];
    };
}

strings! {
    start: "Пуск", "Start";
    recycle_bin: "Кошик", "Recycle Bin";
    desktop: "Робочий стіл", "Desktop";
    open: "Відкрити", "Open";
    new_window: "Нове вікно", "New window";
    pin: "Закріпити в доці", "Pin to the dock";
    unpin: "Відкріпити від дока", "Unpin from the dock";
    new_folder: "Нова папка", "New folder";
    folder_name: "Назва папки", "Folder name";
    dissolve_folder: "Розпустити папку", "Dissolve the folder";
    remove_from_folder: "Прибрати з папки", "Remove from the folder";
    add_separator: "Додати розділювач після", "Add a separator after";
    remove_separator: "Прибрати розділювач", "Remove the separator";
    show_location: "Відкрити розташування файлу", "Open file location";
    close_window: "Закрити вікно", "Close window";
    close_all: "Закрити всі вікна", "Close all windows";
    empty_bin: "Очистити Кошик…", "Empty Recycle Bin…";
    search_placeholder: "Почніть друкувати, щоб знайти програму", "Type to find a program";
    pinned_heading: "Закріплені", "Pinned";
    all_programs_heading: "Усі програми", "All programs";
    nothing_found: "Нічого не знайдено", "Nothing found";
    pin_to_launcher: "Закріпити в лаунчері", "Pin to the launcher";
    unpin_from_launcher: "Відкріпити від лаунчера", "Unpin from the launcher";
    run_as_admin: "Запустити від імені адміністратора", "Run as administrator";

    about_pc: "Про цей ПК", "About this PC";
    windows_settings: "Налаштування Windows", "Windows settings";
    shell_settings: "Налаштування оболонки", "Shell settings";
    task_manager: "Диспетчер завдань", "Task Manager";
    sleep: "Сон", "Sleep";
    lock: "Заблокувати", "Lock";
    restart: "Перезапуск…", "Restart…";
    shut_down: "Вимкнення…", "Shut down…";
    sign_out: "Вийти з облікового запису…", "Sign out…";
    cancel: "Скасувати", "Cancel";
    confirm_restart: "Перезапустити комп'ютер", "Restart the computer";
    confirm_shut_down: "Вимкнути комп'ютер", "Shut down the computer";
    confirm_sign_out: "Вийти з облікового запису", "Sign out of the account";
    hide: "Сховати", "Hide";
    hide_others: "Сховати інші", "Hide others";
    show_all: "Показати всі", "Show all";
    quit: "Закрити програму", "Quit";

    gesture_hint:
        "Жести трьома й чотирма пальцями виконує і Windows, і оболонка. \
         Оберіть для них «Нічого» в налаштуваннях сенсорної панелі.",
        "Windows and the shell both act on three- and four-finger gestures. \
         Set them to “Nothing” in the touchpad settings.";
    open_touchpad_settings: "Відкрити налаштування", "Open settings";
    do_not_show_again: "Не показувати знову", "Don't show again";
    close: "Закрити", "Close";

    settings_title: "Налаштування оболонки", "Shell settings";
    page_general: "Загальне", "General";
    page_dock: "Док", "Dock";
    page_topbar: "Верхній бар", "Top bar";
    page_launcher: "Лаунчер", "Launcher";
    page_gestures: "Жести", "Gestures";
    page_shortcuts: "Клавіші", "Shortcuts";
    page_search: "Пошук", "Search";
    language: "Мова", "Language";
    // A language is offered under its own name.
    language_uk: "Українська", "Українська";
    language_en: "English", "English";
    shell_theme: "Тема оболонки", "Shell theme";
    as_windows: "Як у Windows", "Same as Windows";
    theme_light: "Світла", "Light";
    theme_dark: "Темна", "Dark";
    autostart: "Запускати разом із Windows", "Start with Windows";
    hide_taskbar: "Ховати панель завдань Windows", "Hide the Windows taskbar";
    open_config: "Відкрити config.toml", "Open config.toml";
    restart_name: "Перезапуск оболонки", "Restart the shell";
    restart_button: "Перезапустити", "Restart";
    icon_size: "Розмір значків", "Icon size";
    slot_size: "Крок значків", "Icon spacing";
    dock_margin: "Відступ від краю", "Gap from the edge";
    dock_monitor: "Монітор", "Monitor";
    primary_monitor: "Основний", "Primary";
    auto_hide: "Автоматично ховати", "Hide automatically";
    show_topbar: "Показувати верхній бар", "Show the top bar";
    capture_win: "Відкривати клавішею Win", "Open with the Win key";
    gestures_on: "Жести тачпада", "Touchpad gestures";
    warn_gestures: "Попереджати про системні жести", "Warn about system gestures";
    app_windows: "Вікна програми", "Program windows";
    desktop_left: "Стіл ліворуч", "Desktop to the left";
    desktop_right: "Стіл праворуч", "Desktop to the right";
    shortcut_hint:
        "Натисніть «+» і саму комбінацію; Esc скасовує. Хрестик прибирає комбінацію.",
        "Press “+” and then the shortcut itself; Esc cancels. The cross takes a shortcut away.";
    shortcut_example: "напр. Ctrl+Win+H", "e.g. Ctrl+Win+H";
    file_search: "Шукати файли", "Search files";
    web_address: "Пошук в інтернеті ({} — запит)", "Web search ({} is the query)";
    web_address_invalid:
        "Потрібна адреса http(s) з {} на місці запиту",
        "Needs an http(s) address with {} where the query goes";

    search_hint: "Пошук", "Search";
    top_match: "Найкращий збіг", "Top match";
    programs_heading: "Програми", "Programs";
    settings_heading: "Налаштування", "Settings";
    calculation_heading: "Обчислення", "Calculation";
    commands_heading: "Команди", "Commands";
    files_heading: "Файли", "Files";
    web_heading: "Інтернет", "Web";
    copy_hint: "Enter — скопіювати", "Press Enter to copy";
    confirm_again: "Натисніть Enter ще раз, щоб підтвердити", "Press Enter again to confirm";

    overview: "Огляд вікон", "Window overview";
    show_desktop: "Показати робочий стіл", "Show the desktop";
    quick_settings: "Швидкі налаштування", "Quick settings";
    notification_centre: "Центр сповіщень", "Notification centre";
    notifications: "Сповіщення", "Notifications";
    clear_all: "Очистити всі", "Clear all";
    no_notifications: "Немає нових сповіщень", "No new notifications";
    allow_notifications: "Дозволити доступ до сповіщень", "Allow access to notifications";
    notifications_denied:
        "Windows не дає доступу до сповіщень.",
        "Windows does not give access to notifications.";
    windows_notifications:
        "Відкрити центр сповіщень Windows",
        "Open the Windows notification centre";
    unknown_app: "Інша програма", "Other program";
    wifi: "Wi-Fi", "Wi-Fi";
    bluetooth: "Bluetooth", "Bluetooth";
    tray_in_bar: "У барі", "In the bar";
    tray_folded: "Сховані", "Hidden";
    tray_drop_here: "Перетягніть сюди значок", "Drag an icon here";
    bar_tray: "Значки фонових програм", "Icons of background programs";
    bar_tray_hint: "Одна стрілка в барі; значки можна винести в бар перетягуванням", "One arrow in the bar; icons can be dragged into the bar itself";
    bar_bluetooth: "Bluetooth у барі", "Bluetooth in the bar";
    when_connected: "Коли підключено", "When connected";
    always: "Завжди", "Always";
    never: "Ніколи", "Never";
    key_close_app: "Закрити програму", "Close the program";
    key_force_quit: "Завершити програму примусово", "Force the program to end";
    key_desktop_number: "Перейти на стіл за цифрою", "Go to a desktop by its number";
    key_move_left: "Вікно на стіл ліворуч", "Window to the desktop on the left";
    key_move_right: "Вікно на стіл праворуч", "Window to the desktop on the right";
    key_new_desktop: "Новий стіл", "New desktop";
    key_close_desktop: "Закрити стіл", "Close the desktop";
    key_terminal: "Термінал", "Terminal";
    key_tray: "Значки фонових програм", "Background program icons";
    key_cheatsheet: "Список комбінацій", "List of shortcuts";
    key_theme: "Світла чи темна тема", "Light or dark theme";
    group_basic: "Основні", "Main";
    group_desktops: "Робочі столи", "Desktops";
    group_programs: "Програми", "Programs";
    group_panels: "Панелі й режими", "Panels and modes";
    keys_extended: "Розширені комбінації", "Extended shortcuts";
    keys_extended_hint: "Нові комбінації нижче; основні працюють завжди", "The newer shortcuts below; the main ones always work";
    key_press: "Натисніть клавіші…", "Press the keys…";
    key_default: "Типова", "Default";
    key_taken: "Вже вжита: {}", "Already used: {}";
    key_replace: "Замінити", "Replace";
    key_windows: "Цю комбінацію вживає й Windows", "Windows uses this shortcut too";
    key_digit: "Потрібна цифра від 1 до 9", "A digit from 1 to 9 is needed";
    end_program: "Завершити {}", "End {}";
    cheatsheet_title: "Комбінації клавіш", "Keyboard shortcuts";
    microphone: "Мікрофон", "Microphone";
    screenshot: "Знімок екрана", "Screenshot";
    screenshot_hint: "Вибрати ділянку", "Select an area";
    stay_awake: "Не засинати", "Stay awake";
    project: "Проєктування", "Project";
    night_light: "Нічне світло", "Night light";
    battery_saver: "Економія заряду", "Battery saver";
    edit_tiles: "Редагувати плитки", "Edit tiles";
    done: "Готово", "Done";
    default_set: "Типовий набір", "Default set";
    can_add: "Можна додати", "Can be added";
    no_devices: "Немає сполучених пристроїв", "No paired devices";
    add_device: "Додати пристрій", "Add a device";
    proj_this: "Лише цей екран", "This screen only";
    proj_duplicate: "Дублювати", "Duplicate";
    proj_extend: "Розширити", "Extend";
    proj_second: "Лише другий екран", "Second screen only";
    one_screen: "Один екран", "One screen";
    several_screens: "Кілька екранів", "Several screens";
    opens_windows: "Відкриє Windows", "Opens Windows";
    do_not_disturb: "Не турбувати", "Do not disturb";
    dark_theme: "Темна тема", "Dark theme";
    light_theme: "Світла тема", "Light theme";
    on: "Увімкнено", "On";
    off: "Вимкнено", "Off";
    connected: "Підключено", "Connected";
    saved_network: "Збережена", "Saved";
    connect: "Підключитися", "Connect";
    password: "Пароль мережі", "Network password";
    connecting: "Підключення…", "Connecting…";
    bad_password:
        "Пароль має містити від 8 до 63 символів",
        "A password has 8 to 63 characters";
    refused:
        "Не вдалося підключитися. Перевірте пароль.",
        "Could not connect. Check the password.";
    networks_denied:
        "Windows не показує мережі. Дозвольте доступ до розташування.",
        "Windows does not list networks. Allow access to location.";
    windows_networks: "Відкрити список мереж Windows", "Open the Windows network list";
    wifi_off: "Wi-Fi вимкнено", "Wi-Fi is off";
    no_networks: "Мереж не знайдено", "No networks found";
    show_all_windows: "Показати всі вікна", "Show all windows";
    no_windows: "Немає відкритих вікон", "No open windows";
    new_desktop: "Новий робочий стіл", "New desktop";
    close_desktop: "Закрити цей стіл", "Close this desktop";

    // `{}` stands for what is put in.
    desktop_numbered: "Стіл {}", "Desktop {}";
    search_the_web: "Шукати в інтернеті: «{}»", "Search the web for “{}”";
    move_to_desktop: "Перенести на «{}»", "Move to “{}”";

    page_appearance: "Вигляд", "Appearance";
    accent: "Акцентний колір", "Accent colour";
    accent_hint:
        "Колір увімкнених перемикачів, виділення й індикатора активної програми",
        "The colour of switches, selection and the active program's mark";
    panels_look: "Прозорість панелей", "Panel transparency";
    panels_hint:
        "Наскільки крізь панелі видно те, що за ними",
        "How much shows through the panels";
    panels_clear: "Прозорі", "Clear";
    panels_normal: "Звичайні", "Normal";
    panels_dense: "Щільні", "Dense";
    panels_solid: "Непрозорі", "Opaque";
    animations: "Анімації", "Animations";
    animations_hint:
        "Швидкість меню, панелей, дока й переходів. Рух за пальцями не змінюється",
        "The speed of menus, panels, the dock and transitions. Following the fingers is unchanged";
    motion_off: "Вимкнено", "Off";
    motion_fast: "Швидкі", "Fast";
    motion_normal: "Звичайні", "Normal";
    motion_slow: "Повільні", "Slow";

    language_hint: "Інтерфейс оболонки; дати йдуть за регіоном Windows", "The shell's interface; dates follow the Windows region";
    hide_taskbar_hint:
        "Поки оболонка працює; при виході панель повертається",
        "While the shell runs; it comes back when the shell quits";
    auto_hide_hint:
        "З'являється, коли курсор біля краю екрана. Місця не займає",
        "Appears when the pointer touches the edge. Takes no room";
    dock_position: "Положення дока", "Dock position";
    pos_bottom: "Знизу", "Bottom";
    pos_left: "Ліворуч", "Left";
    pos_right: "Праворуч", "Right";
    dock_thumbnails: "Мініатюри вікон над значком", "Window previews over an icon";
    dock_magnify: "Збільшення значків", "Magnify icons";
    dock_magnify_hint:
        "Значок під курсором росте над панеллю",
        "The icon under the pointer grows past the panel";
    dock_magnify_speed: "Швидкість збільшення", "Magnify speed";
    dock_magnified: "Розмір під курсором", "Size under the pointer";
    show_bin: "Показувати Кошик", "Show the Recycle Bin";
    tooltips: "Підказки з назвами", "Name tooltips";
    tooltip_delay: "Затримка підказки", "Tooltip delay";
    instant: "Одразу", "Instant";
    click_active: "Клік по активній програмі", "Click on the active program";
    click_active_hint: "Коли в неї одне вікно", "When it has one window";
    click_minimize: "Згорнути", "Minimize";
    click_nothing: "Нічого", "Nothing";
    click_many: "Клік, коли вікон кілька", "Click with several windows";
    click_cycle: "По колу", "Cycle";
    bar_layout: "Розкладка клавіатури", "Keyboard layout";
    bar_network: "Мережа", "Network";
    bar_volume: "Звук", "Sound";
    bar_battery: "Батарея", "Battery";
    bar_quick: "Кнопка швидких налаштувань", "Quick settings button";
    bar_date: "Дата", "Date";
    date_short: "Коротка", "Short";
    date_numeric: "Числова", "Numeric";
    date_hidden: "Без дати", "Hidden";
    bar_seconds: "Секунди в годиннику", "Seconds in the clock";
    launcher_columns: "Програм у ряду", "Programs per row";
    launcher_columns_hint:
        "«Авто» — за шириною екрана; на вузькому екрані менше",
        "“Auto” follows the screen width; fewer on a narrow screen";
    auto: "Авто", "Auto";
    sensitivity: "Чутливість жестів", "Gesture sensitivity";
    sensitivity_hint:
        "Наскільки далеко треба провести пальцями",
        "How far the fingers have to go";
    sensitivity_low: "Низька", "Low";
    sensitivity_normal: "Звичайна", "Normal";
    sensitivity_high: "Висока", "High";
    gesture_actions_hint:
        "Клік по дії перемикає наступну. Огляд і вікна програми йдуть за пальцями",
        "A click moves to the next action. Overview and program windows follow the fingers";
    swipe3_up: "3 пальці вгору", "Three fingers up";
    swipe3_down: "3 пальці вниз", "Three fingers down";
    swipe4_up: "4 пальці вгору", "Four fingers up";
    swipe4_down: "4 пальці вниз", "Four fingers down";
    swipe3_sideways: "3 пальці вліво й вправо", "Three fingers left and right";
    swipe4_sideways: "4 пальці вліво й вправо", "Four fingers left and right";
    pinch: "4 пальці: зведення", "Four fingers: pinch";
    spread: "4 пальці: розведення", "Four fingers: spread";
    edge_swipe: "2 пальці від правого краю", "Two fingers from the right edge";
    action_desktops: "Перемикати столи", "Switch desktops";
    action_none: "Нічого", "Nothing";
    reset_page: "Скинути сторінку до типових", "Reset this page to defaults";
    reset_sure: "Справді скинути? Натисніть ще раз", "Sure? Press again";
    search_settings: "Пошук у налаштуваннях", "Search settings";
}

static ENGLISH: AtomicBool = AtomicBool::new(false);

/// Takes over the configured language.
pub fn set_language(language: Language) {
    let english = match language {
        Language::Uk => false,
        Language::En => true,
        Language::System => !platform::language::windows_is_ukrainian(),
    };
    ENGLISH.store(english, Ordering::Relaxed);
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// The strings of the language in use.
pub fn get() -> &'static Strings {
    if english() { &EN } else { &UK }
}

/// The other language, so that a search finds a name in either.
pub fn other() -> &'static Strings {
    if english() { &UK } else { &EN }
}

/// The name of the desktop at `index`, unless the user gave it one.
pub fn desktop_name(index: usize, name: &str) -> String {
    if name.is_empty() {
        let number = (index + 1).to_string();
        get().desktop_numbered.replace("{}", &number)
    } else {
        name.to_owned()
    }
}

pub fn search_web(query: &str) -> String {
    get().search_the_web.replace("{}", query)
}

pub fn end_program(name: &str) -> String {
    get().end_program.replace("{}", name)
}

pub fn key_taken(by: &str) -> String {
    get().key_taken.replace("{}", by)
}

pub fn move_to(desktop: &str) -> String {
    get().move_to_desktop.replace("{}", desktop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_string_has_both_languages_with_the_same_places() {
        for (name, uk, en) in PAIRS {
            assert!(!uk.is_empty() && !en.is_empty(), "{name}");
            assert_eq!(uk.matches("{}").count(), en.matches("{}").count(), "{name}");
        }
    }
}
