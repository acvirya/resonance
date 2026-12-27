<script module lang="ts">
  type Benchmark = {
    backend: string; recommended: number; stopped: string | null;
    samples: { chunks: number; chunksPerSecond: number; p95ChunkCompletionMs: number; peakWorkerRamBytes: number | null; peakDeviceVramBytes: number | null }[];
  };
  let benchmark = $state.raw<Benchmark | null>(null);
  let benchmarking = $state(false);
  let pendingAction = $state<'run' | 'cancel' | null>(null);
  let installing = $state(false);
  let installed = $state(false);
  let saving = $state(false);
  let confirmation = $state<'offlineEnabled' | 'extractionEnabled' | null>(null);
</script>

<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import Drawer from '$lib/components/Drawer.svelte';
  import SelectField from '$lib/components/SelectField.svelte';
  import SettingBoolean from '$lib/components/settings/SettingBoolean.svelte';
  import SettingField from '$lib/components/settings/SettingField.svelte';
  import SettingsSection from '$lib/components/settings/SettingsSection.svelte';
  import RetainedExtractions from './RetainedExtractions.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { undo } from '$lib/stores/undo.svelte';
  import { recommendationPreferences as preferences, type ExtractionSchedule, type RecommendationSettings } from './settings.svelte';

  type Job = { id: string; title: string; state: 'ready' | 'waiting' | 'running' | 'failed'; temporary: boolean; tagOnly: boolean; error: string | null };
  type Status = {
    available: boolean;
    taggingAvailable: boolean;
    taggingError: string | null;
    gpuDevice: string | null;
    gpuPackageAvailable: boolean;
    counts: Record<'ready' | 'waiting' | 'running' | 'failed' | 'extracted', number> & { scanning: boolean };
    worker: { phase: string; current: string | null; backend: string | null; gpuFallback: boolean; gpuError?: string | null; completedChunks: number; cooldownUntil: number | null; thermalTelemetry: boolean; error: string | null };
    controls: { running?: boolean; canRun: boolean; canCancel: boolean; canBenchmark: boolean };
    jobs: Job[];
    nextRun: number | null;
  };
  let status = $state.raw<Status | null>(null);
  let offset = $state(0);
  let current = $derived(preferences.value);
  let gpuDescription = $derived(
    status?.gpuDevice
      ? `${status.gpuDevice}. ${status.gpuPackageAvailable
          ? 'Use the GPU for the next track and benchmark. Extraction falls back to the CPU if CUDA cannot start.'
          : 'GPU extraction needs the CUDA-enabled MERT package. Extraction uses the CPU with the CPU-only package.'}`
      : status
        ? 'Extraction uses the CPU on this device. GPU extraction requires a compatible NVIDIA GPU.'
        : 'Prefer a compatible GPU when available.',
  );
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

  let windows = $state(false);

  async function installMert() {
    if (installing) return;
    installing = true;
    try {
      await invoke("install_mert");
      installed = true;
    } catch (error) {
      toasts.show(error);
    } finally {
      installing = false;
    }
  }

  onMount(() => {
    void invoke<string>("app_platform").then((platform) => { windows = platform === "windows"; }).catch((error) => toasts.show(error));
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

{#snippet numberInput(label: string, description: string, value: number, min: number, max: number, change: (value: number) => void, step = 1)}
  <SettingField {label} {description}>
    {#snippet children(id, descriptionId)}
      <input {id} aria-describedby={descriptionId} class="field text-sm" type="number"
        {min} {max} {step} {value} disabled={saving} onchange={(event) => {
          if (event.currentTarget.checkValidity() && event.currentTarget.value !== '') change(event.currentTarget.valueAsNumber);
          else event.currentTarget.value = String(value);
        }} />
    {/snippet}
  </SettingField>
{/snippet}

{#if current}
  <SettingsSection title="Offline recommendations">
    <SettingBoolean kind="switch" label="Enable Offline Recommendations"
      description="Use saved audio characteristics for Home mixes and the Offline mode in Up Next. Recommended tracks can stream when connected."
      checked={current.offlineEnabled} disabled={saving}
      onchange={(event) => {
        const enabled = event.currentTarget.checked;
        event.currentTarget.checked = Boolean(preferences.value?.offlineEnabled);
        if (enabled && preferences.desktopExtractor) confirmation = 'offlineEnabled';
        else void save({ offlineEnabled: enabled });
      }}
    />
    {@render numberInput('Arousal below current track', 'How far below the current track’s energy score the next recommendation batch can go.', current.arousalBelow, 0, 8, (value) => void save({ arousalBelow: value }), 0.1)}
    {@render numberInput('Arousal above current track', 'How far above the current track’s energy score the next recommendation batch can go.', current.arousalAbove, 0, 8, (value) => void save({ arousalAbove: value }), 0.1)}
    {@render numberInput('Minimum similarity', 'Require this audio similarity score (0–1) when generating Home mixes and Offline Up Next batches.', current.minimumSimilarity, 0, 1, (value) => void save({ minimumSimilarity: value }), 0.01)}
  </SettingsSection>

  {#if preferences.desktopExtractor}
    <SettingsSection title="Audio extraction">
      <SettingBoolean kind="switch" label="Enable Audio Extraction"
        description="Start audio analysis automatically according to the schedule. You can also start it manually with Run now."
        checked={current.extractionEnabled} disabled={saving || (!status?.available && !current.extractionEnabled)}
        onchange={(event) => {
          const enabled = event.currentTarget.checked;
          event.currentTarget.checked = Boolean(preferences.value?.extractionEnabled);
          if (enabled) confirmation = 'extractionEnabled';
          else void save({ extractionEnabled: false });
        }}
      />
      {#if status && !status.available}
        {#if windows}
          {#if installed}
            <p role="status">MERT is installed. Quit and reopen Resonance to enable audio analysis.</p>
          {:else}
            <p class="text-sm text-zinc-400">Audio analysis needs the optional MERT package. Allow 2 GB of free space for installation. On Windows, install NVIDIA CUDA Toolkit 12.8 and cuDNN 9 for CUDA 12, then restart Resonance to use your GPU.</p>
            <button class="button-secondary" disabled={installing} onclick={installMert}>
              {installing ? "Downloading MERT?" : "Download MERT (864 MB)"}
            </button>
          {/if}
        {:else}
        <p class="text-sm text-amber-300">This installation needs the desktop MERT model package to analyse audio.</p>
        {/if}
      {/if}
      <SettingBoolean kind="checkbox" label="Use GPU for extraction" description={gpuDescription}
        checked={current.preferGpu} disabled={saving}
        onchange={(event) => {
          const enabled = event.currentTarget.checked;
          event.currentTarget.checked = Boolean(preferences.value?.preferGpu);
          void save({ preferGpu: enabled });
        }}
      />
      <div class="space-y-5 border-t border-zinc-800 pt-5">
        <SettingField label="Extraction schedule" description="Choose when the background worker starts processing ready tracks.">
          {#snippet children(id, descriptionId)}
            <SelectField {id} {descriptionId} label="Extraction schedule" value={current.schedule.kind}
              onchange={selectSchedule} disabled={saving} options={[
                { value: 'hourly', label: 'Every hour' }, { value: 'interval', label: 'Custom interval' },
                { value: 'daily', label: 'Daily at a set time' }, { value: 'ready', label: 'When enough tracks are ready' },
              ]}
            />
          {/snippet}
        </SettingField>
        {#if current.schedule.kind === 'interval'}
          {@render numberInput('Interval (minutes)', 'Wait this long between scheduled extraction runs.', current.schedule.minutes, 1, 10080, (minutes) => void save({ schedule: { kind: 'interval', minutes } }))}
        {:else if current.schedule.kind === 'ready'}
          {@render numberInput('Ready tracks required', 'Start a run when at least this many queued tracks have audio available for analysis.', current.schedule.count, 1, 100000, (count) => void save({ schedule: { kind: 'ready', count } }))}
        {:else if current.schedule.kind === 'daily'}
          {@const { hour, minute } = current.schedule}
          <SettingField label="Local time" description="Start the daily extraction run at this time in your device’s time zone.">
            {#snippet children(id, descriptionId)}
              <input {id} aria-describedby={descriptionId} type="time" class="field text-sm" disabled={saving}
                value={`${String(hour).padStart(2, '0')}:${String(minute).padStart(2, '0')}`}
                onchange={(event) => {
                  const [hour, minute] = event.currentTarget.value.split(':').map(Number);
                  if (Number.isFinite(hour) && Number.isFinite(minute)) void save({ schedule: { kind: 'daily', hour, minute } });
                }}
              />
            {/snippet}
          </SettingField>
        {/if}
      </div>
      <div class="space-y-5 border-t border-zinc-800 pt-5">
        <div class="flex flex-wrap items-end gap-3">
          <div class="min-w-44 flex-1">
          {@render numberInput('Concurrent chunks', 'Process up to this many audio segments at once. Higher values can use more memory.', current.concurrentChunks, 1, 4, (concurrentChunks) => void save({ concurrentChunks }))}
          </div>
          <button class="button-secondary" onclick={() => void runBenchmark()} disabled={!status?.controls.canBenchmark || benchmarking || pendingAction !== null}>
            {benchmarking ? 'Benchmarking…' : 'Benchmark Concurrent Chunks'}
          </button>
        </div>
        {@render numberInput('CPU threads', 'Limit the number of threads used during CPU inference.', current.cpuThreads, 1, 16, (cpuThreads) => void save({ cpuThreads }))}
        {@render numberInput('Minimum battery (%)', 'Require at least this charge level to extract while running on battery.', current.minimumBattery, 0, 100, (minimumBattery) => void save({ minimumBattery }))}
        {#if status?.worker.thermalTelemetry}
          {@render numberInput('Maximum temperature (°C)', 'Pause audio analysis when the reported device temperature reaches this threshold.', current.maximumTemperature, 40, 95, (maximumTemperature) => void save({ maximumTemperature }))}
          {@render numberInput('Thermal cooldown (seconds)', 'Wait this long before checking whether audio analysis can resume.', current.thermalCooldownSeconds, 5, 1800, (thermalCooldownSeconds) => void save({ thermalCooldownSeconds }))}
        {:else}
          {@render numberInput('Max inference time (seconds)', 'Limit continuous inference when the device cannot report its temperature.', current.maxInferenceSeconds, 10, 1800, (maxInferenceSeconds) => void save({ maxInferenceSeconds }))}
          {@render numberInput('Inference cooldown (seconds)', 'Wait this long after reaching the inference time limit before resuming.', current.inferenceCooldownSeconds, 5, 1800, (inferenceCooldownSeconds) => void save({ inferenceCooldownSeconds }))}
        {/if}
      </div>
    </SettingsSection>
    <SettingsSection title="Extraction controls"
      description="Scan Collections and cached tracks for missing data, start or stop a run, or measure how many chunks your device can process at once.">
      <div class="flex flex-wrap gap-2">
        <button class="button-secondary" onclick={() => void action('check')} disabled={status?.counts.scanning}>Check extraction data</button>
        {#if status?.controls.running || status?.controls.canCancel || pendingAction === 'run' || pendingAction === 'cancel'}
          <button class="button-secondary" onclick={() => void action('cancel')} disabled={!status?.controls.canCancel || pendingAction !== null}>Cancel current run</button>
        {:else}
          <button class="button-primary" onclick={() => void action('run')} disabled={!status?.controls.canRun || benchmarking || pendingAction !== null}>Run now</button>
        {/if}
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
    </SettingsSection>
    {#if status}
      <SettingsSection title="Extraction queue"
        description="View analysis progress and prepare temporary audio for tracks waiting to be analysed.">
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
          <p class="text-sm text-amber-300">The last analysis or benchmark used the CPU. {status.worker.gpuError ?? "CUDA initialization failed."}</p>
        {/if}
        {#if status.worker.error}<p class="break-words text-sm text-amber-300">{status.worker.error}</p>{/if}
        {#if status.taggingError}
          <p class="break-words text-sm text-amber-300">{status.taggingError}</p>
        {:else if status.available && status.taggingAvailable === false}
          <p class="text-sm text-zinc-400">Genre and mood tagging requires a MERT package with the mood probe.</p>
        {/if}
        <ul class="max-h-96 divide-y divide-zinc-800 overflow-y-auto">
          {#each status.jobs as job (job.id)}
            <li class="flex flex-wrap items-center justify-between gap-2 py-2 text-sm">
              <div class="min-w-0 grow">
                <p class="truncate">{job.title}</p>
                <p class="text-xs text-zinc-400">
                  {job.state === 'waiting' ? 'Waiting for audio' : job.state === 'running' ? 'Analysing' : job.state === 'ready' ? (job.temporary ? 'Temporary download queued' : 'Ready') : 'Failed'}
                  {#if job.tagOnly} · Genre and mood tags{/if}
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
      </SettingsSection>
    {/if}
    <RetainedExtractions />
  {/if}
{/if}

{#if confirmation}
  <Drawer label="Audio analysis requirements" heading="Audio analysis requirements" onclose={() => { confirmation = null; }} busy={saving}>
    <div class="space-y-4 overflow-y-auto px-5 pb-5 text-sm">
      <p class="text-zinc-300">Inference runs in the background using MERT. Offline Recommendations can also use existing characteristics independently of the extractor.</p>
      <p class="text-zinc-300"><strong class="text-zinc-100">A compatible NVIDIA GPU with at least 4 GB of VRAM is recommended.</strong> CPU analysis is available and can take considerably longer.</p>
      <div class="flex flex-wrap gap-2">
        <button class="button-secondary" onclick={() => { confirmation = null; }}>Cancel</button>
        <button class="button-primary" disabled={saving} onclick={() => confirmation && void save({ [confirmation]: true })}>
          {confirmation === 'offlineEnabled' ? 'Use existing data' : 'Enable extraction'}
        </button>
      </div>
    </div>
  </Drawer>
{/if}
