//! Stable localized declarations shared by all Rune views.
use neuromita::localization::{LocalizedText, i18n};

pub fn about_client() -> LocalizedText {
    i18n("rune.about.client", "Нативный Rust-клиент для мира MiSide")
}
pub fn about_description() -> LocalizedText {
    i18n(
        "rune.about.description",
        "NeuroMita — лаунчер и приложение для взаимодействия с персонажами MiSide. Он объединяет игру, чат, голосовые модели и настройки в едином интерфейсе.",
    )
}
pub fn about_links() -> LocalizedText {
    i18n("rune.about.links", "Ссылки на проект")
}
pub fn about_main_source() -> LocalizedText {
    i18n("rune.about.main-source", "Исходники NeuroMita")
}
pub fn about_migration() -> LocalizedText {
    i18n(
        "rune.about.migration",
        "Интерфейс работает на Rune. Перенос остальных страниц ещё продолжается.",
    )
}
pub fn about_project() -> LocalizedText {
    i18n("rune.about.project", "О проекте")
}
pub fn about_rust_source() -> LocalizedText {
    i18n("rune.about.rust-source", "Rust-версия NeuroMita")
}
pub fn about_stack() -> LocalizedText {
    i18n("rune.about.stack", "Технологии")
}
pub fn about_subtitle() -> LocalizedText {
    i18n(
        "rune.about.subtitle",
        "Версия клиента, сведения о проекте и полезные ссылки.",
    )
}
pub fn chat_cancel() -> LocalizedText {
    i18n("rune.chat.cancel", "Отменить")
}
pub fn chat_empty() -> LocalizedText {
    i18n("rune.chat.empty", "История пока пуста.")
}
pub fn chat_generating() -> LocalizedText {
    i18n("rune.chat.generating", "Генерация ответа…")
}
pub fn chat_placeholder() -> LocalizedText {
    i18n("rune.chat.placeholder", "Напишите сообщение…")
}
pub fn chat_send() -> LocalizedText {
    i18n("rune.chat.send", "Отправить")
}
pub fn chat_subtitle() -> LocalizedText {
    i18n(
        "rune.chat.subtitle",
        "Разговор с персонажем через существующий Core.",
    )
}
pub fn chat_wait() -> LocalizedText {
    i18n("rune.chat.wait", "Ожидание данных Core…")
}
pub fn chat_you() -> LocalizedText {
    i18n("rune.chat.you", "Вы")
}
pub fn core_connected() -> LocalizedText {
    i18n("rune.core.connected", "Ядро подключено")
}
pub fn core_connecting() -> LocalizedText {
    i18n("rune.core.connecting", "Подключение…")
}
pub fn core_stopped() -> LocalizedText {
    i18n("rune.core.stopped", "Ядро отключено")
}
pub fn core_unavailable() -> LocalizedText {
    i18n("rune.core.unavailable", "Ядро не подключено.")
}
pub fn guide_advanced() -> LocalizedText {
    i18n("rune.guide.advanced", "Расширенное")
}
pub fn guide_basic() -> LocalizedText {
    i18n("rune.guide.basic", "Основное")
}
pub fn guide_close() -> LocalizedText {
    i18n("rune.guide.close", "Пропустить")
}
pub fn guide_finish() -> LocalizedText {
    i18n("rune.guide.finish", "Завершить")
}
pub fn guide_full() -> LocalizedText {
    i18n("rune.guide.full", "Полное")
}
pub fn guide_next() -> LocalizedText {
    i18n("rune.guide.next", "Далее")
}
pub fn guide_prev() -> LocalizedText {
    i18n("rune.guide.prev", "Назад")
}
pub fn guide_title() -> LocalizedText {
    i18n("rune.guide.title", "Руководство")
}
pub fn home_all() -> LocalizedText {
    i18n("rune.home.all", "Все")
}
pub fn home_all_releases() -> LocalizedText {
    i18n("rune.home.all-releases", "Все релизы")
}
pub fn home_badge() -> LocalizedText {
    i18n("rune.home.badge", "ЛАУНЧЕР · RUST")
}
pub fn home_busy() -> LocalizedText {
    i18n("rune.home.busy", "Выполняется команда лаунчера…")
}
pub fn home_external() -> LocalizedText {
    i18n("rune.home.external", "Игра запущена вне лаунчера.")
}
pub fn home_launch_settings() -> LocalizedText {
    i18n("rune.home.launch-settings", "Настройки запуска")
}
pub fn home_launcher_hint() -> LocalizedText {
    i18n(
        "rune.home.launcher-hint",
        "Управление игровым клиентом и обновлениями",
    )
}
pub fn home_more() -> LocalizedText {
    i18n("rune.home.more", "Дополнительно")
}
pub fn home_not_installed() -> LocalizedText {
    i18n("rune.home.not-installed", "Не установлен")
}
pub fn home_play() -> LocalizedText {
    i18n("rune.home.play", "Играть")
}
pub fn home_releases() -> LocalizedText {
    i18n("rune.home.releases", "ПОСЛЕДНИЕ РЕЛИЗЫ")
}
pub fn home_stop() -> LocalizedText {
    i18n("rune.home.stop", "Остановить")
}
pub fn home_subtitle() -> LocalizedText {
    i18n(
        "rune.home.subtitle",
        "Погрузись в MiSide по-новому с NeuroMita.",
    )
}
pub fn home_welcome() -> LocalizedText {
    i18n("rune.home.welcome", "Добро пожаловать!")
}
pub fn hub_empty() -> LocalizedText {
    i18n("rune.hub.empty", "Каталог не содержит доступных пакетов.")
}
pub fn hub_ready() -> LocalizedText {
    i18n("rune.hub.ready", "Модель готова")
}
pub fn hub_remaining() -> LocalizedText {
    i18n(
        "rune.hub.remaining",
        "Установка и полная форма параметров будут перенесены следующим этапом.",
    )
}
pub fn hub_subtitle() -> LocalizedText {
    i18n(
        "rune.hub.subtitle",
        "Текущий каталог моделей и готовность установленных компонентов.",
    )
}
pub fn hub_wait() -> LocalizedText {
    i18n("rune.hub.wait", "Ожидание каталога Core…")
}
pub fn hub_weights() -> LocalizedText {
    i18n("rune.hub.weights", "Веса проверены")
}
pub fn hub_worker() -> LocalizedText {
    i18n("rune.hub.worker", "Воркер установлен")
}
pub fn launcher_actions_open_folder() -> LocalizedText {
    i18n("launcher.actions.open-folder", "Открыть папку Unity")
}
pub fn launcher_game_queued() -> LocalizedText {
    i18n("launcher.game.queued", "Команда лаунчера принята.")
}
pub fn launcher_install_installed() -> LocalizedText {
    i18n("launcher.install.installed", "Установлен")
}
pub fn nav_hub() -> LocalizedText {
    i18n("rune.nav.hub", "AI Hub")
}
pub fn nav_logs() -> LocalizedText {
    i18n("rune.nav.logs", "Логи")
}
pub fn nav_releases() -> LocalizedText {
    i18n("rune.nav.releases", "Релизы")
}
pub fn nav_sandbox() -> LocalizedText {
    i18n("rune.nav.sandbox", "Песочница")
}
pub fn onboarding_accept() -> LocalizedText {
    i18n("rune.onboarding.accept", "Принимаю")
}
pub fn onboarding_eula() -> LocalizedText {
    i18n("rune.onboarding.eula", "Лицензионное соглашение")
}
pub fn onboarding_required() -> LocalizedText {
    i18n(
        "rune.onboarding.required",
        "Для запуска Core требуется принятие соглашения.",
    )
}
pub fn page_about_title() -> LocalizedText {
    i18n("page.about.title", "О приложении")
}
pub fn page_ai_hub_title() -> LocalizedText {
    i18n("page.ai-hub.title", "Каталог моделей AI Hub")
}
pub fn page_gallery_title() -> LocalizedText {
    i18n("page.gallery.title", "Галерея")
}
pub fn page_home_title() -> LocalizedText {
    i18n("page.home.title", "Главная")
}
pub fn page_logs_title() -> LocalizedText {
    i18n("page.logs.title", "Системные логи")
}
pub fn page_pending() -> LocalizedText {
    i18n("rune.page.pending", "Страница ещё не перенесена")
}
pub fn page_pending_detail() -> LocalizedText {
    i18n(
        "rune.page.pending-detail",
        "Перенос интерфейса выполняется поэтапно. Данные Core сохранены.",
    )
}
pub fn page_releases_title() -> LocalizedText {
    i18n("page.releases.title", "Релизы NeuroMita")
}
pub fn page_sandbox_title() -> LocalizedText {
    i18n("page.sandbox.title", "Песочница / Sandbox")
}
pub fn page_settings_title() -> LocalizedText {
    i18n("page.settings.title", "Настройки")
}
pub fn page_wiki_title() -> LocalizedText {
    i18n("page.wiki.title", "Вики")
}
pub fn preview_label() -> LocalizedText {
    i18n("rune.preview.label", "Демо")
}
pub fn preview_no_action() -> LocalizedText {
    i18n(
        "rune.preview.no-action",
        "Демонстрационный режим: команда не отправлена.",
    )
}
pub fn refresh() -> LocalizedText {
    i18n("rune.refresh", "Обновить")
}
pub fn releases_empty() -> LocalizedText {
    i18n("rune.releases.empty", "Нет загруженных релизов")
}
pub fn releases_failed() -> LocalizedText {
    i18n("rune.releases.failed", "Не удалось загрузить релизы")
}
pub fn releases_loading() -> LocalizedText {
    i18n("rune.releases.loading", "Загрузка релизов…")
}
pub fn releases_open() -> LocalizedText {
    i18n("rune.releases.open", "Открыть релиз")
}
pub fn releases_subtitle() -> LocalizedText {
    i18n("rune.releases.subtitle", "Официальные релизы NeuroMita.")
}
pub fn settings_auto_save() -> LocalizedText {
    i18n(
        "rune.settings.auto-save",
        "Изменения сохраняются в Core автоматически.",
    )
}
pub fn settings_chat_voice() -> LocalizedText {
    i18n("rune.settings.chat-voice", "Озвучивать в чате")
}
pub fn settings_language() -> LocalizedText {
    i18n("rune.settings.language", "Язык интерфейса")
}
pub fn settings_language_hint() -> LocalizedText {
    i18n(
        "rune.settings.language-hint",
        "Изменения применяются сразу, без перезапуска приложения.",
    )
}
pub fn settings_off() -> LocalizedText {
    i18n("rune.settings.off", "Выключено")
}
pub fn settings_on() -> LocalizedText {
    i18n("rune.settings.on", "Включено")
}
pub fn settings_remaining() -> LocalizedText {
    i18n(
        "rune.settings.remaining",
        "Остальные разделы настроек ещё не перенесены.",
    )
}
pub fn settings_saving() -> LocalizedText {
    i18n("rune.settings.saving", "Сохранение настроек…")
}
pub fn settings_speech() -> LocalizedText {
    i18n("rune.settings.speech", "Речь")
}
pub fn settings_subtitle() -> LocalizedText {
    i18n(
        "rune.settings.subtitle",
        "Общие настройки приложения и язык интерфейса.",
    )
}
pub fn settings_tts() -> LocalizedText {
    i18n("rune.settings.tts", "Использовать озвучку")
}
pub fn sidebar_app() -> LocalizedText {
    i18n("rune.sidebar.app", "ПРИЛОЖЕНИЕ")
}
pub fn sidebar_community() -> LocalizedText {
    i18n("rune.sidebar.community", "СООБЩЕСТВО")
}
pub fn sidebar_launcher() -> LocalizedText {
    i18n("rune.sidebar.launcher", "Лаунчер")
}
pub fn sidebar_resources() -> LocalizedText {
    i18n("rune.sidebar.resources", "РЕСУРСЫ")
}
