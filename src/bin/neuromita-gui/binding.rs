use std::{
    cell::{Cell, RefCell},
    error::Error,
    path::PathBuf,
    process::Command,
    rc::Rc,
};

use neuromita::localization::{
    FallbackPolicy, LocaleId, LocalizationError, LocalizedText, Localizer, i18n,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::{
    launcher_ui::{LauncherUi, load_config},
    presenter::{
        ComponentPreview, HomePreview, LauncherAction, Page, ShellCommand, ShellPresenter,
    },
    update_check::{NativeUpdateChecker, NativeUpdateCompletion},
    view::{
        AppWindow, CaptureUi, ComponentCard, GuideContentsEntry, GuideFocusTarget,
        GuideSectionEntry, I18n, LauncherMenuAction, LocaleOption, PageId, ReleaseItem, SettingsUi,
    },
    voice::VoicePreviewMode,
};

pub fn run() -> Result<(), Box<dyn Error>> {
    let result = run_inner();
    neuromita::diagnostics::boundary(
        neuromita::diagnostics::Boundary::GuiFinish,
        if result.is_ok() {
            neuromita::diagnostics::Outcome::Completed
        } else {
            neuromita::diagnostics::Outcome::Failed
        },
    );
    result
}

#[derive(Debug, PartialEq, Eq)]
enum ScheduledShutdownError {
    Cancelled {
        shutdown: String,
    },
    PendingTransaction {
        shutdown: String,
        cancellation: String,
    },
}

fn request_scheduled_shutdown<Q, C>(
    quit: impl FnOnce() -> Result<(), Q>,
    cancel: impl FnOnce() -> Result<(), C>,
) -> Result<(), ScheduledShutdownError>
where
    Q: std::fmt::Display,
    C: std::fmt::Display,
{
    let Err(shutdown) = quit() else {
        return Ok(());
    };
    let shutdown = shutdown.to_string();
    match cancel() {
        Ok(()) => Err(ScheduledShutdownError::Cancelled { shutdown }),
        Err(cancellation) => Err(ScheduledShutdownError::PendingTransaction {
            shutdown,
            cancellation: cancellation.to_string(),
        }),
    }
}

fn run_inner() -> Result<(), Box<dyn Error>> {
    let options = Options::parse()?;
    let diagnostics = neuromita::diagnostics::init().map_err(std::io::Error::other)?;
    let root = neuromita::portable::PortableDataRoot::resolve(Some(&options.data_directory))?;
    diagnostics.attach(&root)?;
    neuromita::diagnostics::boundary(
        neuromita::diagnostics::Boundary::GuiStart,
        neuromita::diagnostics::Outcome::Started,
    );
    let mut catalog = Localizer::bundled(FallbackPolicy::EnglishThenSource)?;
    if let Some(directory) = &options.directory {
        catalog.reload_directory(directory)?;
    }
    if !catalog.contains_locale(&options.locale) {
        return Err(LocalizationError::UnknownLocale(options.locale.to_string()).into());
    }
    let mut backend = slint::BackendSelector::new().backend_name("winit".into());
    if std::env::var_os("SLINT_BACKEND").is_none() {
        backend = backend.renderer_name("femtovg".into());
    }
    backend.select()?;
    let window = AppWindow::new()?;
    let onboarding = neuromita::onboarding::startup_state(&options.data_directory)?;
    let requires_consent = onboarding.requires_consent;
    window.set_onboarding_required(requires_consent);
    window.set_onboarding_guide_visible(onboarding.requires_guide);
    let initial_code = options.locale.as_str();
    let guide_language = if initial_code == "ru" { "ru" } else { "en" };
    window.set_onboarding_language(guide_language.into());
    window.set_onboarding_eula_text(neuromita::onboarding::eula_text(guide_language).into());
    window.set_onboarding_guide_level(onboarding.guide_level.index());
    window.set_onboarding_guide_page(i32::from(onboarding.guide_page));
    update_guide(&window, i32::from(onboarding.guide_page));
    let wiki_history = Rc::new(RefCell::new(super::wiki::WikiHistory::new(initial_code)));
    super::wiki::render(&window, &wiki_history.borrow());
    let desktop = Rc::new(RefCell::new(None));
    if !requires_consent {
        *desktop.borrow_mut() = Some(super::sandbox::attach(
            &window,
            options.data_directory.clone(),
            options.model.clone(),
        )?);
    }
    let catalog = Rc::new(RefCell::new(catalog));
    let languages = catalog.clone();
    window
        .global::<I18n>()
        .on_lookup(translation_lookup(catalog.clone()));
    let launcher = Rc::new(RefCell::new(LauncherUi::new(
        load_config(
            options.unity_directory.as_deref(),
            options.launcher_config.as_deref(),
        )?,
        window.as_weak(),
    )?));
    let presenter = Rc::new(RefCell::new(ShellPresenter::new(
        HomePreview::runtime(),
        options.locale,
    )));
    if options.voice_preview.is_some() || options.asr_preview {
        presenter
            .borrow_mut()
            .dispatch(ShellCommand::Navigate(Page::Settings));
    } else if options.sandbox {
        presenter
            .borrow_mut()
            .dispatch(ShellCommand::Navigate(Page::Sandbox));
    }
    window.set_version(format!("v{}", neuromita::version::VERSION).into());
    window.set_releases(ModelRc::new(VecModel::<ReleaseItem>::default()));
    render(&window, &presenter.borrow(), &catalog.borrow());
    if let Some(mode) = options.voice_preview {
        super::voice::preview(&window, mode);
    }
    if options.asr_preview {
        super::asr::preview(&window);
    }

    let reopen_guide_directory = options.data_directory.clone();
    let weak = window.as_weak();
    let dispatch = Rc::new(move |command| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let mut presenter = presenter.borrow_mut();
        let command = if matches!(command, ShellCommand::ReloadTranslations) {
            if let Some(directory) = &options.directory {
                let mut candidate = catalog.borrow().clone();
                match candidate.reload_directory(directory).and_then(|()| {
                    if candidate.contains_locale(presenter.locale()) {
                        Ok(())
                    } else {
                        Err(LocalizationError::UnknownLocale(
                            presenter.locale().to_string(),
                        ))
                    }
                }) {
                    Ok(()) => {
                        *catalog.borrow_mut() = candidate;
                        ShellCommand::TranslationsReloaded
                    }
                    Err(error) => ShellCommand::LocalizationFailed(error.to_string()),
                }
            } else {
                ShellCommand::ReloadTranslations
            }
        } else {
            command
        };
        let command = match command {
            ShellCommand::SelectLanguage(locale) if !catalog.borrow().contains_locale(&locale) => {
                ShellCommand::LocalizationFailed(
                    LocalizationError::UnknownLocale(locale.to_string()).to_string(),
                )
            }
            command => command,
        };
        presenter.dispatch(command);
        render(&window, &presenter, &catalog.borrow());
    });
    let reopen_window = window.as_weak();
    window.on_onboarding_guide_reopen(move || {
        let Some(window) = reopen_window.upgrade() else {
            return;
        };
        match neuromita::onboarding::guide_reopen_position(&reopen_guide_directory) {
            Ok((level, page)) => {
                reset_guide_image_view(&window);
                sync_guide_position(&window, level, page);
                window.set_onboarding_guide_visible(true);
            }
            Err(error) => window.set_notice(format!("Cannot open Guide: {error}").into()),
        }
    });
    let wiki_window = window.as_weak();
    let wiki_controller = wiki_history.clone();
    window.on_wiki_open_article(move |id| {
        let Some(window) = wiki_window.upgrade() else {
            return;
        };
        let mut history = wiki_controller.borrow_mut();
        if history.open(&id) {
            super::wiki::render(&window, &history);
        } else {
            window.set_notice(format!("Unknown Wiki article: {id}").into());
        }
    });
    let wiki_window = window.as_weak();
    let wiki_controller = wiki_history.clone();
    window.on_wiki_back(move || {
        if let Some(window) = wiki_window.upgrade() {
            let mut history = wiki_controller.borrow_mut();
            history.back();
            super::wiki::render(&window, &history);
        }
    });
    let wiki_window = window.as_weak();
    let wiki_controller = wiki_history.clone();
    window.on_wiki_forward(move || {
        if let Some(window) = wiki_window.upgrade() {
            let mut history = wiki_controller.borrow_mut();
            history.forward();
            super::wiki::render(&window, &history);
        }
    });
    let wiki_window = window.as_weak();
    let wiki_controller = wiki_history.clone();
    window.on_wiki_change_language(move |code| {
        if let Some(window) = wiki_window.upgrade() {
            let mut history = wiki_controller.borrow_mut();
            if history.set_language(&code) {
                super::wiki::render(&window, &history);
            }
        }
    });
    let wiki_window = window.as_weak();
    let wiki_controller = wiki_history.clone();
    window.on_wiki_open_link(move |url| {
        use neuromita::onboarding::wiki::{self, WikiLink};
        let Some(window) = wiki_window.upgrade() else {
            return;
        };
        match wiki::resolve_link(&url) {
            Ok(WikiLink::Article { id, anchor }) => {
                let mut history = wiki_controller.borrow_mut();
                history.open_with_anchor(id, anchor);
                if !super::wiki::render_to_anchor(&window, &history, anchor) {
                    window.set_notice(
                        format!("Unknown Wiki anchor: {}", anchor.unwrap_or_default()).into(),
                    );
                }
            }
            Ok(WikiLink::SamePageAnchor(anchor)) => {
                let mut history = wiki_controller.borrow_mut();
                let article = history.current();
                history.open_with_anchor(article, Some(anchor));
                if !super::wiki::render_to_anchor(&window, &history, Some(anchor)) {
                    window.set_notice(format!("Unknown Wiki anchor: {anchor}").into());
                }
            }
            Ok(WikiLink::AppHome) => window.invoke_navigate(PageId::Home),
            Ok(WikiLink::AppLogs) => window.invoke_navigate(PageId::Logs),
            Ok(WikiLink::AppSandbox) => window.invoke_navigate(PageId::Sandbox),
            Ok(WikiLink::AppSettings) => window.invoke_navigate(PageId::Settings),
            Ok(WikiLink::AppSettingsSection(target)) => {
                let (section, open_rag) = wiki_settings_section(target);
                let settings = window.global::<SettingsUi>();
                settings.set_section(section);
                if open_rag {
                    settings.set_models_rag_open(true);
                }
                window.invoke_navigate(PageId::Settings);
            }
            Ok(WikiLink::External(link)) => window.invoke_external_link(link.into()),
            Err(error) => {
                window.set_notice(format!("Wiki link unsupported: {error:?}").into());
            }
        }
    });
    let retry_window = window.as_weak();
    let retry_runtime = desktop.clone();
    window.on_onboarding_guide_retry(move || {
        let Some(window) = retry_window.upgrade() else {
            return;
        };
        if !window.get_onboarding_guide_save_failed() || window.get_onboarding_guide_saving() {
            return;
        }
        let runtime = retry_runtime.borrow();
        let Some(runtime) = runtime.as_ref() else {
            window.set_notice("Cannot retry Guide saving without Core".into());
            return;
        };
        let request_id = window
            .get_onboarding_guide_request_id()
            .checked_add(1)
            .unwrap_or(1);
        match runtime
            .commands
            .try_send(super::runtime::Command::RetryGuideChange {
                request_id: request_id as u64,
            }) {
            Ok(()) => {
                window.set_onboarding_guide_request_id(request_id);
                window.set_onboarding_guide_saving(true);
            }
            Err(error) => window.set_notice(format!("Cannot retry Guide saving: {error}").into()),
        }
    });
    let guide_window = window.as_weak();
    let guide_runtime = desktop.clone();
    window.on_onboarding_guide_navigate(move |index| {
        let Some(window) = guide_window.upgrade() else {
            return;
        };
        if window.get_onboarding_guide_saving() {
            return;
        }
        let level = neuromita::onboarding::guide::GuideLevel::from_index(
            window.get_onboarding_guide_level(),
        );
        let page = index.clamp(0, (neuromita::onboarding::guide::count(level) - 1) as i32) as u8;
        if i32::from(page) == window.get_onboarding_guide_page() {
            return;
        }
        let runtime = guide_runtime.borrow();
        queue_guide_change(
            &window,
            runtime.as_ref(),
            neuromita::onboarding::GuideChange::Page(page),
        );
    });
    let guide_window = window.as_weak();
    let guide_runtime = desktop.clone();
    window.on_onboarding_guide_finish(move || {
        let Some(window) = guide_window.upgrade() else {
            return;
        };
        if window.get_onboarding_guide_saving() {
            return;
        }
        let runtime = guide_runtime.borrow();
        queue_guide_change(
            &window,
            runtime.as_ref(),
            neuromita::onboarding::GuideChange::Complete,
        );
    });
    let guide_window = window.as_weak();
    window.on_onboarding_guide_select_step(move |number| {
        let Some(window) = guide_window.upgrade() else {
            return;
        };
        set_guide_focus(&window, number);
    });
    let guide_window = window.as_weak();
    window.on_onboarding_guide_select_image_mode(move |mode| {
        if let Some(window) = guide_window.upgrade()
            && (0..=2).contains(&mode)
        {
            window.set_onboarding_guide_sizing_mode(mode);
            window.set_onboarding_guide_zoom(1.0);
            window.set_onboarding_guide_pan_x(0.0);
            window.set_onboarding_guide_pan_y(0.0);
        }
    });
    let guide_window = window.as_weak();
    window.on_onboarding_guide_link_activated(move |link| {
        let Some(window) = guide_window.upgrade() else {
            return;
        };
        use neuromita::onboarding::guide::{self, GuideLevel};
        let level = GuideLevel::from_index(window.get_onboarding_guide_level());
        let Some(page) = guide::page(level, window.get_onboarding_guide_page() as usize) else {
            return;
        };
        if let Some(number) = page.step_from_link(&link) {
            set_guide_focus(&window, i32::from(number));
        }
    });
    let guide_window = window.as_weak();
    let guide_runtime = desktop.clone();
    window.on_onboarding_guide_select_level(move |index| {
        let Some(window) = guide_window.upgrade() else {
            return;
        };
        if window.get_onboarding_guide_saving() {
            return;
        }
        let level = neuromita::onboarding::guide::GuideLevel::from_index(index);
        if level.index() == window.get_onboarding_guide_level() {
            return;
        }
        let runtime = guide_runtime.borrow();
        queue_guide_change(
            &window,
            runtime.as_ref(),
            neuromita::onboarding::GuideChange::Level(level),
        );
    });
    let language_window = window.as_weak();
    let language_runtime = desktop.clone();
    window.on_onboarding_language_selected(move |code| {
        let Some(window) = language_window.upgrade() else {
            return;
        };
        if window.get_onboarding_guide_saving() {
            return;
        }
        let language = match code.as_str() {
            "ru" => neuromita::settings::Language::Russian,
            "en" => neuromita::settings::Language::English,
            _ => {
                window.set_notice("Unsupported Guide language".into());
                return;
            }
        };
        if !window.get_onboarding_required() {
            if window.get_onboarding_language() == code {
                return;
            }
            let runtime = language_runtime.borrow();
            queue_guide_change(
                &window,
                runtime.as_ref(),
                neuromita::onboarding::GuideChange::Language(language),
            );
            return;
        }
        if window.get_onboarding_language() != code {
            reset_guide_image_view(&window);
        }
        window.set_onboarding_language(code.clone());
        window.set_onboarding_eula_text(neuromita::onboarding::eula_text(&code).into());
        update_guide(&window, window.get_onboarding_guide_page());
    });
    let accept_window = window.as_weak();
    let accept_directory = options.data_directory.clone();
    let accept_model = options.model.clone();
    let accept_desktop = desktop.clone();
    let accept_dispatch = dispatch.clone();
    window.on_onboarding_accept(move || {
        let Some(window) = accept_window.upgrade() else {
            return;
        };
        let code = window.get_onboarding_language();
        if let Err(error) = neuromita::onboarding::accept(&accept_directory, &code) {
            window.set_notice(format!("Не удалось сохранить согласие: {error}").into());
            return;
        }
        window.set_onboarding_required(false);
        update_guide(&window, 0);
        window.set_onboarding_guide_visible(true);
        match super::sandbox::attach(&window, accept_directory.clone(), accept_model.clone()) {
            Ok(runtime) => {
                *accept_desktop.borrow_mut() = Some(runtime);
            }
            Err(error) => window.set_notice(error.to_string().into()),
        }
        if let Ok(locale) = LocaleId::new(&code) {
            accept_dispatch(ShellCommand::SelectLanguage(locale));
        }
    });
    let reject_window = window.as_weak();
    window.on_onboarding_reject(move || {
        if let Err(error) = slint::quit_event_loop()
            && let Some(window) = reject_window.upgrade()
        {
            window.set_notice(format!("Cannot exit after EULA rejection: {error}").into());
        }
    });
    let handler = dispatch.clone();
    let nav_window = window.as_weak();
    window.on_navigate(move |page| {
        if page != PageId::Sandbox
            && let Some(window) = nav_window.upgrade()
            && window.global::<CaptureUi>().get_open()
        {
            let capture = window.global::<CaptureUi>();
            capture.invoke_discard();
            capture.set_open(false);
        }
        handler(ShellCommand::Navigate(from_view(page)));
        if page == PageId::Releases
            && let Some(window) = nav_window.upgrade()
            && !window.get_release_loading()
            && window.get_release_prereleases().row_count() == 0
            && window.get_release_releases().row_count() == 0
            && window.get_release_error().is_empty()
        {
            window.invoke_releases_refresh();
        }
    });
    let handler = dispatch.clone();
    window.on_apply_language(move |code| {
        handler(match LocaleId::new(&code) {
            Ok(locale) => ShellCommand::SelectLanguage(locale),
            Err(error) => ShellCommand::LocalizationFailed(error.to_string()),
        })
    });
    let handler = dispatch.clone();
    let language_runtime = desktop.clone();
    let language_window = window.as_weak();
    window.on_language_selected(move |code| {
        let Ok(locale) = LocaleId::new(&code) else {
            handler(ShellCommand::LocalizationFailed(format!(
                "Invalid locale: {code}"
            )));
            return;
        };
        if !languages.borrow().contains_locale(&locale) {
            handler(ShellCommand::LocalizationFailed(format!(
                "Unknown locale: {code}"
            )));
            return;
        }
        let runtime = language_runtime.borrow();
        if let Some(runtime) = runtime.as_ref() {
            let language = neuromita::settings::Language::from_locale(locale);
            if let Err(error) = runtime
                .commands
                .try_send(super::runtime::Command::SetInterfaceLanguage(language))
            {
                handler(ShellCommand::LocalizationFailed(error.to_string()));
            }
        } else if let Some(window) = language_window.upgrade()
            && window.get_onboarding_required()
        {
            window.invoke_onboarding_language_selected(code);
        }
    });
    let handler = dispatch.clone();
    window.on_reload_translations(move || handler(ShellCommand::ReloadTranslations));
    let handler = dispatch.clone();
    window.on_toggle_backend(move || handler(ShellCommand::ToggleBackend));
    let handler = dispatch.clone();
    window.on_toggle_client(move || handler(ShellCommand::ToggleClient));
    let handler = dispatch.clone();
    let launcher_for_play = launcher.clone();
    let play_window = window.as_weak();
    window.on_play(move || {
        if let Some(window) = play_window.upgrade()
            && !window.get_game_running()
            && !window.get_game_running_external()
            && window.get_backend_selected()
            && !window.get_native_update_version().is_empty()
        {
            window.invoke_launcher_action(LauncherMenuAction::InstallNativeUpdate);
            return;
        }
        let notice = launcher_for_play.borrow_mut().toggle_play();
        handler(ShellCommand::LauncherFeedback(notice));
    });
    let sources = neuromita::download_sources::DownloadSources::open(root.path())?;
    let update_checker = Rc::new(NativeUpdateChecker::new(
        &window,
        sources.active().application_repository.clone(),
    ));
    let finished_checker = update_checker.clone();
    let update_handler = dispatch.clone();
    let install_directory = root.path().to_path_buf();
    let update_window = window.as_weak();
    let automatic_check = Rc::new(Cell::new(false));
    let finishing_automatic_check = automatic_check.clone();
    window.on_native_update_finished(move || {
        let Some(completion) = finished_checker.take_result() else {
            return;
        };
        if let NativeUpdateCompletion::Checked(Ok(status)) = &completion
            && let Some(window) = update_window.upgrade()
        {
            let version = match status {
                neuromita::updater::check::NativeUpdateResult::Available { tag, .. } => {
                    tag.strip_prefix(['v', 'V']).unwrap_or(tag)
                }
                _ => "",
            };
            window.set_native_update_version(version.into());
        }
        if finishing_automatic_check.replace(false) {
            return;
        }
        if let NativeUpdateCompletion::InstallPrepared(Ok(
            neuromita::updater::install::NativeInstallOutcome::Prepared { .. },
        )) = &completion
        {
            let handoff = neuromita::portable::PortableDataRoot::resolve(Some(&install_directory))
                .map_err(|error| error.to_string())
                .and_then(|data_root| {
                    neuromita::updater::install::schedule_prepared_native_update(&data_root)
                        .map_err(|error| error.to_string())?;
                    update_handler(ShellCommand::LauncherFeedback(
                        super::update_check::handoff_notice(),
                    ));
                    Ok(request_scheduled_shutdown(slint::quit_event_loop, || {
                        neuromita::updater::install::cancel_scheduled_native_update(&data_root)
                    }))
                });
            let notice = match handoff {
                Ok(Ok(())) => None,
                Ok(Err(ScheduledShutdownError::Cancelled { shutdown })) => {
                    Some(super::update_check::handoff_cancelled_notice(shutdown))
                }
                Ok(Err(ScheduledShutdownError::PendingTransaction {
                    shutdown,
                    cancellation,
                })) => Some(super::update_check::handoff_pending_notice(
                    shutdown,
                    cancellation,
                )),
                Err(error) => Some(super::update_check::install_error_notice(error)),
            };
            if let Some(notice) = notice {
                update_handler(ShellCommand::LauncherFeedback(notice));
            }
        } else {
            update_handler(ShellCommand::LauncherFeedback(
                super::update_check::completion_notice(completion),
            ));
        }
    });
    let handler = dispatch.clone();
    let launcher_for_action = launcher.clone();
    let download_directory = root.path().to_path_buf();
    automatic_check.set(update_checker.check().is_ok());
    window.on_launcher_action(move |action| {
        let action = launcher_action(action);
        match action {
            LauncherAction::CheckUpdates => {
                let notice = match update_checker.check() {
                    Ok(()) => super::update_check::started_notice(),
                    Err(error) => super::update_check::start_error_notice(error),
                };
                handler(ShellCommand::LauncherFeedback(notice));
            }
            LauncherAction::DownloadNativeUpdate => {
                let notice = match update_checker.download(download_directory.clone()) {
                    Ok(()) => super::update_check::download_started_notice(),
                    Err(error) => super::update_check::start_error_notice(error),
                };
                handler(ShellCommand::LauncherFeedback(notice));
            }
            LauncherAction::InstallNativeUpdate => {
                let notice = match update_checker.install(download_directory.clone()) {
                    Ok(()) => super::update_check::install_started_notice(),
                    Err(error) => super::update_check::start_error_notice(error),
                };
                handler(ShellCommand::LauncherFeedback(notice));
            }
            LauncherAction::OpenUnityFolder => {
                let notice = launcher_for_action.borrow().open_location();
                handler(ShellCommand::LauncherFeedback(notice));
            }
            action => handler(ShellCommand::Launcher(action)),
        }
    });
    let handler = dispatch.clone();
    window.on_social_selected(move |name| handler(ShellCommand::Social(name.into())));
    window.on_dismiss_notice(move || dispatch(ShellCommand::DismissNotice));
    let link_window = window.as_weak();
    window.on_external_link(move |url| {
        if let Err(error) = open_project_url(&url)
            && let Some(window) = link_window.upgrade()
        {
            window.set_notice(error.into());
        }
    });
    let readiness_window = window.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(800), move || {
        if let Some(window) = readiness_window.upgrade()
            && window.window().is_visible()
            && let Err(error) = neuromita::updater::handoff::acknowledge_gui_ready()
        {
            window.set_notice(format!("Update startup confirmation failed: {error}").into());
        }
    });
    let result = window.run();
    let shutdown = launcher.borrow_mut().shutdown();
    result?;
    shutdown.map_err(std::io::Error::other)?;
    Ok(())
}

