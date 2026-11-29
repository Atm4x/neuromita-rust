//! Read-only projection of Core's speech inventory into the AI Hub view.

use neuromita::{
    ai_runtime::{
        native_https::NativeInstallPlan,
        native_model::NativePhase,
        native_revisions::NativeRevisionOverview,
        native_trust::{NativeAuthorizedRelease, NativeTrustVerdict},
        native_worker_weights::WorkerModelRequest,
        native_workflow::NativeWorkflowSnapshot,
        runtime_status::RuntimeSnapshot,
        speech_catalog::SpeechInventory,
    },
    presentation::{
        ai_hub_catalog::{SpeechHubLoadedModels, UnifiedHubCatalog, UnifiedHubEntry},
        native_hub::NativeHubPresenter,
        native_release_catalog::NativeReleaseCatalogPresenter,
    },
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::rc::Rc;

use neuromita::ai_runtime::model_identity::WorkerImplementation;

use super::view::HubImplementation;
use super::{
    runtime::{Command, WorkerBrowserCommand, WorkerBrowserUpdate},
    view::{
        AppWindow, HubInstallOperation, HubInstallPreview, HubModel, NativeInstallPreview,
        NativeReleaseRow, NativeRevisionRow, WorkerArtifactItem, WorkerBackendItem,
        WorkerDeviceItem, WorkerModelItem, WorkerPackageDetail, WorkerSpeechInstallationItem,
    },
};

/// GUI owns the latest immutable Core discovery snapshots, never process state.
/// Updates from the two sources can arrive in either order.
#[derive(Default)]
pub struct HubCatalogState {
    speech: SpeechInventory,
    indexed: Option<neuromita::ai_runtime::native_worker_package::IndexedCatalog>,
    native: Vec<neuromita::presentation::native_release_catalog::NativeReleaseRow>,
}

fn render_catalog(window: &AppWindow, state: &HubCatalogState) {
    let catalog = if let Some(indexed) = &state.indexed {
        UnifiedHubCatalog::from_indexed(indexed)
    } else {
        UnifiedHubCatalog::project(&state.speech, &state.native)
    };
    window.set_ai_hub_pending_counts(ModelRc::new(VecModel::from(
        ["tts", "asr", "core", "rag", "else"]
            .map(|category| {
                catalog
                    .pending_packages
                    .iter()
                    .filter(|package| package.category == category)
                    .count() as i32
            })
            .to_vec(),
    )));
    window.set_ai_hub_pending_packages(ModelRc::new(VecModel::from(
        catalog
            .pending_packages
            .into_iter()
            .map(|package| super::view::HubPendingPackage {
                id: package.package_id.into(),
                digest: package.archive_sha256.into(),
                version: package.package_version.into(),
                category: package.category.into(),
                error: package.metadata_error.into(),
            })
            .collect::<Vec<_>>(),
    )));
    window.set_ai_hub_entries(ModelRc::new(VecModel::from(
        catalog.entries.into_iter().map(model).collect::<Vec<_>>(),
    )));
    window.set_ai_hub_category_counts(ModelRc::new(VecModel::from(
        catalog.category_counts.to_vec(),
    )));
    window.set_ai_hub_discovery_warning_count(
        i32::try_from(catalog.discovery_error_count).unwrap_or(i32::MAX),
    );
}

pub fn indexed_catalog(
    window: &AppWindow,
    state: &mut HubCatalogState,
    catalog: neuromita::ai_runtime::native_worker_package::IndexedCatalog,
) {
    super::voice::indexed_inventory(window, &catalog);
    super::asr::indexed_inventory(window, &catalog);
    let detail = window.get_worker_package_detail();
    if let Some(plan) = catalog.packages.iter().find(|plan| {
        plan.package.package_id.as_str() == detail.id.as_str()
            && plan.package.archive.sha256.as_str() == detail.digest.as_str()
    }) {
        let models = detail.models;
        for (index, mut row) in models.iter().enumerate() {
            if let Some(model) = plan
                .models
                .iter()
                .find(|model| model.model_id.as_str() == row.id.as_str())
            {
                row.speech_installations = worker_installations(plan, model);
                models.set_row_data(index, row);
            }
        }
    }
    state.indexed = Some(catalog);
    render_catalog(window, state);
}

pub fn bind(window: &AppWindow, send: Rc<dyn Fn(Command)>) {
    let submit = Rc::new({
        let window = window.as_weak();
        let send = Rc::clone(&send);
        move |command: WorkerBrowserCommand| {
            if let Some(window) = window.upgrade()
                && !window.get_worker_package_busy()
            {
                window.set_worker_package_busy(true);
                window.set_worker_package_error(false);
                window.set_worker_package_status("".into());
                send(Command::BrowseWorkers(command));
            }
        }
    });
    let weak = window.as_weak();
    window.on_worker_model_index(move |id| {
        weak.upgrade()
            .and_then(|window| {
                let models = window.get_worker_package_detail().models;
                models
                    .iter()
                    .position(|model| model.id == id)
                    .and_then(|index| i32::try_from(index).ok())
            })
            .unwrap_or(-1)
    });
    let inspect = Rc::clone(&submit);
    window.on_worker_package_inspect(move |id, digest| {
        inspect(WorkerBrowserCommand::Plan {
            id: id.into(),
            digest: digest.into(),
        });
    });
    let install_pending = Rc::clone(&submit);
    window.on_worker_package_install_pending(move |id, digest| {
        install_pending(WorkerBrowserCommand::Install {
            id: id.into(),
            digest: digest.into(),
            backend: None,
        });
    });
    let install = Rc::clone(&submit);
    window.on_worker_package_install(move |id, digest, backend| {
        if let Some(backend) = super::runtime::native_backend(&backend) {
            install(WorkerBrowserCommand::Install {
                id: id.into(),
                digest: digest.into(),
                backend: Some(backend),
            });
        }
    });
    let cuda = Rc::clone(&submit);
    window.on_worker_package_install_cuda(move || cuda(WorkerBrowserCommand::InstallCuda));
    window.on_worker_pick_file(pick_file);
    let weak = window.as_weak();
    window.on_worker_select_artifact(move |model_id, argument, clear| {
        let Some(window) = weak
            .upgrade()
            .filter(|window| !window.get_worker_package_busy())
        else {
            return;
        };
        let models = window.get_worker_package_detail().models;
        let Some((model_index, mut model)) = models
            .iter()
            .enumerate()
            .find(|(_, model)| model.id == model_id)
        else {
            return;
        };
        let Some((index, mut item)) = model
            .artifacts
            .iter()
            .enumerate()
            .find(|(_, item)| item.argument == argument)
        else {
            return;
        };
        let path = if clear { "".into() } else { pick_file() };
        if clear || (!path.is_empty() && path != item.path) {
            item.path = path;
            model.artifacts.set_row_data(index, item);
            model.preview_available = model
                .artifacts
                .iter()
                .all(|file| file.optional || !file.path.is_empty());
            models.set_row_data(model_index, model);
            if window.get_worker_reviewed_model() == model_id {
                window.set_worker_reviewed_model("".into());
            }
        }
    });
    let trt = Rc::clone(&submit);
    window.on_worker_import_tensorrt(move |library, runtime| {
        trt(WorkerBrowserCommand::ImportTensorRt {
            library: std::path::PathBuf::from(library.as_str()),
            cuda_runtime: std::path::PathBuf::from(runtime.as_str()),
        });
    });
    let request =
        |id: slint::SharedString, digest: slint::SharedString, model: slint::SharedString| {
            WorkerModelRequest {
                package_id: id.into(),
                archive_sha256: digest.into(),
                model_id: model.into(),
                local_artifacts: Default::default(),
                tensorrt: None,
            }
        };
    let preview = Rc::clone(&submit);
    let weak = window.as_weak();
    window.on_worker_preview_weights(move |id, digest, model| {
        let Some(window) = weak.upgrade() else { return };
        let detail = window.get_worker_package_detail();
        if detail.id != id || detail.digest != digest {
            return;
        }
        let Some(selected) = detail
            .models
            .iter()
            .find(|item| item.id == model && item.preview_available)
        else {
            return;
        };
        let paths = selected
            .artifacts
            .iter()
            .filter(|file| !file.path.is_empty())
            .map(|file| {
                (
                    file.argument.into(),
                    std::path::PathBuf::from(file.path.as_str()),
                )
            })
            .collect();
        preview(WorkerBrowserCommand::PreviewWeights {
            request: request(id, digest, model),
            paths,
        });
    });
    let weights = Rc::clone(&submit);
    window.on_worker_install_weights(move |id, digest, model| {
        weights(WorkerBrowserCommand::InstallWeights(request(
            id, digest, model,
        )));
    });
    let save_execution = Rc::clone(&submit);
    window.on_worker_save_execution(move |id, digest, model, backend, luid| {
        if let Some(backend) = super::runtime::native_backend(&backend) {
            save_execution(WorkerBrowserCommand::SaveExecution {
                request: request(id, digest, model),
                backend,
                gpu_luid: (!luid.is_empty()).then(|| luid.into()),
            });
        }
    });
    let start = Rc::clone(&submit);
    window.on_worker_start(move |id, digest, model, backend, luid| {
        if let Some(backend) = super::runtime::native_backend(&backend) {
            start(WorkerBrowserCommand::Start {
                request: request(id, digest, model),
                backend,
                gpu_luid: (!luid.is_empty()).then(|| luid.into()),
            });
        }
    });
    window.on_worker_stop(move |session| {
        if let Ok(session) = session.parse() {
            submit(WorkerBrowserCommand::Stop(session));
        }
    });
    let choose_worker = send.clone();
    let weak = window.as_weak();
    window.on_worker_select_speech(move |service, model, revision| {
        use neuromita::ai_runtime::AiService;
        let service = match service.as_str() {
            "tts" => AiService::Tts,
            "asr" => AiService::Asr,
            "embedding" | "reranker" => {
                let Some(window) = weak
                    .upgrade()
                    .filter(|window| !window.get_worker_package_busy())
                else {
                    return;
                };
                window.set_worker_package_busy(true);
                window.set_worker_package_error(false);
                window.set_worker_package_status("Подготовка модели RAG…".into());
                let service = if service == "embedding" {
                    AiService::Embedding
                } else {
                    AiService::Reranker
                };
                choose_worker(Command::SelectKnowledgeModel(
                    service,
                    neuromita::settings::InstalledWorkerReference {
                        model_id: model.into(),
                        revision: revision.into(),
                    },
                ));
                return;
            }
            _ => return,
        };
        choose_worker(Command::SelectSpeechModel(
            service,
            neuromita::settings::SpeechModelReference::rust(model.as_str(), revision.as_str()),
        ));
    });
    let weak = window.as_weak();
    let choose = send.clone();
    window.on_ai_hub_use_model(move |identity| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        if window.invoke_ai_hub_find_selection_index(identity.clone()) < 0 {
            return;
        }
        let service = match identity.category.as_str() {
            "tts" => neuromita::ai_runtime::AiService::Tts,
            "asr" => neuromita::ai_runtime::AiService::Asr,
            _ => return,
        };
        let model = match identity.implementation {
            HubImplementation::Python => {
                neuromita::settings::SpeechModelReference::python(identity.id.as_str())
            }
            HubImplementation::Rust => neuromita::settings::SpeechModelReference::rust(
                identity.id.as_str(),
                identity.revision.as_str(),
            ),
            _ => return,
        };
        choose(Command::SelectSpeechModel(service, model));
    });
    window.set_native_download_configured(super::runtime::native_download_configured());
    let preview = send.clone();
    let weak = window.as_weak();
    window.on_native_preview(move |model_id, digest, backend| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        if window.get_native_install_preview().pending {
            return;
        }
        let request = Command::PreviewNativePackage {
            model_id: model_id.to_string(),
            manifest_sha256: digest.to_string(),
            backend: backend.to_string(),
        };
        window.set_native_install_preview(NativeInstallPreview {
            model_id,
            manifest_sha256: digest,
            backend,
            pending: true,
            summary: "Проверяется манифест пакета…".into(),
            ..Default::default()
        });
        preview(request);
    });
    let native_install = send.clone();
    let weak = window.as_weak();
    window.on_native_download(move |model_id, digest, backend| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let plan = window.get_native_install_preview();
        if !plan.verified
            || plan.model_id != model_id
            || plan.manifest_sha256 != digest
            || plan.backend != backend
        {
            return;
        }
        window.set_native_install_preview(NativeInstallPreview::default());
        native_install(Command::InstallNativePackage {
            model_id: model_id.into(),
            manifest_sha256: digest.into(),
            backend: backend.into(),
        });
    });
    let native_cancel = send.clone();
    window.on_native_cancel_download(move || native_cancel(Command::CancelNativePackageInstall));
    let refresh = send.clone();
    window.on_native_refresh(move || refresh(Command::RefreshNativeModels));
    let select = send.clone();
    window.on_native_select(move |model_id, digest, backend| {
        select(Command::SelectNativeRevision {
            model_id: model_id.into(),
            manifest_sha256: digest.into(),
            backend: backend.into(),
        })
    });
    let activate = send.clone();
    window.on_native_activate(move |model_id, service, revision| {
        activate(Command::ActivateNativeModel {
            model_id: model_id.into(),
            service: service.into(),
            revision: revision.into(),
        })
    });
    let stop = send.clone();
    window.on_native_stop(move |service, model_id, revision| {
        stop(Command::StopNativeModel {
            service: service.into(),
            model_id: model_id.into(),
            revision: revision.into(),
        })
    });
    let weak = window.as_weak();
    window.on_ai_hub_find_selection_index(move |identity| {
        weak.upgrade().map_or(-1, |window| {
            let entries = window.get_ai_hub_entries();
            let mut matches = entries.iter().enumerate().filter(|(_, entry)| {
                entry.category == identity.category
                    && entry.id == identity.id
                    && entry.implementation == identity.implementation
                    && entry.revision == identity.revision
            });
            match (matches.next(), matches.next()) {
                (Some((index, _)), None) => i32::try_from(index).unwrap_or(-1),
                _ => -1,
            }
        })
    });
    let weak = window.as_weak();
    let send_preview = send.clone();
    window.on_ai_hub_preview_install(move |identity, token| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let entries = window.get_ai_hub_entries();
        let matches = entries
            .iter()
            .filter(|entry| {
                entry.category == identity.category
                    && entry.id == identity.id
                    && entry.implementation == identity.implementation
                    && entry.revision == identity.revision
            })
            .count();
        if matches == 1
            && identity.implementation == HubImplementation::Python
            && (identity.category.as_str() == "tts" || identity.category.as_str() == "asr")
        {
            send_preview(Command::PreviewAiHubInstall {
                category: identity.category.into(),
                id: identity.id.into(),
                token,
            });
        } else {
            window.set_ai_hub_install_preview(HubInstallPreview {
                category: identity.category,
                id: identity.id,
                token,
                summary: "".into(),
                error: "Модель отсутствует или неоднозначна".into(),
                stage: "failed".into(),
                can_install: false,
                operation_id: "".into(),
            });
        }
    });
    let weak = window.as_weak();
    let send_install = send.clone();
    window.on_ai_hub_confirm_install(move |identity, token| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let preview = window.get_ai_hub_install_preview();
        let count = window
            .get_ai_hub_entries()
            .iter()
            .filter(|entry| {
                entry.category == identity.category
                    && entry.id == identity.id
                    && entry.implementation == identity.implementation
                    && entry.revision == identity.revision
            })
            .count();
        if count == 1
            && preview.can_install
            && identity.implementation == HubImplementation::Python
            && (preview.stage == "review" || preview.stage == "wheel-review")
            && preview.token == token
            && preview.category == identity.category
            && preview.id == identity.id
        {
            send_install(Command::ConfirmAiHubInstall {
                category: identity.category.into(),
                id: identity.id.into(),
                token,
            });
        }
    });
    let weak = window.as_weak();
    window.on_ai_hub_refresh(move || {
        if let Some(window) = weak.upgrade()
            && window.get_ai_hub_can_refresh()
        {
            send(Command::RefreshSpeechInventory);
            send(Command::RefreshNativeModels);
        }
    });
}

