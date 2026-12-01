//! Signed VoiceSet catalog and independently downloadable data assets.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

use reqwest::{Client, Url, redirect::Policy};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{
    native_approval::NativePublisherVerifier,
    native_https::{
        DownloadSize, DownloadStage, NativeHttpsError, NativeHttpsOrigin,
        NativeHttpsPackageTransfer, NativeTransferProgress, ensure_not_cancelled,
    },
    native_package_install::{ManagedLock, NativePackageInstallResult, sync_dir},
    native_registry::{NativeFileRef, check_path, parse_sha256, verify_file},
    voice_set::{
        VoiceRequirements, VoiceSet, VoiceSetManifest, VoiceSetReference, VoiceSetSummary, digest,
    },
};
use crate::character::CharacterId;

const MAX_INDEX: usize = 2 * 1024 * 1024;
const SIGNING_DOMAIN: &str = "neuromita.voice-set-index.v1\n";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignedIndex {
    publisher_id: String,
    payload: String,
    signature_base64: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    schema_version: u32,
    generation: u64,
    sets: Vec<String>,
}

pub(super) struct Release {
    pub identity: VoiceSetReference,
    manifest: VoiceSetManifest,
    bytes: Vec<u8>,
}

pub(super) struct Catalog {
    generation: u64,
    pub releases: Vec<Release>,
}

impl Catalog {
    pub(super) fn verify(
        bytes: &[u8],
        verifier: &NativePublisherVerifier,
        publisher: &str,
    ) -> Result<Self, String> {
        if bytes.len() > MAX_INDEX {
            return Err("VoiceSet index exceeds size limit".into());
        }
        let document: SignedIndex = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if document.publisher_id != publisher {
            return Err("Unexpected VoiceSet publisher".into());
        }
        verifier
            .verify_detached(
                publisher,
                format!("{SIGNING_DOMAIN}{}", document.payload).as_bytes(),
                &document.signature_base64,
            )
            .map_err(|e| e.to_string())?;
        let index: Index = serde_json::from_str(&document.payload).map_err(|e| e.to_string())?;
        if index.schema_version != 1 || index.generation == 0 || index.sets.len() > 128 {
            return Err("Invalid VoiceSet index".into());
        }
        let mut identities = BTreeSet::new();
        let mut releases = Vec::new();
        for raw in index.sets {
            let bytes = raw.into_bytes();
            if bytes.len() > 256 * 1024 {
                return Err("VoiceSet manifest exceeds size limit".into());
            }
            let manifest: VoiceSetManifest =
                serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            manifest.validate().map_err(|e| e.to_string())?;
            if !identities.insert((manifest.id.clone(), manifest.version.clone())) {
                return Err("Invalid or duplicate VoiceSet version".into());
            }
            let identity = VoiceSetReference {
                id: manifest.id.clone(),
                revision: digest(&bytes),
            };
            releases.push(Release {
                identity,
                manifest,
                bytes,
            });
        }
        Ok(Self {
            generation: index.generation,
            releases,
        })
    }

    pub(super) fn find(self, reference: &VoiceSetReference) -> Result<Release, String> {
        self.releases
            .into_iter()
            .find(|r| &r.identity == reference)
            .ok_or("VoiceSet revision is absent from verified index".into())
    }
}

pub(super) fn origin() -> Result<NativeHttpsOrigin, String> {
    NativeHttpsOrigin::parse(
        option_env!("NEUROMITA_VOICE_SET_ORIGIN")
            .ok_or("VoiceSet publisher origin is not configured")?,
    )
    .map_err(|e| e.to_string())
}

pub(super) fn publisher() -> Result<&'static str, String> {
    option_env!("NEUROMITA_VOICE_SET_PUBLISHER")
        .ok_or("VoiceSet publisher identity is not configured".into())
}

fn redirects(origin: &NativeHttpsOrigin) -> Policy {
    let github = origin.url().host_str() == Some("github.com");
    Policy::custom(move |attempt| {
        let url = attempt.url();
        if github
            && attempt.previous().len() < 3
            && url.scheme() == "https"
            && url.host_str() == Some("release-assets.githubusercontent.com")
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
        {
            attempt.follow()
        } else {
            attempt.error("Unexpected VoiceSet redirect")
        }
    })
}