fn queue_guide_change(
    window: &AppWindow,
    runtime: Option<&super::runtime::DesktopRuntime>,
    change: neuromita::onboarding::GuideChange,
) {
    if window.get_onboarding_guide_saving() {
        return;
    }
    if window.get_onboarding_guide_save_failed() {
        window.set_notice("Retry the previous Guide save before changing anything else".into());
        return;
    }
    let Some(runtime) = runtime else {
        window.set_notice("Guide changes require a running Core".into());
        return;
    };
    let request_id = window
        .get_onboarding_guide_request_id()
        .checked_add(1)
        .unwrap_or(1);
    match runtime
        .commands
        .try_send(super::runtime::Command::ChangeGuide {
            request_id: request_id as u64,
            change,
        }) {
        Ok(()) => {
            window.set_onboarding_guide_request_id(request_id);
            window.set_onboarding_guide_saving(true);
        }
        Err(error) => {
            window.set_notice(format!("Cannot queue Guide change: {error}").into());
        }
    }
}

pub(super) fn sync_guide_position(
    window: &AppWindow,
    level: neuromita::onboarding::guide::GuideLevel,
    page: u8,
) {
    use neuromita::onboarding::guide;

    let level_changed = window.get_onboarding_guide_level() != level.index();
    if level_changed {
        window.set_onboarding_guide_level(level.index());
        reset_guide_image_view(window);
    }
    let page = i32::from(page).min((guide::count(level) - 1) as i32);
    if level_changed || window.get_onboarding_guide_page() != page {
        update_guide(window, page);
    }
}

