use super::*;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SettingsDomain {
    Preferences,
    Machine,
    Access,
}

macro_rules! domains {
    ($($domain:ident => [$($field:ident),+]),+ $(,)?) => {
        macro_rules! section_domain {
            $($(($field) => { $crate::settings::SettingsDomain::$domain };)+)+
        }
        pub(super) use section_domain;

        impl SettingsDomain {
            const ALL: &[Self] = &[$(Self::$domain),+];
            fn differs(self, a: &AppSettings, b: &AppSettings) -> bool {
                let AppSettings { $($($field: _,)+)+ } = a;
                match self { $(Self::$domain => false $(|| a.$field != b.$field)+,)+ }
            }
            fn copy(self, source: &AppSettings, target: &mut AppSettings) {
                match self { $(Self::$domain => { $(target.$field.clone_from(&source.$field);)+ })+ }
            }
        }
    };
}

// A settings section is indivisible on disk even when only some of its fields are portable.
domains! {
    Preferences => [interface, voice, onboarding, reminders, minigames, dialogue, memory, history_generation, retrieval_profiles],
    Machine => [speech, native_workers, worker_inference, native_knowledge, tensorrt, beats, document_generation],
    Access => [mcp, request_archive, local_control, game_link, tools, capture],
}

impl SettingsDomain {
    fn spans_domains(before: &AppSettings, after: &AppSettings) -> bool {
        Self::ALL
            .iter()
            .filter(|d| d.differs(before, after))
            .nth(1)
            .is_some()
    }
}

// With three domains any two multi-domain changes overlap. Keep the latest
// participating revision per domain so an older publication cannot retire a newer edit.
#[derive(Clone, Default)]
pub(super) struct AtomicDomains(std::collections::HashMap<SettingsDomain, u64>);

impl AtomicDomains {
    pub(super) fn record(&mut self, before: &AppSettings, after: &AppSettings, revision: u64) {
        if SettingsDomain::spans_domains(before, after) {
            for &domain in SettingsDomain::ALL {
                if domain.differs(before, after) {
                    self.0.insert(domain, revision);
                }
            }
        }
    }

    fn batches(&self, before: &AppSettings, after: &AppSettings) -> Vec<Vec<SettingsDomain>> {
        let mut batches = Vec::new();
        let mut linked = Vec::new();
        for &domain in SettingsDomain::ALL {
            if domain.differs(before, after) {
                if self.0.contains_key(&domain) {
                    linked.push(domain);
                } else {
                    batches.push(vec![domain]);
                }
            }
        }
        if !linked.is_empty() {
            batches.push(linked);
        }
        batches
    }
}

impl SettingsOwner {
    /// A partial publication may have saved this entire domain despite a failure elsewhere.
    pub(crate) async fn flush_domain(&self, domain: SettingsDomain) -> Result<(), SettingsError> {
        match self.flush().await {
            Err(_) if matches!(self.persistence_for(domain)?, PersistenceState::Saved(_)) => Ok(()),
            result => result,
        }
    }

    pub(crate) async fn install_and_flush_workers(
        &self,
        expected: u64,
        edit: impl FnOnce(&mut NativeWorkerSettings),
    ) -> Result<(), SettingsError> {
        self.commit_worker_installation(expected, edit)?;
        self.flush_domain(SettingsDomain::Machine).await
    }

    pub(crate) async fn replace_and_flush<T: SettingsSection>(
        &self,
        revision: u64,
        value: T,
    ) -> Result<(), SettingsError> {
        self.replace(revision, value)?;
        self.flush_domain(T::DOMAIN).await
    }

    pub(crate) fn persistence_for(
        &self,
        domain: SettingsDomain,
    ) -> Result<PersistenceState, SettingsError> {
        let state = self.state.lock().expect("settings mutex poisoned");
        if state.closed {
            return Err(SettingsError::Stopped);
        }
        if let Some(saved) = &state.durable
            && !domain.differs(&saved.settings, &state.snapshot.values)
        {
            return Ok(PersistenceState::Saved(saved.revision));
        }
        Ok(state.snapshot.persistence.clone())
    }
}

struct Publication {
    durable: Option<Arc<StoredSettings>>,
    result: Result<(), SettingsError>,
}