#[cfg(windows)]
fn pick_file() -> slint::SharedString {
    use windows_sys::Win32::UI::{
        Controls::Dialogs::{
            GetOpenFileNameW, OFN_DONTADDTORECENT, OFN_EXPLORER, OFN_FILEMUSTEXIST,
            OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
        },
        WindowsAndMessaging::GetForegroundWindow,
    };
    let mut buffer = vec![0u16; 32_768];
    // The dialog borrows the UTF-16 output buffer only for the duration of the call.
    let mut dialog = OPENFILENAMEW {
        lStructSize: u32::try_from(std::mem::size_of::<OPENFILENAMEW>())
            .expect("OPENFILENAMEW fits in DWORD"),
        hwndOwner: unsafe { GetForegroundWindow() },
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: u32::try_from(buffer.len()).expect("file buffer fits in DWORD"),
        Flags: OFN_EXPLORER
            | OFN_DONTADDTORECENT
            | OFN_FILEMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return "".into();
    }
    let length = buffer
        .iter()
        .position(|&code| code == 0)
        .unwrap_or(buffer.len());
    String::from_utf16(&buffer[..length])
        .unwrap_or_default()
        .into()
}

#[cfg(not(windows))]
fn pick_file() -> slint::SharedString {
    "".into()
}

fn worker_installations(
    plan: &neuromita::ai_runtime::native_worker_package::WorkerPackagePlan,
    model: &neuromita::ai_runtime::native_worker_package::WorkerModel,
) -> ModelRc<WorkerSpeechInstallationItem> {
    use neuromita::ai_runtime::AiService;
    ModelRc::new(VecModel::from(
        plan.service_installations
            .iter()
            .filter(|receipt| receipt.model_id == model.model_id)
            .filter_map(|receipt| {
                let service = match receipt.service {
                    AiService::Tts => "tts",
                    AiService::Asr => "asr",
                    AiService::Embedding => "embedding",
                    AiService::Reranker => "reranker",
                    _ => return None,
                };
                let readiness = plan.receipt_readiness(model, receipt);
                Some(WorkerSpeechInstallationItem {
                    service: service.into(),
                    revision: receipt.revision.as_str().into(),
                    selectable: readiness.selectable,
                    selected: readiness.selected,
                    worker_ready: readiness.worker_ready,
                    weights_ready: readiness.weights_ready,
                    diagnostic: readiness.diagnostics.join(" · ").into(),
                })
            })
            .collect::<Vec<_>>(),
    ))
}

