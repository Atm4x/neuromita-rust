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

pub fn hub_all() -> LocalizedText {
    i18n("rune.hub.all", "Все")
}

pub fn hub_tts() -> LocalizedText {
    i18n("rune.hub.tts", "Озвучка")
}

pub fn hub_asr() -> LocalizedText {
    i18n("rune.hub.asr", "Распознавание")
}

pub fn hub_runtime() -> LocalizedText {
    i18n("rune.hub.runtime", "Среда исполнения")
}

pub fn hub_rag() -> LocalizedText {
    i18n("rune.hub.rag", "Память / RAG")
}

pub fn hub_other() -> LocalizedText {
    i18n("rune.hub.other", "Дополнения")
}

pub fn hub_search() -> LocalizedText {
    i18n("rune.hub.search", "Поиск моделей…")
}

pub fn hub_installed_only() -> LocalizedText {
    i18n("rune.hub.installed-only", "Только установленные")
}

pub fn hub_catalog() -> LocalizedText {
    i18n("rune.hub.catalog", "Каталог компонентов")
}

pub fn hub_available() -> LocalizedText {
    i18n("rune.hub.available", "Доступно")
}

pub fn hub_installed() -> LocalizedText {
    i18n("rune.hub.installed", "Установлено")
}

pub fn hub_active() -> LocalizedText {
    i18n("rune.hub.active", "Активно")
}

pub fn hub_open() -> LocalizedText {
    i18n("rune.hub.open", "Параметры")
}

pub fn hub_install() -> LocalizedText {
    i18n("rune.hub.install", "Установить")
}

pub fn hub_back() -> LocalizedText {
    i18n("rune.hub.back", "К каталогу")
}

pub fn hub_models() -> LocalizedText {
    i18n("rune.hub.models", "Модели")
}

pub fn hub_model() -> LocalizedText {
    i18n("rune.hub.model", "Модель")
}

pub fn hub_model_hint() -> LocalizedText {
    i18n(
        "rune.hub.model-hint",
        "Выберите checkpoint для настройки и установки.",
    )
}

pub fn hub_backend() -> LocalizedText {
    i18n("rune.hub.backend", "Бэкенд")
}

pub fn hub_gpu() -> LocalizedText {
    i18n("rune.hub.gpu", "Видеокарта")
}

pub fn hub_automatic() -> LocalizedText {
    i18n("rune.hub.automatic", "Автоматически")
}

pub fn hub_execution() -> LocalizedText {
    i18n("rune.hub.execution", "Параметры исполнения")
}

pub fn hub_execution_hint() -> LocalizedText {
    i18n(
        "rune.hub.execution-hint",
        "Выберите поддерживаемый бэкенд и устройство. Изменения применяются после сохранения.",
    )
}

pub fn hub_not_supported() -> LocalizedText {
    i18n(
        "rune.hub.not-supported",
        "Пакет недоступен на этой платформе.",
    )
}

pub fn hub_no_backend() -> LocalizedText {
    i18n("rune.hub.no-backend", "Нет доступного бэкенда.")
}

pub fn hub_no_models() -> LocalizedText {
    i18n("rune.hub.no-models", "Метаданные не содержат моделей.")
}

pub fn hub_save() -> LocalizedText {
    i18n("rune.hub.save", "Сохранить")
}

pub fn hub_saved() -> LocalizedText {
    i18n("rune.hub.saved", "Настройки сохранены.")
}

pub fn hub_unsaved() -> LocalizedText {
    i18n("rune.hub.unsaved", "Есть несохранённые изменения")
}

pub fn hub_no_changes() -> LocalizedText {
    i18n("rune.hub.no-changes", "Параметры не изменены")
}

pub fn hub_select() -> LocalizedText {
    i18n("rune.hub.select", "Выбрать для работы")
}

pub fn hub_selected() -> LocalizedText {
    i18n("rune.hub.selected", "Выбрана для работы")
}

pub fn hub_reload() -> LocalizedText {
    i18n("rune.hub.reload", "Перезагрузить")
}

