# MERT artifacts and parity checks

The exporter builds a desktop artifact package from the local `MERT-95M-Analysis` experiment. It exports a GPU FP16 graph and a CPU FP32 graph from the same FP16 checkpoint. Both return FP32 frame means for layers 6–10. The package includes the genre, mood, arousal, and vocal probes, the graph and source digests, the preprocessing contract, and license notices. Model weights and audio fixtures are generated or supplied locally.

Use Python 3.11 with the experiment's dependencies, including PyTorch 2.8 and Transformers 4.46.3. The parity check uses the original FP16 PyTorch reference on a CUDA GPU for both backends. FFmpeg must be on PATH. Keep the output directory outside the worktree and allow about 460 MiB for both ONNX graphs.

```powershell
$experiment = Resolve-Path '..\MERT-95M-Analysis'
$python = Join-Path $experiment '.venv\Scripts\python.exe'
$scratch = Join-Path $env:TEMP 'resonance-mert-check'
$package = Join-Path $scratch 'artifacts'
$dependencies = Join-Path $scratch 'deps'
& $python -m pip install --target $dependencies 'numpy==1.26.4' 'onnx==1.19.1' 'onnxruntime-gpu==1.23.2' 'nvidia-ml-py==13.580.82'
$env:PYTHONPATH = $dependencies

& $python -B -m unittest discover -s tools/recommendation -v
& $python -B tools/recommendation/export_mert.py --experiment $experiment --output $package

$fma = Join-Path $experiment 'datasets\FMA\000\000002.mp3'
$deam = Join-Path $experiment 'datasets\DEAM\DEAM_audio\MEMD_audio\2025.mp3'
foreach ($backend in @('cuda', 'cpu')) {
    & $python -B tools/recommendation/verify_mert.py --experiment $experiment --artifacts $package --backend $backend --audio $fma --audio $deam --require-multisection --report (Join-Path $scratch "$backend.json")
    if ($LASTEXITCODE -ne 0) { throw "MERT parity failed on $backend" }
}
```

The built-in fixtures cover a short clip, a 17-sample tail requiring minimum padding, variable-length input and batch sizes, and 180 seconds of synthetic audio. Add repeatable `--audio` arguments for local audio. Use `--require-multisection` to ensure the run includes a track with more than one selected section group.

The check requires identical vocal classes and selected section intervals, minimum cosine of 0.995 for chunk embeddings and 0.99 for section embeddings, and maximum absolute differences of 0.10 for arousal, 0.05 for chunk vocal probability, and 0.20 for genre logits. The linear genre probe rounds L6 chunk means to FP16 before FP32 accumulation to match its training inputs. Verify the reference configuration before comparing report values across runs.