pub fn worker_browser(window: &AppWindow, result: Result<WorkerBrowserUpdate, String>) {
    window.set_worker_package_busy(false);
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            window.set_worker_package_error(true);
            window.set_worker_package_status(error.into());
            return;
        }
    };
    let status = match result {
        WorkerBrowserUpdate::Plan(plan) => {
            if plan.backends.iter().any(|backend| {
                backend.backend == neuromita::ai_runtime::native_model::NativeBackend::Trt
            }) {
                window.set_worker_tensorrt_installed(plan.tensorrt.is_some());
            }
            let models = plan
                .models
                .iter()
                .map(|model| {
                    let local = plan.uses_local_artifacts(model);
                    let saved = plan.saved_execution.get(&model.model_id);
                    let artifacts = model
                        .artifact_arguments
                        .iter()
                        .map(|argument| (argument.as_str(), !local))
                        .chain(
                            plan.optional_artifacts()
                                .iter()
                                .filter(|&&optional| {
                                    !model
                                        .artifact_arguments
                                        .iter()
                                        .any(|required| required == optional)
                                })
                                .map(|&argument| (argument, true)),
                        )
                        .map(|(argument, optional)| WorkerArtifactItem {
                            argument: argument.into(),
                            optional,
                            ..Default::default()
                        })
                        .collect::<Vec<_>>();
                    WorkerModelItem {
                        title: model
                            .display_name
                            .as_deref()
                            .unwrap_or(&model.model_id)
                            .into(),
                        id: model.model_id.as_str().into(),
                        preview_available: artifacts.iter().all(|file| file.optional),
                        artifacts: ModelRc::new(VecModel::from(artifacts)),
                        saved_backend: saved
                            .and_then(|choice| {
                                plan.backends
                                    .iter()
                                    .position(|backend| backend.backend == choice.backend)
                            })
                            .map_or(-1, |index| index as i32),
                        saved_adapter: saved
                            .and_then(|choice| choice.gpu_luid.as_deref())
                            .unwrap_or_default()
                            .into(),
                        saved_unavailable: saved.is_some_and(|choice| !choice.available),
                        speech_installations: worker_installations(&plan, model),
                    }
                })
                .collect::<Vec<_>>();
            let backends = plan
                .backends
                .into_iter()
                .map(|backend| {
                    let adapters = backend
                        .adapters
                        .into_iter()
                        .map(|adapter| WorkerDeviceItem {
                            selectable: adapter.selectable(),
                            name: adapter.name.into(),
                            luid: adapter.luid.into(),
                        })
                        .collect::<Vec<_>>();
                    WorkerBackendItem {
                        id: backend.backend.as_str().into(),
                        needs_cuda_runtime: backend.needs_cuda_runtime,
                        adapters: ModelRc::new(VecModel::from(adapters)),
                        error: backend.hardware_errors.join(" · ").into(),
                    }
                })
                .collect::<Vec<_>>();
            window.set_worker_reviewed_model("".into());
            window.set_worker_package_detail(WorkerPackageDetail {
                id: plan.package.package_id.into(),
                digest: plan.package.archive.sha256.into(),
                url: plan.url.into(),
                backends: ModelRc::new(VecModel::from(backends)),
                models: ModelRc::new(VecModel::from(models)),
            });
            ""
        }
        WorkerBrowserUpdate::Installed { reused, .. } => {
            if reused {
                "Установленный пакет проверен"
            } else {
                "Пакет установлен"
            }
        }
        WorkerBrowserUpdate::CudaInstalled(reused) => {
            if reused {
                "Установленный CUDA runtime проверен"
            } else {
                "CUDA runtime установлен"
            }
        }
        WorkerBrowserUpdate::TensorRtInstalled(_, reused) => {
            window.set_worker_tensorrt_installed(true);
            if reused {
                "Установленные DLL TensorRT проверены"
            } else {
                "DLL TensorRT установлены"
            }
        }
        WorkerBrowserUpdate::WeightsPlan(plan, _) => {
            window.set_worker_reviewed_model(plan.model_id().into());
            window.set_worker_weights_summary(
                format!("{:.1} МиБ", plan.size_bytes() as f64 / (1024.0 * 1024.0)).into(),
            );
            ""
        }
        WorkerBrowserUpdate::WeightsRequested => "Установка весов запущена",
        WorkerBrowserUpdate::ExecutionSaved(model_id, choice) => {
            let detail = window.get_worker_package_detail();
            if let Some((index, mut model)) = detail
                .models
                .iter()
                .enumerate()
                .find(|(_, model)| model.id == model_id)
            {
                model.saved_backend = detail
                    .backends
                    .iter()
                    .position(|backend| backend.id == choice.backend.as_str())
                    .map_or(-1, |index| index as i32);
                model.saved_adapter = choice.gpu_luid.unwrap_or_default().into();
                model.saved_unavailable = !choice.available;
                detail.models.set_row_data(index, model);
            }
            "Выбор для модели сохранён"
        }
        WorkerBrowserUpdate::KnowledgeSelected => "Модель RAG выбрана и применяется",
        WorkerBrowserUpdate::Started(worker) => {
            window.set_worker_session(worker.session_id.to_string().into());
            window.set_worker_package_status(
                format!("{} · {} · Готов", worker.model_id, worker.backend.as_str()).into(),
            );
            return;
        }
        WorkerBrowserUpdate::Stopped => {
            window.set_worker_session("".into());
            "Воркер остановлен"
        }
    };
    window.set_worker_package_status(status.into());
}