pub fn hub_weights_plan() -> LocalizedText {
    i18n("rune.hub.weights-plan", "Проверить план весов")
}

pub fn hub_weights_install() -> LocalizedText {
    i18n("rune.hub.weights-install", "Установить веса")
}

pub fn hub_weights_size() -> LocalizedText {
    i18n("rune.hub.weights-size", "Размер проверенного плана")
}

pub fn hub_weights_local() -> LocalizedText {
    i18n("rune.hub.weights-local", "Локальные файлы весов")
}

pub fn hub_choose_file() -> LocalizedText {
    i18n("rune.hub.choose-file", "Выбрать файл…")
}

pub fn hub_remove_file() -> LocalizedText {
    i18n("rune.hub.remove-file", "Убрать")
}

pub fn hub_required_file() -> LocalizedText {
    i18n("rune.hub.required-file", "Обязательно")
}

pub fn hub_optional_file() -> LocalizedText {
    i18n("rune.hub.optional-file", "Необязательно")
}

pub fn hub_install_complete() -> LocalizedText {
    i18n(
        "rune.hub.install-complete",
        "Установка подтверждена каталогом.",
    )
}

pub fn hub_install_started() -> LocalizedText {
    i18n("rune.hub.install-started", "Установка запущена.")
}

pub fn hub_working() -> LocalizedText {
    i18n("rune.hub.working", "Выполняется операция…")
}

pub fn hub_stop() -> LocalizedText {
    i18n("rune.hub.stop", "Остановить")
}

pub fn hub_stopped() -> LocalizedText {
    i18n("rune.hub.stopped", "Воркер остановлен.")
}

pub fn hub_start() -> LocalizedText {
    i18n("rune.hub.start", "Запустить проверку")
}

pub fn hub_cancel() -> LocalizedText {
    i18n("rune.hub.cancel", "Отмена")
}

pub fn hub_confirm() -> LocalizedText {
    i18n("rune.hub.confirm", "Подтвердить")
}

pub fn hub_confirm_install() -> LocalizedText {
    i18n(
        "rune.hub.confirm-install",
        "Установить пакет и его дефолтные зависимости по проверенному плану?",
    )
}

pub fn hub_confirm_runtime() -> LocalizedText {
    i18n(
        "rune.hub.confirm-runtime",
        "Установить системную зависимость?",
    )
}

pub fn hub_confirm_execution() -> LocalizedText {
    i18n(
        "rune.hub.confirm-execution",
        "Сохранить параметры? Для применения может потребоваться перезапуск активной модели.",
    )
}

pub fn hub_license() -> LocalizedText {
    i18n("rune.hub.license", "Лицензия NVIDIA")
}

pub fn hub_accept_install() -> LocalizedText {
    i18n("rune.hub.accept-install", "Принять и установить")
}

pub fn hub_rvc_required() -> LocalizedText {
    i18n("rune.hub.rvc-required", "RVC обязателен для этой модели.")
}

pub fn hub_rvc_missing() -> LocalizedText {
    i18n(
        "rune.hub.rvc-missing",
        "Для голоса персонажа установите Silero вместе с RVC v2.",
    )
}

pub fn hub_rvc_repair() -> LocalizedText {
    i18n("rune.hub.rvc-repair", "Установить Silero + RVC")
}

pub fn hub_rvc_conversion() -> LocalizedText {
    i18n("rune.hub.rvc-conversion", "Преобразование голоса RVC")
}

pub fn hub_rvc_on() -> LocalizedText {
    i18n("rune.hub.rvc-on", "Включено")
}

pub fn hub_rvc_off() -> LocalizedText {
    i18n("rune.hub.rvc-off", "Выключено")
}

pub fn hub_inference() -> LocalizedText {
    i18n("rune.hub.inference", "Параметры синтеза")
}

pub fn hub_steps() -> LocalizedText {
    i18n("rune.hub.steps", "Шаги синтеза")
}

pub fn hub_seed() -> LocalizedText {
    i18n("rune.hub.seed", "Seed")
}

