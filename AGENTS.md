# Bud Office

Bud Office is a Rust and raylib app for Gizlet OS. Keep its 640×480 views usable with the handheld controls. Use gizlet-device-input for bindings and `GIZLET_SAVE_DIR` for paired computers and settings. See the [README](README.md) for the pairing flow, keyboard controls and asset credits.

Use `./scripts/dev.sh run` for a desktop session, `./scripts/dev.sh build` for a release build and `./scripts/dev.sh test` for unit tests. `./scripts/dev.sh package` uses the existing ARM64 runtime build and includes the art, audio and license notices.

A `/ci` comment runs the required CI check on a pull request. Every push to `main` publishes a development package. Keep the version in `gizlet.toml` plain. A matching `v<version>` tag on `main` publishes to stable. Raise the version after a stable release so development builds sort above it.
