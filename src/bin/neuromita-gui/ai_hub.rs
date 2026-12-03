//! Read-only projection of Core's speech inventory into the AI Hub view.

use neuromita::{
    ai_runtime::{
        native_https::NativeInstallPlan,
        native_model::NativePhase,
        native_revisions::NativeRevisionOverview,
        native_trust::{NativeAuthorizedRelease, NativeTrustVerdict},
        native_worker_package::{WorkerBackendDependency, WorkerPackagePlan},
        native_worker_weights::WorkerModelRequest,
        native_workflow::NativeWorkflowSnapshot,
    },
    presentation::{
        ai_hub_catalog::{UnifiedHubCatalog, UnifiedHubEntry},
        native_hub::NativeHubPresenter,
        native_release_catalog::NativeReleaseCatalogPresenter,
    },
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::rc::Rc;

use neuromita::ai_runtime::model_identity::WorkerImplementation;
use neuromita::settings::{InferenceParameter, SileroVoice, WorkerInferenceEdit};

use super::view::HubImplementation;
use super::{
    runtime::{Command, WorkerBrowserCommand, WorkerBrowserUpdate},
    view::{
        AppWindow, HubModel, LocalModelChoice, NativeInstallPreview, NativeReleaseRow,
        NativeRevisionRow, WorkerArtifactItem, WorkerBackendItem, WorkerInferenceField,
        WorkerModelItem, WorkerPackageDetail, WorkerSpeechInstallationItem, WorkerVoiceItem,
    },
};

/// GUI owns the latest immutable Core discovery snapshots, never process state.
/// Updates from the two sources can arrive in either order.
#[derive(Default)]
pub struct HubCatalogState {
    indexed: Option<neuromita::ai_runtime::native_worker_package::IndexedCatalog>,
    native: Vec<neuromita::presentation::native_release_catalog::NativeReleaseRow>,
}

fn render_catalog(window: &AppWindow, state: &HubCatalogState) {
    let catalog = if let Some(indexed) = &state.indexed {
        UnifiedHubCatalog::from_indexed(indexed)
    } else {
        UnifiedHubCatalog::project(&state.native)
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
    let mut detail = window.get_worker_package_detail();
    if let Some(plan) = catalog.packages.iter().find(|plan| {
        plan.package.package_id.as_str() == detail.id.as_str()
            && plan.package.archive.sha256.as_str() == detail.digest.as_str()
    }) {
        detail.installed = plan.package_verified;
        detail.rvc_available = plan.rvc_available;
        detail.preferred_model = preferred_model_index(plan);
        detail.backends = worker_backends(plan);
        detail.preferred_backend = backend_index(plan, plan.preferred_backend());
        window.set_worker_tensorrt_installed(plan.tensorrt.is_some());
        let models = &detail.models;
        for (index, mut row) in models.iter().enumerate() {
            if let Some(model) = plan
                .models
                .iter()
                .find(|model| model.model_id.as_str() == row.id.as_str())
            {
                let readiness = plan.readiness(model);
                row.weights_ready = readiness.weights_ready;
                row.running = readiness.worker_ready;
                row.speech_installations = worker_installations(plan, model);
                let saved = plan.saved_execution.get(&model.model_id);
                row.saved_backend = backend_index(plan, saved.map(|choice| choice.backend));
                row.saved_gpu = saved_gpu_choice(plan, saved);
                row.saved_unavailable = saved.is_some_and(|choice| !choice.available);
                models.set_row_data(index, row);
            }
        }
        window.set_worker_package_detail(detail);
    }
    window.set_worker_tensorrt_installed(catalog.tensorrt_ready);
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
    let inspect = Rc::clone(&submit);
    window.on_worker_package_inspect(move |id, digest| {
        inspect(WorkerBrowserCommand::Plan {
            id: id.into(),
            digest: digest.into(),
        });
    });
    let install_pending = Rc::clone(&submit);
    window.on_worker_package_install_pending(move |id, digest| {
        install_pending(WorkerBrowserCommand::InstallRecipe {
            id: id.into(),
            digest: digest.into(),
        });
    });
    let install = Rc::clone(&submit);
    window.on_worker_package_install(move |id, digest, backend| {
        let command = if backend.is_empty() {
            WorkerBrowserCommand::InstallRecipe {
                id: id.into(),
                digest: digest.into(),
            }
        } else if let Some(backend) = super::runtime::native_backend(&backend) {
            WorkerBrowserCommand::Install {
                id: id.into(),
                digest: digest.into(),
                backend: Some(backend),
            }
        } else {
            return;
        };
        install(command);
    });
    let cuda = Rc::clone(&submit);
    window.on_worker_package_install_cuda(move || {
        cuda(WorkerBrowserCommand::InstallRuntime(
            WorkerBackendDependency::CudaRuntime,
        ))
    });
    let tensorrt = Rc::clone(&submit);
    window.on_worker_install_tensorrt(move || {
        tensorrt(WorkerBrowserCommand::InstallRuntime(
            WorkerBackendDependency::TensorRtRtx,
        ))
    });
    window.set_worker_tensorrt_license(
        neuromita::ai_runtime::native_worker_runtime::TENSORRT_LICENSE_URL.into(),
    );
    window.set_worker_tensorrt_size(
        format!(
            "{:.0} МиБ",
            neuromita::ai_runtime::native_worker_runtime::TensorRtRuntimePlan::download_size_bytes()
                as f64
                / (1024.0 * 1024.0),
        )
        .into(),
    );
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
    let inference = Rc::clone(&submit);
    window.on_worker_save_inference(move |id, digest, model, key, value| {
        if let Some(&parameter) = InferenceParameter::parameters(&id)
            .iter()
            .find(|parameter| parameter.key() == key.as_str())
        {
            inference(WorkerBrowserCommand::SaveInference {
                request: request(id, digest, model),
                edit: WorkerInferenceEdit::Parameter(parameter, value),
            });
        }
    });
    let inference = Rc::clone(&submit);
    window.on_worker_save_silero_voice(move |id, digest, model, index, speaker, pitch| {
        if let Some(character) = neuromita::character::CharacterId::from_index(index) {
            inference(WorkerBrowserCommand::SaveInference {
                request: request(id, digest, model),
                edit: WorkerInferenceEdit::SileroVoice(
                    character,
                    SileroVoice {
                        speaker: speaker.into(),
                        pitch,
                    },
                ),
            });
        }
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
            "voice_conversion" => {
                choose_worker(Command::SelectRvcModel(
                    neuromita::settings::InstalledWorkerReference {
                        model_id: model.into(),
                        package_id: revision.into(),
                    },
                ));
                return;
            }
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
                        package_id: revision.into(),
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
    let configure = send.clone();
    window.on_worker_set_voice_conversion(move |model, revision, enabled| {
        let Some(window) = weak
            .upgrade()
            .filter(|window| !window.get_worker_package_busy())
        else {
            return;
        };
        let detail = window.get_worker_package_detail();
        if !detail.models.iter().any(|entry| {
            entry.id == model
                && entry.speech_installations.iter().any(|receipt| {
                    receipt.revision == revision && receipt.rvc_available && !receipt.rvc_required
                })
        }) {
            return;
        }
        window.set_worker_package_busy(true);
        window.set_worker_package_error(false);
        configure(Command::SetVoiceConversion(
            neuromita::settings::SpeechModelReference::rust(model.as_str(), revision.as_str()),
            enabled,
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
                    AiService::VoiceConversion => "voice_conversion",
                    _ => return None,
                };
                let readiness = plan.receipt_readiness(model, receipt);
                let requirements = |enabled| {
                    neuromita::ai_runtime::voice_set::VoiceRequirements::for_package(
                        &plan.package.package_id,
                        enabled,
                    )
                };
                let rvc_supported = receipt.service == AiService::Tts
                    && requirements(true).is_some_and(|value| value.rvc);
                let rvc_available = rvc_supported && plan.rvc_available;
                let rvc_required =
                    rvc_supported && requirements(false).is_some_and(|value| value.rvc);
                Some(WorkerSpeechInstallationItem {
                    rvc_available,
                    rvc_required,
                    rvc_enabled: rvc_available
                        && (rvc_required || plan.rvc_enabled_models.contains(&receipt.model_id)),
                    service: service.into(),
                    revision: receipt.package_id.as_str().into(),
                    selectable: readiness.selectable,
                    selected: readiness.selected,
                    worker_ready: readiness.worker_ready,
                    weights_ready: readiness.weights_ready,
                    diagnostic: readiness.diagnostics.join(", ").into(),
                })
            })
            .collect::<Vec<_>>(),
    ))
}

fn preferred_model_index(plan: &WorkerPackagePlan) -> i32 {
    plan.models
        .iter()
        .position(|model| {
            plan.service_installations
                .iter()
                .any(|receipt| receipt.selected && receipt.model_id == model.model_id)
        })
        .or_else(|| {
            plan.default_download_model().and_then(|default| {
                plan.models
                    .iter()
                    .position(|model| model.model_id == default.model_id)
            })
        })
        .unwrap_or(0) as i32
}

fn saved_gpu_choice(
    plan: &WorkerPackagePlan,
    saved: Option<&neuromita::ai_runtime::native_worker_package::SavedWorkerExecution>,
) -> LocalModelChoice {
    saved
        .and_then(|choice| {
            let id = choice.gpu_luid.as_deref()?;
            let adapter = plan
                .backends
                .iter()
                .find(|backend| backend.backend == choice.backend && backend.uses_gpu())?
                .adapters
                .iter()
                .find(|gpu| gpu.luid == id)?;
            Some(LocalModelChoice {
                disabled: false,
                badge: Default::default(),
                label: adapter.name.as_str().into(),
                model_id: id.into(),
                revision: Default::default(),
            })
        })
        .unwrap_or_default()
}

fn backend_index(
    plan: &WorkerPackagePlan,
    backend: Option<neuromita::ai_runtime::native_model::NativeBackend>,
) -> i32 {
    backend
        .and_then(|id| {
            plan.backends
                .iter()
                .position(|candidate| candidate.backend == id)
        })
        .map_or(-1, |index| index as i32)
}

fn worker_backends(plan: &WorkerPackagePlan) -> ModelRc<WorkerBackendItem> {
    let backends = plan
        .backends
        .iter()
        .map(|backend| {
            let adapters = backend
                .adapters
                .iter()
                .filter(|gpu| gpu.selectable())
                .map(|gpu| LocalModelChoice {
                    disabled: false,
                    badge: Default::default(),
                    label: gpu.name.as_str().into(),
                    model_id: gpu.luid.as_str().into(),
                    revision: Default::default(),
                })
                .collect::<Vec<_>>();
            let preferred_gpu = adapters.first().cloned().unwrap_or_default();
            let (label, description) = match backend.backend.as_str() {
                "cuda" => (
                    "CUDA",
                    "Ускорение на видеокартах NVIDIA. Требуется драйвер NVIDIA.",
                ),
                "wgpu" => (
                    "WGPU",
                    "Вычисления на совместимом GPU через системный графический драйвер.",
                ),
                "trt" => (
                    "TensorRT-RTX",
                    "Ускорение на NVIDIA RTX. Требуются библиотеки TensorRT-RTX.",
                ),
                "flex" | "cpu" => ("CPU", "Вычисления на процессоре."),
                id => (id, ""),
            };
            WorkerBackendItem {
                hardware_available: plan.host_supported && backend.hardware_available(),
                uses_gpu: backend.uses_gpu(),
                requirement: if backend.backend
                    == neuromita::ai_runtime::native_model::NativeBackend::Trt
                {
                    "SM 8.6+"
                } else {
                    ""
                }
                .into(),
                implicit_gpu: backend
                    .adapters
                    .first()
                    .map(|gpu| gpu.name.as_str())
                    .unwrap_or_default()
                    .into(),
                label: label.into(),
                description: description.into(),
                id: backend.backend.as_str().into(),
                missing_dependency: match plan.missing_backend_dependency(backend) {
                    Some(WorkerBackendDependency::CudaRuntime) => "cuda",
                    Some(WorkerBackendDependency::TensorRtRtx) => "trt",
                    None => "",
                }
                .into(),
                adapters: ModelRc::new(VecModel::from(adapters)),
                preferred_gpu,
                error: backend.hardware_errors.join(", ").into(),
            }
        })
        .collect::<Vec<_>>();
    ModelRc::new(VecModel::from(backends))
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
                    let options = plan
                        .inference_options
                        .get(&model.model_id)
                        .cloned()
                        .unwrap_or_default();
                    let parameters = InferenceParameter::parameters(&plan.package.package_id)
                        .iter()
                        .map(|&parameter| {
                            let title = match parameter {
                                InferenceParameter::Steps => "Шаги синтеза",
                                InferenceParameter::Seed => "Seed",
                                InferenceParameter::TokenLimit => "Максимум токенов",
                            };
                            let (minimum, maximum, _) = parameter.range();
                            WorkerInferenceField {
                                key: parameter.key().into(),
                                title: title.into(),
                                value: options.value(parameter),
                                minimum,
                                maximum,
                            }
                        })
                        .collect::<Vec<_>>();
                    let speakers = neuromita::settings::silero_speakers(&model.model_id)
                        .into_iter()
                        .map(|speaker| LocalModelChoice {
                            disabled: false,
                            badge: Default::default(),
                            label: speaker.as_str().into(),
                            model_id: speaker.into(),
                            revision: Default::default(),
                        })
                        .collect::<Vec<_>>();
                    let voices = if speakers.is_empty() {
                        Vec::new()
                    } else {
                        neuromita::character::CharacterId::ALL
                            .iter()
                            .map(|&character| {
                                let voice = options.voice(&model.model_id, character);
                                WorkerVoiceItem {
                                    speaker: voice.speaker.into(),
                                    pitch: voice.pitch,
                                }
                            })
                            .collect()
                    };
                    WorkerModelItem {
                        title: model.catalog_title().into(),
                        description: model.catalog_description().into(),
                        language: model.catalog_language().into(),
                        weights_ready: plan.readiness(model).weights_ready,
                        running: plan.readiness(model).worker_ready,
                        parameters: ModelRc::new(VecModel::from(parameters)),
                        speakers: ModelRc::new(VecModel::from(speakers)),
                        voices: ModelRc::new(VecModel::from(voices)),
                        id: model.model_id.as_str().into(),
                        preview_available: artifacts.iter().all(|file| file.optional),
                        artifacts: ModelRc::new(VecModel::from(artifacts)),
                        saved_backend: backend_index(&plan, saved.map(|choice| choice.backend)),
                        saved_gpu: saved_gpu_choice(&plan, saved),
                        saved_unavailable: saved.is_some_and(|choice| !choice.available),
                        speech_installations: worker_installations(&plan, model),
                    }
                })
                .collect::<Vec<_>>();
            let backends = worker_backends(&plan);
            let model_choices = models
                .iter()
                .map(|model| LocalModelChoice {
                    disabled: false,
                    label: model.title.clone(),
                    model_id: model.id.clone(),
                    badge: model.language.clone(),
                    revision: Default::default(),
                })
                .collect::<Vec<_>>();
            let preferred_backend = backend_index(&plan, plan.preferred_backend());
            let preferred_model = preferred_model_index(&plan);
            window.set_worker_reviewed_model("".into());
            window.set_worker_package_detail(WorkerPackageDetail {
                id: plan.package.package_id.into(),
                digest: plan.package.archive.sha256.into(),
                url: plan.url.into(),
                installed: plan.package_verified,
                rvc_available: plan.rvc_available,
                preferred_model,
                preferred_backend,
                cuda_size: format!(
                    "{:.0} МиБ",
                    neuromita::ai_runtime::native_worker_runtime::CudaRuntimePlan::download_size_bytes() as f64
                        / (1024.0 * 1024.0)
                ).into(),
                backends,
                model_choices: ModelRc::new(VecModel::from(model_choices)),
                models: ModelRc::new(VecModel::from(models)),
            });
            ""
        }
        WorkerBrowserUpdate::RecipeDiscarded | WorkerBrowserUpdate::RecipePlan(_) | WorkerBrowserUpdate::RecipePrepared { .. } | WorkerBrowserUpdate::UpdatesChecked => "",
        WorkerBrowserUpdate::RecipeInterrupted { interruption, warning } => {
            let mut message = interruption.error;
            if !interruption.published.is_empty() {
                let installed = interruption.published.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
                message = format!("Частичная установка. Установлено: {installed}; {message}");
            }
            if let Some(warning) = warning { message.push_str(&format!("; {warning}")); }
            window.set_worker_package_error(!interruption.cancelled);
            window.set_worker_package_status(message.into());
            return;
        }
        WorkerBrowserUpdate::Installed { reused, warning } => {
            if let Some(warning) = warning {
                window.set_worker_package_error(false);
                window.set_worker_package_status(format!("Пакет установлен; {warning}").into());
                return;
            }
            if reused {
                "Установленный пакет проверен"
            } else {
                "Пакет установлен"
            }
        }
        WorkerBrowserUpdate::RuntimeInstalled(dependency, reused) => match (dependency, reused) {
            (WorkerBackendDependency::CudaRuntime, false) => "CUDA Runtime установлен",
            (WorkerBackendDependency::CudaRuntime, true) => "CUDA Runtime проверен",
            (WorkerBackendDependency::TensorRtRtx, false) => "TensorRT-RTX установлен",
            (WorkerBackendDependency::TensorRtRtx, true) => "TensorRT-RTX проверен",
        },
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
                model.saved_gpu = detail
                    .backends
                    .row_data(model.saved_backend.max(0) as usize)
                    .and_then(|backend| {
                        backend
                            .adapters
                            .iter()
                            .find(|gpu| Some(gpu.model_id.as_str()) == choice.gpu_luid.as_deref())
                    })
                    .unwrap_or_default();
                model.saved_unavailable = !choice.available;
                detail.models.set_row_data(index, model);
            }
            "Выбор для модели сохранён"
        }
        WorkerBrowserUpdate::KnowledgeSelected => "Модель RAG выбрана и применяется",
        WorkerBrowserUpdate::VoiceConversionSaved => "Параметр RVC сохранён для модели",
        WorkerBrowserUpdate::Started(worker) => {
            window.set_worker_session(worker.session_id.to_string().into());
            window.set_worker_package_status(
                format!("{}, {}, Готов", worker.model_id, worker.backend.as_str()).into(),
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
                "{}, {}, {}",
                plan.display_name,
                plan.package_version,
                plan.backend.as_str()
            )];
            for part in plan.components {
                lines.push(format!(
                    "{}, {} байт\n{}",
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

pub fn stopped(window: &AppWindow) {
    window.set_ai_hub_can_refresh(false);
}

fn model(entry: UnifiedHubEntry) -> HubModel {
    let implementation = match entry.identity.implementation {
        WorkerImplementation::Python => "python",
        WorkerImplementation::Rust => "rust",
    };
    HubModel {
        id: entry.identity.model_id.clone().into(),
        category: entry.service.into(),
        implementation: match entry.identity.implementation {
            WorkerImplementation::Python => HubImplementation::Unknown,
            WorkerImplementation::Rust => HubImplementation::Rust,
        },
        revision: entry
            .indexed_key
            .as_ref()
            .map(|key| key.archive_sha256.clone())
            .or_else(|| entry.identity.source_key().map(str::to_owned))
            .unwrap_or_default()
            .into(),
        indexed_package: entry
            .indexed_key
            .map(|key| key.package_id)
            .unwrap_or_default()
            .into(),
        indexed_selected: entry.selected,
        indexed_worker_ready: entry.worker_ready,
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