pub fn native_install_plan(window: &AppWindow, result: Result<NativeInstallPlan, String>) {
    let mut preview = window.get_native_install_preview();
    preview.pending = false;
    match result {
        Ok(plan) => {
            preview.verified = true;
            let mut lines = vec![format!(
                "{} · {} · {}",
                plan.display_name,
                plan.package_version,
                plan.backend.as_str()
            )];
            for part in plan.components {
                lines.push(format!(
                    "{} · {} байт\n{}",
                    part.file.path, part.file.size_bytes, part.url
                ));
            }
            preview.summary = lines.join("\n\n").into();
        }
        Err(error) => {
            preview.verified = false;
            preview.summary = error.into();
        }
    }
    window.set_native_install_preview(preview);
}

pub fn inventory(window: &AppWindow, state: &mut HubCatalogState, inventory: &SpeechInventory) {
    window.set_ai_hub_install_preview(HubInstallPreview::default());
    state.speech = inventory.clone();
    render_catalog(window, state);
    window.set_ai_hub_can_refresh(true);
}

pub fn runtime_status(window: &AppWindow, snapshot: &RuntimeSnapshot) {
    let loaded = SpeechHubLoadedModels::from_runtime(snapshot);
    window.set_ai_hub_loaded_tts_id(loaded.tts.unwrap_or_default().into());
    window.set_ai_hub_loaded_asr_id(loaded.asr.unwrap_or_default().into());
}