pub fn hub_token_limit() -> LocalizedText {
    i18n("rune.hub.token-limit", "Максимум токенов")
}

pub fn hub_invalid_number() -> LocalizedText {
    i18n("rune.hub.invalid-number", "Недопустимое числовое значение.")
}

pub fn hub_voices() -> LocalizedText {
    i18n("rune.hub.voices", "Голоса Silero")
}

pub fn hub_character() -> LocalizedText {
    i18n("rune.hub.character", "Персонаж")
}

pub fn hub_speaker() -> LocalizedText {
    i18n("rune.hub.speaker", "Голос")
}

pub fn hub_pitch() -> LocalizedText {
    i18n("rune.hub.pitch", "Высота тона RVC (полутоны)")
}

pub fn hub_status() -> LocalizedText {
    i18n("rune.hub.status", "Состояние")
}

pub fn hub_empty_filter() -> LocalizedText {
    i18n("rune.hub.empty-filter", "Нет компонентов по этому фильтру.")
}

pub fn hub_issue() -> LocalizedText {
    i18n("rune.hub.issue", "Не удалось проверить метаданные")
}

pub fn hub_install_package() -> LocalizedText {
    i18n("rune.hub.install-package", "Установить пакет")
}

pub fn hub_runtime_desc() -> LocalizedText {
    i18n(
        "rune.hub.runtime-desc",
        "Общая зависимость нативных моделей.",
    )
}

pub fn hub_backends() -> LocalizedText {
    i18n("rune.hub.backends", "Бэкенды")
}

pub fn hub_package() -> LocalizedText {
    i18n("rune.hub.package", "Пакет")
}

pub fn hub_model_count() -> LocalizedText {
    i18n("rune.hub.model-count", "Моделей")
}

pub fn hub_selected_count() -> LocalizedText {
    i18n("rune.hub.selected-count", "Выбрано")
}

pub fn hub_not_ready() -> LocalizedText {
    i18n("rune.hub.not-ready", "Требуется установка или настройка")
}

pub fn hub_synthesis() -> LocalizedText {
    i18n("rune.hub.synthesis", "Синтез речи")
}

pub fn hub_recognition() -> LocalizedText {
    i18n("rune.hub.recognition", "Распознавание речи")
}

pub fn hub_semantic() -> LocalizedText {
    i18n("rune.hub.semantic", "Векторный поиск и reranking")
}

pub fn hub_beats() -> LocalizedText {
    i18n("rune.hub.beats", "Анализ ритма аудио")
}

pub fn hub_conversion() -> LocalizedText {
    i18n("rune.hub.conversion", "Преобразование голоса")
}

pub fn hub_preview_data() -> LocalizedText {
    i18n(
        "rune.hub.preview-data",
        "Демонстрационные данные · установки отключены",
    )
}

pub fn hub_runtime_missing() -> LocalizedText {
    i18n(
        "rune.hub.runtime-missing",
        "Требуется компонент среды исполнения",
    )
}

pub fn hub_pending_catalog() -> LocalizedText {
    i18n("rune.hub.pending-catalog", "Каталог обновляется…")
}

pub fn hub_reviewed() -> LocalizedText {
    i18n("rune.hub.reviewed", "План проверен")
}

pub fn hub_cancel_download() -> LocalizedText {
    i18n("rune.hub.cancel-download", "Отменить загрузку")
}

pub fn hub_manual_start_hint() -> LocalizedText {
    i18n(
        "rune.hub.manual-start-hint",
        "Проверочный воркер не заменяет выбранный рабочий сервис.",
    )
}

pub fn hub_file_required() -> LocalizedText {
    i18n("rune.hub.file-required", "Укажите обязательные файлы.")
}

pub fn hub_settings_link() -> LocalizedText {
    i18n("rune.hub.settings-link", "Настройки озвучки")
}

pub fn hub_discard() -> LocalizedText {
    i18n(
        "rune.hub.discard",
        "Отменить несохранённые изменения и вернуться в каталог?",
    )
}