pub(super) fn reset_guide_image_view(window: &AppWindow) {
    window.set_onboarding_guide_sizing_mode(0);
    window.set_onboarding_guide_zoom(1.0);
    window.set_onboarding_guide_pan_x(0.0);
    window.set_onboarding_guide_pan_y(0.0);
    window.set_onboarding_guide_focus_step(0);
    window.set_onboarding_guide_focus_x(0.5);
    window.set_onboarding_guide_focus_y(0.5);
}

fn set_guide_focus(window: &AppWindow, number: i32) {
    use neuromita::onboarding::guide::{self, GuideLevel};

    let level = GuideLevel::from_index(window.get_onboarding_guide_level());
    let Some(page) = guide::page(level, window.get_onboarding_guide_page() as usize) else {
        return;
    };
    let chosen = u8::try_from(number).ok().and_then(|number| {
        page.focus_steps()
            .iter()
            .find(|target| target.number == number)
    });
    match chosen {
        Some(step) => {
            window.set_onboarding_guide_pan_x(0.0);
            window.set_onboarding_guide_pan_y(0.0);
            window.set_onboarding_guide_focus_step(i32::from(step.number));
            window.set_onboarding_guide_focus_x(step.rect.left + step.rect.width / 2.0);
            window.set_onboarding_guide_focus_y(step.rect.top + step.rect.height / 2.0);
            window.set_onboarding_guide_zoom(window.get_onboarding_guide_zoom().max(1.35));
        }
        None => {
            window.set_onboarding_guide_focus_step(0);
            window.set_onboarding_guide_focus_x(0.5);
            window.set_onboarding_guide_focus_y(0.5);
        }
    }
}