pub fn stopped(window: &AppWindow) {
    let current = window.get_ai_hub_install_operation();
    if current.stage == "installing" {
        window.set_ai_hub_install_operation(HubInstallOperation {
            stage: "unknown".into(),
            summary: "Core остановлен: результат публикации overlay не подтверждён. Проверьте установку после повторного запуска.".into(),
            ..current
        });
    }
    window.set_ai_hub_install_preview(HubInstallPreview::default());
    window.set_ai_hub_can_refresh(false);
    window.set_ai_hub_loaded_tts_id("".into());
    window.set_ai_hub_loaded_asr_id("".into());
}

fn model(entry: UnifiedHubEntry) -> HubModel {
    let implementation = match entry.identity.implementation {
        WorkerImplementation::Python => "python",
        WorkerImplementation::Rust => "rust",
    };
    HubModel {
        id: entry.identity.model_id.into(),
        category: entry.service.into(),
        implementation: match entry.identity.implementation {
            WorkerImplementation::Python => HubImplementation::Python,
            WorkerImplementation::Rust => HubImplementation::Rust,
        },
        revision: entry
            .indexed_key
            .as_ref()
            .map(|key| key.archive_sha256.clone())
            .or(entry.identity.revision)
            .unwrap_or_default()
            .into(),
        indexed_package: entry
            .indexed_key
            .map(|key| key.package_id)
            .unwrap_or_default()
            .into(),
        indexed_selected: entry
            .indexed_readiness
            .as_ref()
            .is_some_and(|state| state.selected),
        indexed_worker_ready: entry
            .indexed_readiness
            .as_ref()
            .is_some_and(|state| state.worker_ready),
        dependency: entry.dependency.unwrap_or_default().into(),
        title: entry.title.into(),
        description: entry.description.into(),
        implementation_label: implementation.into(),
        language: "".into(),
        size: "".into(),
        state: entry.state.as_str().into(),
        location: "".into(),
        setting_one: "".into(),
        setting_one_value: "".into(),
        setting_two: "".into(),
        setting_two_value: "".into(),
    }
}

