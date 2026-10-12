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
| Audio | `src-tauri/src/audio.rs` | WASAPI loopback + optional mic, mixed on a wall clock so silence never desyncs the track. **Everything** skips virtual mixers (SteelSeries Sonar, Voicemeeter, VB-Cable…) and records the physical output that receives their mix. **This app** (default) records only the recorded window's process tree via per-process loopback, so Discord and music stay out; display recordings capture everything. |
| Instant replay | `src-tauri/src/replay/` | A second background capture encodes into rolling 5s MP4 segments in `%LOCALAPPDATA%\gg.getrekt.app\replay`. Saving finishes the live segment and joins the newest ones with Media Foundation passthrough (no re-encode, ~150ms). The encoder keyframes every ~1s, so clips land within a second of the chosen length. Follows Auto game detection every 5s. |
| Pause | vendored `windows-capture` | Paused time is collapsed out of the video. See `src-tauri/vendor/windows-capture/PATCHES.md`. |
| Island | `island` window → `src/views/IslandView.vue` | Peeks for 7s on start/pause/resume, 4s on finish. Always on top, never takes focus, **excluded from capture**. |
| Settings | `src-tauri/src/settings.rs` | Saved to `%APPDATA%\gg.getrekt.app\settings.json`. |
| Library | `src-tauri/src/library.rs` | `.mp4` + `.jpg` thumbnail + `.json` metadata, in `Videos\GetRekt\` or a folder you choose. Delete goes to the Recycle Bin. |
| Sharing (P2P) | `src-tauri/src/share/` | Your PC is the server for your posted clips. See **Sharing** below. |

One Vite bundle serves all three windows (`main`, `splash`, `island`); `src/main.ts` picks the route from the window label.

## Sharing (P2P)

Nothing is hosted online. The PC that recorded a clip streams it, stores its replies and relays chat.

```
 friend's GetRekt ─┐                       ┌─ /api/host            who you are + posted clips
                   ├── http/ws ──► your PC ┼─ /api/clips/{id}/video MP4 with range requests (seeking)
 browser (link)  ──┘   (UPnP port)         ├─ /ws                   replies, likes, typing, presence
                                           └─ /                     watch page (dist/watch.html)
```

- **Off by default.** With sharing off the server only listens on `127.0.0.1`, so this app can still use replies on your own clips. Turn it on in **Settings → Sharing**.
- **Reaching you:** on, GetRekt listens on the network (port 47800, or the next free one) and asks your router to forward it with UPnP. The router lease is renewed every 30 min and removed when GetRekt quits. Carrier-grade NAT (shared public IPs) can't be opened; friends on the same network still work.
- **Access:** every invite link carries a random key (`?k=`). Without it, only the page shell loads. Only **posted** clips are served. Reset the link in Settings to revoke everyone.
- **Data:** replies, likes and viewer counts are saved as `<clip>.social.json` next to the clip and deleted with it.
- **Friends:** paste someone's invite link in Feed → Add friend. Their posted clips stream from their PC into your Feed while their GetRekt is running.
- **Limits:** links are plain HTTP (no TLS), so treat them like passwords. There's no viewer relay tree like the original P2P prototype: for on-demand clips the host serves each viewer directly. A relay tree would matter for watch parties or live streaming.

## Controls

| Action | Default hotkey | Island |
| --- | --- | --- |
| Save instant replay (last 30s by default) | `F4` | Shows "Replay Saved" |
| Start / stop recording | `F5` | Hover → stop button |
| Pause / resume | `Shift+F5` | Click the ring |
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

```bash
cargo run --example app_audio_probe -- <pid> [seconds]
```

Captures only one process tree's audio and reports its level, to confirm **This app** leaves other apps out.

```bash
cargo run --example replay_join_probe -- out.mp4 <skip_seconds> segment1.mp4 segment2.mp4 ...
cargo run --example timeline_probe -- clip.mp4
```

Join replay segments the way Save replay does, and check a clip's frame timeline for gaps or jumps.

The watch page is served from `dist/`, which `npm run dev` builds before starting Vite. If you change `src/watch/`, run `npm run build` to see it on the share server.

## Releasing tester builds

Testers download from [heyjeay/getrekt_public](https://github.com/heyjeay/getrekt_public), and installed copies update themselves from its latest release.

1. Write `release-notes/v<version>.md`.
2. `npm run release -- <version>` bumps the version in `package.json`, `tauri.conf.json` and `Cargo.toml`, builds the NSIS installer, signs it, and stages `release/v<version>/` with the installer and `latest.json`.
3. Publish. Without flags the script opens the pre-filled "new release" page in your browser, plus Explorer on the staged folder: drag in the installer and `latest.json`, then click **Publish release** (not a pre-release). Or add `--publish` with `GITHUB_TOKEN` set to upload automatically, and `--no-open` to skip opening windows.

The app checks `releases/latest/download/latest.json` 8 seconds after launch and every 30 minutes, then shows a blue Update pill in the header. Updates are verified against the public key in `tauri.conf.json`. The private key lives at `%USERPROFILE%\.tauri\getrekt.key`, outside the repo. **Back it up:** without it, installed copies can never be updated again.

## Debugging

- Rust: `DEBUG` in `src-tauri/src/config.rs`
- Frontend: `debug` in `src/config.ts`

## Brand assets

- **App / tray / installer icon:** generated from `src-tauri/icons/app-icon.png`. After changing it, regenerate:

```bash
npx tauri icon src-tauri/icons/app-icon.png -o src-tauri/icons
```

- **Splash screen:** `public/splash.html` (static, so it paints before the app bundle loads) uses `public/splash/icon.png`. Copy the app icon there too when it changes. The backend holds the splash for at least 1.1s (`SPLASH_MIN` in `src-tauri/src/lib.rs`).