pub(super) fn update_guide(window: &AppWindow, requested_index: i32) {
    use neuromita::onboarding::guide::{self, GuideLevel};

    let level = GuideLevel::from_index(window.get_onboarding_guide_level());
    let count = guide::count(level);
    let index = requested_index.clamp(0, (count - 1) as i32);
    let page = guide::page(level, index as usize).expect("guide has a visible page");
    let language = window.get_onboarding_language();
    if window.get_onboarding_guide_page() != index {
        reset_guide_image_view(window);
    }
    window.set_onboarding_guide_count(count as i32);
    window.set_onboarding_guide_page(index);
    window.set_onboarding_guide_title(page.title(&language).into());
    window.set_onboarding_guide_description(page.description(&language).into());
    window.set_onboarding_guide_description_rich(
        slint::StyledText::from_markdown(&page.description_markdown(&language))
            .expect("static Guide description Markdown must be valid"),
    );
    window.set_onboarding_guide_image(page.image_key.into());
    window.set_onboarding_guide_wiki_target(page.wiki_target.unwrap_or_default().into());
    let crop = page.image_crop();
    window.set_onboarding_guide_crop_left(crop.left);
    window.set_onboarding_guide_crop_top(crop.top);
    window.set_onboarding_guide_crop_right(crop.right);
    window.set_onboarding_guide_crop_bottom(crop.bottom);
    let targets = page
        .focus_steps()
        .iter()
        .map(|step| GuideFocusTarget {
            number: i32::from(step.number),
            left: step.rect.left,
            top: step.rect.top,
            width: step.rect.width,
            height: step.rect.height,
        })
        .collect::<Vec<_>>();
    window.set_onboarding_guide_targets(ModelRc::new(VecModel::from(targets)));
    let sections = guide::sections(level)
        .into_iter()
        .map(|section| GuideSectionEntry {
            first: section.first_index as i32,
            last: section.last_index as i32,
            title: section.kind.title(&language).into(),
        })
        .collect::<Vec<_>>();
    window.set_onboarding_guide_sections(ModelRc::new(VecModel::from(sections)));
    let contents = guide::pages(level)
        .enumerate()
        .map(|(index, page)| GuideContentsEntry {
            index: index as i32,
            title: page.title(&language).into(),
            section: page.section().title(&language).into(),
        })
        .collect::<Vec<_>>();
    window.set_onboarding_guide_contents(ModelRc::new(VecModel::from(contents)));
}

