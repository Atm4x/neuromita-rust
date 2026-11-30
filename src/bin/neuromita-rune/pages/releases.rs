use super::super::strings;
use super::super::{
    components::{button, header},
    state::{Page, State},
    theme::*,
};
use crate::desktop_common::runtime::Command;
use neuromita::presentation::ReleaseLoadState;
use rune::{El, ScrollSpec, col, row};
pub fn view(s: &State) -> El {
    let mut list = col().w_full().gap(12.0);
    if s.releases.records.is_empty() {
        list = list.child(
            panel().padding(22.0).child(
                body(match &s.releases.state {
                    ReleaseLoadState::Loading => s.t(strings::releases_loading()),
                    ReleaseLoadState::Failed(error) => error.to_string(),
                    _ => s.t(strings::releases_empty()),
                })
                .wrap(),
            ),
        );
    }
    for record in s.releases.records.iter() {
        let url = record.url.clone();
        list = list.child(
            panel()
                .key(&record.id)
                .padding(18.0)
                .gap(10.0)
                .child(
                    row()
                        .items_center()
                        .gap(8.0)
                        .child(heading(&record.title).grow(1.0).wrap())
                        .child(label(&record.date, 12.0, 500.0, MUTED)),
                )
                .child(body(&record.summary).wrap())
                .child(row().justify_end().child(
                    button("release-open", s.t(strings::releases_open())).on_press_tx(
                        move |_: &mut State, tx| {
                            let _ = tx.open_url(&url);
                        },
                    ),
                )),
        );
    }
    col()
        .key("page-releases")
        .w_full()
        .h_full()
        .padding(PAGE_PAD)
        .gap(20.0)
        .fill(c(BACKGROUND))
        .child(
            row()
                .items_center()
                .child(header(s, Page::Releases, s.t(strings::releases_subtitle())).grow(1.0))
                .child(
                    button("refresh-releases", s.t(strings::refresh()))
                        .disabled(s.preview)
                        .on_press(|s: &mut State| {
                            s.dispatch(Command::RefreshReleases);
                        }),
                ),
        )
        .child(
            col()
                .key("release-scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list),
        )
}
