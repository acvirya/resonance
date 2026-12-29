import { Activity, AudioLines, Bell, CircleAlert, Info, Database, History, Settings, Sparkles } from 'lucide-svelte';

export const settingsSections = [
  { id: 'general', group: 'Preferences', description: 'Playback, language and downloads', name: 'General', icon: Settings },
  { id: 'storage', group: 'Data & automation', description: 'Local files, Google Drive and backups', name: 'Storage & Sync', icon: Database },
  { id: 'subscriptions', group: 'Preferences', description: 'Channels and news filters', name: 'Subscriptions', icon: Bell, native: true },
  { id: 'recommendation', group: 'Data & automation', description: 'Offline mixes and audio analysis', name: 'Recommendation System', icon: AudioLines, native: true },
  { id: 'metadata', group: 'Data & automation', description: 'AI extraction and review', name: 'Metadata Manager', icon: Sparkles, desktop: true },
  { id: 'tasks', group: 'Activity & diagnostics', description: 'Running and recent work', name: 'Background Tasks', icon: Activity, native: true },
  { id: 'events', group: 'Activity & diagnostics', description: 'Listening and catalogue activity', name: 'Events Log', icon: History, native: true },
  { id: 'errors', group: 'Activity & diagnostics', description: 'Playback and application errors', name: 'Error Log', icon: CircleAlert, native: true },
  { id: 'about', group: 'App', description: 'Version, updates and license', name: 'About Resonance', icon: Info },
] as const;

type Category = (typeof settingsSections)[number];
type Entry = [target: string, label: string, keywords: string, availability?: 'native' | 'desktop' | 'extractor'];

const entries: Record<Category['id'], Entry[]> = {
  general: [
    ['playback', 'Playback volume', 'sound'],
    ['language', 'Track title language', 'preferred fallback'],
    ['window', 'Close behavior', 'tray quit', 'desktop'],
    ['downloads', 'Automatic downloads', 'favorites collections', 'native'],
    ['undo', 'Undo changes', 'revert'],
    ['tools', 'YouTube tools', 'yt-dlp newpipe ffmpeg diagnostics'],
    ['updates', 'Check rollback', 'previous version', 'desktop'],
  ],
  subscriptions: [
    ['channels', 'Subscribed channels', 'unsubscribe sort'],
    ['filters', 'Subscription News filters', 'duration minimum maximum shorts live'],
  ],
  storage: [
    ['location', 'Data location', 'move folder', 'native'],
    ['location', 'Storage usage', 'disk space'],
    ['sync', 'Google Drive sync', 'connect disconnect cloud sync now', 'native'],
    ['devices', 'Devices', 'sync remove disconnect', 'native'],
    ['conflicts', 'Metadata conflicts', 'sync resolve', 'native'],
    ['cache', 'Online audio cache', 'clear cached tracks limit gb'],
    ['backup', 'Catalogue backup & recovery', 'restore import export'],
    ['integrity', 'Storage integrity', 'repair check audit'],
    ['snapshots', 'Data snapshots', 'listening history export characteristics'],
  ],
  recommendation: [
    ['offline', 'Offline recommendations', 'home up next'],
    ['matching', 'Minimum similarity', 'embedding threshold'],
    ['matching', 'Arousal range', 'energy above below'],
    ['extraction', 'Audio extraction', 'mert download', 'extractor'],
    ['controls', 'Run now', 'cancel check extraction data', 'extractor'],
    ['schedule', 'Extraction schedule', 'time daily hourly interval', 'extractor'],
    ['resources', 'Use GPU for extraction', 'cpu battery temperature cooldown', 'extractor'],
    ['resources', 'Concurrent chunks', 'benchmark memory', 'extractor'],
    ['queue', 'Extraction queue', 'waiting progress', 'extractor'],
    ['retained', 'Extractions outside Collections', 'expiry delete', 'extractor'],
  ],
  metadata: [
    ['ai-metadata-settings', 'Auto-extract metadata', 'override auto-confirm', 'native'],
    ['ai-metadata-settings', 'API keys', 'openai openrouter chatgpt login', 'native'],
    ['model', 'Extraction model', 'provider reasoning effort', 'native'],
    ['manager', 'Metadata queue', 'review confirmation extracted usage history', 'native'],
  ],
  tasks: [
    ['active', 'Active tasks', 'running'],
    ['recent', 'Recent tasks', 'history'],
  ],
  events: [
    ['statistics', 'Listening statistics', 'plays totals time'],
    ['events', 'Events Log', 'playback queue actions'],
  ],
  errors: [
    ['errors', 'Error Log', 'diagnostics crash'],
  ],
  about: [
    ['version', 'App version', 'platform license'],
    ['updates', 'Check for updates', 'upgrade beta'],
  ],
};

export function searchSettings(query: string, categories: readonly Category[], available: Record<NonNullable<Entry[3]>, boolean>) {
  if (!query.trim()) return [];
  const words = query.toLowerCase().trim().split(/\s+/);
  return categories.flatMap(category => entries[category.id].flatMap(([target, label, keywords, availability]) => {
    if (availability && !available[availability]) return [];
    const text = [label, keywords, category.name].join(' ').toLowerCase();
    return words.every(word => text.includes(word)) ? [{ category, target, label }] : [];
  }));
}