fn render(window: &AppWindow, presenter: &ShellPresenter, catalog: &Localizer) {
    let localize =
        |text: &LocalizedText| display_translation(catalog.resolve(presenter.locale(), text));
    let translations = window.global::<I18n>();
    translations.set_locale(presenter.locale().as_str().into());
    if !window.get_onboarding_required() {
        if !window.get_onboarding_guide_visible() {
            let locale = presenter.locale().as_str();
            if window.get_onboarding_language().as_str() != locale {
                window.set_onboarding_language(locale.into());
                reset_guide_image_view(window);
            }
        }
        update_guide(window, window.get_onboarding_guide_page());
    }
    translations.set_revision((catalog.revision() % i32::MAX as u64) as i32);
    let languages = catalog
        .languages()
        .into_iter()
        .map(|language| LocaleOption {
            code: language.locale.as_str().into(),
            name: language.name.into(),
        })
        .collect::<Vec<_>>();
    translations.set_languages(ModelRc::new(VecModel::from(languages)));
    window.set_page(to_view(presenter.page()));
    window.set_page_title(localize(&presenter.page().title()));
    window.set_backend(component_card(&presenter.home().backend, &localize));
    window.set_client(component_card(&presenter.home().client, &localize));
    let (backend, client) = presenter.selections();
    window.set_backend_selected(backend);
    window.set_client_selected(client);
    window.set_notice(presenter.notice().map(localize).unwrap_or_default());
}

