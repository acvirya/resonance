# Android pilot

The ARM64 debug build uses the package `com.virya.tauri_app.debug`. Its app data is isolated from the release package. The Android APK omits desktop extractor binaries and the MERT inference models. Local recommendations can read characteristics generated on desktop.

Android bundles NewPipeExtractor 0.27.3 and yt-dlp 2026.12.12 via youtubedl-android 0.18.1. The resolver starts with NewPipe and remembers the last successful provider per operation. Android runs the shared extractor operations through JNI on a bounded set of background workers. Explore searches YouTube and YouTube Music. Android uses the same catalogue, audio proxy, and managed download storage as desktop. The build verifies the NewPipe dependencies against the pinned SHA-256 values in `tools/online/artifacts.lock.json`. [NewPipeExtractor 0.27.3](https://github.com/TeamNewPipe/NewPipeExtractor/tree/v0.27.3)

## Physical device results

The pilot ran on a Samsung Galaxy A35 with Android 16 (API 36).

| Scenario | Result |
| --- | --- |
| First launch with empty data | Mobile bottom navigation and native catalogue calls passed. |
| Windows catalogue snapshot | All 4,740 Collections entries were available through native IPC, including the final row. The snapshot contained 116 favorites, 3 playlists, and 5,088 track characteristic links. Collections search worked in the Android UI. |
| Downloaded playback | The Downloads view listed three sample files. A sample played through the local audio proxy, then seek and pause worked through the UI. |
| Restart after force-stop | The queue and selected track were restored in a paused state. |
| Local recommendations | An imported track produced 25 candidates. |
| YouTube Music Radio | A live HTTPS request returned 49 tracks. |
| Explore | Live track search returned additional unique results on the next page. Japanese characters survived the artist search and the selected artist returned a catalogue. Exact-video metadata included the artist. |
| Online playback | NewPipe resolved a fresh stream and the selected Explore result played in the Android WebView through the loopback proxy. |
| New download | An uncached 16-second track was downloaded and published to managed storage. It appeared in Downloaded and played when the WebView reported an offline connection. The test simulated the WebView's offline signal while leaving the device network available. |
| Android Back | With the queue open over the full player, the first Back closed the drawer, the second closed the full player, and the third returned to Library. |
| Screen-off playback | When the first downloaded track ended, the second downloaded track started and advanced with the device screen off. Repeat One restarted the sample with the screen off. |
| Background media controls | Android registered the media session and posted a foreground media notification. The smoke test checks that the service stays in the foreground after pausing for 16 seconds with the screen off. Android media commands must resume and move backward and forward without reporting a media control error. |

The release manifest was checked for loopback audio access. Two-way Drive sync was tested with the debug APK. Use the [release checklist](RELEASE.md) for device tests of the signed APK, including upgrade and OAuth consent with the release certificate.

Settings → Error Log lists application errors from the last 30 days, including runtime, playback, downloads, and background extraction errors reported by the app. The log is stored on the device and scrubs credentials and stream access tokens from recorded messages.

## Repeat the smoke test

Use JDK 17, Android SDK Platform 36, NDK `28.2.13676358`, and an authorized ARM64 device with USB debugging. Set up the Android toolchain before building. [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/#android) · [Android Debug Bridge](https://developer.android.com/tools/adb)

```powershell
npm run tauri -- android build --debug --apk --target aarch64 --ci
adb install -r --user 0 src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
adb shell am start -W --user 0 -n com.virya.tauri_app.debug/com.virya.tauri_app.MainActivity
node tools/android/device-smoke.mjs --count 0
```

For a populated test profile, take consistent SQLite snapshots of `local.db` and `events.db` with `VACUUM INTO` and run `PRAGMA quick_check` on the copies. Stage only the sample audio, covers, and manifests under `music-library/`, and retain only their asset records in the copied catalogue. Exclude credentials, desktop worker settings, pending jobs, and Undo data. Stop the debug package before importing the archive into its sandbox with `adb shell run-as com.virya.tauri_app.debug`. Preserve any existing debug profile separately before importing another fixture.

Use the actual track count and the YouTube ID of one of the sample downloads. `--radio` makes a live radio request. `--online` checks Android extractor diagnostics, track search pagination, Japanese artist search, the artist's catalogue, metadata, stream resolution, and playback in Explore. `--download` accepts the YouTube ID of a Collections track up to two minutes long. An uncached fixture exercises the network transfer and publication. An already downloaded fixture only exercises offline playback.

```powershell
node tools/android/device-smoke.mjs --count 4740 --sample SAMPLE_VIDEO_ID --radio dQw4w9WgXcQ
adb shell am force-stop --user 0 com.virya.tauri_app.debug
adb shell am start -W --user 0 -n com.virya.tauri_app.debug/com.virya.tauri_app.MainActivity
node tools/android/device-smoke.mjs --count 4740 --sample SAMPLE_VIDEO_ID --resume
node tools/android/device-smoke.mjs --count 4740 --online --download SHORT_COLLECTIONS_VIDEO_ID
```

With the debug app running in the foreground on an unlocked device, pass the YouTube IDs of two downloaded tracks. Use a short first track so the playback test can wait for its natural end. The test replaces the debug playback queue and turns the screen off. Wake the device afterward and unlock it if prompted. Use `--back-only` for navigation or `--foreground-only` for the screen-off pause and resume check.

Paused playback controls remain available for up to ten minutes. Dismissing the paused controls, clearing the queue, or removing the app from Recents ends the foreground session sooner. After the session ends, resume from the app to show the controls again.

```powershell
node tools/android/playback-smoke.mjs SHORT_DOWNLOADED_VIDEO_ID NEXT_DOWNLOADED_VIDEO_ID
```
