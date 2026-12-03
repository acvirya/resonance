<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import Drawer from '$lib/components/Drawer.svelte';
  import SelectField from '$lib/components/SelectField.svelte';
  import RetainedExtractions from './RetainedExtractions.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { undo } from '$lib/stores/undo.svelte';
  import { recommendationPreferences as preferences, type ExtractionSchedule, type RecommendationSettings } from './settings.svelte';

  type Job = { id: string; title: string; state: 'ready' | 'waiting' | 'running' | 'failed'; temporary: boolean; error: string | null };
  type Status = {
    available: boolean;
    gpuDevice: string | null;
    gpuPackageAvailable: boolean;
    counts: Record<'ready' | 'waiting' | 'running' | 'failed' | 'extracted', number> & { scanning: boolean };
    worker: { phase: string; current: string | null; backend: string | null; gpuFallback: boolean; completedChunks: number; cooldownUntil: number | null; thermalTelemetry: boolean; error: string | null };
    controls: { canRun: boolean; canCancel: boolean; canBenchmark: boolean };
    jobs: Job[];
    nextRun: number | null;
  };
  type Benchmark = {
    backend: string; recommended: number; stopped: string | null;
    samples: { chunks: number; chunksPerSecond: number; p95ChunkCompletionMs: number; peakWorkerRamBytes: number | null; peakDeviceVramBytes: number | null }[];
  };
  let status = $state.raw<Status | null>(null);
  let benchmark = $state.raw<Benchmark | null>(null);
  let benchmarking = $state(false);
  let pendingAction = $state<'run' | 'cancel' | null>(null);
  let offset = $state(0);
  let saving = $state(false);
  let confirmation = $state<'offlineEnabled' | 'extractionEnabled' | null>(null);
  let current = $derived(preferences.value);
  let poll: Promise<void> | null = null;
  let mounted = false;

  function refresh() {
    if (!preferences.desktopExtractor || !mounted) return Promise.resolve();
    return poll ??= (async () => {
      let page: number;
      do {
        page = offset;
        const response = await invoke<Status>('recommendation_extraction_status', { offset: page });
        if (!mounted) return;
        if (page === offset) status = response;
      } while (page !== offset);
    })().catch((err) => { if (!status) toasts.show(err); }).finally(() => { poll = null; });
  }

  onMount(() => {
    mounted = true;
    void preferences.load().then(refresh).catch((error) => toasts.show(error));
    const timer = setInterval(() => void refresh(), 2500);
    return () => { mounted = false; clearInterval(timer); };
  });

  async function save(patch: Partial<RecommendationSettings>) {
    const previous = preferences.value;
    if (!previous || saving) return;
    saving = true;
    try {
      await preferences.save({ ...previous, ...patch });
      undo.record('recommendation settings', async () => {
        await preferences.save(previous);
        await refresh();
      });
      confirmation = null;
      await refresh();
    } catch (error) {
      toasts.show(error);
    } finally {
      saving = false;
    }
  }

  function selectSchedule(kind: string) {
    const schedules: ExtractionSchedule[] = [
      { kind: 'hourly' }, { kind: 'interval', minutes: 60 },
      { kind: 'daily', hour: 1, minute: 0 }, { kind: 'ready', count: 10 },
    ];
    const schedule = schedules.find((entry) => entry.kind === kind);
    if (schedule) void save({ schedule });
  }

  async function action(kind: 'check' | 'run' | 'cancel' | 'download', id?: string) {
    if (kind === 'run' || kind === 'cancel') {
      if (pendingAction) return;
      pendingAction = kind;
    }
    try {
      await invoke('recommendation_extraction_action', { action: { kind, id } });
    } catch (error) {
      toasts.show(error);
    } finally {
      await poll;
      await refresh();
      if (kind === 'run' || kind === 'cancel') pendingAction = null;
    }
  }

  async function runBenchmark() {
    benchmarking = true;
    benchmark = null;
    try {
      benchmark = await invoke('recommendation_benchmark');
    } catch (error) {
      toasts.show(error);
    } finally {
      await poll;
      await refresh();
      benchmarking = false;
    }
  }

  function mib(bytes: number | null) {
    return bytes === null ? '—' : `${Math.round(bytes / 1024 ** 2)} MiB`;
  }
</script>