fn endpoint(origin: &NativeHttpsOrigin, path: &str) -> Result<Url, NativeHttpsError> {
    origin
        .url()
        .join(path)
        .map_err(|_| NativeHttpsError::Invalid("invalid VoiceSet asset URL"))
}

fn read_index(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    check_path(path, false).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(MAX_INDEX as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_INDEX {
        return Err("VoiceSet index exceeds size limit".into());
    }
    Ok(bytes)
}

pub(super) fn cached(
    root: &Path,
    verifier: &NativePublisherVerifier,
    publisher: &str,
) -> Result<Catalog, String> {
    Catalog::verify(&read_index(&root.join("index.json"))?, verifier, publisher)
}

pub(super) async fn refresh(
    root: &Path,
    verifier: &NativePublisherVerifier,
    publisher: &str,
    origin: &NativeHttpsOrigin,
    stop: &CancellationToken,
) -> Result<(), String> {
    let client = Client::builder()
        .redirect(redirects(origin))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let bytes = tokio::select! {
        _ = stop.cancelled() => return Err("VoiceSet refresh cancelled".into()),
        result = async {
            let mut response = client.get(endpoint(origin, "index/voice-set-index.json").map_err(|e| e.to_string())?).send().await.map_err(|e| e.to_string())?;
            if response.status() != reqwest::StatusCode::OK { return Err("VoiceSet index HTTP error".into()); }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
                if bytes.len() + chunk.len() > MAX_INDEX { return Err("VoiceSet index exceeds size limit".into()); }
                bytes.extend_from_slice(&chunk);
            }
            Ok::<_, String>(bytes)
        } => result?,
    };
    accept_index(root, verifier, publisher, &bytes, stop)
}

fn accept_index(
    root: &Path,
    verifier: &NativePublisherVerifier,
    publisher: &str,
    bytes: &[u8],
    stop: &CancellationToken,
) -> Result<(), String> {
    let incoming = Catalog::verify(bytes, verifier, publisher)?;
    let _lock = ManagedLock::acquire(root).map_err(|e| e.to_string())?;
    let path = root.join("index.json");
    if path.try_exists().map_err(|e| e.to_string())? {
        let old_bytes = read_index(&path)?;
        let previous = Catalog::verify(&old_bytes, verifier, publisher)?;
        if incoming.generation < previous.generation
            || (incoming.generation == previous.generation && old_bytes != bytes)
        {
            return Err("VoiceSet index rollback or equivocation".into());
        }
        for release in &incoming.releases {
            if previous.releases.iter().any(|old| {
                old.manifest.id == release.manifest.id
                    && old.manifest.version == release.manifest.version
                    && old.identity != release.identity
            }) {
                return Err("VoiceSet version changed without version bump".into());
            }
        }
    }
    ensure_not_cancelled(stop).map_err(|e| e.to_string())?;
    let stage = DownloadStage::new(root, "voice-index").map_err(|e| e.to_string())?;
    let temporary = stage.root.join("index.json");
    fs::File::create(&temporary)
        .and_then(|mut f| {
            f.write_all(bytes)?;
            f.sync_all()
        })
        .map_err(|e| e.to_string())?;
    fs::rename(temporary, path)
        .and_then(|_| sync_dir(root))
        .map_err(|e| e.to_string())
}

