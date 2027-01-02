# Bundled online components

The Windows application includes standalone yt-dlp (including its EJS scripts), Deno, FFmpeg/ffprobe,
Eclipse Temurin Java, and an independent NewPipeExtractor Java bridge. Users do not install these tools.
The Android application builds the same NewPipeExtractor operations into its APK and runs them on
the Android runtime. Android uses Rhino directly and includes the NewPipe license and these notices
in the APK's `assets/newpipe` directory. The Android Gradle build also packages yt-dlp,
Python and QuickJS through youtubedl-android. The APK overrides the library script with the
verified yt-dlp zipapp from the same upstream release as the Windows executable.
Exact download URLs and SHA-256 hashes are recorded in `artifacts.lock.json` beside this file.

- yt-dlp: https://github.com/yt-dlp/yt-dlp (Unlicense for the project source; inspect the notices
  for the exact executable. Standalone builds incorporate dependencies with their own licenses).
- Deno: https://github.com/denoland/deno (MIT).
- youtubedl-android: https://github.com/yausername/youtubedl-android/releases/tag/0.18.1
  (GPL-3.0, Maven Central `io.github.junkfood02.youtubedl-android:library:0.18.1`).
- Python: https://www.python.org/psf/license/ (PSF License).
- QuickJS: https://bellard.org/quickjs/ (MIT).
- FFmpeg: https://ffmpeg.org/ (GPL build; distribution licenses included).
- Eclipse Temurin: https://adoptium.net/ (GPLv2 with Classpath Exception; runtime legal notices included).
- NewPipeExtractor: https://github.com/TeamNewPipe/NewPipeExtractor/tree/v0.27.3 (GPLv3 or later).
- Bridge: GPLv3 or later. The repository contains the shared `tools/newpipe/shared/ResonanceExtractor.java`,
  Windows `tools/newpipe/ResonanceBridge.java`, and Android `AndroidYoutubeExtractor.java` under
  `src-tauri/gen/android/app/src/main/java/com/virya/tauri_app`. The Windows bundle includes both of
  its Java source files next to their classes.
- Kotlin standard library: https://github.com/JetBrains/kotlin (Apache-2.0).
- nanojson: https://github.com/TeamNewPipe/nanojson (MIT).
- jsoup: https://jsoup.org/ (MIT).
- protobuf-javalite: https://github.com/protocolbuffers/protobuf (BSD-3-Clause).
- Rhino / rhino-engine: https://github.com/mozilla/rhino (MPL-2.0).
- jsr305: https://github.com/findbugsproject/findbugs (BSD-3-Clause).

The NewPipe bridge is independently implemented. Spotube was read as an architectural reference
(Music song filters, separate stream extraction and download conversion); no Spotube code is copied.

## Source for release artifacts

The Resonance source archive on the same release includes the Windows bridge, the Android
adapter, the shared extractor code, and the application build scripts. Source for the bundled
NewPipeExtractor is available at [v0.27.3](https://github.com/TeamNewPipe/NewPipeExtractor/tree/v0.27.3).
The exact nanojson revision is [e9d656dd](https://github.com/TeamNewPipe/nanojson/tree/e9d656ddb49a412a5a0a5d5ef20ca7ef09549996).
The Android JAR versions and download locations are recorded in `artifacts.lock.json`.

Official Windows releases use FFmpeg compiled by `tools/releases/build-windows-ffmpeg.sh`.
The exact upstream source archive is available alongside the installer. The installed
`ffmpeg-distribution/BUILD.txt` records the source checksum, build configuration, and compiler.
Local development uses [Gyan's essentials build](https://github.com/GyanD/codexffmpeg/releases/tag/9.0.2)
by default. Its original build information and license are in `ffmpeg-distribution`.
The [yt-dlp release](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12),
[Deno source](https://github.com/denoland/deno/tree/v2.9.10), and
[Temurin release](https://github.com/adoptium/temurin17-binaries/releases/tag/jdk-17.0.21%2B9)
correspond to the other bundled executables. Before publishing, check that the chosen source
distribution covers the exact binary builds and all components that require corresponding source.

The Windows analysis fallback includes Microsoft.ML.OnnxRuntime.DirectML 1.23.0
and Microsoft.AI.DirectML 1.15.4. Their licenses and notices are in the directml
resource directory. The build extracts only the Windows x64 runtime and notices.

The yt-dlp PO token plugins are [BgUtils 2.0.2](https://github.com/Brainicism/bgutil-ytdlp-pot-provider/tree/26475e9d3665b972c4aeb83b4dbaafcf64b88438)
(GPL-3.0-only) and [WPC 1.1.2](https://github.com/coletdjnz/yt-dlp-getpot-wpc)
(MIT). The bundle retains wheel notices. Resonance uses the local script provider
and omits the HTTP service. Windows includes [Node.js 24.18.0](https://nodejs.org/dist/v24.18.0/),
[node-canvas 3.2.3](https://github.com/Automattic/node-canvas/releases/tag/v3.2.3)
and the script's locked npm dependencies. WPC requires a compatible desktop browser.
Android includes the plugin sources and uses the existing resolver fallback when
their desktop runtimes are unavailable. See pot.lock.json for the pinned artifacts.
