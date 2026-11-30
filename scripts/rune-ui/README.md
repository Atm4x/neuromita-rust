# Rune desktop migration — first cutover

The default Cargo features now use Rune, not Slint. The old Slint source is retained for reference and explicit `--no-default-features --features sqlite-system,gui,mcp` builds; its full legacy build is not validated by this cutover.

The native GUI owns an existing `DesktopRuntime` and launcher controller. `desktop-common` contains the shared protocol and adapters; the Rune state projects Core updates. Actions are dispatched through the existing command channel. No second application service is introduced. `--ui-preview` deliberately runs isolated mock data and does not resolve a portable profile, start Core/AI workers, or execute launcher commands. It is not a fallback for normal startup.

```powershell
cargo +1.100.0 build --locked --offline --bin neuromita
.\target\debug\neuromita.exe
.\target\debug\neuromita.exe --ui-preview --snap home.png --tree home.json --size 1440x900 --scale 1 --settle
.\target\debug\neuromita.exe --ui-preview --script scripts/rune-ui/locale.json --snap english.png --tree english.json --size 1120x680 --scale 1 --settle --fps 10 --at 1.1
```

All semantic colors are defined in `theme.rs`; localization declarations live in `strings.rs`. UI changes not introducing strings do not invalidate localization generation. Live language changes await the Core settings persistence acknowledgement, then rebuild the view in place. Preview language changes are synchronous and exercise the same view localization without writing settings.

Home/About/desktop shell are the first visual slice. Settings, Releases, Sandbox, AI Hub and onboarding have partial real adapters. Gallery, Wiki and Logs are explicit migration placeholders. Settings model management, full voice capture, AI Hub installation/configuration and other old views remain to be ported before feature parity. No Windows run has been certified by this slice.