pub fn install_operation(
    window: &AppWindow,
    operation_id: String,
    category: String,
    id: String,
    stage: String,
    summary: String,
) {
    window.set_ai_hub_install_operation(HubInstallOperation {
        operation_id: operation_id.into(),
        category: category.into(),
        id: id.into(),
        stage: stage.into(),
        summary: summary.into(),
    });
}

/// Translates releases authorized by Core and its installed revision inventory.
pub fn native_release_catalog(
    window: &AppWindow,
    state: &mut HubCatalogState,
    releases: Vec<NativeAuthorizedRelease>,
    overview: NativeRevisionOverview,
) {
    let native = NativeReleaseCatalogPresenter::project(releases, &overview);
    state.native = native.clone();
    render_catalog(window, state);
    let rows = native
        .into_iter()
        .map(|entry| NativeReleaseRow {
            model_id: entry.model_id.into(),
            publisher_id: entry.publisher_id.into(),
            manifest_sha256: entry.manifest_sha256.into(),
            installed: entry.installed,
            display_name: entry.display_name.unwrap_or_default().into(),
            package_version: entry.package_version.unwrap_or_default().into(),
            download_url: entry
                .vendor
                .map(|release| release.download_url)
                .unwrap_or_default()
                .into(),
        })
        .collect::<Vec<_>>();
    window.set_native_releases(ModelRc::new(VecModel::from(rows)));
}