The report times FFmpeg decoding, ONNX session creation, and chunk preprocessing plus inference after one warmup. RAM is sampled RSS for the verifier process before loading the PyTorch reference model. CUDA memory is sampled for the whole GPU and includes other processes. The CUDA run also profiles the warmup to verify that MERT compute nodes use the CUDA execution provider. [PyTorch ONNX exporter](https://docs.pytorch.org/docs/stable/onnx) · [ONNX Runtime CUDA execution provider](https://onnxruntime.ai/docs/execution-providers/CUDA-ExecutionProvider.html)

## Section vector storage precision

Compare FP16 and FP32 with the same candidate pool using the experiment's completed section index, opened read-only. The comparison uses FP32 accumulation and the same duration weighting in both runs. It reports top 25 overlap, top result agreement, position shifts, and vector bytes.

```powershell
$index = Join-Path $experiment 'exploration\01. Representation Analysis\outputs\full_collection_fp16_5s\section_index.sqlite'
& $python -B tools/recommendation/compare-storage-precision.py $index 4153fc22f89b50bf5a941fcaec3f612354ea0a1b858c58385e3e7132df763968
```

## Desktop package and installed pilot

The optional desktop build overlay packages the pinned MERT graphs and probes with ONNX Runtime 1.23.2 libraries and their redistribution notices. Use a runtime distribution for the target architecture. Pass `--cuda` to include the FP16 graph and CUDA provider. **Settings → Recommendation System → Use GPU for extraction** prefers CUDA by default when the package is present and the NVIDIA driver exposes a GPU through `nvidia-smi`. Turning it off selects CPU FP32 for the next track and benchmark. The worker also falls back to CPU if CUDA cannot initialize. The CUDA provider needs compatible CUDA and cuDNN libraries. [ONNX Runtime CUDA requirements](https://onnxruntime.ai/docs/execution-providers/CUDA-ExecutionProvider.html)

`manifest.json` records CC BY-NC 4.0 for the MERT backbone, CC BY-NC-SA 4.0 for the genre and mood probes, and the Resonance Head License for the arousal and vocal probes. That license permits noncommercial inference in official Resonance releases. The packager adds `ATTRIBUTION.txt` and `RESONANCE-HEAD-LICENSE.txt` and also updates license metadata when preparing older exports. The copies of the graphs and `probes.json` retain their original hashes. [Artifact attribution](licenses/ATTRIBUTION.txt) · [Resonance Head License](licenses/RESONANCE-HEAD-LICENSE.txt)

Before public distribution, confirm the training-data permissions for the packaged weights, including Jamendo's written authorization for use outside noncommercial research and academia where applicable. [MTG-Jamendo terms](https://github.com/MTG/mtg-jamendo-dataset#license)

```powershell
node tools/recommendation/prepare-package.mjs $package $runtimeLibraryDir $runtimeNoticeDir
npm run tauri -- build --bundles nsis --config src-tauri/tauri.recommendation.conf.json
```

To add tags to an older export, generate only the pinned mood probe. Append `--cuda` before `--mood-probe` to include the GPU graph.

```powershell
$moodProbe = Join-Path $scratch 'mood-probe.json'
& $python -B tools/recommendation/export_mert.py --experiment $experiment --output $moodProbe --mood-only
node tools/recommendation/prepare-package.mjs $package $runtimeLibraryDir $runtimeNoticeDir --mood-probe $moodProbe
```

Older packages can continue extracting recommendation characteristics. Desktop builds with the mood probe use the existing extraction queue to fill in tags, prioritizing tracks with downloaded or fully cached audio. In Recommendation System settings, a collection track without stored audio can be analyzed using a temporary download. Track details shows the saved tags after extraction. Each genre (L6) and mood (L7) label activates independently on a 5-second chunk when its sigmoid probability reaches 0.40. Coverage counts decoded samples, including the actual length of the final chunk. Labels with at least 70% coverage are primary. Labels with 30% to below 70% coverage are secondary. A track can have no tags or several in each tier.

Omit the overlay for mobile builds and desktop builds that ship without inference. On Windows and Linux, the Recommendation System subtab reports when the model package is unavailable. Android and iOS expose local recommendation settings without installing the model or showing extraction controls. Future synchronization can supply compatible characteristics.

`npm run tauri dev` picks up `.svelte-kit/recommendation-package` after preparation. The `RESONANCE_MERT_PACKAGE` environment variable can point to a different absolute package directory. The development launcher also adds `.svelte-kit/recommendation-cuda-runtime` to the app's library search path when that directory exists. On Windows it can be a junction to a local directory with compatible CUDA and cuDNN DLLs.

```powershell
New-Item -ItemType Junction -Path .svelte-kit/recommendation-cuda-runtime -Target $cudaDependencyDirectory
npm run tauri dev
```

For the Windows pilot, add a separate installer identity to protect the regular installation. Run this from the repository root after preparing the package.

```powershell
$pilot = Join-Path (Resolve-Path '.svelte-kit') 'recommendation-pilot.json'
'{"productName":"Resonance Recommendation Pilot","mainBinaryName":"resonance-recommendation-pilot","identifier":"com.virya.resonance-test-recommendation-pilot","bundle":{"windows":{"nsis":{"compression":"zlib"}}}}' | Set-Content -LiteralPath $pilot -Encoding ascii
$env:CARGO_BUILD_JOBS = '2'
$env:CARGO_TARGET_DIR = Join-Path (Resolve-Path 'src-tauri/target') 'recommendation-pilot'
npm run tauri -- build --debug --features test-tools --bundles nsis --config src-tauri/tauri.recommendation.conf.json --config $pilot
cargo build --locked --manifest-path src-tauri/Cargo.toml --features test-tools --bin resonance-benchmark-fixture

$setup = Get-ChildItem "$env:CARGO_TARGET_DIR\debug\bundle\nsis\Resonance Recommendation Pilot_*_x64-setup.exe" |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
$install = Join-Path $env:TEMP 'resonance-recommendation-pilot-app'
$result = Start-Process $setup.FullName -ArgumentList ('/S /D=' + $install) -WindowStyle Hidden -Wait -PassThru
if ($result.ExitCode -ne 0) { throw "Pilot install failed with code $($result.ExitCode)" }
node tools/windows/recommendation-pilot.mjs (Join-Path $install 'resonance-recommendation-pilot.exe') "$env:CARGO_TARGET_DIR\debug\resonance-benchmark-fixture.exe"
```

The smoke test seeds six short generated clips in a separate SQLite and WebView2 profile. It checks extraction through Settings, ranks through actual Tauri IPC, and exercises local playback and Up Next with an offline browser signal. The report includes startup time, navigation under model load, extraction time, ranking percentiles, and the native benchmark. Concurrency timing measures inference after input preparation, model load, and one warm-up per batch size. Reported working set is sampled for the inference process and VRAM is sampled for the entire GPU. For benchmarks with longer generated clips, the fixture accepts a duration in seconds after `--recommendation`.

With a CUDA package and a detected NVIDIA GPU, pass a report path as the third argument and `--gpu` as the fourth to check default CUDA inference. Use `--gpu-fallback` in a launch environment without the required CUDA libraries to check the CPU fallback. Running the smoke test with neither flag checks the explicit CPU override.
