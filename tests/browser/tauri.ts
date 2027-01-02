import type { Page } from '@playwright/test';
import type { EventAction, HistoryEvent } from '../../src/lib/events/history';
import type {
  MetadataConfiguration,
  MetadataEdits,
  MetadataProposal,
  TrackMetadata,
} from '../../src/lib/types/metadata-ai';

/** Simulate the IPC boundary while exercising the actual Svelte UI and browser audio. */
export async function installTauriFixture(
  page: Page,
  options: {
    platform?: 'windows' | 'linux' | 'macos' | 'android' | 'ios';
    trackCount?: number;
    membershipDates?: { dateAdded: number; favoriteAdded: number; downloadedAt: number }[];
    scanDelay?: number;
    auditDelay?: number;
    lowDisk?: boolean;
    failPrimaryStream?: boolean;
    metadataTitle?: string;
    metadataArtist?: string;
    metadataRetryAt?: number;
    metadataReady?: boolean;
    additionalTitleLanguages?: string[];
    metadataListCount?: number;
    metadataBatch?: boolean;
    remoteCoverUrl?: string;
    catalogueCovers?: Record<string, { remote?: string; local?: string }>;
    downloadedTrackIds?: string[];
    playbackError?: string;
    playbackDelay?: number;
    playbackDurations?: Record<string, number>;
    remoteCount?: number;
    cacheTracks?: number;
    cacheClearFailures?: number;
    cacheClearDelay?: number;
    downloadDelay?: number;
    holdDownloads?: boolean;
    downloadFailures?: number;
    downloadFailureMessage?: string;
    updateConfigured?: boolean;
    updateInstallFailure?: boolean;
    radioPages?: string[][];
    localRecommendations?: boolean;
    homeMixDelay?: number;
    extractionGpu?: { device: string; packageAvailable: boolean };
    holdSyncPreview?: boolean;
    initialSyncRead?: 'busy' | 'error';
    emptySyncProject?: boolean;
  } = {},
) {
  function silentAudio(seconds: number) {
    const audio = Buffer.alloc(44 + 8000 * 2 * seconds);
    audio.write('RIFF');
    audio.writeUInt32LE(audio.length - 8, 4);
    audio.write('WAVEfmt ', 8);
    audio.writeUInt32LE(16, 16);
    audio.writeUInt16LE(1, 20);
    audio.writeUInt16LE(1, 22);
    audio.writeUInt32LE(8000, 24);
    audio.writeUInt32LE(16000, 28);
    audio.writeUInt16LE(2, 32);
    audio.writeUInt16LE(16, 34);
    audio.write('data', 36);
    audio.writeUInt32LE(audio.length - 44, 40);
    return audio;
  }
  const defaultAudio = silentAudio(30);
  const audioByPath = new Map(Object.entries(options.playbackDurations ?? {})
    .map(([id, duration]) => [`/fixture-${id}.wav`, silentAudio(duration)]));
  await page.route(/\/fixture(?:-[\w-]{11})?\.wav$/, (route) => {
    const audio = audioByPath.get(new URL(route.request().url()).pathname) ?? defaultAudio;
    const range = /^bytes=(\d+)-(\d*)$/.exec(route.request().headers().range ?? '');
    if (!range)
      return route.fulfill({
        contentType: 'audio/wav',
        headers: { 'Accept-Ranges': 'bytes' },
        body: audio,
      });
    const start = Number(range[1]);
    const end = range[2] ? Math.min(Number(range[2]), audio.length - 1) : audio.length - 1;
    if (start > end)
      return route.fulfill({
        status: 416,
        headers: { 'Content-Range': `bytes */${audio.length}` },
      });
    return route.fulfill({
      status: 206,
      contentType: 'audio/wav',
      headers: {
        'Accept-Ranges': 'bytes',
        'Content-Range': `bytes ${start}-${end}/${audio.length}`,
      },
      body: audio.subarray(start, end + 1),
    });
  });
  await page.route('**/broken-audio', (route) => route.fulfill({ status: 403, body: 'Forbidden' }));
  await page.addInitScript(
    ({
      platform,
      trackCount,
      membershipDates,
      scanDelay,
      auditDelay,
      lowDisk,
      failPrimaryStream,
      metadataTitle,
      metadataArtist,
      metadataRetryAt,
      metadataReady,
      additionalTitleLanguages,
      metadataListCount,
      metadataBatch,
      remoteCoverUrl,
      catalogueCovers,
      downloadedTrackIds,
      playbackDurations,
      playbackError,
      playbackDelay,
      remoteCount,
      cacheTracks,
      cacheClearFailures,
      cacheClearDelay,
      downloadDelay,
      holdDownloads,
      downloadFailures,
      downloadFailureMessage,
      updateConfigured,
      updateInstallFailure,
      radioPages,
      localRecommendations,
      homeMixDelay,
      extractionGpu,
      holdSyncPreview,
      initialSyncRead,
      emptySyncProject,
    }) => {
      let cancelAudit: (() => void) | undefined;
      let downloadErrors = downloadFailures;
      const transfers = new Map<string, { finish: () => void; cancel: () => void }>();
      const syncDevice = 'e0123456789abcdef0123456789abcde';
      const syncPeer = 'a0123456789abcdef0123456789abcde';
      const initialSync = {
        available: platform !== 'ios', connected: false, enabled: false, consentRequired: false,
        device: syncDevice, busy: false, error: null, blocked: null, lastSync: null as number | null,
        pending: 0, waiting: 0, progress: {} as Record<string, number>,
        peers: [] as { device: string; progress: Record<string, number>; matches: boolean; at: number }[],
      };
      const syncStatus = Object.assign(initialSync, JSON.parse(sessionStorage.getItem('fixture-sync') ?? '{}'));
      const syncConflicts = [{ key: { kind: 'track', entity: '00000000000', item: '' },
        title: 'Song 00000', field: 'album', choices: ['Album A', 'Album B'] }];
      let mergePreview = false;
      let readingSyncPreview = false;
      const persistSync = () => sessionStorage.setItem('fixture-sync', JSON.stringify(syncStatus));
      if (holdDownloads) {
        Object.assign(window, {
          __finishFixtureDownloads: (jobId?: string) => {
            if (jobId) transfers.get(jobId)?.finish();
            else for (const { finish } of transfers.values()) finish();
          },
        });
      }
      let activeDownloads = 0;
      let maxDownloads = 0;
      let cachedTracks = cacheTracks;
      let clearFailures = cacheClearFailures;
      const remote = {
        id: 'youtube:abcdefghijk',
        youtubeId: 'abcdefghijk',
        title: 'Online Fixture',
        rawTitle: 'Online Fixture',
        musicMetadata: false,
        artist: metadataArtist ?? 'Test Artist',
        ...(remoteCoverUrl ? { coverUrl: remoteCoverUrl } : {}),
        duration: 30,
        source: 'youtube',
      };
      const remoteTrackPage = (count: number) =>
        Array.from({ length: count }, (_, i) => ({
          ...remote,
          id: `youtube:${String(i).padStart(11, '0')}`,
          youtubeId: String(i).padStart(11, '0'),
          title: `Song ${String(i).padStart(5, '0')}`,
          rawTitle: `Song ${String(i).padStart(5, '0')}`,
          musicMetadata: true,
          album: 'Fixture Album',
          coverUrl: '/favicon.png',
        }));
      type Song = typeof remote & {
        metadata?: TrackMetadata;
        inLibrary?: boolean;
        isFavorite?: boolean;
        dateAdded?: number;
        favoriteAdded?: number;
        downloadedAt?: number;
        filePath?: string;
        downloaded?: boolean;
        edited?: boolean;
        recent?: number;
        album?: string;
        coverUrl?: string;
      };
      const radioTitles = [...new Set(radioPages.flat())];
      const radioTracks = radioTitles.map<Song>((title, index) => {
        const youtubeId = `radio${String(index).padStart(6, '0')}`;
        return { ...remote, id: `youtube:${youtubeId}`, youtubeId, title, rawTitle: title };
      });
      const base: Song[] = Array.from({ length: trackCount }, (_, i) => ({
        id: `youtube:${trackCount === 1 ? 'fixture0001' : String(i).padStart(11, '0')}`,
        youtubeId: trackCount === 1 ? 'fixture0001' : String(i).padStart(11, '0'),
        title: trackCount === 1 ? 'YouTube Fixture' : `Song ${String(i).padStart(5, '0')}`,
        rawTitle: trackCount === 1 ? 'YouTube Fixture' : `Song ${String(i).padStart(5, '0')}`,
        musicMetadata: true,
        artist:
          i === trackCount - 1 && trackCount > 1
            ? 'Needle Artist'
            : (metadataArtist ?? 'Test Artist'),
        duration: 30,
        source: 'youtube',
        inLibrary: true,
        ...(membershipDates[i] && { ...membershipDates[i], isFavorite: true, downloaded: true }),
      }));
      const downloaded = new Set(downloadedTrackIds);
      for (const track of base) {
        const cover = catalogueCovers[track.youtubeId];
        if (cover?.remote) track.coverUrl = cover.remote;
        if (cover?.local || downloaded.has(track.youtubeId)) {
          track.downloaded = true;
          track.filePath = `/private/music-library/downloads/youtube/${track.youtubeId}/hash.opus`;
        }
      }
      const baseById = new Map(base.map((t) => [t.id, t]));
      const saved = () =>
        JSON.parse(
          localStorage.getItem('__native_fixture') ??
            '{"records":{},"playlists":[],"migrated":false}',
        );
      let db = saved();
      const persist = () => localStorage.setItem('__native_fixture', JSON.stringify(db));
      const get = (track: Song): Song => ({
        ...baseById.get(track.id),
        ...track,
        ...db.records[track.id],
      });
      // Native queries use SQLite pagination. Avoid making the test boundary itself
      // dominate a 100k benchmark by cloning every unchanged row or creating a
      // new Intl.Collator on every comparison.
      const collator = new Intl.Collator('en', { numeric: true });
      const all = (): Song[] => [
        ...base.map((t) => (db.records[t.id] ? get(t) : t)),
        ...(Object.values(db.records) as Song[]).filter((t) => !baseById.has(t.id)),
      ];
      const catalogue = () =>
        db.playlists.map((p: any) => ({
          ...p,
          trackCount: p.tracks.length,
          totalDuration: p.tracks.reduce((n: number, t: Song) => n + get(t).duration, 0),
          artwork: p.tracks.map(get).find((t: Song) => t.coverUrl),
          tracks: [],
        }));
      const callbacks = new Map<number, (data: unknown) => void>();
      const listeners = new Map<string, number[]>();
      const calls: { command: string; args: Record<string, unknown> }[] = [];
      type StoredEvent = HistoryEvent & { label: string; actionOrigin: EventAction['origin'] };
      const storedEvents: StoredEvent[] = JSON.parse(localStorage.getItem('fixture-event-log') ?? '[]');
      const completedScans: string[] = [];
      const metadataKeys = new Set(metadataRetryAt ? ['openRouter'] : []);
      const metadataConfig: MetadataConfiguration = {
        service: 'openrouter',
        openAiAuth: 'apiKey',
        autoExtract: false,
        autoConfirm: false,
        overrideYoutubeMusic: false,
        model: 'z-ai/glm-5.3-flash',
        provider: 'relace/fp4',
        reasoning: 'low',
        ...JSON.parse(localStorage.getItem('__fixture_metadata_configuration') ?? '{}'),
      };
      let chatGptConnected = localStorage.getItem('__fixture_chatgpt') === 'connected';
      const saveMetadataConfig = () =>
        localStorage.setItem('__fixture_metadata_configuration', JSON.stringify(metadataConfig));
      let historyCleared = false;
      let metadataState: 'none' | 'queued' | 'ready' | 'submitted' | 'extracted' = metadataRetryAt
        ? 'queued'
        : metadataBatch
          ? 'submitted'
          : metadataReady
            ? 'ready'
            : 'none';
      const proposal: MetadataProposal = {
        fields: {
          titles: [
            { textLanguage: 'Japanese', name: 'Canonical fixture title' },
            { textLanguage: 'English', name: 'English fixture title' },
          ],
          artists: ['Fixture performer'],
          contextDescription: 'Description from the linked video.',
        },
      };
      let nextId = 1;
      let playing = false;
      let loaded: string | null = null;
      let maximized = false;
      const recommendationExclusions = new Set<string>();
      let recommendationSettings = {
        offlineEnabled: localRecommendations,
        extractionEnabled: false,
        preferGpu: sessionStorage.getItem('fixture-extraction-gpu') !== 'false',
        arousalBelow: 1,
        minimumSimilarity: Number(sessionStorage.getItem('fixture-minimum-similarity') ?? 0.8),
        arousalAbove: 1,
        schedule: { kind: 'hourly' },
        concurrentChunks: 1,
        cpuThreads: 4,
        minimumBattery: 50,
        maximumTemperature: 80,
        thermalCooldownSeconds: 60,
        maxInferenceSeconds: 300,
        inferenceCooldownSeconds: 60,
      };
      Object.assign(window, {
        isTauri: true,
        __calls: calls,
        __completedScans: completedScans,
        __emitNative(event: string, payload: unknown) {
          for (const id of listeners.get(event) ?? []) callbacks.get(id)?.({ event, id, payload });
        },
        __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener() {} },
        __TAURI_INTERNALS__: {
          metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
          transformCallback(callback: (data: unknown) => void) {
            const id = nextId++;
            callbacks.set(id, callback);
            return id;
          },
          unregisterCallback(id: number) {
            callbacks.delete(id);
          },
          async invoke(command: string, args: Record<string, unknown> = {}) {
            calls.push({ command, args });
            switch (command) {
              case 'catalogue_sync_remove_device':
                syncStatus.peers = syncStatus.peers.filter((peer: {device: string}) => peer.device !== args.device);
                persistSync();
                return null;
              case 'task_history': return JSON.parse(sessionStorage.getItem('fixture-task-history') ?? '[]');
              case 'task_snapshot': return { revision: 0, active: JSON.parse(sessionStorage.getItem('fixture-active-tasks') ?? '[]') };
              case 'update_playback_task': return null;
              case 'catalogue_sync_status':
                if (initialSyncRead) {
                  const first = initialSyncRead;
                  initialSyncRead = undefined;
                  if (first === 'error') throw new Error('Sync status unavailable');
                  return { ...structuredClone(syncStatus), busy: true };
                }
                return structuredClone(syncStatus);
              case 'catalogue_sync_run':
                if (readingSyncPreview) return { ...structuredClone(syncStatus), busy: true };
                if (syncStatus.enabled) {
                  const at = Date.now();
                  const progress = { [syncDevice]: 1, [syncPeer]: 1 };
                  Object.assign(syncStatus, { lastSync: at, progress,
                    peers: [{ device: syncPeer, progress, matches: true, at }] });
                  persistSync();
                }
                return structuredClone(syncStatus);
              case 'catalogue_sync_preview':
                if (holdSyncPreview) {
                  const { id } = args.progress as { id: number };
                  let index = 0;
                  readingSyncPreview = true;
                  try {
                    await new Promise<void>((resolve, reject) => {
                      Object.assign(window, {
                        reportSyncPreview(message: unknown) {
                          callbacks.get(id)?.({ index: index++, message });
                        },
                        finishSyncPreview(failure?: string) {
                          callbacks.get(id)?.({ index, end: true });
                          if (failure) reject(new Error(failure));
                          else resolve();
                        },
                      });
                    });
                  } finally {
                    readingSyncPreview = false;
                  }
                }
                mergePreview = true;
                if (emptySyncProject) {
                  return { local: { tracks: 1, favorites: 1, playlists: 0, edits: 0 },
                    remote: { tracks: 0, favorites: 0, playlists: 0, edits: 0 }, reconnect: true, rebuild: true };
                }
                return { local: { tracks: 1, favorites: 1, playlists: 0, edits: 0 },
                  remote: { tracks: 2, favorites: 1, playlists: 1, edits: 1 }, reconnect: syncStatus.connected };
              case 'catalogue_sync_cancel_preview':
                mergePreview = false;
                return;
              case 'catalogue_sync_confirm':
                if (!mergePreview) throw new Error('A merge preview is required.');
                mergePreview = false;
                Object.assign(syncStatus, { connected: true, enabled: true, consentRequired: false });
                persistSync();
                return;
              case 'catalogue_sync_disconnect':
                Object.assign(syncStatus, { enabled: false, consentRequired: true });
                persistSync();
                return;
              case 'catalogue_sync_conflicts':
                return syncStatus.connected ? structuredClone(syncConflicts) : [];
              case 'catalogue_sync_resolve':
                syncConflicts.length = 0;
                return;
              case 'events_renderer_started':
              case 'events_checkpoint':
                return;
              case 'events_append': {
                const known = new Set(storedEvents.map((event) => event.eventId));
                for (const event of args.events as StoredEvent[]) {
                  if (known.has(event.eventId)) continue;
                  known.add(event.eventId);
                  storedEvents.push({ ...event, sequence: storedEvents.length + 1, schemaVersion: 1 });
                }
                localStorage.setItem('fixture-event-log', JSON.stringify(storedEvents));
                return [];
              }
              case 'events_actions': {
                const actions = new Map<string, EventAction>();
                for (const event of storedEvents) {
                  const action = actions.get(event.actionId) ?? {
                    actionId: event.actionId, label: event.label, origin: event.actionOrigin,
                    occurredAt: event.occurredAt, eventCount: 0, lastSequence: 0,
                  };
                  action.eventCount++;
                  action.lastSequence = event.sequence;
                  actions.set(event.actionId, action);
                }
                return [...actions.values()]
                  .filter((item) => args.before == null || item.lastSequence < Number(args.before))
                  .sort((left, right) => right.lastSequence - left.lastSequence).slice(0, 30);
              }
              case 'events_detail':
                return storedEvents.filter((event) => event.actionId === args.actionId &&
                  event.sequence > Number(args.after ?? 0)).slice(0, 100);
              case 'listening_statistics': {
                const totals = { playStarts: args.youtubeId ? 2 : 8, listenedMs: 90_000,
                  naturalCompletions: 1, manualSkips: 1, uniqueTracks: 3 };
                return { lastSevenDays: totals, lastThirtyDays: totals, lifetime: totals,
                  verifiedAt: Date.now(), maintenanceError: null };
              }
              case 'metadata_settings':
                return {
                  configuration: { ...metadataConfig },
                  openRouterKeySaved: metadataKeys.has('openRouter'),
                  openAiKeySaved: metadataKeys.has('openAi'),
                  chatGpt: {
                    connected: chatGptConnected,
                    email: chatGptConnected ? 'resonance@example.test' : null,
                  },
                  credentialError: null,
                  paused: null,
                  retryAt: metadataRetryAt ?? null,
                };
              case 'metadata_set_key':
                if (args.value) metadataKeys.add(String(args.provider));
                else metadataKeys.delete(String(args.provider));
                return;
              case 'metadata_set_openai_auth':
                if (metadataConfig.openAiAuth !== args.auth) {
                  metadataConfig.openAiAuth = args.auth === 'chatGpt' ? 'chatGpt' : 'apiKey';
                  if (metadataConfig.service === 'openai') {
                    metadataConfig.model = '';
                    metadataConfig.provider = '';
                    metadataConfig.reasoning = 'default';
                  }
                  saveMetadataConfig();
                }
                return;
              case 'metadata_chatgpt_connect':
                chatGptConnected = true;
                localStorage.setItem('__fixture_chatgpt', 'connected');
                return true;
              case 'metadata_chatgpt_disconnect':
                chatGptConnected = false;
                localStorage.removeItem('__fixture_chatgpt');
                return null;
              case 'metadata_chatgpt_usage':
                return;
              case 'metadata_set_auto':
                if (typeof args.autoConfirm === 'boolean') metadataConfig.autoConfirm = args.autoConfirm;
                if (typeof args.enabled === 'boolean') metadataConfig.autoExtract = args.enabled;
                if (typeof args.overrideYoutubeMusic === 'boolean')
                  metadataConfig.overrideYoutubeMusic = args.overrideYoutubeMusic;
                localStorage.setItem(
                  '__fixture_metadata_configuration',
                  JSON.stringify(metadataConfig),
                );
                return;
              case 'metadata_models':
                if (args.service === 'openai') {
                  return [{ id: 'openai/openai/gpt-6.2-sol', name: 'GPT-6.2 Sol', batch: false }];
                }
                return [
                  { id: 'openrouter/z-ai/glm-5.3-flash', name: 'GLM 5.3 Flash', batch: false },
                  { id: 'openrouter/openai/gpt-oss-20b', name: 'GPT OSS 20B', batch: false },
                  {
                    id: 'openrouter/fixture/plain-text:free',
                    name: 'Plain Text (free)',
                    batch: false,
                  },
                  {
                    id: 'openrouter/fixture/plain-text:batch',
                    name: 'Plain Text (batch)',
                    batch: true,
                  },
                ];
              case 'metadata_model_routes': {
                const openAi = String(args.model).startsWith('openai/openai/');
                const plan = openAi && metadataConfig.openAiAuth === 'chatGpt';
                const plain = String(args.model).startsWith('openrouter/fixture/plain-text:');
                const required = args.model === 'openrouter/openai/gpt-oss-20b';
                const prices = {
                  promptPrice: plain ? 0 : 0.12,
                  completionPrice: plain ? 0 : 0.5,
                  cacheReadPrice: plain ? null : 0.02,
                  cacheWritePrice: null,
                };
                const reasoning = {
                  efforts: plain ? [] : ['low', 'medium', 'high'],
                  defaultEffort: plain ? null : 'low',
                  defaultEnabled: plain ? null : true,
                  mandatory: required,
                  canDisable: !plain && !required,
                  maxBudget: required ? 4095 : null,
                };
                if (openAi) {
                  return [
                    {
                      id: '',
                      name: plan ? 'ChatGPT plan' : 'OpenAI API',
                      prices: plan
                        ? {
                            promptPrice: null,
                            completionPrice: null,
                            cacheReadPrice: null,
                            cacheWritePrice: null,
                          }
                        : prices,
                      maxCompletionTokens: plan ? null : 16384,
                      reasoning,
                    },
                  ];
                }
                return [
                  {
                    id: '',
                    name: 'Automatic (OpenRouter)',
                    prices,
                    maxCompletionTokens: null,
                    reasoning,
                  },
                  {
                    id: required ? 'akashml' : 'relace/fp4',
                    name: required ? 'AkashML' : 'Relace',
                    prices,
                    maxCompletionTokens: 16384,
                    reasoning,
                  },
                ];
              }
              case 'metadata_set_model': {
                const id = String(args.model);
                metadataConfig.service = id.startsWith('openai/openai/') ? 'openai' : 'openrouter';
                metadataConfig.model = id.replace(/^(openai\/openai|openrouter)\//, '');
                metadataConfig.provider = String(args.provider);
                metadataConfig.reasoning = String(args.reasoning);
                localStorage.setItem(
                  '__fixture_metadata_configuration',
                  JSON.stringify(metadataConfig),
                );
                return;
              }
              case 'metadata_enqueue':
                metadataState = 'ready';
                return;
              case 'metadata_remove_job':
                if (metadataState === 'queued') metadataState = 'none';
                return;
              case 'metadata_clear_queue':
                if (metadataState !== 'queued') return 0;
                metadataState = metadataBatch ? 'submitted' : 'none';
                return 1;
              case 'metadata_clear_extracted_history':
                if (metadataState !== 'extracted' || historyCleared) return 0;
                historyCleared = true;
                return 1;
              case 'metadata_jobs': {
                const track = base[0] && get(base[0]);
                if (track && metadataListCount && args.category !== 'queue') {
                  const offset = Number(args.offset ?? 0);
                  return {
                    total: metadataListCount,
                    actionable: metadataListCount,
                    items: Array.from(
                      { length: Math.min(30, metadataListCount - offset) },
                      (_, i) => {
                        const index = offset + i;
                        const youtubeId = String(200000 + index).padStart(11, '0');
                        return {
                          track: {
                            ...track,
                            id: `youtube:${youtubeId}`,
                            youtubeId,
                            title: `Review request ${index}`,
                          },
                          editState: 'new',
                          token: `token-${index}`,
                          status: 'ready',
                          proposal,
                        };
                      },
                    ),
                  };
                }
                const current =
                  ((metadataState === 'queued' || metadataState === 'submitted') &&
                    args.category === 'queue') ||
                  (metadataState === 'ready' && args.category === 'confirmation') ||
                  (metadataState === 'extracted' && !historyCleared && args.category === 'extracted');
                const matches =
                  current && track?.title.toLowerCase().includes(String(args.search).toLowerCase());
                const actionable = current && metadataState !== 'submitted' ? 1 : 0;
                return matches
                  ? {
                      total: 1,
                      actionable,
                      items: [
                        {
                          track,
                          editState: Object.values(track.metadata?.manual ?? {}).some(Boolean)
                            ? 'user'
                            : track.metadata?.extractionId
                              ? 'ai'
                              : track.musicMetadata
                                ? 'youtube'
                                : 'new',
                          token: 'test-token',
                          status: metadataState,
                          error:
                            metadataState === 'queued'
                              ? 'Batas permintaan OpenRouter tercapai'
                              : null,
                          replaceEdits: true,
                          proposal,
                        },
                      ],
                    }
                  : { total: 0, actionable, items: [] };
              }
              case 'metadata_reset': {
                const previous = all().find((item) => item.youtubeId === args.youtubeId)!;
                const source = previous.metadata?.source;
                const track = {
                  ...previous,
                  title: source?.title ?? previous.title,
                  artist: source ? (source.artist ?? undefined) : previous.artist,
                  album: source ? (source.album ?? undefined) : previous.album,
                  edited: false,
                  metadata: undefined,
                };
                db.records[track.id] = track;
                persist();
                return track;
              }
              case 'metadata_edit':
              case 'metadata_approve_all':
              case 'metadata_approve': {
                const bulk = command === 'metadata_approve_all';
                if (bulk && metadataState !== 'ready') return 0;
                const approving = command !== 'metadata_edit';
                const previous = bulk
                  ? get(base[0])
                  : all().find((item) => item.youtubeId === args.youtubeId)!;
                const { album, ...edits } = (args.edits ?? {}) as MetadataEdits;
                const fields = {
                  ...previous.metadata,
                  ...(approving ? proposal.fields : {}),
                  ...edits,
                };
                const track = {
                  ...previous,
                  title: fields.titles?.[0]?.name ?? previous.title,
                  artist: fields.artists?.join(', ') ?? previous.artist,
                  album: album === undefined ? previous.album : (album ?? undefined),
                  edited: true,
                  metadata: {
                    ...fields,
                    source: previous.metadata?.source ?? {
                      title: previous.title,
                      artist: previous.artist ?? null,
                      album: previous.album ?? null,
                    },
                    manual: {
                      titles: edits.titles !== undefined || !!previous.metadata?.manual.titles,
                      artists: edits.artists !== undefined || !!previous.metadata?.manual.artists,
                      contextDescription:
                        edits.contextDescription !== undefined ||
                        !!previous.metadata?.manual.contextDescription,
                      album: album !== undefined || !!previous.metadata?.manual.album,
                    },
                    extractionId: approving ? 'test-token' : previous.metadata?.extractionId,
                  },
                };
                db.records[track.id] = track;
                persist();
                if (approving) {
                  metadataState = 'extracted';
                  historyCleared = false;
                }
                return bulk ? 1 : track;
              }
              case 'metadata_usage': {
                const totals = {
                  promptTokens: 250,
                  completionTokens: 80,
                  cachedTokens: 40,
                  cost: 0.00018,
                };
                if (metadataListCount) {
                  const offset = Number(args.offset ?? 0);
                  return {
                    total: metadataListCount,
                    totals,
                    items: Array.from(
                      { length: Math.min(30, metadataListCount - offset) },
                      (_, i) => ({
                        ...totals,
                        id: offset + i,
                        youtubeId: base[0].youtubeId,
                        title: `Usage request ${offset + i}`,
                        model: metadataConfig.model,
                        provider: metadataConfig.provider,
                        status: 'completed',
                        created: Date.now(),
                      }),
                    ),
                  };
                }
                if (metadataState === 'none')
                  return { total: 0, items: [], totals: { ...totals, cost: null } };
                return {
                  total: 1,
                  items: [
                    {
                      ...totals,
                      id: 1,
                      youtubeId: base[0].youtubeId,
                      title: base[0].title,
                      model: metadataConfig.model,
                      provider: metadataConfig.provider,
                      status: 'completed',
                      created: Date.now(),
                    },
                  ],
                  totals,
                };
              }
              case 'plugin:window|is_maximized':
                return maximized;
              case 'plugin:window|toggle_maximize':
                maximized = !maximized;
                for (const id of listeners.get('tauri://resize') ?? [])
                  callbacks.get(id)?.({
                    event: 'tauri://resize',
                    id,
                    payload: { width: 1200, height: 800 },
                  });
                return;
              case 'plugin:event|listen': {
                const event = String(args.event);
                listeners.set(event, [...(listeners.get(event) ?? []), Number(args.handler)]);
                return args.handler;
              }
              case 'plugin:event|unlisten':
                listeners.set(
                  String(args.event),
                  (listeners.get(String(args.event)) ?? []).filter((id) => id !== args.eventId),
                );
                return;
              case 'plugin:event|emit':
                for (const id of listeners.get(String(args.event)) ?? [])
                  callbacks.get(id)?.({ event: args.event, id, payload: args.payload });
                return;
              case 'desktop_status':
                return {
                  mini: sessionStorage.getItem('fixture-mini') === 'true',
                  shortcutErrors: [],
                };
              case 'app_platform':
                return platform;
              case 'plugin:app|version':
                return '0.1.2-rc.3';
              case 'recommendation_settings':
                return recommendationSettings;
              case 'home_catalogue':
                return { recent: all().filter((track) => track.recent).slice(0, 12),
                  recentlyAdded: all().filter((track) => track.inLibrary).slice(0, 12) };
              case 'home_listening':
                return JSON.parse(sessionStorage.getItem('fixture-home-listening') ?? 'null');
              case 'home_discovery_seeds':
                return Object.keys(JSON.parse(sessionStorage.getItem('fixture-home-discovery') ?? '{}'));
              case 'home_taste':
                return JSON.parse(sessionStorage.getItem('fixture-home-taste') ?? 'null');
              case 'home_mixes': {
                if (homeMixDelay) await new Promise((resolve) => setTimeout(resolve, homeMixDelay));
                const mixes = sessionStorage.getItem('fixture-home-mixes');
                if (mixes) return JSON.parse(mixes);
                if (!homeMixDelay) return [];
                const [anchor, ...tracks] = all().slice(0, 4);
                return [{ id: anchor.id, theme: 'Pop Rock Mix', anchors: [anchor], tracks }];
              }
              case 'home_mix_tracks': {
                if (!recommendationSettings.offlineEnabled) return [];
                const unavailable = new Set<string>(JSON.parse(sessionStorage.getItem('fixture-home-unavailable') ?? '[]'));
                const byId = new Map(all().filter((track) => !unavailable.has(track.youtubeId) &&
                  (args.online || track.downloaded)).map((track) => [track.youtubeId, track]));
                return (args.ids as string[]).flatMap((id) => byId.get(id) ?? []);
              }
              case 'recommendation_track_details': {
                const details = JSON.parse(sessionStorage.getItem('fixture-track-details') ?? '{}');
                return details[String(args.youtubeId)] ?? null;
              }
              case 'recommendation_excluded':
                return recommendationExclusions.has(String(args.youtubeId));
              case 'recommendation_set_excluded':
                if (args.excluded) recommendationExclusions.add(String(args.youtubeId));
                else recommendationExclusions.delete(String(args.youtubeId));
                return;
              case 'recommendation_local': {
                const excluded = new Set([args.seed, ...(args.excluded as string[])]);
                return {
                  tracks: all().filter((track) => track.inLibrary && !excluded.has(track.youtubeId)),
                  reason: null,
                };
              }
              case 'recommendation_filter_candidates': {
                const eligible = new Set(all().filter((track) => track.inLibrary).map((track) => track.youtubeId));
                return (args.ids as string[]).filter((id) => eligible.has(id));
              }
              case 'recommendation_set_settings':
                recommendationSettings = { ...recommendationSettings, ...args.value as typeof recommendationSettings };
                sessionStorage.setItem('fixture-extraction-gpu', String(recommendationSettings.preferGpu));
                sessionStorage.setItem('fixture-minimum-similarity', String(recommendationSettings.minimumSimilarity));
                return recommendationSettings;
              case 'install_mert':
                await new Promise((resolve) => setTimeout(resolve, 1000));
                return;
              case 'recommendation_extraction_status': {
                const state = sessionStorage.getItem('fixture-extraction-state');
                const cooling = state === 'cooldown' || state === 'cancelled';
                const active = state === 'running' || state === 'cooldown';
                return {
                  available: state !== 'missing',
                  taggingAvailable: true,
                  taggingError: null,
                  gpuDevice: extractionGpu?.device ?? null,
                  gpuPackageAvailable: extractionGpu?.packageAvailable ?? false,
                  counts: { ready: state ? 1 : 0, waiting: 0, running: Number(state === 'running'), failed: 0, extracted: 0, scanning: false },
                  worker: {
                    phase: cooling ? 'Cooling down' : state === 'running' ? 'Analysing audio'
                      : recommendationSettings.extractionEnabled ? 'Waiting for schedule' : 'Automatic extraction is off',
                    cooldownUntil: cooling ? Date.now() + 3600000 : null,
                    completedChunks: 0, thermalTelemetry: false,
                  },
                  controls: {
                    canRun: state === 'ready',
                    canCancel: active,
                    canBenchmark: !active && !cooling,
                  },
                  jobs: [],
                  nextRun: null,
                };
              }
              case 'recommendation_extraction_action': {
                const { kind } = args.action as { kind: string };
                if (kind === 'cancel') sessionStorage.setItem('fixture-extraction-state', 'cancelled');
                if (kind === 'run') sessionStorage.setItem('fixture-extraction-state', 'running');
                return;
              }
              case 'recommendation_retained_extractions': {
                const saved = JSON.parse(sessionStorage.getItem('fixture-retained-extractions') ?? '[]') as
                  { id: string; title: string; artist: string; expires: number }[];
                const remaining = saved.filter((item) => item.id > String(args.after ?? ''));
                return { items: remaining.slice(0, 2), nextCursor: remaining.length > 2 ? remaining[1].id : null };
              }
              case 'recommendation_delete_retained_extractions': {
                const saved = JSON.parse(sessionStorage.getItem('fixture-retained-extractions') ?? '[]') as { id: string }[];
                const remaining = args.id ? saved.filter((item) => item.id !== args.id) : [];
                sessionStorage.setItem('fixture-retained-extractions', JSON.stringify(remaining));
                return saved.length - remaining.length;
              }
              case 'open_youtube_track':
                return;
              case 'toggle_mini_player': {
                const mini = sessionStorage.getItem('fixture-mini') !== 'true';
                sessionStorage.setItem('fixture-mini', String(mini));
                return mini;
              }
              case 'plugin:path|resolve_directory':
                return '/music';
              case 'library_migration':
                if (args.complete) {
                  db.migrated = true;
                  persist();
                }
                return db.migrated;
              case 'library_import':
                for (const item of args.tracks as any[]) {
                  const track = item.track;
                  db.records[track.id] = {
                    ...get(track),
                    ...track,
                    inLibrary: item.library || item.favorite || get(track).inLibrary,
                    isFavorite: item.favorite || get(track).isFavorite,
                    recent: item.recent,
                  };
                }
                persist();
                return;
              case 'library_migrate_asset':
                return;
              case 'library_migrate_playlist': {
                const playlist = args.playlist as any;
                let p = db.playlists.find((p: any) => p.id === playlist.id);
                if (args.offset === 0) {
                  db.playlists = db.playlists.filter((p: any) => p.id !== playlist.id);
                  p = { ...playlist, tracks: [] };
                  db.playlists.push(p);
                }
                p.tracks.push(...playlist.tracks);
                for (const track of playlist.tracks)
                  db.records[track.id] = { ...get(track), inLibrary: true };
                persist();
                return;
              }
              case 'playlist_catalogue':
                return catalogue();
              case 'undo_history':
                return [];
              case 'catalogue_backups':
                return [
                  {
                    name: 'daily-fixture.json',
                    path: '/backup/fixture.json',
                    kind: 'daily',
                    bytes: 1024,
                    created: 1,
                  },
                ];
              case 'update_status':
                return { configured: updateConfigured, currentVersion: '0.1.0', offer: null };
              case 'update_check':
                return {
                  id: 'reviewed-release',
                  version: platform === 'android' ? '0.1.3-beta.1' : args.rollback ? '0.0.9' : '0.2.0',
                  notes: 'Release notes',
                  rollback: args.rollback,
                };
              case 'open_android_release':
                (window as any).__openedRelease = args.offerId;
                return;
              case 'update_install':
                (window as any).__installedOffer = args.offerId;
                if (updateInstallFailure) throw new Error('Signature verification failed');
                return;
              case 'plugin:dialog|open':
                return 'D:/Music';
              case 'storage_location':
                return { current: 'C:/Resonance', pending: null, warning: null };
              case 'schedule_storage_move':
                return { current: 'C:/Resonance', pending: args.parent, warning: null };
              case 'plugin:dialog|save':
                if (String((args.options as { defaultPath?: string })?.defaultPath).endsWith('.sqlite')) {
                  return `/backup/${(args.options as { defaultPath: string }).defaultPath}`;
                }
                return '/backup/diagnostics.json';
              case 'events_export':
              case 'recommendation_export':
                localStorage.setItem(command, String(args.path));
                return;
              case 'diagnostics_export':
                (window as any).__exportedDiagnostics = args.path;
                return;
              case 'catalogue_preview':
                return {
                  tracks: 12,
                  playlists: 3,
                  favorites: 5,
                  metadataEdits: 2,
                  added: 10,
                  updated: 2,
                  digest: 'fixture-digest',
                };
              case 'catalogue_import':
                if (args.expectedDigest !== 'fixture-digest') throw new Error('Preview required');
                (window as any).__restoredCatalogue = true;
                return { tracks: 12, playlists: 3 };
              case 'cancel_catalogue_audit':
                cancelAudit?.();
                return;
              case 'storage_can_resume':
                return (window as Window & { __diskReady?: boolean }).__diskReady ?? !lowDisk;
              case 'storage_usage':
                return {
                  cacheTracks: cachedTracks,
                  cacheBytes: cachedTracks * 1024 ** 2,
                  downloadTracks: all().filter((t) => t.downloaded).length,
                  downloadBytes: all().filter((t) => t.downloaded).length * 1024 ** 2,
                  consistent: true,
                  undoBytes: 1024 ** 2,
                  undoLimitBytes: 1024 ** 3,
                  stagingBytes: 2048,
                  databaseBytes: 4096,
                  assetBytes: 64 * 1024 ** 2,
                  freeBytes: lowDisk ? 1024 ** 2 : 100 * 1024 ** 3,
                  diskBytes: 200 * 1024 ** 3,
                  lowDisk,
                  reserveBytes: 256 * 1024 ** 2,
                };
              case 'catalogue_audit':
                if (auditDelay) {
                  (window as any).__emitNative('catalogue-audit-progress', {
                    jobId: args.jobId,
                    progress: { checked: 3, total: 100, bytes: 1024 ** 2, phase: 'hashing' },
                  });
                  await new Promise<void>((resolve) => {
                    const timer = setTimeout(resolve, auditDelay);
                    cancelAudit = () => {
                      clearTimeout(timer);
                      resolve();
                    };
                  });
                }
                return {
                  cancelled: !!auditDelay,
                  checked: 1,
                  missing: 1,
                  corrupt: 0,
                  manifests: 0,
                  covers: 0,
                  recovered: 0,
                  incomplete: 0,
                  repaired: args.repair,
                };
              case 'playlist_tracks_snapshot':
                return (db.playlists.find((p: any) => p.id === args.id)?.tracks ?? []).map(get);
              case 'playlist_intersection':
                return db.playlists
                  .filter((p: any) => (args.youtubeIds as string[]).every(
                    (id) => p.tracks.some((t: Song) => t.youtubeId === id),
                  ))
                  .map((p: any) => p.id);
              case 'playlist_mutate': {
                if (sessionStorage.getItem('fixture:reject-playlist-mutation') === args.action) {
                  sessionStorage.removeItem('fixture:reject-playlist-mutation');
                  throw new Error('Fixture playlist write failed');
                }
                const p = db.playlists.find((p: any) => p.id === args.id);
                switch (args.action) {
                  case 'create':
                    db.playlists.push({ id: args.id, name: args.name, tracks: [] });
                    break;
                  case 'rename':
                    p.name = args.name;
                    break;
                  case 'pin':
                    p.pinned = !p.pinned;
                    break;
                  case 'cover':
                    p.cover = args.cover;
                    break;
                  case 'delete':
                    db.playlists = db.playlists.filter((p: any) => p.id !== args.id);
                    break;
                  default:
                    throw new Error('Invalid playlist action');
                }
                persist();
                return catalogue();
              }
              case 'track_batch': {
                const tracks = args.tracks as Song[];
                const action = args.action as string;
                if (args.newPlaylistName) {
                  args.playlistId = crypto.randomUUID();
                  db.playlists.push({
                    id: args.playlistId,
                    name: args.newPlaylistName,
                    tracks: [],
                  });
                }
                const p = db.playlists.find((p: any) => p.id === args.playlistId);
                for (const track of tracks) {
                  let updated = get(track);
                  if (['add', 'download', 'playlist-add'].includes(action))
                    updated = { ...updated, inLibrary: true };
                  if (action === 'remove') {
                    updated = {
                      ...updated,
                      inLibrary: false,
                      isFavorite: false,
                      downloaded: false,
                      filePath: undefined,
                    };
                    for (const playlist of db.playlists)
                      playlist.tracks = playlist.tracks.filter((t: Song) => t.id !== track.id);
                  }
                  if (action === 'delete-download')
                    updated = { ...updated, downloaded: false, filePath: undefined };
                  if (
                    action === 'playlist-add' &&
                    p &&
                    !p.tracks.some((t: Song) => t.id === track.id)
                  )
                    p.tracks.push(track);
                  if (action === 'playlist-remove' && p)
                    p.tracks = p.tracks.filter((t: Song) => t.id !== track.id);
                  db.records[track.id] = updated;
                }
                persist();
                return {
                  changeId: crypto.randomUUID(),
                  tracks: [...new Set(tracks.map((track) => track.id))].map((id) => db.records[id]),
                };
              }
              case 'library_title_languages':
                return additionalTitleLanguages.concat(all().filter(track => track.inLibrary)
                  .flatMap(track => track.metadata?.titles?.map(title => title.textLanguage) ?? []));
              case 'library_counts': {
                const tracks = all();
                return [
                  tracks.filter(t => t.recent).length,
                  tracks.filter(t => t.inLibrary).length,
                  tracks.filter(t => t.isFavorite).length,
                  tracks.filter(t => t.inLibrary && t.downloaded).length,
                ];
              }
              case 'library_query': {
                if (scanDelay) await new Promise((resolve) => setTimeout(resolve, scanDelay));
                const q = args.query as any;
                let tracks: Song[] = q.playlistId
                  ? (db.playlists.find((p: any) => p.id === q.playlistId)?.tracks ?? []).map(get)
                  : all().filter((t) =>
                      q.scope === 'all' ? t.inLibrary || t.recent || t.isFavorite : q.scope === 'favorites'
                        ? t.isFavorite
                        : q.scope === 'recent'
                          ? t.recent
                          : t.inLibrary,
                    );
                if (q.offlineOnly) tracks = tracks.filter((t) => t.downloaded);
                if (q.search)
                  tracks = tracks.filter((t) =>
                    String(q.search)
                      .toLowerCase()
                      .split(/\s+/)
                      .every((word: string) =>
                        [t.title, t.artist, t.album].join(' ').toLowerCase().includes(word),
                      ),
                  );
                const dateField = q.offlineOnly ? 'downloadedAt' : q.scope === 'favorites' ? 'favoriteAdded' : 'dateAdded';
                if (!q.playlistId)
                  tracks.sort((a: any, b: any) =>
                    q.scope === 'recent'
                      ? (b.recent ?? 0) - (a.recent ?? 0)
                      : q.sort === 'added'
                        ? ((b[dateField] ?? 0)
                          - (a[dateField] ?? 0))
                          * (q.descending ? 1 : -1)
                      : collator.compare(
                          String(a[q.sort ?? 'title'] ?? ''),
                          String(b[q.sort ?? 'title'] ?? ''),
                        ) * (q.descending ? -1 : 1),
                  );
                const offset = q.offset ?? 0;
                return {
                  tracks: tracks.slice(offset, offset + (q.limit ?? 200)),
                  total: tracks.length,
                  offset,
                };
              }
              case 'automatic_download_candidates':
                return all()
                  .filter(
                    (track) =>
                      track.inLibrary &&
                      !track.downloaded &&
                      (args.scope !== 'favorites' || track.isFavorite) &&
                      track.youtubeId > String(args.after ?? ''),
                  )
                  .sort((a, b) =>
                    a.youtubeId < b.youtubeId ? -1 : a.youtubeId === b.youtubeId ? 0 : 1,
                  )
                  .slice(0, 100);
              case 'available_audio_ids':
                return all()
                  .filter(
                    (t) =>
                      t.downloaded && t.filePath && (args.ids as string[]).includes(t.youtubeId),
                  )
                  .map((t) => t.youtubeId);
              case 'library_tracks':
                return all().filter((t) => (args.ids as string[]).includes(t.youtubeId));
              case 'library_action': {
                const track = args.track as Song;
                const previous = get(track);
                let updated = { ...previous, ...track };
                if (previous.edited && args.action !== 'metadata')
                  updated = { ...updated, ...previous };
                if (args.action === 'add') updated.inLibrary = true;
                if (args.action === 'favorite') {
                  updated.isFavorite = !previous.isFavorite;
                  if (updated.isFavorite) updated.inLibrary = true;
                }
                if (args.action === 'recent') updated.recent = Date.now();
                if (args.action === 'metadata') {
                  if (!previous.inLibrary)
                    throw 'Add the track to Collections before editing its metadata';
                  updated.rawTitle = previous.rawTitle;
                  updated.musicMetadata = previous.musicMetadata;
                  updated.edited = true;
                }
                db.records[track.id] = updated;
                persist();
                return updated;
              }
              case 'library_cover':
                return catalogueCovers[String(args.youtubeId)]?.local ?? null;
              case 'search_online':
                if (args.query === 'offline') throw 'Network unavailable';
                if (args.query === 'paginated tracks') {
                  const first = { ...remote, title: 'First search page', musicMetadata: true };
                  const next = {
                    ...remote,
                    id: 'youtube:00000000042',
                    youtubeId: '00000000042',
                    title: 'Last search page',
                    musicMetadata: true,
                  };
                  return args.offset === 20
                    ? { tracks: [first, next], nextOffset: null, previousOffset: 0 }
                    : { tracks: [first], nextOffset: 20, previousOffset: null };
                }
                return {
                  tracks: remoteCount > 1 ? remoteTrackPage(remoteCount) : [remote],
                  nextOffset: null,
                  previousOffset: null,
                };
              case 'subscription_status':
                return Boolean(sessionStorage.getItem('subscription:' + String(args.channelId)));
              case 'subscription_avatar':
                return sessionStorage.getItem('subscription-avatar:' + String(args.channelId));
              case 'subscription_set': {
                const key = 'subscription:' + String(args.channelId);
                if (args.enabled) {
                  sessionStorage.setItem(key, String(args.name));
                  if (args.avatarUrl) sessionStorage.setItem('subscription-avatar:' + String(args.channelId), String(args.avatarUrl));
                  sessionStorage.setItem('subscribed-at:' + String(args.channelId), String(Date.now()));
                } else {
                  sessionStorage.removeItem(key);
                  sessionStorage.removeItem('subscribed-at:' + String(args.channelId));
                  sessionStorage.removeItem('subscription-avatar:' + String(args.channelId));
                }
                return;
              }
              case 'subscription_channels':
                return Object.keys(sessionStorage).filter((key) => key.startsWith('subscribed-at:'))
                  .map((key) => {
                    const channelId = key.slice('subscribed-at:'.length);
                    return { channelId, name: sessionStorage.getItem('subscription:' + channelId), subscribedAt: Number(sessionStorage.getItem(key)) };
                  }).sort((a, b) => b.subscribedAt - a.subscribedAt);
              case 'subscription_news': {
                const channelName = sessionStorage.getItem('subscription:UC1234567890123456789012');
                const filters = JSON.parse(sessionStorage.getItem('subscription:filters') ?? '{"minDuration":60,"maxDuration":0}');
                const indices = JSON.parse(sessionStorage.getItem('subscription:upload-indices') ?? '[]') as number[];
                const uploads = channelName && filters.minDuration <= 150 && (!filters.maxDuration || filters.maxDuration >= 150)
                  ? indices.length
                    ? indices.map((index) => {
                        const youtubeId = String(index).padStart(11, '0');
                        return {
                          track: { ...remote, id: 'youtube:' + youtubeId, youtubeId, title: `Subscription upload ${index}` },
                          channelName, publishedAt: Date.now() - index,
                        };
                      })
                    : [{ track: { ...remote, title: 'New subscription upload' }, channelName, publishedAt: Date.now() }]
                  : [];
                const offset = Number(args.offset ?? 0);
                const end = offset + Number(args.limit ?? 24);
                return {
                  subscribed: !!channelName,
                  uploads: uploads.slice(offset, end),
                  hasMore: uploads.length > end, checking: false, unavailable: false,
                };
              }
              case 'subscription_filters':
                return JSON.parse(sessionStorage.getItem('subscription:filters') ?? '{"minDuration":60,"maxDuration":0}');
              case 'subscription_configure':
                sessionStorage.setItem('subscription:filters', JSON.stringify(args.settings));
                return;
              case 'search_online_artists':
                if (args.query === 'offline') throw 'Artist catalogue network unavailable';
                if (args.cursor)
                  return {
                    artists: [
                      {
                        id: 'UC1111111111111111111111',
                        name: 'Another Artist',
                        source: 'youtubeMusic',
                      },
                    ],
                    next: null,
                  };
                return {
                  artists: [
                    {
                      id: 'UC1234567890123456789012',
                      name: 'Fixture Artist',
                      avatarUrl: sessionStorage.getItem('fixture-search-avatar'),
                      source: 'youtubeMusic',
                    },
                    { id: 'UC0000000000000000000000', name: 'Fixture Channel', source: 'youtube' },
                  ],
                  next:
                    args.query === 'paged artists'
                      ? { musicOffset: 20, channelsOffset: null }
                      : null,
                };
              case 'online_artist_tracks':
                if (args.query) {
                  const backup = args.query === 'rare cover';
                  const offset = Number(args.offset);
                  const late = offset >= 30;
                  const matched = args.query !== 'no tracks' && (!backup || late);
                  const firstMatch = { ...remote, title: 'First matching upload' };
                  const laterMatch = {
                    ...remote,
                    id: 'youtube:00000000032',
                    youtubeId: '00000000032',
                    title: 'Older matching upload',
                  };
                  return {
                    name: 'Fixture Artist',
                    source: 'youtube',
                    searchMode: backup ? 'newpipe' : 'youtube',
                    tracks: matched
                      ? late
                        ? backup
                          ? [laterMatch]
                          : [firstMatch, laterMatch]
                        : [firstMatch]
                      : [],
                    nextOffset: args.query !== 'no tracks' && !late ? 30 : null,
                    previousOffset: late ? offset - 30 : null,
                  };
                }
                if (args.channelId !== 'UC1234567890123456789012')
                  return {
                    name: 'Fixture Channel',
                    source: 'youtube',
                    tracks: [],
                    nextOffset: null,
                    previousOffset: null,
                  };
                return {
                  name: 'Fixture Artist',
                  source: 'youtubeMusic',
                  tracks:
                    args.offset === 0
                      ? remoteCount > 1
                        ? remoteTrackPage(Math.min(30, remoteCount))
                        : [remote]
                      : [
                          {
                            ...remote,
                            id: 'youtube:00000000031',
                            youtubeId: '00000000031',
                            title: 'Second catalogue page',
                          },
                        ],
                  nextOffset: args.offset === 0 ? 30 : null,
                  previousOffset: args.offset === 30 ? 0 : null,
                };
              case 'reserve_youtube_stream':
                return;
              case 'cancel_prepared_stream':
              case 'consume_prepared_stream':
              case 'release_full_stream':
                return;
              case 'prepare_stream':
              case 'resolve_stream': {
                if (playbackDelay)
                  await new Promise((resolve) => setTimeout(resolve, playbackDelay));
                if (playbackError) throw new Error(playbackError);
                const id = `youtube:${args.youtubeId}`;
                const track = db.records[id] ?? baseById.get(id);
                const audio = playbackDurations[String(args.youtubeId)]
                  ? `fixture-${args.youtubeId}.wav` : 'fixture.wav';
                if (command === 'resolve_stream' && track?.downloaded && track.filePath)
                  return { url: `${location.origin}/${audio}`, provider: null };
                return {
                  full: command === 'prepare_stream' && (args.bufferSize as { mode: string } | undefined)?.mode === 'full',
                  url: `${location.origin}/${failPrimaryStream && !args.excludedProvider ? 'broken-audio' : audio}`,
                  provider: args.excludedProvider ? 'newpipe' : 'yt-dlp',
                };
              }
              case 'online_radio': {
                const discovery = JSON.parse(sessionStorage.getItem('fixture-home-discovery') ?? '{}');
                const discoveryPage = discovery[String(args.youtubeId)];
                if (discoveryPage) return { tracks: discoveryPage, continuation: null };
                const index = Number(args.continuation ?? 0);
                return {
                  tracks: (radioPages[index] ?? []).map(
                    (title) => radioTracks[radioTitles.indexOf(title)],
                  ),
                  continuation: index + 1 < radioPages.length ? String(index + 1) : null,
                };
              }
              case 'online_metadata': {
                const known =
                  all().find((t) => t.youtubeId === args.youtubeId) ??
                  radioTracks.find((t) => t.youtubeId === args.youtubeId);
                const sourceTitle = metadataTitle ?? known?.rawTitle ?? remote.rawTitle;
                const updated = {
                  ...(known ?? remote),
                  ...(!known?.edited && metadataTitle
                    ? { title: metadataTitle, album: 'Music Album' }
                    : {}),
                  rawTitle: sourceTitle,
                  musicMetadata: true,
                };
                db.records[updated.id] = updated;
                persist();
                return updated;
              }
              case 'play_audio':
                if (playbackDelay)
                  await new Promise((resolve) => setTimeout(resolve, playbackDelay));
                if (playbackError) throw new Error(playbackError);
                playing = true;
                loaded = String(args.filePath);
                return;
              case 'toggle_playback':
                playing = !playing;
                return playing;
              case 'stop_audio':
                playing = false;
                loaded = null;
                return;
              case 'get_audio_status':
                return { position: 0, is_playing: playing, is_finished: false, file_path: loaded };
              case 'seek_audio':
                return args.seconds;
              case 'configure_audio_cache':
                return {
                  ...(args.options as object),
                  tracks: cachedTracks,
                  bytes: cachedTracks * 1048576,
                  downloadTracks: all().filter((t) => t.downloaded).length,
                  downloadBytes: all().filter((t) => t.downloaded).length * 1048576,
                };
              case 'audio_cache_status':
                return {
                  enabled: true,
                  limit: 500,
                  tracks: cachedTracks,
                  bytes: cachedTracks * 1048576,
                  downloadTracks: all().filter((t) => t.downloaded).length,
                  downloadBytes: all().filter((t) => t.downloaded).length * 1048576,
                };
              case 'clear_audio_cache':
                if (cacheClearDelay)
                  await new Promise((resolve) => setTimeout(resolve, cacheClearDelay));
                if (clearFailures-- > 0) throw new Error('Storage busy');
                cachedTracks = 0;
                return { enabled: true, limit: 500, tracks: 0, bytes: 0 };
              case 'online_status':
                return {
                  ytDlp: { Ok: 'fixture-version' },
                  ffmpeg: { Err: 'FFmpeg missing' },
                  newpipe: { Ok: 'NewPipe fixture' },
                };
              case 'cancel_download':
                transfers.get(args.jobId as string)?.cancel();
                return;
              case 'download_track':
                if (downloadErrors-- > 0) throw new Error(downloadFailureMessage);
                activeDownloads++;
                maxDownloads = Math.max(maxDownloads, activeDownloads);
                Object.assign(window, { __maxDownloads: maxDownloads });
                for (const id of listeners.get('download-progress') ?? [])
                  callbacks.get(id)?.({
                    event: 'download-progress',
                    id,
                    payload: { jobId: args.jobId, stage: 'downloading', percent: 50 },
                  });
                try {
                  if (downloadDelay || holdDownloads)
                    await new Promise<void>((resolve, reject) => {
                      const timer = holdDownloads ? undefined : setTimeout(resolve, downloadDelay);
                      transfers.set(args.jobId as string, {
                        finish: resolve,
                        cancel: () => {
                          clearTimeout(timer);
                          reject(new Error('Download cancelled'));
                        },
                      });
                    });
                } finally {
                  activeDownloads--;
                  transfers.delete(args.jobId as string);
                }
                const downloaded = {
                  ...get(args.metadataSnapshot as Song),
                  inLibrary: true,
                  downloaded: true,
                  filePath: '/private/music-library/downloads/youtube/hash/hash.opus',
                };
                db.records[downloaded.id] = downloaded;
                persist();
                return downloaded;
            }
          },
        },
      });
    },
    {
      downloadDelay: options.downloadDelay ?? 0,
      holdDownloads: options.holdDownloads ?? false,
      downloadFailures: options.downloadFailures ?? 0,
      downloadFailureMessage: options.downloadFailureMessage ?? 'Private video',
      updateConfigured: options.updateConfigured ?? false,
      updateInstallFailure: options.updateInstallFailure ?? false,
      radioPages: options.radioPages ?? [],
      localRecommendations: options.localRecommendations ?? false,
      homeMixDelay: options.homeMixDelay ?? 0,
      extractionGpu: options.extractionGpu ?? null,
      holdSyncPreview: options.holdSyncPreview ?? false,
      initialSyncRead: options.initialSyncRead,
      emptySyncProject: options.emptySyncProject ?? false,
      platform: options.platform,
      trackCount: options.trackCount ?? 1,
      membershipDates: options.membershipDates ?? [],
      scanDelay: options.scanDelay ?? 0,
      auditDelay: options.auditDelay ?? 0,
      lowDisk: options.lowDisk ?? false,
      failPrimaryStream: options.failPrimaryStream ?? false,
      metadataTitle: options.metadataTitle,
      metadataArtist: options.metadataArtist,
      metadataRetryAt: options.metadataRetryAt,
      metadataReady: options.metadataReady ?? false,
      additionalTitleLanguages: options.additionalTitleLanguages ?? [],
      metadataListCount: options.metadataListCount ?? 0,
      metadataBatch: options.metadataBatch ?? false,
      remoteCoverUrl: options.remoteCoverUrl,
      catalogueCovers: options.catalogueCovers ?? {},
      downloadedTrackIds: options.downloadedTrackIds ?? [],
      playbackDurations: options.playbackDurations ?? {},
      playbackError: options.playbackError,
      playbackDelay: options.playbackDelay ?? 0,
      remoteCount: options.remoteCount ?? 1,
      cacheTracks: options.cacheTracks ?? 0,
      cacheClearFailures: options.cacheClearFailures ?? 0,
      cacheClearDelay: options.cacheClearDelay ?? 0,
    },
  );
}