fn component_card(
    preview: &ComponentPreview,
    localize: &impl Fn(&LocalizedText) -> SharedString,
) -> ComponentCard {
    ComponentCard {
        title: localize(&preview.kind.title()).to_uppercase().into(),
        value: localize(
            &i18n("launcher.component.installed", "Установлен v{ver}").arg("ver", preview.version),
        ),
        update: preview.update.into(),
    }
}

fn display_translation(result: Result<String, LocalizationError>) -> SharedString {
    match result {
        Ok(text) => text.into(),
        Err(error) => {
            tracing::error!(%error, "localization failed");
            format!("⟦{error}⟧").into()
        }
    }
}

fn translation_lookup(
    catalog: Rc<RefCell<Localizer>>,
) -> impl Fn(SharedString, i32, SharedString, SharedString) -> SharedString {
    move |code, _revision, id, source| {
        let result = LocaleId::new(&code)
            .and_then(|locale| catalog.borrow().resolve(&locale, &i18n(&id, &source)));
        display_translation(result)
    }
}

struct Options {
    directory: Option<PathBuf>,
    locale: LocaleId,
    data_directory: PathBuf,
    model: Option<String>,
    sandbox: bool,
    voice_preview: Option<VoicePreviewMode>,
    asr_preview: bool,
    unity_directory: Option<PathBuf>,
    launcher_config: Option<PathBuf>,
}