fn publish(
    repository: &dyn SettingsRepository,
    stored: &StoredSettings,
) -> Result<(), SettingsError> {
    if let crate::portable::PublicationDurability::PublishedDurabilityUnconfirmed(reason) =
        repository.save_report(stored)?
    {
        tracing::warn!(%reason, "settings publication durability unconfirmed");
    }
    Ok(())
}

fn write_pending(
    repository: &dyn SettingsRepository,
    previous: Option<Arc<StoredSettings>>,
    target: StoredSettings,
    atomic: AtomicDomains,
) -> Publication {
    let Some(base) = previous
        .as_ref()
        .filter(|old| SettingsDomain::spans_domains(&old.settings, &target.settings))
    else {
        return match publish(repository, &target) {
            Ok(()) => Publication {
                durable: Some(Arc::new(target)),
                result: Ok(()),
            },
            Err(error) => Publication {
                durable: previous,
                result: Err(error),
            },
        };
    };
    let mut dirty = atomic
        .batches(&base.settings, &target.settings)
        .into_iter()
        .peekable();
    let mut saved = Arc::clone(base);
    let mut result = Ok(());
    while let Some(batch) = dirty.next() {
        let mut candidate = (*saved).clone();
        for domain in &batch {
            domain.copy(&target.settings, &mut candidate.settings);
        }
        candidate.revision = if dirty.peek().is_none() && result.is_ok() {
            target.revision
        } else {
            saved.revision + 1
        };
        match candidate
            .settings
            .validate()
            .and_then(|_| publish(repository, &candidate))
        {
            Ok(()) => saved = Arc::new(candidate),
            Err(error) => {
                tracing::warn!(?batch, "settings domain publication failed");
                if result.is_ok() {
                    result = Err(error);
                }
            }
        }
    }
    Publication {
        durable: Some(saved),
        result,
    }
}

