mod api_models;
mod api_parameters;
mod api_state;
mod api_resilience;
mod api_routing;
mod asr_state;
mod assets;
mod components;
mod characters_state;
mod character_memory;
mod character_memory_graph;
mod character_history_actions;
mod character_inspector;
mod engine_state;
mod hub_fixture;
mod game_windows;
mod guide_window;
mod hub_state;
mod options;
mod resource_state;
mod pages;
mod settings_kit;
mod settings_state;
mod sandbox_messages;
mod sandbox_thumbnails;
mod sandbox_projection;
mod sandbox_state;
mod sandbox_diagnostics;
mod standard_state;
mod state;
mod strings;
mod theme;
mod voice_state;

use neuromita::{
    diagnostics::{Boundary, Outcome},
    localization::LocaleId,
    onboarding::{self, StartupState},
};
use rune::{App, AppSpec, Cx, El, el, row};
use state::{Page, State};
use theme::*;

fn view(s: &State, _: &mut Cx<State>) -> El {
    if s.onboarding.requires_consent {
        return pages::onboarding::consent(s);
    }
    if s.onboarding.requires_guide {
        return pages::onboarding::guide(s);
    }
    if s.page == Page::Sandbox {
        return pages::sandbox::view(s);
    }
    let page = match s.page {
        Page::Home => pages::home::view(s),
        Page::About => pages::about::view(s),
        Page::Settings => pages::settings::view(s),
        Page::Releases => pages::releases::view(s),
        Page::Gallery => pages::gallery::view(s),
        Page::Logs => pages::logs::view(s),
        Page::AiHub => pages::hub::view(s),
        other => pages::placeholder(s, other),
    };
    rune_kit::root(shell(s, page), std::iter::empty())
}

fn shell(s: &State, page: El) -> El {
    row()
        .key("app-shell")
        .w_full()
        .h_full()
        .fill(c(BACKGROUND))
        .child(components::sidebar(s))
        .child(el().w(1.0).h_full().fill(c(BORDER)))
        .child(
            el().key("page-host")
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .clip_rounded(0.0)
                .dissolve()
                .child(navigation_content(format!("active-page-{}", s.page.key()), page)
                    .h_full().fill(c(BACKGROUND))),
        )
}

fn navigation_content(key: String, content: El) -> El {
    let fade = rune::Curve::tween(0.22, rune::Easing::EASE_IN_OUT);
    el().key(key).w_full().min_w(0.0).min_h(0.0)
        .transition(rune::Transition::opacity())
        .transition_motion(fade, fade)
        .child(content)
}
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let options = options::Options::parse(std::env::args().skip(1).collect())?;
    let logging = neuromita::diagnostics::init().map_err(std::io::Error::other)?;
    let log_file=options.data.as_ref().map(|root|logging.attach(root)).transpose()?;
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        if let Some(location) = panic.location() {
            tracing::error!(
                target: "neuromita::diagnostics",
                file = location.file(),
                line = location.line(),
                "panic in the desktop process"
            );
        }
        previous_hook(panic);
    }));
    neuromita::diagnostics::boundary(Boundary::GuiStart, Outcome::Started);
    let onboarding = match &options.data {
        Some(root) => onboarding::startup_state(root.path())?,
        None => StartupState {
            requires_consent: false,
            requires_guide: false,
            guide_level: Default::default(),
            guide_page: 0,
        },
    };
    let mut spec = AppSpec::new("NeuroMita", (1440.0, 900.0), State::fixture, view);
    spec.fonts = &[
        include_bytes!("../../../vendor-rune/rune/assets/Inter-Regular.ttf"),
        include_bytes!("../../../vendor-rune/rune/assets/Inter-Medium.ttf"),
        include_bytes!("../../../vendor-rune/rune/assets/Inter-SemiBold.ttf"),
        include_bytes!("../../../assets/fonts/fontawesome6-solid-6.7.2.ttf"),
    ];
    spec.min_size = Some((1120.0, 680.0));
    spec.poll = Some(State::poll_resources);
    spec.families = (
        "Segoe UI Variable, Segoe UI, Arial, Arimo, Liberation Sans, Inter",
        "ui-monospace",
    );
    // Scenes are only enabled in explicit preview mode, never in the real profile.
    if options.preview {
        spec.scenes = &[
            ("home", |s| s.navigate(Page::Home)),
            ("about", |s| s.navigate(Page::About)),
            ("settings", |s| s.navigate(Page::Settings)),
            ("api-models", |s| {
                s.navigate(Page::Settings);
                s.select_settings_tab(settings_state::Tab::Section(neuromita::settings::SettingsArea::Api));
                s.api_ui.probe_result=Some(Ok(api_models::preview_models()));
                s.api_ui.refresh_model_table();
            }),
            ("english", |s| s.change_language(LocaleId::english())),
            ("sandbox", |s| s.navigate(Page::Sandbox)),
            ("asr-streaming", |s| s.preview_asr_streaming(false)),
            ("sandbox-asr-streaming", |s| s.preview_asr_streaming(true)),
            ("hub", |s| s.navigate(Page::AiHub)),
            ("consent", |s| s.onboarding.requires_consent = true),
            ("guide", |s| s.onboarding.requires_guide = true),
        ];
    }
    let fonts=spec.fonts;
    let mut app = App::new(spec).wheel_line(36.0);
    let handle = app.handle();
    let windows=game_windows::Windows::register(&mut app,handle.clone(),fonts);
    let guide_window=guide_window::GuideWindow::register(&mut app,handle.clone(),fonts);
    let args = options.rune_args.clone();
    let ready = handle.clone();
    let mut readiness_attempted = false;
    let result = app
        .args(args)
        .init(move || {
            let mut state = State::from_options(options, onboarding, handle);
            state.game_windows = Some(windows);
            state.guide_window = Some(guide_window);
            state.sync_game_windows();
            if let Some(log) = log_file {
                state.bind_resources(log);
            }
            state
        })
        .on_ready(move |_| {
            let acknowledge = ready.is_visible() && !readiness_attempted;
            readiness_attempted |= acknowledge;
            ready.update(move |state, _| {
                state.start_services();
                if acknowledge && !state.preview {
                    if let Err(error) = neuromita::updater::handoff::acknowledge_gui_ready() {
                        state.error = Some(format!("Update startup confirmation failed: {error}"));
                    }
                }
            });
        })
        .try_run();
    neuromita::diagnostics::boundary(
        Boundary::GuiFinish,
        if result.is_ok() {
            Outcome::Completed
        } else {
            Outcome::Failed
        },
    );
    result.map_err(|e| std::io::Error::other(e).into())
}
