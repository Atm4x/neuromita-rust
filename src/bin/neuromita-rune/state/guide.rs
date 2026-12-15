#[cfg(test)]
use super::Page;
use super::State;
use super::super::{guide_window::GuideWindow, pages::onboarding::{GuideAction, GuideSnapshot}};
use crate::desktop_common::contracts::Command;
use neuromita::onboarding::{self, GuideChange};
use rune::AppHandle;

struct ManualSession {
    generation: u64,
    page: u8,
}

struct Pending {
    request: u64,
    change: GuideChange,
}

#[derive(Default)]
pub(super) struct GuideUi {
    window: Option<AppHandle<GuideWindow>>,
    manual: Option<ManualSession>,
    generation: u64,
    language: Option<bool>,
    request: u64,
    pending: Option<Pending>,
}

impl GuideUi {
    fn begin(&mut self, change: GuideChange) -> Option<u64> {
        if self.pending.is_some() { return None; }
        self.request = self.request.wrapping_add(1);
        self.pending = Some(Pending { request: self.request, change });
        Some(self.request)
    }

    fn finish(&mut self, request: u64, change: Option<&GuideChange>) -> bool {
        if !self.pending.as_ref().is_some_and(|p| p.request == request && change.is_none_or(|change| change == &p.change)) {
            return false;
        }
        self.pending = None;
        true
    }

    fn open(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.manual = Some(ManualSession { generation: self.generation, page: 0 });
        self.language = None;
    }

    fn close(&mut self) -> bool {
        if self.manual.take().is_none() { return false; }
        self.language = None;
        if let Some(window) = &self.window { window.hide(); }
        true
    }
}

impl State {
    pub(in crate::desktop) fn bind_guide_window(&mut self, window: AppHandle<GuideWindow>) { self.guide.window = Some(window); }
    pub(in crate::desktop) fn guide_pending(&self) -> bool { self.guide.pending.is_some() }
    #[cfg(test)]
    pub(super) fn manual_guide_page(&self) -> Option<u8> { self.guide.manual.as_ref().map(|session| session.page) }
    #[cfg(test)]
    pub(super) fn manual_guide_generation(&self) -> u64 { self.guide.manual.as_ref().expect("open manual guide").generation }