pub fn hub_desc_f5() -> LocalizedText {
    i18n("rune.hub.desc-f5", "Клонирование голоса по короткой записи")
}

pub fn hub_desc_fish() -> LocalizedText {
    i18n("rune.hub.desc-fish", "Клонирование по записи и расшифровке")
}

pub fn hub_desc_omni() -> LocalizedText {
    i18n("rune.hub.desc-omni", "Многоязычное клонирование тембра")
}

pub fn hub_desc_silero() -> LocalizedText {
    i18n(
        "rune.hub.desc-silero",
        "Встроенные голоса · преобразование RVC",
    )
}

pub fn hub_desc_gigaam() -> LocalizedText {
    i18n("rune.hub.desc-gigaam", "Русская речь · декодеры CTC и RNNT")
}

pub fn hub_desc_whisper() -> LocalizedText {
    i18n(
        "rune.hub.desc-whisper",
        "Многоязычное распознавание Large v3",
    )
}

pub fn hub_desc_semantic() -> LocalizedText {
    i18n(
        "rune.hub.desc-semantic",
        "Векторный поиск и переранжирование",
    )
}

pub fn hub_desc_beat() -> LocalizedText {
    i18n("rune.hub.desc-beat", "Удары и первые доли тактов")
}

pub fn hub_desc_rvc() -> LocalizedText {
    i18n("rune.hub.desc-rvc", "Перенос тембра на голос персонажа")
}

pub fn settings_tab_general() -> LocalizedText {
    i18n("rune.settings.tab-general", "Общие")
}

pub fn settings_tab_language() -> LocalizedText {
    i18n("rune.settings.tab-language", "Язык")
}

pub fn settings_tab_api() -> LocalizedText {
    i18n("rune.settings.tab-api", "API")
}

pub fn settings_tab_characters() -> LocalizedText {
    i18n("rune.settings.tab-characters", "Персонажи")
}

pub fn settings_tab_voice() -> LocalizedText {
    i18n("rune.settings.tab-voice", "Озвучка")
}

pub fn settings_tab_asr() -> LocalizedText {
    i18n("rune.settings.tab-asr", "ASR")
}

pub fn settings_tab_engine() -> LocalizedText {
    i18n("rune.settings.tab-engine", "ИИ-движок")
}

pub fn settings_tab_game() -> LocalizedText {
    i18n("rune.settings.tab-game", "Игра")
}

pub fn settings_tab_models() -> LocalizedText {
    i18n("rune.settings.tab-models", "Модели")
}

pub fn settings_tab_images() -> LocalizedText {
    i18n("rune.settings.tab-images", "Изображения")
}

pub fn settings_tab_updates() -> LocalizedText {
    i18n("rune.settings.tab-updates", "Обновления")
}

pub fn settings_tab_data() -> LocalizedText {
    i18n("rune.settings.tab-data", "Сбор данных")
}

pub fn settings_privacy() -> LocalizedText {
    i18n("rune.settings.privacy", "Приватность и чат")
}

pub fn settings_hide_private() -> LocalizedText {
    i18n("rune.settings.hide-private", "Скрывать приватные данные")
}

pub fn settings_structured() -> LocalizedText {
    i18n("rune.settings.structured", "Структурированные сообщения")
}

pub fn settings_brief() -> LocalizedText {
    i18n("rune.settings.brief", "Кратко")
}

pub fn settings_visibility() -> LocalizedText {
    i18n("rune.settings.visibility", "Видимость разделов")
}

pub fn settings_visibility_hint() -> LocalizedText {
    i18n(
        "rune.settings.visibility-hint",
        "Выберите разделы, которые нужны в настройках.",
    )
}

pub fn settings_local_engine() -> LocalizedText {
    i18n("rune.settings.local-engine", "Локальный движок озвучки")
}

pub fn settings_local_model() -> LocalizedText {
    i18n("rune.settings.local-model", "Локальная модель")
}

pub fn settings_voice_set() -> LocalizedText {
    i18n("rune.settings.voice-set", "Набор озвучки персонажей")
}

