# Android pilot

The ARM64 debug build uses the package `com.virya.tauri_app.debug`. Its app data is isolated from the release package. The Android APK omits desktop extractor binaries and the MERT inference models. Local recommendations can read characteristics generated on desktop.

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
| Explore, stream resolution, and downloads | Track search, artist search, stream resolution, and download returned errors for missing desktop extractors. These routes need an Android-compatible YouTube resolver. |

The release manifest was checked for loopback audio access. A signed release, playback with the screen locked, background media controls, and sync still need device testing.

## Repeat the smoke test

Use JDK 17, Android SDK Platform 36, NDK `28.2.13676358`, and an authorized ARM64 device with USB debugging. Set up the Android toolchain before building. [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/#android) · [Android Debug Bridge](https://developer.android.com/tools/adb)

```powershell
npm run tauri -- android build --debug --apk --target aarch64 --ci
adb install -r --user 0 src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
adb shell am start -W --user 0 -n com.virya.tauri_app.debug/com.virya.tauri_app.MainActivity
node tools/android/device-smoke.mjs --count 0
```

For a populated test profile, take consistent SQLite snapshots of `local.db` and `events.db` with `VACUUM INTO` and run `PRAGMA quick_check` on the copies. Stage only the sample audio, covers, and manifests under `music-library/`, and retain only their asset records in the copied catalogue. Exclude credentials, desktop worker settings, pending jobs, and Undo data. Stop the debug package before importing the archive into its sandbox with `adb shell run-as com.virya.tauri_app.debug`. Preserve any existing debug profile separately before importing another fixture.

Use the actual track count and the YouTube ID of one of the sample downloads. `--radio` is optional and makes a live provider request.

```powershell
node tools/android/device-smoke.mjs --count 4740 --sample SAMPLE_VIDEO_ID --radio dQw4w9WgXcQ
adb shell am force-stop --user 0 com.virya.tauri_app.debug
adb shell am start -W --user 0 -n com.virya.tauri_app.debug/com.virya.tauri_app.MainActivity
node tools/android/device-smoke.mjs --count 4740 --sample SAMPLE_VIDEO_ID --resume
```