pub(super) fn check_existing_ancestors(path: &Path) -> Result<(), NativeHttpsError> {
    for parent in path.ancestors() {
        match fs::symlink_metadata(parent) {
            Ok(_) => check_path(parent, true)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct VoiceSetInstallPlan {
    pub identity: VoiceSetReference,
    pub requirements: VoiceRequirements,
    pub missing_characters: Vec<CharacterId>,
    pub installed_files: Vec<NativeFileRef>,
    pub missing_files: Vec<NativeFileRef>,
    pub download_bytes: u64,
}

impl VoiceSetInstallPlan {
    pub fn confirmation(&self) -> String {
        digest(&serde_json::to_vec(self).expect("serializable install plan"))
    }
}

impl Release {
    pub(super) fn summary(&self) -> VoiceSetSummary {
        VoiceSetSummary {
            identity: self.identity.clone(),
            name: self.manifest.name.clone(),
            locale: self.manifest.locale.clone(),
            version: self.manifest.version.clone(),
            catalog_verified: true,
        }
    }

    fn directory(&self, root: &Path) -> PathBuf {
        root.join(&self.identity.id).join(&self.identity.revision)
    }

    pub(super) fn plan(
        &self,
        root: &Path,
        requirements: VoiceRequirements,
    ) -> Result<VoiceSetInstallPlan, String> {
        let directory = self.directory(root);
        check_existing_ancestors(&directory).map_err(|e| e.to_string())?;
        if directory.try_exists().map_err(|e| e.to_string())? {
            VoiceSet::open(root, &self.identity).map_err(|e| e.to_string())?;
        }
        let mut missing_characters = Vec::new();
        let mut files = BTreeMap::new();
        for character in CharacterId::ALL {
            match self
                .manifest
                .characters
                .iter()
                .find(|r| r.character == character)
                .and_then(|r| r.required_files(requirements))
            {
                Some(required) => {
                    for file in required {
                        files.insert(file.path.clone(), file.clone());
                    }
                }
                None => missing_characters.push(character),
            }
        }
        let mut installed_files = Vec::new();
        let mut missing_files = Vec::new();
        let mut sizes = BTreeMap::new();
        for file in files.into_values() {
            check_existing_ancestors(
                directory
                    .join(&file.path)
                    .parent()
                    .expect("resource parent"),
            )
            .map_err(|e| e.to_string())?;
            let present = match fs::symlink_metadata(directory.join(&file.path)) {
                Ok(_) => true,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(error) => return Err(error.to_string()),
            };
            if present {
                verify_file(&directory, &file).map_err(|e| {
                    format!("Installed VoiceSet resource {} is invalid: {e}", file.path)
                })?;
                validate_resource(&directory.join(&file.path)).map_err(|e| e.to_string())?;
                installed_files.push(file);
            } else {
                if let Some(previous) = sizes.insert(file.sha256.clone(), file.size_bytes)
                    && previous != file.size_bytes
                {
                    return Err("Conflicting VoiceSet asset sizes".into());
                }
                missing_files.push(file);
            }
        }
        for file in &installed_files {
            if let Some(size) = sizes.remove(&file.sha256)
                && size != file.size_bytes
            {
                return Err("Conflicting VoiceSet asset sizes".into());
            }
        }
        let download_bytes = sizes.values().sum();
        Ok(VoiceSetInstallPlan {
            identity: self.identity.clone(),
            requirements,
            missing_characters,
            installed_files,
            missing_files,
            download_bytes,
        })
    }

    pub(super) async fn install(
        self,
        root: PathBuf,
        origin: NativeHttpsOrigin,
        plan: VoiceSetInstallPlan,
        stop: CancellationToken,
        progress: mpsc::UnboundedSender<NativeTransferProgress>,
    ) -> Result<NativePackageInstallResult, NativeHttpsError> {
        let _lock = ManagedLock::acquire(&root)
            .map_err(|_| NativeHttpsError::Invalid("VoiceSet storage is busy or invalid"))?;
        let requirements = plan.requirements;
        let (release, checked) = tokio::task::spawn_blocking({
            let root = root.clone();
            move || {
                let checked = self.plan(&root, requirements);
                (self, checked)
            }
        })
        .await
        .map_err(|_| NativeHttpsError::InstallerTask)?;
        let checked = checked
            .map_err(|_| NativeHttpsError::Invalid("VoiceSet installation state changed"))?;
        if checked.confirmation() != plan.confirmation()
            || plan.missing_characters.len() == CharacterId::ALL.len()
        {
            return Err(NativeHttpsError::Invalid(
                "VoiceSet plan changed or contains no compatible voices",
            ));
        }
        let stage = DownloadStage::new(&root, &release.identity.id)?;
        let transfer = NativeHttpsPackageTransfer::with_redirect_policy(
            Duration::from_secs(3600),
            redirects(&origin),
        )?;
        let mut transferred = 0;
        let mut downloaded: BTreeMap<String, PathBuf> = plan
            .installed_files
            .iter()
            .map(|file| {
                (
                    file.sha256.clone(),
                    release.directory(&root).join(&file.path),
                )
            })
            .collect();
        for file in &plan.missing_files {
            let target = stage.package.join(&file.path);
            fs::create_dir_all(target.parent().expect("resource parent"))?;
            if let Some(prior) = downloaded.get(&file.sha256) {
                fs::hard_link(prior, &target)?;
            } else {
                // Assets are flat and content-addressed under a release tag equal to the manifest digest.
                let url = endpoint(
                    &origin,
                    &format!("{}/{}", release.identity.revision, file.sha256),
                )?;
                transfer
                    .fetch_verified(
                        url,
                        &target,
                        &parse_sha256(&file.sha256)?,
                        DownloadSize::exact(file.size_bytes),
                        &stop,
                        Some((&progress, transferred, plan.download_bytes)),
                    )
                    .await?;
                transferred += file.size_bytes;
                downloaded.insert(file.sha256.clone(), target);
            }
        }
        ensure_not_cancelled(&stop)?;
        let _ = progress.send(NativeTransferProgress {
            phase: super::native_https::NativeTransferPhase::Publishing,
            transferred_bytes: transferred,
            planned_bytes: Some(plan.download_bytes),
        });
        tokio::task::spawn_blocking(move || {
            ensure_not_cancelled(&stop)?;
            let result = release.publish(&root, &stage, &plan);
            drop(_lock);
            result
        })
        .await
        .map_err(|_| NativeHttpsError::InstallerTask)?
    }

    fn publish(
        &self,
        root: &Path,
        stage: &DownloadStage,
        plan: &VoiceSetInstallPlan,
    ) -> Result<NativePackageInstallResult, NativeHttpsError> {
        publish_verified(
            root,
            &self.identity,
            &self.bytes,
            stage,
            &plan.missing_files,
        )
    }
}

pub(super) fn publish_verified(
    root: &Path,
    identity: &VoiceSetReference,
    bytes: &[u8],
    stage: &DownloadStage,
    files: &[NativeFileRef],
) -> Result<NativePackageInstallResult, NativeHttpsError> {
    for file in files {
        verify_file(&stage.package, file)?;
        validate_resource(&stage.package.join(&file.path))?;
    }
    let manifest_path = stage.package.join("manifest.json");
    let mut manifest = fs::File::create(manifest_path)?;
    manifest.write_all(bytes)?;
    manifest.sync_all()?;
    drop(manifest);
    let directory = root.join(&identity.id).join(&identity.revision);
    let reused = directory.try_exists()?;
    if reused {
        // Each published file is complete and verified; readiness requires every declared resource.
        for file in files {
            let target = directory.join(&file.path);
            check_existing_ancestors(target.parent().expect("resource parent"))?;
            fs::create_dir_all(target.parent().expect("resource parent"))?;
            check_path(target.parent().expect("resource parent"), true)?;
            fs::hard_link(stage.package.join(&file.path), &target)?;
            sync_dir(target.parent().expect("resource parent"))?;
        }
    } else {
        let parent = directory.parent().expect("set parent");
        check_existing_ancestors(parent)?;
        fs::create_dir_all(parent)?;
        check_path(parent, true)?;
        for file in files {
            for ancestor in stage
                .package
                .join(&file.path)
                .ancestors()
                .skip(1)
                .take_while(|dir| dir.starts_with(&stage.package))
            {
                sync_dir(ancestor)?;
            }
        }
        sync_dir(&stage.package)?;
        fs::rename(&stage.package, &directory)?;
        sync_dir(parent)?;
    }
    Ok(NativePackageInstallResult {
        model_id: identity.id.clone(),
        manifest_sha256: parse_sha256(&identity.revision)?,
        reused_package: reused && files.is_empty(),
        new_runtime_files: 0,
    })
}

pub(crate) fn validate_resource(path: &Path) -> Result<(), NativeHttpsError> {
    use std::io::Read;
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("wav") => {
            let mut header = [0; 12];
            fs::File::open(path)?.read_exact(&mut header)?;
            if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" || fs::metadata(path)?.len() < 44
            {
                return Err(NativeHttpsError::Invalid(
                    "VoiceSet audio reference is not WAV",
                ));
            }
        }
        Some("txt") => {
            let text = fs::read_to_string(path)?;
            if text.trim().is_empty() || text.contains('\0') {
                return Err(NativeHttpsError::Invalid(
                    "VoiceSet transcript is empty or invalid",
                ));
            }
        }
        Some("pth" | "index") => (),
        _ => return Err(NativeHttpsError::Invalid("Unsupported VoiceSet resource")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_runtime::{
        native_approval::NativePublisherKey,
        voice_set::{AudioReference, CharacterVoiceResources, ReferenceKind, RvcVoice},
    };
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };
    use serde_json::json;

    const PUBLISHER: &str = "fixture";
    const WAV: &[u8] = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\xbb\0\0\0\x77\x01\0\x02\0\x10\0data\x02\0\0\0\0\0";
    const TEXT: &[u8] = b"Fixture transcript";
    const WEIGHTS: &[u8] = b"Synthetic RVC data";

    struct Fixture {
        root: PathBuf,
        key: Ed25519KeyPair,
        verifier: NativePublisherVerifier,
    }
    impl Fixture {
        fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("voice-distribution-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&root).unwrap();
            let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
            let key = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
            let verifier = NativePublisherVerifier::new([NativePublisherKey {
                publisher_id: PUBLISHER.into(),
                ed25519_public_key: key.public_key().as_ref().try_into().unwrap(),
            }])
            .unwrap();
            Self {
                root,
                key,
                verifier,
            }
        }
        fn index(&self, generation: u64, manifest: &VoiceSetManifest) -> Vec<u8> {
            let payload =
                json!({"schema_version":1,"generation":generation,"sets":[serde_json::to_string(manifest).unwrap()]}).to_string();
            let signature = self
                .key
                .sign(format!("{SIGNING_DOMAIN}{payload}").as_bytes());
            serde_json::to_vec(&json!({"publisher_id":PUBLISHER,"payload":payload,"signature_base64":STANDARD.encode(signature.as_ref())})).unwrap()
        }
        fn release(&self) -> Release {
            Catalog::verify(
                &self.index(1, &fixture_manifest()),
                &self.verifier,
                PUBLISHER,
            )
            .unwrap()
            .releases
            .pop()
            .unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn file(path: String, data: &[u8]) -> NativeFileRef {
        NativeFileRef {
            path,
            size_bytes: data.len() as u64,
            sha256: digest(data),
        }
    }
    fn fixture_manifest() -> VoiceSetManifest {
        let characters = [CharacterId::Crazy, CharacterId::Kind]
            .into_iter()
            .map(|character| {
                let reference = AudioReference {
                    audio: file(format!("{character}/ref.wav"), WAV),
                    transcript: file(format!("{character}/ref.txt"), TEXT),
                };
                CharacterVoiceResources {
                    character,
                    short_reference: Some(reference.clone()),
                    long_reference: Some(reference),
                    rvc_v2: Some(RvcVoice {
                        checkpoint: file(format!("{character}/voice.pth"), WEIGHTS),
                        index: None,
                    }),
                }
            })
            .collect();
        VoiceSetManifest {
            schema_version: 1,
            id: "fixture".into(),
            version: "1".into(),
            name: "Test set".into(),
            locale: "ru".into(),
            authors: vec!["Test".into()],
            license: "fixture".into(),
            characters,
        }
    }

    #[test]
    fn signed_catalog_rejects_tampering_rollback_and_changed_versions() {
        let f = Fixture::new();
        let stop = CancellationToken::new();
        let mut manifest = fixture_manifest();
        let initial = f.index(2, &manifest);
        accept_index(&f.root, &f.verifier, PUBLISHER, &initial, &stop).unwrap();
        assert_eq!(
            cached(&f.root, &f.verifier, PUBLISHER).unwrap().generation,
            2
        );
        assert!(
            accept_index(
                &f.root,
                &f.verifier,
                PUBLISHER,
                &f.index(1, &manifest),
                &stop
            )
            .is_err()
        );
        manifest.name = "Changed".into();
        assert!(
            accept_index(
                &f.root,
                &f.verifier,
                PUBLISHER,
                &f.index(3, &manifest),
                &stop
            )
            .is_err()
        );
        manifest.version = "2".into();
        let mut tampered: serde_json::Value =
            serde_json::from_slice(&f.index(3, &manifest)).unwrap();
        tampered["payload"] = json!("{}");
        assert!(
            accept_index(
                &f.root,
                &f.verifier,
                PUBLISHER,
                &serde_json::to_vec(&tampered).unwrap(),
                &stop
            )
            .is_err()
        );
        assert_eq!(read_index(&f.root.join("index.json")).unwrap(), initial);
        accept_index(
            &f.root,
            &f.verifier,
            PUBLISHER,
            &f.index(3, &manifest),
            &stop,
        )
        .unwrap();
        assert_eq!(
            cached(&f.root, &f.verifier, PUBLISHER).unwrap().generation,
            3
        );
    }

    #[tokio::test]
    async fn partial_publication_reuses_resources_and_rejects_stale_confirmation() {
        let f = Fixture::new();
        let release = f.release();
        let short = VoiceRequirements::for_package("f5-tts", false).unwrap();
        assert_eq!(short.reference, Some(ReferenceKind::Short));
        let plan = release.plan(&f.root, short).unwrap();
        assert_eq!(plan.missing_files.len(), 4);
        assert_eq!(plan.missing_characters.len(), 7);
        assert_eq!(plan.download_bytes, (WAV.len() + TEXT.len()) as u64);
        let stage = DownloadStage::new(&f.root, "fixture").unwrap();
        for item in &plan.missing_files {
            let path = stage.package.join(&item.path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(
                path,
                if item.path.ends_with(".wav") {
                    WAV
                } else {
                    TEXT
                },
            )
            .unwrap();
        }
        fs::write(stage.package.join("Crazy/ref.wav"), b"corrupted").unwrap();
        assert!(release.publish(&f.root, &stage, &plan).is_err());
        assert!(!release.directory(&f.root).exists());
        fs::write(stage.package.join("Crazy/ref.wav"), WAV).unwrap();
        release.publish(&f.root, &stage, &plan).unwrap();
        let set = VoiceSet::open(&f.root, &release.identity).unwrap();
        assert_eq!(
            set.reference(CharacterId::Crazy, ReferenceKind::Short)
                .unwrap()
                .wav,
            WAV
        );
        let standalone = VoiceRequirements::for_package("silero-tts", false).unwrap();
        assert!(!standalone.rvc && standalone.reference.is_none());
        let rvc = VoiceRequirements::for_package("silero-tts", true).unwrap();
        let next = release.plan(&f.root, rvc).unwrap();
        assert_eq!(next.download_bytes, WEIGHTS.len() as u64);
        for family in ["fish-speech-1.5", "f5-tts", "omnivoice"] {
            let combined = release
                .plan(
                    &f.root,
                    VoiceRequirements::for_package(family, true).unwrap(),
                )
                .unwrap();
            assert_eq!(combined.missing_files, next.missing_files);
            assert_eq!(combined.download_bytes, next.download_bytes);
        }
        let stage = DownloadStage::new(&f.root, "fixture").unwrap();
        for item in &next.missing_files {
            let path = stage.package.join(&item.path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, WEIGHTS).unwrap();
        }
        release.publish(&f.root, &stage, &next).unwrap();
        let combined = release
            .plan(
                &f.root,
                VoiceRequirements::for_package("fish-speech-1.5", true).unwrap(),
            )
            .unwrap();
        assert!(combined.missing_files.is_empty());
        assert_eq!(combined.download_bytes, 0);
        let identity = release.identity.clone();
        let (progress, _) = mpsc::unbounded_channel();
        let result = release
            .install(
                f.root.clone(),
                NativeHttpsOrigin::parse("https://example.invalid/").unwrap(),
                next,
                CancellationToken::new(),
                progress,
            )
            .await;
        assert!(
            result.is_err(),
            "stale confirmation must fail before network work"
        );
        let set = VoiceSet::open(&f.root, &identity).unwrap();
        assert!(set.rvc_voice(CharacterId::Crazy).unwrap().verify().is_ok());
    }
    #[tokio::test]
    async fn verified_local_aliases_do_not_download_again() {
        let f = Fixture::new();
        let release = f.release();
        let directory = release.directory(&f.root);
        fs::create_dir_all(directory.join("Crazy")).unwrap();
        fs::write(directory.join("manifest.json"), &release.bytes).unwrap();
        fs::write(directory.join("Crazy/ref.wav"), WAV).unwrap();
        fs::write(directory.join("Crazy/ref.txt"), TEXT).unwrap();
        let requirements = VoiceRequirements::for_package("f5-tts", false).unwrap();
        let plan = release.plan(&f.root, requirements).unwrap();
        assert_eq!(plan.missing_files.len(), 2);
        assert_eq!(plan.download_bytes, 0);
        let (progress, _) = mpsc::unbounded_channel();
        let identity = release.identity.clone();
        release
            .install(
                f.root.clone(),
                NativeHttpsOrigin::parse("https://example.invalid/").unwrap(),
                plan,
                CancellationToken::new(),
                progress,
            )
            .await
            .unwrap();
        let set = VoiceSet::open(&f.root, &identity).unwrap();
        assert_eq!(
            set.reference(CharacterId::Kind, ReferenceKind::Short)
                .unwrap()
                .wav,
            WAV
        );
    }
}
