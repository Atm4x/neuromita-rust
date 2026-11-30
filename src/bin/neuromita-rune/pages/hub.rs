use super::super::strings;
use super::super::{
    components::{button, error_panel, header},
    state::{Page, State},
    theme::*,
};
use crate::desktop_common::runtime::Command;
use rune::{El, ScrollSpec, col, el, row};
pub fn view(s: &State) -> El {
    let mut list = col().w_full().gap(14.0);
    if let Some(catalog) = &s.inventory {
        for plan in &catalog.packages {
            let mut card = panel()
                .key(&plan.package.package_id)
                .padding(18.0)
                .gap(10.0)
                .child(
                    row()
                        .items_center()
                        .gap(10.0)
                        .child(s.assets.icon("hub", 19.0, ICON))
                        .child(heading(&plan.package.package_id).grow(1.0))
                        .child(body(&plan.package.package_version)),
                );
            for model in &plan.models {
                let ready = plan.readiness(model);
                card = card.child(divider()).child(
                    row()
                        .items_center()
                        .gap(8.0)
                        .child(
                            label(model.catalog_title(), 14.0, 600.0, TEXT)
                                .grow(1.0)
                                .wrap(),
                        )
                        .child(el().size(6.0, 6.0).radius(3.0).fill(c(
                            if ready.worker_ready || ready.selectable {
                                SUCCESS
                            } else {
                                SUBTLE
                            },
                        )))
                        .child(body(if ready.worker_ready {
                            s.t(strings::hub_ready())
                        } else if ready.weights_ready {
                            s.t(strings::hub_weights())
                        } else if ready.package_installed {
                            s.t(strings::hub_worker())
                        } else {
                            s.t(strings::home_not_installed())
                        })),
                );
            }
            list = list.child(card);
        }
        if catalog.packages.is_empty() {
            list = list.child(body(s.t(strings::hub_empty())));
        }
    } else {
        list = list.child(panel().padding(22.0).child(body(s.t(strings::hub_wait()))));
    }
    if let Some(e) = error_panel(s) {
        list = list.child(e);
    }
    col()
        .key("page-hub")
        .w_full()
        .h_full()
        .padding(PAGE_PAD)
        .gap(18.0)
        .fill(c(BACKGROUND))
        .child(
            row()
                .items_center()
                .child(header(s, Page::AiHub, s.t(strings::hub_subtitle())).grow(1.0))
                .child(
                    button("refresh-hub", s.t(strings::refresh()))
                        .disabled(s.preview)
                        .on_press(|s: &mut State| {
                            s.dispatch(Command::RefreshNativeModels);
                        }),
                ),
        )
        .child(
            col()
                .key("hub-scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list),
        )
        .child(body(s.t(strings::hub_remaining())).wrap())
}