/// Read-only inventory; an explicit choice is not model readiness.
pub fn native_models(window: &AppWindow, snapshot: NativeWorkflowSnapshot) {
    let view = NativeHubPresenter::project(snapshot);
    let rows = view
        .revisions
        .into_iter()
        .map(|item| {
            let observed_phase = match item.observed_phase {
                Some(NativePhase::Ready) => "Ready",
                Some(NativePhase::Warm) => "Warm",
                Some(NativePhase::Loaded) => "Loaded",
                Some(NativePhase::Started) => "Started",
                Some(NativePhase::Failed) => "Failed",
                Some(NativePhase::Stopped) => "Stopped",
                None => "Не наблюдался",
            };
            NativeRevisionRow {
                trusted: matches!(
                    item.trust,
                    NativeTrustVerdict::Authorized { .. } | NativeTrustVerdict::VendorRelease
                ),
                trust_status: match &item.trust {
                    NativeTrustVerdict::Authorized { publisher_id } => {
                        format!("Подпись издателя {publisher_id} подтверждена")
                    }
                    NativeTrustVerdict::VendorRelease => {
                        "Проверен по релизу Vendor-for-burn".into()
                    }
                    NativeTrustVerdict::Missing => "Нет подтверждённой подписи издателя".into(),
                    NativeTrustVerdict::Rejected => "Подпись или политика доверия отклонена".into(),
                }
                .into(),
                model_id: item.model_id.into(),
                display_name: item.display_name.into(),
                package_version: item.package_version.into(),
                manifest_sha256: item.manifest_sha256.into(),
                backend: item.backend.as_str().into(),
                selected: item.selected,
                running: item.active,
                running_tts: item
                    .active_services
                    .contains(&neuromita::ai_runtime::native_speech::NativeSpeechKind::Tts),
                running_asr: item
                    .active_services
                    .contains(&neuromita::ai_runtime::native_speech::NativeSpeechKind::Asr),
                observed_phase: observed_phase.into(),
            }
        })
        .collect::<Vec<_>>();
    window.set_native_revisions(ModelRc::new(VecModel::from(rows)));
    window.set_native_has_active(view.has_active_worker);
    window.set_native_status(if view.has_active_worker {
        "Запущенный EXE сохраняет закреплённую ревизию до явной остановки".into()
    } else if view.invalid_selection {
        "Выбранная ревизия отсутствует или backend более не объявлен".into()
    } else {
        "Готовность подтверждается проверкой файлов и ответом запущенного worker".into()
    });
    window.set_native_error("".into());
}

pub fn native_error(window: &AppWindow, error: String) {
    window.set_native_error(error.into());
}

/// Transport progress is not verified installation or a live worker status.
pub fn native_download_status(window: &AppWindow, summary: String, percent: i32, active: bool) {
    window.set_native_download_summary(summary.into());
    window.set_native_download_progress(percent);
    window.set_native_download_active(active);
}
