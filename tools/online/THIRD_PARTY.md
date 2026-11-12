# Bundled online components

The Windows application includes standalone yt-dlp (including its EJS scripts), Deno, FFmpeg/ffprobe,
Eclipse Temurin Java, and an independent NewPipeExtractor Java bridge. Users do not install these tools.
Exact download URLs and SHA-256 hashes are recorded in `artifacts.lock.json` beside this file.

- yt-dlp: https://github.com/yt-dlp/yt-dlp (Unlicense; executable dependencies retain their licenses).
- Deno: https://github.com/denoland/deno (MIT).
- FFmpeg Gyan essentials: https://github.com/GyanD/codexffmpeg (GPL build; distribution licenses included).
- Eclipse Temurin: https://adoptium.net/ (GPLv2 with Classpath Exception; runtime legal notices included).
- NewPipeExtractor: https://github.com/TeamNewPipe/NewPipeExtractor/tree/v0.27.1 (GPLv3 or later).
- Bridge: GPLv3 or later; complete `ResonanceBridge.java` source is shipped next to its classes.
- nanojson: https://github.com/TeamNewPipe/nanojson (MIT).
- jsoup: https://jsoup.org/ (MIT).
- protobuf-javalite: https://github.com/protocolbuffers/protobuf (BSD-3-Clause).
- Rhino / rhino-engine: https://github.com/mozilla/rhino (MPL-2.0).
- jsr305: https://github.com/findbugsproject/findbugs (BSD-3-Clause).

The NewPipe bridge is independently implemented. Spotube was read as an architectural reference
(Music song filters, separate stream extraction and download conversion); no Spotube code is copied.