impl Options {
    fn parse() -> Result<Self, Box<dyn Error>> {
        let mut options = Self {
            directory: None,
            locale: LocaleId::russian(),
            data_directory: PathBuf::new(),
            model: None,
            sandbox: false,
            voice_preview: None,
            asr_preview: false,
            unity_directory: None,
            launcher_config: None,
        };
        let mut explicit_data_directory: Option<PathBuf> = None;
        let mut explicit_language = false;
        let mut arguments = std::env::args_os().skip(1);
        while let Some(argument) = arguments.next() {
            match argument.to_str() {
                Some("--sandbox") => options.sandbox = true,
                Some("--asr-preview") => options.asr_preview = true,
                Some("--voice-preview") => {
                    let mode = arguments.next().ok_or("--voice-preview requires a mode")?;
                    options.voice_preview = Some(VoicePreviewMode::parse(
                        mode.to_str().ok_or("voice preview mode must be UTF-8")?,
                    )?);
                }
                Some("--unity-dir") => {
                    options.unity_directory = Some(
                        arguments
                            .next()
                            .ok_or("--unity-dir requires a path")?
                            .into(),
                    );
                }
                Some("--launcher-config") => {
                    options.launcher_config = Some(
                        arguments
                            .next()
                            .ok_or("--launcher-config requires a path")?
                            .into(),
                    );
                }
                Some("--model") => {
                    options.model = Some(
                        arguments
                            .next()
                            .ok_or("--model requires a model identifier")?
                            .into_string()
                            .map_err(|_| "model must be UTF-8")?,
                    )
                }
                Some("--data-dir") => {
                    let directory = arguments.next().ok_or("--data-dir requires a path")?;
                    if directory.is_empty() {
                        return Err("--data-dir must not be empty".into());
                    }
                    explicit_data_directory = Some(directory.into());
                }
                Some("--translations-dir") => {
                    options.directory = Some(
                        arguments
                            .next()
                            .ok_or("--translations-dir requires a path")?
                            .into(),
                    )
                }
                Some("--language") => {
                    explicit_language = true;
                    options.locale = LocaleId::new(
                        arguments
                            .next()
                            .ok_or("--language requires a locale code")?
                            .to_str()
                            .ok_or("locale code must be UTF-8")?,
                    )?
                }
                _ => {
                    return Err(
                        format!("unknown GUI argument: {}", argument.to_string_lossy()).into(),
                    );
                }
            }
        }
        let root = neuromita::portable::PortableDataRoot::from_executable(
            &std::env::current_exe()?,
            explicit_data_directory.as_deref(),
            None,
        )?;
        root.ensure_writable()?;
        options.data_directory = root.path().to_path_buf();
        if !explicit_language {
            let path = options.data_directory.join("settings.json");
            if path.try_exists()? {
                use neuromita::settings::{JsonSettingsRepository, SettingsRepository};
                let stored = JsonSettingsRepository::new(path).load()?;
                options.locale = stored.settings.interface.language.locale();
            }
        }
        Ok(options)
    }
}

