# MERT artifacts and parity checks

The exporter builds a desktop artifact package from the local `MERT-95M-Analysis` experiment. It exports a GPU FP16 graph and a CPU FP32 graph from the same FP16 checkpoint. Both return FP32 frame means for layers 6–10. The package includes the three probe payloads, the graph and source digests, the preprocessing contract, and MERT attribution. Model weights and audio fixtures are generated or supplied locally.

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
