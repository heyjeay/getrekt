# GetRekt

Lightweight screen recorder with a Dynamic Island–style HUD and a social clip feed.

**Stack:** Tauri 2 (Rust) · Vue 3 + Vite · Tailwind v4 · Vue Router

## Run

```bash
npm install
npm run tauri dev
```

Release build (NSIS installer in `src-tauri/target/release/bundle/nsis`):

```bash
npm run tauri build
```

Requires Windows 10 2004+ (Windows 11 recommended so the yellow capture border can be hidden).

## How it works

| Piece | Where | Notes |
| --- | --- | --- |
| Capture | `src-tauri/src/recorder.rs` | Windows Graphics Capture → Media Foundation H.264. Frames stay on the GPU; captures wider than 4096px are scaled on the GPU. |
| Source detection | `src-tauri/src/sources.rs` | **Auto** records the running game (foreground first), recognised by store install folders, known exes, Unreal `-Shipping` builds, or a borderless/fullscreen window. Falls back to the main display. You can also pick a display or any window. |
| Audio | `src-tauri/src/audio.rs` | WASAPI loopback + optional mic, mixed on a wall clock so silence never desyncs the track. **Everything** skips virtual mixers (SteelSeries Sonar, Voicemeeter, VB-Cable…) and records the physical output that receives their mix. **Game only** uses per-process loopback. |
| Pause | vendored `windows-capture` | Paused time is collapsed out of the video. See `src-tauri/vendor/windows-capture/PATCHES.md`. |
| Island | `island` window → `src/views/IslandView.vue` | Peeks for 7s on start/pause/resume, 4s on finish. Always on top, never takes focus, **excluded from capture**. |
| Settings | `src-tauri/src/settings.rs` | Saved to `%APPDATA%\gg.getrekt.app\settings.json`. |
| Library | `src-tauri/src/library.rs` | `.mp4` + `.jpg` thumbnail + `.json` metadata, in `Videos\GetRekt\` or a folder you choose. Delete goes to the Recycle Bin. |
| Social | `src/composables/useSocial.ts` | Mock data until `VITE_API_URL` is set (see `.env.example`). |

One Vite bundle serves all three windows (`main`, `splash`, `island`); `src/main.ts` picks the route from the window label.

## Controls

| Action | Default hotkey | Island |
| --- | --- | --- |
| Start / stop recording | `F4` | Hover → stop button |
| Pause / resume | `Shift+F4` | Click the ring |
| Open finished clip | — | Click the island |

Hotkeys are rebindable in **Settings**. Closing the main window keeps GetRekt in the tray so hotkeys keep working; quitting mid-recording saves the clip first.

## Diagnostics

```bash
cargo run --example capture_smoke
```

Records ~7s (with a 3s pause) and reports detected sources, chosen audio outputs and audio level.

```bash
cargo run --example audio_probe -- path/to/clip.mp4
```

Lists audio devices (default marked `*`) and measures a clip's audio loudness.

## Debugging

- Rust: `DEBUG` in `src-tauri/src/config.rs`
- Frontend: `debug` in `src/config.ts`

## Brand assets

- **App / tray / installer icon:** generated from `src-tauri/icons/app-icon.png`. After changing it, regenerate:

```bash
npx tauri icon src-tauri/icons/app-icon.png -o src-tauri/icons
```

- **Splash screen:** `public/splash.html` (static, so it paints before the app bundle loads) uses `public/splash/icon.png`. Copy the app icon there too when it changes. The backend holds the splash for at least 1.1s (`SPLASH_MIN` in `src-tauri/src/lib.rs`).