fn launcher_action(action: LauncherMenuAction) -> LauncherAction {
    match action {
        LauncherMenuAction::CheckUpdates => LauncherAction::CheckUpdates,
        LauncherMenuAction::DownloadNativeUpdate => LauncherAction::DownloadNativeUpdate,
        LauncherMenuAction::InstallNativeUpdate => LauncherAction::InstallNativeUpdate,
        LauncherMenuAction::InstallUnity => LauncherAction::InstallUnity,
        LauncherMenuAction::VerifyUnity => LauncherAction::VerifyUnity,
        LauncherMenuAction::OpenUnityFolder => LauncherAction::OpenUnityFolder,
        LauncherMenuAction::UpdateSettings => LauncherAction::UpdateSettings,
    }
}
fn wiki_settings_section(target: neuromita::onboarding::wiki::WikiSettingsSection) -> (i32, bool) {
    use neuromita::onboarding::wiki::WikiSettingsSection;
    match target {
        WikiSettingsSection::Api => (1, false),
        WikiSettingsSection::Characters => (2, false),
        WikiSettingsSection::Voice => (3, false),
        WikiSettingsSection::Language => (4, false),
        WikiSettingsSection::Microphone => (5, false),
        WikiSettingsSection::Models => (8, false),
        WikiSettingsSection::ModelsRag => (8, true),
        WikiSettingsSection::Screen => (9, false),
    }
}

fn from_view(page: PageId) -> Page {
    match page {
        PageId::Home => Page::Home,
        PageId::Settings => Page::Settings,
        PageId::Sandbox => Page::Sandbox,
        PageId::AiHub => Page::AiHub,
        PageId::Releases => Page::Releases,
        PageId::Gallery => Page::Gallery,
        PageId::Wiki => Page::Wiki,
        PageId::Logs => Page::Logs,
        PageId::About => Page::About,
    }
}
fn to_view(page: Page) -> PageId {
    match page {
        Page::Home => PageId::Home,
        Page::Settings => PageId::Settings,
        Page::Sandbox => PageId::Sandbox,
        Page::AiHub => PageId::AiHub,
        Page::Releases => PageId::Releases,
        Page::Gallery => PageId::Gallery,
        Page::Wiki => PageId::Wiki,
        Page::Logs => PageId::Logs,
        Page::About => PageId::About,
    }
}

#[cfg(test)]
#[path = "binding_tests.rs"]
mod tests;

fn open_project_url(url: &str) -> Result<(), String> {
    let permitted = [
        "https://github.com/Atm4x/NeuroMita",
        "https://github.com/Atm4x/neuromita-rust",
    ];
    if !permitted
        .iter()
        .any(|base| url == *base || url.starts_with(&format!("{base}/")))
    {
        return Err("Недопустимая ссылка на внешний ресурс".into());
    }
    open_external_url(url)
}

pub(super) fn open_external_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("explorer.exe");
        command.arg(url);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(url);
        command
    };
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(url);
        command
    };
    command
        .spawn()
        .map_err(|error| format!("Не удалось открыть ссылку: {error}"))?;
    Ok(())
}