    pub(in crate::desktop) fn guide_index(&self) -> usize {
        usize::from(self.guide.manual.as_ref().map_or(self.onboarding.guide_page, |session| session.page))
    }
    pub(in crate::desktop) fn guide_code(&self) -> &'static str {
        if self.guide.language.unwrap_or(self.locale.as_str() == "ru") { "ru" } else { "en" }
    }
    pub(in crate::desktop) fn open_guide(&mut self) {
        if self.onboarding.requires_consent || self.onboarding.requires_guide || self.guide_pending() { return; }
        let Some(window) = &self.guide.window else { return; };
        if self.guide.manual.is_some() && window.is_visible() { window.focus(); return; }
        if let Some(settings) = &self.settings {
            self.onboarding.guide_level = settings.values.onboarding.guide_level;
        }
        self.guide.open();
        self.sync_guide_window();
        if let Some(window) = &self.guide.window { window.open(); }
    }
    fn guide_select_page(&mut self, page: usize) {
        if self.guide_pending() || page >= onboarding::guide::count(self.onboarding.guide_level) { return; }
        if let Some(session) = &mut self.guide.manual {
            session.page = page as u8;
        } else {
            self.guide_change(GuideChange::Page(page as u8));
        }
    }
    fn guide_close(&mut self) {
        if !self.guide.close() && self.onboarding.requires_guide && !self.guide_pending() {
            self.guide_change(GuideChange::Complete);
        }
    }
    pub(in crate::desktop) fn guide_action(&mut self, action: GuideAction) {
        match action {
            GuideAction::Page(page) => self.guide_select_page(page),
            GuideAction::Level(level) if level != self.onboarding.guide_level => self.guide_change(GuideChange::Level(level)),
            GuideAction::Level(_) => {},
            GuideAction::Language(russian) => self.guide.language = Some(russian),
            GuideAction::Close => self.guide_close(),
            GuideAction::Open(target) => {
                if self.guide.manual.is_some() && !self.guide_pending() && target.available(self) {
                    let (page, tab) = target.destination();
                    self.navigate(page);
                    if self.page == page {
                        if let Some(tab) = tab { self.select_settings_tab(tab); }
                        if let Some(main) = &self.handle { main.focus(); }
                    }
                }
            }
        }
        self.sync_guide_window();
    }
    pub(in crate::desktop) fn guide_window_action(&mut self, generation: u64, action: GuideAction) -> bool {
        if !self.guide.manual.as_ref().is_some_and(|session| session.generation == generation) { return false; }
        let before = (self.page, self.settings_ui.tab, self.guide_pending(), self.error.clone());
        self.guide_action(action);
        matches!(action, GuideAction::Open(_)) || before.0 != self.page || before.1 != self.settings_ui.tab
            || (self.sandbox_guide_mounted() && before.2 != self.guide_pending()) || before.3 != self.error
    }
    pub(super) fn sync_guide_window(&self) {
        let (Some(window), Some(session)) = (&self.guide.window, &self.guide.manual) else { return; };
        let snapshot = GuideSnapshot::from_state(self, true);
        let generation = session.generation;
        let logo = self.assets.logo.clone();
        window.update_if(move |window, _| window.project(generation, snapshot, logo));
    }
    fn guide_change(&mut self, change: GuideChange) {
        let Some(request_id) = self.guide.begin(change.clone()) else { return; };
        if !self.dispatch(Command::ChangeGuide { request_id, change }) { self.guide.finish(request_id, None); }
    }
    pub(super) fn observe_guide_saved(&mut self, id: u64, change: GuideChange) -> bool {
        if !self.guide.finish(id, Some(&change)) { return false; }
        match change {
            GuideChange::Page(p) => self.onboarding.guide_page = p,
            GuideChange::Level(l) => {
                if let Some(session) = &mut self.guide.manual {
                    session.page = onboarding::guide::remap_index(self.onboarding.guide_level, usize::from(session.page), l) as u8;
                }
                self.onboarding.guide_level = l;
                self.onboarding.guide_page = 0;
            }
            GuideChange::Complete => {
                self.onboarding.requires_guide = false;
                self.guide.language = None;
                self.navigation_changed();
                self.refresh_resource(self.page);
            }
            GuideChange::MarkIncomplete => {
                self.guide.close();
                self.onboarding.requires_guide = true;
                self.navigation_changed();
            }
            GuideChange::Language(l) => self.locale = l.locale(),
        }
        true
    }
    pub(super) fn observe_guide_error(&mut self, id: u64, error: String) -> bool {
        if !self.guide.finish(id, None) { return false; }
        self.error = Some(error);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuromita::settings::GuideLevel;
    use rune::{Env, Runtime};
    use super::super::Update;

    #[test]
    fn guide_receipts_are_exact_and_consumed_once() {
        let mut s = State::fixture();
        s.onboarding.requires_guide = true;
        let request = s.guide.begin(GuideChange::Complete).unwrap();
        assert!(s.guide.begin(GuideChange::Page(1)).is_none());
        assert!(!s.apply(Update::GuidePersisted { request_id: request, change: GuideChange::MarkIncomplete }));
        assert!(!s.apply(Update::GuideFailed { request_id: request.wrapping_add(1), error: "foreign".into() }));
        assert!(s.guide_pending());
        assert!(s.apply(Update::GuidePersisted { request_id: request, change: GuideChange::Complete }));
        assert!(!s.onboarding.requires_guide);
        assert!(!s.apply(Update::GuidePersisted { request_id: request, change: GuideChange::MarkIncomplete }));
        assert!(!s.apply(Update::GuideFailed { request_id: request, error: "late".into() }));
        assert!(s.error.is_none());
        let next = s.guide.begin(GuideChange::Level(GuideLevel::Full)).unwrap();
        assert!(!s.apply(Update::GuidePersisted { request_id: request, change: GuideChange::Complete }));
        assert!(s.apply(Update::GuideFailed { request_id: next, error: "failed".into() }));
        assert!(!s.guide_pending());
        assert!(!s.apply(Update::GuidePersisted { request_id: next, change: GuideChange::Level(GuideLevel::Full) }));
        assert_eq!(s.error.as_deref(), Some("failed"));
    }

    #[test]
    fn manual_guide_navigation_is_local_and_old_sessions_are_rejected() {
        let mut s = State::fixture();
        s.onboarding.requires_guide = false;
        s.onboarding.guide_page = 0;
        s.guide.open();
        let generation = s.manual_guide_generation();
        let mut rt = Runtime::new(s, super::super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let rebuilds = rt.stats.rebuilds;
        rt.update_if(|s, _| s.guide_window_action(generation, GuideAction::Page(1)));
        rt.update_if(|s, _| s.guide_window_action(generation, GuideAction::Language(true)));
        rt.frame(0.016);
        assert_eq!(rt.state.manual_guide_page(), Some(1));
        assert_eq!(rt.state.onboarding.guide_page, 0);
        assert_eq!(rt.stats.rebuilds, rebuilds);
        let ticket = rt.state.guide.begin(GuideChange::Level(GuideLevel::Full)).unwrap();
        assert!(!rt.state.guide_window_action(generation, GuideAction::Close));
        assert!(rt.state.manual_guide_page().is_none());
        assert!(rt.state.observe_guide_saved(ticket, GuideChange::Level(GuideLevel::Full)));
        rt.state.guide.open();
        assert!(!rt.state.guide_window_action(generation, GuideAction::Close));
        assert!(!rt.state.observe_guide_error(ticket, "old receipt".into()));
        assert_eq!(rt.state.manual_guide_page(), Some(0));
        assert!(!rt.state.onboarding.requires_guide);
    }

    #[test]
    fn rune_reactivity_guide_receipts_follow_mounted_consumer_and_global_error() {
        use super::super::super::sandbox_state::InspectorTab;
        let mut s = State::fixture();
        s.preview = false;
        s.connection = super::super::Connection::Connected("fixture".into());
        s.selection = Some(neuromita::presentation::ChatSelection { character: neuromita::character::CharacterId::Crazy, revision: 1 });
        s.settings = Some(super::super::super::settings_state::fixture());
        let mut rt = Runtime::new(s, super::super::super::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.add_font(include_bytes!("../../../../assets/fonts/fontawesome6-solid-6.7.2.ttf").as_slice());
        let settle = |rt: &mut Runtime<State>| { rt.frame(0.016); rt.settle_all(); rt.frame(0.016); };
        settle(&mut rt);
        let publish = |rt: &mut Runtime<State>, event| { rt.update_if(|s,tx| s.apply_rendered(event,tx)); rt.frame(0.016); };
        for (page, open, inspector, visible) in [(Page::Home, false, InspectorTab::Actions, false), (Page::Sandbox, false, InspectorTab::Actions, false), (Page::Sandbox, true, InspectorTab::Session, false), (Page::Sandbox, true, InspectorTab::Actions, true)] {
            let change = GuideChange::Page(rt.state.onboarding.guide_page + 1);
            let ticket = rt.state.guide.begin(change.clone()).unwrap();
            rt.update(|s,_| { s.page = page; s.sandbox_ui.inspector_open = open; s.sandbox_ui.inspector = inspector; });
            settle(&mut rt);
            assert_eq!(rt.state.sandbox_guide_mounted(), visible);
            if visible {
                assert!(!rt.elements().iter().find(|e| e.key.as_deref() == Some("sandbox-header-guide") && !e.exiting).unwrap().focusable);
            }
            let before = rt.stats.rebuilds;
            publish(&mut rt, Update::GuidePersisted { request_id: ticket.wrapping_add(1), change: change.clone() });
            assert!(rt.state.guide_pending());
            assert_eq!(rt.stats.rebuilds,before);
            publish(&mut rt, Update::GuidePersisted { request_id: ticket, change: change.clone() });
            assert!(!rt.state.guide_pending());
            assert_eq!(rt.stats.rebuilds > before, visible);
            if visible {
                assert!(rt.elements().iter().find(|e| e.key.as_deref() == Some("sandbox-header-guide") && !e.exiting).unwrap().focusable);
            }
            let before = rt.stats.rebuilds;
            publish(&mut rt, Update::GuidePersisted { request_id: ticket, change });
            assert_eq!(rt.stats.rebuilds,before);
        }
        rt.update(|s,_| { s.page = Page::Home; s.sandbox_ui.inspector_open = false; }); settle(&mut rt);
        let ticket = rt.state.guide.begin(GuideChange::Level(GuideLevel::Full)).unwrap();
        let before = rt.stats.rebuilds;
        publish(&mut rt, Update::GuideFailed { request_id: ticket, error: "guide global error".into() });
        assert_eq!(rt.state.error.as_deref(),Some("guide global error"));
        assert!(rt.stats.rebuilds > before);
        assert!(!rt.state.guide_pending());
    }

}