impl SettingsLifecycle {
    pub(super) async fn persist(&self) -> Result<(), SettingsError> {
        let _persist = self.persist_lock.lock().await;
        let (snapshot, generation, durable, atomic) = {
            let state = self.owner.state.lock().expect("settings mutex poisoned");
            if state.snapshot.persistence == PersistenceState::Saved(state.snapshot.revision) {
                return Ok(());
            }
            (
                Arc::clone(&state.snapshot),
                state.save_generation,
                state.durable.clone(),
                state.atomic_domains.clone(),
            )
        };
        let repository = Arc::clone(&self.repository);
        let revision = snapshot.revision;
        let target = Arc::clone(&snapshot);
        let outcome = tokio::task::spawn_blocking(move || {
            write_pending(
                repository.as_ref(),
                durable,
                StoredSettings {
                    revision,
                    settings: snapshot.values.clone(),
                },
                atomic,
            )
        })
        .await;
        let mut state = self.owner.state.lock().expect("settings mutex poisoned");
        let result = match outcome {
            Ok(publication) => {
                if let Some(saved) = &publication.durable {
                    state.atomic_domains.0.retain(|domain, last| {
                        *last > revision || domain.differs(&saved.settings, &target.values)
                    });
                }
                state.durable = publication.durable;
                publication.result
            }
            Err(error) => Err(SettingsError::Storage(error.to_string())),
        };
        if result.is_err() && state.save_generation != generation {
            return result;
        }
        let mut next = (*state.snapshot).clone();
        match &result {
            Ok(()) => {
                next.persisted_revision = Some(revision);
                next.persistence = if next.revision == revision {
                    PersistenceState::Saved(revision)
                } else {
                    PersistenceState::Pending
                };
            }
            Err(error) => {
                next.persistence = PersistenceState::Failed {
                    revision,
                    error: error.clone(),
                }
            }
        }
        state.snapshot = Arc::new(next);
        self.owner.updates.send_replace(Arc::clone(&state.snapshot));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct RefuseWrite {
        refuse_english: bool,
        store: MemorySettingsRepository,
        fail: AtomicBool,
    }
    impl SettingsRepository for RefuseWrite {
        fn migrate(&self) -> Result<(), SettingsError> {
            self.store.migrate()
        }
        fn load(&self) -> Result<StoredSettings, SettingsError> {
            self.store.load()
        }
        fn save(&self, value: &StoredSettings) -> Result<(), SettingsError> {
            if self.refuse_english && value.settings.interface.language == Language::English {
                return Err(SettingsError::Storage("language write refused".into()));
            }
            if self.fail.load(Ordering::SeqCst) && value.settings.speech.asr.device_id == "test-mic"
            {
                return Err(SettingsError::Storage("device write refused".into()));
            }
            self.store.save(value)
        }
    }

    #[tokio::test]
    async fn presenter_acknowledges_saved_preferences_while_device_and_full_flush_fail() {
        let repository = Arc::new(RefuseWrite::default());
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: repository.clone(),
        })
        .await
        .unwrap();
        lifecycle.persist().await.unwrap();
        let owner = lifecycle.owner();
        let presenter = crate::presentation::SettingsPresenter::for_test(owner.clone());
        repository.fail.store(true, Ordering::SeqCst);
        owner
            .edit::<SpeechSettings>(|s| s.asr.device_id = "test-mic".into())
            .unwrap();
        let (saved, publication) = tokio::join!(
            biased;
            presenter.interface.save_language(Language::English),
            lifecycle.persist()
        );
        assert!(publication.is_err());
        saved.unwrap();
        assert!(owner.flush_domain(SettingsDomain::Machine).await.is_err());
        assert!(owner.flush().await.is_err());
        assert_eq!(
            repository.load().unwrap().settings.interface.language,
            Language::English
        );
    }

    #[tokio::test]
    async fn worker_installation_acknowledges_only_its_durable_domain() {
        let repository = Arc::new(RefuseWrite {
            refuse_english: true,
            ..Default::default()
        });
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: repository.clone(),
        })
        .await
        .unwrap();
        lifecycle.persist().await.unwrap();
        let owner = lifecycle.owner();
        let (base, _) = owner.worker_recipe_snapshot().unwrap();
        owner
            .edit::<InterfaceSettings>(|s| s.language = Language::English)
            .unwrap();
        let cpu = WorkerExecutionPreference {
            backend: crate::ai_contract::NativeBackend::Cpu,
            gpu: None,
        };
        let (installed, publication) = tokio::join!(
            biased;
            owner.install_and_flush_workers(base, |s| {
                s.set("f5-tts".into(), "voice".into(), cpu);
            }),
            lifecycle.persist()
        );
        assert!(publication.is_err());
        installed.unwrap();
        assert!(owner.flush().await.is_err());
        let disk = repository.load().unwrap().settings;
        assert_ne!(disk.interface.language, Language::English);
        assert_eq!(
            disk.native_workers
                .for_package("f5-tts")
                .unwrap()
                .get("voice"),
            Some(&cpu)
        );
    }

    #[tokio::test]
    async fn profile_import_rejects_stale_hardware_and_retries_all_domains_together() {
        let repository = Arc::new(RefuseWrite::default());
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: repository.clone(),
        })
        .await
        .unwrap();
        lifecycle.persist().await.unwrap();
        let baseline = repository.load().unwrap();
        let owner = lifecycle.owner();
        let mut incoming = baseline.clone();
        incoming.settings.interface.language = Language::English;
        incoming.settings.speech.asr.pause_while_speaking =
            !baseline.settings.speech.asr.pause_while_speaking;
        let transfer = SettingsTransfer::new(incoming).unwrap();
        let edited = owner
            .edit::<SpeechSettings>(|s| s.asr.device_id = "test-mic".into())
            .unwrap();
        assert!(matches!(
            owner.import(baseline.revision, transfer.clone()),
            Err(SettingsError::Conflict { .. })
        ));
        assert_eq!(
            owner.snapshot_all().unwrap().values.interface,
            baseline.settings.interface
        );
        let applied = owner.import(edited.revision, transfer).unwrap();
        assert_eq!(applied.revision, edited.revision + 1);
        assert_eq!(applied.values.speech.asr.device_id, "test-mic");
        assert_eq!(applied.values.interface.language, Language::English);
        assert_ne!(
            applied.values.speech.asr.pause_while_speaking,
            baseline.settings.speech.asr.pause_while_speaking
        );
        repository.fail.store(true, Ordering::SeqCst);
        assert!(lifecycle.persist().await.is_err());
        assert_eq!(repository.load().unwrap(), baseline);
        assert!(
            owner
                .flush_domain(SettingsDomain::Preferences)
                .await
                .is_err()
        );
        repository.fail.store(false, Ordering::SeqCst);
        owner.request_save().unwrap();
        lifecycle.persist().await.unwrap();
        assert_eq!(repository.load().unwrap().settings, applied.values);
    }

    #[tokio::test]
    async fn independent_language_change_survives_device_failure_and_retry() {
        let repository = Arc::new(RefuseWrite::default());
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: repository.clone(),
        })
        .await
        .unwrap();
        lifecycle.persist().await.unwrap();
        repository.fail.store(true, Ordering::SeqCst);
        let owner = lifecycle.owner();
        owner
            .edit::<SpeechSettings>(|s| s.asr.device_id = "test-mic".into())
            .unwrap();
        owner
            .edit::<InterfaceSettings>(|s| s.language = Language::English)
            .unwrap();
        assert!(lifecycle.persist().await.is_err());
        assert!(matches!(
            owner.persistence_for(SettingsDomain::Machine).unwrap(),
            PersistenceState::Failed { .. }
        ));
        assert!(matches!(
            owner.persistence_for(SettingsDomain::Preferences).unwrap(),
            PersistenceState::Saved(_)
        ));
        let reopened = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::Stored,
            repository: repository.clone(),
        })
        .await
        .unwrap();
        let recovered = reopened.owner().snapshot_all().unwrap();
        assert_eq!(recovered.values.interface.language, Language::English);
        assert_ne!(recovered.values.speech.asr.device_id, "test-mic");
        repository.fail.store(false, Ordering::SeqCst);
        owner.request_save().unwrap();
        lifecycle.persist().await.unwrap();
        assert_eq!(
            repository.load().unwrap().settings,
            owner.snapshot_all().unwrap().values
        );
    }

    #[tokio::test]
    async fn failed_atomic_pair_does_not_block_independent_game_link_draft() {
        let repository = Arc::new(RefuseWrite::default());
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: repository.clone(),
        })
        .await
        .unwrap();
        lifecycle.persist().await.unwrap();
        let owner = lifecycle.owner();
        let original = repository.load().unwrap();
        let mut link = owner.snapshot::<GameLinkSettings>().unwrap();
        link.value.ignore_requests = !link.value.ignore_requests;

        repository.fail.store(true, Ordering::SeqCst);
        owner
            .change(None, |s| {
                s.interface.language = Language::English;
                s.speech.asr.device_id = "test-mic".into();
            })
            .unwrap();
        assert!(lifecycle.persist().await.is_err());
        assert_eq!(repository.load().unwrap(), original);

        let (ack, publication) = tokio::join!(
            biased;
            owner.replace_and_flush(link.revision, link.value.clone()),
            lifecycle.persist()
        );
        assert!(publication.is_err());
        ack.unwrap();
        let mut expected = original.settings;
        expected.game_link = link.value;
        assert_eq!(repository.load().unwrap().settings, expected);

        repository.fail.store(false, Ordering::SeqCst);
        owner.request_save().unwrap();
        lifecycle.persist().await.unwrap();
        let saved = repository.load().unwrap();
        assert_eq!(saved.settings, owner.snapshot_all().unwrap().values);
        assert_eq!(saved.settings.game_link, expected.game_link);
        assert_eq!(saved.settings.interface.language, Language::English);
        assert_eq!(saved.settings.speech.asr.device_id, "test-mic");
    }

    #[tokio::test]
    async fn single_command_changing_multiple_domains_cannot_partially_commit() {
        let repository = Arc::new(RefuseWrite::default());
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: repository.clone(),
        })
        .await
        .unwrap();
        lifecycle.persist().await.unwrap();
        let original = repository.load().unwrap();
        repository.fail.store(true, Ordering::SeqCst);
        lifecycle
            .owner()
            .change(None, |s| {
                s.speech.asr.device_id = "test-mic".into();
                s.interface.language = Language::English;
            })
            .unwrap();
        assert!(lifecycle.persist().await.is_err());
        assert_eq!(repository.load().unwrap(), original);
    }
}