pub fn settings_preload() -> LocalizedText {
    i18n("rune.settings.preload", "Автозагрузка модели")
}

pub fn settings_lazy() -> LocalizedText {
    i18n("rune.settings.lazy", "Инициализировать при запросе")
}

pub fn settings_output() -> LocalizedText {
    i18n("rune.settings.output", "Вывод и громкость")
}

pub fn settings_volume() -> LocalizedText {
    i18n("rune.settings.volume", "Громкость озвучки")
}

pub fn settings_game_voice() -> LocalizedText {
    i18n("rune.settings.game-voice", "Озвучивать в игре")
}

pub fn settings_runtime() -> LocalizedText {
    i18n("rune.settings.runtime", "Состояние модели")
}

pub fn settings_stopped() -> LocalizedText {
    i18n("rune.settings.stopped", "Воркер остановлен")
}

pub fn settings_starting() -> LocalizedText {
    i18n("rune.settings.starting", "Запуск воркера…")
}

pub fn settings_worker_running() -> LocalizedText {
    i18n("rune.settings.worker-running", "Воркер запущен")
}

pub fn settings_ready() -> LocalizedText {
    i18n("rune.settings.ready", "Модель готова")
}

pub fn settings_initialize() -> LocalizedText {
    i18n("rune.settings.initialize", "Инициализировать")
}

pub fn settings_restart() -> LocalizedText {
    i18n("rune.settings.restart", "Перезапустить")
}

pub fn settings_local() -> LocalizedText {
    i18n("rune.settings.local", "Локальная")
}

pub fn settings_no_model() -> LocalizedText {
    i18n(
        "rune.settings.no-model",
        "Нет доступных установленных моделей",
    )
}

pub fn settings_no_voice_set() -> LocalizedText {
    i18n(
        "rune.settings.no-voice-set",
        "Нет установленных наборов озвучки",
    )
}

pub fn settings_open_hub() -> LocalizedText {
    i18n("rune.settings.open-hub", "Настройки моделей в AI Hub")
}

pub fn settings_asr_title() -> LocalizedText {
    i18n("rune.settings.asr-title", "Распознавание речи")
}

pub fn settings_asr_enabled() -> LocalizedText {
    i18n("rune.settings.asr-enabled", "Использовать распознавание")
}

pub fn settings_input_mode() -> LocalizedText {
    i18n("rune.settings.input-mode", "Режим ввода")
}

pub fn settings_radio() -> LocalizedText {
    i18n("rune.settings.radio", "Рация")
}

pub fn settings_continuous() -> LocalizedText {
    i18n("rune.settings.continuous", "Непрерывный")
}

pub fn settings_push_to_talk() -> LocalizedText {
    i18n("rune.settings.push-to-talk", "По удержанию")
}

pub fn settings_instant() -> LocalizedText {
    i18n("rune.settings.instant", "Отправлять сразу")
}

pub fn settings_delayed() -> LocalizedText {
    i18n("rune.settings.delayed", "Отправлять с задержкой")
}

pub fn settings_merge() -> LocalizedText {
    i18n("rune.settings.merge", "Объединять с текстом чата")
}

pub fn settings_pause() -> LocalizedText {
    i18n("rune.settings.pause", "Пауза во время озвучки")
}

pub fn settings_saved() -> LocalizedText {
    i18n("rune.settings.saved", "Настройки сохранены")
}

pub fn settings_waiting() -> LocalizedText {
    i18n("rune.settings.waiting", "Ожидание настроек Core…")
}

pub fn settings_not_migrated() -> LocalizedText {
    i18n(
        "rune.settings.not-migrated",
        "Этот раздел пока не перенесён в Rune.",
    )
}

pub fn settings_backend_partial() -> LocalizedText {
    i18n(
        "rune.settings.backend-partial",
        "Параметры этого способа озвучки ещё не перенесены.",
    )
}

pub fn settings_failed() -> LocalizedText {
    i18n("rune.settings.failed", "Ошибка сохранения")
}

pub fn settings_json() -> LocalizedText {
    i18n("rune.settings.json", "JSON")
}