{#snippet numberInput(label: string, value: number, min: number, max: number, change: (value: number) => void, step = 1)}
  <label class="grid min-w-0 gap-1.5 text-sm text-zinc-300">
    {label}
    <input class="rounded-lg border border-zinc-700 bg-zinc-950 p-2.5 text-white" type="number"
      {min} {max} {step} {value} disabled={saving} onchange={(event) => {
        if (event.currentTarget.checkValidity() && event.currentTarget.value !== '') change(event.currentTarget.valueAsNumber);
        else event.currentTarget.value = String(value);
      }} />
  </label>
{/snippet}

{#if current}
  <section class="panel space-y-4" aria-label="Offline recommendations">
    <label class="flex items-start gap-3 text-sm font-semibold">
      <input class="mt-0.5 size-4 accent-emerald-500" type="checkbox" checked={current.offlineEnabled} disabled={saving}
        onchange={(event) => {
          const enabled = event.currentTarget.checked;
          event.currentTarget.checked = Boolean(preferences.value?.offlineEnabled);
          if (enabled && preferences.desktopExtractor) confirmation = 'offlineEnabled';
          else void save({ offlineEnabled: enabled });
        }} />
      Enable Offline Recommendations
    </label>
    <p class="text-sm text-zinc-400">Use saved audio characteristics in Up Next. Recommended tracks can stream when connected.</p>
    <div class="grid max-w-xl gap-3 sm:grid-cols-2">
      {@render numberInput('Arousal below current track', current.arousalBelow, 0, 8, (value) => void save({ arousalBelow: value }), 0.1)}
      {@render numberInput('Arousal above current track', current.arousalAbove, 0, 8, (value) => void save({ arousalAbove: value }), 0.1)}
    </div>
  </section>

  {#if preferences.desktopExtractor}
    <section class="panel space-y-4" aria-label="Audio extraction">
      <label class="flex items-start gap-3 text-sm font-semibold">
        <input type="checkbox" class="mt-0.5 size-4 accent-emerald-500" checked={current.extractionEnabled} disabled={saving || (!status?.available && !current.extractionEnabled)}
          onchange={(event) => {
            const enabled = event.currentTarget.checked;
            event.currentTarget.checked = Boolean(preferences.value?.extractionEnabled);
            if (enabled) confirmation = 'extractionEnabled';
            else void save({ extractionEnabled: false });
          }} />
        Enable Audio Extraction
      </label>
      {#if status && !status.available}
        <p class="text-sm text-amber-300">This installation needs the desktop MERT model package to analyse audio.</p>
      {/if}
      <div class="space-y-1">
        <label class="flex items-start gap-3 text-sm font-semibold">
          <input type="checkbox" class="mt-0.5 size-4 accent-emerald-500" checked={current.preferGpu}
            aria-describedby="extraction-gpu-details" disabled={saving}
            onchange={(event) => {
              const enabled = event.currentTarget.checked;
              event.currentTarget.checked = Boolean(preferences.value?.preferGpu);
              void save({ preferGpu: enabled });
            }} />
          Use GPU for extraction
        </label>
        <p id="extraction-gpu-details" class="text-sm text-zinc-400">
          {#if status?.gpuDevice}
            {status.gpuDevice}.
            {#if status.gpuPackageAvailable}
              Applies to the next track and benchmark. If CUDA cannot start, extraction uses the CPU.
            {:else}
              GPU extraction requires the CUDA-enabled MERT package. The CPU is used when only the CPU model is available.
            {/if}
          {:else if status}
            Extraction uses the CPU on this device. GPU extraction requires a compatible NVIDIA GPU.
          {:else}
            Prefer a compatible GPU when available.
          {/if}
        </p>
      </div>
      <div class="grid gap-3 sm:grid-cols-2">
        <SelectField label="Extraction schedule" value={current.schedule.kind} onchange={selectSchedule} options={[
          { value: 'hourly', label: 'Every hour' }, { value: 'interval', label: 'Custom interval' },
          { value: 'daily', label: 'Daily at a set time' }, { value: 'ready', label: 'When enough tracks are ready' },
        ]} />
        {#if current.schedule.kind === 'interval'}
          {@render numberInput('Interval (minutes)', current.schedule.minutes, 1, 10080, (minutes) => void save({ schedule: { kind: 'interval', minutes } }))}
        {:else if current.schedule.kind === 'ready'}
          {@render numberInput('Ready tracks required', current.schedule.count, 1, 100000, (count) => void save({ schedule: { kind: 'ready', count } }))}
        {:else if current.schedule.kind === 'daily'}
          <label class="grid gap-1.5 text-sm text-zinc-300">
            Local time
            <input type="time" class="rounded-lg border border-zinc-700 bg-zinc-950 p-2.5 text-white"
              value={`${String(current.schedule.hour).padStart(2, '0')}:${String(current.schedule.minute).padStart(2, '0')}`}
              onchange={(event) => {
                const [hour, minute] = event.currentTarget.value.split(':').map(Number);
                if (Number.isFinite(hour) && Number.isFinite(minute)) void save({ schedule: { kind: 'daily', hour, minute } });
              }} />
          </label>
        {/if}
        {@render numberInput('Concurrent chunks', current.concurrentChunks, 1, 4, (concurrentChunks) => void save({ concurrentChunks }))}
        {@render numberInput('CPU threads', current.cpuThreads, 1, 16, (cpuThreads) => void save({ cpuThreads }))}
        {@render numberInput('Minimum battery (%)', current.minimumBattery, 0, 100, (minimumBattery) => void save({ minimumBattery }))}
        {#if status?.worker.thermalTelemetry}
          {@render numberInput('Maximum temperature (°C)', current.maximumTemperature, 40, 95, (maximumTemperature) => void save({ maximumTemperature }))}
          {@render numberInput('Thermal cooldown (seconds)', current.thermalCooldownSeconds, 5, 1800, (thermalCooldownSeconds) => void save({ thermalCooldownSeconds }))}
        {:else}
          {@render numberInput('Max inference time (seconds)', current.maxInferenceSeconds, 10, 1800, (maxInferenceSeconds) => void save({ maxInferenceSeconds }))}
          {@render numberInput('Inference cooldown (seconds)', current.inferenceCooldownSeconds, 5, 1800, (inferenceCooldownSeconds) => void save({ inferenceCooldownSeconds }))}
        {/if}
      </div>
      <div class="flex flex-wrap gap-2">
        <button class="button-secondary" onclick={() => void action('check')} disabled={status?.counts.scanning}>Check extraction data</button>
        <button class="button-primary" onclick={() => void action('run')} disabled={!current.extractionEnabled || !status?.controls.canRun || benchmarking || pendingAction !== null}>Run now</button>
        <button class="button-secondary" onclick={() => void action('cancel')} disabled={!status?.controls.canCancel || pendingAction !== null}>Cancel current run</button>
        <button class="button-secondary" onclick={() => void runBenchmark()} disabled={!status?.controls.canBenchmark || benchmarking || pendingAction !== null}>
          {benchmarking ? 'Benchmarking…' : 'Benchmark Concurrent Chunks'}
        </button>
      </div>
      {#if benchmark}
        <div class="space-y-2" aria-live="polite">
          <h3 class="text-sm font-semibold">{benchmark.backend} benchmark</h3>
          <ul class="space-y-1 text-xs text-zinc-300">
            {#each benchmark.samples as sample (sample.chunks)}
              <li>
                {sample.chunks} chunks · {sample.chunksPerSecond.toFixed(2)} per second · p95 {sample.p95ChunkCompletionMs.toFixed(0)} ms
                · Worker RAM {mib(sample.peakWorkerRamBytes)} · Device VRAM {mib(sample.peakDeviceVramBytes)}
              </li>
            {/each}
          </ul>
          {#if benchmark.stopped}<p class="text-sm text-amber-300">{benchmark.stopped}</p>{/if}
          {#if benchmark.samples.length}
            <button class="button-secondary" onclick={() => benchmark && void save({ concurrentChunks: benchmark.recommended })}>
              Apply {benchmark.recommended} concurrent {benchmark.recommended === 1 ? 'chunk' : 'chunks'}
            </button>
          {/if}
        </div>
      {/if}
    </section>
    {#if status}
      <section class="panel space-y-3" aria-label="Extraction queue">
        <h3 class="text-sm font-semibold">Extraction queue</h3>
        <p class="text-sm text-zinc-400" aria-live="polite">
          {status.counts.ready} ready · {status.counts.waiting} waiting for audio · {status.counts.extracted} analysed · {status.counts.failed} failed
        </p>
        <p class="text-sm text-zinc-400" role="status" aria-label="Extraction worker">
          {status.counts.scanning ? 'Checking catalogue…' : status.worker.phase}
          {#if status.worker.backend && status.worker.current} · {status.worker.backend}{/if}
          {#if status.worker.completedChunks} · {status.worker.completedChunks} chunks{/if}
          {#if status.worker.cooldownUntil}
            · {status.controls.canCancel ? 'Resumes after' : 'Cooldown ends at'} {new Date(status.worker.cooldownUntil).toLocaleTimeString()}
          {/if}
          {#if current.extractionEnabled && status.nextRun && status.worker.phase === 'Waiting for schedule' && current.schedule.kind !== 'ready'}
            · next run {new Date(status.nextRun).toLocaleString()}
          {/if}
        </p>
        {#if current.preferGpu && status.worker.gpuFallback}
          <p class="text-sm text-amber-300">CUDA initialization failed. The last analysis or benchmark used the CPU.</p>
        {/if}
        {#if status.worker.error}<p class="break-words text-sm text-amber-300">{status.worker.error}</p>{/if}
        <ul class="max-h-96 divide-y divide-zinc-800 overflow-y-auto">
          {#each status.jobs as job (job.id)}
            <li class="flex flex-wrap items-center justify-between gap-2 py-2 text-sm">
              <div class="min-w-0 grow">
                <p class="truncate">{job.title}</p>
                <p class="text-xs text-zinc-400">
                  {job.state === 'waiting' ? 'Waiting for audio' : job.state === 'running' ? 'Analysing' : job.state === 'ready' ? (job.temporary ? 'Temporary download queued' : 'Ready') : 'Failed'}
                  {#if job.error} · {job.error}{/if}
                </p>
              </div>
              {#if job.state === 'waiting' || (job.state === 'failed' && job.temporary)}
                <button class="button-secondary" disabled={!status.available} onclick={() => void action('download', job.id)}>Download for analysis</button>
              {/if}
            </li>
          {/each}
        </ul>
        {#if offset > 0 || status.jobs.length === 50}
          <div class="flex flex-wrap gap-2">
            <button class="button-secondary" disabled={offset === 0} onclick={() => { offset -= 50; void refresh(); }}>Previous jobs</button>
            <button class="button-secondary" disabled={status.jobs.length < 50} onclick={() => { offset += 50; void refresh(); }}>More jobs</button>
          </div>
        {/if}
      </section>
    {/if}
    <RetainedExtractions />
  {/if}
{/if}

{#if confirmation}
  <Drawer label="Audio analysis requirements" heading="Audio analysis requirements" onclose={() => { confirmation = null; }} busy={saving}>
    <div class="space-y-4 overflow-y-auto px-5 pb-5 text-sm">
      <p class="text-zinc-300">Inference runs in the background using MERT. Offline Recommendations can also use existing characteristics independently of the extractor.</p>
      <div class="overflow-x-auto">
        <table class="w-full text-left text-xs">
          <thead class="text-zinc-400"><tr><th scope="col">Resource</th><th scope="col">Pilot minimum</th><th scope="col">Pilot recommended</th></tr></thead>
          <tbody class="[&_td]:py-1.5">
            <tr><th scope="row">CPU</th><td>x64 with compatible ONNX Runtime</td><td>Intel i7-13650HX or comparable</td></tr>
            <tr><th scope="row">GPU</th><td>Optional with CPU inference</td><td>NVIDIA RTX 4050 Laptop GPU or comparable</td></tr>
            <tr><th scope="row">RAM</th><td>8 GB system RAM</td><td>16 GB system RAM</td></tr>
            <tr><th scope="row">VRAM</th><td>CPU inference uses system RAM</td><td>6 GB for CUDA FP16</td></tr>
          </tbody>
        </table>
      </div>
      <div class="flex flex-wrap gap-2">
        <button class="button-secondary" onclick={() => { confirmation = null; }}>Cancel</button>
        <button class="button-primary" disabled={saving} onclick={() => confirmation && void save({ [confirmation]: true })}>
          {confirmation === 'offlineEnabled' ? 'Use existing data' : 'Enable extraction'}
        </button>
      </div>
    </div>
  </Drawer>
{/if}
