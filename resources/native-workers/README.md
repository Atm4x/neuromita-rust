# Native worker metadata

`staged-release-index.json` is the supplied Windows x86_64 release snapshot. It pins packages, not individual model variants. Dettato remains hidden. Do not infer a model identifier, backend, or download plan from a package name.

The `metadata/<package_id>/<archive_sha256>` directories contain the original manifests and install plans extracted from the matching release ZIPs after size and SHA-256 verification. These files populate the typed catalog on a clean profile. For an installed package, Core verifies the retained archive and reads its metadata directly. Installation verifies the exact archive and compares its metadata with the bundled copy when available. Worker archives, DLLs and weights are supplied separately.

When refreshing the release index discovers a revision newer than the embedded metadata, AI Hub shows its package and installation action. Model cards appear once the downloaded archive has been verified.
