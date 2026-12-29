//! Explicitly offline, deterministic renderer for the installed Slint views.
//! Does not open the live controller, read credentials or start the launcher.
use super::{
    present, reading, roster,
    view::{PhotoRow, Studio},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use neuromita::panel::{
    model::{Reply, Snapshot},
    reference,
};
use slint::ComponentHandle;
use slint::{ModelRc, VecModel};
use std::{error::Error, fs, path::Path};

pub fn pages(destination: &Path, fixture: Option<&Path>) -> Result<(), Box<dyn Error>> {
    fs::create_dir(destination)?;
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()?;
    let ui = Studio::new()?;
    super::controller::bind_inspector(&ui);
    let preset: Reply = if let Some(source) = fixture {
        if !source.is_file() || fs::metadata(source)?.len() > 5 * 1024 * 1024 {
            return Err("invalid fixture".into());
        }
        serde_json::from_slice(&fs::read(source)?)?
    } else {
        Reply::default()
    };
    let s = preset.snapshot.unwrap_or_else(|| Snapshot {
        scene: reference(),
        ..Default::default()
    });
    present::headline(&ui, &s, fixture.is_some());
    let who = roster::actor(&s, s.options.conversation.home);
    reading::init(&ui);
    roster::profiles(&ui, &s, who, &s.options);
    roster::info(&ui, &s, who);
    ui.set_selected_person(who.index() as i32);
    ui.set_edit_person(who.index() as i32);
    present::chat(&ui, &s, who, None);
    let catalog = fixture
        .and_then(|f| f.parent())
        .map(|p| p.join("mock-presets"))
        .filter(|dir| dir.is_dir());
    let mut editor = super::presets::Editor::default();
    if let Some(history) = &preset.history {
        present::records(&ui, history, who);
    }
    present::settings(&ui, &s.options, false, false);
    present::age(&ui, neuromita::panel::model::epoch_ms());
    present::notice(&ui, "离线布局预览 · 不会启动服务或访问游戏。", false);
    let mut camera = super::camera::Camera::default();
    camera.clear(&ui);
    if let Some(lens) = preset.camera {
        if let Some((_, data)) = lens.frame.as_deref().and_then(|f| f.split_once(";base64,"))
            && let Some((preview, w, h)) = super::camera::decode(&STANDARD.decode(data)?)
        {
            ui.set_local_photo(preview.clone());
            ui.set_gallery_image(preview);
            ui.set_gallery_loaded(true);
            ui.set_gallery_caption(format!("预览样本   ·   {w} × {h}").into());
            ui.set_photos(ModelRc::new(VecModel::from(vec![PhotoRow {
                name: s.scene.actor_name.as_str().into(),
                time: present::clock(lens.received).into(),
                size: format!("{} KB", data.len() / 1365).into(),
            }])));
            ui.set_local_tag("预览样本".into());
            ui.set_local_info(format!("{w} × {h}").into());
            ui.set_local_image(true);
            ui.set_previewing(true);
        }
        camera.show_server(&ui, lens, s.scene.actor)
    }
    let mut visible = Vec::new();
    let pages: &[i32] = if let Some(v) = preset.speech {
        super::controller::preview_speech(&ui, v);
        present::headline(&ui, &s, true);
        &[34]
    } else if let Some(book) = preset.recall {
        super::controller::preview_recall(&ui, book);
        present::headline(&ui, &s, true);
        &[28, 29, 30, 31, 32, 33]
    } else if catalog.is_some() {
        &[1, 7, 15, 18, 19, 27]
    } else {
        &[
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
            24, 25, 26, 27,
        ]
    };
    for &page in pages {
        if matches!(page, 7 | 27)
            && let Some(root) = &catalog
        {
            editor.load(&ui, root);
            if page == 7 {
                use slint::Model;
                if let Some(row) = ui.get_api_entries().iter().find(|r| r.tag.contains("识图")) {
                    editor.action(&ui, "select", row.index);
                }
            }
        }
        let (w, h) = if matches!(
            page,
            4 | 5 | 7 | 12 | 15 | 16 | 17 | 18 | 19 | 20 | 21 | 22 | 23 | 24 | 25 | 28..=34
        ) {
            (952., 660.)
        } else {
            (1260., 820.)
        };
        ui.set_page(match page {
            13 => 4,
            14 => 5,
            15..=17 => 7,
            18 | 19 => 1,
            20 => 0,
            21 => 9,
            22 => 2,
            23 | 27 | 28..=34 => 7,
            24 => 4,
            25 => 3,
            26 => 9,
            _ => page,
        });
        ui.set_history_open(page == 18);
        ui.set_inspecting(page == 19);
        ui.set_draft(
            if page == 19 {
                "人好多，牵住我好吗？"
            } else {
                ""
            }
            .into(),
        );
        ui.set_alternate(matches!(page, 13 | 14));
        if page == 26
            && let Some(last) = neuromita::character::CharacterId::ALL.last()
        {
            ui.set_selected_person(last.index() as i32);
        }
        ui.set_composing(page == 24);
        ui.set_only_now(matches!(page, 24 | 25));
        if page == 24 {
            let mut combo = neuromita::panel::combo::Combination::default();
            for row in s
                .scene
                .rows
                .iter()
                .filter(|r| r.group == "move" && r.combinable.is_some())
                .take(2)
            {
                let _ = combo.add(&s, row);
            }
            ui.set_combination(combo.text().into());
        }
        ui.set_pref_tab(if page == 34 {
            6
        } else if page >= 28 {
            ui.set_recall_section(page - 28);
            5
        } else if page == 23 {
            4
        } else if matches!(page, 15..=17) {
            page - 14
        } else {
            0
        });
        if matches!(page, 10 | 12) {
            reading::filter(&ui);
        }
        present::catalog(&ui, &s, who, &mut visible);
        let size = slint::LogicalSize::new(w, h);
        ui.window().set_size(size);
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::Resized { size });
        if ui.get_page() == 1 {
            ui.invoke_scroll_down();
        }
        let frame = ui.window().take_snapshot()?;
        let path = destination.join(format!("page-{page}.png"));
        image::save_buffer_with_format(
            path,
            frame.as_bytes(),
            frame.width(),
            frame.height(),
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )?;
    }
    Ok(())
}
