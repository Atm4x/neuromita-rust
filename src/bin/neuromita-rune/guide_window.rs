//! The manual guide is a nonmodal window; onboarding and durable settings stay in State/Core.
use super::{
    pages::onboarding::{GuideAction, GuideSnapshot, guide_logo, guide_view},
    state::State,
    theme::{BACKGROUND, c},
};
use rune::{App, AppHandle, AppSpec, Cx, El, Image, WindowOptions, WindowSpec, el};
use std::sync::Arc;

pub(super) struct GuideWindow {
    generation: u64,
    snapshot: Option<GuideSnapshot>,
    logo: Option<Image>,
    sink: Option<Arc<dyn Fn(u64, GuideAction) + Send + Sync>>,
}

impl GuideWindow {
    fn empty() -> Self {
        Self { generation: 0, snapshot: None, logo: None, sink: None }
    }
    #[cfg(test)]
    pub(super) fn fixture(s: &State, generation: u64, sink: impl Fn(u64, GuideAction) + Send + Sync + 'static) -> Self {
        Self {
            generation,
            snapshot: Some(GuideSnapshot::from_state(s, true)),
            logo: Some(s.assets.logo.clone()),
            sink: Some(Arc::new(sink)),
        }
    }
    fn send(&mut self, action: GuideAction) {
        if let Some(sink) = &self.sink { sink(self.generation, action); }
    }
    pub(super) fn register(app: &mut App<State>, main: AppHandle<State>, fonts: &'static [&'static [u8]]) -> AppHandle<Self> {
        let mut spec = AppSpec::new("NeuroMita · Guide", (1180.0, 820.0), Self::empty, view);
        spec.fonts = fonts;
        spec.min_size = Some((820.0, 560.0));
        spec.families = ("Segoe UI Variable, Segoe UI, Arial, Arimo, Liberation Sans, Inter", "ui-monospace");
        let (handle, _) = app.window(WindowSpec::new("guide-window", spec)
            .options(WindowOptions { visible: false, ..Default::default() })
            .on_close(|window, _| window.send(GuideAction::Close)));
        handle.update(move |window, _| {
            window.sink = Some(Arc::new(move |generation, action| {
                main.update(move |s, _| s.guide_window_action(generation, action));
            }));
        });
        handle
    }
    pub(super) fn project(&mut self, generation: u64, snapshot: GuideSnapshot, logo: Image) -> bool {
        let changed = self.generation != generation || self.snapshot.as_ref() != Some(&snapshot);
        self.generation = generation;
        self.snapshot = Some(snapshot);
        self.logo = Some(logo);
        changed
    }
}

pub(super) fn view(window: &GuideWindow, _: &mut Cx<GuideWindow>) -> El {
    match &window.snapshot {
        Some(snapshot) => guide_view(snapshot, guide_logo(window.logo.as_ref()), GuideWindow::send),
        None => el().w_full().h_full().fill(c(BACKGROUND)),
    }
}
