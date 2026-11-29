# Native worker metadata

`staged-release-index.json` is the supplied Windows x86_64 release snapshot. It pins packages, not individual model variants. Dettato remains hidden. Do not infer a model identifier, backend, or download plan from a package name.

On an installed profile the catalog validates the retained archive and reads its metadata. On a clean profile it reads separately supplied metadata from `UserData/AIData/WorkerMetadata/<package_id>/<archive_sha256>/worker-package.json` (RVC: `worker-manifest.json`), with any referenced `install_plan` at its relative path. Sidecar metadata is not a proof of archive installation; package/weight operations still validate the exact archive. No worker archives, DLLs or weights are bundled in Git.

This is a migration checkpoint: the old worker page remains until clean-profile metadata and the integrated operations are verified. Voice selection, RAG binding, historical revisions, and Windows end-to-end acceptance still require completion.
