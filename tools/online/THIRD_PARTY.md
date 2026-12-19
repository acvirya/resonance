# Bundled online components

The Windows application includes standalone yt-dlp (including its EJS scripts), Deno, FFmpeg/ffprobe,
Eclipse Temurin Java, and an independent NewPipeExtractor Java bridge. Users do not install these tools.
The Android application builds the same NewPipeExtractor operations into its APK and runs them on
the Android runtime. Android uses Rhino directly and includes the NewPipe license and these notices
in the APK's `assets/newpipe` directory.
Exact download URLs and SHA-256 hashes are recorded in `artifacts.lock.json` beside this file.

- yt-dlp: https://github.com/yt-dlp/yt-dlp (Unlicense for the project source; inspect the notices
  for the exact executable. Standalone builds incorporate dependencies with their own licenses).
- Deno: https://github.com/denoland/deno (MIT).
- FFmpeg Gyan essentials: https://github.com/GyanD/codexffmpeg (GPL build; distribution licenses included).
- Eclipse Temurin: https://adoptium.net/ (GPLv2 with Classpath Exception; runtime legal notices included).
- NewPipeExtractor: https://github.com/TeamNewPipe/NewPipeExtractor/tree/v0.27.1 (GPLv3 or later).
- Bridge: GPLv3 or later. The repository contains the shared `tools/newpipe/shared/ResonanceExtractor.java`,
  Windows `tools/newpipe/ResonanceBridge.java`, and Android `AndroidYoutubeExtractor.java` under
  `src-tauri/gen/android/app/src/main/java/com/virya/tauri_app`. The Windows bundle includes both of
  its Java source files next to their classes.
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
NewPipeExtractor is available at [v0.27.1](https://github.com/TeamNewPipe/NewPipeExtractor/tree/v0.27.1).
The exact nanojson revision is [e9d656dd](https://github.com/TeamNewPipe/nanojson/tree/e9d656ddb49a412a5a0a5d5ef20ca7ef09549996).
The Android JAR versions and download locations are recorded in `artifacts.lock.json`.

For the Windows FFmpeg and ffprobe executables, the packaged `ffmpeg-distribution/README.txt`
records [source revision 946fcce07b](https://github.com/FFmpeg/FFmpeg/commit/946fcce07b), the build
configuration, and the libraries linked into [Gyan's essentials build](https://github.com/GyanD/codexffmpeg/releases/tag/9.0.2).
The [yt-dlp release](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.10.26),
[Deno source](https://github.com/denoland/deno/tree/v2.9.8), and
[Temurin release](https://github.com/adoptium/temurin17-binaries/releases/tag/jdk-17.0.21%2B9)
correspond to the other bundled executables. Before publishing, check that the chosen source
distribution covers the exact binary builds and all components that require corresponding source.
